//! Publishing styled decorations: static items and caret/scope items.

use super::*;

impl RainbowThings {
    pub(crate) fn publish_caret(&mut self, path: &str) {
        let settings = self.settings_for_path(path);
        let ext = crate::settings::file_ext(path);
        let Some(state) = self.files.get_mut(path) else { return };
        let forced = !crate::settings::is_prose_ext(&ext)
            && (settings.bg_extensions.iter().any(|e| e == "*" || *e == ext) || state.huge.is_some());
        let items = Self::caret_items(&settings, state, forced);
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

    pub(crate) fn publish(&mut self, path: &str) {
        let settings = self.current_settings();
        let Some(state) = self.files.get(path) else { return };
        let ext = crate::settings::file_ext(path);
        // Huge files get no syntax marks (the host turns code insight off),
        // so their brackets are always shown as tints.
        let forced = !crate::settings::is_prose_ext(&ext)
            && (settings.bg_extensions.iter().any(|e| e == "*" || *e == ext)
                || self.files.get(path).is_some_and(|s| s.huge.is_some()));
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

    pub(crate) fn render(&mut self, path: &str) {
        if self.scan(path, None) {
            self.publish(path);
            self.publish_caret(path);
        }
    }
}
