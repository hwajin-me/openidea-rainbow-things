//! Scanners that find what to rainbow: brackets, indent guides and identifiers.
//!
//! All positions are 0-based lines with UTF-16 columns, as the editor uses.

mod brackets;
mod indents;
mod words;
mod tags;
mod lexer;
pub(crate) use lexer::Lexer;

pub(crate) use brackets::*;
pub(crate) use indents::*;
pub(crate) use words::*;
pub(crate) use tags::*;

use openidea_plugin::{Position, Range};

/// How a language writes comments and strings, enough to skip them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Lang {
    /// Prefixes that begin single-line comments.
    pub(crate) line_comments: &'static [&'static str],
    /// Optional opening and closing block-comment delimiters.
    pub(crate) block_comment: Option<(&'static str, &'static str)>,
    /// `'` starts a string (false for Rust, where `'a` is a lifetime and only
    /// short `'x'` / `'\n'` forms are character literals).
    pub(crate) single_quote_strings: bool,
    /// Whether backticks delimit string literals.
    pub(crate) backtick_strings: bool,
    /// `"` strings may span lines (Rust); otherwise they end at the line break.
    pub(crate) multiline_strings: bool,
    /// Extra lexical rules (`NESTED_COMMENTS`, `TRIPLE_QUOTES`, ...).
    pub(crate) features: u16,
    /// String interpolation: (string delimiter, sigil before `{`), e.g.
    /// JavaScript `` ` `` + `$`, Kotlin `"` + `$`, Ruby `"` + `#`.
    pub(crate) interpolation: Option<(u8, u8)>,
}

/// Block comments nest (Rust, Kotlin, Swift, Scala, Haskell).
pub(crate) const NESTED_COMMENTS: u16 = 1;
/// Rust raw strings `r#"..."#`.
pub(crate) const RUST_RAW_STRINGS: u16 = 2;
/// `"""` / `\'\'\'` strings span lines.
pub(crate) const TRIPLE_QUOTES: u16 = 4;
/// Backtick strings have no escapes (Go raw strings).
pub(crate) const RAW_BACKTICKS: u16 = 8;
/// `#` starts a comment only at the start of a word (shells: `$#`, `${#a}`).
pub(crate) const HASH_STARTS_WORD: u16 = 16;
/// `1'000'000` digit separators (C++14).
pub(crate) const DIGIT_SEPARATORS: u16 = 32;
/// `#[Attr]` is an attribute, not a comment (PHP 8).
pub(crate) const PHP_ATTRIBUTES: u16 = 64;
/// `/.../` regular expression literals (JavaScript, TypeScript).
pub(crate) const REGEX_LITERALS: u16 = 128;
/// Ruby literals: `%w[..]` / `%r{..}` percent literals and `ident /re/`
/// regex arguments.
pub(crate) const RUBY_LITERALS: u16 = 256;
/// `<<~ID` / `<<-ID` / `<<'ID'` here-documents (Ruby, shells).
pub(crate) const HEREDOCS: u16 = 512;
/// JSX elements, whose text has no string or comment syntax (JavaScript,
/// JSX, TSX; not `.ts`).
pub(crate) const JSX: u16 = 1024;
/// C# verbatim strings `@"C:\dir\"`: backslashes are plain text, `""` is a
/// quote, and they span lines.
pub(crate) const VERBATIM_STRINGS: u16 = 2048;

impl Lang {
    /// Default comment and quote rules for C-like source.
    pub(crate) const C_LIKE: Lang = Lang {
        line_comments: &["//"],
        block_comment: Some(("/*", "*/")),
        single_quote_strings: true,
        backtick_strings: true,
        multiline_strings: false,
        features: 0,
        interpolation: None,
    };

    /// Whether a lexical feature is on.
    pub(crate) fn has(&self, feature: u16) -> bool {
        self.features & feature != 0
    }

