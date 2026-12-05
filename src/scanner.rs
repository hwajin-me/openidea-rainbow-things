//! Scanners that find what to rainbow: brackets, indent guides and identifiers.
//!
//! All positions are 0-based lines with UTF-16 columns, as the editor uses.

use openidea_plugin::{Position, Range};

/// How a language writes comments and strings, enough to skip them.
#[derive(Debug, Clone, PartialEq)]
pub struct Lang {
    pub line_comments: &'static [&'static str],
    pub block_comment: Option<(&'static str, &'static str)>,
    /// `'` starts a string (false for Rust, where `'a` is a lifetime and only
    /// short `'x'` / `'\n'` forms are character literals).
    pub single_quote_strings: bool,
    pub backtick_strings: bool,
    /// `"` strings may span lines (Rust); otherwise they end at the line break.
    pub multiline_strings: bool,
}

impl Lang {
    pub const C_LIKE: Lang = Lang {
        line_comments: &["//"],
        block_comment: Some(("/*", "*/")),
        single_quote_strings: true,
        backtick_strings: true,
        multiline_strings: false,
    };

    /// Picks comment/string rules from a file's extension.
    pub fn for_path(path: &str) -> Lang {
        let file = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
        let ext = if file.contains('.') { file.rsplit('.').next().unwrap_or("") } else { file.as_str() };
        let hash = Lang { line_comments: &["#"], block_comment: None, backtick_strings: false, ..Self::C_LIKE };
        match ext {
            "rs" => Lang {
                single_quote_strings: false,
                backtick_strings: false,
                multiline_strings: true,
                ..Self::C_LIKE
            },
            "py" | "pyi" | "pyw" | "sh" | "bash" | "zsh" | "fish" | "rb" | "yaml" | "yml" | "toml" | "r"
            | "pl" | "pm" | "cmake" | "nix" | "conf" | "ini" | "cfg" | "properties" | "tf" | "hcl" | "ex"
            | "exs" | "jl" | "cr" | "nim" | "ps1" | "makefile" | "mk" | "dockerfile" | "containerfile"
            | "gitignore" | "dockerignore" | "env" | "awk" | "tcl" | "coffee" | "graphql" | "gql" => hash,
            "sql" => Lang { line_comments: &["--"], backtick_strings: false, ..Self::C_LIKE },
            "lua" => Lang { line_comments: &["--"], block_comment: Some(("--[[", "]]")), backtick_strings: false, ..Self::C_LIKE },
            "hs" | "lhs" | "elm" | "purs" => Lang {
                line_comments: &["--"],
                block_comment: Some(("{-", "-}")),
                single_quote_strings: false,
                backtick_strings: false,
                multiline_strings: false,
            },
            "ml" | "mli" | "fs" | "fsi" | "fsx" | "pas" => Lang {
                line_comments: &["//"],
                block_comment: Some(("(*", "*)")),
                single_quote_strings: false,
                backtick_strings: false,
                multiline_strings: true,
            },
            "html" | "htm" | "xml" | "vue" | "svelte" | "svg" | "xhtml" | "plist" | "xaml" | "jsp" => Lang {
                line_comments: &[],
                block_comment: Some(("<!--", "-->")),
                ..Self::C_LIKE
            },
            "md" | "markdown" | "txt" | "csv" | "tsv" | "log" => Lang {
                line_comments: &[],
                block_comment: Some(("<!--", "-->")),
                single_quote_strings: false,
                backtick_strings: false,
                multiline_strings: false,
            },
            "php" => Lang { line_comments: &["//", "#"], ..Self::C_LIKE },
            "clj" | "cljs" | "cljc" | "edn" | "lisp" | "el" | "scm" | "rkt" | "fnl" => Lang {
                line_comments: &[";"],
                block_comment: None,
                single_quote_strings: false,
                backtick_strings: false,
                multiline_strings: true,
            },
            "erl" | "hrl" | "tex" | "sty" => Lang {
                line_comments: &["%"],
                block_comment: None,
                single_quote_strings: false,
                backtick_strings: false,
                multiline_strings: false,
            },
            "vim" => Lang { line_comments: &["\""], block_comment: None, single_quote_strings: true, backtick_strings: false, multiline_strings: false },
            "bat" | "cmd" => Lang { line_comments: &["REM ", "rem ", "::"], block_comment: None, single_quote_strings: false, backtick_strings: false, multiline_strings: false },
            "json" | "jsonc" | "json5" => Self::C_LIKE,
            "kt" | "kts" | "swift" | "scala" | "groovy" | "gradle" | "go" | "dart" | "java" | "cs" => Lang {
                multiline_strings: true,
                ..Self::C_LIKE
            },
            _ => Self::C_LIKE,
        }
    }
}

