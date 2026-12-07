//! `{}` block regions, computed once per scan for block fills.
//!
//! Fills of every block must not stack into an opaque color, so each block
//! owns only its own region: its interior minus the interiors of the blocks
//! nested in it (a child's `{` and `}` stay in the parent's region). One sweep
//! over the sorted brackets with a stack of open blocks yields these
//! segments already sorted and disjoint, in O(n). Rendering splits each
//! segment into one item per line, from the line's text start (never over
//! indentation) to its end, so fills never stack with indent tints.

use openidea_plugin::{Position, Range};

use crate::scanner::{Bracket, Open};

/// No enclosing block.
pub(crate) const NO_BLOCK: u32 = u32::MAX;

/// One `{}` block of the scanned text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Block {
    /// The `{`; empty at the scan start for a block opened before the
    /// scanned lines (huge-file window).
    pub(crate) open: Range,
    /// The `}`; empty at the scan end for a block closed after them.
    pub(crate) close: Range,
    /// Index of the bracket whose depth color the block takes, or
    /// `NO_BLOCK` for a block with neither brace scanned (then `depth`).
    pub(crate) color: u32,
    /// Nesting depth of the `{` (its color when `color` is `NO_BLOCK`).
    pub(crate) depth: u32,
    /// Index of the enclosing block, or `NO_BLOCK`.
    pub(crate) parent: u32,
}

/// The blocks of a scan, sorted by their opening position (enclosing
/// blocks first), and their own fill regions.
#[derive(Debug, Default)]
pub(crate) struct Blocks {
    pub(crate) list: Vec<Block>,
    /// Disjoint fill segments sorted by position, with their block index.
    /// Sorted and disjoint, they are sorted by their ends too.
    pub(crate) fill: Vec<(Range, u32)>,
    /// Upper bound of per-line fill items: the lines each segment spans.
    pub(crate) fill_lines: usize,
}

impl Blocks {
    /// Sweep the brackets of the text scanned from `start` to `end`. Matched
    /// pairs are blocks; in a huge-file window, a `}` closing a block opened
    /// above the window and a `{` closed below it are blocks clipped at the
    /// window's scanned edges. Segments are only built when `fill` is set.
    /// `seed` is the open stack at `start` (outermost first): blocks
    /// opened above the scan keep their real `{` position, so fills start at
    /// their column, and blocks spanning the whole scan are blocks too.
    pub(crate) fn build(brackets: &[Bracket], seed: &[Open], start: Position, end: Position, fill: bool, per_kind: bool) -> Self {
        let mut list = Vec::new();
        // Blocks still open: index and where their own region resumes.
        let mut stack: Vec<(u32, Position)> = Vec::new();
        // Closers of blocks opened before the scan: nested, the innermost
        // first; pushed outermost first so they close in order.
        let at_start = Range { start, end: start };
        let real = |o: &Open| {
            let p = Position::new(o.line, o.col);
            Range { start: p, end: Position::new(o.line, o.col + 1) }
        };
        // Closers in the scan of brackets opened above it pop the seed
        // stack from the top; the seeds below them span the whole scan.
        let outside = brackets.iter().enumerate().filter(|(_, b)| b.partner.is_none() && b.outside && matches!(b.ch, ')' | ']' | '}' | '>'));
        // Pair each with the seed entry it pops, as the scanner does: a
        // closer other than `>` first drops guessed `<` left on top.
        let mut open_seed: Vec<usize> = (0..seed.len()).collect();
        let mut paired: Vec<(usize, Option<usize>)> = Vec::new();
        for (i, b) in outside {
            if b.ch != '>' {
                while open_seed.last().is_some_and(|&d| seed[d].ch == '<') {
                    open_seed.pop();
                }
            }
            paired.push((i, open_seed.pop()));
        }
        // A seed's depth as the scanner counts it: `{` only, per kind.
        let depth = |d: usize| if per_kind { seed[..d].iter().filter(|o| o.ch == '{').count() as u32 } else { d as u32 };
        let at_end = Range { start: end, end };
        for &d in open_seed.iter().filter(|&&d| seed[d].ch == '{') {
            let parent = stack.last().map_or(NO_BLOCK, |t| t.0);
            list.push(Block { open: real(&seed[d]), close: at_end, color: NO_BLOCK, depth: depth(d), parent });
            stack.push((list.len() as u32 - 1, start));
        }
        for &(i, d) in paired.iter().rev() {
            let b = &brackets[i];
            if b.ch != '}' {
                continue;
            }
            let open = d.map_or(at_start, |d| real(&seed[d]));
            let parent = stack.last().map_or(NO_BLOCK, |t| t.0);
            list.push(Block { open, close: b.range, color: i as u32, depth: d.map_or(0, depth), parent });
            stack.push((list.len() as u32 - 1, start));
        }
        let mut segments = Vec::new();
        let mut emit = |from: Position, to: Position, block: u32| {
            if fill && from < to {
                segments.push((Range { start: from, end: to }, block));
            }
        };
        for (i, b) in brackets.iter().enumerate() {
            match b.ch {
                '{' if b.partner.is_some_and(|p| p as usize > i) || b.partner.is_none() && b.outside => {
                    let close = b.partner.map_or(Range { start: end, end }, |p| brackets[p as usize].range);
                    let parent = stack.last().map_or(NO_BLOCK, |t| t.0);
                    if let Some(&(top, from)) = stack.last() {
                        emit(from, b.range.end, top);
                    }
                    list.push(Block { open: b.range, close, color: i as u32, depth: b.depth as u32, parent });
                    stack.push((list.len() as u32 - 1, b.range.end));
                }
                '}' if stack.last().is_some_and(|t| list[t.0 as usize].close == b.range) => {
                    let Some((top, from)) = stack.pop() else { continue };
                    emit(from, b.range.start, top);
                    if let Some(parent) = stack.last_mut() {
                        parent.1 = b.range.start;
                    }
                }
                _ => {}
            }
        }
        // Still open at the end of the scanned text.
        if let Some(&(top, from)) = stack.last() {
            emit(from, end, top);
        }
        let fill_lines = segments.iter().map(|(r, _)| (r.end.line - r.start.line) as usize + 1).sum();
        Blocks { list, fill: segments, fill_lines }
    }

    /// The innermost block enclosing (or touching) `at`: O(log n) plus the
    /// nesting depth.
    pub(crate) fn at(&self, at: Position) -> Option<usize> {
        let mut i = self.list.partition_point(|b| b.open.start <= at).checked_sub(1)?;
        loop {
            let b = &self.list[i];
            if at <= b.close.end {
                return Some(i);
            }
            if b.parent == NO_BLOCK {
                return None;
            }
            i = b.parent as usize;
        }
    }

    /// Fill segments overlapping lines `lo..=hi`, as a slice range.
    pub(crate) fn fill_in(&self, lo: u32, hi: u32) -> std::ops::Range<usize> {
        let from = self.fill.partition_point(|(r, _)| r.end.line < lo);
        let to = self.fill.partition_point(|(r, _)| r.start.line <= hi).max(from);
        from..to
    }

    /// Upper bound of per-line fill items within lines `lo..=hi`.
    pub(crate) fn fill_lines_in(&self, lo: u32, hi: u32) -> usize {
        self.fill[self.fill_in(lo, hi)].iter().map(|(r, _)| (r.end.line.min(hi) + 1).saturating_sub(r.start.line.max(lo)) as usize).sum()
    }

}
