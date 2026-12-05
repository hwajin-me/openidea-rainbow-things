//! Per-file scan state and window construction.

use std::rc::Rc;

use openidea_plugin::{host, LogLevel, Range, StyledDecoration};

use crate::huge::{window_around, Huge, HUGE_BYTES, CHECKPOINT_LINES};
use crate::palette::{color_for_depth, with_alpha};
use crate::render::deco;
use crate::scanner::{self, Bracket, Lang};
use crate::settings::Settings;
use crate::words::{arrow_words, color_words};
use crate::RainbowThings;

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
    /// Hash of the scanned text, to skip rescans of unchanged text.
    pub(super) text_hash: u64,
    /// Hash of the last published items, to skip identical publishes
    /// (each one repaints the editor and flickers).
    pub(super) published: Option<u64>,
    /// Hash of the most recently published caret decorations.
    pub(super) caret_published: Option<u64>,
    /// Last caret position, to recompute the pair and scope after a rescan.
    pub(super) caret_pos: Option<(u32, u32)>,
    /// Lines whose backgrounds are published in a large file.
    pub(super) window: (u32, u32),
    /// Set for huge files; see `Huge`.
    pub(super) huge: Option<Box<Huge>>,
    /// Per line: leading whitespace width (UTF-16) and whether it is blank.
    pub(super) lines: Vec<(u32, bool, u32)>,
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

/// Leading whitespace width, blankness and UTF-16 length of one line.
fn line_metrics(l: &str) -> (u32, bool, u32) {
    let l = l.strip_suffix('\r').unwrap_or(l);
    let b = l.as_bytes();
    let lead = b.iter().take_while(|c| **c == b' ' || **c == b'\t').count();
    let ascii = l.is_ascii();
    let len = if ascii { b.len() } else { l.encode_utf16().count() };
    let blank = if ascii { b[lead..].iter().all(u8::is_ascii_whitespace) } else { l.trim().is_empty() };
    (lead as u32, blank, len as u32)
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
        if settings.var_background {
            out.backgrounds.extend(code.into_iter().map(|(r, c)| deco(r, None, Some(with_alpha(&c, 30)))));
        } else {
            *out.words = code;
        }
    }

    /// Scan a file into its state; false when it cannot be read.
    pub(super) fn scan(&mut self, path: &str, version: Option<u64>) -> bool {
        let settings = self.settings();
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
        let old_huge = state.huge.take();
        state.lines = if text.len() > HUGE_BYTES { Vec::new() } else { text.split('\n').map(line_metrics).collect() };
        let ext = crate::settings::file_ext(path);
        if text.len() > settings.max_file_chars || settings.disabled_ext.contains(&ext) {
            state.caret = None;
            state.scope = None;
            return true;
        }
        if text.len() > 1_000_000 {
            host::log(LogLevel::Info, &format!("rainbow-things: scanning {path} ({} bytes)", text.len()));
        }
        if text.len() > HUGE_BYTES {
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
        let scanned = scanner::scan(text, &Lang::for_path(path), settings.skip);
        let mut arrows = Vec::new();
        if settings.brackets {
            let run = scanner::scan_brackets_range(&scanned, settings.kinds_for(path), 0, text.len(), 0, &[], true);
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
            let unit = settings.indent_auto.then(|| scanner::detect_indent(text)).flatten().unwrap_or(settings.indent_width);
            state.indents = scanner::scan_indents_from(text, unit, 0, &settings.indent_ignore);
        }
        let tag_words: Vec<(Range, Rc<String>)> = if settings.brackets && settings.tags && settings.tag_extensions.contains(&ext) {
            let mut colors = std::collections::HashMap::new();
            scanner::scan_tags(text)
                .into_iter()
                .map(|t| {
                    let color = color_for_depth(&settings.bracket_palette, settings.colors, t.depth);
                    (t.range, colors.entry(color).or_insert_with(|| Rc::new(color.to_owned())).clone())
                })
                .collect()
        } else {
            Vec::new()
        };
        let tag_starts: std::collections::HashSet<(u32, u32)> =
            tag_words.iter().map(|(r, _)| (r.start.line, r.start.character)).collect();
        if settings.variables {
            let occ = scanner::words_with_docs(&scanned, 0, text.len(), 0, settings.var_docs);
            let colored = color_words(&settings, path, &occ, &tag_starts);
            Self::store_words(&settings, WordSinks { words: &mut state.words, doc_words: &mut state.doc_words, backgrounds: &mut state.backgrounds }, &occ, colored);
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
        true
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
        let scanned = scanner::Scanned { text: &h.text, code: std::mem::take(&mut h.code) };
        state.brackets.clear();
        state.arrows.clear();
        state.indents.clear();
        state.words.clear();
        state.doc_words.clear();
        state.backgrounds.clear();
        if !ready {
            // Indents need no lexing: scan just the window, not everything
            // from the last checkpoint (which can be millions of lines back).
            if settings.indents {
                let window_start = lo.clamp(a, b);
                let window_from = h.byte(window_start);
                state.indents = scanner::scan_indents_from(&h.text[window_from..to], h.indent_unit, window_start, &settings.indent_ignore);
            }
            h.code = scanned.code;
            state.caret = None;
            state.scope = None;
            return;
        }
        let mut arrows = Vec::new();
        if settings.brackets {
            let open = h.checkpoints.get(first as usize);
            let mut run = scanner::scan_brackets_range(&scanned, settings.kinds_for(path), from, to, a, &open, true);
            for br in &mut run.brackets {
                // Still open at the window's end, but closed further down.
                // Until the whole file is indexed it is assumed to close.
                if br.partner.is_none() && !br.outside && matches!(br.ch, '(' | '[' | '{' | '<') {
                    br.outside = !h.complete() || !h.unmatched.contains(&(br.range.start.line, br.range.start.character));
                }
            }
            state.brackets = run.brackets;
            arrows = arrow_words(settings, &run.arrows);
        }
        if settings.indents {
            state.indents = scanner::scan_indents_from(&h.text[from..to], h.indent_unit, a, &settings.indent_ignore);
        }
        if settings.variables {
            let occ = scanner::words_with_docs(&scanned, from, to, a, settings.var_docs);
            let colored = color_words(settings, path, &occ, &Default::default());
            Self::store_words(settings, WordSinks { words: &mut state.words, doc_words: &mut state.doc_words, backgrounds: &mut state.backgrounds }, &occ, colored);
        }
        state.arrows = arrows;
        h.code = scanned.code;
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
    }

}
