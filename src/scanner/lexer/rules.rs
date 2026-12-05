//! Per-byte lexer rules: comment, string, raw-string and regex starts.
use super::*;

/// What to do with the current byte.
pub(super) enum Step {
    /// Not code: clear its bit and move on.
    Hidden,
    /// Code: move on.
    Code,
    /// The state changed without consuming the byte (a tail was queued or
    /// the byte must be seen again in the new mode).
    Again,
}

pub(super) fn hide(hidden: bool) -> Step {
    if hidden { Step::Hidden } else { Step::Code }
}

/// Bytes at which code mode has to stop and look.
pub(super) fn starter_bytes(lang: &Lang) -> [bool; 256] {
    let mut starters = [false; 256];
    for b in *b"\"'`" {
        starters[b as usize] = true;
    }
    if lang.has(REGEX_LITERALS) {
        starters[b'/' as usize] = true;
    }
    for token in lang.line_comments.iter().chain(lang.block_comment.iter().map(|(open, _)| open)) {
        if let Some(&b) = token.as_bytes().first() {
            starters[b as usize] = true;
        }
    }
    starters
}

pub(super) fn starts_with_three(bytes: &[u8], i: usize, ch: u8) -> bool {
    bytes.get(i..i + 3).is_some_and(|t| t.iter().all(|&b| b == ch))
}

/// Whether a line-comment opener at `i` really starts a comment: in shells
/// `#` must start a word (`$#`, `${#a}` are not comments); in PHP `#[` is an
/// attribute.
pub(super) fn line_comment_here(bytes: &[u8], lang: &Lang, i: usize) -> bool {
    if bytes[i] != b'#' {
        return true;
    }
    if lang.has(PHP_ATTRIBUTES) && bytes.get(i + 1) == Some(&b'[') {
        return false;
    }
    if lang.has(HASH_STARTS_WORD) {
        return i == 0 || matches!(bytes[i - 1], b' ' | b'\t' | b'\n' | b'\r' | b';' | b'(' | b'|' | b'&');
    }
    true
}

/// `r"`, `r#"`, `br##"`: the number of `#`s when the `"` at `i` opens a Rust
/// raw string.
pub(super) fn rust_raw_string_hashes(bytes: &[u8], i: usize) -> Option<usize> {
    let mut k = i;
    while k > 0 && bytes[k - 1] == b'#' {
        k -= 1;
    }
    let hashes = i - k;
    if k == 0 || bytes[k - 1] != b'r' {
        return None;
    }
    let mut start = k - 1;
    if start > 0 && bytes[start - 1] == b'b' {
        start -= 1;
    }
    let word_before = start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
    (!word_before).then_some(hashes)
}

/// C++14 `1'000'000` / `0xFF'FF`: a quote between digits.
pub(super) fn digit_separator(bytes: &[u8], i: usize) -> bool {
    i > 0 && bytes[i - 1].is_ascii_hexdigit() && bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit) && {
        // The number must start with a digit, not be an identifier like `a'b'`.
        let mut k = i;
        while k > 0 && (bytes[k - 1].is_ascii_alphanumeric() || bytes[k - 1] == b'\'') {
            k -= 1;
        }
        bytes[k].is_ascii_digit()
    }
}

/// Longest regex literal looked for, in bytes.
pub(super) const REGEX_LOOKAHEAD: usize = 1024;

/// A `/` that starts a regular expression rather than dividing: at the start
/// of an expression (after an operator or opening bracket, or `return`).
pub(super) fn regex_can_start(bytes: &[u8], i: usize) -> bool {
    // `//`, `/*`; JSX `</tag>`. (JSX `/>` follows a name, a quote or `}`,
    // none of which start an expression.)
    if matches!(bytes.get(i + 1), Some(b'/' | b'*')) || (i > 0 && bytes[i - 1] == b'<') {
        return false;
    }
    // A regex literal never spans lines: without a closing `/` on this
    // line, the `/` divides (or is JSX text).
    // The look-ahead is bounded so minified one-line files stay linear.
    if !bytes[i + 1..].iter().take(REGEX_LOOKAHEAD).take_while(|&&b| b != b'\n').any(|&b| b == b'/') {
        return false;
    }
    let mut k = i;
    while k > 0 && matches!(bytes[k - 1], b' ' | b'\t') {
        k -= 1;
    }
    if k == 0 || bytes[k - 1] == b'\n' {
        return true;
    }
    let prev = bytes[k - 1];
    // Not after `}`: that is JSX text (`{a}/{b}`) far more often than a
    // regex after a block.
    // `i++ / 2`, `i-- / 2`: a finished operand, so the `/` divides.
    if matches!(prev, b'+' | b'-') && k >= 2 && bytes[k - 2] == prev {
        return false;
    }
    if b"(,=:[!&|?{;+-*%<>~^".contains(&prev) {
        return true;
    }
    let end = k;
    while k > 0 && bytes[k - 1].is_ascii_alphabetic() {
        k -= 1;
    }
    matches!(&bytes[k..end], b"return" | b"typeof" | b"case" | b"in" | b"of" | b"void" | b"yield")
}
