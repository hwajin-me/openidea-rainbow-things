//! Styled decorations for static content, indentation and caret scopes.

use openidea_plugin::{DecorationColors, Position, Range, StyledDecoration};

use crate::palette::{self, color_for_depth, contrast_text, with_alpha};
use crate::{scanner, FileState, RainbowThings, MAX_ITEMS};
use crate::huge::window_around;
use crate::settings::{Reach, Settings};
use crate::state::VAR_BG_OPACITY;

/// Most occurrences of the caret's variable tinted at once (nearest first).
const SELECTED_CAP: usize = 2_000;

/// Construct one styled foreground/background decoration.
pub(crate) fn deco(range: Range, fg: Option<String>, bg: Option<String>) -> StyledDecoration {
    StyledDecoration {
        range,
        style: String::new(),
        hover: None,
        after: None,
        markdown_hover: None,
        colors: Some(DecorationColors { foreground: fg, background: bg }),
    }
}

/// A block's depth color: its bracket's, or by depth when neither brace
/// was scanned (a huge-file window inside the block).
fn block_color<'a>(settings: &'a Settings, state: &FileState, b: &crate::blocks::Block) -> Option<&'a str> {
    if settings.block_skip_top && b.parent == crate::blocks::NO_BLOCK && b.depth == 0 {
        return None;
    }
    if b.color == crate::blocks::NO_BLOCK {
        let pal = settings.kind_palettes[2].as_ref().unwrap_or(&settings.bracket_palette);
        return Some(crate::palette::color_for_depth(pal, settings.colors, b.depth as usize));
    }
    state.brackets.get(b.color as usize).filter(|br| settings.colored(br)).map(|br| settings.bracket_color_ref(br))
}

/// Resolve each color/opacity once; decoration strings are owned by the host API.
fn cached_tint<'a>(cache: &mut std::collections::HashMap<(&'a str, u32), (String, String)>, range: Range, color: &'a str, opacity: u32, foreground: bool) -> StyledDecoration {
    let pair = cache.entry((color, opacity)).or_insert_with(|| (color.to_owned(), with_alpha(color, opacity)));
    deco(range, foreground.then(|| pair.0.clone()), Some(pair.1.clone()))
}

/// A cheap fingerprint of decoration items (no string formatting).
pub(crate) fn digest(items: &[StyledDecoration]) -> u64 {
    let mut h = 0xcbf29ce484222325u64 ^ items.len() as u64;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x100000001b3);
    };
    for i in items {
        mix(((i.range.start.line as u64) << 32) | i.range.start.character as u64);
        mix(((i.range.end.line as u64) << 32) | i.range.end.character as u64);
        if let Some(c) = &i.colors {
            mix(c.background.as_deref().map_or(0, palette::hash));
            mix(c.foreground.as_deref().map_or(1, palette::hash));
        }
        mix(i.style.len() as u64);
    }
    h
}

/// Above this many background items only a window of lines is published.
const WINDOW_THRESHOLD: usize = 3_000;

impl RainbowThings {
    /// Static background items: everything that does not follow the caret.
    pub(crate) fn styled_items(settings: &Settings, state: &FileState, marked: bool, forced: bool) -> Vec<StyledDecoration> {
        let bracket_items = settings.brackets
            && (settings.bracket_bg_opacity > 0 || (!marked && (settings.fallback_opacity > 0 || forced)));
        let total = state.backgrounds.len()
            + state.indents.len()
            + if bracket_items { state.brackets.len() + state.arrows.len() } else { 0 }
            + if forced { state.words.len() } else { 0 }
            + state.doc_words.len()
            + Self::block_count(settings, state, None);
        // Large files: the editor slows down with tens of thousands of
        // backgrounds, so only lines around the caret get them. The window
        // is applied before any item is built or cloned.
        let window = (total > WINDOW_THRESHOLD).then(|| Self::fit_window(settings, state, bracket_items));
        let mut items = Self::all_static(settings, state, marked, forced, window);
        items.truncate(MAX_ITEMS - 16);
        items
    }

