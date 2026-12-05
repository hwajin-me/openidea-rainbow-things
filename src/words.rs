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
    // Name-only filters are decided once per distinct name.
    let mut ids: HashMap<&str, Option<u32>> = HashMap::new();
    let mut names: Vec<&str> = Vec::new();
    let mut occ: Vec<(Range, u32)> = Vec::with_capacity(all.len());
    for w in all {
        if (settings.var_skip_calls && w.call)
            || (settings.var_skip_types && w.typed)
            || tag_starts.contains(&(w.range.start.line, w.range.start.character))
        {
            continue;
        }
        let id = *ids.entry(w.text).or_insert_with(|| {
            let t = w.text;
            let skip = t.chars().count() < settings.var_min_len
                || (settings.var_skip_keywords && KEYWORDS.contains(&t))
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
                neighbors[id as usize].push(other);
                neighbors[other as usize].push(id);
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

/// Keywords and primitive type names common across mainstream languages;
/// never colored as variables.
const KEYWORDS: &[&str] = &[
    "abstract", "and", "as", "async", "await", "break", "case", "catch", "class", "const", "continue",
    "crate", "def", "default", "defer", "del", "do", "dyn", "elif", "else", "enum", "except", "export",
    "extends", "extern", "false", "final", "finally", "fn", "for", "from", "fun", "func", "function",
    "go", "if", "impl", "implements", "import", "in", "interface", "is", "lambda", "let", "loop",
    "match", "mod", "move", "mut", "new", "nil", "None", "not", "null", "object", "or", "override",
    "package", "pass", "private", "protected", "pub", "public", "raise", "ref", "return", "self",
    "Self", "static", "struct", "super", "switch", "this", "throw", "throws", "trait", "true", "True",
    "False", "try", "type", "typeof", "undefined", "unsafe", "use", "val", "var", "void", "when",
    "where", "while", "with", "yield", "instanceof", "readonly", "sealed", "data", "inline", "internal",
    "open", "lateinit", "companion", "goto", "volatile", "transient", "synchronized", "native",
    "boolean", "int", "long", "short", "byte", "char", "float", "double", "string", "bool", "u8", "u16",
    "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64", "str", "php",
];

