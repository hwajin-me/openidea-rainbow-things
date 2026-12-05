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

mod huge;
mod palette;
mod presets;
mod preview;
mod render;
mod scanner;
mod settings;
mod words;

use std::{collections::HashMap, rc::Rc};

use openidea_plugin::host;
use openidea_plugin::syntax_decorations::{SyntaxDecorationRequest, SyntaxDecorations, SyntaxMark};
use openidea_plugin::{LogLevel, NotificationLevel, StyledDecoration};
use openidea_plugin::{Error, Event, EventKind, Invocation, Plugin, Range};

use palette::{color_for_depth, darken, with_alpha};
use huge::{Huge, HUGE_BYTES, CHECKPOINT_LINES, WINDOW_LINES, INDEX_STEP_BYTES, reset_index_budget};
use render::{deco, digest};
use settings::Settings;
use words::{arrow_words, color_words};
use scanner::{Bracket, Lang};

/// The one styled decoration set (backgrounds).
const SET: &str = "rainbow-things";
/// The caret pair and scope: a separate, tiny set so a caret move
/// republishes a few items instead of every indent and bracket.
const CARET_SET: &str = "rainbow-things-caret";

/// The host keeps at most 10,000 styled items per file and 10,000 syntax marks per call.
const MAX_ITEMS: usize = 10_000;

/// What a file's last scan left behind.
#[derive(Default)]
struct FileState {
    /// Editor buffer version the scan was made for, when known.
    version: Option<u64>,
    brackets: Vec<Bracket>,
    /// `=>` / `->` tokens and their depth colors.
    arrows: Vec<(Range, Rc<str>)>,
    /// Colored identifiers: range and color.
    words: Vec<(Range, Rc<str>)>,
    /// Doc-comment parameter names: always drawn as tinted styled text, since
    /// the editor's comment color paints over plugin text colors.
    doc_words: Vec<(Range, Rc<str>)>,
    /// Indent blocks, sorted by line; turned into items only when published.
    indents: Vec<scanner::IndentBlock>,
    /// Variable and tag backgrounds when enabled.
    backgrounds: Vec<StyledDecoration>,
    /// The bracket index the caret is on.
    caret: Option<usize>,
    /// Whether the last publish already knew the host colors this file's text.
    published_marked: bool,
    /// The opening bracket of the scope around the caret.
    scope: Option<usize>,
    /// Hash of the scanned text, to skip rescans of unchanged text.
    text_hash: u64,
    /// Hash of the last published items, to skip identical publishes
    /// (each one repaints the editor and flickers).
    published: Option<u64>,
    caret_published: Option<u64>,
    /// Last caret position, to recompute the pair and scope after a rescan.
    caret_pos: Option<(u32, u32)>,
    /// Lines whose backgrounds are published in a large file.
    window: (u32, u32),
    /// Set for huge files; see `Huge`.
    huge: Option<Box<Huge>>,
    /// Per line: leading whitespace width (UTF-16) and whether it is blank.
    lines: Vec<(u32, bool, u32)>,
}

/// A fast hash of a whole text (8 bytes per step), to skip rescans.
fn text_hash(text: &str) -> u64 {
    let b = text.as_bytes();
    let mut h = 0xcbf29ce484222325u64 ^ b.len() as u64;
    let mut chunks = b.chunks_exact(8);
    for c in &mut chunks {
        h = (h ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x100000001b3).rotate_left(23);
    }
    for x in chunks.remainder() {
        h = (h ^ *x as u64).wrapping_mul(0x100000001b3);
    }
    h
}

/// Leading whitespace width, blankness and UTF-16 length of one line.
fn line_metrics(l: &str) -> (u32, bool, u32) {
    let l = l.strip_suffix('\r').unwrap_or(l);
    let b = l.as_bytes();
    let lead = b.iter().take_while(|c| **c == b' ' || **c == b'\t').count();
    let ascii = l.is_ascii();
    let len = if ascii { b.len() } else { l.encode_utf16().count() };
    let blank = if ascii { b[lead..].iter().all(u8::is_ascii_whitespace) } else { l.trim().is_empty() };
    (lead as u32, blank, len as u32)
}

