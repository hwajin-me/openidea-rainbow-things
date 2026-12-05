use super::*;

/// One occurrence of an identifier-like word.
#[derive(Debug, Clone, PartialEq)]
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
pub(crate) fn scan_words_range<'a>(s: &Scanned<'a>, from: usize, to: usize, line0: u32) -> Vec<WordOccurrence<'a>> {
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
        // `name!` is a macro, but `name !== x` / `name != x` is a comparison.
        let mut call = next == Some(b'(') || (next == Some(b'!') && bytes.get(k + 1) != Some(&b'='));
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
            // `-> T` is a return type, but `x -> x` (Kotlin/Java lambdas) is not:
            // lowercase return types are primitives, which are keywords anyway.
            || (p2(b"->") && word.starts_with(|c: char| c.is_uppercase()))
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

/// Parameter names in doc comments, so a parameter has its variable color in
/// the docs too:
/// - `@param name`, `@param {Type} name` (JSDoc), `@param Type $name` (PHPDoc),
///   `@param name [Type]` (YARD), `@property`, `@arg`;
/// - Doxygen `\\param name` and `@param[in] name` (C, C++);
/// - KDoc `[name]` (lowercase only: `[Type]` is a type);
/// - Rust argument lists: `` * `name` - ... ``.
///
/// Only bytes outside code on comment-looking lines are read.
pub(crate) fn doc_params<'a>(s: &Scanned<'a>, from: usize, to: usize, line0: u32) -> Vec<WordOccurrence<'a>> {
    let text = s.text;
    let bytes = &text.as_bytes()[..to.min(text.len())];
    let mut out = Vec::new();
    let mut cursor = Cursor::at_line(text, from, line0);
    let mut line_start = from;
    let mut i = from;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\n' {
            line_start = i + 1;
            i += 1;
            continue;
        }
        let candidate = matches!(b, b'@' | b'\\' | b'[' | b'`') && !s.code.get(i);
        let name = if candidate && is_comment_line(&text[line_start..i]) {
            match b {
                b'[' => kdoc_reference(bytes, i),
                b'`' => rust_argument_item(bytes, line_start, i),
                _ => param_tag(bytes, i),
            }
        } else {
            None
        };
        match name {
            Some((start, end)) => {
                let pos = cursor.at(start);
                out.push(WordOccurrence {
                    range: Range { start: pos, end: Position::new(pos.line, pos.character + (end - start) as u32) },
                    text: &text[start..end],
                    call: false,
                    typed: false,
                    doc: true,
                });
                i = end;
            }
            None => i += 1,
        }
    }
    out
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

fn is_type_byte(b: u8) -> bool {
    b == b' ' || b.is_ascii_alphanumeric() || b"_|<>[]?,\\".contains(&b)
}

/// PHPDoc `Type $name`: the word ending at `end` is a type when a `$` follows.
fn php_type_before_variable(bytes: &[u8], end: usize) -> bool {
    bytes.get(skip_type_to_dollar(bytes, end)) == Some(&b'$')
}

fn skip_type_to_dollar(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && is_type_byte(bytes[at]) {
        at += 1;
    }
    at
}

/// Code words plus doc-comment parameter names, in text order.
pub(crate) fn words_with_docs<'a>(s: &Scanned<'a>, from: usize, to: usize, line0: u32, docs: bool) -> Vec<WordOccurrence<'a>> {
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
pub(crate) fn scan_words(text: &str) -> Vec<WordOccurrence<'_>> {
    scan_words_in(&scan(text, &Lang::C_LIKE, Skip::default()))
}

