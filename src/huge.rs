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
pub(crate) const MAX_OPEN_DEPTH: usize = 128;
/// Lines on each side of the caret in that window.
pub(crate) const WINDOW_LINES: u32 = 300;

/// Lines between stored line offsets.
const LINE_STRIDE: u32 = 16;

/// Every this many checkpoints one stores its whole stack; the others store
/// only what differs from it.
const KEY_EVERY: usize = 16;

/// Bracket stacks at every checkpoint, delta-encoded against the nearest
/// earlier key checkpoint: a deep stack that barely changes costs its
/// depth once per `KEY_EVERY` checkpoints instead of at each of them.
#[derive(Default)]
pub(crate) struct Checkpoints {
    keys: Vec<Vec<scanner::Open>>,
    /// Per checkpoint: `key[skip..skip + shared]` (the depth cap drops the
    /// bottom of a stack), then its own entries.
    deltas: Vec<(u16, u16, Box<[scanner::Open]>)>,
}

impl Checkpoints {
    pub(crate) fn len(&self) -> usize {
        self.deltas.len()
    }

    pub(crate) fn push(&mut self, stack: Vec<scanner::Open>) {
        let i = self.deltas.len();
        if i.is_multiple_of(KEY_EVERY) {
            self.deltas.push((0, stack.len() as u16, Box::default()));
            self.keys.push(stack);
            return;
        }
        let key = &self.keys[i / KEY_EVERY];
        let skip = stack.first().and_then(|f| key.iter().position(|o| o == f)).unwrap_or(key.len());
        let shared = key[skip..].iter().zip(&stack).take_while(|(a, b)| a == b).count();
        self.deltas.push((skip as u16, shared as u16, stack[shared..].into()));
    }

    /// The stack open at the start of checkpoint `i`.
    pub(crate) fn get(&self, i: usize) -> Vec<scanner::Open> {
        let Some(&(skip, shared, ref own)) = self.deltas.get(i) else { return Vec::new() };
        let (skip, shared) = (skip as usize, shared as usize);
        let key = &self.keys[i / KEY_EVERY];
        let mut v = Vec::with_capacity(shared + own.len());
        v.extend_from_slice(&key[skip..skip + shared]);
        v.extend_from_slice(own);
        v
    }

    pub(crate) fn truncate(&mut self, n: usize) {
        self.deltas.truncate(n);
        self.keys.truncate(n.div_ceil(KEY_EVERY));
    }

