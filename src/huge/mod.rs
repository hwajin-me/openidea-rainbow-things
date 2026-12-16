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
/// Unmatched brackets remembered for a huge file; past this, more strays
/// simply keep their depth color (bounds memory on pathological input).
pub(crate) const MAX_UNMATCHED: usize = 200_000;

pub(crate) const WINDOW_LINES: u32 = 600;

/// Lines between stored line offsets.
const LINE_STRIDE: u32 = 16;

mod checkpoints;
pub(crate) use checkpoints::Checkpoints;
use checkpoints::KEY_EVERY;
mod span;
pub(crate) use span::{span_around, walk, Mark, LONG_WINDOW_BYTES, MARK_BYTES};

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
    /// Bracket stacks inside checkpoint segments longer than `MARK_BYTES`
    /// (very long lines), every `MARK_BYTES` bytes, sorted by offset.
    pub(crate) marks: Vec<Mark>,
    /// Set when the window is a byte span: the caret may move inside these
    /// positions without the span being rebuilt.
    pub(crate) span: Option<(openidea_plugin::Position, openidea_plugin::Position)>,
    /// Where a span is centered instead of the caret (a scrolled-to range).
    pub(crate) focus: Option<openidea_plugin::Position>,
}

#[cfg(test)]
mod tests;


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
        Self::with_lines(text, vec![0], path, settings, None)
    }

    /// Like `new`, with the line starts up to the last of `line_starts`
    /// already known (they are extended to the end of the text).
    fn with_lines(text: String, mut line_starts: Vec<u32>, path: &str, settings: &Settings, known_indent: Option<u32>) -> Huge {
        let from = *line_starts.last().unwrap_or(&0) as usize;
        let mut line = (line_starts.len() as u32 - 1) * LINE_STRIDE;
        let rest = &text.as_bytes()[from..];
        line_starts.reserve(rest.len() / (32 * LINE_STRIDE as usize) + 1);
        // SWAR 8-byte newline scan: checks 8 bytes per word instead of 1.
        // Add within each byte's low seven bits. A subtraction-based
        // zero test can borrow into the next byte and count LF + VT twice.
        const LOW: u64 = 0x7f7f_7f7f_7f7f_7f7f;
        const HI: u64 = 0x8080_8080_8080_8080;
        const NL: u64 = 0x0a0a_0a0a_0a0a_0a0a;
        let (chunks, tail) = rest.as_chunks::<8>();
        let mut base = from;
        for chunk in chunks {
            let x = u64::from_le_bytes(*chunk) ^ NL;
            let mut m = !(((x & LOW) + LOW) | x) & HI;
            while m != 0 {
                let idx = (m.trailing_zeros() >> 3) as usize;
                m &= m - 1;
                line += 1;
                if line.is_multiple_of(LINE_STRIDE) {
                    line_starts.push((base + idx) as u32 + 1);
                }
            }
            base += 8;
        }
        for (idx, &b) in tail.iter().enumerate() {
            if b == b'\n' {
                line += 1;
                if line.is_multiple_of(LINE_STRIDE) {
                    line_starts.push((base + idx) as u32 + 1);
                }
            }
        }
        let line_count = line + 1;
        // Millions of offsets otherwise retain nearly twice their live allocation.
        line_starts.shrink_to_fit();
        let indent_unit = known_indent.unwrap_or_else(|| {
            settings
                .indent_auto
                .then(|| {
                    let mut end = text.len().min(1_000_000);
                    while !text.is_char_boundary(end) {
                        end -= 1;
                    }
                    scanner::detect_indent(&text[..end])
                })
                .flatten()
                .unwrap_or(settings.indent_width)
        });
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
            marks: Vec::new(),
            span: None,
            focus: None,
        }
    }

    /// Index `text`, an edited version of `old`'s text: the checkpoints
    /// before the first changed byte are kept, so an edit costs a re-index
    /// from there instead of from the top of the file.
    pub(crate) fn reuse(old: Box<Huge>, text: String, path: &str, settings: &Settings) -> Huge {
        if old.fingerprint != settings.fingerprint || old.lang != Lang::for_path(path) {
            drop(old);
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
        let known_indent = (diff >= 1_000_000).then_some(old.indent_unit);
        let mut h = Huge::with_lines(text, known, path, settings, known_indent);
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
        h.marks = old.marks;
        h.marks.retain(|m| (m.at as usize) < at);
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
            // A segment of very long lines is indexed `MARK_BYTES` at a time,
            // each piece leaving a mark, so a window can start inside a line.
            let seg_start = self.byte(start);
            let long = checkpoint_end - seg_start > MARK_BYTES;
            if long {
                let mut mark = seg_start + ((self.indexed - seg_start) / MARK_BYTES + 1) * MARK_BYTES;
                // Forward to a char boundary: rounding down could stall here.
                while mark < self.text.len() && !self.text.is_char_boundary(mark) { mark += 1; }
                to = to.min(mark);
            }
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
            let room = MAX_UNMATCHED.saturating_sub(self.unmatched.len());
            self.unmatched.extend(run.unmatched.into_iter().take(room));
            self.stack = run.stack;
            // Unclosed openers would otherwise grow every later checkpoint
            // (quadratic memory): the outermost overflow stays unmatched.
            if self.stack.len() > MAX_OPEN_DEPTH {
                let extra = self.stack.len() - MAX_OPEN_DEPTH;
                let seg = self.checkpoints.len() as u32;
                for o in self.stack.drain(..extra) {
                    if self.unmatched.len() < MAX_UNMATCHED && self.unmatched.insert((o.line, o.col)) {
                        self.late.push((seg, (o.line, o.col)));
                    }
                }
            }
            self.position = run.end;
            self.indexed = to;
            if long && to < checkpoint_end {
                self.marks.push(Mark { at: to as u32, pos: run.end, stack: self.stack.as_slice().into() });
            }
            if to == checkpoint_end {
                self.checkpoints.push(self.checkpoint_stack.take().unwrap());
                self.snapshots.push(self.pending_snapshot.take());
            }
        }
        INDEX_BUDGET.with(|b| b.set(b.get().saturating_sub(self.indexed - begin)));
        if self.complete() {
            for o in &self.stack {
                if self.unmatched.len() < MAX_UNMATCHED && self.unmatched.insert((o.line, o.col)) {
                    self.late.push((u32::MAX, (o.line, o.col)));
                }
            }
            return true;
        }
        false
    }
}

