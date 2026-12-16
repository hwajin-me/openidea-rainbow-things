//! Per-file scan state and window construction.

use std::rc::Rc;

use openidea_plugin::{host, LogLevel, Position, Range, StyledDecoration};

use crate::huge::{span_around, walk, window_around, Huge, CHECKPOINT_LINES, HUGE_BYTES, LONG_WINDOW_BYTES, WINDOW_LINES};
use crate::palette::{color_for_depth, with_alpha};
use crate::render::deco;
use crate::scanner::{self, Bracket, Lang};
use crate::blocks::Blocks;
use crate::settings::{Reach, Settings};
use crate::words::{arrow_words, color_words};
use crate::RainbowThings;

/// Background opacity of variables drawn as backgrounds.
pub(crate) const VAR_BG_OPACITY: u32 = 30;

/// What a file's last scan left behind.
#[derive(Default)]
pub(super) struct FileState {
    /// Editor buffer version the scan was made for, when known.
    pub(super) version: Option<u64>,
    /// Scanned brackets in source order.
    pub(super) brackets: Vec<Bracket>,
    /// `=>` / `->` tokens and their depth colors.
    pub(super) arrows: Vec<(Range, Rc<String>)>,
    /// Colored identifiers: range and color.
    pub(super) words: Vec<(Range, Rc<String>)>,
    /// Doc-comment parameter names: always drawn as tinted styled text, since
    /// the editor's comment color paints over plugin text colors.
    pub(super) doc_words: Vec<(Range, Rc<String>)>,
    /// Indent blocks, sorted by line; turned into items only when published.
    pub(super) indents: Vec<scanner::IndentBlock>,
    /// Variable and tag backgrounds when enabled.
    pub(super) backgrounds: Vec<StyledDecoration>,
    /// The bracket index the caret is on.
    pub(super) caret: Option<usize>,
    /// Whether the last publish already knew the host colors this file's text.
    pub(super) published_marked: bool,
    /// The opening bracket of the scope around the caret.
    pub(super) scope: Option<usize>,
    /// Matched HTML/XML/JSX tag pairs (`<tag ...>` … `</tag>`), sorted by open.
    pub(super) tag_pairs: Vec<scanner::TagPair>,
    /// The innermost matched tag pair enclosing the caret.
    pub(super) tag_scope: Option<usize>,
    /// Comment ranges (only while the scope highlight is on): no block
    /// scope is shown for a caret inside one.
    pub(super) comments: Vec<Range>,
    /// Hash of the scanned text, to skip rescans of unchanged text.
    pub(super) text_hash: u64,
    /// Initial decorations already sent before the first open event.
    pub(super) activation_rendered: bool,
    /// Hash of the last published items, to skip identical publishes
    /// (each one repaints the editor and flickers).
    pub(super) published: Option<u64>,
    /// Lines the static set was cut to when it was published (dense files).
    pub(super) published_window: Option<(u32, u32)>,
    /// Hash of the most recently published caret decorations.
    pub(super) caret_published: Option<u64>,
    /// Digest of the published prime set (`None`: not sent).
    pub(super) prime_published: Option<u64>,
    /// Last caret position, to recompute the pair and scope after a rescan.
    pub(super) caret_pos: Option<(u32, u32)>,
    /// Lines whose backgrounds are published in a large file.
    pub(super) window: (u32, u32),
    /// Set for huge files; see `Huge`.
    pub(super) huge: Option<Box<Huge>>,
    /// Per line: leading whitespace width (UTF-16) and whether it is blank.
    pub(super) lines: Vec<(u32, bool, u32)>,
    /// `{}` blocks and their fill regions, when block fills or borders are on.
    pub(super) blocks: Blocks,
    /// Code variables by name, when only the caret's variable gets a background.
    pub(super) var_sel: SelWords,
}

/// Colored code words with a per-name id, so the caret's variable finds
/// all its occurrences without a rescan.
#[derive(Default)]
pub(super) struct SelWords {
    /// Range and name id, sorted by position (colors stay in `words`).
    pub(super) at: Vec<(Range, u32)>,
    /// Indices into `at`, sorted by name id, then by position.
    pub(super) by_name: Vec<u32>,
}

