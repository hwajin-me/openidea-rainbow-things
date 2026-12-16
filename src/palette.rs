//! Color palettes for rainbow decorations.

/// Every built-in palette: (settings name, colors in depth order).
pub(crate) const PALETTES: &[(&str, &[&str])] = &[
    // One Dark-like rainbow, readable on dark themes.
    ("classic", &["#e06c75", "#98c379", "#61afef", "#e5c07b", "#c678dd", "#56b6c2"]),
    // The Rainbow Brackets (JetBrains) default order: gold, orchid, sky blue.
    ("jetbrains", &["#ffd700", "#da70d6", "#179fff", "#00c853", "#ff6d00", "#ff4081"]),
    // Rainbow Brackets' own Darcula / default (light) color schemes, ten levels.
    ("rainbow-brackets", &["#e8ba36", "#54a857", "#359ff4", "#6e7ed9", "#179387", "#a5be00", "#005fa3", "#db7100", "#ffc666", "#38ff91"]),
    ("rainbow-brackets-light", &["#3f9101", "#0e4a8e", "#b4960a", "#bc0ba2", "#61aa0d", "#3d017a", "#d6a60a", "#7710a3", "#a502ce", "#eb5a00"]),
    // VS Code's built-in bracket pair colorization.
    ("vscode", &["#ffd700", "#da70d6", "#179fff"]),
    ("pastel", &["#f28b82", "#fbbc88", "#fff3a3", "#8fd18c", "#87c7f1", "#c39af4", "#79d4c1"]),
    ("vivid", &["#ff1744", "#ff9100", "#ffea00", "#00e676", "#00b0ff", "#d500f9"]),
    ("neon", &["#ff2a6d", "#ff9f1c", "#f9f871", "#05ffa1", "#01cdfe", "#b967ff"]),
    ("ocean", &["#4fc3f7", "#26a69a", "#9fa8da", "#4dd0e1", "#81c784", "#5c8fd6"]),
    ("sunset", &["#ff6f61", "#ff8c42", "#ffc15e", "#f7567c", "#d65db1", "#9b5de5"]),
    ("forest", &["#a3be8c", "#ebcb8b", "#5f9e6e", "#d08770", "#88c0d0", "#b48ead"]),
    ("nord", &["#bf616a", "#d08770", "#ebcb8b", "#a3be8c", "#88c0d0", "#b48ead"]),
    ("dracula", &["#ff5555", "#ffb86c", "#f1fa8c", "#50fa7b", "#8be9fd", "#bd93f9", "#ff79c6"]),
    ("solarized", &["#b58900", "#cb4b16", "#dc322f", "#d33682", "#6c71c4", "#268bd2", "#2aa198", "#859900"]),
    ("catppuccin", &["#f38ba8", "#fab387", "#f9e2af", "#a6e3a1", "#89dceb", "#89b4fa", "#cba6f7"]),
    ("gruvbox", &["#fb4934", "#fe8019", "#fabd2f", "#b8bb26", "#8ec07c", "#83a598", "#d3869b"]),
    // indent-rainbow's (VS Code / IntelliJ classic) default soft tints.
    ("indent-rainbow", &["#ffff40", "#7fff7f", "#ff7fff", "#4fecec"]),
    // IntelliJ Indent Rainbow's default PASTEL palette (IrColorsPaletteNew.PASTEL).
    ("indent-rainbow-pastel", &["#c7ceea", "#b5ead7", "#e2f0cb", "#ffdac1", "#ffb7b2", "#ff9aa2"]),
    // Darker hues for light editor themes.
    ("light", &["#c62828", "#ef6c00", "#9e9d24", "#2e7d32", "#1565c0", "#6a1b9a"]),
    // Identifier hues kept apart from the bracket palettes and common
    // theme keyword/type colors, so a variable never reads as a bracket.
    ("variables", &["#f4a6a6", "#9fd8a8", "#a9c7ff", "#f2c98a", "#d0a8f0", "#8fdcd6", "#f7a8d8", "#c8d98a", "#9a9cf5", "#ffa070", "#94d0f0", "#d8c0a0"]),
    // Eye-friendly sets: low saturation, close lightness, nothing glaring.
    ("soft", &["#c9b77e", "#b5a0cf", "#8cb6c9", "#9cbd9c", "#d4947a", "#cc8fa8"]),
    ("soft-variables", &["#cc9a9a", "#99c4a3", "#9fb3dd", "#d1b884", "#b89fd6", "#8fc9c4", "#d69ec0", "#b3c48c", "#d6a888"]),
    ("soft-light", &["#8a6d1f", "#8a4a8f", "#2f6a9e", "#3d7a4e", "#9a5a35", "#8a4560"]),
    ("night", &["#b0975a", "#9a86b8", "#6f9bb8", "#7fa878", "#b8806a", "#b07a9a"]),
    // Indent tints: clear hues meant for low alpha, so depth stays readable.
    ("indent-soft", &["#e0c75a", "#6fcf8a", "#c77dd6", "#5ab8d6"]),
    // Okabe–Ito: told apart with every common color-vision deficiency.
    ("okabe-ito", &["#e69f00", "#56b4e9", "#009e73", "#f0e442", "#0072b2", "#d55e00", "#cc79a7"]),
    ("monochrome", &["#e8e8e8", "#c0c0c0", "#989898", "#707070", "#505050"]),
];

