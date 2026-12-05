//! Incremental huge-file indexing and per-call CPU budgets.

use crate::{scanner, settings::Settings};
use crate::scanner::{Lang, Skip};

/// Files above this many bytes run in huge mode: one indexing pass, then
/// brackets, words and indents only for the lines around the caret. This
/// keeps memory far below the host's 256 MiB plugin limit for files with
/// millions of lines.
pub(crate) const HUGE_BYTES: usize = 4_000_000;
/// Lines between bracket-stack checkpoints in huge mode.
pub(crate) const CHECKPOINT_LINES: u32 = 256;
/// Deepest bracket nesting a huge-file index tracks.
pub(crate) const MAX_OPEN_DEPTH: usize = 512;
/// Lines on each side of the caret in that window.
pub(crate) const WINDOW_LINES: u32 = 300;

/// Index of a huge file: enough to scan any window of lines quickly.
///
/// The host gives each plugin call a fixed CPU budget, which one pass over a
/// file with millions of lines can exceed. So the file is lexed and indexed
/// in pieces: on open only up to the visible lines, then a few megabytes
/// more on each later event until the whole file is done.
pub(crate) struct Huge {
    /// Source text classified by the scan.
    pub(crate) text: String,
    lang: Lang,
    /// Bitset identifying code bytes outside skipped content.
    pub(crate) code: scanner::Bits,
    /// Bytes before this are lexed.
    lexed: usize,
    lexer: scanner::Lexer,
    indexed: usize,
    position: openidea_plugin::Position,
    checkpoint_stack: Option<Vec<scanner::Open>>,
    /// Byte offset of every line start.
    line_starts: Vec<u32>,
    /// Brackets open at the start of every `CHECKPOINT_LINES`-th line, for
    /// the indexed part of the file.
    pub(crate) checkpoints: Vec<Vec<scanner::Open>>,
    /// Brackets open where indexing stopped.
    stack: Vec<scanner::Open>,
    /// Brackets known to match nothing.
    pub(crate) unmatched: std::collections::HashSet<(u32, u32)>,
    /// Detected or configured number of spaces per indent level.
    pub(crate) indent_unit: u32,
    /// The lines whose brackets, words and indents are in the state.
    pub(crate) built: (u32, u32),
    /// The window was built before indexing reached it (indents only).
    pub(crate) pending: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_chunks_preserve_bracket_positions_and_stacks() {
        let _mock = openidea_plugin::mock::MockHost::install();
        let settings = Settings::load();
        let text = "{\n  é([]) /* } */\n}\n)\n".repeat(70);
        let full = scanner::scan(&text, &Lang::for_path("a.rs"), settings.skip);
        let run = scanner::scan_brackets_range(&full, settings.kinds, 0, text.len(), 0, &[], false);
        let mut expected: std::collections::HashSet<_> = run.unmatched.into_iter().collect();
        expected.extend(run.stack.iter().map(|o| (o.line, o.col)));
        let mut h = Huge::new(text, "a.rs", &settings);
        assert_eq!(h.line_starts.len(), h.line_starts.capacity());
        while !h.complete() {
            INDEX_BUDGET.with(|b| b.set(7));
            let before = h.indexed;
            h.advance(&settings, u32::MAX, 0);
            assert!((1..=7).contains(&(h.indexed - before)));
        }
        assert_eq!(h.unmatched, expected);
        assert!(h.stack.is_empty());
        reset_index_budget();
    }

    #[test]
    fn long_tokens_and_checkpoint_chunks_obey_call_budget() {
        let _mock = openidea_plugin::mock::MockHost::install();
        let settings = Settings::load();
        for prefix in ["{/*", "{\"", "{ "] {
            // One enormous checkpoint, including an unterminated comment/string.
            let text = format!("{prefix}{}", "x".repeat(MAX_INDEX_BYTES_PER_CALL * 2 + 31));
            let mut h = Huge::new(text, "a.rs", &settings);
            let mut calls = 0;
            while !h.complete() {
                reset_index_budget();
                let before = h.indexed;
                h.advance(&settings, u32::MAX, 0);
                assert!(h.indexed > before);
                assert!(h.indexed - before <= MAX_INDEX_BYTES_PER_CALL);
                assert_eq!(h.lexed, h.indexed);
                // Repeated advances in the same host call share its budget.
                h.advance(&settings, u32::MAX, 0);
                assert!(h.indexed - before <= MAX_INDEX_BYTES_PER_CALL);
                calls += 1;
            }
            assert_eq!(calls, 3);
            assert_eq!(h.checkpoints.len(), 1);
            assert!(h.unmatched.contains(&(0, 0)));
            assert_eq!(h.stack.len(), 1);
            assert_eq!(h.code.get(h.text.len() - 1), prefix == "{ ");
        }
    }
}

/// Most bytes indexed in one call, so a jump far into an unindexed file
/// never exceeds the host's per-call CPU budget; the rest follows on later
/// events.
pub(crate) const MAX_INDEX_BYTES_PER_CALL: usize = 15_000_000;

