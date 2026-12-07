use super::*;

mod context;
mod lookup;
use context::*;
pub(crate) use lookup::*;

/// The kinds of bracket the plugin colors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Kinds {
    /// Color round brackets.
    pub(crate) round: bool,
    /// Color square brackets.
    pub(crate) square: bool,
    /// Color curly brackets.
    pub(crate) curly: bool,
    /// Color angle brackets.
    pub(crate) angle: bool,
    /// Color every `<`/`>` instead of only generic-looking ones.
    pub(crate) angle_all: bool,
    /// Color `=>` (arrow functions, match arms) by nesting depth.
    pub(crate) arrow_fat: bool,
    /// Color `->` by nesting depth.
    pub(crate) arrow_thin: bool,
    /// `=>` only right after `)` (PHP: `fn($x) =>`, not array keys).
    pub(crate) fat_after_paren: bool,
    /// Rust closure pipes: `|a, b|` and `||`.
    pub(crate) pipes: bool,
    /// Anonymous function keywords followed by `(`: [`ANON_FUNCTION`] etc.
    pub(crate) anon: u8,
    /// Count depth per bracket kind, like Rainbow Brackets: `[(` puts both
    /// at their kind's first level instead of the `(` one level deeper.
    pub(crate) per_kind: bool,
}

/// `function (` (JavaScript, PHP).
pub(crate) const ANON_FUNCTION: u8 = 1;
/// `fn (` (PHP arrow functions).
pub(crate) const ANON_FN: u8 = 2;
/// `fun (` (Kotlin).
pub(crate) const ANON_FUN: u8 = 4;
/// `func (` not starting a line (Go function literals).
pub(crate) const ANON_FUNC: u8 = 8;

impl Default for Kinds {
    fn default() -> Self {
        Kinds { round: true, square: true, curly: true, angle: true, angle_all: false, arrow_fat: true, arrow_thin: false, fat_after_paren: false, pipes: false, anon: 0, per_kind: false }
    }
}

/// A bracket character with the nesting depth it sits at.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Bracket {
    /// Editor range using UTF-16 columns.
    pub(crate) range: Range,
    /// Zero-based nesting depth.
    pub(crate) depth: u32,
    /// Bracket delimiter character.
    pub(crate) ch: char,
    /// Index of the matching bracket in the result list.
    pub(crate) partner: Option<u32>,
    /// Matched, but its partner lies outside the scanned lines.
    pub(crate) outside: bool,
    /// Nearest matched enclosing opener, or the sentinel when absent.
    pub(crate) scope_parent: u32,
}

/// An open bracket carried across scanned ranges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Open {
    /// Bracket delimiter character.
    pub(crate) ch: char,
    /// Zero-based source line.
    pub(crate) line: u32,
    /// Zero-based UTF-16 source column.
    pub(crate) col: u32,
}

/// The result of scanning a byte range for brackets.
pub(crate) struct BracketRun {
    /// Brackets retained from the scanned byte range.
    pub(crate) brackets: Vec<Bracket>,
    /// Brackets still open at the end of the range, outermost first.
    pub(crate) stack: Vec<Open>,
    /// Positions of brackets known to be unmatched (closers with no opener,
    /// and `<` guesses dropped as comparisons).
    pub(crate) unmatched: Vec<(u32, u32)>,
    /// `=>` / `->` tokens (two columns) with the number of brackets open around them.
    pub(crate) arrows: Vec<(Range, usize)>,
    /// Position immediately after the scanned bytes, for byte-bounded indexing.
    pub(crate) end: Position,
}

fn opener_of(close: char) -> char {
    match close {
        ')' => '(',
        ']' => '[',
        '}' => '{',
        _ => '<',
    }
}

/// Index of an opener's kind in the per-kind open counts.
fn kind_of(open: char) -> usize {
    match open {
        '(' => 0,
        '[' => 1,
        '{' => 2,
        _ => 3,
    }
}

fn enabled(kinds: &Kinds, c: char) -> bool {
    match c {
        '(' | ')' => kinds.round,
        '[' | ']' => kinds.square,
        '{' | '}' => kinds.curly,
        '<' | '>' => kinds.angle,
        _ => false,
    }
}