/// Names of the built-in palettes, for documentation and tests.
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    PALETTES.iter().map(|(n, _)| *n)
}

/// Whether `s` is `#rrggbb` or `#rrggbbaa`.
pub(crate) fn is_hex(s: &str) -> bool {
    let b = s.as_bytes();
    (b.len() == 7 || b.len() == 9) && b[0] == b'#' && b[1..].iter().all(u8::is_ascii_hexdigit)
}

/// Resolve a palette: `custom` reads the comma/space separated `custom`
/// colors (invalid entries skipped); unknown names fall back to classic.
pub(crate) fn resolve(name: &str, custom: &str) -> Vec<String> {
    if name == "custom" {
        let colors: Vec<String> = custom
            .split(|c: char| c == ',' || c.is_whitespace())
            .map(str::trim)
            .filter(|c| is_hex(c))
            .map(|c| c[..7].to_ascii_lowercase())
            .collect();
        if !colors.is_empty() {
            return colors;
        }
    }
    let found = PALETTES.iter().find(|(n, _)| *n == name).unwrap_or(&PALETTES[0]);
    found.1.iter().map(|c| c.to_string()).collect()
}

/// The color for a nesting depth (0-based). Wraps around after `colors`.
pub(crate) fn color_for_depth(palette: &[String], colors: usize, depth: usize) -> &str {
    let n = colors.min(palette.len()).max(1);
    &palette[depth % n]
}

/// FNV-1a hash of a word.
pub(crate) fn hash(word: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in word.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// A stable color for an identifier, so the same name keeps its hue everywhere.
#[cfg(test)]
pub(crate) fn color_for_word<'a>(palette: &'a [String], colors: usize, word: &str) -> &'a str {
    let n = colors.min(palette.len()).max(1);
    &palette[(hash(word) % n as u64) as usize]
}

/// `#rrggbb` plus an opacity percentage as `#rrggbbaa`.
pub(crate) fn with_alpha(color: &str, percent: u32) -> String {
    let a = (percent.min(100) * 255 + 50) / 100;
    // Built by hand: this runs once per indent block and background item.
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(9);
    s.push_str(&color[..7]);
    s.push(HEX[(a >> 4) as usize] as char);
    s.push(HEX[(a & 15) as usize] as char);
    s
}

/// Parse `#rrggbb` into components.
pub(crate) fn rgb(color: &str) -> (u8, u8, u8) {
    let p = |i: usize| u8::from_str_radix(&color[i..i + 2], 16).unwrap_or(0);
    (p(1), p(3), p(5))
}

/// Black or white, whichever reads better on `background`.
pub(crate) fn contrast_text(background: &str) -> &'static str {
    let (r, g, b) = rgb(background);
    let lum = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
    if lum > 140.0 { "#1e1e1e" } else { "#ffffff" }
}

/// `#rrggbb` darkened by `percent` (for light editor themes).
pub(crate) fn darken(color: &str, percent: u32) -> String {
    let (r, g, b) = rgb(color);
    let k = 100 - percent.min(100);
    let f = |c: u8| ((c as u32 * k + 50) / 100) as u8;
    format!("#{:02x}{:02x}{:02x}", f(r), f(g), f(b))
}

/// Stable pseudo-random samples. Re-reading settings must not recolor
/// existing marks or change the file scan fingerprint.
fn sample(seed: u32, stream: u32) -> f32 {
    let mut x = seed.wrapping_add(stream.wrapping_mul(0x9e37_79b9));
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846c_a68b);
    ((x ^ (x >> 16)) >> 8) as f32 / 16_777_216.0
}