/// What the scanner should skip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Skip {
    pub comments: bool,
    pub strings: bool,
}

impl Default for Skip {
    fn default() -> Self {
        Skip { comments: true, strings: true }
    }
}

/// The text with a flag per byte telling code from comments/strings.
/// Everything the scanners match is ASCII, so they work on bytes and only
/// decode chars where non-ASCII text (identifiers) needs it. This keeps
/// memory at one byte per byte of text, which matters for huge files.
pub struct Scanned<'a> {
    pub text: &'a str,
    pub code: Bits,
}

/// One bit per byte: set where the byte is code (not comment or string).
#[derive(Default, Clone)]
pub struct Bits(Vec<u64>);

impl Bits {
    pub fn ones(n: usize) -> Self {
        Bits(vec![u64::MAX; n.div_ceil(64)])
    }

    #[inline]
    pub fn get(&self, i: usize) -> bool {
        self.0[i >> 6] >> (i & 63) & 1 == 1
    }

    fn clear(&mut self, from: usize, to: usize) {
        for i in from..to {
            self.0[i >> 6] &= !(1u64 << (i & 63));
        }
    }
}

/// Walks forward through the text keeping the 0-based line and UTF-16 column.
struct Cursor<'a> {
    bytes: &'a [u8],
    i: usize,
    line: u32,
    col: u32,
}

impl<'a> Cursor<'a> {
    /// A cursor at byte `from`, which starts line `line`.
    fn at_line(text: &'a str, from: usize, line: u32) -> Self {
        Cursor { bytes: text.as_bytes(), i: from, line, col: 0 }
    }

    /// Position of byte `j` (a char boundary at or after the last one asked).
    fn at(&mut self, j: usize) -> Position {
        while self.i < j {
            let b = self.bytes[self.i];
            if b == b'\n' {
                self.line += 1;
                self.col = 0;
            } else if b & 0xC0 != 0x80 {
                // A char start: 4-byte UTF-8 chars are 2 UTF-16 units.
                self.col += if b >= 0xF0 { 2 } else { 1 };
            }
            self.i += 1;
        }
        Position::new(self.line, self.col)
    }
}

fn starts_at(bytes: &[u8], i: usize, pat: &str) -> bool {
    bytes[i..].starts_with(pat.as_bytes())
}

/// The char ending right before byte `i`.
fn char_before(text: &str, i: usize) -> Option<char> {
    text[..i].chars().next_back()
}

fn char_at(text: &str, i: usize) -> Option<char> {
    text.get(i..).and_then(|t| t.chars().next())
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether the char ending right before byte `i` is a word char.
fn word_before(text: &str, i: usize) -> bool {
    if i == 0 {
        return false;
    }
    let b = text.as_bytes()[i - 1];
    if b < 0x80 {
        b.is_ascii_alphanumeric() || b == b'_'
    } else {
        char_before(text, i).is_some_and(is_word)
    }
}

/// Classify every byte once; brackets and words both read this.
pub fn scan<'a>(text: &'a str, lang: &Lang, skip: Skip) -> Scanned<'a> {
    let mut code = Bits::ones(text.len());
    lex_range(text, lang, skip, &mut code, 0, text.len());
    Scanned { text, code }
}

