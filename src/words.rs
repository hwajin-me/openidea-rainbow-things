//! Identifier filtering, neighbor graph coloring and arrow colors.

use std::{collections::HashMap, rc::Rc};
use openidea_plugin::Range;

use crate::{palette, scanner, settings::Settings};
use crate::palette::color_for_depth;

/// Colors for identifier occurrences after the variable filters.
pub(crate) fn color_words(
    settings: &Settings,
    path: &str,
    all: &[scanner::WordOccurrence],
    tag_starts: &std::collections::HashSet<(u32, u32), FastHash>,
) -> Vec<(Range, Rc<String>)> {
    let ext = crate::settings::file_ext(path);
    // Name-only filters are decided once per distinct name.
    let mut table = NameTable::new();
    let mut ids: Vec<Option<u32>> = Vec::new();
    let mut names: Vec<&str> = Vec::new();
    let mut occ: Vec<(Range, u32)> = Vec::with_capacity(all.len());
    for w in all {
        if (settings.var_skip_calls && w.call)
            || (settings.var_skip_types && w.typed)
            || (!tag_starts.is_empty() && tag_starts.contains(&(w.range.start.line, w.range.start.character)))
        {
            continue;
        }
        let (slot, new) = table.intern(w.text);
        if new {
            let t = w.text;
            let skip = t.chars().count() < settings.var_min_len
                || (settings.var_skip_keywords && is_keyword(t, &ext))
                || (settings.var_skip_capitalized && t.starts_with(|c: char| c.is_uppercase()))
                || t.chars().all(|c| c == '_');
            ids.push((!skip).then(|| {
                names.push(t);
                names.len() as u32 - 1
            }));
        }
        if let Some(id) = ids[slot as usize] {
            occ.push((w.range, id));
        }
    }
    // The candidate colors: the palette, or in `distinct` mode a fixed set
    // of golden-angle hues.
    let salt = palette::hash(path) as usize % 7;
    let candidates: Vec<String> = if settings.var_distinct {
        (0..settings.var_colors.max(2)).map(|i| palette::distinct(i + salt, 0.55, 0.74)).collect()
    } else {
        let n = settings.var_colors.min(settings.var_palette.len()).max(1);
        settings.var_palette[..n].to_vec()
    };
    // Keep away from the theme's keyword / function / string / number hues,
    // so a variable never looks like one of them (gray avoid colors ignored).
    let avoid: Vec<f32> = settings.var_avoid.iter().filter(|c| palette::saturation(c) > 0.15).map(|c| palette::hue(c)).collect();
    let clear = |c: &String| avoid.iter().all(|h| { let d = (palette::hue(c) - h).abs() % 360.0; d.min(360.0 - d) >= settings.var_avoid_hue });
    let candidates: Vec<String> = if settings.var_avoid_hue > 0.0 && !avoid.is_empty() {
        let kept: Vec<String> = if settings.var_distinct {
            // Draw more golden-angle hues until enough clear ones exist.
            (0..settings.var_colors.max(2) * 6).map(|i| palette::distinct(i + salt, 0.55, 0.74)).filter(clear).take(settings.var_colors.max(2)).collect()
        } else {
            candidates.iter().filter(|c| clear(c)).cloned().collect()
        };
        if kept.len() >= 2 { kept } else { candidates }
    } else {
        candidates
    };
    let k = candidates.len();
    let preferred = |id: usize| -> usize {
        if settings.var_distinct { id % k } else { (palette::hash(names[id]) % k as u64) as usize }
    };
    let mut choice: Vec<usize> = (0..names.len()).map(preferred).collect();
    if settings.var_neighbor_lines > 0 && k > 1 {
        let neighbors = neighbor_graph(&occ, names.len(), settings.var_neighbor_lines - 1);
        let hues: Vec<f32> = candidates.iter().map(|c| palette::hue(c)).collect();
        color_graph(&neighbors, &hues, &mut choice);
    }
    let colors: Vec<Rc<String>> = candidates.into_iter().map(Rc::new).collect();
    occ.into_iter().map(|(r, id)| (r, colors[choice[id as usize]].clone())).collect()
}

/// Most names one name can be a neighbor of at once (the newest ones win).
const MAX_RECENT_NAMES: usize = 48;

