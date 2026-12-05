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
                // Running the same command again turns it off, like Esc.
                self.scope_mode = if self.scope_mode == mode { 0 } else { mode };
                self.reload_settings();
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

}