/// Marks comments and strings starting in bytes `from..to` (`from` must be
/// outside any comment or string). Returns where lexing stopped: `to`, or
/// further when a comment or string runs past it. Resuming from there gives
/// the same result as one pass, so huge files are lexed in pieces.
pub fn lex_range(text: &str, lang: &Lang, skip: Skip, code: &mut Bits, from: usize, to: usize) -> usize {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mark = |code: &mut Bits, from: usize, to: usize, on: bool| {
        if on {
            code.clear(from, to.min(n));
        }
    };
    let mut starters = [false; 256];
    for b in [b'"', b'\'', b'`'] {
        starters[b as usize] = true;
    }
    for t in lang.line_comments.iter().chain(lang.block_comment.iter().map(|(o, _)| o)) {
        if let Some(b) = t.as_bytes().first() {
            starters[*b as usize] = true;
        }
    }
    let mut i = from;
    'outer: while i < to.min(n) {
        let ch = bytes[i];
        // Fast path: most bytes start nothing.
        if !starters[ch as usize] {
            i += 1;
            continue;
        }
        if let Some((open, close)) = lang.block_comment {
            if starts_at(bytes, i, open) {
                let mut j = i + open.len();
                while j < n && !starts_at(bytes, j, close) {
                    j += 1;
                }
                let end = (j + close.len()).min(n);
                mark(code, i, end, skip.comments);
                i = end;
                continue;
            }
        }
        for lc in lang.line_comments {
            if starts_at(bytes, i, lc) {
                let j = bytes[i..].iter().position(|b| *b == b'\n').map_or(n, |k| i + k);
                mark(code, i, j, skip.comments);
                i = j;
                continue 'outer;
            }
        }
        let quote = match ch {
            b'"' => true,
            b'`' => lang.backtick_strings,
            b'\'' if lang.single_quote_strings => true,
            b'\'' => {
                // Rust-style: a char literal only when it closes right away.
                let mut it = text[i + 1..].chars();
                let is_char = matches!((it.next(), it.next()), (Some('\\'), _) | (Some(_), Some('\'')));
                if !is_char {
                    i += 1; // a lifetime or label
                    continue;
                }
                true
            }
            _ => false,
        };
        if quote {
            let spans_lines = ch == b'`' || (ch == b'"' && lang.multiline_strings);
            let mut j = i + 1;
            while j < n {
                let c = bytes[j];
                if c == b'\\' {
                    j += 2;
                    continue;
                }
                if c == ch {
                    j += 1;
                    break;
                }
                if c == b'\n' && !spans_lines {
                    break; // an unterminated quote ends at the line break
                }
                j += 1;
            }
            mark(code, i, j, skip.strings);
            i = j.min(n).max(i + 1);
            continue;
        }
        i += 1;
    }
    i
}

/// The kinds of bracket the plugin colors.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kinds {
    pub round: bool,
    pub square: bool,
    pub curly: bool,
    pub angle: bool,
    /// Color every `<`/`>` instead of only generic-looking ones.
    pub angle_all: bool,
    /// Color `=>` (arrow functions, match arms) by nesting depth.
    pub arrow_fat: bool,
    /// Color `->` by nesting depth.
    pub arrow_thin: bool,
    /// `=>` only right after `)` (PHP: `fn($x) =>`, not array keys).
    pub fat_after_paren: bool,
    /// Rust closure pipes: `|a, b|` and `||`.
    pub pipes: bool,
    /// Anonymous function keywords followed by `(`: [`ANON_FUNCTION`] etc.
    pub anon: u8,
}

/// `function (` (JavaScript, PHP).
pub const ANON_FUNCTION: u8 = 1;
/// `fn (` (PHP arrow functions).
pub const ANON_FN: u8 = 2;
/// `fun (` (Kotlin).
pub const ANON_FUN: u8 = 4;
/// `func (` not starting a line (Go function literals).
pub const ANON_FUNC: u8 = 8;

fn ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// The last non-blank byte before `i` on the same line, if any.
fn prev_nonblank(bytes: &[u8], i: usize) -> Option<usize> {
    let mut j = i;
    while j > 0 {
        j -= 1;
        match bytes[j] {
            b' ' | b'\t' => continue,
            b'\n' | b'\r' => return None,
            _ => return Some(j),
        }
    }
    None
}

fn next_nonblank(bytes: &[u8], mut i: usize) -> Option<u8> {
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    bytes.get(i).copied()
}

/// PHP: `=>` of an arrow function (`fn(...) =>`, `fn($x): int =>`), not
/// an array key: an `fn` keyword earlier in the same statement on this line.
fn php_arrow_fn(bytes: &[u8], eq: usize) -> bool {
    let start = bytes[..eq].iter().rposition(|&b| matches!(b, b'\n' | b';' | b'[' | b',')).map_or(0, |k| k + 1);
    let seg = &bytes[start..eq];
    seg.windows(2).enumerate().any(|(k, w)| {
        w == b"fn"
            && (k == 0 || !ident_byte(seg[k - 1]))
            && next_nonblank(seg, k + 2) == Some(b'(')
    })
}

