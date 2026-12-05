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
    if lang.has(RUBY_LITERALS) {
        starters[b'%' as usize] = true;
    }
    if lang.has(HEREDOCS) || lang.has(JSX) {
        starters[b'<' as usize] = true;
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

/// The `"` at `i` opens a C# verbatim string: `@"`, `$@"` or `@$"`.
pub(super) fn verbatim_prefix(bytes: &[u8], i: usize) -> bool {
    i > 0 && (bytes[i - 1] == b'@' || (bytes[i - 1] == b'$' && i > 1 && bytes[i - 2] == b'@'))
}

/// C++14 `1'000'000` / `0xFF'FF`: a quote between digits.
pub(super) fn digit_separator(bytes: &[u8], i: usize) -> bool {
    i > 0 && bytes[i - 1].is_ascii_hexdigit() && bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit) && {
        // The number must start with a digit, not be an identifier like `a'b'`.
        // Bounded: no number is this long, and an unbounded walk is
        // quadratic on a long run of quotes and letters.
        let mut k = i;
        while k > 0 && i - k < 64 && (bytes[k - 1].is_ascii_alphanumeric() || bytes[k - 1] == b'\'') {
            k -= 1;
        }
        bytes[k].is_ascii_digit()
    }
}

/// Longest regex literal looked for, in bytes. Generated code has regexes
/// of several KiB (emoji and attribute tables); the bound keeps a call's
/// look-ahead past its range small on huge one-line files.
pub(super) const REGEX_LOOKAHEAD: usize = 64 * 1024;

/// Memo of the last look-ahead for a closing `/`: no `/` or line break lies
/// strictly between `after` and `stop`, and `found` tells whether `stop` is
/// one (otherwise the bounded look stopped there). Consecutive `/`s on one
/// minified line then scan each byte about once.
#[derive(Default, Clone, Copy)]
pub(super) struct SlashScan {
    after: usize,
    stop: usize,
    found: bool,
}

impl SlashScan {
    /// Whether a `/` follows `i` on its line (within `REGEX_LOOKAHEAD`).
    fn closes(&mut self, bytes: &[u8], i: usize) -> bool {
        let limit = (i + 1 + REGEX_LOOKAHEAD).min(bytes.len());
        let cached = self.after <= i && i < self.stop;
        if !cached || (!self.found && self.stop < limit) {
            let mut k = if cached { self.stop } else { i + 1 };
            while k < limit && bytes[k] != b'/' && bytes[k] != b'\n' {
                k += 1;
            }
            if !cached {
                self.after = i;
            }
            self.stop = k;
            self.found = k < limit;
        }
        self.found && bytes[self.stop] == b'/'
    }
}

/// A `/` that starts a regular expression rather than dividing: at the start
/// of an expression (after an operator or opening bracket, or `return`).
/// `ruby`: also a regex argument `f /re/` (space before, none after).
/// `Some(true)` for a Ruby regex that opens at the end of its line and
/// spans lines (`X = /` with `/x` patterns below).
pub(super) fn regex_can_start(bytes: &[u8], i: usize, ruby: bool, scan: &mut SlashScan) -> Option<bool> {
    // `//`, `/*`; JSX `</tag>`. (JSX `/>` follows a name, a quote or `}`,
    // none of which start an expression.)
    if matches!(bytes.get(i + 1), Some(b'/' | b'*')) || (i > 0 && bytes[i - 1] == b'<') {
        return None;
    }
    let mut k = i;
    while k > 0 && matches!(bytes[k - 1], b' ' | b'\t') {
        k -= 1;
    }
    let starts = if k == 0 || matches!(bytes[k - 1], b'\n' | b'\r') {
        true
    } else {
        let prev = bytes[k - 1];
        let before = if k >= 2 { bytes[k - 2] } else { 0 };
        // Not after `}`: that is JSX text (`{a}/{b}`) far more often than a
        // regex after a block. Not after a lone `>` either: JSX text
        // (`<p>/ {n}</p>`), while `=> /re/` and `>= /re/` still start one.
        // `i++ / 2`, `i-- / 2`: a finished operand, so the `/` divides.
        if (matches!(prev, b'+' | b'-') && before == prev) || (prev == b'>' && before != b'=') {
            false
        } else if b"(,=:[!&|?{;+-*%<>~^".contains(&prev) {
            true
        } else {
            let end = k;
            while k > 0 && bytes[k - 1].is_ascii_alphabetic() {
                k -= 1;
            }
            // A whole word only: `a_in`, `x.of`, `$if` are operands.
            let whole = k == 0 || !(word_byte(bytes[k - 1]) || matches!(bytes[k - 1], b'$' | b'.'));
            let keyword = whole && matches!(
                &bytes[k..end],
                b"return" | b"typeof" | b"case" | b"in" | b"of" | b"void" | b"yield"
                    | b"when" | b"if" | b"unless" | b"elsif" | b"and" | b"or" | b"not" | b"while" | b"until"
            );
            let argument = ruby && end < i && word_byte(prev) && bytes.get(i + 1).is_some_and(|b| !b.is_ascii_whitespace() && *b != b'=');
            keyword || argument
        }
    };
    if !starts {
        return None;
    }
    // A regex literal never spans lines: without a closing `/` on this
    // line, the `/` divides (or is JSX text). Ruby's may, when nothing
    // follows the opener on its line and a closing `/` comes.
    if scan.closes(bytes, i) {
        return Some(false);
    }
    (ruby && ends_line(bytes, i + 1) && multiline_regex_closes(bytes, i)).then_some(true)
}

