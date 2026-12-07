//! Bracket lookups by position: enclosing scope and bracket under the caret.
use super::*;

/// The bracket under or just before the caret, as an index.
/// The innermost matched pair enclosing (or touching) `line:col`, as the
/// opening bracket's index.
pub(crate) fn scope_at(brackets: &[Bracket], line: u32, col: u32) -> Option<usize> {
    let at = (line, col);
    let key = |b: &Bracket| (b.range.start.line, b.range.start.character);
    let i = brackets.partition_point(|b| key(b) <= at).checked_sub(1)?;
    let best = enclosing_at(brackets, i, at);
    // At adjacent pairs' shared boundary the earlier pair wins equal depths.
    if key(&brackets[i]) == at && i > 0 {
        let previous = enclosing_at(brackets, i - 1, at);
        if let Some(previous) = previous
            && best.is_none_or(|best| brackets[previous].depth >= brackets[best].depth) {
            return Some(previous);
        }
    }
    best
}

/// Follow only matched scope ancestors, skipping arbitrarily many siblings.
pub(super) fn enclosing_at(brackets: &[Bracket], i: usize, at: (u32, u32)) -> Option<usize> {
    let mut candidate = Some(i);
    while let Some(i) = candidate {
        let b = &brackets[i];
        if let Some(p) = b.partner.map(|p| p as usize).filter(|p| *p > i) {
            let end = brackets[p].range.end;
            if at <= (end.line, end.character) { return Some(i); }
        }
        candidate = (b.scope_parent != u32::MAX).then_some(b.scope_parent as usize);
    }
    None
}

/// Find the bracket at the caret or immediately to its left.
pub(crate) fn bracket_at(brackets: &[Bracket], line: u32, col: u32) -> Option<usize> {
    let hit = |c: u32| {
        let i = brackets.partition_point(|b| (b.range.start.line, b.range.start.character) < (line, c));
        brackets.get(i).filter(|b| b.ch != NOT_A_BRACKET && (b.range.start.line, b.range.start.character) == (line, c)).map(|_| i)
    };
    hit(col).or_else(|| col.checked_sub(1).and_then(hit))
}

#[cfg(test)]
mod lookup_tests {
    use super::*;

    #[test]
    fn binary_scope_lookup_matches_linear_reference() {
        let alphabet = b"()[]<>x";
        for mut value in 0..alphabet.len().pow(4) {
            let mut text = String::new();
            for _ in 0..4 {
                text.push(alphabet[value % alphabet.len()] as char);
                value /= alphabet.len();
            }
            let brackets = scan_brackets(&text);
            for col in 0..=text.len() as u32 {
                let mut best: Option<usize> = None;
                for (i, b) in brackets.iter().enumerate() {
                    let Some(p) = b.partner.map(|p| p as usize).filter(|p| *p > i) else { continue };
                    if b.range.start.character <= col && col <= brackets[p].range.end.character
                        && best.is_none_or(|o| brackets[o].depth < b.depth) {
                        best = Some(i);
                    }
                }
                assert_eq!(scope_at(&brackets, 0, col), best, "{text:?} at {col}");
            }
        }
    }
}