/// A Rust closure's opening `|`: after `(`, `,`, `=`, `{`, `;`, `:` or the
/// words `move` / `return`.
fn closure_start(bytes: &[u8], i: usize) -> bool {
    let Some(j) = prev_nonblank(bytes, i) else { return true };
    if matches!(bytes[j], b'(' | b',' | b'=' | b'{' | b';' | b':' | b'[') {
        return !(bytes[j] == b'=' && j > 0 && matches!(bytes[j - 1], b'=' | b'!' | b'<' | b'>'));
    }
    let end = j + 1;
    let mut k = end;
    while k > 0 && ident_byte(bytes[k - 1]) {
        k -= 1;
    }
    matches!(&bytes[k..end], b"move" | b"return")
}

impl Default for Kinds {
    fn default() -> Self {
        Kinds { round: true, square: true, curly: true, angle: true, angle_all: false, arrow_fat: true, arrow_thin: false, fat_after_paren: false, pipes: false, anon: 0 }
    }
}

/// A bracket character with the nesting depth it sits at.
#[derive(Debug, Clone, PartialEq)]
pub struct Bracket {
    pub range: Range,
    pub depth: usize,
    pub ch: char,
    /// Index of the matching bracket in the result list.
    pub partner: Option<usize>,
    /// Matched, but its partner lies outside the scanned lines.
    pub outside: bool,
}

/// An open bracket carried across scanned ranges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Open {
    pub ch: char,
    pub line: u32,
    pub col: u32,
}

/// The result of scanning a byte range for brackets.
pub struct BracketRun {
    pub brackets: Vec<Bracket>,
    /// Brackets still open at the end of the range, outermost first.
    pub stack: Vec<Open>,
    /// Positions of brackets known to be unmatched (closers with no opener,
    /// and `<` guesses dropped as comparisons).
    pub unmatched: Vec<(u32, u32)>,
    /// `=>` / `->` tokens (two columns) with the number of brackets open around them.
    pub arrows: Vec<(Range, usize)>,
}