    /// Static block items (every block's fill and border bars) within lines
    /// `lo..=hi`, or the whole scan; bars are counted as an upper bound.
    fn block_count(settings: &Settings, state: &FileState, lines: Option<(u32, u32)>) -> usize {
        let b = &state.blocks;
        let fill = match lines {
            _ if settings.block_fill != Reach::All => 0,
            Some((lo, hi)) => b.fill_in(lo, hi).len(),
            None => b.fill.len(),
        };
        let bars = match lines {
            _ if settings.block_border != Reach::All => 0,
            Some((lo, hi)) => b.bars_in(lo, hi),
            None => b.bar_lines,
        };
        fill + bars
    }

    /// The state's window, narrowed around the caret until its items fit
    /// the host's per-file limit: a dense file then loses lines at both
    /// ends instead of everything below some point.
    fn fit_window(settings: &Settings, state: &FileState, bracket_items: bool) -> (u32, u32) {
        let count = |lo: u32, hi: u32| {
            let n = |starts: &dyn Fn(u32) -> usize| starts(hi + 1) - starts(lo);
            let mut c = Self::block_count(settings, state, Some((lo, hi)))
                + n(&|l| state.indents.partition_point(|b| b.range.start.line < l))
                + n(&|l| state.backgrounds.partition_point(|b| b.range.start.line < l))
                + n(&|l| state.doc_words.partition_point(|(r, _)| r.start.line < l));
            if bracket_items {
                c += n(&|l| state.brackets.partition_point(|b| b.range.start.line < l))
                    + n(&|l| state.arrows.partition_point(|(r, _)| r.start.line < l));
            }
            c
        };
        let (lo, hi) = state.window;
        let center = state.caret_pos.map_or(lo + (hi - lo) / 2, |(l, _)| l.clamp(lo, hi));
        let (mut up, mut down) = (center - lo, hi - center);
        while (up > 0 || down > 0) && count(center - up, center + down) > MAX_ITEMS - 16 {
            (up, down) = (up * 3 / 4, down * 3 / 4);
        }
        (center - up, center + down)
    }

    fn all_static(
        settings: &Settings,
        state: &FileState,
        marked: bool,
        forced: bool,
        window: Option<(u32, u32)>,
    ) -> Vec<StyledDecoration> {
        let inside = |r: &Range| window.is_none_or(|(lo, hi)| r.end.line >= lo && r.start.line <= hi);
        let mut items = Vec::new();
        let mut colors = std::collections::HashMap::new();
        let opacity = if settings.bracket_bg_opacity > 0 { settings.bracket_bg_opacity }
            else if !marked && (settings.fallback_opacity > 0 || forced) {
                if forced { settings.forced_tint } else { settings.fallback_opacity }
            } else { 0 };
        if settings.brackets && opacity > 0 {
            let from = window.map_or(0, |(lo, _)| state.brackets.partition_point(|b| b.range.start.line < lo));
            for b in &state.brackets[from..] {
                if window.is_some_and(|(_, hi)| b.range.start.line > hi) {
                    break;
                }
                if !inside(&b.range) || !settings.colored(b) {
                    continue;
                }
                if items.len() >= MAX_ITEMS - 16 { return items; }
                items.push(cached_tint(&mut colors, b.range, settings.bracket_color_ref(b), opacity, true));
            }
        }
        let lo = window.map_or(0, |(lo, _)| lo);
        let hi = window.map_or(u32::MAX, |(_, hi)| hi);
        if settings.brackets {
            // Arrows follow the brackets' look.
            let from = state.arrows.partition_point(|(r, _)| r.start.line < lo);
            for (r, c) in state.arrows[from..].iter().take_while(|(r, _)| r.start.line <= hi) {
                if items.len() >= MAX_ITEMS - 16 { return items; }
                if opacity > 0 { items.push(cached_tint(&mut colors, *r, c, opacity, true)); }
            }
        }
        if forced {
            // Where the editor's own highlighting paints over plugin text
            // colors, variables are also sent as styled text colors.
            let from = state.words.partition_point(|(r, _)| r.start.line < lo);
            for (r, c) in state.words[from..].iter().take_while(|(r, _)| r.start.line <= hi).take(MAX_ITEMS / 2) {
                // A faint tint too: the host drops text-only colors there.
                if items.len() >= MAX_ITEMS - 16 { return items; }
                items.push(cached_tint(&mut colors, *r, c, settings.forced_tint / 2, true));
            }
        }
        // Doc-comment parameters: a stronger tint, as the comment color hides
        // the text color in every language.
        let from = state.doc_words.partition_point(|(r, _)| r.start.line < lo);
        for (r, c) in state.doc_words[from..].iter().take_while(|(r, _)| r.start.line <= hi).take(MAX_ITEMS / 4) {
            // Saturated colors get two thirds of the tint, so the comment text
            // on top stays readable.
            let tint = if crate::palette::saturation(c) > 0.6 { settings.var_doc_tint * 2 / 3 } else { settings.var_doc_tint };
            if items.len() >= MAX_ITEMS - 16 { return items; }
            items.push(cached_tint(&mut colors, *r, c, tint, true));
        }
        Self::static_block_items(settings, state, (lo, hi), window.is_some(), &mut colors, &mut items);
        let from = window.map_or(0, |(lo, _)| state.indents.partition_point(|b| b.range.start.line < lo));
        for b in &state.indents[from..] {
            if window.is_some_and(|(_, hi)| b.range.start.line > hi) {
                break;
            }
            if items.len() >= MAX_ITEMS - 16 { return items; }
            let (color, opacity) = match (&settings.indent_error, b.partial) {
                (Some(err), true) => (err.as_str(), if settings.indent_error_opacity > 0 { settings.indent_error_opacity } else { settings.indent_opacity.max(40) }),
                _ => (color_for_depth(&settings.indent_palette, settings.colors, b.level), settings.indent_opacity),
            };
            let mut range = b.range;
            if settings.indent_line && !b.partial { range.end.character = range.start.character + 1; }
            items.push(cached_tint(&mut colors, range, color, opacity, false));
        }
        // Backgrounds are single-line and sorted by line.
        let from = window.map_or(0, |(lo, _)| state.backgrounds.partition_point(|d| d.range.start.line < lo));
        items.extend(
            state.backgrounds[from..]
                .iter()
                .take_while(|d| window.is_none_or(|(_, hi)| d.range.start.line <= hi))
                .filter(|d| inside(&d.range))
                .take((MAX_ITEMS - 16).saturating_sub(items.len()))
                .cloned(),
        );
        items
    }

