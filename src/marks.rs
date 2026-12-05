//! Syntax marks for host decoration requests (variables, brackets, arrows).

use super::*;

impl RainbowThings {
    /// Text-color marks inside the requested ranges.
    pub(crate) fn marks(&mut self, path: &str, version: u64, ranges: &[Range]) -> Vec<SyntaxMark> {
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
            let first = ranges.iter().map(|r| r.start.line).min().unwrap_or(q.start.line);
            let last = ranges.iter().map(|r| r.end.line).max().unwrap_or(q.end.line);
            // A byte span (very long lines) covers only part of its lines:
            // rebuilt only once none of the requested lines has it.
            let rebuild = if h.span.is_some() { last < a || first >= b } else { q.start.line < a || last >= b };
            if rebuild {
                let mid = (q.start.line + last) / 2;
                let caret = state.caret_pos.map(|(l, c)| Position::new(l, c)).filter(|p| (first..=last).contains(&p.line));
                state.window = window_around(caret.map_or(mid, |p| p.line));
                if let Some(h) = &mut state.huge {
                    h.focus = caret.is_none().then(|| Position::new(mid, 0));
                }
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
}