fn opener_of(close: char) -> char {
    match close {
        ')' => '(',
        ']' => '[',
        '}' => '{',
        _ => '<',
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

/// Whether `<` at `i` opens a generic/type parameter list rather than being a
/// comparison or shift: it must follow an identifier character (or `::`) with
/// no space, and not be followed by `<`, `=` or whitespace.
/// Marks a guessed `<` that turned out to be a comparison.
pub const NOT_A_BRACKET: char = '\0';

fn is_generic_open(text: &str, i: usize) -> bool {
    // `i<10`, `a<-b`: comparisons, never type parameters.
    if char_at(text, i + 1).is_some_and(|c| c.is_ascii_digit() || c == '-') {
        return false;
    }
    let prev_ok = word_before(text, i) || (i > 0 && text.as_bytes()[i - 1] == b':');
    let next_ok = char_at(text, i + 1).is_some_and(|c| !c.is_whitespace() && c != '=' && c != '<');
    prev_ok && next_ok
}

/// Bracket characters in code with their nesting depth and matching partner.
#[cfg(test)]
pub fn scan_brackets_in(s: &Scanned, kinds: Kinds) -> Vec<Bracket> {
    scan_brackets_range(s, kinds, 0, s.text.len(), 0, &[], true).brackets
}

/// Brackets in bytes `from..to` (`from` starts line `line0`), continuing from
/// the brackets left open before `from`. With `keep` false nothing is
/// collected except the open stack and unmatched positions, which is how a
/// huge file is indexed without holding millions of brackets.
pub fn scan_brackets_range(
    s: &Scanned,
    kinds: Kinds,
    from: usize,
    to: usize,
    line0: u32,
    open: &[Open],
    keep: bool,
) -> BracketRun {
    let bytes = s.text.as_bytes();
    let mut cur = Cursor::at_line(s.text, from, line0);
    let mut out: Vec<Bracket> = Vec::new();
    let mut unmatched = Vec::new();
    let mut arrows = Vec::new();
    // Closing `|` of a Rust closure found ahead, and the depth to use.
    let mut pipe_close: Option<(usize, usize)> = None;
    // (opener, index in out; None when it opened before `from` or is not kept, line, col)
    let mut stack: Vec<(char, Option<usize>, u32, u32)> = open.iter().map(|o| (o.ch, None, o.line, o.col)).collect();
    for i in from..to.min(bytes.len()) {
        let ch = bytes[i] as char;
        if keep && kinds.pipes && bytes[i] == b'|' && s.code.get(i) {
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
                if let Some(n) = bytes[i + 1..stop].iter().position(|&b| b == b'|') {
                    arrows.push((Range { start: p, end: Position::new(p.line, p.character + 1) }, stack.len()));
                    pipe_close = Some((i + 1 + n, stack.len()));
                }
                continue;
            }
        }
        if pipe_close.is_some_and(|(at, _)| at == usize::MAX) {
            pipe_close = None; // second `|` of `||` passed
        }
        if keep && kinds.anon != 0 && matches!(bytes[i], b'f') && s.code.get(i) && !(i > 0 && ident_byte(bytes[i - 1])) {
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
        if keep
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
        let p = cur.at(i);
        let range = Range { start: p, end: Position::new(p.line, p.character + 1) };
        if matches!(ch, '(' | '[' | '{' | '<') {
            let idx = keep.then_some(out.len());
            stack.push((ch, idx, p.line, p.character));
            if keep {
                out.push(Bracket { range, depth: stack.len() - 1, ch, partner: None, outside: false });
            }
            continue;
        }
        // An unclosed `<` (a comparison we guessed wrong) never blocks a real closer.
        if ch != '>' {
            while stack.last().map(|t| t.0) == Some('<') {
                // A `<` guessed as generic was a comparison: not a bracket,
                // so neither colored nor flagged.
                let (_, oi, _, _) = stack.pop().unwrap();
                if let Some(oi) = oi {
                    out[oi].ch = NOT_A_BRACKET;
                }
            }
        }
        let depth = stack.len().saturating_sub(1);
        let mut partner = None;
        let mut outside = false;
        if stack.last().is_some_and(|t| t.0 == opener_of(ch)) {
            let (_, oi, _, _) = stack.pop().unwrap();
            match oi {
                Some(oi) => {
                    partner = Some(oi);
                    out[oi].partner = Some(out.len());
                }
                None => outside = true,
            }
        } else {
            unmatched.push((p.line, p.character));
        }
        if keep {
            out.push(Bracket { range, depth, ch, partner, outside });
        }
    }
    if to >= bytes.len() {
        // End of the text: `<` guesses never closed were comparisons too.
        for (ch, oi, _, _) in &stack {
            if let (Some(oi), '<') = (oi, ch) {
                out[*oi].ch = NOT_A_BRACKET;
            }
        }
    }
    BracketRun { brackets: out, stack: stack.into_iter().map(|(ch, _, line, col)| Open { ch, line, col }).collect(), unmatched, arrows }
}

/// Brackets with C-like rules and every kind enabled.
#[cfg(test)]
pub fn scan_brackets(text: &str) -> Vec<Bracket> {
    scan_brackets_in(&scan(text, &Lang::C_LIKE, Skip::default()), Kinds::default())
}

/// The bracket under or just before the caret, as an index.
/// The innermost matched pair enclosing (or touching) `line:col`, as the
/// opening bracket's index.
pub fn scope_at(brackets: &[Bracket], line: u32, col: u32) -> Option<usize> {
    let at = (line, col);
    let mut best: Option<usize> = None;
    for (i, b) in brackets.iter().enumerate() {
        let Some(p) = b.partner.filter(|p| *p > i) else { continue };
        let open = (b.range.start.line, b.range.start.character);
        let close = (brackets[p].range.end.line, brackets[p].range.end.character);
        if open <= at && at <= close && best.is_none_or(|o| brackets[o].depth < b.depth) {
            best = Some(i);
        }
    }
    best
}

pub fn bracket_at(brackets: &[Bracket], line: u32, col: u32) -> Option<usize> {
    let hit = |c: u32| {
        brackets.iter().position(|b| b.ch != NOT_A_BRACKET && b.range.start.line == line && b.range.start.character == c)
    };
    hit(col).or_else(|| col.checked_sub(1).and_then(hit))
}

/// A block of leading whitespace forming one indent level of one line.
#[derive(Debug, Clone, PartialEq)]
pub struct IndentBlock {
    pub range: Range,
    pub level: usize,
    /// The block is a partial run of spaces (not a full indent level).
    pub partial: bool,
}

/// One block per indent level of every line's leading whitespace: each tab is
/// one level, and every `indent_width` spaces form one level. Partial trailing
/// space runs become one block of their own, flagged `partial`. Blank lines
/// get no blocks.
/// The file's own indent unit: the most common step between the space
/// indents of consecutive lines (2 for `  a\n    b`), or `None` without one.
pub fn detect_indent(text: &str) -> Option<u32> {
    let mut counts = [0usize; 17];
    let mut prev = 0usize;
    for line in text.split('\n') {
        if line.trim().is_empty() || line.starts_with('\t') {
            continue;
        }
        let n = line.len() - line.trim_start_matches(' ').len();
        if n > prev && n - prev <= 16 {
            counts[n - prev] += 1;
        }
        prev = n;
    }
    let (best, hits) = counts.iter().enumerate().skip(1).max_by_key(|(i, c)| (**c, usize::MAX - *i))?;
    (*hits > 0).then_some(best as u32)
}

#[cfg(test)]
pub fn scan_indents(text: &str, indent_width: u32) -> Vec<IndentBlock> {
    scan_indents_from(text, indent_width, 0, &[])
}

/// Indent blocks of `text`, whose first line is line `line0` of the file.
/// Lines whose text starts with one of `ignore` (after the indent) get no
/// blocks, like Indent Rainbow's "ignore lines starting with" (` * ` lines
/// of doc comments are aligned by one space and would show as errors).
pub fn scan_indents_from(text: &str, indent_width: u32, line0: u32, ignore: &[String]) -> Vec<IndentBlock> {
    let mut out = Vec::new();
    if indent_width == 0 {
        return out;
    }
    for (line_no, line) in text.split('\n').enumerate() {
        let line_no = line_no as u32 + line0;
        let ws: Vec<char> = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        if ws.len() == line.trim_end_matches('\r').chars().count() {
            continue;
        }
        let rest = line.trim_start_matches([' ', '\t']);
        if ignore.iter().any(|p| rest.starts_with(p.as_str())) {
            continue;
        }
        let mut level = 0usize;
        let mut run_start: Option<u32> = None;
        let mut run_len = 0u32;
        let push = |out: &mut Vec<IndentBlock>, s: u32, e: u32, level: usize, partial: bool| {
            out.push(IndentBlock {
                range: Range { start: Position::new(line_no, s), end: Position::new(line_no, e) },
                level,
                partial,
            });
        };
        for (i, c) in ws.iter().enumerate() {
            let i = i as u32;
            if *c == '\t' {
                if let Some(s) = run_start.take() {
                    push(&mut out, s, i, level, true);
                    level += 1;
                    run_len = 0;
                }
                push(&mut out, i, i + 1, level, false);
                level += 1;
            } else {
                run_start.get_or_insert(i);
                run_len += 1;
                if run_len == indent_width {
                    push(&mut out, run_start.take().unwrap(), i + 1, level, false);
                    level += 1;
                    run_len = 0;
                }
            }
        }
        if let Some(s) = run_start {
            push(&mut out, s, ws.len() as u32, level, true);
        }
    }
    out
}

/// One occurrence of an identifier-like word.
#[derive(Debug, Clone, PartialEq)]
pub struct WordOccurrence<'a> {
    pub range: Range,
    pub text: &'a str,
    /// Followed (after spaces) by `(` or `!`: a function or macro.
    pub call: bool,
    /// In a type position: after `:` / `->`, or followed by `<` / `::`.
    pub typed: bool,
    /// A parameter name inside a doc comment.
    pub doc: bool,
}

/// All identifier-like words in code: runs of letters, digits and `_` that
/// start with a letter or `_`.
#[cfg(test)]
pub fn scan_words_in<'a>(s: &Scanned<'a>) -> Vec<WordOccurrence<'a>> {
    scan_words_range(s, 0, s.text.len(), 0)
}

