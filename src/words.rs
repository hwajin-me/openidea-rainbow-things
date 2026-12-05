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
    tag_starts: &std::collections::HashSet<(u32, u32)>,
) -> Vec<(Range, Rc<String>)> {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    // Name-only filters are decided once per distinct name.
    let mut ids: HashMap<&str, Option<u32>, FastHash> = HashMap::default();
    let mut names: Vec<&str> = Vec::new();
    let mut occ: Vec<(Range, u32)> = Vec::with_capacity(all.len());
    for w in all {
        if (settings.var_skip_calls && w.call)
            || (settings.var_skip_types && w.typed)
            || (!tag_starts.is_empty() && tag_starts.contains(&(w.range.start.line, w.range.start.character)))
        {
            continue;
        }
        let id = *ids.entry(w.text).or_insert_with(|| {
            let t = w.text;
            let skip = t.chars().count() < settings.var_min_len
                || (settings.var_skip_keywords && is_keyword(t, &ext))
                || (settings.var_skip_capitalized && t.starts_with(|c: char| c.is_uppercase()))
                || t.chars().all(|c| c == '_');
            if skip {
                return None;
            }
            names.push(t);
            Some(names.len() as u32 - 1)
        });
        if let Some(id) = id {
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
        if last_line[id as usize] != Some(line) {
            if last_line[id as usize].is_none() {
                live += 1;
            }
            last_line[id as usize] = Some(line);
            recent.push_back((line, id));
        }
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
