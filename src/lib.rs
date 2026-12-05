//! Rainbow Things — rainbow brackets, indentation and variables for every language.
//!
//! Two host channels, because each paints only one thing:
//! - **Syntax decorations** (API 1.20) set the *text* color of brackets and
//!   identifiers. They win over the theme's token colors, which styled
//!   decorations cannot.
//! - **Styled decorations** (API 1.17) paint *backgrounds*: indentation tints,
//!   the caret's bracket pair (inverted: bracket color behind contrasting
//!   text, like Rainbow Brackets for JetBrains IDEs) and optional tints.
//!
//! Both read one per-file scan, keyed by the editor's buffer version.

mod commands;
mod state;
mod huge;
mod palette;
mod presets;
mod preview;
mod render;
mod scanner;
mod settings;
mod words;

use std::collections::HashMap;
use std::rc::Rc;

use openidea_plugin::host;
use openidea_plugin::syntax_decorations::{SyntaxDecorationRequest, SyntaxDecorations, SyntaxMark};
use openidea_plugin::{LogLevel, NotificationLevel};
use openidea_plugin::{Error, Event, EventKind, Invocation, Plugin, Range};

use palette::darken;
use huge::{window_around, CHECKPOINT_LINES, WINDOW_LINES, INDEX_STEP_BYTES, reset_index_budget};
use render::digest;
use settings::Settings;
use state::FileState;

/// The one styled decoration set (backgrounds).
const SET: &str = "rainbow-things";
/// The caret pair and scope: a separate, tiny set so a caret move
/// republishes a few items instead of every indent and bracket.
const CARET_SET: &str = "rainbow-things-caret";

/// The host keeps at most 10,000 styled items per file and 10,000 syntax marks per call.
const MAX_ITEMS: usize = 10_000;

#[derive(Default)]
struct RainbowThings {
    settings: Option<Rc<Settings>>,
    files: HashMap<String, FileState>,
    /// Outcome of recent publishes, for the refresh report.
    report: Vec<String>,
    /// A failure was already shown as a notification.
    notified: bool,
    /// Files the host asked syntax marks for, so their text colors show.
    /// Others (languages without a syntax tree, e.g. TOML) get tinted
    /// bracket backgrounds instead.
    marked: std::collections::HashSet<String>,
    /// Scope style toggled by a command (Rainbow Brackets' ⌘-click
    /// highlight / ⌥-click restrain): 1 highlight + border, 2 restrain.
    scope_mode: u8,
    /// When `settings` was last read from the host.
    settings_loaded: Option<std::time::Instant>,
}

/// How long scans reuse settings before reading them again: reading costs
/// dozens of host calls, and a burst of edits needs them only once.
const SETTINGS_TTL: std::time::Duration = if cfg!(test) {
    std::time::Duration::ZERO
} else {
    std::time::Duration::from_secs(2)
};

impl RainbowThings {
    /// Settings for a scan: re-read at most every `SETTINGS_TTL`, so a
    /// changed value applies even when the host does not deliver a
    /// settings-changed event.
    fn settings(&mut self) -> Rc<Settings> {
        if let (Some(s), Some(at)) = (&self.settings, self.settings_loaded)
            && at.elapsed() < SETTINGS_TTL {
            return Rc::clone(s);
        }
        self.reload_settings()
    }

    /// Read settings from the host now, with the scope command's overrides.
    fn reload_settings(&mut self) -> Rc<Settings> {
        let mut s = Settings::load();
        match self.scope_mode {
            1 => (s.scope, s.scope_fill, s.scope_border, s.scope_restrain) = (true, true, true, false),
            2 => (s.scope, s.scope_fill, s.scope_border, s.scope_restrain) = (true, false, false, true),
            _ => {}
        }
        let s = Rc::new(s);
        self.settings = Some(Rc::clone(&s));
        self.settings_loaded = Some(std::time::Instant::now());
        s
    }

    fn current_settings(&mut self) -> Rc<Settings> {
        match &self.settings {
            Some(s) => Rc::clone(s),
            None => self.reload_settings(),
        }
    }

    fn publish_caret(&mut self, path: &str) {
        let settings = self.current_settings();
        let Some(state) = self.files.get_mut(path) else { return };
        let items = Self::caret_items(&settings, state);
        let digest = digest(&items);
        if state.caret_published == Some(digest) {
            return;
        }
        match host::set_styled_decorations(path, CARET_SET, &items) {
            Ok(()) => state.caret_published = Some(digest),
            Err(e) => {
                state.caret_published = None;
                host::log(LogLevel::Warn, &format!("rainbow-things: caret set for {path} failed: {e:?}"));
            }
        }
    }