/// Words in bytes `from..to`; `from` starts line `line0`.
pub fn scan_words_range<'a>(s: &Scanned<'a>, from: usize, to: usize, line0: u32) -> Vec<WordOccurrence<'a>> {
    let text = s.text;
    let bytes = text.as_bytes();
    let n = to.min(bytes.len());
    let mut cur = Cursor::at_line(text, from, line0);
    let mut out = Vec::new();
    let mut i = from;
    while i < n {
        let b0 = bytes[i];
        let starts = if b0 < 0x80 {
            b0.is_ascii_alphabetic() || b0 == b'_'
        } else {
            b0 & 0xC0 != 0x80 && char_at(text, i).is_some_and(char::is_alphabetic)
        };
        if !(starts && s.code.get(i) && !word_before(text, i)) {
            i += 1;
            continue;
        }
        let start = i;
        while i < n && s.code.get(i) {
            let b = bytes[i];
            if b < 0x80 {
                if !(b.is_ascii_alphanumeric() || b == b'_') {
                    break;
                }
                i += 1;
            } else {
                match char_at(text, i) {
                    Some(c) if is_word(c) => i += c.len_utf8(),
                    _ => break,
                }
            }
        }
        let word = &text[start..i];
        let st = cur.at(start);
        let width = if word.is_ascii() { word.len() as u32 } else { word.encode_utf16().count() as u32 };
        let mut k = i;
        while k < n && bytes[k] == b' ' {
            k += 1;
        }
        let next = bytes.get(k).copied();
        let mut call = matches!(next, Some(b'(') | Some(b'!'));
        // The name after `fun` / `fn` / `def` / `function` / `func` is a function.
        if !call {
            let mut e = start;
            while e > 0 && bytes[e - 1] == b' ' {
                e -= 1;
            }
            let mut a = e;
            while a > 0 && bytes[a - 1].is_ascii_alphabetic() {
                a -= 1;
            }
            call = e > a && e < start && matches!(&text[a..e], "fun" | "fn" | "def" | "function" | "func");
        }
        let mut b = start;
        while b > 0 && bytes[b - 1] == b' ' {
            b -= 1;
        }
        let p1 = b >= 1 && bytes[b - 1] == b':';
        let p2 = |pat: &[u8]| b >= 2 && &bytes[b - 2..b] == pat;
        let typed = (p1 && !p2(b"::"))
            || p2(b"->")
            || next == Some(b'<') && !call
            || bytes.get(k..k + 2) == Some(&b"::"[..]);
        out.push(WordOccurrence {
            range: Range { start: st, end: Position::new(st.line, st.character + width) },
            text: word,
            call,
            typed,
            doc: false,
        });
    }
    out
}