/// Only blanks follow `from` on its line.
fn ends_line(bytes: &[u8], from: usize) -> bool {
    bytes[from.min(bytes.len())..].iter().find(|&&b| !matches!(b, b' ' | b'\t' | b'\r')).is_none_or(|&b| b == b'\n')
}

/// A closing `/` (unescaped, outside a class) follows the regex opened at
/// `i` within `REGEX_LOOKAHEAD` bytes.
fn multiline_regex_closes(bytes: &[u8], i: usize) -> bool {
    let (mut escaped, mut in_class) = (false, false);
    for &b in &bytes[i + 1..(i + 1 + REGEX_LOOKAHEAD).min(bytes.len())] {
        match b {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'[' => in_class = true,
            b']' => in_class = false,
            b'/' if !in_class => return true,
            _ => {}
        }
    }
    false
}

/// A byte that can start a JSX element name.
pub(super) fn jsx_name_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$'
}

/// A `<` at `i` that opens a JSX element: in expression position (after an
/// operator, an opening bracket, `=>` or `return`) and followed by a tag
/// name or `>` (a fragment). Not a comparison (`a < b`, `a<b`), a shift,
/// or a TSX generic arrow function (`<T,>(x)`, `<T extends U>(x)`).
pub(super) fn jsx_can_start(bytes: &[u8], i: usize) -> bool {
    let Some(&next) = bytes.get(i + 1) else { return false };
    if next != b'>' && !jsx_name_start(next) {
        return false;
    }
    let mut k = i;
    while k > 0 && bytes[k - 1].is_ascii_whitespace() {
        k -= 1;
    }
    let expression = k == 0 || {
        let prev = bytes[k - 1];
        if prev == b'>' {
            k >= 2 && bytes[k - 2] == b'='
        } else if b"(,=:[!&|?{;".contains(&prev) {
            true
        } else {
            let end = k;
            while k > 0 && bytes[k - 1].is_ascii_alphabetic() {
                k -= 1;
            }
            let whole = k == 0 || !(word_byte(bytes[k - 1]) || matches!(bytes[k - 1], b'$' | b'.'));
            whole && matches!(&bytes[k..end], b"return" | b"yield" | b"default")
        }
    };
    if !expression || next == b'>' {
        return expression;
    }
    // The tag name, then what follows it.
    let mut k = i + 1;
    while bytes.get(k).is_some_and(|&b| word_byte(b) || matches!(b, b'$' | b'.' | b':' | b'-')) {
        k += 1;
    }
    match bytes.get(k) {
        // `type F = <T>(x: T) => T`: a generic function type.
        Some(b'>') => bytes.get(k + 1) != Some(&b'('),
        Some(b'/' | b'\n' | b'\r') => true,
        Some(b' ' | b'\t') => {
            while matches!(bytes.get(k), Some(b' ' | b'\t')) {
                k += 1;
            }
            // `<T extends U>` / `<T = unknown>` / `<T, U>`: type parameters.
            let extends = bytes[k..].starts_with(b"extends") && bytes.get(k + 7).is_some_and(|b| b.is_ascii_whitespace());
            let default = bytes.get(k) == Some(&b'=') && bytes.get(k + 1) != Some(&b'{') && bytes.get(k + 1) != Some(&b'"') && bytes.get(k + 1) != Some(&b'\'');
            !(extends || default || bytes.get(k) == Some(&b','))
        }
        _ => false,
    }
}