impl FileState {
    fn line_info(&self, line: u32) -> Option<(u32, bool, u32)> {
        match &self.huge {
            Some(h) if line < h.lines() => {
                let (a, b) = (h.byte(line), h.byte(line + 1));
                Some(line_metrics(h.text[a..b].trim_end_matches('\n')))
            }
            Some(_) => None,
            None => self.lines.get(line as usize).copied(),
        }
    }

    fn line_count(&self) -> u32 {
        self.huge.as_ref().map_or(self.lines.len() as u32, |h| h.lines())
    }
}

#[derive(Default)]
struct RainbowThings {
    settings: Option<Settings>,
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
}

/// Where colored words go (borrowed field by field, so a huge file's text
/// can stay borrowed meanwhile).
struct WordSinks<'a> {
    words: &'a mut Vec<(Range, Rc<str>)>,
    doc_words: &'a mut Vec<(Range, Rc<str>)>,
    backgrounds: &'a mut Vec<StyledDecoration>,
}

impl RainbowThings {
    /// Settings are re-read on every scan so a changed value applies even
    /// when the host does not deliver a settings-changed event.
    fn settings(&mut self) -> Settings {
        let mut s = Settings::load();
        match self.scope_mode {
            1 => (s.scope, s.scope_fill, s.scope_border, s.scope_restrain) = (true, true, true, false),
            2 => (s.scope, s.scope_fill, s.scope_border, s.scope_restrain) = (true, false, false, true),
            _ => {}
        }
        self.settings = Some(s.clone());
        s
    }

    fn current_settings(&mut self) -> Settings {
        match &self.settings {
            Some(s) => s.clone(),
            None => self.settings(),
        }
    }

    /// Splits colored words into code words and doc-comment parameters.
    fn store_words(settings: &Settings, out: WordSinks, occ: &[scanner::WordOccurrence], colored: Vec<(Range, Rc<str>)>) {
        let docs: std::collections::HashSet<(u32, u32)> =
            occ.iter().filter(|w| w.doc).map(|w| (w.range.start.line, w.range.start.character)).collect();
        let (doc, code): (Vec<_>, Vec<_>) = colored.into_iter().partition(|(r, _)| docs.contains(&(r.start.line, r.start.character)));
        *out.doc_words = doc;
        if settings.var_background {
            out.backgrounds.extend(code.into_iter().map(|(r, c)| deco(r, None, Some(with_alpha(&c, 30)))));
        } else {
            *out.words = code;
        }
    }

