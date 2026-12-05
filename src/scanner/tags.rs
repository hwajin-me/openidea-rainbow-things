use super::*;

/// A tag name of HTML/XML-like markup with its nesting depth.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TagName {
    /// Editor range using UTF-16 columns.
    pub(crate) range: Range,
    /// Zero-based nesting depth.
    pub(crate) depth: usize,
}

const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr", "!doctype",
];

/// Names of opening and closing tags (`<div`, `</div`), colored by depth
/// like Rainbow Brackets does for HTML/XML. Comments (`<!--`) are skipped.
pub(crate) fn scan_tags(text: &str) -> Vec<TagName> {
    // Delimiters are ASCII, so bytes are walked directly; a cursor turns
    // byte offsets (visited in order) into UTF-16 positions.
    let bytes = text.as_bytes();
    let mut cur = Cursor::at_line(text, 0, 0);
    let name_char = |j: usize| -> Option<(char, usize)> {
        let b = *bytes.get(j)?;
        if b.is_ascii() {
            return Some((b as char, 1));
        }
        text.get(j..)?.chars().next().map(|c| (c, c.len_utf8()))
    };
    let mut out = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let Some(n) = memchr_lt(&bytes[i..]) else { break };
        i += n;
        if bytes[i + 1..].starts_with(b"!--") {
            i = text[i + 4..].find("-->").map_or(bytes.len(), |e| i + 4 + e + 3);
            continue;
        }
        let closing = bytes.get(i + 1) == Some(&b'/');
        let start = i + 1 + closing as usize;
        let mut end = start;
        while let Some((c, w)) = name_char(end) {
            if !(c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.' | '!')) {
                break;
            }
            end += w;
        }
        if end == start || !name_char(start).is_some_and(|(c, _)| c.is_alphabetic() || c == '!') {
            i += 1;
            continue;
        }
        let name = text[start..end].to_ascii_lowercase();
        // A tag ends within a few KB; bounding the search keeps text with
        // many stray `<` linear.
        let limit = (end + 4096).min(bytes.len());
        let k = bytes[end..limit].iter().position(|&b| b == b'>').map_or(limit, |n| end + n);
        let self_closing = k > 0 && bytes.get(k - 1) == Some(&b'/');
        let range = Range { start: cur.at(start), end: cur.at(end) };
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

fn memchr_lt(b: &[u8]) -> Option<usize> {
    b.iter().position(|&c| c == b'<')
}