    /// Every `{}` block's own fill region and border bars within lines
    /// `lo..=hi` (clipped to them when `clip`), in the block's depth color.
    fn static_block_items<'a>(
        settings: &'a Settings,
        state: &FileState,
        (lo, hi): (u32, u32),
        clip: bool,
        colors: &mut std::collections::HashMap<(&'a str, u32), (String, String)>,
        items: &mut Vec<StyledDecoration>,
    ) {
        let blocks = &state.blocks;
        let color = |b: &crate::blocks::Block| block_color(settings, state, b);
        if settings.block_fill == Reach::All {
            for (r, k) in &blocks.fill[blocks.fill_in(lo, hi)] {
                let Some(c) = color(&blocks.list[*k as usize]) else { continue };
                let mut r = *r;
                if clip {
                    // A segment can span far beyond the window.
                    r.start = r.start.max(Position::new(lo, 0));
                    r.end = r.end.min(Position::new(hi.saturating_add(1), 0));
                }
                if items.len() >= MAX_ITEMS - 16 { return; }
                items.push(cached_tint(colors, r, c, settings.block_fill_opacity, false));
            }
        }
        if settings.block_border == Reach::All {
            for k in blocks.overlapping(lo, hi) {
                let b = &blocks.list[k];
                let Some(c) = color(b) else { continue };
                if items.len() >= MAX_ITEMS - 16 { return; }
                Self::border_items(state, b.open, b.close, c, settings.block_border_opacity, false, (lo, hi), items);
            }
        }
    }

    /// Build the styled decoration for one indent block.
    pub(crate) fn indent_item(settings: &Settings, b: &scanner::IndentBlock) -> StyledDecoration {
        let bg = match (&settings.indent_error, b.partial) {
            (Some(err), true) => with_alpha(err, if settings.indent_error_opacity > 0 { settings.indent_error_opacity } else { settings.indent_opacity.max(40) }),
            _ => with_alpha(color_for_depth(&settings.indent_palette, settings.colors, b.level), settings.indent_opacity),
        };
        let mut range = b.range;
        if settings.indent_line && !b.partial {
            range.end = openidea_plugin::Position::new(range.start.line, range.start.character + 1);
        }
        deco(range, None, Some(bg))
    }

