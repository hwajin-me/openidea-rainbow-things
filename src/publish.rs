//! Publishing styled decorations: static items and caret/scope items.

use super::*;

impl RainbowThings {
    pub(crate) fn publish_caret(&mut self, path: &str) {
        let settings = self.settings_for_path(path);
        let ext = crate::settings::file_ext(path);
        let Some(state) = self.files.get_mut(path) else { return };
        let forced = !crate::settings::is_prose_ext(&ext) && (state.huge.is_some() || crate::settings::tints_brackets(&ext));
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
        self.publish_prime(path);
        let settings = self.current_settings();
        let Some(state) = self.files.get(path) else { return };
        let ext = crate::settings::file_ext(path);
        // Huge files get no syntax marks (the host turns code insight off),
        // so their brackets are always shown as tints.
        let forced = !crate::settings::is_prose_ext(&ext) && (state.huge.is_some() || crate::settings::tints_brackets(&ext));
        let marked = self.marked.contains(path) && !forced;
        let (items, window) = Self::styled_items(&settings, state, marked, forced);
        let n = items.len();
        let digest = digest(&items);
        if state.published == Some(digest) {
            // Same items: only record the mark state, so caret moves stop
            // re-checking a set that cannot change.
            let now_marked = self.marked.contains(path);
            if let Some(state) = self.files.get_mut(path) {
                state.published_marked = now_marked;
            }
            return;
        }
        match host::set_styled_decorations(path, SET, &items) {
            Ok(()) => {
                if let Some(state) = self.files.get_mut(path) {
                    state.published_marked = self.marked.contains(path);
                    state.published = Some(digest);
                    state.published_window = window;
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

    /// Bracket/variable text colors for the first lines in view, until the
    /// host's marks take over. Only sent while the file is unmarked, and
    /// emptied (once) after: never during a mark request.
    pub(crate) fn publish_prime(&mut self, path: &str) {
        let settings = self.settings_for_path(path);
        let ext = crate::settings::file_ext(path);
        let marked = self.marked.contains(path);
        let Some(state) = self.files.get_mut(path) else { return };
        let skip = marked || crate::settings::is_prose_ext(&ext) || state.huge.is_some()
            || crate::settings::tints_brackets(&ext) || settings.bracket_bg_opacity > 0;
        // `None` after a settings change or refresh: an old set may still
        // be shown, so an empty one is sent once.
        if skip && state.prime_published == Some(digest(&[])) {
            return;
        }
        let items = if skip { Vec::new() } else { Self::prime_items(&settings, state) };
        let d = digest(&items);
        if state.prime_published == Some(d) {
            return;
        }
        match host::set_styled_decorations(path, PRIME_SET, &items) {
            Ok(()) => state.prime_published = Some(d),
            Err(e) => {
                state.prime_published = None;
                host::log(LogLevel::Warn, &format!("rainbow-things: prime set for {path} failed: {e:?}"));
            }
        }
    }

    pub(crate) fn render(&mut self, path: &str) {
        if self.scan(path, None) {
            self.publish(path);
            self.publish_caret(path);
        }
    }
}
