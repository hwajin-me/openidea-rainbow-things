use super::*;

/// One occurrence of an identifier-like word.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WordOccurrence<'a> {
    /// Editor range using UTF-16 columns.
    pub(crate) range: Range,
    /// Borrowed spelling of the identifier.
    pub(crate) text: &'a str,
    /// Followed (after spaces) by `(` or `!`: a function or macro.
    pub(crate) call: bool,
    /// In a type position: after `:` / `->`, or followed by `<` / `::`.
    pub(crate) typed: bool,
    /// A parameter name inside a doc comment.
    pub(crate) doc: bool,
}

/// All identifier-like words in code: runs of letters, digits and `_` that
/// start with a letter or `_`.
#[cfg(test)]
pub(crate) fn scan_words_in<'a>(s: &Scanned<'a>) -> Vec<WordOccurrence<'a>> {
    scan_words_range(s, 0, s.text.len(), 0)
}
/// Words in bytes `from..to`; `from` starts line `line0`.
#[cfg(test)]
/// Words in bytes `from..to`; `from` starts line `line0`.
pub(crate) fn scan_words_range<'a>(s: &Scanned<'a>, from: usize, to: usize, line0: u32) -> Vec<WordOccurrence<'a>> {
    scan_words_and_docs(s, from, to, line0, false)
}

/// Byte classes for the word scan.
const OTHER: u8 = 0;
/// `a-z`, `A-Z`, `_`: may start a word.
const START: u8 = 1;
/// `0-9`: continues a word.
const DIGIT: u8 = 2;
const NEWLINE: u8 = 3;
/// `@`, `\`, `[` and a backtick: may start a doc-comment parameter.
const DOC: u8 = 4;
/// A byte of a non-ASCII char.
const WIDE: u8 = 5;

static CLASS: [u8; 256] = {
    let mut t = [OTHER; 256];
    let mut b = 0;
    while b < 256 {
        let c = b as u8;
        t[b] = if c >= 0x80 {
            WIDE
        } else if c.is_ascii_alphabetic() || c == b'_' {
            START
        } else if c.is_ascii_digit() {
            DIGIT
        } else if c == b'\n' {
            NEWLINE
        } else if matches!(c, b'@' | b'\\' | b'[' | b'`') {
            DOC
        } else {
            OTHER
        };
        b += 1;
    }
    t
};

/// First byte in `from..to` whose bit is clear, or `to`.
#[inline]
fn first_clear(bits: &Bits, from: usize, to: usize) -> usize {
    let mut i = from;
    while i < to {
        let w = !bits.0[i >> 6] >> (i & 63);
        if w != 0 {
            return (i + w.trailing_zeros() as usize).min(to);
        }
        i = (i | 63) + 1;
    }
    to
}

/// The one pass behind [`scan_words_range`] and [`words_with_docs`]: code
/// words and (with `docs`) doc-comment parameter names, in text order.
///
/// A word can only start where a run of word chars starts (inside a run the
/// char before is a word char), so each run is looked at once. The text is
/// read 64 bytes at a time as bit masks; only run starts, line breaks, doc
/// tags and non-ASCII bytes are visited one by one.
fn scan_words_and_docs<'a>(s: &Scanned<'a>, from: usize, to: usize, line0: u32, docs: bool) -> Vec<WordOccurrence<'a>> {
    let text = s.text;
    let bytes = text.as_bytes();
    let n = to.min(bytes.len());
    let mut w = WordScan {
        s,
        from,
        n,
        line: line0,
        line_start: from,
        ascii_line: true,
        out: Vec::with_capacity((n - from.min(n)) / 8),
        doc_resume: from,
        doc_line_start: from,
        pending: None,
        col_at: from,
        col_base: 0,
    };
    let mut i = from;
    'blocks: while i < n {
        let len = (n - i).min(64);
        let m = block_masks(&bytes[i..i + len]);
        // Each block starts after a non-word byte (runs are finished before
        // moving on), so a run starts at every word byte after a non-word one.
        let mut events = (m.word & !(m.word << 1)) | m.newline | m.wide | if docs { m.doc } else { 0 };
        while events != 0 {
            let k = events.trailing_zeros() as usize;
            events &= events - 1;
            let bit = 1u64 << k;
            let at = i + k;
            if m.newline & bit != 0 {
                w.newline(at);
            } else if m.doc & bit != 0 {
                w.doc_tag(at);
            } else if m.wide & bit != 0 {
                // A non-ASCII char after a non-word char.
                w.ascii_line = false;
                i = match char_at(text, at) {
                    Some(c) if is_word(c) => w.run(at, WIDE),
                    Some(c) => at + c.len_utf8(),
                    None => at + 1,
                };
                continue 'blocks;
            } else {
                let end = at + (!(m.word >> k)).trailing_zeros() as usize;
                if end < i + len && bytes[end] < 0x80 {
                    w.word(at, end, true, CLASS[bytes[at] as usize]);
                } else {
                    // The run goes on past this block or into a non-ASCII char.
                    i = w.run(at, CLASS[bytes[at] as usize]);
                    continue 'blocks;
                }
            }
        }
        i += len;
    }
    w.finish()
}

