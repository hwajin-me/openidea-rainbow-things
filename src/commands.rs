//! Command dispatch for refresh, previews and scope highlighting.

use openidea_plugin::{host, Error, Invocation};

use crate::huge::reset_index_budget;
use crate::{palette, preview, RainbowThings};

impl RainbowThings {
    /// Dispatch refresh, preview, scope and palette commands.
    pub(super) fn command(&mut self, id: &str, ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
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
                // Per-file independent scope mode (split editors stay independent).
                let focused = ctx.editor().map(|e| e.path());
                let targets: Vec<String> = if mode == 0 {
                    // Clear: clear the focused file if it has a command scope,
                    // otherwise clear all active command scopes.
                    match focused {
                        Some(p) if self.scope_modes.contains_key(&p) => vec![p],
                        _ => self.scope_modes.keys().cloned().collect(),
                    }
                } else if let Some(p) = focused {
                    vec![p]
                } else {
                    self.files.keys().cloned().collect()
                };
                let mut active = 0u8;
                for p in &targets {
                    let cur = self.scope_modes.get(p).copied().unwrap_or(0);
                    // Running the same command again turns it off, like Esc.
                    let next = if mode == 0 || cur == mode { 0 } else { mode };
                    if next == 0 {
                        self.scope_modes.remove(p);
                    } else {
                        self.scope_modes.insert(p.clone(), next);
                    }
                    active = next;
                }
                if let Some(editor) = ctx.editor()
                    && let Some(r) = editor.selections().ok().and_then(|s| s.into_iter().next())
                {
                    let ep = editor.path();
                    if !self.files.contains_key(&ep) {
                        self.scan(&ep, None);
                    }
                    if let Some(state) = self.files.get_mut(&ep)
                        && state.caret_pos.is_none()
                    {
                        state.caret_pos = Some((r.start.line, r.start.character));
                    }
                }
                let base_settings = self.current_settings();
                for p in &targets {
                    // If a tag-extension file was scanned while scope & tagNames
                    // were both off, rescan it now so paired tag scopes are ready.
                    let ext = crate::settings::file_ext(p);
                    if active != 0
                        && base_settings.tag_extensions.contains(&ext)
                        && self.files.get(p).is_some_and(|st| st.tag_pairs.is_empty())
                    {
                        if let Some(st) = self.files.get_mut(p) {
                            st.text_hash = 0;
                        }
                        self.scan(p, None);
                    }
                    if let Some(state) = self.files.get_mut(p) {
                        if let Some((l, c)) = state.caret_pos {
                            state.scope = crate::scanner::scope_at(&state.brackets, l, c);
                            state.tag_scope = crate::scanner::tag_scope_at(&state.tag_pairs, l, c);
                        }
                        state.caret_published = None;
                    }
                    self.publish_caret(p);
                }
                Ok(Some(match active {
                    1 => "Rainbow Things: scope highlighted (run again to clear).".into(),
                    2 => "Rainbow Things: outside of the scope dimmed (run again to clear).".into(),
                    _ => "Rainbow Things: scope highlight cleared.".into(),
                }))
            }
            "reset-defaults" => {
                crate::settings::capture_reset_snapshot();
                self.scope_modes.clear();
                self.reload_settings();
                for st in self.files.values_mut() {
                    let (caret_pos, window) = (st.caret_pos, st.window);
                    *st = crate::state::FileState { caret_pos, window, ..crate::state::FileState::default() };
                }
                self.marked.clear();
                self.render_open();
                Ok(Some("Rainbow Things reset to default settings.".into()))
            }
            "palettes" => Ok(Some(format!(
                "Palettes: {}, generated, custom",
                palette::names().collect::<Vec<_>>().join(", ")
            ))),
            _ => Err(Error::NotFound(id.into())),
        }
    }

}
