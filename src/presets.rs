//! Presets: named bundles of setting values.
//!
//! A preset only fills in settings the user left at their default, so any
//! value changed by hand still wins over the preset.

/// A named preset, description and its setting overrides.
type Preset = (&'static str, &'static str, &'static [(&'static str, &'static str)]);

/// Built-in preset names, descriptions and setting overrides.
pub(crate) const PRESETS: &[Preset] = &[
    ("none", "Plain defaults.", &[]),
    (
        "reference",
        "Like Rainbow Brackets + Indent Rainbow: colors on brackets and names only, faint tints in the indentation, nothing behind code.",
        &[
            ("palette", "rainbow-brackets"),
            ("indentsPalette", "indent-rainbow"),
            ("indentStyle", "block"),
            ("indentOpacity", "10"),
            ("scopeStyle", "border"),
            // One thin guide for the caret's scope, like IntelliJ's current
            // indent guide; no extra bars for the enclosing scopes.
            ("scopeBorderStrength", "28"),
            ("scopeBorderOuter", "false"),
            ("indentCurrentOpacity", "16"),
            ("caretMatchOpacity", "30"),
            ("bracketTintOpacity", "20"),
            ("tagNameBackgroundOpacity", "12"),
            ("unmatchedColor", "#e57373"),
            ("indentErrorColor", "#e57373"),
        ],
    ),
    (
        "comfort",
        "Low-strain dark: muted colors, faint indent and scope tints, no extra backgrounds.",
        &[("indentsPalette", "indent-soft"), ("bracketTintOpacity", "16"), 
            ("palette", "soft"),
            ("variablesPalette", "soft-variables"),
            ("indentStyle", "block"),
            ("indentOpacity", "7"),
            ("scopeStyle", "highlight"),
            ("scopeOpacity", "3"),
            ("caretMatchOpacity", "22"),
            ("tagNameBackgroundOpacity", "15"),
            ("unmatchedColor", "#e57373"),
            ("indentErrorColor", "#e57373"),
        ],
    ),
    (
        "comfort-light",
        "Low-strain light theme: deeper muted hues that stay readable on white.",
        &[("bracketTintOpacity", "16"), 
            ("palette", "soft-light"),
            ("variablesPalette", "soft-light"),
            ("indentStyle", "block"),
            ("indentOpacity", "10"),
            ("scopeOpacity", "6"),
            ("caretMatchOpacity", "28"),
            ("lightThemeDarken", "0"),
            ("tagNameBackgroundOpacity", "14"),
        ],
    ),
    (
        "night",
        "Dim night colors: low brightness, warm-leaning hues, guides only.",
        &[("indentsPalette", "indent-soft"), ("bracketTintOpacity", "14"), 
            ("palette", "night"),
            ("variablesPalette", "night"),
            ("indentStyle", "block"),
            ("indentOpacity", "10"),
            ("scopeOpacity", "4"),
            ("caretMatchOpacity", "20"),
            ("tagNameBackgroundOpacity", "10"),
        ],
    ),
    (
        "minimal",
        "Brackets and thin indent guides only; no variable colors or scope tint.",
        &[("bracketTintOpacity", "18"), 
            ("palette", "soft"),
            ("variables", "false"),
            ("indentStyle", "line"),
            ("indentOpacity", "40"),
            ("scopeStyle", "none"),
            ("tagNameBackgroundOpacity", "0"),
        ],
    ),
    (
        "focus",
        "Dims code outside the block around the caret.",
        &[("bracketTintOpacity", "20"), ("palette", "soft"), ("scopeStyle", "restrain"), ("scopeRestrainStrength", "45"), ("indentOpacity", "10")],
    ),
    (
        "intellij",
        "Matches the IntelliJ plugins' defaults: Rainbow Brackets colors, Indent Rainbow tints, Rainbow Variable hues.",
        &[
            ("palette", "rainbow-brackets"),
            ("indentsPalette", "indent-rainbow"),
            ("indentStyle", "block"),
            ("indentOpacity", "12"),
            ("colors", "15"),
            ("scopeStyle", "highlight"),
            ("scopeOpacity", "8"),
            ("variablesColorMode", "hash"),
        ],
    ),
    (
        "ocean",
        "Calm blues and teals, soft tints.",
        &[("palette", "ocean"), ("variablesPalette", "soft-variables"), ("indentsPalette", "ocean"), ("indentStyle", "block"), ("indentOpacity", "8"), ("bracketTintOpacity", "16"), ("scopeOpacity", "4")],
    ),
    (
        "forest",
        "Muted greens and earth tones.",
        &[("palette", "forest"), ("variablesPalette", "soft-variables"), ("indentsPalette", "forest"), ("indentStyle", "block"), ("indentOpacity", "8"), ("bracketTintOpacity", "16"), ("scopeOpacity", "4")],
    ),
    (
        "nord",
        "Nord theme colors, guides as thin lines.",
        &[("palette", "nord"), ("variablesPalette", "nord"), ("indentsPalette", "nord"), ("indentStyle", "line"), ("indentOpacity", "35"), ("bracketTintOpacity", "18"), ("scopeOpacity", "5")],
    ),
    (
        "dracula",
        "Dracula theme colors.",
        &[("palette", "dracula"), ("variablesPalette", "dracula"), ("indentsPalette", "dracula"), ("indentStyle", "block"), ("indentOpacity", "9"), ("bracketTintOpacity", "20"), ("scopeOpacity", "6")],
    ),
    (
        "catppuccin",
        "Catppuccin Mocha pastels.",
        &[("palette", "catppuccin"), ("variablesPalette", "catppuccin"), ("indentsPalette", "catppuccin"), ("indentStyle", "block"), ("indentOpacity", "8"), ("bracketTintOpacity", "18"), ("scopeOpacity", "5")],
    ),
    (
        "gruvbox",
        "Gruvbox warm retro colors.",
        &[("palette", "gruvbox"), ("variablesPalette", "gruvbox"), ("indentsPalette", "gruvbox"), ("indentStyle", "block"), ("indentOpacity", "9"), ("bracketTintOpacity", "18"), ("scopeOpacity", "5")],
    ),
    (
        "solarized-light",
        "Solarized accents for light themes.",
        &[("palette", "solarized"), ("variablesPalette", "soft-light"), ("indentsPalette", "solarized"), ("indentStyle", "block"), ("indentOpacity", "10"), ("lightThemeDarken", "0"), ("bracketTintOpacity", "16"), ("scopeOpacity", "6")],
    ),
    (
        "colorblind",
        "Okabe–Ito colors that stay distinct with color-vision deficiencies.",
        &[("palette", "okabe-ito"), ("variablesPalette", "okabe-ito"), ("indentsPalette", "okabe-ito"), ("indentStyle", "line"), ("indentOpacity", "45"), ("bracketTintOpacity", "22"), ("scopeOpacity", "6")],
    ),
    (
        "vivid",
        "High contrast: saturated colors and stronger tints.",
        &[("palette", "vivid"), ("indentOpacity", "30"), ("scopeOpacity", "14"), ("caretMatchOpacity", "60")],
    ),
];

/// Iterate over the built-in preset names.
#[cfg(test)]
pub(crate) fn names() -> impl Iterator<Item = &'static str> {
    PRESETS.iter().map(|p| p.0)
}

/// The preset's value for `key`, if it sets one.
pub(crate) fn value(preset: &str, key: &str) -> Option<&'static str> {
    PRESETS.iter().find(|p| p.0 == preset)?.2.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}
