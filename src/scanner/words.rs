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

/// Parameter names in doc comments: `@param name`, `@param {Type} name`,
/// `@param Type $name` (PHPDoc), `@property`, `@arg`, and KDoc `[name]`, so a
/// parameter has its variable color in the docs too. Only bytes outside code
/// on comment-looking lines are read.
pub(crate) fn doc_params<'a>(s: &Scanned<'a>, from: usize, to: usize, line0: u32) -> Vec<WordOccurrence<'a>> {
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
            if let Some(e) = ident(i + 1)
                && bytes.get(e) == Some(&b']') && bytes[i + 1].is_ascii_lowercase() {
                name = Some((i + 1, e));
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

