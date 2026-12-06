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

/// The column of a pair's border bar: the `}` line's indent or the `{`
/// column, whichever is further left (only the `{` when the `}` lies
/// beyond a huge-file window).
fn bar_col(state: &FileState, open: Range, close: Range) -> u32 {
    if close.start == close.end {
        return open.start.character;
    }
    state.line_info(close.start.line).map_or(0, |l| l.0).min(open.start.character)
}

/// Emit the parts of columns `from..to` of `line` that no hole covers.
/// `holes` are ranges sorted by start that already carry a background, so
/// a fill never stacks on them. Returns false once `emit` asks to stop.
fn cut_line(line: u32, from: u32, to: u32, holes: &[Range], emit: &mut impl FnMut(Range) -> bool) -> bool {
    let at = |a: u32, b: u32| Range { start: Position::new(line, a), end: Position::new(line, b) };
    let reach = |h: &Range| if h.end.line > line { to } else { h.end.character };
    let i = holes.partition_point(|h| h.start < Position::new(line, from));
    // Holes are (nearly always) disjoint: only the one just before `from`
    // can cover it.
    let mut cur = from;
    if let Some(h) = i.checked_sub(1).map(|k| &holes[k]).filter(|h| h.end > Position::new(line, from)) {
        cur = cur.max(reach(h));
    }
    for h in &holes[i..] {
        if h.start.line > line || h.start.character >= to {
            break;
        }
        if h.start.character > cur && !emit(at(cur, h.start.character)) {
            return false;
        }
        cur = cur.max(reach(h));
    }
    cur >= to || emit(at(cur, to))
}

/// One fill item per line of `seg` within lines `lo..=hi`: from the line's
/// text start (never over its indentation, nor left of the pair's `col`) to
/// the line's end, the first line from the segment start and the last up to
/// its end. Blank lines get nothing; holes are cut out. O(lines).
fn fill_lines(state: &FileState, seg: Range, col: u32, (lo, hi): (u32, u32), holes: &[Range], emit: &mut impl FnMut(Range) -> bool) -> bool {
    for line in seg.start.line.max(lo)..=seg.end.line.min(hi) {
        let Some((lead, blank, len)) = state.line_info(line) else { break };
        if blank {
            continue;
        }
        let mut from = lead.max(col);
        if line == seg.start.line {
            from = from.max(seg.start.character);
        }
        let to = if line == seg.end.line { seg.end.character.min(len) } else { len };
        if from < to && !cut_line(line, from, to, holes, emit) {
            return false;
        }
    }
    true
}