/// Bit `k` of each mask describes byte `k` of a block of up to 64 bytes.
struct BlockMasks {
    /// ASCII letters, digits and `_`.
    word: u64,
    newline: u64,
    /// `@`, `\`, `[` and a backtick.
    doc: u64,
    /// Bytes of non-ASCII chars.
    wide: u64,
}

#[inline]
fn block_masks(block: &[u8]) -> BlockMasks {
    const LOW: u64 = 0x0101_0101_0101_0101;
    const HIGH: u64 = 0x8080_8080_8080_8080;
    // Per-byte tests on ASCII bytes (high bit clear: no carries between
    // bytes); each leaves a byte's answer in its high bit.
    let eq = |v: u64, c: u8| {
        let t = v ^ (LOW * u64::from(c));
        !(((t & !HIGH) + !HIGH) | t) & HIGH
    };
    let ge = |v: u64, c: u8| (v + LOW * u64::from(0x80 - c)) & HIGH;
    let gt = |v: u64, c: u8| (v + LOW * u64::from(0x7F - c)) & HIGH;
    // The high bits of the 8 bytes, gathered into the low 8 bits.
    let gather = |f: u64| ((f >> 7).wrapping_mul(0x0102_0408_1020_4080) >> 56) & 0xFF;
    let mut padded = [0u8; 64];
    let block: &[u8] = if block.len() == 64 {
        block
    } else {
        padded[..block.len()].copy_from_slice(block);
        &padded
    };
    let mut m = BlockMasks { word: 0, newline: 0, doc: 0, wide: 0 };
    for (j, chunk) in block.as_chunks::<8>().0.iter().enumerate() {
        let x = u64::from_le_bytes(*chunk);
        let high = x & HIGH;
        let ascii = !high & HIGH;
        let v = x & !HIGH;
        let lower = v | (LOW * 0x20);
        let alpha = ge(lower, b'a') & !gt(lower, b'z');
        let digit = ge(v, b'0') & !gt(v, b'9');
        let word = (alpha | digit | eq(v, b'_')) & ascii;
        let newline = eq(v, b'\n') & ascii;
        let doc = (eq(v, b'@') | eq(v, b'\\') | eq(v, b'[') | eq(v, b'`')) & ascii;
        let shift = 8 * j;
        m.word |= gather(word) << shift;
        m.newline |= gather(newline) << shift;
        m.doc |= gather(doc) << shift;
        m.wide |= gather(high) << shift;
    }
    m
}

