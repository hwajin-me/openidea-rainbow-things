//! Byte-bounded lexical classification, including tokens spanning calls.
use super::*;

#[derive(Default)]
enum Mode {
    #[default]
    Code,
    Line,
    Block(&'static str),
    Quote { delimiter: u8, multiline: bool, escaped: bool },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_byte_boundary_preserves_lexical_state() {
        for path in ["a.rs", "a.ts", "a.lua", "a.py"] {
            let lang = Lang::for_path(path);
            let text = "{ /* a */ \"x\\\"é\n{}\" // []\n'ß' 'a `x\\`[]` --[[{}]] #()\n}";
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

/// Continuation state; no source slices or token-sized allocations are retained.
#[derive(Default)]
pub(crate) struct Lexer {
    mode: Mode,
    /// Remaining delimiter bytes, possibly crossing the byte limit.
    tail: usize,
    tail_skip: bool,
}

impl Lexer {
    /// Classify exactly `from..to`, carrying comments, escapes and delimiters.
    pub(crate) fn advance(&mut self, text: &str, lang: &Lang, skip: Skip, code: &mut Bits, from: usize, to: usize) {
        let bytes = text.as_bytes();
        let mut starters = [false; 256];
        for b in *b"\"'`" { starters[b as usize] = true; }
        for token in lang.line_comments.iter().chain(lang.block_comment.iter().map(|(open, _)| open)) {
            if let Some(&b) = token.as_bytes().first() { starters[b as usize] = true; }
        }
        let mut i = from;
        while i < to.min(bytes.len()) {
            if self.tail > 0 {
                let end = (i + self.tail).min(to);
                if self.tail_skip { code.clear(i, end); }
                self.tail -= end - i;
                i = end;
                continue;
            }
            if matches!(self.mode, Mode::Code) {
                while i < to.min(bytes.len()) && !starters[bytes[i] as usize] { i += 1; }
                if i == to.min(bytes.len()) { break; }
            }
            let ch = bytes[i];
            let hidden = match &mut self.mode {
                Mode::Line if ch == b'\n' => { self.mode = Mode::Code; continue; }
                Mode::Line => skip.comments,
                Mode::Block(close) => {
                    if starts_at(bytes, i, close) {
                        self.tail = close.len();
                        self.tail_skip = skip.comments;
                        self.mode = Mode::Code;
                        continue;
                    }
                    skip.comments
                }
                Mode::Quote { delimiter, multiline, escaped } => {
                    if *escaped { *escaped = false; }
                    else if ch == b'\\' { *escaped = true; }
                    else if ch == *delimiter { self.mode = Mode::Code; }
                    else if ch == b'\n' && !*multiline { self.mode = Mode::Code; continue; }
                    skip.strings
                }
                Mode::Code => {
                    if let Some((open, close)) = lang.block_comment.filter(|(open, _)| starts_at(bytes, i, open)) {
                        self.mode = Mode::Block(close);
                        self.tail = open.len();
                        self.tail_skip = skip.comments;
                        continue;
                    }
                    if let Some(open) = lang.line_comments.iter().find(|open| starts_at(bytes, i, open)) {
                        self.mode = Mode::Line;
                        self.tail = open.len();
                        self.tail_skip = skip.comments;
                        continue;
                    }
                    let quote = match ch {
                        b'"' => true,
                        b'`' => lang.backtick_strings,
                        b'\'' if lang.single_quote_strings => true,
                        b'\'' => {
                            let mut chars = text[i + 1..].chars();
                            matches!((chars.next(), chars.next()), (Some('\\'), _) | (Some(_), Some('\'')))
                        }
                        _ => false,
                    };
                    if quote {
                        self.mode = Mode::Quote { delimiter: ch, multiline: ch == b'`' || (ch == b'"' && lang.multiline_strings), escaped: false };
                    }
                    quote && skip.strings
                }
            };
            if hidden { code.clear(i, i + 1); }
            i += 1;
        }
    }
}