impl SelWords {
    /// Index the colored code words by name (looked up in the sorted `occ`).
    fn build(occ: &[scanner::WordOccurrence], code: &[(Range, Rc<String>)]) -> Self {
        let key = |r: &Range| (r.start.line, r.start.character);
        let mut ids: std::collections::HashMap<&str, u32, crate::words::FastHash> = Default::default();
        // Both lists are in text order and `code` is a subset of `occ`:
        // one walk finds each word's text (no search per word).
        let mut at: Vec<(Range, u32)> = Vec::with_capacity(code.len());
        let mut w = 0;
        for (r, _) in code {
            while w < occ.len() && key(&occ[w].range) < key(r) {
                w += 1;
            }
            if w < occ.len() && key(&occ[w].range) == key(r) {
                let next = ids.len() as u32;
                at.push((*r, *ids.entry(occ[w].text).or_insert(next)));
            }
        }
        if !at.is_sorted_by_key(|(r, _)| key(r)) {
            at.sort_by_key(|(r, _)| key(r));
        }
        // Counting sort: ids are dense (0..names), positions stay in order.
        let mut start = vec![0u32; ids.len() + 1];
        for (_, id) in &at {
            start[*id as usize + 1] += 1;
        }
        for k in 1..start.len() {
            start[k] += start[k - 1];
        }
        let mut by_name = vec![0u32; at.len()];
        for (i, (_, id)) in at.iter().enumerate() {
            let slot = &mut start[*id as usize];
            by_name[*slot as usize] = i as u32;
            *slot += 1;
        }
        SelWords { at, by_name }
    }

    /// Occurrences of the variable under (or just before) the caret, at most
    /// `cap` of them, nearest the caret first in position order.
    pub(super) fn selected(&self, line: u32, col: u32, cap: usize) -> &[u32] {
        let i = self.at.partition_point(|(r, _)| (r.start.line, r.start.character) <= (line, col));
        let Some(i) = i.checked_sub(1) else { return &[] };
        let (r, id) = &self.at[i];
        if r.end.line != line || col > r.end.character {
            return &[];
        }
        let from = self.by_name.partition_point(|&k| self.at[k as usize].1 < *id);
        let to = self.by_name.partition_point(|&k| self.at[k as usize].1 <= *id);
        let group = &self.by_name[from..to];
        // Too many: the ones around the caret's occurrence.
        let me = group.partition_point(|&k| (k as usize) < i);
        let lo = me.saturating_sub(cap / 2).min(group.len().saturating_sub(cap));
        &group[lo..(lo + cap).min(group.len())]
    }
}

/// A fast hash of a whole text (8 bytes per step), to skip rescans.
fn text_hash(text: &str) -> u64 {
    let b = text.as_bytes();
    let mut h = 0xcbf29ce484222325u64 ^ b.len() as u64;
    let (chunks, remainder) = b.as_chunks::<8>();
    for c in chunks {
        h = (h ^ u64::from_le_bytes(*c)).wrapping_mul(0x100000001b3).rotate_left(23);
    }
    for x in remainder {
        h = (h ^ *x as u64).wrapping_mul(0x100000001b3);
    }
    h
}

/// Whole-text scans whose estimated peak item memory exceeds this switch to
/// the windowed huge mode, even below `HUGE_BYTES`: a file made almost only
/// of brackets, tiny words or one-column indents would otherwise build
/// millions of items and near the host's 256 MiB limit.
pub(crate) const ITEM_BUDGET: usize = 80 << 20;
/// Estimated peak bytes per item while a whole text is scanned: the item,
/// growth slack of its `Vec` and transient copies (measured natively; wasm32
/// items are smaller, so this errs on the safe side).
const BRACKET_COST: usize = 80;
const INDENT_COST: usize = 48;
const WORD_COST: usize = 72;
const LINE_COST: usize = 12;
/// The most estimated item bytes one text byte can add; shorter texts can
/// never exceed `ITEM_BUDGET` and skip the pre-count.
const MAX_COST_PER_BYTE: usize = BRACKET_COST;

#[cfg(test)]
thread_local! {
    /// Document reads by `scan`, for tests.
    pub(crate) static DOC_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Most bytes one span build scanned (from its anchor), for tests.
    pub(crate) static SPAN_SCAN_BYTES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Byte classes for `item_estimate`.
const BRACKET: u8 = 1;
const IDENT: u8 = 2;
const NEWLINE: u8 = 4;
const SPACE: u8 = 8;
const TAB: u8 = 16;
static CLASS: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let c = i as u8;
        t[i] = match c {
            b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'<' | b'>' => BRACKET,
            b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'_' | 0x80..=0xff => IDENT,
            b'\n' => NEWLINE,
            b' ' => SPACE,
            b'\t' => TAB,
            _ => 0,
        };
        i += 1;
    }
    t
};