    /// Scan a file into its state; false when it cannot be read.
    fn scan(&mut self, path: &str, version: Option<u64>) -> bool {
        let settings = self.settings();
        let Some(project) = host::project_of(path) else {
            host::log(LogLevel::Info, &format!("rainbow-things: {path} is outside every project"));
            return false;
        };
        let mut doc = match project.document(path) {
            Ok(d) => d,
            Err(e) => {
                host::log(LogLevel::Info, &format!("rainbow-things: cannot read {path}: {e:?}"));
                return false;
            }
        };
        let text = &doc.text;
        let hash = text_hash(text) ^ settings.fingerprint;
        let state = self.files.entry(path.to_string()).or_default();
        if state.text_hash == hash && hash != 0 {
            state.version = version.or(state.version);
            return true;
        }
        state.text_hash = hash;
        state.version = version;
        state.brackets.clear();
        state.arrows.clear();
        state.words.clear();
        state.doc_words.clear();
        state.backgrounds.clear();
        state.indents.clear();
        state.huge = None;
        state.lines = if text.len() > HUGE_BYTES { Vec::new() } else { text.split('\n').map(line_metrics).collect() };
        let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if text.len() > settings.max_file_chars || settings.disabled_ext.contains(&ext) {
            state.caret = None;
            return true;
        }
        if text.len() > 1_000_000 {
            host::log(LogLevel::Info, &format!("rainbow-things: scanning {path} ({} bytes)", text.len()));
        }
        if text.len() > HUGE_BYTES {
            let text = std::mem::take(&mut doc.text);
            state.huge = Some(Box::new(Huge::new(text, path, &settings)));
            if state.window.1 == 0 {
                let l = state.caret_pos.map_or(0, |(l, _)| l);
                state.window = (l.saturating_sub(WINDOW_LINES), l + WINDOW_LINES);
            }
            Self::build_window(&settings, state, path);
            host::log(LogLevel::Info, &format!("rainbow-things: huge file ready: {path}"));
            return true;
        }
        let scanned = scanner::scan(text, &Lang::for_path(path), settings.skip);
        let mut arrows = Vec::new();
        if settings.brackets {
            let run = scanner::scan_brackets_range(&scanned, settings.kinds_for(path), 0, text.len(), 0, &[], true);
            arrows = arrow_words(&settings, &run.arrows);
            state.brackets = run.brackets;
        }
        if state.window.1 == 0 {
            let l = state.caret_pos.map_or(0, |(l, _)| l);
            state.window = (l.saturating_sub(WINDOW_LINES), l + WINDOW_LINES);
        }
        // Bracket indices change with the text: recompute from the caret.
        match state.caret_pos {
            Some((l, c)) => {
                state.caret = scanner::bracket_at(&state.brackets, l, c);
                state.scope = scanner::scope_at(&state.brackets, l, c);
            }
            None => {
                state.caret = None;
                state.scope = None;
            }
        }
        if settings.indents {
            let unit = settings.indent_auto.then(|| scanner::detect_indent(text)).flatten().unwrap_or(settings.indent_width);
            state.indents = scanner::scan_indents_from(text, unit, 0, &settings.indent_ignore);
        }
        let tag_words: Vec<(Range, Rc<str>)> = if settings.brackets && settings.tags && settings.tag_extensions.contains(&ext) {
            scanner::scan_tags(text)
                .into_iter()
                .map(|t| (t.range, Rc::from(color_for_depth(&settings.bracket_palette, settings.colors, t.depth))))
                .collect()
        } else {
            Vec::new()
        };
        let tag_starts: std::collections::HashSet<(u32, u32)> =
            tag_words.iter().map(|(r, _)| (r.start.line, r.start.character)).collect();
        if settings.variables {
            let occ = scanner::words_with_docs(&scanned, 0, text.len(), 0, settings.var_docs);
            let colored = color_words(&settings, path, &occ, &tag_starts);
            Self::store_words(&settings, WordSinks { words: &mut state.words, doc_words: &mut state.doc_words, backgrounds: &mut state.backgrounds }, &occ, colored);
        }
        if settings.tag_bg_opacity > 0 {
            // The editor's markup highlighting wins over plugin text colors
            // for tag names, so the depth color is also shown as a tint.
            state.backgrounds.extend(tag_words.iter().map(|(r, c)| deco(*r, Some(c.to_string()), Some(with_alpha(c, settings.tag_bg_opacity)))));
        }
        state.words.extend(tag_words);
        state.arrows = arrows;
        // Sorted, so syntax-mark requests binary-search their ranges.
        state.words.sort_by_key(|(r, _)| (r.start.line, r.start.character));
        true
    }