/// Sorted ranges of `items` (to cut fills around them).
fn ranges_of(items: &[StyledDecoration]) -> Vec<Range> {
    let mut v: Vec<Range> = items.iter().map(|i| i.range).collect();
    v.sort_unstable_by_key(|r| r.start);
    v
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
            + Self::block_count(settings, state, None)
            // A fill item can be split in two around each of these.
            + if settings.block_fill == Reach::All {
                state.backgrounds.len() + state.doc_words.len() + if bracket_items { state.brackets.len() + state.arrows.len() } else { 0 }
            } else { 0 };
        // Large files: the editor slows down with tens of thousands of
        // backgrounds, so only lines around the caret get them. The window
        // is applied before any item is built or cloned.
        let window = (total > WINDOW_THRESHOLD).then(|| Self::fit_window(settings, state, bracket_items));
        let mut items = Self::all_static(settings, state, marked, forced, window);
        items.truncate(MAX_ITEMS - 16);
        items
    }

    /// Static block items (every block's per-line fill and border bars)
    /// within lines `lo..=hi`, or the whole scan, as upper bounds.
    fn block_count(settings: &Settings, state: &FileState, lines: Option<(u32, u32)>) -> usize {
        let b = &state.blocks;
        let fill = match lines {
            _ if settings.block_fill != Reach::All => 0,
            Some((lo, hi)) => b.fill_lines_in(lo, hi),
            None => b.fill_lines,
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
            let mut holes = n(&|l| state.backgrounds.partition_point(|b| b.range.start.line < l))
                + n(&|l| state.doc_words.partition_point(|(r, _)| r.start.line < l));
            if bracket_items {
                holes += n(&|l| state.brackets.partition_point(|b| b.range.start.line < l))
                    + n(&|l| state.arrows.partition_point(|(r, _)| r.start.line < l));
            }
            // Fills are split around these items: one more piece each.
            let split = if settings.block_fill == Reach::All { holes } else { 0 };
            Self::block_count(settings, state, Some((lo, hi)))
                + n(&|l| state.indents.partition_point(|b| b.range.start.line < l))
                + holes
                + split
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
        // Fills go around every background already there (bracket tints,
        // doc parameters, variable and tag backgrounds): one layer per cell.
        let holes = if settings.block_fill == Reach::All {
            let from = state.backgrounds.partition_point(|d| d.range.start.line < lo);
            let mut v: Vec<Range> = items.iter().map(|i| i.range).collect();
            v.extend(state.backgrounds[from..].iter().take_while(|d| d.range.start.line <= hi).map(|d| d.range));
            v.sort_unstable_by_key(|r| r.start);
            v
        } else {
            Vec::new()
        };
        let bars = Self::static_block_items(settings, state, (lo, hi), &holes, &mut colors, &mut items);
        let from = window.map_or(0, |(lo, _)| state.indents.partition_point(|b| b.range.start.line < lo));
        for b in &state.indents[from..] {
            if window.is_some_and(|(_, hi)| b.range.start.line > hi) {
                break;
            }
            // With no base tint, selected indents come only with the caret items; mixed
            // indentation errors stay visible everywhere.
            if settings.indent_selected && !settings.indent_base && !b.partial {
                continue;
            }
            let (color, opacity) = match (&settings.indent_error, b.partial) {
                (Some(err), true) => (err.as_str(), if settings.indent_error_opacity > 0 { settings.indent_error_opacity } else { settings.indent_opacity.max(40) }),
                _ => (color_for_depth(&settings.indent_palette, settings.colors, b.level), settings.indent_opacity),
            };
            let mut range = b.range;
            if settings.indent_line && !b.partial { range.end.character = range.start.character + 1; }
            // A block border bar takes its cell from the indent tint: the
            // two layers would paint a darker strip.
            let ok = cut_line(range.start.line, range.start.character, range.end.character, &bars, &mut |r| {
                if items.len() >= MAX_ITEMS - 16 { return false; }
                items.push(cached_tint(&mut colors, r, color, opacity, false));
                true
            });
            if !ok { return items; }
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

    /// Every `{}` block's own fill region (one item per line, clipped to
    /// lines `lo..=hi`, cut around `holes`) and border bars, in the block's
    /// depth color. Returns the bar cells, sorted, so indent tints leave
    /// them out.
    fn static_block_items<'a>(
        settings: &'a Settings,
        state: &FileState,
        (lo, hi): (u32, u32),
        holes: &[Range],
        colors: &mut std::collections::HashMap<(&'a str, u32), (String, String)>,
        items: &mut Vec<StyledDecoration>,
    ) -> Vec<Range> {
        let blocks = &state.blocks;
        let color = |b: &crate::blocks::Block| block_color(settings, state, b);
        if settings.block_fill == Reach::All {
            for (r, k) in &blocks.fill[blocks.fill_in(lo, hi)] {
                let b = &blocks.list[*k as usize];
                let Some(c) = color(b) else { continue };
                let col = bar_col(state, b.open, b.close);
                let ok = fill_lines(state, *r, col, (lo, hi), holes, &mut |r| {
                    if items.len() >= MAX_ITEMS - 16 { return false; }
                    items.push(cached_tint(colors, r, c, settings.block_fill_opacity, false));
                    true
                });
                if !ok { return Vec::new(); }
            }
        }
        if settings.block_border != Reach::All {
            return Vec::new();
        }
        let mut bars = Vec::new();
        for k in blocks.overlapping(lo, hi) {
            let b = &blocks.list[k];
            let Some(c) = color(b) else { continue };
            if items.len() + bars.len() >= MAX_ITEMS - 16 { break; }
            Self::border_items(state, b.open, b.close, c, settings.block_border_opacity, false, (lo, hi), &mut bars);
        }
        // Blocks sharing a column (`{{`) share bar cells: one bar each.
        bars.sort_by_key(|i| i.range.start);
        bars.dedup_by_key(|i| i.range.start);
        bars.truncate((MAX_ITEMS - 16).saturating_sub(items.len()));
        let cells = bars.iter().map(|i| i.range).collect();
        items.extend(bars);
        cells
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
        let col = bar_col(state, open, close);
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

    /// A tint over the inside of a pair (between `open` and `close`), one
    /// item per line from each line's text start, on lines `lines` only and
    /// cut around `holes`; shared by the scope highlight and the current
    /// block fill.
    #[allow(clippy::too_many_arguments)]
    fn fill_item(state: &FileState, open: Range, close: Range, color: &str, opacity: u32, lines: (u32, u32), holes: &[Range], items: &mut Vec<StyledDecoration>) {
        let bg = with_alpha(color, opacity);
        let col = bar_col(state, open, close);
        let seg = Range { start: open.end, end: close.start };
        if seg.start < seg.end {
            fill_lines(state, seg, col, lines, holes, &mut |r| {
                items.push(deco(r, None, Some(bg.clone())));
                true
            });
        }
    }

    /// Ranges caret-set fills go around: the caret set's backgrounds so far
    /// (selected variables), the caret pair and the static tints in text on
    /// lines `lo..=hi`; sorted.
    fn caret_holes(settings: &Settings, state: &FileState, caret_items: &[StyledDecoration], (lo, hi): (u32, u32), forced: bool) -> Vec<Range> {
        let mut v = ranges_of(caret_items);
        if settings.match_caret && let Some(c) = state.caret {
            let pair = [Some(c), state.brackets.get(c).and_then(|b| b.partner)];
            v.extend(pair.into_iter().flatten().filter_map(|i| state.brackets.get(i)).map(|b| b.range));
        }
        let from = state.backgrounds.partition_point(|d| d.range.start.line < lo);
        v.extend(state.backgrounds[from..].iter().take_while(|d| d.range.start.line <= hi).map(|d| d.range));
        let from = state.doc_words.partition_point(|(r, _)| r.start.line < lo);
        v.extend(state.doc_words[from..].iter().take_while(|(r, _)| r.start.line <= hi).map(|(r, _)| *r));
        if forced {
            let from = state.words.partition_point(|(r, _)| r.start.line < lo);
            v.extend(state.words[from..].iter().take_while(|(r, _)| r.start.line <= hi).map(|(r, _)| *r));
        }
        if settings.bracket_bg_opacity > 0 || settings.fallback_opacity > 0 || forced || state.huge.is_some() {
            let from = state.brackets.partition_point(|b| b.range.start.line < lo);
            v.extend(state.brackets[from..].iter().take_while(|b| b.range.start.line <= hi).filter(|b| settings.colored(b)).map(|b| b.range));
            let from = state.arrows.partition_point(|(r, _)| r.start.line < lo);
            v.extend(state.arrows[from..].iter().take_while(|(r, _)| r.start.line <= hi).map(|(r, _)| *r));
        }
        v.sort_unstable_by_key(|r| r.start);
        v
    }

    /// The innermost `{}` block around the caret: its inside filled (per
    /// line, around `holes`) and/or its border, in its depth color, on the
    /// lines around the caret.
    fn current_block_items(settings: &Settings, state: &FileState, holes: &[Range], items: &mut Vec<StyledDecoration>) {
        if settings.block_fill != Reach::Caret && settings.block_border != Reach::Caret {
            return;
        }
        let Some((line, col)) = state.caret_pos else { return };
        let Some(b) = state.blocks.at(Position::new(line, col)).map(|k| &state.blocks.list[k]) else { return };
        let Some(color) = block_color(settings, state, b) else { return };
        if settings.block_fill == Reach::Caret {
            Self::fill_item(state, b.open, b.close, color, settings.block_fill_opacity, window_around(line), holes, items);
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
    pub(crate) fn caret_items(settings: &Settings, state: &FileState, forced: bool) -> Vec<StyledDecoration> {
        let mut items = Vec::new();
        Self::current_indent_items(settings, state, &mut items);
        let guides = items.len();
        Self::selected_var_items(settings, state, &mut items);
        if !settings.brackets && !settings.scope {
            return items;
        }
        // Bars and fills only on the lines around the caret.
        let lines = state.caret_pos.map_or((0, u32::MAX), |(l, _)| window_around(l));
        let bracket_scope = state.scope.filter(|_| settings.scope && settings.brackets).and_then(|o| {
            let b = state.brackets.get(o)?;
            let close = b.partner.and_then(|p| state.brackets.get(p))?;
            Some((b.range, close.range, settings.bracket_color(b), Some((o, b))))
        });
        let tag_scope = state.tag_scope.filter(|_| settings.scope).and_then(|i| {
            let tp = state.tag_pairs.get(i)?;
            let c = color_for_depth(&settings.bracket_palette, settings.colors, tp.depth).to_owned();
            Some((tp.open, tp.close, c, None))
        });
        // Pick the innermost enclosing scope between brackets and paired tags.
        let scope = match (bracket_scope, tag_scope) {
            (Some(b), Some(t)) => {
                if t.0.start > b.0.start || (t.0.start == b.0.start && t.1.end < b.1.end) {
                    Some(t)
                } else {
                    Some(b)
                }
            }
            (Some(b), None) => Some(b),
            (None, Some(t)) => Some(t),
            (None, None) => None,
        };
        // Fills go around the selected variables, the caret pair and the
        // static tints in text; the scope (inside the current block) wins
        // over the block fill, so no cell gets two fill layers.
        let fills = (settings.brackets && settings.block_fill == Reach::Caret) || scope.is_some() && settings.scope_fill;
        let mut holes = if fills { Self::caret_holes(settings, state, &items[guides..], lines, forced) } else { Vec::new() };
        let mut scope_fill = Vec::new();
        if let Some((open_r, close_r, color, _)) = scope.as_ref().filter(|_| settings.scope_fill) {
            Self::fill_item(state, *open_r, *close_r, color, settings.scope_opacity, lines, &holes, &mut scope_fill);
            if settings.block_fill == Reach::Caret {
                holes.extend(scope_fill.iter().map(|i| i.range));
                holes.sort_unstable_by_key(|r| r.start);
            }
        }
        if settings.brackets {
            Self::current_block_items(settings, state, &holes, &mut items);
        }
        items.extend(scope_fill);
        if let Some((open_r, close_r, color, bracket_info)) = scope {
            // Indent fills already show the caret's blocks: a border bar on top
            // would paint one darker cell at their left.
            if settings.scope_border && !(settings.indents && settings.indent_selected) {
                Self::border_items(state, open_r, close_r, &color, settings.scope_border_strength, true, lines, &mut items);
                if settings.scope_border_outer > 0 && let Some((o, b)) = bracket_info {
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
                // Dim everything outside the scope, and mark the scope's own
                // delimiters with `highlight` (like openidea-scope-highlight).
                let fg = with_alpha(&settings.scope_restrain_color, settings.scope_restrain_strength);
                let last = state.line_count().saturating_sub(1);
                let end = openidea_plugin::Position::new(last, state.line_info(last).map_or(0, |l| l.2));
                let zero = openidea_plugin::Position::new(0, 0);
                for r in [Range { start: zero, end: open_r.start }, Range { start: close_r.end, end }] {
                    if r.start != r.end {
                        let mut item = deco(r, Some(fg.clone()), None);
                        item.style = "muted".into();
                        items.push(item);
                    }
                }
                for r in [open_r, close_r] {
                    if r.start != r.end {
                        let mut item = deco(r, None, None);
                        item.style = "highlight".into();
                        items.push(item);
                    }
                }
            }
        }
        if settings.brackets && let Some(c) = state.caret.filter(|_| settings.match_caret) {
            Self::pair_items(settings, state, c, &mut items);
        }
        // The current indent guide and border bars can share a cell: keep
        // one plain one-cell tint per cell (the guide, drawn first).
        let cell = |i: &StyledDecoration| {
            i.style.is_empty()
                && i.colors.as_ref().is_some_and(|c| c.foreground.is_none())
                && i.range.start.line == i.range.end.line
                && i.range.end.character == i.range.start.character + 1
        };
        let mut seen = std::collections::HashSet::new();
        items.retain(|i| !cell(i) || seen.insert(i.range.start));
        items
    }

    /// The indent block around the caret: the deepest indent level of the
    /// caret's line, on every line around it that has that level (blank
    /// lines do not break it), drawn stronger.
    fn current_indent_items(settings: &Settings, state: &FileState, items: &mut Vec<StyledDecoration>) {
        let Some((line, _)) = state.caret_pos else { return };
        if !settings.indents || (settings.indent_current == 0 && !settings.indent_selected) || state.indents.is_empty() {
            return;
        }
        let on = |l: u32| {
            let from = state.indents.partition_point(|b| b.range.start.line < l);
            state.indents[from..].iter().take_while(move |b| b.range.start.line == l).filter(|b| !b.partial)
        };
        if settings.indent_selected {
            Self::guide_items(settings, state, line, items);
            return;
        }
        if settings.indent_current == 0 {
            return;
        }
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

    /// Rainbow Brackets' indent guides: one thin line in the bracket's
    /// color down the caret's block ("only selected"), or down every block
    /// the caret's line is in ("all related").
    fn guide_items(settings: &Settings, state: &FileState, caret_line: u32, items: &mut Vec<StyledDecoration>) {
        // Only on the lines around the caret, like bars and fills: a guide
        // drawn from the block's top would end before reaching a caret deep
        // in a long block.
        let (lo, hi) = window_around(caret_line);
        let mut scope = state.scope;
        let mut nth = 0u32;
        while let Some(i) = scope {
            let Some(open) = state.brackets.get(i) else { break };
            let close = open.partner.and_then(|p| state.brackets.get(p));
            if let Some(close) = close {
                let (top, bottom) = (open.range.start.line.min(close.range.start.line), open.range.start.line.max(close.range.start.line));
                // Column of the opening line's indentation: the guide runs
                // where the block's own code starts.
                let col = state.line_info(top).map_or(0, |i| i.0);
                if bottom > top + 1 {
                    // Outer blocks fade by a quarter each, to 40% at most.
                    let opacity = if settings.indent_guide_fade {
                        (settings.indent_guide_opacity * (4 - nth.min(2)) / 4).max(1)
                    } else {
                        settings.indent_guide_opacity
                    };
                    nth += 1;
                    let base = if settings.indent_guide_level_color {
                        let from = state.indents.partition_point(|b| b.range.start.line <= top);
                        let level = state.indents[from..].iter().take(256).find(|b| b.range.start.character == col).map_or(0, |b| b.level);
                        color_for_depth(&settings.indent_palette, settings.colors, level).to_string()
                    } else {
                        settings.bracket_color(open)
                    };
                    let color = with_alpha(&base, opacity);
                    for l in (top + 1).max(lo)..bottom.min(hi.saturating_add(1)) {
                        // Only through indentation: never over code.
                        // The whole indentation level, never one cell of it:
                        // the host paints cells, not thin lines.
                        let from = state.indents.partition_point(|b| b.range.start.line < l);
                        if let Some(b) = state.indents[from..].iter().take_while(|b| b.range.start.line == l)
                            .find(|b| b.range.start.character == col && !b.partial) {
                            items.push(deco(b.range, None, Some(color.clone())));
                        }
                    }
                    // One-line pairs have no guide: the selected one is the
                    // innermost block spanning lines.
                    if !settings.indent_related {
                        break;
                    }
                }
            }
            // The enclosing pair, recorded by the scan (no search back
            // through the brackets for each level).
            scope = (open.scope_parent != u32::MAX).then_some(open.scope_parent as usize);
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