/// An upper estimate of the peak memory a whole-text scan of `text` would
/// take for the enabled features: one branch-light pass over the bytes,
/// counting bracket characters, identifier starts (keywords, comments and
/// strings included) and indent levels (`unit` spaces or one tab each).
pub(crate) fn item_estimate(text: &str, settings: &Settings, unit: u32) -> usize {
    let unit = unit.max(1) as usize;
    let (mut brackets, mut starts, mut lines, mut tabs, mut levels) = (0usize, 0usize, 1usize, 0usize, 0usize);
    let (mut spaces, mut prev_ident, mut lead) = (0usize, 0u8, 1u8);
    for &c in text.as_bytes() {
        let k = CLASS[c as usize];
        brackets += (k & BRACKET) as usize;
        let ident = (k & IDENT) >> 1;
        starts += (ident & !prev_ident & 1) as usize;
        prev_ident = ident;
        lead &= (k & (SPACE | TAB) != 0) as u8;
        tabs += (lead & (k >> 4)) as usize;
        spaces += (lead & (k >> 3) & 1) as usize;
        if k & NEWLINE != 0 {
            // At most one partial block per line.
            levels += spaces.div_ceil(unit);
            lines += 1;
            spaces = 0;
            lead = 1;
        }
    }
    levels += spaces.div_ceil(unit) + tabs;
    let mut total = lines.saturating_mul(LINE_COST);
    if settings.brackets {
        total = total.saturating_add(brackets.saturating_mul(BRACKET_COST));
    }
    if settings.variables {
        total = total.saturating_add(starts.saturating_mul(WORD_COST));
    }
    if settings.indents {
        total = total.saturating_add(levels.saturating_mul(INDENT_COST));
    }
    total
}

/// Leading whitespace width, blankness and UTF-16 length of one line.
fn line_metrics(l: &str) -> (u32, bool, u32) {
    let l = l.strip_suffix('\r').unwrap_or(l);
    let b = l.as_bytes();
    let mut lead = 0;
    while lead < b.len() && (b[lead] == b' ' || b[lead] == b'\t') {
        lead += 1;
    }
    let tail = &b[lead..];
    if tail.is_ascii() {
        let blank = tail.iter().all(u8::is_ascii_whitespace);
        (lead as u32, blank, b.len() as u32)
    } else {
        let blank = l[lead..].trim().is_empty();
        let len = lead + l[lead..].encode_utf16().count();
        (lead as u32, blank, len as u32)
    }
}

impl FileState {
    /// Read leading width, blankness and UTF-16 length for a line.
    pub(super) fn line_info(&self, line: u32) -> Option<(u32, bool, u32)> {
        match &self.huge {
            Some(h) if line < h.lines() => {
                let (a, b) = (h.byte(line), h.byte(line + 1));
                Some(line_metrics(h.text[a..b].trim_end_matches('\n')))
            }
            Some(_) => None,
            None => self.lines.get(line as usize).copied(),
        }
    }

    /// The end of `line` (UTF-16 column), or its start when unknown.
    pub(super) fn line_end(&self, line: u32) -> Position {
        Position::new(line, self.line_info(line).map_or(0, |l| l.2))
    }

    /// Return the document line count in either scan mode.
    pub(super) fn line_count(&self) -> u32 {
        self.huge.as_ref().map_or(self.lines.len() as u32, |h| h.lines())
    }
}

/// Where colored words go (borrowed field by field, so a huge file's text
/// can stay borrowed meanwhile).
struct WordSinks<'a> {
    words: &'a mut Vec<(Range, Rc<String>)>,
    doc_words: &'a mut Vec<(Range, Rc<String>)>,
    backgrounds: &'a mut Vec<StyledDecoration>,
    var_sel: &'a mut SelWords,
}