    /// A border around the scope: the pair gets a strong tint, a bar runs down
    /// the scope's column on every inner line, and both bracket lines are
    /// underlined (decorations have no box style). Bars are drawn on lines
    /// `lo..=hi` only, as a scope can span the whole file. Shared by the
    /// scope border and block borders.
    #[allow(clippy::too_many_arguments)]
    fn border_items(
        state: &FileState,
        open: Range,
        close: Range,
        color: &str,
        strength: u32,
        underline: bool,
        (lo, hi): (u32, u32),
        items: &mut Vec<StyledDecoration>,
    ) {
        let strong = with_alpha(color, strength);
        for r in [open, close].into_iter().filter(|r| underline && r.start != r.end) {
            let mut item = deco(r, None, Some(strong.clone()));
            item.style = "underline".into();
            items.push(item);
        }
        let (top, bottom) = (open.start.line, close.start.line);
        if bottom <= top + 1 {
            return;
        }
        let close_lead = state.line_info(bottom).map_or(0, |l| l.0);
        // A block closed below a huge-file window has an empty close at the
        // window's end: only its `{` gives the column.
        let col = if close.start == close.end { open.start.character } else { close_lead.min(open.start.character) };
        for line in (top + 1).max(lo)..bottom.min(hi.saturating_add(1)) {
            let Some((lead, blank, _)) = state.line_info(line) else { break };
            if blank || lead <= col {
                continue;
            }
            let start = openidea_plugin::Position::new(line, col);
            let end = openidea_plugin::Position::new(line, col + 1);
            items.push(deco(Range { start, end }, None, Some(strong.clone())));
        }
    }

    /// A tint over the inside of a pair (between `open` and `close`); shared
    /// by the scope highlight and the current block fill.
    fn fill_item(open: Range, close: Range, color: &str, opacity: u32, items: &mut Vec<StyledDecoration>) {
        let range = Range { start: open.end, end: close.start };
        if range.start < range.end {
            items.push(deco(range, None, Some(with_alpha(color, opacity))));
        }
    }

    /// The innermost `{}` block around the caret: its whole inside filled
    /// and/or its border, in its depth color. O(log n) per caret move.
    fn current_block_items(settings: &Settings, state: &FileState, items: &mut Vec<StyledDecoration>) {
        if settings.block_fill != Reach::Caret && settings.block_border != Reach::Caret {
            return;
        }
        let Some((line, col)) = state.caret_pos else { return };
        let Some(b) = state.blocks.at(Position::new(line, col)).map(|k| &state.blocks.list[k]) else { return };
        let Some(color) = block_color(settings, state, b) else { return };
        if settings.block_fill == Reach::Caret {
            Self::fill_item(b.open, b.close, color, settings.block_fill_opacity, items);
        }
        if settings.block_border == Reach::Caret {
            Self::border_items(state, b.open, b.close, color, settings.block_border_opacity, true, window_around(line), items);
        }
    }

    /// Background tints on every occurrence of the variable under the caret
    /// (variable background mode `selected`); looked up in the index built
    /// at scan time, so a caret move does no rescan.
    fn selected_var_items(settings: &Settings, state: &FileState, items: &mut Vec<StyledDecoration>) {
        if settings.var_bg != Reach::Caret {
            return;
        }
        let Some((line, col)) = state.caret_pos else { return };
        let sel = &state.var_sel;
        let mut colors = std::collections::HashMap::new();
        for &k in sel.selected(line, col, SELECTED_CAP) {
            let (r, _, c) = &sel.at[k as usize];
            items.push(cached_tint(&mut colors, *r, c, VAR_BG_OPACITY, false));
        }
    }

