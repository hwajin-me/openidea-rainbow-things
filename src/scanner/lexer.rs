//! Byte-bounded lexical classification, including tokens spanning calls.
use super::*;

mod rules;
use rules::*;

#[cfg(test)]
mod tests;


/// Nesting cap for string interpolations and JSX braces: lexer snapshots
/// clone the stack.
const MAX_INTERPOLATION_DEPTH: usize = 64;

/// Nesting cap for JSX elements (a counter; deeper elements share it).
const MAX_JSX_DEPTH: u16 = 64;

/// Bytes `step_jsx_tag` acts on outside attribute strings and comments.
const JSX_TAG_STOPS: [bool; 256] = {
    let mut stops = [false; 256];
    let special = b"\"'{}>/()[];,<";
    let mut k = 0;
    while k < special.len() {
        stops[special[k] as usize] = true;
        k += 1;
    }
    stops
};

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
    /// A JavaScript or Ruby regular expression literal; `multiline` for a
    /// Ruby regex opened at the end of a line.
    Regex { escaped: bool, in_class: bool, multiline: bool },
    /// The body of a here-document (`Lexer::heredoc`), from the line after
    /// its opener.
    Heredoc,
    /// A Ruby percent literal `%w[..]`; `depth` counts nested openers and
    /// `interpolating` forms (`%W`, `%r`, `%(`) embed `#{..}`.
    Percent { open: u8, close: u8, depth: u32, escaped: bool, interpolating: bool },
    /// Inside a JSX tag `<a b="c" d={e}>` (code, except attribute strings
    /// and comments); `depth` elements enclose it, `closing` for `</a>`,
    /// `quote` is the delimiter of the attribute string being read, `/` or
    /// `*` in a `//` or `/* */` comment between attributes, or 0.
    JsxTag { depth: u16, closing: bool, quote: u8 },
    /// JSX text inside `depth` open elements: code where quotes and `//`
    /// are plain text; `{..}` embeds code, `<` starts a tag.
    JsxText { depth: u16 },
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

/// Embedded code: an interpolation `${...}` / `#{...}` inside a literal or
/// a JSX `{...}`: the mode to go back to and how many `{` are open in it.
#[derive(Clone, Copy)]
struct Interpolation {
    resume: Mode,
    braces: u32,
}

/// Continuation state; no source slices or token-sized allocations are retained.
#[derive(Default, Clone)]
pub(crate) struct Lexer {
    mode: Mode,
    /// Remaining delimiter bytes, possibly crossing the byte limit.
    tail: usize,
    tail_skip: bool,
    /// Open string interpolations, innermost last (at most
    /// `MAX_INTERPOLATION_DEPTH`; deeper `${` stays string text).
    interpolations: Vec<Interpolation>,
    /// The here-document being read, or opened on the current line (its
    /// body then starts at the next line break).
    heredoc: Option<Heredoc>,
}