    fn publish(&mut self, path: &str) {
        let settings = self.current_settings();
        let Some(state) = self.files.get(path) else { return };
        let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        // Huge files get no syntax marks (the host turns code insight off),
        // so their brackets are always shown as tints.
        let forced = settings.bg_extensions.iter().any(|e| e == "*" || *e == ext)
            || self.files.get(path).is_some_and(|s| s.huge.is_some());
        let marked = self.marked.contains(path) && !forced;
        let items = Self::styled_items(&settings, state, marked, forced);
        let n = items.len();
        let digest = digest(&items);
        if state.published == Some(digest) {
            return;
        }
        match host::set_styled_decorations(path, SET, &items) {
            Ok(()) => {
                if let Some(state) = self.files.get_mut(path) {
                    state.published_marked = self.marked.contains(path);
                    state.published = Some(digest);
                }
                self.report.push(format!("{n} ok"))
            }
            Err(e) => {
                let msg = format!("{path}: {n} items failed: {e:?}");
                host::log(LogLevel::Warn, &format!("rainbow-things: {msg}"));
                if !self.notified {
                    self.notified = true;
                    host::notify(NotificationLevel::Warning, "Rainbow Things", &msg);
                }
                self.report.push(format!("FAILED {msg}"));
            }
        }
        if self.report.len() > 64 {
            self.report.drain(..32);
        }
    }

    fn render(&mut self, path: &str) {
        if self.scan(path, None) {
            self.publish(path);
            self.publish_caret(path);
        }
    }

    /// Re-publish when the caret settles on a different bracket.
    fn caret_moved(&mut self, path: &str, line: u32, col: u32) {
        let settings = self.current_settings();
        let huge = self.files.get(path).is_some_and(|s| s.huge.is_some());
        if !huge && (!settings.brackets || !(settings.match_caret || settings.scope)) {
            return;
        }
        if !self.files.contains_key(path) {
            self.render(path);
        }
        let Some(state) = self.files.get_mut(path) else { return };
        state.caret_pos = Some((line, col));
        let mut rebuilt = false;
        if let Some(h) = &state.huge {
            let (a, b) = h.built;
            let quarter = WINDOW_LINES / 2;
            // Near the end of the file the window cannot grow further, so
            // only rebuild there while indexing is still catching up.
            let below_end = b < h.lines() || h.pending;
            if line < a + quarter && a > 0 || (line + quarter > b && below_end) {
                state.window = window_around(line);
                Self::build_window(&settings, state, path);
                rebuilt = true;
            }
        }
        let now = scanner::bracket_at(&state.brackets, line, col);
        let scope = scanner::scope_at(&state.brackets, line, col);
        let (lo, hi) = state.window;
        let quarter = WINDOW_LINES / 2;
        let shift = line < lo + quarter && lo > 0 || line + quarter > hi;
        // The current-indent guide follows every line change; the caret
        // publish is skipped anyway when its items did not change.
        if !rebuilt
            && !shift
            && settings.indent_current == 0
            && now == state.caret
            && scope == state.scope
            && state.published_marked == self.marked.contains(path)
        {
            return;
        }
        if shift || hi == 0 {
            state.window = window_around(line);
        }
        let remark = shift || rebuilt || state.published_marked != self.marked.contains(path);
        state.caret = now;
        state.scope = scope;
        if remark {
            self.publish(path);
        }
        self.publish_caret(path);
    }