/// Parameter names in doc comments: `@param name`, `@param {Type} name`,
/// `@param Type $name` (PHPDoc), `@property`, `@arg`, and KDoc `[name]`, so a
/// parameter has its variable color in the docs too. Only bytes outside code
/// on comment-looking lines are read.
pub fn doc_params<'a>(s: &Scanned<'a>, from: usize, to: usize, line0: u32) -> Vec<WordOccurrence<'a>> {
    let text = s.text;
    let bytes = text.as_bytes();
    let n = to.min(bytes.len());
    let mut out = Vec::new();
    let mut cur = Cursor::at_line(text, from, line0);
    let mut line_start = from;
    let mut i = from;
    let ident = |mut k: usize| {
        let a = k;
        while k < n && (bytes[k].is_ascii_alphanumeric() || bytes[k] == b'_') {
            k += 1;
        }
        (a < k && !bytes[a].is_ascii_digit()).then_some(k)
    };
    while i < n {
        let b = bytes[i];
        if b == b'\n' {
            line_start = i + 1;
            i += 1;
            continue;
        }
        if s.code.get(i) || !(b == b'@' || b == b'[') {
            i += 1;
            continue;
        }
        let lead = text[line_start..i].trim_start();
        if !(lead.starts_with('*') || lead.starts_with("//") || lead.starts_with('#') || lead.starts_with("/*")) {
            i += 1;
            continue;
        }
        let mut name = None;
        if b == b'[' {
            if let Some(e) = ident(i + 1) {
                if bytes.get(e) == Some(&b']') && bytes[i + 1].is_ascii_lowercase() {
                    name = Some((i + 1, e));
                }
            }
        } else {
            let tag_end = ident(i + 1).unwrap_or(i + 1);
            if matches!(&text[i + 1..tag_end], "param" | "property" | "arg" | "argument" | "var" | "prop") {
                let mut k = tag_end;
                for _ in 0..3 {
                    while k < n && bytes[k] == b' ' {
                        k += 1;
                    }
                    if k < n && bytes[k] == b'{' {
                        // JSDoc type: skip to the matching brace.
                        let mut depth = 0;
                        while k < n && bytes[k] != b'\n' {
                            depth += (bytes[k] == b'{') as i32 - (bytes[k] == b'}') as i32;
                            k += 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        continue;
                    }
                    if k < n && bytes[k] == b'$' {
                        k += 1;
                    }
                    let Some(e) = ident(k) else { break };
                    // PHPDoc `Type $name`: a word followed by ` $` is the type.
                    let mut t = e;
                    while t < n && (bytes[t] == b' ' || bytes[t].is_ascii_alphanumeric() || b"_|<>[]?,\\".contains(&bytes[t])) {
                        t += 1;
                    }
                    if bytes.get(t) == Some(&b'$') && bytes[k - 1] != b'$' {
                        k = t;
                        continue;
                    }
                    name = Some((k, e));
                    break;
                }
            }
        }
        if let Some((a, e)) = name {
            let st = cur.at(a);
            out.push(WordOccurrence {
                range: Range { start: st, end: Position::new(st.line, st.character + (e - a) as u32) },
                text: &text[a..e],
                call: false,
                typed: false,
                doc: true,
            });
            i = e;
        } else {
            i += 1;
        }
    }
    out
}

