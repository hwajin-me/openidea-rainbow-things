//! Byte-bounded lexical classification, including tokens spanning calls.
use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_byte_boundary_preserves_lexical_state() {
        for path in ["a.rs", "a.ts", "a.lua", "a.py", "a.go", "a.kt", "a.rb", "a.sh", "a.cpp", "a.php"] {
            let lang = Lang::for_path(path);
            let text = "{ /* a /* n */ ( */ \"x\\\"é\n{}\" // []\n'ß' 'a `x\\`[]` --[[{}]] #()\n r#\"q \" (\"# \"\"\"t\n(\"\"\" x = /[(]/ ; `a ${f(`b`)} c` \"k ${g(1)} #{h(2)}\" 1'000 #[A(1)] $# ${#a[@]}\n}";
            for comments in [false, true] {
                for strings in [false, true] {
                    let skip = Skip { comments, strings };
                    let full = scan(text, &lang, skip);
                    for size in 1..12 {
                        let mut code = Bits::ones(text.len());
                        let mut lexer = Lexer::default();
                        for from in (0..text.len()).step_by(size) {
                            lexer.advance(text, &lang, skip, &mut code, from, (from + size).min(text.len()));
                        }
                        for i in 0..text.len() {
                            assert_eq!(code.get(i), full.code.get(i), "{path}, size {size}, byte {i}");
                        }
                    }
                }
            }
        }
    }
}


/// Where the lexer is: in code, or inside a comment or literal.
#[derive(Default, Clone, Copy)]
enum Mode {
    #[default]
    Code,
    /// A line comment, up to the line break.
    Line,
    /// A block comment; `depth` counts nested openers (Rust, Kotlin, ...).
    Block { close: &'static str, depth: u32 },
    /// A quoted string or character literal.
    Quote(Quote),
    /// A Rust raw string `r#"..."#`, closed by `"` and `hashes` `#`s.
    RawString { hashes: usize },
    /// A JavaScript regular expression literal.
    Regex { escaped: bool, in_class: bool },
}

/// The state of a quoted literal.
#[derive(Clone, Copy)]
struct Quote {
    delimiter: u8,
    /// May span lines.
    multiline: bool,
    /// The previous byte was a backslash.
    escaped: bool,
    /// Backslashes are plain text (Go raw strings).
    raw: bool,
    /// Closed by three delimiters (`"""`, `\'\'\'`).
    triple: bool,
}

/// An interpolation `${...}` / `#{...}` inside a string: the string to go
/// back to and how many `{` are open in the embedded code.
#[derive(Clone, Copy)]
struct Interpolation {
    string: Quote,
    braces: u32,
}

/// Continuation state; no source slices or token-sized allocations are retained.
#[derive(Default, Clone)]
pub(crate) struct Lexer {
    mode: Mode,
    /// Remaining delimiter bytes, possibly crossing the byte limit.
    tail: usize,
    tail_skip: bool,
    /// Open string interpolations, innermost last.
    interpolations: Vec<Interpolation>,
}

impl Lexer {
    /// Classify exactly `from..to`, carrying comments, escapes and delimiters.
    pub(crate) fn advance(&mut self, text: &str, lang: &Lang, skip: Skip, code: &mut Bits, from: usize, to: usize) {
        let bytes = text.as_bytes();
        let end = to.min(bytes.len());
        let starters = starter_bytes(lang);
        let mut i = from;
        while i < end {
            if self.tail > 0 {
                let stop = (i + self.tail).min(end);
                if self.tail_skip {
                    code.clear(i, stop);
                }
                self.tail -= stop - i;
                i = stop;
                continue;
            }
            if matches!(self.mode, Mode::Code) {
                let interpolating = !self.interpolations.is_empty();
                while i < end && !starters[bytes[i] as usize] && !(interpolating && matches!(bytes[i], b'{' | b'}')) {
                    i += 1;
                }
                if i == end {
                    break;
                }
            }
            // Inside comments and strings, jump to the next byte that can
            // change the state and clear the bits in between at once.
            if let Some((stop, hidden)) = self.plain_run(bytes, lang, skip, i, end)
                && stop > i
            {
                if hidden {
                    code.clear(i, stop);
                }
                i = stop;
                continue;
            }
            match self.step(text, lang, skip, i) {
                Step::Hidden => {
                    code.clear(i, i + 1);
                    i += 1;
                }
                Step::Code => i += 1,
                Step::Again => {}
            }
        }
    }