impl Lexer {
    /// Classify exactly `from..to`, carrying comments, escapes and delimiters.
    pub(crate) fn advance(&mut self, text: &str, lang: &Lang, skip: Skip, code: &mut Bits, from: usize, to: usize) {
        let bytes = text.as_bytes();
        let end = to.min(bytes.len());
        // Stop tables for code mode, indexed by (interpolating, heredoc
        // pending): braces and line breaks matter only then, and a single
        // lookup per byte keeps the skip loop tight.
        let mut starters = [starter_bytes(lang); 4];
        for (k, table) in starters.iter_mut().enumerate() {
            if k & 1 != 0 {
                table[b'{' as usize] = true;
                table[b'}' as usize] = true;
            }
            if k & 2 != 0 {
                table[b'\n' as usize] = true;
            }
        }
        // Look-ahead memo for regex literals, valid within this call only.
        let mut slash = SlashScan::default();
        // `#!/usr/bin/env node`: a shebang line is a comment (not Rust `#![`).
        if from == 0 && self.tail == 0 && matches!(self.mode, Mode::Code) && bytes.starts_with(b"#!") && bytes.get(2) != Some(&b'[') {
            self.mode = Mode::Line;
        }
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
                let stops = &starters[usize::from(!self.interpolations.is_empty()) | usize::from(self.heredoc.is_some()) << 1];
                while i < end && !stops[bytes[i] as usize] {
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
            match self.step(text, lang, skip, i, &mut slash) {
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
            Mode::Line => Some((run(&|b| b == b'\n' || b == b'\r'), skip.comments)),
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
            // A body line up to its break; line starts go to `step`.
            Mode::Heredoc if i > 0 && bytes[i - 1] != b'\n' => {
                let sigil = self.heredoc.filter(|h| h.interpolating).and(lang.interpolation).map(|(_, s)| s);
                Some((run(&|b| b == b'\n' || Some(b) == sigil), skip.strings))
            }
            Mode::Percent { open, close, escaped: false, interpolating, .. } => {
                let sigil = lang.interpolation.filter(|_| interpolating).map(|(_, s)| s);
                Some((run(&|b| b == open || b == close || b == b'\\' || Some(b) == sigil), skip.strings))
            }
            Mode::JsxText { .. } => Some((run(&|b| b == b'<' || b == b'{'), false)),
            Mode::JsxTag { quote: 0, .. } => Some((run(&|b| JSX_TAG_STOPS[b as usize]), false)),
            Mode::JsxTag { quote: b'/', .. } => Some((run(&|b| b == b'\n'), skip.comments)),
            Mode::JsxTag { quote: b'*', .. } => Some((run(&|b| b == b'*'), skip.comments)),
            Mode::JsxTag { quote, .. } => Some((run(&|b| b == quote), skip.strings)),
            _ => None,
        }
    }

    /// Handle the byte at `i`.
    fn step(&mut self, text: &str, lang: &Lang, skip: Skip, i: usize, slash: &mut SlashScan) -> Step {
        let bytes = text.as_bytes();
        let ch = bytes[i];
        let interpolation = self.interpolation_at(bytes, lang, i);
        match &mut self.mode {
            // A lone `\r` ends a line too (classic Mac line breaks).
            Mode::Line if ch == b'\n' || ch == b'\r' => {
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
            Mode::Regex { escaped, in_class, multiline } => {
                if *escaped {
                    *escaped = false;
                } else if ch == b'\\' {
                    *escaped = true;
                } else if lang.has(RUBY_LITERALS) && interpolation {
                    // Ruby `/a#{b}c/`.
                    let resume = self.mode;
                    return self.open_interpolation(resume, skip);
                } else if ch == b'[' {
                    *in_class = true;
                } else if ch == b']' {
                    *in_class = false;
                } else if ch == b'\n' && !*multiline {
                    self.mode = Mode::Code;
                    return Step::Again;
                } else if ch == b'/' && !*in_class {
                    self.mode = Mode::Code;
                }
                hide(skip.strings)
            }
            Mode::Heredoc => {
                if (i == 0 || bytes[i - 1] == b'\n')
                    && let Some(len) = self.heredoc.as_ref().and_then(|h| h.closes_at(bytes, i))
                {
                    self.mode = Mode::Code;
                    self.heredoc = None;
                    self.start_tail(len, skip.strings);
                    return Step::Again;
                }
                if self.heredoc.is_some_and(|h| h.interpolating) && self.interpolation_at(bytes, lang, i) {
                    return self.open_interpolation(Mode::Heredoc, skip);
                }
                hide(skip.strings)
            }
            Mode::Percent { open, close, depth, escaped, interpolating } => {
                if *escaped {
                    *escaped = false;
                } else if ch == b'\\' {
                    *escaped = true;
                } else if *interpolating && interpolation {
                    let resume = self.mode;
                    return self.open_interpolation(resume, skip);
                } else if ch == *close {
                    if *depth == 0 {
                        self.mode = Mode::Code;
                    } else {
                        *depth -= 1;
                    }
                } else if ch == *open {
                    *depth += 1;
                }
                hide(skip.strings)
            }
            Mode::JsxTag { depth, closing, quote } => {
                let (depth, closing, quote) = (*depth, *closing, *quote);
                self.step_jsx_tag(bytes, skip, i, depth, closing, quote)
            }
            Mode::JsxText { depth } => {
                let depth = *depth;
                // `plain_run` stops only at `<` and `{`.
                if ch == b'{' {
                    if self.interpolations.len() < MAX_INTERPOLATION_DEPTH {
                        self.interpolations.push(Interpolation { resume: Mode::JsxText { depth }, braces: 0 });
                        self.mode = Mode::Code;
                        return Step::Again;
                    }
                } else if bytes.get(i + 1) == Some(&b'/') {
                    self.mode = Mode::JsxTag { depth, closing: true, quote: 0 };
                } else if bytes.get(i + 1).is_some_and(|&b| b == b'>' || jsx_name_start(b)) {
                    self.mode = Mode::JsxTag { depth, closing: false, quote: 0 };
                }
                Step::Code
            }
            Mode::Code => self.step_code(text, lang, skip, i, slash),
        }
    }

    /// A byte inside a JSX tag.
    fn step_jsx_tag(&mut self, bytes: &[u8], skip: Skip, i: usize, depth: u16, closing: bool, quote: u8) -> Step {
        let ch = bytes[i];
        let next = bytes.get(i + 1).copied();
        match quote {
            0 => {}
            b'/' if ch == b'\n' => {
                self.mode = Mode::JsxTag { depth, closing, quote: 0 };
                return Step::Again;
            }
            b'/' => return hide(skip.comments),
            b'*' if ch == b'*' && next == Some(b'/') => {
                self.mode = Mode::JsxTag { depth, closing, quote: 0 };
                self.start_tail(2, skip.comments);
                return Step::Again;
            }
            b'*' => return hide(skip.comments),
            _ => {
                // Attribute strings have no escapes.
                if ch == quote {
                    self.mode = Mode::JsxTag { depth, closing, quote: 0 };
                }
                return hide(skip.strings);
            }
        }
        match ch {
            b'/' if matches!(next, Some(b'/' | b'*')) => {
                self.mode = Mode::JsxTag { depth, closing, quote: next.unwrap_or(0) };
                self.start_tail(2, skip.comments);
                Step::Again
            }
            b'"' | b'\'' if !closing => {
                self.mode = Mode::JsxTag { depth, closing, quote: ch };
                hide(skip.strings)
            }
            b'{' if !closing && self.interpolations.len() < MAX_INTERPOLATION_DEPTH => {
                self.interpolations.push(Interpolation { resume: self.mode, braces: 0 });
                self.mode = Mode::Code;
                Step::Again
            }
            b'>' => {
                let depth = if closing {
                    depth.saturating_sub(1)
                } else if bytes[i - 1] == b'/' {
                    depth
                } else {
                    (depth + 1).min(MAX_JSX_DEPTH)
                };
                self.mode = if depth == 0 { Mode::Code } else { Mode::JsxText { depth } };
                Step::Code
            }
            // Not a tag after all (a comparison or generic that looked like
            // one): back to code.
            b'(' | b')' | b'[' | b']' | b'}' | b';' | b',' | b'<' | b'"' | b'\'' | b'{' => {
                self.mode = Mode::Code;
                Step::Again
            }
            _ => Step::Code,
        }
    }

    /// `#{` / `${` at `i` opens an interpolation (below the depth cap).
    fn interpolation_at(&self, bytes: &[u8], lang: &Lang, i: usize) -> bool {
        self.interpolations.len() < MAX_INTERPOLATION_DEPTH && lang.interpolation.is_some_and(|(_, sigil)| bytes[i] == sigil && bytes.get(i + 1) == Some(&b'{'))
    }

    /// Enter the code of an interpolation at its sigil, which stays literal.
    fn open_interpolation(&mut self, resume: Mode, skip: Skip) -> Step {
        self.interpolations.push(Interpolation { resume, braces: 0 });
        self.mode = Mode::Code;
        hide(skip.strings)
    }

    fn step_quote(&mut self, bytes: &[u8], lang: &Lang, skip: Skip, i: usize, mut q: Quote) -> Step {
        let ch = bytes[i];
        if q.escaped {
            // `\` before CRLF continues the line through both bytes.
            q.escaped = ch == b'\r' && bytes.get(i + 1) == Some(&b'\n');
        } else if ch == b'\\' && !q.raw {
            q.escaped = true;
        } else if lang.interpolation.is_some_and(|(delimiter, _)| delimiter == q.delimiter) && self.interpolation_at(bytes, lang, i) {
            // `${` / `#{`: the sigil stays string, the braces and what is
            // between them are code.
            return self.open_interpolation(Mode::Quote(q), skip);
        } else if q.raw && ch == b'"' && bytes.get(i + 1) == Some(&b'"') {
            // `""` inside a verbatim string is one quote, not its end.
            self.start_tail(2, skip.strings);
            return Step::Again;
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

    fn step_code(&mut self, text: &str, lang: &Lang, skip: Skip, i: usize, slash: &mut SlashScan) -> Step {
        let bytes = text.as_bytes();
        let ch = bytes[i];
        // (Not in a `#{..}` of the heredoc body itself.)
        if ch == b'\n' && self.heredoc.is_some() && !matches!(self.interpolations.last(), Some(Interpolation { resume: Mode::Heredoc, .. })) {
            self.mode = Mode::Heredoc;
            return Step::Code;
        }
        if let Some(top) = self.interpolations.last_mut() {
            match ch {
                b'{' => top.braces += 1,
                b'}' => {
                    top.braces = top.braces.saturating_sub(1);
                    if top.braces == 0 {
                        self.mode = top.resume;
                        self.interpolations.pop();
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
            b'"' if lang.has(VERBATIM_STRINGS) && verbatim_prefix(bytes, i) => {
                self.mode = Mode::Quote(Quote { delimiter: b'"', multiline: true, escaped: false, raw: true, triple: false });
                hide(skip.strings)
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
            b'/' if lang.has(REGEX_LITERALS) => match regex_can_start(bytes, i, lang.has(RUBY_LITERALS), slash) {
                Some(multiline) => {
                    self.mode = Mode::Regex { escaped: false, in_class: false, multiline };
                    hide(skip.strings)
                }
                None => Step::Code,
            },
            b'<' if lang.has(JSX) && jsx_can_start(bytes, i) => {
                self.mode = Mode::JsxTag { depth: 0, closing: false, quote: 0 };
                Step::Code
            }
            b'<' if lang.has(HEREDOCS) && self.heredoc.is_none() => {
                // The opener line stays code; the body starts at its break.
                self.heredoc = heredoc_at(bytes, i, lang.has(HASH_STARTS_WORD));
                Step::Code
            }
            b'%' if lang.has(RUBY_LITERALS) => match percent_literal_at(bytes, i) {
                Some((open, close)) => {
                    // `%(` or `%w(`; `%|..|` closes before it could nest.
                    let len = if bytes[i + 1] == open { 2 } else { 3 };
                    let interpolating = len == 2 || matches!(bytes[i + 1], b'W' | b'I' | b'Q' | b'r');
                    self.mode = Mode::Percent { open, close, depth: 0, escaped: false, interpolating };
                    self.start_tail(len, skip.strings);
                    Step::Again
                }
                None => Step::Code,
            },
            _ => Step::Code,
        }
    }

    fn open_quote(&mut self, bytes: &[u8], lang: &Lang, skip: Skip, i: usize) -> Step {
        let ch = bytes[i];
        let triple = lang.has(TRIPLE_QUOTES) && ch != b'`' && starts_with_three(bytes, i, ch);
        self.mode = Mode::Quote(Quote {
            delimiter: ch,
            multiline: triple || ch == b'`' || // Ruby `'` stays single-line: a stray apostrophe (`=begin` prose,
            // `$'`) would otherwise hide the rest of the file.
            (lang.multiline_strings && (ch == b'"' || (lang.has(RUBY_LITERALS) && ch != b'\''))),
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

