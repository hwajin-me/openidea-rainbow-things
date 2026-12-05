//! Byte spans inside very long lines: intra-line marks and span bounds.
//!
//! A window of whole lines cannot show a minified file (one line of
//! megabytes): its items exceed the host limits. Such a window becomes a
//! byte span around the caret instead, scanned from the nearest checkpoint
//! or mark, so depth colors match a scan from the top of the file.

use openidea_plugin::Position;

use super::{Huge, CHECKPOINT_LINES};
use crate::scanner::Open;

/// Bytes between marks inside a long checkpoint segment.
pub(crate) const MARK_BYTES: usize = 64 << 10;
/// A window spanning more bytes than this is shown as a byte span.
pub(crate) const LONG_WINDOW_BYTES: usize = 2 << 20;
/// Widest span around the caret.
pub(crate) const MAX_SPAN_BYTES: usize = 256 << 10;
/// Estimated items (brackets and words) a span stops growing at: below the
/// host's per-file item limit, with room for arrows and indents.
pub(crate) const SPAN_ITEMS: usize = 8_000;
/// Bytes a span grows by on each side per step.
const SPAN_STEP: usize = 1 << 10;

/// Brackets open at byte `at` (a char boundary inside a long segment).
pub(crate) struct Mark {
    pub(crate) at: u32,
    pub(crate) pos: Position,
    pub(crate) stack: Box<[Open]>,
}

/// The position of byte `to`, walking forward from byte `from` at `pos`.
pub(crate) fn walk(bytes: &[u8], from: usize, to: usize, pos: Position) -> Position {
    let span = &bytes[from..to];
    let (line, rest, col) = match span.iter().rposition(|&b| b == b'\n') {
        Some(nl) => (pos.line + span[..=nl].iter().filter(|&&b| b == b'\n').count() as u32, &span[nl + 1..], 0),
        None => (pos.line, span, pos.character),
    };
    // Char starts count one UTF-16 unit; 4-byte chars count two.
    let col = col + rest.iter().map(|&b| u32::from(b & 0xC0 != 0x80) + u32::from(b >= 0xF0)).sum::<u32>();
    Position::new(line, col)
}

/// The first char boundary at or after `target`, walking from byte `from`
/// at `pos`; a column past its line's end stops at the line break.
fn byte_of(text: &str, from: usize, pos: Position, target: Position) -> usize {
    let bytes = text.as_bytes();
    let (mut line, mut col) = (pos.line, pos.character);
    let mut i = from;
    while i < bytes.len() && (line, col) < (target.line, target.character) {
        let b = bytes[i];
        if b == b'\n' {
            if line == target.line {
                return i;
            }
            line += 1;
            col = 0;
        } else if b & 0xC0 != 0x80 {
            col += 1 + u32::from(b >= 0xF0);
        }
        i += 1;
    }
    while !text.is_char_boundary(i) {
        i += 1;
    }
    i
}

/// Estimated items in `bytes[from..to]`: bracket characters and word starts.
fn items(bytes: &[u8], from: usize, to: usize, brackets: bool, words: bool) -> usize {
    let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;
    let mut prev = from > 0 && ident(bytes[from - 1]);
    let mut n = 0;
    for &b in &bytes[from..to] {
        let id = ident(b);
        n += usize::from(brackets && matches!(b, b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'<' | b'>'))
            + usize::from(words && id && !prev);
        prev = id;
    }
    n
}

/// A byte span around `center` (both ends char boundaries, the end past any
/// word it would cut), grown on both sides while its estimated items fit
/// `SPAN_ITEMS` and its width `MAX_SPAN_BYTES`.
pub(crate) fn span_around(text: &str, center: usize, brackets: bool, words: bool) -> (usize, usize) {
    let bytes = text.as_bytes();
    let (mut s, mut e, mut n) = (center, center, 0);
    let (mut left, mut right) = (true, true);
    while (left || right) && e - s < MAX_SPAN_BYTES {
        if left {
            let a = s.saturating_sub(SPAN_STEP);
            let k = items(bytes, a, s, brackets, words);
            if a == s || n + k > SPAN_ITEMS { left = false } else { (s, n) = (a, n + k) }
        }
        if right {
            let b = (e + SPAN_STEP).min(bytes.len());
            let k = items(bytes, e, b, brackets, words);
            if b == e || n + k > SPAN_ITEMS { right = false } else { (e, n) = (b, n + k) }
        }
    }
    while !text.is_char_boundary(s) {
        s += 1;
    }
    // Start on a word boundary, so the first word is not a cut-off tail.
    while s > 0 && s < center && e - s < MAX_SPAN_BYTES && (bytes[s - 1].is_ascii_alphanumeric() || bytes[s - 1] == b'_') {
        s -= 1;
    }
    while e < bytes.len() && (!text.is_char_boundary(e) || bytes[e].is_ascii_alphanumeric() || bytes[e] == b'_') {
        e += 1;
    }
    (s.min(center), e)
}

impl Huge {
    /// The latest checkpoint or mark at or before byte `b`: its offset,
    /// position and the brackets open there.
    pub(crate) fn anchor_before_byte(&self, b: usize) -> (usize, Position, Vec<Open>) {
        // The last checkpoint starting at or before `b` (the first always does).
        let (mut k, mut past) = (0, self.checkpoints.len().max(1));
        while past - k > 1 {
            let mid = (k + past) / 2;
            if self.byte(mid as u32 * CHECKPOINT_LINES) <= b { k = mid } else { past = mid }
        }
        let line = k as u32 * CHECKPOINT_LINES;
        let at = self.byte(line);
        let m = self.marks.partition_point(|m| m.at as usize <= b);
        match m.checked_sub(1).map(|i| &self.marks[i]) {
            Some(m) if m.at as usize > at => (m.at as usize, m.pos, m.stack.to_vec()),
            _ => (at, Position::new(line, 0), self.checkpoints.get(k)),
        }
    }

    /// The byte at position `p` (clamped to its line's end), found from the
    /// latest checkpoint or mark before it.
    pub(crate) fn byte_at(&self, p: Position) -> usize {
        let line = (p.line / CHECKPOINT_LINES).min(self.checkpoints.len().saturating_sub(1) as u32) * CHECKPOINT_LINES;
        let (mut at, mut pos) = (self.byte(line), Position::new(line, 0));
        let m = self.marks.partition_point(|m| m.pos <= p);
        if let Some(m) = m.checked_sub(1).map(|i| &self.marks[i])
            && m.at as usize > at {
            (at, pos) = (m.at as usize, m.pos);
        }
        byte_of(&self.text, at, pos, p)
    }
}
