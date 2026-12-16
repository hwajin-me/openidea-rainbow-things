//! Styled decorations for static content, indentation and caret scopes.

use openidea_plugin::{DecorationColors, Position, Range, StyledDecoration};

use crate::palette::{self, color_for_depth, contrast_text, with_alpha};
use crate::{scanner, FileState, RainbowThings, MAX_ITEMS};

/// The host's 10,000 styled items per file count every set together: the
/// caret set gets up to `CARET_CAP`, the prime set `PRIME_CAP`, the static
/// set the rest.
pub(crate) const CARET_CAP: usize = 2_000;
pub(crate) const PRIME_CAP: usize = 1_500;
pub(crate) const STATIC_CAP: usize = MAX_ITEMS - CARET_CAP - PRIME_CAP;
/// Lines above and below the caret that get current-indent guides.
const GUIDE_REACH: u32 = 500;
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
        mix(palette::hash(&i.style));
        mix(i.after.as_deref().map_or(0, palette::hash));
    }
    h
}

/// Above this many background items only a window of lines is published.
/// Anything that fits the static cap is published whole at once, so short
/// and mid-sized files are colored immediately instead of following the caret.
const WINDOW_THRESHOLD: usize = STATIC_CAP;
/// Huge files are windowed anyway and rebuild on caret jumps: a smaller set
/// keeps those republishes fast.
const HUGE_WINDOW_THRESHOLD: usize = 3_000;
/// Lines above and below the caret primed with text colors before the
/// host's first mark request, and the most items they may add.
const PRIME_BEFORE: u32 = 40;
const PRIME_AFTER: u32 = 120;

impl RainbowThings {
    /// Static background items: everything that does not follow the caret.
    pub(crate) fn styled_items(settings: &Settings, state: &FileState, marked: bool, forced: bool) -> (Vec<StyledDecoration>, Option<(u32, u32)>) {
        let bracket_items = settings.brackets
            && (settings.bracket_bg_opacity > 0 || (!marked && forced));
        let doc_words = if settings.var_bg == Reach::All { state.doc_words.len() } else { 0 };
        let total = state.backgrounds.len()
            + state.indents.len()
            + if bracket_items { state.brackets.len() + state.arrows.len() } else { 0 }
            + if forced && state.huge.is_some() { state.words.len() } else { 0 }
            + doc_words
            + Self::block_count(settings, state, None)
            // A fill item can be split in two around each of these.
            + if settings.block_fill == Reach::All {
                state.backgrounds.len() + doc_words + if bracket_items { state.brackets.len() + state.arrows.len() } else { 0 }
            } else { 0 };
        // Large files: the editor slows down with tens of thousands of
        // backgrounds, so only lines around the caret get them. The window
        // is applied before any item is built or cloned.
        let threshold = if state.huge.is_some() { HUGE_WINDOW_THRESHOLD } else { WINDOW_THRESHOLD };
        let window = (total > threshold).then(|| Self::fit_window(settings, state, bracket_items));
        let mut items = Self::all_static(settings, state, marked, forced, window);
        items.truncate(STATIC_CAP);
        (items, window)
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
        fill
    }