/// Code words plus doc-comment parameter names, in text order.
pub fn words_with_docs<'a>(s: &Scanned<'a>, from: usize, to: usize, line0: u32, docs: bool) -> Vec<WordOccurrence<'a>> {
    let code = scan_words_range(s, from, to, line0);
    if !docs {
        return code;
    }
    let extra = doc_params(s, from, to, line0);
    if extra.is_empty() {
        return code;
    }
    let mut out = Vec::with_capacity(code.len() + extra.len());
    let (mut a, mut b) = (code.into_iter().peekable(), extra.into_iter().peekable());
    loop {
        let take_a = match (a.peek(), b.peek()) {
            (Some(x), Some(y)) => (x.range.start.line, x.range.start.character) <= (y.range.start.line, y.range.start.character),
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };
        out.extend(if take_a { a.next() } else { b.next() });
    }
    out
}

/// Words with C-like rules.
#[cfg(test)]
pub fn scan_words(text: &str) -> Vec<WordOccurrence<'_>> {
    scan_words_in(&scan(text, &Lang::C_LIKE, Skip::default()))
}

/// A tag name of HTML/XML-like markup with its nesting depth.
#[derive(Debug, Clone, PartialEq)]
pub struct TagName {
    pub range: Range,
    pub depth: usize,
}

const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr", "!doctype",
];

/// Names of opening and closing tags (`<div`, `</div`), colored by depth
/// like Rainbow Brackets does for HTML/XML. Comments (`<!--`) are skipped.
pub fn scan_tags(text: &str) -> Vec<TagName> {
    let chars: Vec<char> = text.chars().collect();
    let mut pos = Vec::with_capacity(chars.len() + 1);
    let (mut line, mut col) = (0u32, 0u32);
    for c in &chars {
        pos.push(Position::new(line, col));
        if *c == '\n' {
            line += 1;
            col = 0;
        } else {
            col += c.len_utf16() as u32;
        }
    }
    pos.push(Position::new(line, col));
    let mut out = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' && chars.get(i + 1..i + 4) == Some(&['!', '-', '-'][..]) {
            while i < chars.len() && !(chars[i] == '>' && i >= 2 && chars[i - 1] == '-' && chars[i - 2] == '-') {
                i += 1;
            }
            continue;
        }
        if chars[i] != '<' {
            i += 1;
            continue;
        }
        let closing = chars.get(i + 1) == Some(&'/');
        let start = i + 1 + closing as usize;
        let mut end = start;
        while end < chars.len() && (chars[end].is_alphanumeric() || matches!(chars[end], '-' | '_' | ':' | '.' | '!')) {
            end += 1;
        }
        if end == start || !(chars[start].is_alphabetic() || chars[start] == '!') {
            i += 1;
            continue;
        }
        let name: String = chars[start..end].iter().collect::<String>().to_ascii_lowercase();
        let mut k = end;
        while k < chars.len() && chars[k] != '>' {
            k += 1;
        }
        let self_closing = k > 0 && chars.get(k - 1) == Some(&'/');
        let range = Range { start: pos[start], end: pos[end] };
        if closing {
            let at = stack.iter().rposition(|n| *n == name);
            let depth = at.unwrap_or(stack.len());
            if let Some(at) = at {
                stack.truncate(at);
            }
            out.push(TagName { range, depth });
        } else {
            out.push(TagName { range, depth: stack.len() });
            if !self_closing && !VOID_TAGS.contains(&name.as_str()) {
                stack.push(name);
            }
        }
        i = k;
    }
    out
}

#[cfg(test)]
mod tag_tests {
    use super::*;

    #[test]
    fn tag_depths() {
        let t = scan_tags("<div><br><p>x</p><img/></div><!-- <a> -->");
        let d: Vec<usize> = t.iter().map(|t| t.depth).collect();
        assert_eq!(d, [0, 1, 1, 1, 1, 0]);
        assert_eq!(t[0].range.start.character, 1);
    }
}