/// Whether `b` can be part of an identifier.
fn word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Longest here-document terminator tracked; longer ones are not heredocs.
pub(super) const MAX_HEREDOC_TAG: usize = 32;

/// A pending or open here-document: its terminator and whether the
/// terminator may be indented (`<<~`, `<<-`).
#[derive(Clone, Copy)]
pub(super) struct Heredoc {
    tag: [u8; MAX_HEREDOC_TAG],
    len: u8,
    indented: bool,
    /// Not single-quoted: Ruby `#{..}` embeds code.
    pub(super) interpolating: bool,
}

/// `<<~SQL`, `<<-EOS`, `<<'EOF'`, `<<"A"`, Ruby `<<ID` (uppercase) and shell
/// `<< EOF` at `i`; not `<<<` (a here-string) or `a << b`.
pub(super) fn heredoc_at(bytes: &[u8], i: usize, shell: bool) -> Option<Heredoc> {
    if !bytes[i..].starts_with(b"<<") || bytes.get(i + 2) == Some(&b'<') || (i > 0 && bytes[i - 1] == b'<') {
        return None;
    }
    let mut k = i + 2;
    let indented = matches!(bytes.get(k), Some(b'~' | b'-'));
    k += usize::from(indented);
    let spaced_from = k;
    if shell {
        while bytes.get(k) == Some(&b' ') {
            k += 1;
        }
    }
    let spaced = k > spaced_from;
    let quote = bytes.get(k).copied().filter(|b| matches!(b, b'\'' | b'"'));
    k += usize::from(quote.is_some());
    let start = k;
    while bytes.get(k).copied().is_some_and(word_byte) {
        k += 1;
    }
    let tag = &bytes[start..k];
    if tag.is_empty() || tag.len() > MAX_HEREDOC_TAG || tag[0].is_ascii_digit() || quote.is_some_and(|q| bytes.get(k) != Some(&q)) {
        return None;
    }
    // `a <<B` / `$((a << b))` shift or append: an unquoted tag must look
    // like one (uppercase), and a bare Ruby `<<B` must follow a space.
    let upper = tag[0].is_ascii_uppercase() || tag[0] == b'_';
    let after_space = i > 0 && matches!(bytes[i - 1], b' ' | b'\t' | b'(' | b',' | b'=');
    if quote.is_none() && if shell { !upper || spaced || (i > 0 && word_byte(bytes[i - 1])) } else { !indented && !(upper && after_space) } {
        return None;
    }
    let mut h = Heredoc { tag: [0; MAX_HEREDOC_TAG], len: tag.len() as u8, indented, interpolating: quote != Some(b'\'') };
    h.tag[..tag.len()].copy_from_slice(tag);
    Some(h)
}

impl Heredoc {
    /// The length of the terminator line starting at `i` (without its line
    /// break), if that line closes the here-document.
    pub(super) fn closes_at(&self, bytes: &[u8], i: usize) -> Option<usize> {
        let mut k = i;
        if self.indented {
            while matches!(bytes.get(k), Some(b' ' | b'\t')) {
                k += 1;
            }
        }
        let tag = &self.tag[..self.len as usize];
        let end = k + tag.len();
        (bytes[k..].starts_with(tag) && matches!(bytes.get(end), None | Some(b'\n' | b'\r'))).then_some(end - i)
    }
}

/// Ruby `%w[a b]`, `%i(x)`, `%r{re}`, `%q<s>`, `%(s)` at `i`: the opening
/// and closing delimiters. `%` after an operand is modulo unless a space
/// separates them from a letter form (`f %w[a]`).
pub(super) fn percent_literal_at(bytes: &[u8], i: usize) -> Option<(u8, u8)> {
    let mut k = i + 1;
    let letter = bytes.get(k).is_some_and(|b| b"wWiIqQrs".contains(b));
    k += usize::from(letter);
    let close = match bytes.get(k)? {
        b'(' => b')',
        b'[' => b']',
        b'{' => b'}',
        b'<' => b'>',
        b'|' => b'|',
        b'!' => b'!',
        _ => return None,
    };
    let mut p = i;
    while p > 0 && matches!(bytes[p - 1], b' ' | b'\t') {
        p -= 1;
    }
    let operand = p > 0 && (word_byte(bytes[p - 1]) || b")]}\"'".contains(&bytes[p - 1]));
    (!operand || (letter && p < i)).then_some((bytes[k], close))
}