    /// The state's window, narrowed around the caret until its items fit
    /// the host's per-file limit: a dense file then loses lines at both
    /// ends instead of everything below some point.
    fn fit_window(settings: &Settings, state: &FileState, bracket_items: bool) -> (u32, u32) {
        let count = |lo: u32, hi: u32| {
            let n = |starts: &dyn Fn(u32) -> usize| starts(hi + 1) - starts(lo);
            let mut holes = n(&|l| state.backgrounds.partition_point(|b| b.range.start.line < l))
                + if settings.var_bg == Reach::All { n(&|l| state.doc_words.partition_point(|(r, _)| r.start.line < l)) } else { 0 };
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
        while (up > 0 || down > 0) && count(center - up, center + down) > STATIC_CAP {
            (up, down) = (up * 3 / 4, down * 3 / 4);
        }
        (center - up, center + down)
    }

    /// Until the host asks for syntax marks, the lines the editor most
    /// likely shows first (around the caret, else the top) get their bracket,
    /// arrow and variable colors as styled text colors, so a file is colored
    /// as soon as it opens. The marks that follow carry the same colors, and
    /// the next republish after them drops these items.
    pub(crate) fn prime_items(settings: &Settings, state: &FileState) -> Vec<StyledDecoration> {
        let mut items = Vec::new();
        let mut colors = std::collections::HashMap::new();
        Self::prime(settings, state, &mut colors, &mut items);
        items
    }

    fn prime<'a>(
        settings: &'a Settings,
        state: &'a FileState,
        colors: &mut std::collections::HashMap<(&'a str, u32), (String, String)>,
        items: &mut Vec<StyledDecoration>,
    ) {
        let caret = state.caret_pos.map_or(0, |(l, _)| l);
        let (lo, hi) = (caret.saturating_sub(PRIME_BEFORE), caret.saturating_add(PRIME_AFTER));
        let cap = PRIME_CAP;
        // A 1% background: the host drops text-only colors.
        let mut push = |items: &mut Vec<StyledDecoration>, r: Range, c: &'a str| {
            if items.len() >= cap { return false; }
            items.push(cached_tint(colors, r, c, 1, true));
            true
        };
        if settings.brackets {
            let from = state.brackets.partition_point(|b| b.range.start.line < lo);
            for b in state.brackets[from..].iter().take_while(|b| b.range.start.line <= hi) {
                if settings.colored(b) && !push(items, b.range, settings.bracket_color_ref(b)) { return; }
            }
            let from = state.arrows.partition_point(|(r, _)| r.start.line < lo);
            for (r, c) in state.arrows[from..].iter().take_while(|(r, _)| r.start.line <= hi) {
                if !push(items, *r, c) { return; }
            }
        }
        let from = state.words.partition_point(|(r, _)| r.start.line < lo);
        for (r, c) in state.words[from..].iter().take_while(|(r, _)| r.start.line <= hi) {
            if !push(items, *r, c) { return; }
        }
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
            else if !marked && forced { settings.forced_tint }
            else { 0 };
        if settings.brackets && opacity > 0 {
            let from = window.map_or(0, |(lo, _)| state.brackets.partition_point(|b| b.range.start.line < lo));
            for b in &state.brackets[from..] {
                if window.is_some_and(|(_, hi)| b.range.start.line > hi) {
                    break;
                }
                if !inside(&b.range) || !settings.colored(b) {
                    continue;
                }
                if items.len() >= STATIC_CAP { return items; }
                items.push(cached_tint(&mut colors, b.range, settings.bracket_color_ref(b), opacity, true));
            }
        }
        let lo = window.map_or(0, |(lo, _)| lo);
        let hi = window.map_or(u32::MAX, |(_, hi)| hi);
        if settings.brackets {
            // Arrows follow the brackets' look.
            let from = state.arrows.partition_point(|(r, _)| r.start.line < lo);
            for (r, c) in state.arrows[from..].iter().take_while(|(r, _)| r.start.line <= hi) {
                if items.len() >= STATIC_CAP { return items; }
                if opacity > 0 { items.push(cached_tint(&mut colors, *r, c, opacity, true)); }
            }
        }
        if forced && state.huge.is_some() {
            // Huge files get no syntax marks: variables are also sent as
            // styled text colors.
            let from = state.words.partition_point(|(r, _)| r.start.line < lo);
            for (r, c) in state.words[from..].iter().take_while(|(r, _)| r.start.line <= hi).take(MAX_ITEMS / 2) {
                // A faint tint too: the host drops text-only colors there.
                if items.len() >= STATIC_CAP { return items; }
                items.push(cached_tint(&mut colors, *r, c, settings.forced_tint / 2, true));
            }
        }
        // Doc-comment parameters: a stronger tint, as the comment color hides
        // the text color in every language.
        let doc_words = if settings.var_bg == Reach::All { &state.doc_words[..] } else { &[] };
        let from = doc_words.partition_point(|(r, _)| r.start.line < lo);
        for (r, c) in doc_words[from..].iter().take_while(|(r, _)| r.start.line <= hi).take(MAX_ITEMS / 4) {
            // Saturated colors get two thirds of the tint, so the comment text
            // on top stays readable.
            let tint = if crate::palette::saturation(c) > 0.6 { settings.var_doc_tint * 2 / 3 } else { settings.var_doc_tint };
            if items.len() >= STATIC_CAP { return items; }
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
        Self::static_block_items(settings, state, (lo, hi), &holes, &mut colors, &mut items);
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
            if items.len() >= STATIC_CAP { return items; }
            items.push(cached_tint(&mut colors, range, color, opacity, false));
        }
        // Backgrounds are single-line and sorted by line.
        let from = window.map_or(0, |(lo, _)| state.backgrounds.partition_point(|d| d.range.start.line < lo));
        items.extend(
            state.backgrounds[from..]
                .iter()
                .take_while(|d| window.is_none_or(|(_, hi)| d.range.start.line <= hi))
                .filter(|d| inside(&d.range))
                .take((STATIC_CAP).saturating_sub(items.len()))
                .cloned(),
        );
        items
    }