    /// In a comment or string: the end of the run of bytes from `i` that
    /// cannot change the state, and whether that run is hidden.
    fn plain_run(&self, bytes: &[u8], lang: &Lang, skip: Skip, i: usize, end: usize) -> Option<(usize, bool)> {
        let run = |stop_at: &dyn Fn(u8) -> bool| {
            let mut k = i;
            while k < end && !stop_at(bytes[k]) {
                k += 1;
            }
            k
        };
        match self.mode {
            Mode::Line => Some((run(&|b| b == b'\n'), skip.comments)),
            Mode::Block { close, .. } => {
                let close0 = close.as_bytes()[0];
                let open0 = lang.block_comment.filter(|_| lang.has(NESTED_COMMENTS)).map(|(open, _)| open.as_bytes()[0]);
                Some((run(&|b| b == close0 || Some(b) == open0), skip.comments))
            }
            Mode::Quote(q) if !q.escaped => {
                let sigil = lang.interpolation.filter(|(d, _)| *d == q.delimiter).map(|(_, s)| s);
                Some((run(&|b| b == q.delimiter || b == b'\\' || b == b'\n' || Some(b) == sigil), skip.strings))
            }
            Mode::RawString { .. } => Some((run(&|b| b == b'"'), skip.strings)),
            _ => None,
        }
    }

    /// Handle the byte at `i`.
    fn step(&mut self, text: &str, lang: &Lang, skip: Skip, i: usize) -> Step {
        let bytes = text.as_bytes();
        let ch = bytes[i];
        match &mut self.mode {
            Mode::Line if ch == b'\n' => {
                self.mode = Mode::Code;
                Step::Again
            }
            Mode::Line => hide(skip.comments),
            Mode::Block { close, depth } => {
                let close = *close;
                if lang.has(NESTED_COMMENTS) && lang.block_comment.is_some_and(|(open, _)| starts_at(bytes, i, open)) {
                    *depth += 1;
                    let open_len = lang.block_comment.map_or(1, |(open, _)| open.len());
                    self.start_tail(open_len, skip.comments);
                    return Step::Again;
                }
                if starts_at(bytes, i, close) {
                    if *depth == 0 {
                        self.mode = Mode::Code;
                    } else {
                        *depth -= 1;
                    }
                    self.start_tail(close.len(), skip.comments);
                    return Step::Again;
                }
                hide(skip.comments)
            }
            Mode::Quote(q) => {
                let q = *q;
                self.step_quote(bytes, lang, skip, i, q)
            }
            Mode::RawString { hashes } => {
                let hashes = *hashes;
                if ch == b'"' && bytes.get(i + 1..i + 1 + hashes).is_some_and(|h| h.iter().all(|&b| b == b'#')) {
                    self.mode = Mode::Code;
                    self.start_tail(1 + hashes, skip.strings);
                    return Step::Again;
                }
                hide(skip.strings)
            }
            Mode::Regex { escaped, in_class } => {
                if *escaped {
                    *escaped = false;
                } else if ch == b'\\' {
                    *escaped = true;
                } else if ch == b'[' {
                    *in_class = true;
                } else if ch == b']' {
                    *in_class = false;
                } else if ch == b'\n' {
                    self.mode = Mode::Code;
                    return Step::Again;
                } else if ch == b'/' && !*in_class {
                    self.mode = Mode::Code;
                }
                hide(skip.strings)
            }
            Mode::Code => self.step_code(text, lang, skip, i),
        }
    }

    fn step_quote(&mut self, bytes: &[u8], lang: &Lang, skip: Skip, i: usize, mut q: Quote) -> Step {
        let ch = bytes[i];
        if q.escaped {
            q.escaped = false;
        } else if ch == b'\\' && !q.raw {
            q.escaped = true;
        } else if lang.interpolation.is_some_and(|(delimiter, sigil)| delimiter == q.delimiter && ch == sigil && bytes.get(i + 1) == Some(&b'{')) {
            // `${` / `#{`: the sigil stays string, the braces and what is
            // between them are code.
            self.interpolations.push(Interpolation { string: q, braces: 0 });
            self.mode = Mode::Code;
            return hide(skip.strings);
        } else if ch == q.delimiter && (!q.triple || starts_with_three(bytes, i, ch)) {
            self.mode = Mode::Code;
            if q.triple {
                // `""""a""""`: extra quotes belong to the content, so the
                // string closes with the last three of the run.
                let run = bytes[i..].iter().take_while(|&&b| b == ch).count();
                self.start_tail(run.max(3), skip.strings);
                return Step::Again;
            }
            return hide(skip.strings);
        } else if ch == b'\n' && !q.multiline {
            self.mode = Mode::Code;
            return Step::Again;
        }
        self.mode = Mode::Quote(q);
        hide(skip.strings)
    }