/// Use a seeded rotation with golden-angle steps to separate adjacent hues.
pub(crate) fn generate(hue: &str, luminosity: &str, n: usize, seed: u32) -> Vec<String> {
    let rotation = if hue == "random" { sample(seed, 1) * 360.0 } else { 0.0 };
    let base = match hue {
        "red" => Some(0.0),
        "orange" => Some(30.0),
        "yellow" => Some(55.0),
        "green" => Some(120.0),
        "blue" => Some(215.0),
        "purple" => Some(275.0),
        "pink" => Some(325.0),
        _ => None,
    };
    let mono = hue == "monochrome";
    (0..n.max(1))
        .map(|i| {
            let (s, l) = match luminosity {
                "bright" => (0.9, 0.62),
                "light" => (0.65, 0.78),
                "dark" => (0.7, 0.38),
                "random" => (0.55 + 0.4 * sample(seed, 2 * i as u32 + 2), 0.43 + 0.37 * sample(seed, 2 * i as u32 + 3)),
                _ => (0.6, 0.68),
            };
            let h = match base {
                // A family: hues within ±25° of the base, lightness varied.
                Some(b) => (b + (i as f32 * 13.0) % 50.0 - 25.0 + 360.0) % 360.0,
                None => (rotation + i as f32 * 137.508) % 360.0,
            };
            let l = if base.is_some() { (l + ((i % 3) as f32 - 1.0) * 0.08).clamp(0.2, 0.9) } else { l };
            if mono {
                // Spread 32 levels across the chosen brightness band.
                let shade = (i * 19 % 32) as f32 / 31.0;
                let light = if luminosity == "random" { l } else { l + (shade - 0.5) * 0.28 };
                hsl(0.0, 0.0, light)
            } else {
                hsl(h, s, l)
            }
        })
        .collect()
}

/// Hue in degrees of a `#rrggbb` color.
pub(crate) fn hue(color: &str) -> f32 {
    let c = |i: usize| u8::from_str_radix(color.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f32 / 255.0;
    let (r, g, b) = (c(1), c(3), c(5));
    let max = r.max(g).max(b);
    let d = max - r.min(g).min(b);
    if d == 0.0 {
        return 0.0;
    }
    let h = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    h * 60.0
}

/// `color` with its hue turned by `deg`, saturation and lightness kept.
pub(crate) fn shift_hue(color: &str, deg: f32) -> String {
    let (r, g, b) = rgb(color);
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    let s = if d == 0.0 { 0.0 } else { d / (1.0 - (2.0 * l - 1.0).abs()) };
    hsl((hue(color) + deg).rem_euclid(360.0), s.min(1.0), l)
}

/// `n` more colors in the palette's own tones: each level past the palette
/// repeats an earlier color with its hue turned, so deep levels stay
/// distinct without brighter or harsher colors.
pub(crate) fn extend_from(palette: &[String], n: usize) -> Vec<String> {
    let len = palette.len().max(1);
    let step = 360.0 / len as f32;
    (0..n)
        .map(|i| {
            let round = i / len + 1;
            // Half a step, then a quarter, three quarters, ...
            let frac = [0.5, 0.25, 0.75, 0.125, 0.625, 0.375, 0.875][(round - 1) % 7];
            palette.get(i % len).map_or_else(|| distinct(i, 0.55, 0.65), |c| shift_hue(c, step * frac))
        })
        .collect()
}

/// HSL saturation (0..1) of a `#rrggbb` color.
pub(crate) fn saturation(color: &str) -> f32 {
    let (r, g, b) = rgb(color);
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if max == min { 0.0 } else { (max - min) / (1.0 - (2.0 * l - 1.0).abs()) }
}

/// Generate a distinct color at the given saturation and lightness.
pub(crate) fn distinct(i: usize, saturation: f32, lightness: f32) -> String {
    hsl((i as f32 * 137.508) % 360.0, saturation, lightness)
}

fn hsl(h: f32, saturation: f32, lightness: f32) -> String {
    let (s, l) = (saturation, lightness);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match (h / 60.0) as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let f = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    format!("#{:02x}{:02x}{:02x}", f(r), f(g), f(b))
}

/// Light-theme counterpart of a color: Rainbow Brackets' light scheme for its
/// dark colors (same level), `None` for every other color.
pub(crate) fn light_of(color: &str) -> Option<&'static str> {
    let find = |name: &str| PALETTES.iter().find(|(n, _)| *n == name).map(|(_, c)| *c);
    let dark = find("rainbow-brackets")?;
    let light = find("rainbow-brackets-light")?;
    let c = color.get(..7)?.to_ascii_lowercase();
    dark.iter().position(|d| *d == c).map(|i| light[i])
}