    /// Every `{}` block's own fill region (one item per line, clipped to
    /// lines `lo..=hi`, cut around `holes`), in the block's depth color.
    fn static_block_items<'a>(
        settings: &'a Settings,
        state: &FileState,
        (lo, hi): (u32, u32),
        holes: &[Range],
        colors: &mut std::collections::HashMap<(&'a str, u32), (String, String)>,
        items: &mut Vec<StyledDecoration>,
    ) {
        let blocks = &state.blocks;
        let color = |b: &crate::blocks::Block| block_color(settings, state, b);
        if settings.block_fill == Reach::All {
            for (r, k) in &blocks.fill[blocks.fill_in(lo, hi)] {
                let b = &blocks.list[*k as usize];
                let Some(c) = color(b) else { continue };
                let col = bar_col(state, b.open, b.close);
                let ok = fill_lines(state, *r, col, (lo, hi), holes, &mut |r| {
                    if items.len() >= STATIC_CAP { return false; }
                    items.push(cached_tint(colors, r, c, settings.block_fill_opacity, false));
                    true
                });
                if !ok { return; }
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
            let pair = [Some(c), state.brackets.get(c).and_then(|b| b.partner).map(|p| p as usize)];
            v.extend(pair.into_iter().flatten().filter_map(|i| state.brackets.get(i)).map(|b| b.range));
        }
        let from = state.backgrounds.partition_point(|d| d.range.start.line < lo);
        v.extend(state.backgrounds[from..].iter().take_while(|d| d.range.start.line <= hi).map(|d| d.range));
        // Doc parameters are painted (so cut around) only with every variable tinted.
        if settings.var_bg == Reach::All {
            let from = state.doc_words.partition_point(|(r, _)| r.start.line < lo);
            v.extend(state.doc_words[from..].iter().take_while(|(r, _)| r.start.line <= hi).map(|(r, _)| *r));
        }
        if forced && state.huge.is_some() {
            let from = state.words.partition_point(|(r, _)| r.start.line < lo);
            v.extend(state.words[from..].iter().take_while(|(r, _)| r.start.line <= hi).map(|(r, _)| *r));
        }
        // Mirrors `styled_items`: brackets are painted (so cut around) only then.
        if settings.brackets && (settings.bracket_bg_opacity > 0 || forced) {
            let from = state.brackets.partition_point(|b| b.range.start.line < lo);
            v.extend(state.brackets[from..].iter().take_while(|b| b.range.start.line <= hi).filter(|b| settings.colored(b)).map(|b| b.range));
            let from = state.arrows.partition_point(|(r, _)| r.start.line < lo);
            v.extend(state.arrows[from..].iter().take_while(|(r, _)| r.start.line <= hi).map(|(r, _)| *r));
        }
        v.sort_unstable_by_key(|r| r.start);
        v
    }

    /// The innermost `{}` block around the caret: its inside filled (per
    /// line, around `holes`) in its depth color, on the lines around the caret.
    fn current_block_items(settings: &Settings, state: &FileState, holes: &[Range], items: &mut Vec<StyledDecoration>) {
        if settings.block_fill != Reach::Caret {
            return;
        }
        let Some((line, col)) = state.caret_pos else { return };
        let Some(b) = state.blocks.at(Position::new(line, col)).map(|k| &state.blocks.list[k]) else { return };
        let Some(color) = block_color(settings, state, b) else { return };
        Self::fill_item(state, b.open, b.close, color, settings.block_fill_opacity, window_around(line), holes, items);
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
        let key = |r: &Range| (r.start.line, r.start.character);
        for &k in sel.selected(line, col, SELECTED_CAP) {
            let (r, _) = &sel.at[k as usize];
            // The color lives in the sorted `words`.
            let Ok(w) = state.words.binary_search_by_key(&key(r), |(w, _)| key(w)) else { continue };
            items.push(cached_tint(&mut colors, *r, &state.words[w].1, VAR_BG_OPACITY, false));
        }
    }

    /// Items that follow the caret: its bracket pair and the scope around it.
    pub(crate) fn caret_items(settings: &Settings, state: &FileState, forced: bool) -> Vec<StyledDecoration> {
        let mut items = Self::caret_items_uncapped(settings, state, forced);
        // Long scopes can exhaust the host cap before reaching the caret.
        // Keep the pair, then prefer rows closest to the active line.
        if items.len() > CARET_CAP && let Some((line, _)) = state.caret_pos {
            let pair = state.caret.and_then(|i| state.brackets.get(i));
            let partner = pair.and_then(|b| b.partner).and_then(|i| state.brackets.get(i as usize));
            items.sort_by_key(|item| {
                let matched = [pair, partner].into_iter().flatten().any(|b| b.range == item.range);
                (!matched, item.range.start.line.abs_diff(line))
            });
        }
        items.truncate(CARET_CAP);
        items
    }

    fn caret_items_uncapped(settings: &Settings, state: &FileState, forced: bool) -> Vec<StyledDecoration> {
        let mut items = Vec::new();
        Self::current_indent_items(settings, state, &mut items);
        let guides = items.len();
        Self::selected_var_items(settings, state, &mut items);
        if !settings.brackets && !settings.scope {
            return items;
        }
        // Bars and fills only on the lines around the caret.
        let lines = state.caret_pos.map_or((0, u32::MAX), |(l, _)| window_around(l));
        // A caret in a comment shows no scope.
        let in_comment = state.caret_pos.is_some_and(|(l, c)| state.in_comment(l, c));
        let bracket_scope = state.scope.filter(|_| settings.scope && settings.brackets && !in_comment).map(|o| {
            if settings.scope_block { block_scope(state, o) } else { Some(o) }
        }).flatten().and_then(|o| {
            let b = state.brackets.get(o)?;
            let close = b.partner.and_then(|p| state.brackets.get(p as usize))?;
            Some((b.range, close.range, settings.bracket_color(b), Some((o, b))))
        });
        let tag_scope = state.tag_scope.filter(|_| settings.scope && !in_comment).and_then(|i| {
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
        let draw_box = settings.scope_fill || settings.scope_border;
        let fills = (settings.brackets && settings.block_fill == Reach::Caret) || scope.is_some() && draw_box;
        let mut holes = if fills { Self::caret_holes(settings, state, &items[guides..], lines, forced) } else { Vec::new() };
        let mut scope_fill = Vec::new();
        if let Some((open_r, close_r, color, _)) = scope.as_ref().filter(|_| draw_box) {
            Self::scope_box_items(settings, state, *open_r, *close_r, color, lines, &holes, &mut scope_fill);
            if settings.block_fill == Reach::Caret {
                holes.extend(scope_fill.iter().filter(|i| i.range.start != i.range.end).map(|i| i.range));
                holes.sort_unstable_by_key(|r| r.start);
            }
        }
        if settings.brackets {
            Self::current_block_items(settings, state, &holes, &mut items);
        }
        items.extend(scope_fill);
        if settings.scope_indent && let Some((open_r, close_r, _, _)) = scope.as_ref() {
            Self::scope_indent_items(settings, state, *open_r, *close_r, lines, &mut items);
        }
        if let Some((open_r, close_r, _, _)) = scope {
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

    /// The scope's highlight over its whole rows (`{` row to `}` row): each
    /// row tinted from column 0 to a common right edge (colored `after`
    /// padding past short lines). Rows `lines` only.
    #[allow(clippy::too_many_arguments)]
    fn scope_box_items(settings: &Settings, state: &FileState, open: Range, close: Range, color: &str, (lo, hi): (u32, u32), holes: &[Range], items: &mut Vec<StyledDecoration>) {
        let top = open.start.line;
        // A `}` beyond a huge-file window has an empty range: stop at the window.
        let bottom = if close.start == close.end { hi } else { close.start.line };
        let (first, last) = (top.max(lo), bottom.min(hi));
        if first > last {
            return;
        }
        let bg = with_alpha(color, settings.scope_opacity);
        let edge = with_alpha(color, (settings.scope_opacity + 16).min(100));
        // An inline pair has no side rows. Keep its frame on the pair.
        if settings.scope_border && top == bottom && close.start != close.end {
            cut_line(top, open.start.character, close.end.character, holes, &mut |r| {
                items.push(deco(r, None, Some(edge.clone())));
                true
            });
            return;
        }
        let rows: Vec<_> = (first..=last).map_while(|l| state.line_info(l)).collect();
        let width = rows.iter().map(|r| r.2).max().unwrap_or(0).min(400) + 1;
        // Cut only the cells actually occupied by indent tints.
        let mut holes = holes.to_vec();
        if settings.indents {
            let from = state.indents.partition_point(|b| b.range.start.line < first);
            for b in state.indents[from..].iter().take_while(|b| b.range.start.line <= last) {
                if settings.indent_selected && !settings.indent_base && !b.partial && !settings.scope_indent {
                    continue;
                }
                let mut r = b.range;
                if settings.indent_line && !b.partial && !settings.scope_indent {
                    r.end.character = r.start.character + 1;
                }
                holes.push(r);
            }
            holes.sort_unstable_by_key(|r| r.start);
        }
        for (l, (lead, _, n)) in (first..).zip(rows) {
            let cap = settings.scope_border && (l == top || l == bottom && close.start != close.end);
            let tint = if cap { &edge } else { &bg };
            // Use only leading whitespace for a side bar. Splitting the
            // first character of code could bisect a UTF-16 surrogate pair.
            let left = u32::from(settings.scope_border && !cap && lead > 0);
            if left > 0 {
                cut_line(l, 0, 1, &holes, &mut |r| {
                    items.push(deco(r, None, Some(edge.clone())));
                    true
                });
            }
            if (cap || settings.scope_fill) && n > left {
                cut_line(l, left, n, &holes, &mut |r| {
                    items.push(deco(r, None, Some(tint.clone())));
                    true
                });
            }
            // The SDK supports colored labels after text, but no stroke.
            let gap = width.saturating_sub(n);
            if gap > 0 {
                let at = Position::new(l, n);
                let fg = settings.scope_border.then(|| color.to_owned());
                let fill = (cap || settings.scope_fill).then(|| tint.clone());
                let mut pad = deco(Range { start: at, end: at }, fg, fill);
                let mut label = " ".repeat(gap as usize);
                if settings.scope_border {
                    label.pop();
                    if n == 0 && !cap && !label.is_empty() {
                        label.replace_range(..1, "│");
                    }
                    label.push(if l == top { '┐' } else if cap { '┘' } else { '│' });
                }
                pad.after = Some(label);
                items.push(pad);
            }
        }
    }

    /// The indent blocks inside a scope, drawn at the current-indent
    /// strength so the whole block reads as active.
    fn scope_indent_items(settings: &Settings, state: &FileState, open: Range, close: Range, (lo, hi): (u32, u32), items: &mut Vec<StyledDecoration>) {
        let first = open.start.line.max(lo);
        let last = close.start.line.min(hi).saturating_add(1);
        if first >= last {
            return;
        }
        let opacity = if settings.indent_current > 0 { settings.indent_current } else { 30 }.max(settings.indent_opacity);
        let from = state.indents.partition_point(|b| b.range.start.line < first);
        for b in state.indents[from..].iter().take_while(|b| b.range.start.line < last).filter(|b| !b.partial) {
            let mut item = Self::indent_item(settings, b);
            let color = color_for_depth(&settings.indent_palette, settings.colors, b.level);
            item.colors = Some(DecorationColors { foreground: None, background: Some(with_alpha(color, opacity)) });
            items.push(item);
        }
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
                Some(_) if settings.indent_current_full => {
                    for b in on(l).filter(|b| b.level <= level) {
                        let mut item = Self::indent_item(settings, b);
                        let color = color_for_depth(&settings.indent_palette, settings.colors, b.level);
                        item.colors = Some(DecorationColors { foreground: None, background: Some(with_alpha(color, settings.indent_current)) });
                        items.push(item);
                    }
                    true
                }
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
        // A guide this far from the caret is off screen: stay within the
        // caret set's budget so the bracket pair and scope still fit.
        while l > 0 && line - l < GUIDE_REACH && pick(l - 1) {
            l -= 1;
        }
        let last = state.line_count();
        let mut l = line + 1;
        while l < last && l - line < GUIDE_REACH && pick(l) {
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
            let close = open.partner.and_then(|p| state.brackets.get(p as usize));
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
            let pair = [Some(c), state.brackets.get(c).and_then(|b| b.partner).map(|p| p as usize)];
            for b in pair.into_iter().flatten().filter_map(|i| state.brackets.get(i)) {
                let color = settings.bracket_color(b);
                // No background unless asked for (selected/all) or inverse.
                let bg = if settings.match_inverse { Some(color.clone()) }
                    else if settings.bracket_bg != Reach::Off { Some(with_alpha(&color, settings.match_tint)) }
                    else { None };
                // The editor's own matching-bracket background sits on top of
                // ours, so an underline in the bracket color marks the pair too.
                let mut item = deco(b.range, Some(Self::pair_text(settings, &color)), bg);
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

/// The nearest enclosing code block from bracket `o` outward: a `{` pair
/// spanning lines, skipping `(`, `[` and `<` of calls, indexes and
/// generics, and one-line `{ … }`. None when there is no such block: a
/// call's parentheses are never taken for a block.
fn block_scope(state: &FileState, o: usize) -> Option<usize> {
    let mut i = o;
    for _ in 0..10_000 {
        let Some(b) = state.brackets.get(i) else { break };
        let spans = b.partner.and_then(|p| state.brackets.get(p as usize)).is_some_and(|c| c.range.start.line > b.range.start.line || c.range.start == c.range.end);
        if b.ch == '{' && spans {
            return Some(i);
        }
        if b.scope_parent == u32::MAX {
            break;
        }
        i = b.scope_parent as usize;
    }
    None
}