/// State of [`scan_words_and_docs`].
struct WordScan<'s, 'a> {
    s: &'s Scanned<'a>,
    from: usize,
    n: usize,
    // Line and column are tracked in this one pass: words never contain a
    // line break, so every `\n` is seen. On an ASCII-only line the column
    // is a byte difference; otherwise the line prefix is counted.
    line: u32,
    line_start: usize,
    ascii_line: bool,
    out: Vec<WordOccurrence<'a>>,
    // Doc parameters: the next byte a tag may start at (a found name is
    // skipped whole), the line start that scan has seen, and a found name
    // waiting for the code words before it.
    doc_resume: usize,
    doc_line_start: usize,
    pending: Option<(usize, WordOccurrence<'a>)>,
    // On a non-ASCII line: the byte the column was last counted up to and
    // that column, so each word counts on from the previous one. Counting
    // from the line start every time is quadratic on a long line (a
    // minified file with one non-ASCII char is megabytes of one line).
    col_at: usize,
    col_base: u32,
}

impl<'a> WordScan<'_, 'a> {
    fn newline(&mut self, at: usize) {
        self.line += 1;
        self.line_start = at + 1;
        self.ascii_line = true;
        if at >= self.doc_resume {
            self.doc_line_start = at + 1;
        }
    }

    /// A possible doc tag (`@`, `\`, `[`, backtick) at `at`.
    fn doc_tag(&mut self, at: usize) {
        let text = self.s.text;
        if at < self.doc_resume || self.s.code.get(at) || !is_comment_line(&text[self.doc_line_start..at]) {
            return;
        }
        let bytes = &text.as_bytes()[..self.n];
        let name = match bytes[at] {
            b'[' => kdoc_reference(bytes, at),
            b'`' => rust_argument_item(bytes, self.doc_line_start, at),
            _ => param_tag(bytes, at),
        };
        if let Some((start, end)) = name {
            if let Some((_, w)) = self.pending.take() {
                self.out.push(w);
            }
            let pos = doc_position(text, at, start, self.line, self.line_start, self.ascii_line);
            let w = WordOccurrence {
                range: Range { start: pos, end: Position::new(pos.line, pos.character + (end - start) as u32) },
                text: &text[start..end],
                call: false,
                typed: false,
                doc: true,
            };
            self.pending = Some((start, w));
            self.doc_resume = end;
        }
    }

    /// A run of word chars starting at `start` (first byte of class
    /// `class`), read byte by byte; returns where it ends.
    fn run(&mut self, start: usize, class: u8) -> usize {
        let text = self.s.text;
        let bytes = text.as_bytes();
        let mut i = start;
        let mut ascii_run = true;
        while i < self.n {
            match CLASS[bytes[i] as usize] {
                START | DIGIT => i += 1,
                WIDE => match char_at(text, i) {
                    Some(c) if is_word(c) => {
                        ascii_run = false;
                        i += c.len_utf8();
                    }
                    _ => break,
                },
                _ => break,
            }
        }
        self.word(start, i, ascii_run, class);
        i
    }

    /// The run `start..run_end`: a word when it starts with a letter in code.
    #[inline]
    fn word(&mut self, start: usize, run_end: usize, ascii_run: bool, class: u8) {
        let text = self.s.text;
        let bytes = text.as_bytes();
        let starts = match class {
            START => true,
            DIGIT => false,
            _ => char_at(text, start).is_some_and(char::is_alphabetic),
        };
        if !(starts && self.s.code.get(start) && (start != self.from || !word_before(text, start))) {
            if !ascii_run {
                self.ascii_line = false;
            }
            return;
        }
        // The word stops at the first byte that is not code.
        let end = if ascii_run { first_clear(&self.s.code, start, run_end) } else { code_word_end(self.s, start, run_end) };
        if end == self.n && char_at(text, end).is_some_and(is_word) {
            return;
        }
        let word = &text[start..end];
        let col = if self.ascii_line {
            (start - self.line_start) as u32
        } else {
            let (from, base) = if (self.line_start..=start).contains(&self.col_at) { (self.col_at, self.col_base) } else { (self.line_start, 0) };
            // Char starts count one UTF-16 unit; 4-byte chars count two.
            let col = base + bytes[from..start].iter().map(|&b| u32::from(b & 0xC0 != 0x80) + u32::from(b >= 0xF0)).sum::<u32>();
            (self.col_at, self.col_base) = (start, col);
            col
        };
        let width = if ascii_run { word.len() as u32 } else { word.encode_utf16().count() as u32 };
        if !ascii_run {
            self.ascii_line = false;
        }
        let st = Position::new(self.line, col);
        let call = is_call(bytes, start, end) || follows_function_keyword(bytes, start);
        let typed = is_type_position(bytes, start, end, word);
        if let Some((at, w)) = self.pending
            && at < start
        {
            self.out.push(w);
            self.pending = None;
        }
        self.out.push(WordOccurrence {
            range: Range { start: st, end: Position::new(st.line, st.character + width) },
            text: word,
            call,
            typed,
            doc: false,
        });
    }

