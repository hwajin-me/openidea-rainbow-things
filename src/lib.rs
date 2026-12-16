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

mod blocks;
mod commands;
mod events;
mod marks;
mod publish;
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
use openidea_plugin::{Error, Event, EventKind, Invocation, Plugin, Position, Range};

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
/// Text colors for the first visible lines until the host asks for syntax
/// marks (see `render::prime`); emptied once the file is marked.
const PRIME_SET: &str = "rainbow-things-prime";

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
    /// Per-file scope style toggled by a command (Rainbow Brackets' ⌘-click
    /// highlight / ⌥-click restrain, or openidea-scope-highlight's per-file
    /// scope commands): 1 highlight + border, 2 restrain.
    scope_modes: HashMap<String, u8>,
    /// When `settings` was last read from the host.
    settings_loaded: Option<std::time::Instant>,
    /// A mark request's version matched the document's own version, so
    /// versions read with the text can stand in for request versions.
    versions_known: bool,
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

    /// Read settings from the host now.
    fn reload_settings(&mut self) -> Rc<Settings> {
        let s = Rc::new(Settings::load());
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

    /// Settings for `path`, applying any per-file command-toggled scope mode.
    pub(crate) fn settings_for_path(&mut self, path: &str) -> Rc<Settings> {
        let base = self.current_settings();
        with_scope_mode(&base, self.scope_modes.get(path).copied())
    }

    /// Re-publish when the caret settles on a different bracket.
    fn caret_moved(&mut self, path: &str, line: u32, col: u32) {
        let settings = self.settings_for_path(path);
        // A long file's static items are windowed around the caret, so its
        // window must follow even when no caret feature is on.
        let windowed = self.files.get(path).is_some_and(|s| s.huge.is_some() || s.line_count() > 2 * WINDOW_LINES || s.published_window.is_some());
        let indent_follows = settings.indents && (settings.indent_current > 0 || settings.indent_selected);
        let extras = settings.caret_extras();
        // Marks that arrived since the last publish: republish once, so the
        // prime set is emptied even with every caret feature off.
        let mark_sync = self.files.get(path).is_some_and(|s| s.published_marked != self.marked.contains(path));
        if !mark_sync && !windowed && !indent_follows && !extras && !settings.scope && (!settings.brackets || !settings.match_caret) {
            if let Some(state) = self.files.get_mut(path) {
                state.caret_pos = Some((line, col));
            }
            return;
        }
        // No state, or only the caret kept for it (a reactivated plugin):
        // scan first.
        if self.files.get(path).is_none_or(|s| s.text_hash == 0) {
            self.render(path);
        }
        let Some(state) = self.files.get_mut(path) else { return };
        let was_in_comment = state.caret_pos.is_some_and(|(l, c)| state.in_comment(l, c));
        state.caret_pos = Some((line, col));
        let comment_changed = was_in_comment != state.in_comment(line, col);
        let mut rebuilt = false;
        if let Some(h) = &mut state.huge {
            let (a, b) = h.built;
            let quarter = WINDOW_LINES / 2;
            // Near the end of the file the window cannot grow further, so
            // only rebuild there while indexing is still catching up.
            let below_end = b < h.lines() || h.pending;
            let p = Position::new(line, col);
            // A moved caret takes over from a scrolled-to focus.
            let focused = h.focus.take().is_some();
            let rebuild = match h.span {
                // A byte span follows the caret along its line.
                Some((from, to)) => focused || p < from || p > to,
                None => line < a + quarter && a > 0 || (line + quarter > b && below_end),
            };
            if rebuild {
                state.window = window_around(line);
                Self::build_window(&settings, state, path);
                rebuilt = true;
            }
        }
        let now = scanner::bracket_at(&state.brackets, line, col);
        let scope = scanner::scope_at(&state.brackets, line, col);
        let tag_scope = scanner::tag_scope_at(&state.tag_pairs, line, col);
        let (lo, hi) = state.window;
        let quarter = WINDOW_LINES / 2;
        // A dense file's static set covers only the window it fitted in.
        let near_edge = state.published_window.is_some_and(|(a, b)| {
            let q = (b - a) / 4;
            line < a + q && a > 0 || line + q > b && b + 1 < state.line_count()
        });
        let shift = line < lo + quarter && lo > 0 || line + quarter > hi || near_edge;
        // The current-indent guide follows every line change; the caret
        // publish is skipped anyway when its items did not change.
        if !rebuilt
            && !shift
            && !indent_follows
            && !extras
            && now == state.caret
            && scope == state.scope
            && tag_scope == state.tag_scope
            && !comment_changed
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
        state.tag_scope = tag_scope;
        if remark {
            self.publish(path);
        }
        self.publish_caret(path);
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

    /// Drop everything kept for a closed file.
    fn forget(&mut self, path: &str) {
        self.files.remove(path);
        self.marked.remove(path);
        self.scope_modes.remove(path);
    }

    /// Resolve a possibly project-relative event path to an absolute path,
    /// handling Windows separators/drive prefixes and rejecting `..` segments.
    fn resolve(project: Option<&str>, path: &str, editor: Option<&str>) -> Option<String> {
        let norm = |s: &str| s.replace('\\', "/");
        let is_abs = |s: &str| {
            s.starts_with('/')
                || (s.as_bytes().get(1) == Some(&b':')
                    && s.as_bytes()[0].is_ascii_alphabetic()
                    && s.as_bytes().get(2) == Some(&b'/'))
        };
        let event = norm(path);
        if is_abs(&event) {
            return Some(event);
        }
        if event.split('/').any(|part| part == "..") {
            return None;
        }
        let root = project.map(norm).map(|r| r.trim_end_matches('/').to_owned());
        let ed = editor.map(norm).filter(|e| {
            is_abs(e)
                && e.len() > event.len()
                && e.ends_with(&event)
                && e.as_bytes()[e.len() - event.len() - 1] == b'/'
        });
        match (root, ed) {
            (Some(root), Some(ed)) => {
                let inside = ed == root || (ed.len() > root.len() && ed.starts_with(&root) && ed.as_bytes()[root.len()] == b'/');
                Some(if inside { format!("{root}/{event}") } else { ed })
            }
            (Some(root), None) => Some(format!("{root}/{event}")),
            (None, Some(ed)) => Some(ed),
            (None, None) => Some(event),
        }
    }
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
        settings::clear_reset_snapshot();
        self.reload_settings();
        let events = host::subscribe(EventKind::FileOpened).is_ok();
        let _ = host::subscribe(EventKind::FileClosed);
        let _ = host::subscribe(EventKind::SettingsChanged);
        let _ = host::subscribe(EventKind::CaretMoved);
        let _ = host::subscribe(EventKind::EditorFocused);
        let _ = host::subscribe(EventKind::ProjectClosed);
        let _ = host::subscribe_paths("document-changed", &["**/*"]);
        // Ticks keep indexing huge files while the editor is idle.
        if events {
            let _ = host::subscribe(EventKind::Scheduled);
        }
        self.render_open();
        // Activation can run for a file already in the editor list just
        // before the corresponding FileOpened notification arrives.
        for state in self.files.values_mut() {
            state.activation_rendered = true;
        }
        Ok(())
    }

    fn deactivate(&mut self) {
        let _ = host::clear_decorations(SET);
        let _ = host::clear_decorations(CARET_SET);
        let _ = host::clear_decorations(PRIME_SET);
        self.files.clear();
        self.marked.clear();
        self.scope_modes.clear();
        settings::clear_reset_snapshot();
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

/// `base` with a command-toggled scope mode applied (1 highlight, 2 restrain).
fn with_scope_mode(base: &Rc<Settings>, mode: Option<u8>) -> Rc<Settings> {
    let Some(mode @ (1 | 2)) = mode else { return Rc::clone(base) };
    let mut s = (**base).clone();
    s.scope = true;
    s.scope_fill = mode == 1;
    s.scope_restrain = mode == 2;
    s.scope_border &= mode == 1;
    Rc::new(s)
}

#[cfg(test)]
mod tests;