impl RainbowThings {
    /// Splits colored words into code words and doc-comment parameters.
    fn store_words(settings: &Settings, out: WordSinks, occ: &[scanner::WordOccurrence], colored: Vec<(Range, Rc<String>)>) {
        let docs: std::collections::HashSet<(u32, u32), crate::words::FastHash> =
            occ.iter().filter(|w| w.doc).map(|w| (w.range.start.line, w.range.start.character)).collect();
        let (doc, code): (Vec<_>, Vec<_>) = if docs.is_empty() {
            (Vec::new(), colored)
        } else {
            colored.into_iter().partition(|(r, _)| docs.contains(&(r.start.line, r.start.character)))
        };
        *out.doc_words = doc;
        match settings.var_bg {
            Reach::All => out.backgrounds.extend(code.into_iter().map(|(r, c)| deco(r, None, Some(with_alpha(&c, VAR_BG_OPACITY))))),
            Reach::Caret => {
                // Text colors stay; the caret set tints the selected name.
                *out.var_sel = SelWords::build(occ, &code);
                *out.words = code;
            }
            Reach::Off => *out.words = code,
        }
    }

    /// Scan a file into its state; false when it cannot be read.
    pub(super) fn scan(&mut self, path: &str, version: Option<u64>) -> bool {
        // A command-toggled scope needs tag pairs and comments like the setting.
        let settings = crate::with_scope_mode(&self.settings(), self.scope_modes.get(path).copied());
        let Some(project) = host::project_of(path) else {
            host::log(LogLevel::Info, &format!("rainbow-things: {path} is outside every project"));
            return false;
        };
        let mut doc = match project.document(path) {
            Ok(d) => d,
            Err(e) => {
                host::log(LogLevel::Info, &format!("rainbow-things: cannot read {path}: {e:?}"));
                return false;
            }
        };
        #[cfg(test)]
        DOC_READS.set(DOC_READS.get() + 1);
        // Once a mark request showed the host's versions are the document's
        // own, a scan without one records the version it read: the marks
        // request that follows an edit's render is then fresh and needs no
        // second copy and hash of the text. A text that moved on since has
        // a newer version, so its request still rescans.
        if version == Some(doc.version) {
            self.versions_known = true;
        }
        let version = version.or(self.versions_known.then_some(doc.version));
        let text = &doc.text;
        let hash = text_hash(text) ^ settings.fingerprint;
        let state = self.files.entry(path.to_string()).or_default();
        if state.text_hash == hash && hash != 0 {
            state.version = version.or(state.version);
            return true;
        }
        state.text_hash = hash;
        state.version = version;
        // Fresh buffers, not clear(): a cleared Vec keeps the capacity of
        // the previous (possibly much larger) text for as long as the file
        // stays open.
        state.brackets = Vec::new();
        state.arrows = Vec::new();
        state.words = Vec::new();
        state.doc_words = Vec::new();
        state.backgrounds = Vec::new();
        state.indents = Vec::new();
        state.blocks = Blocks::default();
        state.var_sel = SelWords::default();
        state.tag_pairs = Vec::new();
        state.tag_scope = None;
        let old_huge = state.huge.take();
        let ext = crate::settings::file_ext(path);
        let prose = crate::settings::is_prose_ext(&ext);
        let disabled = text.len() > settings.max_file_chars
            || settings.disabled_ext.contains(&ext)
            || crate::settings::is_ignore_ext(&ext);
        state.comments = Vec::new();
        if disabled {
            state.lines = Vec::new();
            state.caret = None;
            state.scope = None;
            return true;
        }
        let indent_unit = |text: &str| settings.indent_auto.then(|| scanner::detect_indent(text)).flatten().unwrap_or(settings.indent_width);
        let mut unit = None;
        // Below the size limit, a text dense enough in items to build too
        // much in a whole-text scan is windowed too. Leaving that mode
        // takes a slightly lower estimate, so an edit at the edge does not
        // flip a file back and forth.
        let mut dense = || {
            let u = if settings.indents { indent_unit(text) } else { 1 };
            unit = Some(u);
            let limit = if old_huge.is_some() { ITEM_BUDGET / 8 * 7 } else { ITEM_BUDGET };
            item_estimate(text, &settings, u) > limit
        };
        let huge = text.len() > HUGE_BYTES || text.len() > ITEM_BUDGET / MAX_COST_PER_BYTE && dense();
        state.lines = if huge {
            Vec::new()
        } else {
            // Sized from the real line count: the state keeps this for as
            // long as the file is open.
            let mut lines = Vec::with_capacity(text.bytes().filter(|&b| b == b'\n').count() + 1);
            lines.extend(text.split('\n').map(line_metrics));
            lines
        };
        if text.len() > 1_000_000 {
            host::log(LogLevel::Info, &format!("rainbow-things: scanning {path} ({} bytes)", text.len()));
        }
        if huge {
            let text = std::mem::take(&mut doc.text);
            state.huge = Some(Box::new(match old_huge {
                Some(old) => Huge::reuse(old, text, path, &settings),
                None => Huge::new(text, path, &settings),
            }));
            if state.window.1 == 0 {
                let l = state.caret_pos.map_or(0, |(l, _)| l);
                state.window = window_around(l);
            }
            Self::build_window(&settings, state, path);
            host::log(LogLevel::Info, &format!("rainbow-things: huge file ready: {path}"));
            return true;
        }
        let lang = Lang::for_path(path);
        let scanned = scanner::scan(text, &lang, settings.skip);
        state.comments = if settings.scope || self.scope_modes.contains_key(path) {
            scanner::comment_ranges(&scanned, &lang)
        } else {
            Vec::new()
        };
        let mut arrows = Vec::new();
        if settings.brackets {
            let mut run = scanner::scan_brackets_range(&scanned, settings.kinds_for(path), 0, text.len(), 0, &[], true);
            if prose {
                // In Markdown/prose, `1)` or `:)` are not unmatched-bracket errors.
                for b in &mut run.brackets {
                    if b.partner.is_none() && !b.outside {
                        b.ch = scanner::NOT_A_BRACKET;
                    }
                }
            }
            arrows = arrow_words(&settings, &run.arrows);
            state.brackets = run.brackets;
        }
        if state.window.1 == 0 {
            let l = state.caret_pos.map_or(0, |(l, _)| l);
            state.window = window_around(l);
        }
        // Bracket indices change with the text: recompute from the caret.
        match state.caret_pos {
            Some((l, c)) => {
                state.caret = scanner::bracket_at(&state.brackets, l, c);
                state.scope = scanner::scope_at(&state.brackets, l, c);
            }
            None => {
                state.caret = None;
                state.scope = None;
            }
        }
        if settings.indents {
            let unit = unit.unwrap_or_else(|| indent_unit(text));
            state.indents = scanner::scan_indents_from(text, unit, 0, &settings.indent_ignore);
            if prose {
                // Match Indent Rainbow's default: no broken-indent errors on Markdown lists.
                state.indents.retain(|b| !b.partial);
            }
        }
        let want_tags = settings.brackets && settings.tags && settings.tag_extensions.contains(&ext);
        let want_tag_pairs = (settings.scope || self.scope_modes.contains_key(path)) && settings.tag_extensions.contains(&ext);
        let tag_words: Vec<(Range, Rc<String>)> = if want_tags || want_tag_pairs {
            let (tag_names, tag_pairs) = scanner::scan_tags_and_pairs_from(text, 0);
            state.tag_pairs = tag_pairs;
            if want_tags {
                let mut colors = std::collections::HashMap::new();
                tag_names
                    .into_iter()
                    .map(|t| {
                        let color = color_for_depth(&settings.bracket_palette, settings.colors, t.depth);
                        (t.range, colors.entry(color).or_insert_with(|| Rc::new(color.to_owned())).clone())
                    })
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        if let Some((l, c)) = state.caret_pos {
            state.tag_scope = scanner::tag_scope_at(&state.tag_pairs, l, c);
        }
        let tag_starts: std::collections::HashSet<(u32, u32), crate::words::FastHash> =
            tag_words.iter().map(|(r, _)| (r.start.line, r.start.character)).collect();
        if settings.variables && !prose {
            let occ = scanner::words_with_docs(&scanned, 0, text.len(), 0, settings.var_docs);
            let colored = color_words(&settings, path, &occ, &tag_starts);
            Self::store_words(&settings, WordSinks { words: &mut state.words, doc_words: &mut state.doc_words, backgrounds: &mut state.backgrounds, var_sel: &mut state.var_sel }, &occ, colored);
        }
        if settings.tag_bg_opacity > 0 {
            // The editor's markup highlighting wins over plugin text colors
            // for tag names, so the depth color is also shown as a tint.
            state.backgrounds.extend(tag_words.iter().map(|(r, c)| deco(*r, Some(c.to_string()), Some(with_alpha(c, settings.tag_bg_opacity)))));
        }
        state.words.extend(tag_words);
        state.arrows = arrows;
        // Sorted, so syntax-mark requests binary-search their ranges.
        state.words.sort_by_key(|(r, _)| (r.start.line, r.start.character));
        // Sorted by line too, so a render window binary-searches its start.
        state.backgrounds.sort_by_key(|d| (d.range.start.line, d.range.start.character));
        let end = state.line_end(state.line_count().saturating_sub(1));
        Self::build_blocks(&settings, state, &[], Position::new(0, 0), end);
        state.trim();
        true
    }

    /// `{}` block regions of the brackets scanned from `start` to `end`,
    /// once per scan, only when a block feature is on.
    fn build_blocks(settings: &Settings, state: &mut FileState, seed: &[scanner::Open], start: Position, end: Position) {
        state.blocks = if settings.blocks() {
            Blocks::build(&state.brackets, seed, start, end, settings.block_fill == Reach::All, settings.kinds.per_kind)
        } else {
            Blocks::default()
        };
    }

    /// Huge mode: brackets, words and indents for the window's lines only.
    pub(super) fn build_window(settings: &Settings, state: &mut FileState, path: &str) {
        let Some(h) = state.huge.as_mut() else { return };
        let n = h.lines();
        let (lo, hi) = state.window;
        let target = hi.min(n.saturating_sub(1));
        h.advance(settings, target, 0);
        let indexed = h.checkpoints.len() as u32 * CHECKPOINT_LINES;
        // Not indexed up to here yet: indents only (they need no lexing);
        // the rest appears once indexing catches up.
        let ready = indexed > hi.min(n.saturating_sub(1)) || h.complete();
        h.pending = !ready;
        if ready {
            h.lex_to(h.byte((hi + 1).min(n)), settings.skip);
        }
        let first = (lo / CHECKPOINT_LINES).min(h.checkpoints.len().saturating_sub(1) as u32);
        let a = first * CHECKPOINT_LINES;
        let b = (hi + 1).min(n);
        h.built = (a, b);
        let (from, to) = (h.byte(a), h.byte(b));
        state.brackets.clear();
        state.arrows.clear();
        state.indents.clear();
        state.words.clear();
        state.doc_words.clear();
        state.backgrounds.clear();
        state.blocks = Blocks::default();
        state.var_sel = SelWords::default();
        state.tag_pairs.clear();
        state.tag_scope = None;
        h.span = None;
        // Indexed: from the checkpoint just before the window to its end. A
        // few very long lines (a minified file is one line) can be too dense
        // or too long to scan whole: only a byte span around the caret is
        // scanned then.
        let long = ready
            && to - from > ITEM_BUDGET / MAX_COST_PER_BYTE
            && (to - from > LONG_WINDOW_BYTES || item_estimate(&h.text[from..to], settings, h.indent_unit) > ITEM_BUDGET);
        if long {
            Self::build_span(settings, state, path);
            return;
        }
        let scanned = scanner::Scanned { text: &h.text, code: std::mem::take(&mut h.code) };
        if !ready {
            // Indents need no lexing: scan just the window, not everything
            // from the last checkpoint (which can be millions of lines back).
            if settings.indents {
                let window_start = lo.clamp(a, b);
                let window_from = h.byte(window_start);
                // A single unindexed line can be megabytes of tabs. Defer
                // oversized windows until the bounded span scan is ready.
                if to - window_from <= ITEM_BUDGET / MAX_COST_PER_BYTE {
                    state.indents = scanner::scan_indents_from(&h.text[window_from..to], h.indent_unit, window_start, &settings.indent_ignore);
                }
            }
            h.code = scanned.code;
            state.caret = None;
            state.scope = None;
            return;
        }
        let ext = crate::settings::file_ext(path);
        let prose = crate::settings::is_prose_ext(&ext);
        let mut arrows = Vec::new();
        let mut window_seed = Vec::new();
        if settings.brackets {
            let open = h.checkpoints.get(first as usize);
            window_seed.clone_from(&open);
            let mut run = scanner::scan_brackets_range(&scanned, settings.kinds_for(path), from, to, a, &open, true);
            for br in &mut run.brackets {
                // Still open at the window's end, but closed further down.
                // Until the whole file is indexed it is assumed to close.
                if br.partner.is_none() && !br.outside && matches!(br.ch, '(' | '[' | '{' | '<') {
                    br.outside = !h.complete() || !h.unmatched.contains(&(br.range.start.line, br.range.start.character));
                }
                if prose && br.partner.is_none() && !br.outside {
                    br.ch = scanner::NOT_A_BRACKET;
                }
            }
            state.brackets = run.brackets;
            arrows = arrow_words(settings, &run.arrows);
        }
        if settings.indents {
            state.indents = scanner::scan_indents_from(&h.text[from..to], h.indent_unit, a, &settings.indent_ignore);
            if prose {
                state.indents.retain(|b| !b.partial);
            }
        }
        let want_tags = settings.brackets && settings.tags && settings.tag_extensions.contains(&ext);
        let want_tag_pairs = settings.scope && settings.tag_extensions.contains(&ext);
        let tag_words: Vec<(Range, Rc<String>)> = if want_tags || want_tag_pairs {
            let (tag_names, tag_pairs) = scanner::scan_tags_and_pairs_from(&h.text[from..to], a);
            state.tag_pairs = tag_pairs;
            if want_tags {
                let mut colors = std::collections::HashMap::new();
                tag_names
                    .into_iter()
                    .map(|t| {
                        let color = color_for_depth(&settings.bracket_palette, settings.colors, t.depth);
                        (t.range, colors.entry(color).or_insert_with(|| Rc::new(color.to_owned())).clone())
                    })
                    .collect()
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };
        let tag_starts: std::collections::HashSet<(u32, u32), crate::words::FastHash> =
            tag_words.iter().map(|(r, _)| (r.start.line, r.start.character)).collect();
        if settings.variables && !prose {
            let occ = scanner::words_with_docs(&scanned, from, to, a, settings.var_docs);
            let colored = color_words(settings, path, &occ, &tag_starts);
            Self::store_words(settings, WordSinks { words: &mut state.words, doc_words: &mut state.doc_words, backgrounds: &mut state.backgrounds, var_sel: &mut state.var_sel }, &occ, colored);
        }
        if !tag_words.is_empty() {
            if settings.tag_bg_opacity > 0 {
                state.backgrounds.extend(tag_words.iter().map(|(r, c)| deco(*r, Some(c.to_string()), Some(with_alpha(c, settings.tag_bg_opacity)))));
                state.backgrounds.sort_by_key(|d| (d.range.start.line, d.range.start.character));
            }
            state.words.extend(tag_words);
            state.words.sort_by_key(|(r, _)| (r.start.line, r.start.character));
        }
        state.arrows = arrows;
        h.code = scanned.code;
        let end = state.line_end(b.saturating_sub(1));
        Self::build_blocks(settings, state, &window_seed, Position::new(a, 0), end);
        Self::caret_from_brackets(state);
    }

    /// The caret's bracket pair and scope among the built brackets and tag pairs.
    fn caret_from_brackets(state: &mut FileState) {
        match state.caret_pos {
            Some((l, c)) => {
                state.caret = scanner::bracket_at(&state.brackets, l, c);
                state.scope = scanner::scope_at(&state.brackets, l, c);
                state.tag_scope = scanner::tag_scope_at(&state.tag_pairs, l, c);
            }
            None => {
                state.caret = None;
                state.scope = None;
                state.tag_scope = None;
            }
        }
    }

    /// Huge mode, window of very long lines: brackets, words and indents of
    /// a byte span around the caret (or the focus, or the window's center
    /// line). The bracket stack comes from the nearest checkpoint or mark,
    /// so depths match a scan from the top of the file.
    fn build_span(settings: &Settings, state: &mut FileState, path: &str) {
        let Some(h) = state.huge.as_mut() else { return };
        let (lo, hi) = state.window;
        let last = h.lines().saturating_sub(1);
        let center = h
            .focus
            .or_else(|| state.caret_pos.filter(|(l, _)| (lo..=hi).contains(l)).map(|(l, c)| Position::new(l, c)))
            .unwrap_or_else(|| Position::new(hi.saturating_sub(WINDOW_LINES).max(lo).min(last), 0));
        let c = h.byte_at(center);
        let window_end = h.byte((hi + 1).min(h.lines()));
        let (s, e) = span_around(&h.text, c, settings.brackets, settings.variables);
        let e = e.min(window_end.max(c));
        let (anchor, anchor_pos, open) = h.anchor_before_byte(s);
        #[cfg(test)]
        SPAN_SCAN_BYTES.set(SPAN_SCAN_BYTES.get().max(e - anchor));
        let scanned = scanner::Scanned { text: &h.text, code: std::mem::take(&mut h.code) };
        let bytes = h.text.as_bytes();
        let kinds = settings.kinds_for(path);
        // From the anchor to the span only the open stack is tracked.
        let (pos_s, open) = if settings.brackets && anchor < s {
            let run = scanner::scan_brackets_from(&scanned, kinds, anchor..s, anchor_pos, &open, false);
            (run.end, run.stack)
        } else {
            (walk(bytes, anchor, s, anchor_pos), open)
        };
        let mut span_seed = Vec::new();
        if settings.brackets {
            span_seed.clone_from(&open);
            let mut run = scanner::scan_brackets_from(&scanned, kinds, s..e, pos_s, &open, true);
            for br in &mut run.brackets {
                if br.partner.is_none() && !br.outside && matches!(br.ch, '(' | '[' | '{' | '<') {
                    br.outside = !h.complete() || !h.unmatched.contains(&(br.range.start.line, br.range.start.character));
                }
            }
            state.brackets = run.brackets;
            state.arrows = arrow_words(settings, &run.arrows);
        }
        if settings.indents {
            // Indents of the lines starting inside the span.
            let start = if s == 0 || bytes[s - 1] == b'\n' {
                Some((s, pos_s.line))
            } else {
                bytes[s..e].iter().position(|&b| b == b'\n').map(|i| (s + i + 1, pos_s.line + 1))
            };
            if let Some((ls, line)) = start.filter(|(ls, _)| *ls < e) {
                state.indents = scanner::scan_indents_from(&h.text[ls..e], h.indent_unit, line, &settings.indent_ignore);
            }
        }
        if settings.variables {
            let mut occ = scanner::words_with_docs(&scanned, s, e, pos_s.line, settings.var_docs);
            // Columns on the span's first line count from the span start.
            for w in occ.iter_mut().filter(|w| w.range.start.line == pos_s.line) {
                w.range.start.character += pos_s.character;
                w.range.end.character += pos_s.character;
            }
            let colored = color_words(settings, path, &occ, &Default::default());
            Self::store_words(settings, WordSinks { words: &mut state.words, doc_words: &mut state.doc_words, backgrounds: &mut state.backgrounds, var_sel: &mut state.var_sel }, &occ, colored);
        }
        // The caret may move over the middle half of the span (to the file's
        // ends where the span reaches them) before it is rebuilt.
        let keep_s = s + (c - s) / 2;
        let keep_e = c + (e - c) / 2;
        let pos_ks = walk(bytes, s, keep_s, pos_s);
        let pos_c = walk(bytes, keep_s, c, pos_ks);
        let pos_ke = walk(bytes, c, keep_e, pos_c);
        let pos_e = walk(bytes, keep_e, e, pos_ke);
        let keep_s = if s == 0 { Position::new(0, 0) } else { pos_ks };
        let keep_e = if e >= bytes.len() { Position::new(u32::MAX, u32::MAX) } else { pos_ke };
        h.code = scanned.code;
        h.built = (pos_s.line, pos_e.line + 1);
        h.span = Some((keep_s, keep_e));
        Self::build_blocks(settings, state, &span_seed, pos_s, pos_e);
        Self::caret_from_brackets(state);
    }
}

impl FileState {
    /// Whether `line:col` lies in a recorded comment (binary search).
    pub(super) fn in_comment(&self, line: u32, col: u32) -> bool {
        let at = openidea_plugin::Position::new(line, col);
        let i = self.comments.partition_point(|r| r.start <= at);
        i > 0 && at <= self.comments[i - 1].end
    }
}

/// Give back spare capacity of a vector kept between scans (more than an
/// eighth unused): an open file's state lives until it closes.
fn trim<T>(v: &mut Vec<T>) {
    if v.capacity() > v.len() + v.len() / 8 + 64 {
        v.shrink_to_fit();
    }
}

impl FileState {
    /// Trim the per-file vectors after a full scan.
    fn trim(&mut self) {
        trim(&mut self.brackets);
        trim(&mut self.arrows);
        trim(&mut self.words);
        trim(&mut self.doc_words);
        trim(&mut self.indents);
        trim(&mut self.backgrounds);
        trim(&mut self.comments);
        trim(&mut self.tag_pairs);
        trim(&mut self.lines);
    }
}