    fn finish(mut self) -> Vec<WordOccurrence<'a>> {
        if let Some((_, w)) = self.pending {
            self.out.push(w);
        }
        self.out
    }
}

/// End of a code word in a run with non-ASCII chars: the first char whose
/// first byte is not code.
#[cold]
fn code_word_end(s: &Scanned, start: usize, run_end: usize) -> usize {
    let mut i = start;
    while i < run_end && s.code.get(i) {
        i += char_at(s.text, i).map_or(1, char::len_utf8);
    }
    i
}

/// Position of a doc parameter name at `start`, found from the tag at `at`
/// on the line starting at `line_start` (`ascii_line`: that line is ASCII
/// up to `at`). A Doxygen `@param[` may put the name on a later line.
#[cold]
fn doc_position(text: &str, at: usize, start: usize, line: u32, line_start: usize, ascii_line: bool) -> Position {
    let bytes = text.as_bytes();
    let (line, from) = match bytes[at..start].iter().rposition(|&b| b == b'\n') {
        Some(k) => (line + bytes[at..=at + k].iter().filter(|&&b| b == b'\n').count() as u32, at + k + 1),
        None => (line, line_start),
    };
    let col = if from == line_start && ascii_line && bytes[at..start].is_ascii() {
        (start - line_start) as u32
    } else {
        text[from..start].chars().map(|c| c.len_utf16() as u32).sum()
    };
    Position::new(line, col)
}

/// Parameter names in doc comments, so a parameter has its variable color in
/// the docs too:
/// - `@param name`, `@param {Type} name` (JSDoc), `@param Type $name` (PHPDoc),
///   `@param name [Type]` (YARD), `@property`, `@arg`;
/// - Doxygen `\\param name` and `@param[in] name` (C, C++);
/// - KDoc `[name]` (lowercase only: `[Type]` is a type);
/// - Rust argument lists: `` * `name` - ... ``.
///
/// Only bytes outside code on comment-looking lines are read (see
/// [`words_with_docs`], which finds them with the code words).
#[cfg(test)]
pub(crate) fn doc_params<'a>(s: &Scanned<'a>, from: usize, to: usize, line0: u32) -> Vec<WordOccurrence<'a>> {
    scan_words_and_docs(s, from, to, line0, true).into_iter().filter(|w| w.doc).collect()
}

/// Whether the text before a position on its line looks like a comment.
fn is_comment_line(before: &str) -> bool {
    let lead = before.trim_start();
    lead.starts_with('*') || lead.starts_with("//") || lead.starts_with('#') || lead.starts_with("/*")
}

/// End of the identifier starting at `start`, if one starts there.
fn identifier_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut end = start;
    while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
        end += 1;
    }
    (end > start && !bytes[start].is_ascii_digit()).then_some(end)
}

fn skip_spaces(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && bytes[at] == b' ' {
        at += 1;
    }
    at
}

/// KDoc `[name]` at `open` (a lowercase name only).
fn kdoc_reference(bytes: &[u8], open: usize) -> Option<(usize, usize)> {
    let end = identifier_end(bytes, open + 1)?;
    (bytes.get(end) == Some(&b']') && bytes[open + 1].is_ascii_lowercase()).then_some((open + 1, end))
}

