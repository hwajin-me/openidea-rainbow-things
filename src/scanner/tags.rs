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
        // A tag ends within a few KB; bounding the search keeps text with
        // many stray `<` linear.
        let limit = (end + 4096).min(chars.len());
        while k < limit && chars[k] != '>' {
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