    /// Items that follow the caret: its bracket pair and the scope around it.
    pub(crate) fn caret_items(settings: &Settings, state: &FileState) -> Vec<StyledDecoration> {
        let mut items = Vec::new();
        Self::current_indent_items(settings, state, &mut items);
        Self::selected_var_items(settings, state, &mut items);
        if !settings.brackets {
            return items;
        }
        Self::current_block_items(settings, state, &mut items);
        // Bars only on the lines around the caret.
        let lines = state.caret_pos.map_or((0, u32::MAX), |(l, _)| window_around(l));
        if settings.scope
            && let Some(o) = state.scope
            && let Some(b) = state.brackets.get(o)
            && let Some(close) = b.partner.and_then(|p| state.brackets.get(p)) {
                let color = settings.bracket_color(b);
                if settings.scope_fill {
                    Self::fill_item(b.range, close.range, &color, settings.scope_opacity, &mut items);
                }
                if settings.scope_border {
                    Self::border_items(state, b.range, close.range, &color, settings.scope_border_strength, true, lines, &mut items);
                    if settings.scope_border_outer > 0 {
                        // The enclosing scopes' lines, fainter, nearest first.
                        let mut parent = b.scope_parent;
                        for _ in 0..4 {
                            if parent == u32::MAX { break; }
                            let i = parent as usize;
                            if o - i > 20_000 { break; }
                            parent = state.brackets[i].scope_parent;
                            let ob = &state.brackets[i];
                            let Some(partner) = ob.partner else { continue };
                            let oc = &state.brackets[partner];
                            let c = settings.bracket_color(ob);
                            Self::border_items(state, ob.range, oc.range, &c, settings.scope_border_outer, false, lines, &mut items);
                        }
                    }
                }
                if settings.scope_restrain {
                    // Dim everything outside the scope, like Rainbow Brackets' restrain.
                    let fg = with_alpha(&settings.scope_restrain_color, settings.scope_restrain_strength);
                    let last = state.line_count().saturating_sub(1);
                    let end = openidea_plugin::Position::new(last, state.line_info(last).map_or(0, |l| l.2));
                    let zero = openidea_plugin::Position::new(0, 0);
                    for r in [Range { start: zero, end: b.range.start }, Range { start: close.range.end, end }] {
                        if r.start != r.end {
                            let mut item = deco(r, Some(fg.clone()), None);
                            item.style = "muted".into();
                            items.push(item);
                        }
                    }
                }
            }
        if let Some(c) = state.caret.filter(|_| settings.match_caret) {
            Self::pair_items(settings, state, c, &mut items);
        }
        items
    }

    /// The indent block around the caret: the deepest indent level of the
    /// caret's line, on every line around it that has that level (blank
    /// lines do not break it), drawn stronger.
    fn current_indent_items(settings: &Settings, state: &FileState, items: &mut Vec<StyledDecoration>) {
        let Some((line, _)) = state.caret_pos else { return };
        if !settings.indents || settings.indent_current == 0 || state.indents.is_empty() {
            return;
        }
        let on = |l: u32| {
            let from = state.indents.partition_point(|b| b.range.start.line < l);
            state.indents[from..].iter().take_while(move |b| b.range.start.line == l).filter(|b| !b.partial)
        };
        let Some(level) = on(line).map(|b| b.level).max() else { return };
        let mut pick = |l: u32| -> bool {
            match on(l).find(|b| b.level == level) {
                Some(b) => {
                    let mut item = Self::indent_item(settings, b);
                    // A one-column guide, like IntelliJ's current indent guide.
                    item.range.end = openidea_plugin::Position::new(b.range.start.line, b.range.start.character + 1);
                    let color = color_for_depth(&settings.indent_palette, settings.colors, b.level);
                    item.colors = Some(DecorationColors { foreground: None, background: Some(with_alpha(color, settings.indent_current)) });
                    items.push(item);
                    true
                }
                None => state.line_info(l).is_some_and(|i| i.1),
            }
        };
        pick(line);
        let mut l = line;
        while l > 0 && line - l < 2000 && pick(l - 1) {
            l -= 1;
        }
        let last = state.line_count();
        let mut l = line + 1;
        while l < last && l - line < 2000 && pick(l) {
            l += 1;
        }
    }

    fn pair_items(settings: &Settings, state: &FileState, c: usize, items: &mut Vec<StyledDecoration>) {
        {
            let pair = [Some(c), state.brackets.get(c).and_then(|b| b.partner)];
            for b in pair.into_iter().flatten().filter_map(|i| state.brackets.get(i)) {
                let color = settings.bracket_color(b);
                let bg = if settings.match_inverse { color.clone() } else { with_alpha(&color, settings.match_tint) };
                // The editor's own matching-bracket background sits on top of
                // ours, so an underline in the bracket color marks the pair too.
                let mut item = deco(b.range, Some(Self::pair_text(settings, &color)), Some(bg));
                item.style = "underline".into();
                items.push(item);
            }
        }
    }

    /// Text color of the caret pair: the configured one, or black/white for contrast.
    pub(crate) fn pair_text(settings: &Settings, color: &str) -> String {
        if !settings.match_inverse {
            return color.to_string();
        }
        settings.match_text.clone().unwrap_or_else(|| contrast_text(color).into())
    }

}