    /// Text-color marks inside the requested ranges.
    fn marks(&mut self, path: &str, version: u64, ranges: &[Range]) -> Vec<SyntaxMark> {
        let fresh = self.files.get(path).is_some_and(|s| s.version == Some(version));
        if !fresh && !self.scan(path, Some(version)) {
            return Vec::new();
        }
        // No styled publish here: changing the editor while the host waits
        // for these marks makes it drop them as stale. The fallback
        // backgrounds go away at the next caret move or edit instead.
        self.marked.insert(path.to_string());
        let settings = self.current_settings();
        if let (Some(state), Some(q)) = (self.files.get_mut(path), ranges.first())
            && let Some(h) = &state.huge {
            let (a, b) = h.built;
            let last = ranges.iter().map(|r| r.end.line).max().unwrap_or(q.end.line);
            if q.start.line < a || last >= b {
                let mid = (q.start.line + last) / 2;
                state.window = window_around(mid);
                Self::build_window(&settings, state, path);
            }
        }
        let Some(state) = self.files.get(path) else { return Vec::new() };
        let key = |r: &Range| (r.start.line, r.start.character);
        let end = |r: &Range| (r.end.line, r.end.character);
        let mut light_colors = std::collections::HashMap::new();
        let mut mark = |range: Range, color: &str| {
            let light = match light_colors.get(color) {
                Some(light) => String::clone(light),
                None => {
                    let light = palette::light_of(color).map_or_else(|| darken(color, settings.light_darken), str::to_string);
                    light_colors.insert(color.to_owned(), light.clone());
                    light
                }
            };
            SyntaxMark::colored(range, color.to_owned(), light)
        };
        // Both lists are sorted by start: only the slice inside each
        // requested range is visited (visible lines, not the whole file).
        let mut out = Vec::new();
        for q in ranges {
            let (lo, hi) = (key(q), end(q));
            let from = state.brackets.partition_point(|b| key(&b.range) < lo);
            for (i, b) in state.brackets.iter().enumerate().skip(from) {
                if key(&b.range) > hi {
                    break;
                }
                if end(&b.range) > hi || (!settings.colored(b) && !settings.in_pair(&state.brackets, state.caret, i)) {
                    continue;
                }
                if out.len() >= MAX_ITEMS { return out; }
                let color = settings.bracket_color_ref(b);
                if settings.in_pair(&state.brackets, state.caret, i) {
                    let text = Self::pair_text(&settings, color);
                    out.push(SyntaxMark::colored(b.range, text.clone(), text));
                } else {
                    out.push(mark(b.range, color));
                }
            }
            let from = state.arrows.partition_point(|(r, _)| key(r) < lo);
            for (r, c) in state.arrows[from..].iter().take_while(|(r, _)| key(r) <= hi) {
                if end(r) <= hi {
                    if out.len() >= MAX_ITEMS { return out; }
                    out.push(mark(*r, c));
                }
            }
            let from = state.words.partition_point(|(r, _)| key(r) < lo);
            for (r, c) in &state.words[from..] {
                if key(r) > hi {
                    break;
                }
                if end(r) <= hi {
                    if out.len() >= MAX_ITEMS { return out; }
                    out.push(mark(*r, c));
                }
            }
        }
        out.truncate(MAX_ITEMS);
        out
    }

    fn render_open(&mut self) {
        let paths: Vec<String> = match host::open_editors() {
            Ok(editors) => editors.into_iter().map(|e| e.path).collect(),
            Err(_) => return,
        };
        for path in &paths {
            self.render(path);
        }
    }

    /// Whether an editor shows `path` (false when the host cannot tell).
    fn is_open(path: &str) -> bool {
        host::open_editors().is_ok_and(|eds| eds.iter().any(|e| e.path == path))
    }

    /// Drop everything kept for a closed file.
    fn forget(&mut self, path: &str) {
        self.files.remove(path);
        self.marked.remove(path);
    }

    fn resolve(project: Option<&str>, path: &str) -> String {
        match project.filter(|_| !path.starts_with('/')) {
            Some(root) => format!("{}/{}", root.trim_end_matches('/'), path),
            None => path.to_string(),
        }
    }
}

/// `{path, line, col, settled}` of a caret-moved event.
fn parse_caret(data: &str) -> Option<(String, u32, u32, bool)> {
    let v: serde_json::Value = serde_json::from_str(data).ok()?;
    Some((
        v.get("path")?.as_str()?.to_string(),
        v.get("line")?.as_u64()? as u32,
        v.get("col")?.as_u64()? as u32,
        v.get("settled").and_then(|s| s.as_bool()).unwrap_or(true),
    ))
}

impl SyntaxDecorations for RainbowThings {
    fn syntax_decorations(&mut self, request: &SyntaxDecorationRequest) -> Vec<SyntaxMark> {
        reset_index_budget();
        let doc = &request.document;
        self.marks(&doc.path, doc.version, &request.ranges)
    }
}

impl Plugin for RainbowThings {
    fn activate(&mut self, _ctx: &openidea_plugin::Context) -> Result<(), Error> {
        reset_index_budget();
        self.reload_settings();
        let events = host::subscribe(EventKind::FileOpened).is_ok();
        let _ = host::subscribe(EventKind::FileClosed);
        let _ = host::subscribe(EventKind::SettingsChanged);
        let _ = host::subscribe(EventKind::CaretMoved);
        let _ = host::subscribe(EventKind::EditorFocused);
        let _ = host::subscribe_paths("document-changed", &["**/*"]);
        // Ticks keep indexing huge files while the editor is idle.
        if events {
            let _ = host::subscribe(EventKind::Scheduled);
        }
        self.render_open();
        Ok(())
    }

    fn deactivate(&mut self) {
        let _ = host::clear_decorations(SET);
        let _ = host::clear_decorations(CARET_SET);
        self.files.clear();
        self.marked.clear();
    }