/// Marks a guessed `<` that turned out to be a comparison.
pub(crate) const NOT_A_BRACKET: char = '\0';

/// Whether `<` at `i` opens a generic/type parameter list rather than being a
/// comparison or shift: it must follow an identifier character (or `::`) with
/// no space, and not be followed by `<`, `=` or whitespace.
fn is_generic_open(text: &str, i: usize) -> bool {
    // `i<10`, `a<-b`: comparisons, never type parameters.
    if char_at(text, i + 1).is_some_and(|c| c.is_ascii_digit() || c == '-') {
        return false;
    }
    let prev_ok = word_before(text, i) || (i > 0 && text.as_bytes()[i - 1] == b':');
    let next_ok = char_at(text, i + 1).is_some_and(|c| !c.is_whitespace() && c != '=' && c != '<');
    prev_ok && next_ok
}

/// Pops `<` guesses off the top of the stack: they were comparisons, so
/// they are neither colored nor flagged.
fn drop_guessed_angles(stack: &mut Vec<(char, Option<usize>, u32, u32)>, out: &mut [Bracket], open_kinds: &mut [usize; 4]) {
    while stack.last().is_some_and(|t| t.0 == '<') {
        open_kinds[3] = open_kinds[3].saturating_sub(1);
        if let Some((_, Some(oi), _, _)) = stack.pop() {
            out[oi].ch = NOT_A_BRACKET;
        }
    }
}

/// Bracket characters in code with their nesting depth and matching partner.
#[cfg(test)]
pub(crate) fn scan_brackets_in(s: &Scanned, kinds: Kinds) -> Vec<Bracket> {
    scan_brackets_range(s, kinds, 0, s.text.len(), 0, &[], true).brackets
}

/// Brackets in bytes `from..to` (`from` starts line `line0`), continuing from
/// the brackets left open before `from`. With `keep` false nothing is
/// collected except the open stack and unmatched positions, which is how a
/// huge file is indexed without holding millions of brackets.
pub(crate) fn scan_brackets_range(
    s: &Scanned,
    kinds: Kinds,
    from: usize,
    to: usize,
    line0: u32,
    open: &[Open],
    keep: bool,
) -> BracketRun {
    scan_brackets_from(s, kinds, from..to, Position::new(line0, 0), open, keep)
}

/// A 256-entry membership table for `bytes`.
const fn byte_set(bytes: &[u8]) -> [bool; 256] {
    let mut t = [false; 256];
    let mut k = 0;
    while k < bytes.len() {
        t[bytes[k] as usize] = true;
        k += 1;
    }
    t
}

/// Bytes that matter when only the open stack is tracked (huge-file index).
static INDEX_BYTES: [bool; 256] = byte_set(b"()[]{}<>;");
/// Bytes that matter when brackets, arrows and closures are collected.
static KEEP_BYTES: [bool; 256] = byte_set(b"()[]{}<>;|f");
/// As `KEEP_BYTES`, without anonymous-function keywords (`f...`).
static KEEP_NO_ANON_BYTES: [bool; 256] = byte_set(b"()[]{}<>;|");

/// Continue a bracket scan at a UTF-8 boundary, including inside a long line.
pub(crate) fn scan_brackets_from(s: &Scanned, kinds: Kinds, span: std::ops::Range<usize>, position: Position, open: &[Open], keep: bool) -> BracketRun {
    if keep {
        scan_brackets_inner::<true>(s, kinds, span, position, open)
    } else {
        scan_brackets_inner::<false>(s, kinds, span, position, open)
    }
}