/// Rust doc argument item `` * `name` `` with the backtick at `tick`.
fn rust_argument_item(bytes: &[u8], line_start: usize, tick: usize) -> Option<(usize, usize)> {
    let before = std::str::from_utf8(&bytes[line_start..tick]).ok()?.trim_start();
    let item = before.strip_prefix("///").or_else(|| before.strip_prefix("//!"))?.trim();
    if item != "*" && item != "-" {
        return None;
    }
    let end = identifier_end(bytes, tick + 1)?;
    (bytes.get(end) == Some(&b'`')).then_some((tick + 1, end))
}

/// The name after a `@param`-like tag at `at` (`@` or `\\`).
fn param_tag(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    let tag_end = identifier_end(bytes, at + 1)?;
    let tag = &bytes[at + 1..tag_end];
    if !matches!(tag, b"param" | b"property" | b"arg" | b"argument" | b"var" | b"prop" | b"tparam") {
        return None;
    }
    let mut k = tag_end;
    // Doxygen direction: `@param[in]`, `@param[in,out]`.
    if bytes.get(k) == Some(&b'[') {
        k += bytes[k..].iter().position(|&c| c == b']' || c == b'\n')? + 1;
    }
    // At most a type and then the name.
    for _ in 0..3 {
        k = skip_spaces(bytes, k);
        if bytes.get(k) == Some(&b'{') {
            k = skip_braced_type(bytes, k);
            continue;
        }
        // A type starting with `\\` or `?` (`\\App\\User`, `?int`).
        if matches!(bytes.get(k), Some(b'\\' | b'?')) {
            k = skip_type_to_dollar(bytes, k);
            continue;
        }
        if bytes.get(k) == Some(&b'$') {
            k += 1;
        }
        let end = identifier_end(bytes, k)?;
        if bytes[k - 1] != b'$' && php_type_before_variable(bytes, end) {
            k = skip_type_to_dollar(bytes, end);
            continue;
        }
        return Some((k, end));
    }
    None
}

/// Past a JSDoc `{Type}` that starts at `open`.
fn skip_braced_type(bytes: &[u8], open: usize) -> usize {
    let mut depth = 0i32;
    let mut k = open;
    while k < bytes.len() && bytes[k] != b'\n' {
        depth += i32::from(bytes[k] == b'{') - i32::from(bytes[k] == b'}');
        k += 1;
        if depth == 0 {
            break;
        }
    }
    k
}

/// A byte inside one PHPDoc type token: `int|null`, `array<int>`, `?Foo`, `\\App\\User`.
fn is_type_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_|<>[]?,\\".contains(&b)
}

/// PHPDoc `Type $name`: the word ending at `end` is a type when the rest of
/// that one type token is followed by spaces and `$name`.
fn php_type_before_variable(bytes: &[u8], end: usize) -> bool {
    let dollar = skip_type_to_dollar(bytes, end);
    bytes.get(dollar) == Some(&b'$') && identifier_end(bytes, dollar + 1).is_some()
}

/// From the end of a type's first word to where its `$name` would start:
/// the rest of the type token, then spaces.
fn skip_type_to_dollar(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && is_type_byte(bytes[at]) {
        at += 1;
    }
    skip_spaces(bytes, at)
}

/// First byte at or after `at` that is not a space.
fn next_nonspace(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && bytes[at] == b' ' {
        at += 1;
    }
    at
}

/// Start of the run of spaces ending at `at`.
fn prev_nonspace(bytes: &[u8], mut at: usize) -> usize {
    while at > 0 && bytes[at - 1] == b' ' {
        at -= 1;
    }
    at
}

/// A call `name(` or a macro `name!(` / `name![` / `name!{`; not `x!!`,
/// `x!.y` or `x != y`.
fn is_call(bytes: &[u8], _start: usize, end: usize) -> bool {
    let k = next_nonspace(bytes, end);
    match bytes.get(k) {
        Some(b'(') => true,
        Some(b'!') => matches!(bytes.get(next_nonspace(bytes, k + 1)), Some(b'(' | b'[' | b'{')),
        _ => false,
    }
}