    /// Picks comment/string rules from a file's extension.
    pub(crate) fn for_path(path: &str) -> Lang {
        let file = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
        let ext = if file.contains('.') { file.rsplit('.').next().unwrap_or("") } else { file.as_str() };
        let hash = Lang { line_comments: &["#"], block_comment: None, backtick_strings: false, ..Self::C_LIKE };
        match ext {
            "rs" => Lang {
                single_quote_strings: false,
                backtick_strings: false,
                multiline_strings: true,
                features: NESTED_COMMENTS | RUST_RAW_STRINGS,
                ..Self::C_LIKE
            },
            "py" | "pyi" | "pyw" => Lang { features: TRIPLE_QUOTES, ..hash },
            "sh" | "bash" | "zsh" | "fish" => Lang { features: HASH_STARTS_WORD | HEREDOCS, ..hash },
            // Ruby strings span lines; backticks run commands.
            "rb" | "rake" | "gemspec" => Lang {
                backtick_strings: true,
                multiline_strings: true,
                features: REGEX_LITERALS | RUBY_LITERALS | HEREDOCS,
                interpolation: Some((b'"', b'#')),
                ..hash
            },
            "js" | "jsx" | "mjs" | "cjs" | "tsx" => Lang {
                features: REGEX_LITERALS | JSX,
                interpolation: Some((b'`', b'$')),
                ..Self::C_LIKE
            },
            "ts" | "mts" | "cts" => Lang {
                features: REGEX_LITERALS,
                interpolation: Some((b'`', b'$')),
                ..Self::C_LIKE
            },
            "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "ino" => Lang { features: DIGIT_SEPARATORS, ..Self::C_LIKE },
            "yaml" | "yml" | "toml" | "r"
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
                features: NESTED_COMMENTS,
                interpolation: None,
            },
            "ml" | "mli" | "fs" | "fsi" | "fsx" | "pas" => Lang {
                line_comments: &["//"],
                block_comment: Some(("(*", "*)")),
                single_quote_strings: false,
                backtick_strings: false,
                multiline_strings: true,
                features: 0,
                interpolation: None,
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
                features: 0,
                interpolation: None,
            },
            "php" => Lang { line_comments: &["//", "#"], features: PHP_ATTRIBUTES, ..Self::C_LIKE },
            "clj" | "cljs" | "cljc" | "edn" | "lisp" | "el" | "scm" | "rkt" | "fnl" => Lang {
                line_comments: &[";"],
                block_comment: None,
                single_quote_strings: false,
                backtick_strings: false,
                multiline_strings: true,
                features: 0,
                interpolation: None,
            },
            "erl" | "hrl" | "tex" | "sty" => Lang {
                line_comments: &["%"],
                block_comment: None,
                single_quote_strings: false,
                backtick_strings: false,
                multiline_strings: false,
                features: 0,
                interpolation: None,
            },
            "vim" => Lang { line_comments: &["\""], block_comment: None, single_quote_strings: true, backtick_strings: false, multiline_strings: false, features: 0, interpolation: None },
            "bat" | "cmd" => Lang { line_comments: &["REM ", "rem ", "::"], block_comment: None, single_quote_strings: false, backtick_strings: false, multiline_strings: false, features: 0, interpolation: None },
            "json" | "jsonc" | "json5" => Self::C_LIKE,
            "kt" | "kts" => Lang {
                multiline_strings: true,
                features: NESTED_COMMENTS | TRIPLE_QUOTES,
                interpolation: Some((b'"', b'$')),
                ..Self::C_LIKE
            },
            "swift" | "scala" => Lang { multiline_strings: true, features: NESTED_COMMENTS | TRIPLE_QUOTES, ..Self::C_LIKE },
            "go" => Lang { multiline_strings: true, single_quote_strings: false, features: RAW_BACKTICKS, ..Self::C_LIKE },
            "java" | "groovy" | "gradle" | "dart" => Lang { multiline_strings: true, features: TRIPLE_QUOTES, ..Self::C_LIKE },
            // Only verbatim (`@"`) and raw (`"""`) strings span lines.
            "cs" => Lang { features: VERBATIM_STRINGS | TRIPLE_QUOTES, ..Self::C_LIKE },
            _ => Self::C_LIKE,
        }
    }
}

/// What the scanner should skip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Skip {
    /// Whether comment contents are excluded from code.
    pub(crate) comments: bool,
    /// Whether string contents are excluded from code.
    pub(crate) strings: bool,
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
pub(crate) struct Scanned<'a> {
    /// Source text classified by the scan.
    pub(crate) text: &'a str,
    /// Bitset identifying code bytes outside skipped content.
    pub(crate) code: Bits,
}

/// One bit per byte: set where the byte is code (not comment or string).
#[derive(Default, Clone)]
pub(crate) struct Bits(Vec<u64>);

impl Bits {
    /// Create a bitset with its first n bits set.
    pub(crate) fn ones(n: usize) -> Self {
        Bits(vec![u64::MAX; n.div_ceil(64)])
    }