fn scan_brackets_inner<const KEEP: bool>(s: &Scanned, kinds: Kinds, span: std::ops::Range<usize>, position: Position, open: &[Open]) -> BracketRun {
    let (from, to) = (span.start, span.end);
    let bytes = s.text.as_bytes();
    let mut cur = Cursor::at_line(s.text, from, position.line);
    cur.col = position.character;
    let mut out: Vec<Bracket> = Vec::new();
    let mut unmatched = Vec::new();
    let mut arrows = Vec::new();
    // Closing `|` of a Rust closure found ahead, and the depth to use.
    let mut pipe_close: Option<(usize, usize)> = None;
    // (opener, index in out; None when it opened before `from` or is not kept, line, col)
    let mut stack: Vec<(char, Option<usize>, u32, u32)> = open.iter().map(|o| (o.ch, None, o.line, o.col)).collect();
    // Open brackets per kind, kept in step with `stack`: a per-kind depth is
    // then one lookup instead of a walk over the whole stack per bracket
    // (quadratic in text with many unclosed openers).
    let mut open_kinds = [0usize; 4];
    for t in &stack {
        open_kinds[kind_of(t.0)] += 1;
    }
    // Only these bytes can change anything; the rest are skipped at once.
    let interesting = match (KEEP, kinds.anon != 0) {
        (false, _) => &INDEX_BYTES,
        (true, false) => &KEEP_NO_ANON_BYTES,
        (true, true) => &KEEP_BYTES,
    };
    for i in from..to.min(bytes.len()) {
        if !interesting[bytes[i] as usize] {
            continue;
        }
        let ch = bytes[i] as char;
        if KEEP && kinds.pipes && bytes[i] == b'|' && s.code.get(i) {
            if let Some((at, d)) = pipe_close.filter(|(at, _)| *at == i) {
                let p = cur.at(at);
                arrows.push((Range { start: p, end: Position::new(p.line, p.character + 1) }, d));
                pipe_close = None;
                continue;
            }
            if pipe_close.is_none() && closure_start(bytes, i) {
                let p = cur.at(i);
                if bytes.get(i + 1) == Some(&b'|') {
                    arrows.push((Range { start: p, end: Position::new(p.line, p.character + 2) }, stack.len()));
                    pipe_close = Some((usize::MAX, 0));
                    continue;
                }
                // Parameters may span lines; they never contain `;`, `{` or `}`.
                let limit = (i + 1 + 2000).min(bytes.len());
                let stop = bytes[i + 1..limit].iter().position(|&b| matches!(b, b';' | b'{' | b'}')).map_or(limit, |n| i + 1 + n);
                if let Some(n) = (i + 1..stop).position(|j| bytes[j] == b'|' && s.code.get(j)) {
                    arrows.push((Range { start: p, end: Position::new(p.line, p.character + 1) }, stack.len()));
                    pipe_close = Some((i + 1 + n, stack.len()));
                }
                continue;
            }
        }
        if KEEP && pipe_close.is_some_and(|(at, _)| at == usize::MAX) {
            pipe_close = None; // second `|` of `||` passed
        }
        if KEEP && kinds.anon != 0 && matches!(bytes[i], b'f') && s.code.get(i) && !(i > 0 && ident_byte(bytes[i - 1])) {
            let word_end = (i..bytes.len()).find(|&k| !ident_byte(bytes[k])).unwrap_or(bytes.len());
            let flag = match &bytes[i..word_end] {
                b"function" => ANON_FUNCTION,
                b"fn" => ANON_FN,
                b"fun" => ANON_FUN,
                b"func" => ANON_FUNC,
                _ => 0,
            };
            if kinds.anon & flag != 0
                && next_nonblank(bytes, word_end) == Some(b'(')
                && (flag != ANON_FUNC || prev_nonblank(bytes, i).is_some())
            {
                let p = cur.at(i);
                arrows.push((Range { start: p, end: Position::new(p.line, p.character + (word_end - i) as u32) }, stack.len()));
            }
        }
        if KEEP
            && bytes[i] == b'>'
            && i > 0
            && ((bytes[i - 1] == b'=' && kinds.arrow_fat) || (bytes[i - 1] == b'-' && kinds.arrow_thin))
            && !(i > 1 && matches!(bytes[i - 2], b'=' | b'-' | b'<' | b'>' | b'!'))
            && !(bytes[i - 1] == b'=' && kinds.fat_after_paren && !php_arrow_fn(bytes, i - 1))
            && s.code.get(i)
            && s.code.get(i - 1)
        {
            let p = cur.at(i);
            if p.character > 0 {
                let start = Position::new(p.line, p.character - 1);
                // Inside a lambda or match `{`, the arrow takes the brace's
                // color, like Rainbow Brackets' Kotlin `{ x -> }`.
                let d = if stack.last().is_some_and(|t| t.0 == '{') { stack.len() - 1 } else { stack.len() };
                arrows.push((Range { start, end: Position::new(p.line, p.character + 1) }, d));
            }
            continue;
        }
        // A `<` still open at `;`, or at a block `{` after a space or `)`
        // (`if a<b {`), was a comparison: type parameters never contain them.
        let ends_statement = bytes[i] == b';' || (bytes[i] == b'{' && i > 0 && matches!(bytes[i - 1], b' ' | b'\t' | b')'));
        if ends_statement && s.code.get(i) {
            drop_guessed_angles(&mut stack, &mut out, &mut open_kinds);
        }
        if !matches!(bytes[i], b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'<' | b'>') || !s.code.get(i) || !enabled(&kinds, ch) {
            continue;
        }
        let arrow = i > 0 && matches!(bytes[i - 1], b'-' | b'=');
        match ch {
            '<' if !kinds.angle_all && !is_generic_open(s.text, i) => continue,
            '>' if arrow => continue, // -> =>
            '>' if !kinds.angle_all && stack.last().map(|t| t.0) != Some('<') => continue,
            _ => {}
        }
        if matches!(ch, '(' | '[' | '{' | '<') {
            let p = cur.at(i);
            let idx = KEEP.then_some(out.len());
            stack.push((ch, idx, p.line, p.character));
            open_kinds[kind_of(ch)] += 1;
            if KEEP {
                let range = Range { start: p, end: Position::new(p.line, p.character + 1) };
                let depth = if kinds.per_kind { open_kinds[kind_of(ch)] - 1 } else { stack.len() - 1 };
                out.push(Bracket { range, depth: depth as u32, ch, partner: None, outside: false, scope_parent: u32::MAX });
            }
            continue;
        }
        // An unclosed `<` (a comparison we guessed wrong) never blocks a real closer.
        if ch != '>' {
            drop_guessed_angles(&mut stack, &mut out, &mut open_kinds);
        }
        let opener = opener_of(ch);
        if !KEEP {
            if stack.last().is_some_and(|t| t.0 == opener) {
                stack.pop();
                open_kinds[kind_of(opener)] -= 1;
            } else {
                let p = cur.at(i);
                unmatched.push((p.line, p.character));
            }
            continue;
        }
        let p = cur.at(i);
        let range = Range { start: p, end: Position::new(p.line, p.character + 1) };
        let depth = if kinds.per_kind {
            open_kinds[kind_of(opener)].saturating_sub(1)
        } else {
            stack.len().saturating_sub(1)
        };
        let mut partner = None;
        let mut outside = false;
        if stack.last().is_some_and(|t| t.0 == opener)
            && let Some((_, oi, _, _)) = stack.pop() {
            open_kinds[kind_of(opener)] -= 1;
            match oi {
                Some(oi) => {
                    partner = Some(oi);
                    out[oi].partner = Some(out.len() as u32);
                }
                None => outside = true,
            }
        } else {
            unmatched.push((p.line, p.character));
        }
        out.push(Bracket { range, depth: depth as u32, ch, partner: partner.map(|p| p as u32), outside, scope_parent: u32::MAX });
    }
    if to >= bytes.len() {
        // End of the text: `<` guesses never closed were comparisons too.
        for (ch, oi, _, _) in &stack {
            if let (Some(oi), '<') = (oi, ch) {
                out[*oi].ch = NOT_A_BRACKET;
            }
        }
    }
    let mut enclosing = Vec::new();
    for (i, bracket) in out.iter_mut().enumerate() {
        bracket.scope_parent = enclosing.last().copied().unwrap_or(u32::MAX);
        if let Some(partner) = bracket.partner {
            if partner as usize > i { enclosing.push(i as u32); }
            else { enclosing.pop(); }
        }
    }
    let end = cur.at(to.min(bytes.len()));
    BracketRun { end, brackets: out, stack: stack.into_iter().map(|(ch, _, line, col)| Open { ch, line, col }).collect(), unmatched, arrows }
}

/// Brackets with C-like rules and every kind enabled.
#[cfg(test)]
pub(crate) fn scan_brackets(text: &str) -> Vec<Bracket> {
    scan_brackets_in(&scan(text, &Lang::C_LIKE, Skip::default()), Kinds::default())
}