    fn step_code(&mut self, text: &str, lang: &Lang, skip: Skip, i: usize) -> Step {
        let bytes = text.as_bytes();
        let ch = bytes[i];
        if let Some(top) = self.interpolations.last_mut() {
            match ch {
                b'{' => top.braces += 1,
                b'}' => {
                    top.braces = top.braces.saturating_sub(1);
                    if top.braces == 0 {
                        let string = top.string;
                        self.interpolations.pop();
                        self.mode = Mode::Quote(string);
                    }
                }
                _ => {}
            }
            if matches!(ch, b'{' | b'}') {
                return Step::Code;
            }
        }
        if let Some((open, close)) = lang.block_comment.filter(|(open, _)| starts_at(bytes, i, open)) {
            self.mode = Mode::Block { close, depth: 0 };
            self.start_tail(open.len(), skip.comments);
            return Step::Again;
        }
        if let Some(open) = lang.line_comments.iter().find(|open| starts_at(bytes, i, open)) {
            if line_comment_here(bytes, lang, i) {
                self.mode = Mode::Line;
                self.start_tail(open.len(), skip.comments);
                return Step::Again;
            }
            return Step::Code;
        }
        match ch {
            b'"' if lang.has(RUST_RAW_STRINGS) => {
                if let Some(hashes) = rust_raw_string_hashes(bytes, i) {
                    self.mode = Mode::RawString { hashes };
                    return hide(skip.strings);
                }
                self.open_quote(bytes, lang, skip, i)
            }
            b'"' => self.open_quote(bytes, lang, skip, i),
            b'`' if lang.backtick_strings => self.open_quote(bytes, lang, skip, i),
            b'\'' if lang.has(DIGIT_SEPARATORS) && digit_separator(bytes, i) => Step::Code,
            b'\'' if lang.single_quote_strings => self.open_quote(bytes, lang, skip, i),
            b'\'' => {
                let mut chars = text[i + 1..].chars();
                if matches!((chars.next(), chars.next()), (Some('\\'), _) | (Some(_), Some('\''))) {
                    self.open_quote(bytes, lang, skip, i)
                } else {
                    Step::Code
                }
            }
            b'/' if lang.has(REGEX_LITERALS) && regex_can_start(bytes, i) => {
                self.mode = Mode::Regex { escaped: false, in_class: false };
                hide(skip.strings)
            }
            _ => Step::Code,
        }
    }

    fn open_quote(&mut self, bytes: &[u8], lang: &Lang, skip: Skip, i: usize) -> Step {
        let ch = bytes[i];
        let triple = lang.has(TRIPLE_QUOTES) && ch != b'`' && starts_with_three(bytes, i, ch);
        self.mode = Mode::Quote(Quote {
            delimiter: ch,
            multiline: triple || ch == b'`' || (ch == b'"' && lang.multiline_strings),
            escaped: false,
            raw: ch == b'`' && lang.has(RAW_BACKTICKS),
            triple,
        });
        if triple {
            self.start_tail(3, skip.strings);
            return Step::Again;
        }
        hide(skip.strings)
    }

    fn start_tail(&mut self, len: usize, hidden: bool) {
        self.tail = len;
        self.tail_skip = hidden;
    }
}

/// What to do with the current byte.
enum Step {
    /// Not code: clear its bit and move on.
    Hidden,
    /// Code: move on.
    Code,
    /// The state changed without consuming the byte (a tail was queued or
    /// the byte must be seen again in the new mode).
    Again,
}

fn hide(hidden: bool) -> Step {
    if hidden { Step::Hidden } else { Step::Code }
}

/// Bytes at which code mode has to stop and look.
fn starter_bytes(lang: &Lang) -> [bool; 256] {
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

fn starts_with_three(bytes: &[u8], i: usize, ch: u8) -> bool {
    bytes.get(i..i + 3).is_some_and(|t| t.iter().all(|&b| b == ch))
}

/// Whether a line-comment opener at `i` really starts a comment: in shells
/// `#` must start a word (`$#`, `${#a}` are not comments); in PHP `#[` is an
/// attribute.
fn line_comment_here(bytes: &[u8], lang: &Lang, i: usize) -> bool {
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
fn rust_raw_string_hashes(bytes: &[u8], i: usize) -> Option<usize> {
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
fn digit_separator(bytes: &[u8], i: usize) -> bool {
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
const REGEX_LOOKAHEAD: usize = 1024;

/// A `/` that starts a regular expression rather than dividing: at the start
/// of an expression (after an operator or opening bracket, or `return`).
fn regex_can_start(bytes: &[u8], i: usize) -> bool {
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