/// The name right after `fun` / `fn` / `def` / `function` / `func`.
fn follows_function_keyword(bytes: &[u8], start: usize) -> bool {
    if start == 0 || bytes[start - 1] != b' ' {
        return false;
    }
    let e = prev_nonspace(bytes, start);
    // The longest keyword has 8 letters: stop one past that.
    let mut a = e;
    while a > 0 && e - a <= 8 && bytes[a - 1].is_ascii_alphabetic() {
        a -= 1;
    }
    e > a && matches!(&bytes[a..e], b"fun" | b"fn" | b"def" | b"function" | b"func")
}

/// Whether the word at `start..end` names a type: `name: Type` in a
/// declaration, `-> Type`, `Type<` (no space: `a < b` is a comparison) or
/// `Type::`.
fn is_type_position(bytes: &[u8], start: usize, end: usize, word: &str) -> bool {
    let first = bytes[start];
    let capitalized = if first < 0x80 { first.is_ascii_uppercase() } else { word.starts_with(|c: char| c.is_uppercase()) };
    let b = prev_nonspace(bytes, start);
    let before = |pat: &[u8]| b >= pat.len() && &bytes[b - pat.len()..b] == pat;
    let after_colon = b >= 1 && bytes[b - 1] == b':' && !before(b"::") && declaration_colon(bytes, b - 1, capitalized);
    // `-> T` is a return type, but `x -> x` (Kotlin/Java lambdas) is not:
    // lowercase return types are primitives, which are keywords anyway.
    let after_arrow = before(b"->") && capitalized;
    let generic = bytes.get(end) == Some(&b'<') && !matches!(bytes.get(end + 1), Some(b' ' | b'=' | b'<') | None);
    let path = bytes.get(end..end + 2) == Some(&b"::"[..]);
    after_colon || after_arrow || generic || path
}

/// Whether the `:` at `colon` starts a type annotation (`x: T`, `): T`)
/// rather than a ternary `a ? b : c`, a slice `d[x:y]` or a map `{k: v}`.
fn declaration_colon(bytes: &[u8], colon: usize, capitalized: bool) -> bool {
    let e = prev_nonspace(bytes, colon);
    if e > 0 && matches!(bytes[e - 1], b')' | b'?') {
        // `fn f(): T` return type; `x?: T` optional field.
        return bytes[e - 1] == b')' || e > 1 && bytes[e - 2].is_ascii_alphanumeric();
    }
    let mut a = e;
    while a > 0 && (bytes[a - 1].is_ascii_alphanumeric() || bytes[a - 1] == b'_') {
        a -= 1;
    }
    if a == e {
        return false;
    }
    let p = prev_nonspace(bytes, a);
    match p.checked_sub(1).map(|q| bytes[q]) {
        None | Some(b'\n') | Some(b'(') | Some(b',') => true,
        // `{ a: number }` is a type, `{ k: v }` a map: only types are capitalized.
        Some(b'{') => capitalized,
        Some(b'?') | Some(b'[') => false,
        _ => {
            let mut w = p;
            while w > 0 && bytes[w - 1].is_ascii_alphabetic() {
                w -= 1;
            }
            matches!(&bytes[w..p], b"let" | b"val" | b"var" | b"const" | b"mut" | b"pub" | b"static" | b"readonly" | b"private" | b"public" | b"protected")
                || p > 0 && matches!(bytes[p - 1], b' ' | b'\t') && bytes[..p].iter().rev().take_while(|&&c| c != b'\n').all(|&c| c == b' ' || c == b'\t')
        }
    }
}

/// Code words plus doc-comment parameter names, in text order.
pub(crate) fn words_with_docs<'a>(s: &Scanned<'a>, from: usize, to: usize, line0: u32, docs: bool) -> Vec<WordOccurrence<'a>> {
    scan_words_and_docs(s, from, to, line0, docs)
}

/// Words with C-like rules.
#[cfg(test)]
pub(crate) fn scan_words(text: &str) -> Vec<WordOccurrence<'_>> {
    scan_words_in(&scan(text, &Lang::C_LIKE, Skip::default()))
}

