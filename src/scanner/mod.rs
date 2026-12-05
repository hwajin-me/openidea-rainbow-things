//! Scanners that find what to rainbow: brackets, indent guides and identifiers.
//!
//! All positions are 0-based lines with UTF-16 columns, as the editor uses.

mod brackets;
mod indents;
mod words;
mod tags;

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
}

impl Lang {
    /// Default comment and quote rules for C-like source.
    pub(crate) const C_LIKE: Lang = Lang {
        line_comments: &["//"],
        block_comment: Some(("/*", "*/")),
        single_quote_strings: true,
        backtick_strings: true,
        multiline_strings: false,
    };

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
                ..Self::C_LIKE
            },
            "py" | "pyi" | "pyw" | "sh" | "bash" | "zsh" | "fish" | "rb" | "rake" | "gemspec" | "yaml" | "yml" | "toml" | "r"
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

    /// Test whether a byte offset is code.
    #[inline]
    pub(crate) fn get(&self, i: usize) -> bool {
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
pub(crate) fn scan<'a>(text: &'a str, lang: &Lang, skip: Skip) -> Scanned<'a> {
    let mut code = Bits::ones(text.len());
    lex_range(text, lang, skip, &mut code, 0, text.len());
    Scanned { text, code }
}

/// Marks comments and strings starting in bytes `from..to` (`from` must be
/// outside any comment or string). Returns where lexing stopped: `to`, or
/// further when a comment or string runs past it. Resuming from there gives
/// the same result as one pass, so huge files are lexed in pieces.
pub(crate) fn lex_range(text: &str, lang: &Lang, skip: Skip, code: &mut Bits, from: usize, to: usize) -> usize {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mark = |code: &mut Bits, from: usize, to: usize, on: bool| {
        if on {
            code.clear(from, to.min(n));
        }
    };
    let mut starters = [false; 256];
    for b in *b"\"'`" {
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
        if let Some((open, close)) = lang.block_comment
            && starts_at(bytes, i, open) {
            let mut j = i + open.len();
            while j < n && !starts_at(bytes, j, close) {
                j += 1;
            }
            let end = (j + close.len()).min(n);
            mark(code, i, end, skip.comments);
            i = end;
            continue;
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
