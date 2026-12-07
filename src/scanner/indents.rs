use super::*;

/// A block of leading whitespace forming one indent level of one line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct IndentBlock {
    /// Editor range using UTF-16 columns.
    pub(crate) range: Range,
    /// Zero-based indentation level.
    pub(crate) level: usize,
    /// The block is a partial run of spaces (not a full indent level).
    pub(crate) partial: bool,
}

/// One block per indent level of every line's leading whitespace: each tab is
/// one level, and every `indent_width` spaces form one level. Partial trailing
/// space runs become one block of their own, flagged `partial`. Blank lines
/// get no blocks.
/// The file's own indent unit: the most common step between the space
/// indents of consecutive lines (2 for `  a\n    b`), or `None` without one.
pub(crate) fn detect_indent(text: &str) -> Option<u32> {
    let mut counts = [0usize; 17];
    let mut prev = 0usize;
    // The first lines decide: a file does not change its unit halfway.
    for line in text.as_bytes().split(|&b| b == b'\n').take(10_000) {
        if line.first() == Some(&b'\t') {
            continue;
        }
        let n = line.iter().take_while(|&&b| b == b' ').count();
        // Blank (whitespace-only) lines say nothing about the indent; only
        // a line whose first non-space byte is whitespace needs the full check.
        match line.get(n) {
            None => continue,
            Some(b) if b.is_ascii_whitespace() && line[n..].iter().all(|b| b.is_ascii_whitespace()) => continue,
            _ => {}
        }
        if n > prev && n - prev <= 16 {
            counts[n - prev] += 1;
        }
        prev = n;
    }
    let (best, hits) = counts.iter().enumerate().skip(1).max_by_key(|(i, c)| (**c, usize::MAX - *i))?;
    (*hits > 0).then_some(best as u32)
}

#[cfg(test)]
/// Scan indent blocks from the first line with no ignored prefixes.
pub(crate) fn scan_indents(text: &str, indent_width: u32) -> Vec<IndentBlock> {
    scan_indents_from(text, indent_width, 0, &[])
}

/// Indent blocks of `text`, whose first line is line `line0` of the file.
/// Lines whose text starts with one of `ignore` (after the indent) get no
/// blocks, like Indent Rainbow's "ignore lines starting with" (` * ` lines
/// of doc comments are aligned by one space and would show as errors).
pub(crate) fn scan_indents_from(text: &str, indent_width: u32, line0: u32, ignore: &[String]) -> Vec<IndentBlock> {
    if indent_width == 0 || text.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(text.len() / 24);
    for (line_no, line) in text.split('\n').enumerate() {
        let bytes = line.as_bytes();
        // Single pass over leading spaces/tabs, tracking whether any tab appears.
        let mut ws_len = 0usize;
        let mut has_tab = false;
        while ws_len < bytes.len() {
            match bytes[ws_len] {
                b' ' => ws_len += 1,
                b'\t' => {
                    has_tab = true;
                    ws_len += 1;
                }
                _ => break,
            }
        }
        if ws_len == 0 || ws_len == bytes.len() {
            continue;
        }
        let rest_bytes = &bytes[ws_len..];
        if rest_bytes.len() == 1 && rest_bytes[0] == b'\r' {
            continue;
        }
        if !ignore.is_empty() {
            let rest = &line[ws_len..];
            if ignore.iter().any(|p| rest.starts_with(p.as_str())) {
                continue;
            }
        }
        let line_no = line_no as u32 + line0;
        if !has_tab {
            // Spaces only (the common case): whole levels by arithmetic.
            let n = ws_len as u32;
            let full = n / indent_width;
            for l in 0..full {
                out.push(IndentBlock {
                    range: Range { start: Position::new(line_no, l * indent_width), end: Position::new(line_no, (l + 1) * indent_width) },
                    level: l as usize,
                    partial: false,
                });
            }
            let rem = n - full * indent_width;
            if rem != 0 {
                out.push(IndentBlock {
                    range: Range { start: Position::new(line_no, full * indent_width), end: Position::new(line_no, n) },
                    level: full as usize,
                    partial: true,
                });
            }
            continue;
        }
        let mut level = 0usize;
        let mut run_start: Option<u32> = None;
        let mut run_len = 0u32;
        for (i, &c) in bytes[..ws_len].iter().enumerate() {
            let i = i as u32;
            if c == b'\t' {
                if let Some(s) = run_start.take() {
                    out.push(IndentBlock {
                        range: Range { start: Position::new(line_no, s), end: Position::new(line_no, i) },
                        level,
                        partial: true,
                    });
                    level += 1;
                    run_len = 0;
                }
                out.push(IndentBlock {
                    range: Range { start: Position::new(line_no, i), end: Position::new(line_no, i + 1) },
                    level,
                    partial: false,
                });
                level += 1;
            } else {
                run_start.get_or_insert(i);
                run_len += 1;
                if run_len == indent_width {
                    if let Some(start) = run_start.take() {
                        out.push(IndentBlock {
                            range: Range { start: Position::new(line_no, start), end: Position::new(line_no, i + 1) },
                            level,
                            partial: false,
                        });
                    }
                    level += 1;
                    run_len = 0;
                }
            }
        }
        if let Some(s) = run_start {
            out.push(IndentBlock {
                range: Range { start: Position::new(line_no, s), end: Position::new(line_no, ws_len as u32) },
                level,
                partial: true,
            });
        }
    }
    out
}