    /// Huge mode: brackets, words and indents for the window's lines only.
    fn build_window(settings: &Settings, state: &mut FileState, path: &str) {
        let Some(h) = state.huge.as_mut() else { return };
        let n = h.lines();
        let (lo, hi) = state.window;
        let target = hi.min(n.saturating_sub(1));
        h.advance(settings, target, 0);
        let indexed = h.checkpoints.len() as u32 * CHECKPOINT_LINES;
        // Not indexed up to here yet: indents only (they need no lexing);
        // the rest appears once indexing catches up.
        let ready = indexed > hi.min(n.saturating_sub(1)) || h.complete();
        h.pending = !ready;
        if ready {
            h.lex_to(h.byte((hi + 1).min(n)), settings.skip);
        }
        let first = (lo / CHECKPOINT_LINES).min(h.checkpoints.len().saturating_sub(1) as u32);
        let a = first * CHECKPOINT_LINES;
        let b = (hi + 1).min(n);
        h.built = (a, b);
        let (from, to) = (h.byte(a), h.byte(b));
        let scanned = scanner::Scanned { text: &h.text, code: std::mem::take(&mut h.code) };
        state.brackets.clear();
        state.arrows.clear();
        state.indents.clear();
        state.words.clear();
        state.doc_words.clear();
        state.backgrounds.clear();
        if !ready {
            if settings.indents {
                state.indents = scanner::scan_indents_from(&h.text[from..to], h.indent_unit, a, &settings.indent_ignore);
            }
            h.code = scanned.code;
            state.caret = None;
            state.scope = None;
            return;
        }
        let mut arrows = Vec::new();
        if settings.brackets {
            let open = h.checkpoints.get(first as usize).map_or(&[][..], |c| &c[..]);
            let mut run = scanner::scan_brackets_range(&scanned, settings.kinds_for(path), from, to, a, open, true);
            for br in &mut run.brackets {
                // Still open at the window's end, but closed further down.
                // Until the whole file is indexed it is assumed to close.
                if br.partner.is_none() && !br.outside && matches!(br.ch, '(' | '[' | '{' | '<') {
                    br.outside = !h.complete() || !h.unmatched.contains(&(br.range.start.line, br.range.start.character));
                }
            }
            state.brackets = run.brackets;
            arrows = arrow_words(settings, &run.arrows);
        }
        if settings.indents {
            state.indents = scanner::scan_indents_from(&h.text[from..to], h.indent_unit, a, &settings.indent_ignore);
        }
        if settings.variables {
            let occ = scanner::words_with_docs(&scanned, from, to, a, settings.var_docs);
            let colored = color_words(settings, path, &occ, &Default::default());
            Self::store_words(settings, WordSinks { words: &mut state.words, doc_words: &mut state.doc_words, backgrounds: &mut state.backgrounds }, &occ, colored);
        }
        state.arrows = arrows;
        h.code = scanned.code;
        match state.caret_pos {
            Some((l, c)) => {
                state.caret = scanner::bracket_at(&state.brackets, l, c);
                state.scope = scanner::scope_at(&state.brackets, l, c);
            }
            None => {
                state.caret = None;
                state.scope = None;
            }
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
            if line < a + quarter && a > 0 || line + quarter > b {
                state.window = (line.saturating_sub(WINDOW_LINES), line + WINDOW_LINES);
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
            state.window = (line.saturating_sub(WINDOW_LINES), line + WINDOW_LINES);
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
        if let (Some(state), Some(q)) = (self.files.get_mut(path), ranges.first()) {
            if let Some(h) = &state.huge {
                let (a, b) = h.built;
                let last = ranges.iter().map(|r| r.end.line).max().unwrap_or(q.end.line);
                if q.start.line < a || last >= b {
                    let mid = (q.start.line + last) / 2;
                    state.window = (mid.saturating_sub(WINDOW_LINES), mid + WINDOW_LINES);
                    Self::build_window(&settings, state, path);
                }
            }
        }
        let Some(state) = self.files.get(path) else { return Vec::new() };
        let key = |r: &Range| (r.start.line, r.start.character);
        let end = |r: &Range| (r.end.line, r.end.character);
        let mark = |range: Range, color: &str| {
            SyntaxMark::colored(range, color.to_string(), palette::light_of(color).map_or_else(|| darken(color, settings.light_darken), str::to_string))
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
                let color = settings.bracket_color(b);
                if settings.in_pair(&state.brackets, state.caret, i) {
                    let text = Self::pair_text(&settings, &color);
                    out.push(SyntaxMark::colored(b.range, text.clone(), text));
                } else {
                    out.push(mark(b.range, &color));
                }
            }
            let from = state.arrows.partition_point(|(r, _)| key(r) < lo);
            for (r, c) in state.arrows[from..].iter().take_while(|(r, _)| key(r) <= hi) {
                if end(r) <= hi {
                    out.push(mark(*r, c));
                }
            }
            let from = state.words.partition_point(|(r, _)| key(r) < lo);
            for (r, c) in &state.words[from..] {
                if key(r) > hi {
                    break;
                }
                if end(r) <= hi {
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
        self.settings = Some(Settings::load());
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
    }

    fn run_command(&mut self, id: &str, ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
        reset_index_budget();
        match id {
            "refresh" => {
                self.report.clear();
                match ctx.editor() {
                    Some(editor) => self.render(&editor.path()),
                    None => self.render_open(),
                }
                if let Some(fail) = self.report.iter().rev().find(|r| r.starts_with("FAILED")) {
                    return Ok(Some(format!("Rainbow Things: {fail}")));
                }
                Ok(Some("Rainbow Things refreshed.".into()))
            }
            "refresh-all" => {
                self.render_open();
                Ok(Some("Rainbow Things refreshed all editors.".into()))
            }
            "preview" => {
                // Pending settings are applied before a settings-page action
                // runs, so the sample opens with what is on screen.
                let lang = host::setting_string("previewLanguage").unwrap_or_else(|| "typescript".into());
                let (ext, text) = preview::sample(lang.trim());
                let project = ctx.project().ok_or_else(|| Error::Invalid("Open a project to preview Rainbow Things.".into()))?;
                let rel = format!(".openidea/rainbow-preview/preview.{ext}");
                if let Err(e) = project.write_file(&rel, text) {
                    // `project.write` is optional: send the user to grant it.
                    let _ = host::open_permissions();
                    return Err(Error::Failed(format!(
                        "Rainbow Things preview needs the optional project.write permission ({e:?}). Grant it in Settings › Plugins, then run Open Preview again."
                    )));
                }
                let root = project.root()?;
                let path = format!("{}/{rel}", root.trim_end_matches('/'));
                host::open_editor(&path, None)?;
                self.render_open();
                Ok(Some(format!("Rainbow Things preview: {rel}")))
            }
            "scope-highlight" | "scope-restrain" | "scope-clear" => {
                let mode = match id {
                    "scope-highlight" => 1,
                    "scope-restrain" => 2,
                    _ => 0,
                };
                // Running the same command again turns it off, like Esc.
                self.scope_mode = if self.scope_mode == mode { 0 } else { mode };
                self.settings();
                for state in self.files.values_mut() {
                    state.caret_published = None;
                }
                let paths: Vec<String> = self.files.keys().cloned().collect();
                for p in paths {
                    self.publish_caret(&p);
                }
                Ok(Some(match self.scope_mode {
                    1 => "Rainbow Things: scope highlighted (run again to clear).".into(),
                    2 => "Rainbow Things: outside of the scope dimmed (run again to clear).".into(),
                    _ => "Rainbow Things: scope highlight cleared.".into(),
                }))
            }
            "palettes" => Ok(Some(format!(
                "Palettes: {}, custom",
                palette::names().collect::<Vec<_>>().join(", ")
            ))),
            _ => Err(Error::NotFound(id.into())),
        }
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
                    st.window = (l.saturating_sub(WINDOW_LINES), l + WINDOW_LINES);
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
                    if let Some(editor) = ctx.editor().filter(|e| e.path() == *path) {
                        if let Some(r) = editor.selections().ok().and_then(|s| s.into_iter().next()) {
                            self.caret_moved(path, r.start.line, r.start.character);
                        }
                    }
                }
                Event::DocumentChanged(change) => {
                    let path = Self::resolve(change.project.as_deref(), &change.path);
                    self.render(&path);
                }
                Event::Other { kind, .. } if kind == "settings-changed" => {
                    self.settings = Some(Settings::load());
                    self.files.clear();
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
                    self.files.remove(data.trim_matches('"'));
                }
                _ => {}
            }
        }
    }
}

openidea_plugin::register_plugin!(RainbowThings, syntax_decorations);

#[cfg(test)]
mod tests;
