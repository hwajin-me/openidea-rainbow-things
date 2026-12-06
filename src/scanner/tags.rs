use super::*;

/// A tag name of HTML/XML-like markup with its nesting depth.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TagName {
    /// Editor range using UTF-16 columns.
    pub(crate) range: Range,
    /// Zero-based nesting depth.
    pub(crate) depth: usize,
}

/// A matched opening/closing HTML/XML/JSX tag pair (`<div ...>` … `</div>`).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TagPair {
    /// Full opening tag range (`<name ...>`).
    pub(crate) open: Range,
    /// Full closing tag range (`</name>`).
    pub(crate) close: Range,
    /// Zero-based nesting depth.
    pub(crate) depth: usize,
}

/// The innermost matched tag pair enclosing `(line, col)` (inclusive of its
/// opening and closing tags).
pub(crate) fn tag_scope_at(pairs: &[TagPair], line: u32, col: u32) -> Option<usize> {
    let at = Position::new(line, col);
    // Pairs are sorted by `open.start`; the innermost enclosing one is the
    // last pair starting at or before `at` whose `close.end` reaches `at`.
    let before = pairs.partition_point(|p| p.open.start <= at);
    let mut best: Option<usize> = None;
    for i in (0..before).rev() {
        let p = &pairs[i];
        if at <= p.close.end {
            best = Some(i);
            break;
        }
    }
    best
}

const VOID_TAGS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr", "!doctype",
];

/// Names of opening and closing tags (`<div`, `</div`), colored by depth
/// like Rainbow Brackets does for HTML/XML. Comments (`<!--`) are skipped.
#[cfg(test)]
pub(crate) fn scan_tags(text: &str) -> Vec<TagName> {
    scan_tags_and_pairs_from(text, 0).0
}

/// Single-pass tag scan returning both tag names (for rainbow tag coloring)
/// and matched `<tag ...> ... </tag>` pairs (for enclosing tag scope).
pub(crate) fn scan_tags_and_pairs_from(text: &str, line0: u32) -> (Vec<TagName>, Vec<TagPair>) {
    // Delimiters are ASCII, so bytes are walked directly; a cursor turns
    // byte offsets (visited in order) into UTF-16 positions.
    let bytes = text.as_bytes();
    let mut cur = Cursor::at_line(text, 0, line0);
    let name_char = |j: usize| -> Option<(char, usize)> {
        let b = *bytes.get(j)?;
        if b.is_ascii() {
            return Some((b as char, 1));
        }
        text.get(j..)?.chars().next().map(|c| (c, c.len_utf8()))
    };
    // Tags in text order: name range, full `<...>` range, name id, closing,
    // and whether an opening one can hold children (not self-closing or void).
    let mut tags: Vec<(Range, Range, u32, bool, bool)> = Vec::new();
    let mut ids: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    // Closing tags per name id.
    let mut closers: Vec<u32> = Vec::new();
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
        let gt = bytes[end..limit].iter().position(|&b| b == b'>');
        let k = gt.map_or(limit, |n| end + n);
        let self_closing = gt.is_some() && k > 0 && bytes.get(k - 1) == Some(&b'/');
        let lt_pos = cur.at(i);
        let name_range = Range { start: cur.at(start), end: cur.at(end) };
        let full_end = if gt.is_some() { cur.at(k + 1) } else { name_range.end };
        let full_range = Range { start: lt_pos, end: full_end };
        let holds = gt.is_some() && !closing && !self_closing && !VOID_TAGS.contains(&name.as_str());
        let next = ids.len() as u32;
        let id = *ids.entry(name).or_insert(next);
        if id == next {
            closers.push(0);
        }
        closers[id as usize] += u32::from(closing);
        tags.push((name_range, full_range, id, closing, holds));
        i = k;
    }
    // An opening tag nests what follows only while a closing tag is left
    // for it: `<li>` or `<p>` without an end tag, and what merely looks like
    // a tag (a generic `ref<number>(0)` in a Vue or TSX script), would
    // otherwise push every later tag one level deeper.
    let mut open = vec![0u32; closers.len()];
    let mut stack: Vec<(u32, Range)> = Vec::new();
    let mut out = Vec::with_capacity(tags.len());
    let mut pairs = Vec::new();
    for (range, full_range, id, closing, holds) in tags {
        let k = id as usize;
        if closing {
            closers[k] -= 1;
            let at = stack.iter().rposition(|(n, _)| *n == id);
            out.push(TagName { range, depth: at.unwrap_or(stack.len()) });
            if let Some(at) = at {
                let open_range = stack[at].1;
                pairs.push(TagPair { open: open_range, close: full_range, depth: at });
                for (n, _) in stack.drain(at..) {
                    open[n as usize] -= 1;
                }
            }
        } else {
            out.push(TagName { range, depth: stack.len() });
            if holds && open[k] < closers[k] {
                open[k] += 1;
                stack.push((id, full_range));
            }
        }
    }
    pairs.sort_unstable_by_key(|p| p.open.start);
    (out, pairs)
}

fn memchr_lt(b: &[u8]) -> Option<usize> {
    b.iter().position(|&c| c == b'<')
}

