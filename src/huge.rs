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

/// The `WINDOW_LINES`-wide line window centered on `line`.
pub(crate) fn window_around(line: u32) -> (u32, u32) {
    (line.saturating_sub(WINDOW_LINES), line + WINDOW_LINES)
}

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
    /// Lexer state at the start of each checkpoint, when the lexer stood
    /// exactly there; lets an edit resume indexing instead of restarting.
    snapshots: Vec<Option<scanner::Lexer>>,
    /// Snapshot taken with the pending `checkpoint_stack`.
    pending_snapshot: Option<scanner::Lexer>,
    /// Unmatched positions added after their own segment (depth overflow,
    /// openers left at the end): `(segment, position)`.
    late: Vec<(u32, (u32, u32))>,
    /// Settings fingerprint the index was built with.
    fingerprint: u64,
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

    fn index_fully(h: &mut Huge, settings: &Settings) {
        while !h.complete() {
            INDEX_BUDGET.with(|b| b.set(MAX_INDEX_BYTES_PER_CALL));
            h.advance(settings, u32::MAX, usize::MAX);
        }
    }

    #[test]
    #[ignore]
    fn bench_reindex_after_edit() {
        let _mock = openidea_plugin::mock::MockHost::install();
        let settings = Settings::load();
        let base = "fn a(x: Vec<u8>) {\n    let s = \"(\"; /* { */ f(x[1], |y| { y + 1 });\n}\n".repeat(700_000);
        let mut old = Box::new(Huge::new(base.clone(), "a.rs", &settings));
        index_fully(&mut old, &settings);
        let mut edited = base.clone();
        edited.insert(base.len() * 9 / 10, 'x');
        let t = std::time::Instant::now();
        let mut fresh = Huge::new(edited.clone(), "a.rs", &settings);
        index_fully(&mut fresh, &settings);
        let full = t.elapsed();
        let t = std::time::Instant::now();
        let mut reused = Huge::reuse(old, edited, "a.rs", &settings);
        index_fully(&mut reused, &settings);
        println!("re-index after an edit at 90%: fresh {full:?}, reuse {:?}", t.elapsed());
    }

    #[test]
    fn reuse_after_edit_matches_a_fresh_index() {
        let _mock = openidea_plugin::mock::MockHost::install();
        let settings = Settings::load();
        let base = "fn a() {\n  let s = \"}\"; /* ( */ (x[1])\n}\n".repeat(4000);
        for (at, insert) in [(base.len() / 2, "{ ( "), (10, "\"/*"), (base.len() - 3, ")]}"), (base.len() / 3, "\n\n")] {
            let mut old = Box::new(Huge::new(base.clone(), "a.rs", &settings));
            index_fully(&mut old, &settings);
            let mut edited = base.clone();
            edited.insert_str(at, insert);
            let mut fresh = Huge::new(edited.clone(), "a.rs", &settings);
            index_fully(&mut fresh, &settings);
            let mut reused = Huge::reuse(old, edited, "a.rs", &settings);
            if at > 10_000 {
                assert!(reused.indexed > 0, "edit at {at} should resume past the top");
            }
            index_fully(&mut reused, &settings);
            assert_eq!(reused.checkpoints.len(), fresh.checkpoints.len());
            for (x, y) in reused.checkpoints.iter().zip(&fresh.checkpoints) {
                assert_eq!(x.iter().map(|o| (o.line, o.col)).collect::<Vec<_>>(), y.iter().map(|o| (o.line, o.col)).collect::<Vec<_>>());
            }
            assert_eq!(reused.unmatched, fresh.unmatched, "edit at {at}");
            assert_eq!(reused.line_starts, fresh.line_starts, "edit at {at}");
            assert!((0..reused.text.len()).all(|i| reused.code.get(i) == fresh.code.get(i)));
        }
    }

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
        Self::with_lines(text, vec![0], path, settings)
    }

    /// Like `new`, with the line starts up to the last of `line_starts`
    /// already known (they are extended to the end of the text).
    fn with_lines(text: String, mut line_starts: Vec<u32>, path: &str, settings: &Settings) -> Huge {
        let from = *line_starts.last().unwrap_or(&0) as usize;
        line_starts.extend(text.as_bytes()[from..].iter().enumerate().filter(|(_, b)| **b == b'\n').map(|(i, _)| (from + i) as u32 + 1));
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
            snapshots: Vec::new(),
            pending_snapshot: None,
            late: Vec::new(),
            fingerprint: settings.fingerprint,
            indent_unit,
            built: (1, 0),
            pending: false,
        }
    }

    /// Index `text`, an edited version of `old`'s text: the checkpoints
    /// before the first changed byte are kept, so an edit costs a re-index
    /// from there instead of from the top of the file.
    pub(crate) fn reuse(old: Box<Huge>, text: String, path: &str, settings: &Settings) -> Huge {
        if old.fingerprint != settings.fingerprint || old.lang != Lang::for_path(path) {
            return Huge::new(text, path, settings);
        }
        let (a, b) = (old.text.as_bytes(), text.as_bytes());
        let n = a.len().min(b.len());
        // Compare 4 KiB blocks first, then bytes inside the differing block.
        let block = (0..n).step_by(4096).find(|&i| a[i..n.min(i + 4096)] != b[i..n.min(i + 4096)]).unwrap_or(n);
        let diff = (block..n).find(|&i| a[i] != b[i]).unwrap_or(n);
        let line = old.line_starts.partition_point(|&s| s as usize <= diff).saturating_sub(1) as u32;
        // Lines starting at or before the first change start at the same
        // offsets: only the rest of the text is searched for line breaks.
        let known = old.line_starts[..=line as usize].to_vec();
        let mut h = Huge::with_lines(text, known, path, settings);
        let mut k = (line / CHECKPOINT_LINES) as usize;
        k = k.min(old.checkpoints.len().saturating_sub(1));
        while k > 0 && old.snapshots.get(k).is_none_or(|s| s.is_none()) {
            k -= 1;
        }
        let Some(Some(lexer)) = old.snapshots.get(k).cloned() else { return h };
        let start_line = k as u32 * CHECKPOINT_LINES;
        let at = h.byte(start_line);
        if at != old.byte(start_line) || at > diff {
            return h;
        }
        let mut old = *old;
        // Free the previous text before the rest is copied: two full
        // copies of a huge file need not be alive together.
        drop(std::mem::take(&mut old.text));
        h.code = scanner::Bits::with_prefix(&old.code, at, h.text.len());
        h.lexer = lexer;
        h.lexed = at;
        h.indexed = at;
        h.position = openidea_plugin::Position::new(start_line, 0);
        h.stack = old.checkpoints[k].clone();
        h.checkpoints = old.checkpoints;
        h.checkpoints.truncate(k);
        h.snapshots = old.snapshots;
        h.snapshots.truncate(k);
        h.unmatched = old.unmatched;
        for (seg, p) in &old.late {
            if *seg as usize >= k {
                h.unmatched.remove(p);
            }
        }
        h.unmatched.retain(|p| p.0 < start_line);
        h.late = old.late.into_iter().filter(|(seg, _)| (*seg as usize) < k).collect();
        h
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
            if self.checkpoint_stack.is_none() {
                self.checkpoint_stack = Some(self.stack.clone());
                self.pending_snapshot = (self.lexed == self.indexed).then(|| self.lexer.clone());
            }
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
                let seg = self.checkpoints.len() as u32;
                for o in self.stack.drain(..extra) {
                    self.unmatched.insert((o.line, o.col));
                    self.late.push((seg, (o.line, o.col)));
                }
            }
            self.position = run.end;
            self.indexed = to;
            if to == checkpoint_end {
                self.checkpoints.push(self.checkpoint_stack.take().unwrap());
                self.snapshots.push(self.pending_snapshot.take());
            }
        }
        INDEX_BUDGET.with(|b| b.set(b.get().saturating_sub(self.indexed - begin)));
        if self.complete() {
            for o in &self.stack {
                self.unmatched.insert((o.line, o.col));
                self.late.push((u32::MAX, (o.line, o.col)));
            }
            return true;
        }
        false
    }
}