    fn run_command(&mut self, id: &str, ctx: &Invocation, arg: Option<&str>) -> Result<Option<String>, Error> {
        self.command(id, ctx, arg)
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        reset_index_budget();
        self.handle(events, ctx);
        self.continue_indexing();
    }
}

impl RainbowThings {
    /// Index a piece more of each huge file; once one is fully indexed its
    /// window is rebuilt, so brackets that never close get the error color.
    fn continue_indexing(&mut self) {
        let settings = self.current_settings();
        let mut done = Vec::new();
        for (path, st) in self.files.iter_mut() {
            if let Some(h) = st.huge.as_mut() {
                let finished = h.advance(&settings, 0, INDEX_STEP_BYTES);
                let caught_up = h.pending && h.checkpoints.len() as u32 * CHECKPOINT_LINES > st.window.1.min(h.lines().saturating_sub(1));
                if finished || caught_up {
                    Self::build_window(&settings, st, path);
                    done.push(path.clone());
                }
            }
        }
        for path in done {
            self.publish(&path);
            self.publish_caret(&path);
        }
    }

    fn handle(&mut self, events: &[Event], ctx: &Invocation) {
        // A reactivated plugin (after idle reclaim) has no caret yet: take
        // it from the focused editor, so a huge file's window is built where
        // the user is, not at the top.
        if let Some(ed) = ctx.editor() {
            let path = ed.path();
            if let Some(r) = ed.selections().ok().and_then(|s| s.into_iter().next()) {
                let st = self.files.entry(path).or_default();
                if st.caret_pos.is_none() {
                    st.caret_pos = Some((r.start.line, r.start.character));
                    let l = r.start.line;
                    st.window = window_around(l);
                }
            }
        }
        for event in events {
            match event {
                Event::FileOpened(path) => {
                    // A reopened editor starts without our decorations:
                    // forget what was published so it is sent again.
                    if let Some(st) = self.files.get_mut(path.as_str()) {
                        st.published = None;
                        st.caret_published = None;
                    }
                    self.render(path);
                    // The caret may already sit on a bracket (opened at a line).
                    if let Some(editor) = ctx.editor().filter(|e| e.path() == *path)
                        && let Some(r) = editor.selections().ok().and_then(|s| s.into_iter().next()) {
                        self.caret_moved(path, r.start.line, r.start.character);
                    }
                }
                Event::DocumentChanged(change) => {
                    let path = Self::resolve(change.project.as_deref(), &change.path);
                    // Only open editors: a background change (checkout,
                    // refactoring) must not leave state for unopened files.
                    if self.files.contains_key(&path) || Self::is_open(&path) {
                        self.render(&path);
                    }
                }
                Event::Other { kind, .. } if kind == "settings-changed" => {
                    self.reload_settings();
                    // Start each file over, but keep where its caret is, so
                    // a huge file's window stays where the user works.
                    for st in self.files.values_mut() {
                        let (caret_pos, window) = (st.caret_pos, st.window);
                        *st = FileState { caret_pos, window, ..FileState::default() };
                    }
                    self.marked.clear();
                    self.render_open();
                }
                Event::Other { kind, data } if kind == "caret-moved" => {
                    if let Some((path, line, col, _)) = parse_caret(data) {
                        self.caret_moved(&path, line, col);
                    }
                }
                Event::EditorFocused(Some(path)) => {
                    if let Some(st) = self.files.get_mut(path.as_str()) {
                        st.published = None;
                        st.caret_published = None;
                    }
                    self.render(path);
                }
                Event::Other { kind, data } if kind == "file-closed" => {
                    let raw = serde_json::from_str::<String>(data).unwrap_or_else(|_| data.trim_matches('"').to_string());
                    if raw.starts_with('/') {
                        self.forget(&raw);
                    } else {
                        // A project-relative path: forget the file only when
                        // exactly one open file ends with it (two projects
                        // can both hold `src/lib.rs`).
                        let tail = format!("/{raw}");
                        let mut hits = self.files.keys().filter(|p| p.ends_with(&tail));
                        if let (Some(p), None) = (hits.next(), hits.next()) {
                            let p = p.clone();
                            self.forget(&p);
                        }
                    }
                }
                Event::ProjectClosed(root) => {
                    let prefix = format!("{}/", root.trim_end_matches('/'));
                    self.files.retain(|p, _| !p.starts_with(&prefix));
                    self.marked.retain(|p| !p.starts_with(&prefix));
                }
                _ => {}
            }
        }
    }
}

openidea_plugin::register_plugin!(RainbowThings, syntax_decorations);

#[cfg(test)]
mod tests;
