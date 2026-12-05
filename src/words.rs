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
) -> Vec<(Range, Rc<str>)> {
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
        // Neighbors: names used within `var_neighbor_lines` lines of each
        // other. Each name in order of first appearance takes its preferred
        // color unless a colored neighbor has it, like map coloring.
        let span = settings.var_neighbor_lines - 1;
        let mut adj: Vec<Vec<u32>> = vec![Vec::new(); names.len()];
        let mut edges: std::collections::HashSet<(u32, u32)> = std::collections::HashSet::new();
        let mut recent: std::collections::VecDeque<(u32, u32)> = std::collections::VecDeque::new();
        for (r, id) in &occ {
            let line = r.start.line;
            while recent.front().is_some_and(|(l, _)| l + span < line) {
                recent.pop_front();
            }
            for &(_, other) in &recent {
                if other != *id && edges.insert((other.min(*id), other.max(*id))) {
                    adj[*id as usize].push(other);
                    adj[other as usize].push(*id);
                }
            }
            // Refresh the name's last line, so it stays a neighbor of the next ones.
            if let Some(k) = recent.iter().position(|(_, o)| o == id) {
                recent.remove(k);
            }
            recent.push_back((line, *id));
            if recent.len() > 48 {
                recent.pop_front();
            }
        }
        let hues: Vec<f32> = candidates.iter().map(|c| palette::hue(c)).collect();
        let mut done = vec![false; names.len()];
        for id in 0..names.len() {
            let mut used = vec![false; k];
            for &n in &adj[id] {
                if done[n as usize] {
                    used[choice[n as usize]] = true;
                }
            }
            let p = choice[id];
            {
                // Take the free color farthest in hue from every neighbor's,
                // not just a different one (hues 20° apart look alike).
                let hue = |c: usize| hues[c];
                let near: Vec<f32> = adj[id].iter().filter(|n| done[**n as usize]).map(|n| hue(choice[*n as usize])).collect();
                let gap = |c: usize| {
                    near.iter().map(|h| { let d = (hue(c) - h).abs() % 360.0; d.min(360.0 - d) }).fold(360.0f32, f32::min)
                };
                if !near.is_empty() {
                    let best = (0..k).map(|d| (p + d) % k).filter(|&c| !used[c]).max_by(|a, b| {
                        // Prefer the bigger gap; on near-ties keep the earlier (preferred) one.
                        let (ga, gb) = (gap(*a), gap(*b));
                        if (ga - gb).abs() < 1.0 { std::cmp::Ordering::Greater } else { ga.partial_cmp(&gb).unwrap_or(std::cmp::Ordering::Equal) }
                    });
                    if let Some(c) = best {
                        choice[id] = c;
                    }
                }
                if (near.is_empty() || used[choice[id]])
                    && let Some(c) = (0..k).map(|d| (p + d) % k).find(|&c| !used[c]) {
                    choice[id] = c;
                }
            }
            done[id] = true;
        }
    }
    let colors: Vec<Rc<str>> = candidates.into_iter().map(Rc::from).collect();
    occ.into_iter().map(|(r, id)| (r, colors[choice[id as usize]].clone())).collect()
}

/// `=>` / `->` tokens colored like a bracket at their nesting depth.
pub(crate) fn arrow_words(settings: &Settings, arrows: &[(Range, usize)]) -> Vec<(Range, Rc<str>)> {
    arrows
        .iter()
        .filter(|(_, d)| !(settings.skip_first_level && *d == 0))
        .map(|(r, d)| (*r, Rc::from(color_for_depth(&settings.bracket_palette, settings.colors, *d))))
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