    /// A bitset of `n` bits whose first `keep` bits come from `old` and the
    /// rest are set.
    pub(crate) fn with_prefix(old: &Bits, keep: usize, n: usize) -> Self {
        let mut b = Bits::ones(n);
        let full = keep / 64;
        b.0[..full].copy_from_slice(&old.0[..full]);
        let rest = keep % 64;
        if rest > 0 {
            b.0[full] = old.0[full] | (u64::MAX << rest);
        }
        b
    }

    #[cfg(test)]
    pub(crate) fn clear_for_test(&mut self, from: usize, to: usize) {
        self.clear(from, to);
    }

    /// Test whether a byte offset is code.
    #[inline]
    pub(crate) fn get(&self, i: usize) -> bool {
        self.0[i >> 6] >> (i & 63) & 1 == 1
    }

    /// The first index from `i` (before `n`) whose bit is `set`, or `n`;
    /// skips whole words that cannot hold one.
    pub(crate) fn next(&self, i: usize, set: bool, n: usize) -> usize {
        let mut w = i >> 6;
        if w >= self.0.len() {
            return n;
        }
        let flip = |x: u64| if set { x } else { !x };
        let mut bits = flip(self.0[w]) & (u64::MAX << (i & 63));
        loop {
            if bits != 0 {
                return ((w << 6) + bits.trailing_zeros() as usize).min(n);
            }
            w += 1;
            if w >= self.0.len() {
                return n;
            }
            bits = flip(self.0[w]);
        }
    }

    /// Clear bits `from..to`, a whole word at a time where possible.
    fn clear(&mut self, from: usize, to: usize) {
        if from >= to {
            return;
        }
        let (fw, tw) = (from >> 6, (to - 1) >> 6);
        let low = u64::MAX << (from & 63);
        let high = u64::MAX >> (63 - ((to - 1) & 63));
        if fw == tw {
            self.0[fw] &= !(low & high);
            return;
        }
        self.0[fw] &= !low;
        self.0[fw + 1..tw].fill(0);
        self.0[tw] &= !high;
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
        if self.i < j {
            let span = &self.bytes[self.i..j];
            // Whole-slice counts vectorize; only the part after the last
            // line break adds to the column.
            let rest = match span.iter().rposition(|&b| b == b'\n') {
                Some(nl) => {
                    self.line += span[..=nl].iter().filter(|&&b| b == b'\n').count() as u32;
                    self.col = 0;
                    &span[nl + 1..]
                }
                None => span,
            };
            // Char starts count one UTF-16 unit; 4-byte chars count two.
            self.col += if rest.is_ascii() {
                rest.len() as u32
            } else {
                rest.iter().map(|&b| u32::from(b & 0xC0 != 0x80) + u32::from(b >= 0xF0)).sum::<u32>()
            };
            self.i = j;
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

/// Comments of a scan, as editor ranges (UTF-16 columns): runs of skipped
/// bytes that begin with one of `lang`'s comment openers (strings, also
/// skipped, begin with a quote). Sorted, disjoint. O(text).
pub(crate) fn comment_ranges(s: &Scanned, lang: &Lang) -> Vec<Range> {
    let bytes = s.text.as_bytes();
    let n = bytes.len();
    let opens = |i: usize| {
        let rest = &bytes[i..];
        lang.line_comments.iter().any(|p| rest.starts_with(p.as_bytes()))
            || lang.block_comment.is_some_and(|(o, _)| rest.starts_with(o.as_bytes()))
            || (i == 0 && rest.starts_with(b"#!"))
    };
    let mut out = Vec::new();
    let mut cursor = Cursor::at_line(s.text, 0, 0);
    // Jump from run to run of skipped bytes, a word of bits at a time;
    // positions are counted only at the ends of comment runs.
    let mut i = s.code.next(0, false, n);
    while i < n {
        let end = s.code.next(i, true, n);
        if opens(i) {
            let start = cursor.at(i);
            out.push(Range { start, end: cursor.at(end) });
        }
        i = s.code.next(end, false, n);
    }
    out
}

/// Classify every byte once; brackets and words both read this.
pub(crate) fn scan<'a>(text: &'a str, lang: &Lang, skip: Skip) -> Scanned<'a> {
    let mut code = Bits::ones(text.len());
    Lexer::default().advance(text, lang, skip, &mut code, 0, text.len());
    Scanned { text, code }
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
