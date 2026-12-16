//! Event handling: caret, document, file and project lifecycle events.

use super::*;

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

/// Closed files whose state may linger (missed close events) before a
/// file open prunes every state the host has no editor for.
const STALE_SLACK: usize = 8;

impl RainbowThings {
    /// Index a piece more of each huge file; once one is fully indexed its
    /// window is rebuilt, so brackets that never close get the error color.
    pub(crate) fn continue_indexing(&mut self) {
        let settings = self.current_settings();
        let mut done = Vec::new();
        for (path, st) in self.files.iter_mut() {
            if let Some(h) = st.huge.as_mut() {
                let settings = crate::with_scope_mode(&settings, self.scope_modes.get(path).copied());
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

    pub(crate) fn handle(&mut self, events: &[Event], ctx: &Invocation) {
        // A reactivated plugin (after idle reclaim) has no caret yet: take
        // it from the focused editor, so a huge file's window is built where
        // the user is, not at the top.
        if let Some(ed) = ctx.editor() {
            let path = ed.path();
            // Asked only while the caret is unknown: this runs on every
            // batch, and a caret move is one.
            if self.files.get(&path).is_none_or(|st| st.caret_pos.is_none())
                && let Some(r) = ed.selections().ok().and_then(|s| s.into_iter().next()) {
                let st = self.files.entry(path).or_default();
                st.caret_pos = Some((r.start.line, r.start.character));
                st.window = window_around(r.start.line);
            }
        }
        // Open editors, fetched at most once per batch (a checkout can bring
        // thousands of changes for unopened files).
        let mut open: Option<Vec<String>> = None;
        for event in events {
            match event {
                Event::FileOpened(path) => {
                    // A missed or ambiguous close event would keep a closed
                    // file's state for the whole session: past a few extra
                    // files, drop every file the host no longer has open.
                    // An empty list (host error) proves nothing: keep everything.
                    if self.files.len() > STALE_SLACK {
                        let editors = open.get_or_insert_with(|| host::open_editors().map(|e| e.into_iter().map(|e| e.path).collect()).unwrap_or_default());
                        if !editors.is_empty() && self.files.len() > editors.len() + STALE_SLACK {
                            let stale: Vec<String> = self.files.keys().filter(|p| *p != path && !editors.contains(p)).cloned().collect();
                            for p in stale {
                                self.forget(&p);
                            }
                        }
                    }
                    // A new editor has no decorations to clear. Reuse
                    // activation's digests for the first open only. Later
                    // opens must resend even if a close event was missed.
                    let st = self.files.entry(path.clone()).or_default();
                    if !std::mem::take(&mut st.activation_rendered) {
                        let empty = (st.text_hash == 0).then(|| digest(&[]));
                        st.published = empty;
                        st.caret_published = empty;
                        st.prime_published = empty;
                    }
                    self.render(path);
                    // The caret may already sit on a bracket (opened at a line).
                    if let Some(editor) = ctx.editor().filter(|e| e.path() == *path)
                        && let Some(r) = editor.selections().ok().and_then(|s| s.into_iter().next()) {
                        self.caret_moved(path, r.start.line, r.start.character);
                    }
                }
                Event::DocumentChanged(change) => {
                    let editor_path = ctx.editor().map(|e| e.path());
                    let fallback_root = ctx.project().and_then(|p| p.root().ok());
                    let root = change.project.as_deref().or(fallback_root.as_deref());
                    let Some(path) = Self::resolve(root, &change.path, editor_path.as_deref()) else { continue };
                    // Only open editors: a background change (checkout,
                    // refactoring) must not leave state for unopened files.
                    let is_open = |open: &mut Option<Vec<String>>| {
                        open.get_or_insert_with(|| host::open_editors().map(|e| e.into_iter().map(|e| e.path).collect()).unwrap_or_default())
                            .contains(&path)
                    };
                    if self.files.contains_key(&path) || is_open(&mut open) {
                        if self.current_settings().scope_clear_on_edit && self.scope_modes.remove(&path).is_some()
                            && let Some(st) = self.files.get_mut(&path)
                        {
                            st.caret_published = None;
                        }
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
                    // A focused editor keeps its decorations: resending an
                    // unchanged set (right after the open event) made it blink.
                    self.render(path);
                }
                Event::Other { kind, data } if kind == "file-closed" => {
                    let raw = serde_json::from_str::<String>(data).unwrap_or_else(|_| data.trim_matches('"').to_string());
                    // Windows paths may use `\` and a drive (`C:/…`).
                    let norm = |p: &str| p.replace('\\', "/");
                    let raw = norm(&raw);
                    let b = raw.as_bytes();
                    let absolute = raw.starts_with('/') || b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/';
                    if absolute {
                        let hit = self.files.keys().find(|p| norm(p) == raw).cloned();
                        self.forget(hit.as_deref().unwrap_or(&raw));
                    } else {
                        // A project-relative path: forget the file only when
                        // exactly one open file ends with it (two projects
                        // can both hold `src/lib.rs`).
                        let tail = format!("/{raw}");
                        let mut hits = self.files.keys().filter(|p| norm(p).ends_with(&tail));
                        if let (Some(p), None) = (hits.next(), hits.next()) {
                            let p = p.clone();
                            self.forget(&p);
                        }
                    }
                }
                Event::ProjectClosed(root) => {
                    let prefix = format!("{}/", root.replace('\\', "/").trim_end_matches('/'));
                    let inside = |p: &String| p.replace('\\', "/").starts_with(&prefix);
                    self.files.retain(|p, _| !inside(p));
                    self.marked.retain(|p| !inside(p));
                    self.scope_modes.retain(|p, _| !inside(p));
                }
                _ => {}
            }
        }
    }
}

openidea_plugin::register_plugin!(RainbowThings, syntax_decorations);