/// For each name id, the ids used within `span` lines of it (both ways,
/// sorted, no duplicates). `occ` is in text order.
fn neighbor_graph(occ: &[(Range, u32)], names: usize, span: u32) -> Vec<Vec<u32>> {
    let mut neighbors: Vec<Vec<u32>> = vec![Vec::new(); names];
    let mut limits: Vec<u32> = vec![64; names];
    // Pairs already recorded, as a bit matrix while it stays small (4,096
    // names: 2 MiB); past that, lists are compacted as they grow.
    let mut seen: Option<Vec<u64>> = (names <= 4096).then(|| vec![0u64; (names * names).div_ceil(64)]);
    // Names seen recently, oldest first, with the line they were last seen
    // on. An entry is stale once `last_line` says the name moved on.
    let mut recent: std::collections::VecDeque<(u32, u32)> = std::collections::VecDeque::new();
    let mut last_line: Vec<Option<u32>> = vec![None; names];
    let mut live = 0usize;
    for &(range, id) in occ {
        let line = range.start.line;
        let is_live = |&(l, o): &(u32, u32), last: &[Option<u32>]| last[o as usize] == Some(l);
        while let Some(front) = recent.front().copied() {
            let stale = !is_live(&front, &last_line);
            if !(stale || front.0 + span < line || live > MAX_RECENT_NAMES) {
                break;
            }
            recent.pop_front();
            if !stale {
                live -= 1;
                last_line[front.1 as usize] = None;
            }
        }
        // Already queued on this line: every pair with the names queued
        // now was recorded when the later of the two was queued.
        if last_line[id as usize] == Some(line) {
            continue;
        }
        for &(l, other) in &recent {
            if other != id && last_line[other as usize] == Some(l) {
                if let Some(seen) = seen.as_mut() {
                    // Each pair once: no list grows past its distinct names.
                    let (a, b) = (id as usize, other as usize);
                    let bit = a.min(b) * names + a.max(b);
                    if seen[bit >> 6] >> (bit & 63) & 1 == 1 {
                        continue;
                    }
                    seen[bit >> 6] |= 1 << (bit & 63);
                }
                push_neighbor(&mut neighbors[id as usize], &mut limits[id as usize], other);
                push_neighbor(&mut neighbors[other as usize], &mut limits[other as usize], id);
            }
        }
        // Seen again: its old entry goes stale and a fresh one is queued.
        if last_line[id as usize].is_none() {
            live += 1;
        }
        last_line[id as usize] = Some(line);
        recent.push_back((line, id));
    }
    for list in &mut neighbors {
        list.sort_unstable();
        list.dedup();
    }
    neighbors
}

/// Add a neighbor. Duplicates are compacted once the list reaches `limit`,
/// which then doubles past what is left: two names seen together a million
/// times stay one entry, and a list of many distinct names is not sorted
/// again on every few pushes.
fn push_neighbor(list: &mut Vec<u32>, limit: &mut u32, other: u32) {
    if list.last() == Some(&other) {
        return;
    }
    list.push(other);
    if list.len() as u32 >= *limit {
        list.sort_unstable();
        list.dedup();
        *limit = (list.len() as u32 * 2).max(64);
    }
}

/// Distinct names in order of first use, keyed by their bytes: a name of up
/// to 16 bytes is held whole in two words, so a lookup is a few loads and
/// compares (no hashing through `Hasher`, no `memcmp`).
struct NameTable<'a> {
    slots: Vec<NameSlot>,
    /// Names by id, for keys longer than 16 bytes.
    names: Vec<&'a str>,
}

#[derive(Clone, Copy)]
struct NameSlot {
    a: u64,
    b: u64,
    len: u32,
    /// `u32::MAX` when empty.
    id: u32,
}

const EMPTY_SLOT: NameSlot = NameSlot { a: 0, b: 0, len: 0, id: u32::MAX };

