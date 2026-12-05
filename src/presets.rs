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