    /// Heap bytes held by the stacks.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        let open = std::mem::size_of::<scanner::Open>();
        self.keys.iter().map(|k| k.capacity() * open).sum::<usize>()
            + self.deltas.iter().map(|(_, _, d)| d.len() * open + std::mem::size_of::<(u16, u16, Box<[scanner::Open]>)>()).sum::<usize>()
    }

    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = Vec<scanner::Open>> + '_ {
        (0..self.len()).map(|i| self.get(i))
    }
}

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
    /// Byte offset of every `LINE_STRIDE`-th line start; the lines between
    /// are found by searching forward (16x less memory than every line).
    line_starts: Vec<u32>,
    /// Number of lines in the text.
    line_count: u32,
    /// Brackets open at the start of every `CHECKPOINT_LINES`-th line, for
    /// the indexed part of the file.
    pub(crate) checkpoints: Checkpoints,
    /// Lexer state at the start of each checkpoint, when the lexer stood
    /// exactly there; lets an edit resume indexing instead of restarting.
    snapshots: Vec<Option<Box<scanner::Lexer>>>,
    /// Snapshot taken with the pending `checkpoint_stack`.
    pending_snapshot: Option<Box<scanner::Lexer>>,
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
    fn sparse_line_offsets_match_every_line() {
        let _mock = openidea_plugin::mock::MockHost::install();
        let settings = Settings::load();
        for text in ["a\nbb\n\nccc\né\n".repeat(37), "x\n".repeat(32), "no newline".to_string(), "x\n".repeat(33) + "end"] {
            let h = Huge::new(text.clone(), "a.rs", &settings);
            let mut starts = vec![0];
            starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
            assert_eq!(h.lines() as usize, starts.len());
            for (l, &b) in starts.iter().enumerate() {
                assert_eq!(h.byte(l as u32), b, "line {l}");
            }
            assert_eq!(h.byte(h.lines()), text.len());
        }
    }

    #[test]
    fn reuse_matches_fresh_with_deep_unclosed_stacks() {
        let _mock = openidea_plugin::mock::MockHost::install();
        let settings = Settings::load();
        // Unclosed openers past the depth cap, then ordinary nesting.
        let base = format!("{}{}", "(\n".repeat(3000), "{ [x] }\n(\n".repeat(6000));
        for at in [base.len() / 2, base.len() * 9 / 10] {
            let mut old = Box::new(Huge::new(base.clone(), "a.rs", &settings));
            index_fully(&mut old, &settings);
            for (i, c) in old.checkpoints.iter().enumerate() {
                assert!(c.len() <= MAX_OPEN_DEPTH, "checkpoint {i}");
            }
            let mut edited = base.clone();
            edited.insert_str(at, "(\n");
            let mut fresh = Huge::new(edited.clone(), "a.rs", &settings);
            index_fully(&mut fresh, &settings);
            let mut reused = Huge::reuse(old, edited, "a.rs", &settings);
            assert!(reused.indexed > 0);
            index_fully(&mut reused, &settings);
            let pos = |c: Vec<scanner::Open>| c.iter().map(|o| (o.line, o.col)).collect::<Vec<_>>();
            assert!(reused.checkpoints.iter().map(pos).eq(fresh.checkpoints.iter().map(pos)), "edit at {at}");
            assert_eq!(reused.unmatched, fresh.unmatched, "edit at {at}");
        }
    }

    #[test]
    fn reuse_after_edit_matches_a_fresh_index() {
        let _mock = openidea_plugin::mock::MockHost::install();
        let settings = Settings::load();
        let base = "fn a() {\n  let s = \"}\"; /* ( */ (x[1])\n}\n".repeat(12_000);
        for (at, insert) in [(base.len() / 2, "{ ( "), (10, "\"/*"), (base.len() - 3, ")]}"), (base.len() / 3, "\n\n")] {
            let mut old = Box::new(Huge::new(base.clone(), "a.rs", &settings));
            index_fully(&mut old, &settings);
            let mut edited = base.clone();
            edited.insert_str(at, insert);
            let mut fresh = Huge::new(edited.clone(), "a.rs", &settings);
            index_fully(&mut fresh, &settings);
            let mut reused = Huge::reuse(old, edited, "a.rs", &settings);
            if at > base.len() / 2 - 1 {
                assert!(reused.indexed > 0, "edit at {at} should resume past the top");
            }
            index_fully(&mut reused, &settings);
            assert_eq!(reused.checkpoints.len(), fresh.checkpoints.len());
            for (x, y) in reused.checkpoints.iter().zip(fresh.checkpoints.iter()) {
                assert_eq!(x.iter().map(|o| (o.line, o.col)).collect::<Vec<_>>(), y.iter().map(|o| (o.line, o.col)).collect::<Vec<_>>());
            }
            assert_eq!(reused.unmatched, fresh.unmatched, "edit at {at}");
            assert_eq!(reused.line_starts, fresh.line_starts, "edit at {at}");
            assert_eq!(reused.line_count, fresh.line_count, "edit at {at}");
            assert!((0..=fresh.line_count).all(|l| reused.byte(l) == fresh.byte(l)));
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
        let mut line = (line_starts.len() as u32 - 1) * LINE_STRIDE;
        for (i, _) in text.as_bytes()[from..].iter().enumerate().filter(|(_, b)| **b == b'\n') {
            line += 1;
            if line.is_multiple_of(LINE_STRIDE) {
                line_starts.push((from + i) as u32 + 1);
            }
        }
        let line_count = line + 1;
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
            line_count,
            checkpoints: Checkpoints::default(),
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
        let mark = old.line_starts.partition_point(|&s| s as usize <= diff).saturating_sub(1);
        let from = old.line_starts[mark] as usize;
        let line = mark as u32 * LINE_STRIDE + a[from..diff.min(a.len())].iter().filter(|&&c| c == b'\n').count() as u32;
        // Lines starting at or before the first change start at the same
        // offsets: only the rest of the text is searched for line breaks.
        let known = old.line_starts[..=mark].to_vec();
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
        h.lexer = *lexer;
        h.lexed = at;
        h.indexed = at;
        h.position = openidea_plugin::Position::new(start_line, 0);
        h.stack = old.checkpoints.get(k);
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

    #[cfg(test)]
    pub(crate) fn checkpoint_bytes(&self) -> usize {
        self.checkpoints.bytes()
    }

    /// Return the number of indexed line offsets.
    pub(crate) fn lines(&self) -> u32 {
        self.line_count
    }

    /// Return the byte offset for a line, clamped to the end of the text.
    pub(crate) fn byte(&self, line: u32) -> usize {
        if line >= self.line_count {
            return self.text.len();
        }
        let bytes = self.text.as_bytes();
        let mut at = self.line_starts[(line / LINE_STRIDE) as usize] as usize;
        for _ in 0..line % LINE_STRIDE {
            at += bytes[at..].iter().position(|&b| b == b'\n').map_or(bytes.len() - at, |p| p + 1);
        }
        at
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
                // Only at key checkpoints: an edit re-indexes from at most
                // `KEY_EVERY` checkpoints earlier, for a fraction of the memory.
                let key = self.checkpoints.len().is_multiple_of(KEY_EVERY);
                self.pending_snapshot = (key && self.lexed == self.indexed).then(|| Box::new(self.lexer.clone()));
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