/// Two words that identify a name of up to 16 bytes (overlapping loads of
/// its first and last bytes), and its hash. Longer names add a middle word
/// to the hash and compare in full.
#[inline]
fn name_key(s: &[u8]) -> (u64, u64, u64) {
    let n = s.len();
    let word8 = |at: usize| u64::from_le_bytes(s[at..at + 8].try_into().unwrap());
    let word4 = |at: usize| u64::from(u32::from_le_bytes(s[at..at + 4].try_into().unwrap()));
    let (a, b, mid) = if n >= 8 {
        (word8(0), word8(n - 8), if n > 16 { word8(n / 2 - 4) } else { 0 })
    } else if n >= 4 {
        (word4(0), word4(n - 4), 0)
    } else {
        (s.iter().rev().fold(0u64, |k, &c| k << 8 | u64::from(c)), 0, 0)
    };
    let h = (a ^ b.rotate_left(23) ^ mid.rotate_left(41) ^ (n as u64)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (a, b, h ^ (h >> 29))
}

impl<'a> NameTable<'a> {
    fn new() -> Self {
        NameTable { slots: vec![EMPTY_SLOT; 1024], names: Vec::new() }
    }

    /// The id of `name` (ids count up from 0 in order of first use), and
    /// whether it was new.
    #[inline]
    fn intern(&mut self, name: &'a str) -> (u32, bool) {
        let bytes = name.as_bytes();
        let (a, b, h) = name_key(bytes);
        let len = bytes.len() as u32;
        let mask = self.slots.len() - 1;
        let mut k = h as usize & mask;
        loop {
            let slot = self.slots[k];
            if slot.id == u32::MAX {
                break;
            }
            if slot.a == a && slot.b == b && slot.len == len && (len <= 16 || self.names[slot.id as usize] == name) {
                return (slot.id, false);
            }
            k = (k + 1) & mask;
        }
        let id = self.names.len() as u32;
        self.names.push(name);
        self.slots[k] = NameSlot { a, b, len, id };
        if self.names.len() * 2 > self.slots.len() {
            self.grow();
        }
        (id, true)
    }

    #[cold]
    fn grow(&mut self) {
        let mut slots = vec![EMPTY_SLOT; self.slots.len() * 2];
        let mask = slots.len() - 1;
        for (id, &name) in self.names.iter().enumerate() {
            let (a, b, h) = name_key(name.as_bytes());
            let mut k = h as usize & mask;
            while slots[k].id != u32::MAX {
                k = (k + 1) & mask;
            }
            slots[k] = NameSlot { a, b, len: name.len() as u32, id: id as u32 };
        }
        self.slots = slots;
    }
}

/// FxHash: names are short and not attacker-chosen, so SipHash's DoS
/// protection only costs time here.
#[derive(Default, Clone, Copy)]
pub(crate) struct FxHasher(u64);

impl std::hash::Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rest) = bytes.as_chunks::<8>();
        for c in chunks {
            self.add(u64::from_le_bytes(*c));
        }
        for &b in rest {
            self.add(u64::from(b));
        }
    }
    fn write_u8(&mut self, b: u8) {
        self.add(u64::from(b));
    }
    fn write_u32(&mut self, n: u32) {
        self.add(u64::from(n));
    }
    fn write_usize(&mut self, n: usize) {
        self.add(n as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

impl FxHasher {
    #[inline]
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

pub(crate) type FastHash = std::hash::BuildHasherDefault<FxHasher>;

/// Distance in degrees between two hues on the color wheel.
fn hue_distance(a: f32, b: f32) -> f32 {
    let d = (a - b).abs() % 360.0;
    d.min(360.0 - d)
}

/// Map coloring: each name, in order of first appearance, keeps its
/// preferred color unless an already colored neighbor has it. Among the free
/// colors it takes the one farthest in hue from its neighbors' colors (hues
/// 20 degrees apart look alike); near-ties keep the earlier, preferred one.
fn color_graph(neighbors: &[Vec<u32>], hues: &[f32], choice: &mut [usize]) {
    let k = hues.len();
    let mut done = vec![false; choice.len()];
    let mut used = vec![false; k];
    for id in 0..choice.len() {
        used.iter_mut().for_each(|u| *u = false);
        for &n in &neighbors[id] {
            if done[n as usize] {
                used[choice[n as usize]] = true;
            }
        }
        let preferred = choice[id];
        let free_in_order = (0..k).map(|d| (preferred + d) % k).filter(|&c| !used[c]);
        if used.iter().any(|&u| u) {
            let gap = |c: usize| (0..k).filter(|&u| used[u]).map(|u| hue_distance(hues[c], hues[u])).fold(360.0f32, f32::min);
            let mut best: Option<(usize, f32)> = None;
            for c in free_in_order {
                let g = gap(c);
                if best.is_none_or(|(_, bg)| g >= bg + 1.0) {
                    best = Some((c, g));
                }
            }
            if let Some((c, _)) = best {
                choice[id] = c;
            }
        }
        done[id] = true;
    }
}

/// `=>` / `->` tokens colored like a bracket at their nesting depth.
pub(crate) fn arrow_words(settings: &Settings, arrows: &[(Range, usize)]) -> Vec<(Range, Rc<String>)> {
    let mut colors = HashMap::new();
    arrows
        .iter()
        .filter(|(_, d)| !(settings.skip_first_level && *d == 0))
        .map(|(r, d)| {
            let color = color_for_depth(&settings.bracket_palette, settings.colors, *d);
            (*r, colors.entry(color).or_insert_with(|| Rc::new(color.to_owned())).clone())
        })
        .collect()
}

/// Keywords and primitive type names shared by mainstream languages; never
/// colored as variables. Words that are keywords in one language but common
/// names in others (`data`, `type`, `match`, ...) are in [`language_keywords`].
const KEYWORDS: &[&str] = &[
    "abstract", "and", "as", "async", "await", "break", "case", "catch", "class", "const", "continue",
    "def", "defer", "del", "do", "elif", "else", "elseif", "elsif", "enum", "except", "export", "extends",
    "extern", "false", "final", "finally", "fn", "for", "foreach", "fun", "func", "function", "if", "impl",
    "implements", "import", "in", "instanceof", "interface", "is", "lambda", "let", "loop", "new", "nil",
    "None", "not", "null", "nullptr", "or", "override", "package", "pass", "private", "protected", "pub",
    "public", "raise", "readonly", "return", "sealed", "self", "Self", "static", "struct", "super",
    "switch", "this", "throw", "throws", "trait", "true", "True", "False", "try", "typeof", "undefined",
    "unless", "until", "unsafe", "use", "val", "var", "void", "when", "where", "while", "yield",
    "internal", "lateinit", "companion", "goto", "volatile", "transient", "synchronized", "native",
    "boolean", "int", "long", "short", "byte", "char", "float", "double", "bool", "u8", "u16", "u32",
    "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64", "php",
];

/// Keywords of one language (by file extension) that are ordinary names
/// elsewhere.
fn language_keywords(ext: &str) -> &'static [&'static str] {
    match ext {
        "rs" => &["crate", "dyn", "match", "mod", "move", "mut", "ref", "str", "type"],
        "kt" | "kts" => &["data", "inline", "object", "open", "typealias", "vararg", "reified", "crossinline", "noinline", "out"],
        "go" => &["go", "range", "chan", "select", "fallthrough", "map", "type", "string", "rune", "error", "any"],
        "py" | "pyi" | "pyw" => &["with", "from", "global", "nonlocal", "assert", "match", "str", "dict", "list"],
        "rb" | "rake" | "gemspec" => &["end", "begin", "rescue", "ensure", "then", "module", "redo", "retry", "alias", "defined"],
        "lua" => &["end", "local", "then", "repeat"],
        "sh" | "bash" | "zsh" | "fish" => &["fi", "then", "done", "esac", "local", "echo", "export"],
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "ino" | "m" | "mm" => &[
            "auto", "unsigned", "signed", "typedef", "sizeof", "template", "typename", "delete", "virtual", "namespace",
            "using", "union", "constexpr", "operator", "inline", "register", "noexcept", "decltype", "explicit", "friend",
            "mutable", "std", "string",
        ],
        "swift" => &["guard", "protocol", "extension", "inout", "init", "deinit", "subscript", "some", "type", "open"],
        "php" => &["echo", "array", "endforeach", "endif", "endwhile", "namespace", "trait", "match", "string", "mixed", "object"],
        "ts" | "tsx" | "mts" | "cts" => &["type", "from", "string", "number", "any", "unknown", "never", "keyof", "declare", "namespace", "module", "of"],
        "js" | "jsx" | "mjs" | "cjs" => &["from", "of", "with"],
        "java" | "cs" => &["record", "var", "string", "object", "default"],
        "scala" => &["object", "match", "type", "with", "implicit", "lazy"],
        _ => &[],
    }
}

/// Whether `word` is a keyword in the file's language.
fn is_keyword(word: &str, ext: &str) -> bool {
    KEYWORDS.contains(&word) || language_keywords(ext).contains(&word)
}


#[cfg(test)]
mod graph_tests {
    use super::*;
    use openidea_plugin::Position;

    #[test]
    fn repeated_pairs_keep_neighbor_lists_small() {
        let occ: Vec<(Range, u32)> = (0..200_000u32)
            .map(|i| (Range { start: Position::new(i / 20, 0), end: Position::new(i / 20, 1) }, i % 40))
            .collect();
        let g = neighbor_graph(&occ, 40, 3);
        assert!(g.iter().all(|l| l.len() < 40));
        assert!(g.iter().all(|l| l.capacity() < 4096), "lists grew with occurrences");
    }
}

#[cfg(test)]
mod golden_tests {
    use super::*;
    use std::hash::Hasher;

    /// Deterministic texts: code in several styles, doc tags, non-ASCII
    /// names and random mixes of tricky fragments.
    fn texts() -> Vec<String> {
        let mut v: Vec<String> = vec![
            "/**\n * @param {Item[]} items the list\n * @param count how many\n */\nfunction f(items, count) { return items.length + count; }\n".into(),
            "<?php\n/**\n * @param int|null $limit max\n * @param \\App\\User $user\n */\nfunction g(?int $limit, $user) { return $limit + $user->id; }\n".into(),
            "/// Sums.\n///\n/// * `left` - first\n/// * `right` - second\nfn add(left: u32, right: u32) -> u32 { let total = left + right; total }\n".into(),
            "/** Doubles [value] and [Other]. @param[in,out] buf data */\nfun twice(value: Int, buf: Buf): Int = value * 2 + buf.size\n".into(),
            "def naïve(größe, 日本):\n    # @param größe size\n    return größe + 日本 * 😀len\n".into(),
        ];
        let frags = ["foo", "Bar", "_x", "é", "naïve", "日本", "😀", " ", "  ", "\n", "\t", "(", ")", "!", "!(", "::", ":", "->", "<", "<T>", "=>", "{", "}", "[", "]", "`", "@", "\\", "$", "?", ",", ";", "\"", "'", "/*", "*/", "//", "#", "*", "/**\n * @param ", "@param[in]", "@param[\n", "@param {T} ", "@param int|null $", " * `", "/// * `", "//! - `", "[lower]", "[Upper]", "fn ", "function ", "def ", "let ", "const ", "123", "0x1F", "#{", "x?: ", "): ", "a ? b : c", "a < b", "Foo::bar", "Vec<u8>", "<div>", "</div>", "text", "item", "count", "qty", "total"];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..300 {
            let len = (rnd() % 400) as usize;
            let mut t = String::new();
            for _ in 0..len {
                t.push_str(frags[(rnd() % frags.len() as u64) as usize]);
            }
            v.push(t);
        }
        let mut big = String::new();
        for i in 0..6000 {
            big.push_str(&format!("let name_{i} = some_quite_long_identifier_{}_suffix + v{};\n", i % 700, i % 13));
        }
        v.push(big);
        v
    }

    fn feed_range(h: &mut FxHasher, r: &Range) {
        for x in [r.start.line, r.start.character, r.end.line, r.end.character] {
            h.write_u32(x);
        }
    }

    fn variants(base: &Settings) -> Vec<Settings> {
        (0..6)
            .map(|k| {
                let mut s = base.clone();
                s.var_distinct = k % 2 == 0;
                s.var_skip_calls = k % 3 == 0;
                s.var_skip_types = k != 1;
                s.var_min_len = 1 + k % 3;
                s.var_colors = [12, 3, 2, 7, 1, 30][k];
                s.var_neighbor_lines = [4, 0, 1, 8, 2, 40][k];
                s
            })
            .collect()
    }

    /// Colors per occurrence (and the occurrences themselves) for every
    /// text, language and setting variant are unchanged: a fingerprint of
    /// the output from before the scan and the coloring were reworked.
    #[test]
    fn word_colors_match_golden_fingerprint() {
        let mock = openidea_plugin::mock::MockHost::install();
        // The golden value was taken under the former default preset.
        mock.set_setting("preset", "\"comfort\"");
        let variants = variants(&Settings::load());
        let mut h = FxHasher::default();
        for text in texts() {
            for p in ["a.ts", "a.rs", "a.py", "a.php", "a.kt"] {
                let sc = crate::scanner::scan(&text, &crate::scanner::Lang::for_path(p), Default::default());
                let w = crate::scanner::words_with_docs(&sc, 0, text.len(), 0, true);
                for o in &w {
                    feed_range(&mut h, &o.range);
                    h.write(o.text.as_bytes());
                    h.write_u8(u8::from(o.call) | u8::from(o.typed) << 1 | u8::from(o.doc) << 2);
                }
                let tags: std::collections::HashSet<(u32, u32), FastHash> = w.iter().step_by(9).map(|o| (o.range.start.line, o.range.start.character)).collect();
                for s in &variants {
                    for c in [color_words(s, p, &w, &Default::default()), color_words(s, p, &w, &tags)] {
                        h.write_usize(c.len());
                        for (r, color) in &c {
                            feed_range(&mut h, r);
                            h.write(color.as_bytes());
                        }
                    }
                }
            }
        }
        assert_eq!(h.finish(), GOLDEN);
    }

    const GOLDEN: u64 = 18_071_797_483_636_726_981;
}
