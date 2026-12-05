//! Byte-level context checks for arrows and anonymous functions.

pub(super) fn ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// The last non-blank byte before `i` on the same line, if any.
pub(super) fn prev_nonblank(bytes: &[u8], i: usize) -> Option<usize> {
    let mut j = i;
    while j > 0 {
        j -= 1;
        match bytes[j] {
            b' ' | b'\t' => continue,
            b'\n' | b'\r' => return None,
            _ => return Some(j),
        }
    }
    None
}

pub(super) fn next_nonblank(bytes: &[u8], mut i: usize) -> Option<u8> {
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t') {
        i += 1;
    }
    bytes.get(i).copied()
}

/// PHP: `=>` of an arrow function (`fn(...) =>`, `fn($x): int =>`), not
/// an array key: an `fn` keyword earlier in the same statement on this line.
pub(super) fn php_arrow_fn(bytes: &[u8], eq: usize) -> bool {
    let start = bytes[..eq].iter().rposition(|&b| matches!(b, b'\n' | b';' | b'[' | b',')).map_or(0, |k| k + 1);
    let seg = &bytes[start..eq];
    seg.windows(2).enumerate().any(|(k, w)| {
        w == b"fn"
            && (k == 0 || !ident_byte(seg[k - 1]))
            && next_nonblank(seg, k + 2) == Some(b'(')
    })
}

/// A closure's opening `|`: after `(`, `,`, `=`, `{`, `;`, `:` or the words
/// `move` / `return` (Rust) and `do` (Ruby blocks).
pub(super) fn closure_start(bytes: &[u8], i: usize) -> bool {
    let Some(j) = prev_nonblank(bytes, i) else { return true };
    if matches!(bytes[j], b'(' | b',' | b'=' | b'{' | b';' | b':' | b'[') {
        return !(bytes[j] == b'=' && j > 0 && matches!(bytes[j - 1], b'=' | b'!' | b'<' | b'>'));
    }
    let end = j + 1;
    let mut k = end;
    while k > 0 && ident_byte(bytes[k - 1]) {
        k -= 1;
    }
    matches!(&bytes[k..end], b"move" | b"return" | b"do")
}
