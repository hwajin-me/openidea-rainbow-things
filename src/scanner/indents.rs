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
    for line in text.as_bytes().split(|&b| b == b'\n') {
        if line.first() == Some(&b'\t') {
            continue;
        }
        let n = line.iter().take_while(|&&b| b == b' ').count();
        // Blank (whitespace-only) lines say nothing about the indent.
        if line[n..].iter().all(|b| b.is_ascii_whitespace()) {
            continue;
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
    let mut out = Vec::new();
    if indent_width == 0 {
        return out;
    }
    for (line_no, line) in text.split('\n').enumerate() {
        let line_no = line_no as u32 + line0;
        // Leading spaces and tabs are ASCII, so bytes are columns here.
        let rest = line.trim_start_matches([' ', '\t']);
        if rest.is_empty() {
            continue;
        }
        let ws = &line.as_bytes()[..line.len() - rest.len()];
        // Blank (or whitespace-only) lines get no blocks.
        if rest.trim_end_matches('\r').is_empty() {
            continue;
        }
        if ignore.iter().any(|p| rest.starts_with(p.as_str())) {
            continue;
        }
        let mut level = 0usize;
        let mut run_start: Option<u32> = None;
        let mut run_len = 0u32;
        let push = |out: &mut Vec<IndentBlock>, s: u32, e: u32, level: usize, partial: bool| {
            out.push(IndentBlock {
                range: Range { start: Position::new(line_no, s), end: Position::new(line_no, e) },
                level,
                partial,
            });
        };
        if !ws.contains(&b'\t') {
            // Spaces only (the common case): whole levels by arithmetic.
            let n = ws.len() as u32;
            let full = n / indent_width;
            out.reserve(full as usize + 1);
            for l in 0..full {
                push(&mut out, l * indent_width, (l + 1) * indent_width, l as usize, false);
            }
            if !n.is_multiple_of(indent_width) {
                push(&mut out, full * indent_width, n, full as usize, true);
            }
            continue;
        }
        for (i, &c) in ws.iter().enumerate() {
            let i = i as u32;
            if c == b'\t' {
                if let Some(s) = run_start.take() {
                    push(&mut out, s, i, level, true);
                    level += 1;
                    run_len = 0;
                }
                push(&mut out, i, i + 1, level, false);
                level += 1;
            } else {
                run_start.get_or_insert(i);
                run_len += 1;
                if run_len == indent_width {
                    if let Some(start) = run_start.take() {
                        push(&mut out, start, i + 1, level, false);
                    }
                    level += 1;
                    run_len = 0;
                }
            }
        }
        if let Some(s) = run_start {
            push(&mut out, s, ws.len() as u32, level, true);
        }
    }
    out
}