thread_local! {
    /// Bytes still allowed to be indexed in the current host call.
    static INDEX_BUDGET: std::cell::Cell<usize> = const { std::cell::Cell::new(MAX_INDEX_BYTES_PER_CALL) };
}

/// Start of a host call: the full indexing budget is available again.
pub(crate) fn reset_index_budget() {
    INDEX_BUDGET.with(|b| b.set(MAX_INDEX_BYTES_PER_CALL));
}
/// Bytes indexed per call after the first.
pub(crate) const INDEX_STEP_BYTES: usize = 3_000_000;

impl Huge {
    /// Initialize line offsets and scan metadata for a huge file.
    pub(crate) fn new(text: String, path: &str, settings: &Settings) -> Huge {
        let mut line_starts = vec![0u32];
        line_starts.extend(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i as u32 + 1));
        // Millions of offsets otherwise retain nearly twice their live allocation.
        line_starts.shrink_to_fit();
        let indent_unit = settings
            .indent_auto
            .then(|| {
                let mut end = text.len().min(1_000_000);
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                scanner::detect_indent(&text[..end])
            })
            .flatten()
            .unwrap_or(settings.indent_width);
        Huge {
            code: scanner::Bits::ones(text.len()),
            text,
            lang: Lang::for_path(path),
            lexed: 0,
            lexer: scanner::Lexer::default(),
            indexed: 0,
            position: openidea_plugin::Position::new(0, 0),
            checkpoint_stack: None,
            line_starts,
            checkpoints: Vec::new(),
            stack: Vec::new(),
            unmatched: Default::default(),
            indent_unit,
            built: (1, 0),
            pending: false,
        }
    }

    /// Return the number of indexed line offsets.
    pub(crate) fn lines(&self) -> u32 {
        self.line_starts.len() as u32
    }

    /// Return the byte offset for a line, clamped to the end of the text.
    pub(crate) fn byte(&self, line: u32) -> usize {
        self.line_starts.get(line as usize).map_or(self.text.len(), |b| *b as usize)
    }

    /// Whether bracket indexing has reached the end of the file.
    pub(crate) fn complete(&self) -> bool {
        self.indexed >= self.text.len()
    }

    /// Advance lexical classification through this byte offset.
    pub(crate) fn lex_to(&mut self, to: usize, skip: Skip) {
        if self.lexed < to {
            self.lexer.advance(&self.text, &self.lang, skip, &mut self.code, self.lexed, to);
            self.lexed = to;
        }
    }

    /// Index checkpoints until line `line` is covered and, beyond that, about
    /// `extra` more bytes. Returns whether the index just became complete.
    pub(crate) fn advance(&mut self, settings: &Settings, line: u32, extra: usize) -> bool {
        if self.complete() {
            return false;
        }
        let mut budget_end: Option<usize> = None;
        let begin = self.indexed;
        let cap = begin.saturating_add(INDEX_BUDGET.with(|b| b.get()));
        while !self.complete() && self.indexed < cap {
            let start = self.checkpoints.len() as u32 * CHECKPOINT_LINES;
            if start > line {
                let end = *budget_end.get_or_insert(self.indexed + extra);
                if self.indexed >= end { break; }
            }
            let next = (start + CHECKPOINT_LINES).min(self.lines());
            let checkpoint_end = self.byte(next);
            let mut to = checkpoint_end.min(cap);
            while !self.text.is_char_boundary(to) { to -= 1; }
            if to == self.indexed { break; }
            self.checkpoint_stack.get_or_insert_with(|| self.stack.clone());
            self.lex_to(to, settings.skip);
            let scanned = scanner::Scanned { text: &self.text, code: std::mem::take(&mut self.code) };
            // With brackets disabled, still advance line/column without any kinds.
            let mut kinds = settings.kinds;
            if !settings.brackets { kinds.round = false; kinds.square = false; kinds.curly = false; kinds.angle = false; }
            let run = scanner::scan_brackets_from(&scanned, kinds, self.indexed..to, self.position, &self.stack, false);
            self.code = scanned.code;
            self.unmatched.extend(run.unmatched);
            self.stack = run.stack;
            // Unclosed openers would otherwise grow every later checkpoint
            // (quadratic memory): the outermost overflow stays unmatched.
            if self.stack.len() > MAX_OPEN_DEPTH {
                let extra = self.stack.len() - MAX_OPEN_DEPTH;
                self.unmatched.extend(self.stack.drain(..extra).map(|o| (o.line, o.col)));
            }
            self.position = run.end;
            self.indexed = to;
            if to == checkpoint_end {
                self.checkpoints.push(self.checkpoint_stack.take().unwrap());
            }
        }
        INDEX_BUDGET.with(|b| b.set(b.get().saturating_sub(self.indexed - begin)));
        if self.complete() {
            self.unmatched.extend(self.stack.iter().map(|o| (o.line, o.col)));
            return true;
        }
        false
    }
}

