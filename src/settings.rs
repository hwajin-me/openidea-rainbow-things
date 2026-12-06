//! Settings loading, preset resolution and color selection.

use openidea_plugin::host;

use crate::palette::{self, color_for_depth, is_hex, resolve};
use crate::{presets, scanner};
use crate::scanner::{Bracket, Kinds, Skip};

/// Lower-case extension of the file name in `path` (empty without one).
pub(crate) fn file_ext(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

/// Ignore-list files (`.gitignore`, `.dockerignore`, …) where rainbow
/// coloring is pure visual noise.
pub(crate) fn is_ignore_ext(ext: &str) -> bool {
    matches!(ext, "gitignore" | "dockerignore" | "npmignore" | "eslintignore" | "prettierignore" | "hgignore")
}

/// Prose files (Markdown, plain text): suppress rainbow variables, arrows,
/// unmatched-bracket errors, indent-error highlights and forced bracket tints.
pub(crate) fn is_prose_ext(ext: &str) -> bool {
    matches!(ext, "md" | "markdown" | "mdx" | "txt")
}

mod languages;
mod read;
use languages::*;
use read::*;

/// The editor's keyword, function, string and number colors (IntelliJ-like
/// dark theme), which variable colors stay away from.
pub(crate) const AVOID_DEFAULT: &str = "#cf8e6d, #56a8f5, #6aab73, #2aacb8";

/// Default palette: Rainbow Brackets (Darcula) colors.
pub(crate) const DEFAULT_PALETTE: &str = "rainbow-brackets";

/// Every setting key declared in `settings/*.schema.json`.
pub(crate) const ALL_KEYS: &[&str] = &[
    // overview
    "preset",
    "palette",
    "brackets",
    "indents",
    "indentsReach",
    "variables",
    "caretMatch",
    "tagNames",
    // colors
    "customColors",
    "colors",
    "lightThemeDarken",
    "generatorHue",
    "generatorLuminosity",
    "bracketsPalette",
    "indentsPalette",
    "variablesPalette",
    "roundBracketsPalette",
    "squareBracketsPalette",
    "curlyBracketsPalette",
    "angleBracketsPalette",
    // brackets
    "roundBrackets",
    "squareBrackets",
    "curlyBrackets",
    "angleBrackets",
    "angleBracketsMode",
    "bracketDepthPerKind",
    "bracketsSkipFirstLevel",
    "arrows",
    "arrowTokens",
    "anonymousFunctions",
    "bracketTintOpacity",
    "bracketBackgroundOpacity",
    "bracketBackgroundExtensions",
    "fallbackBackgroundOpacity",
    "highlightUnmatched",
    "unmatchedColor",
    // caret
    "caretMatchStyle",
    "caretMatchOpacity",
    "caretMatchTextColor",
    "scopeBackground",
    "scopeStyle",
    "scopeOpacity",
    "scopeBorderStrength",
    "scopeBorderOuter",
    "scopeBorderOuterStrength",
    "scopeRestrainStrength",
    "scopeRestrainColor",
    "scopeClearOnEdit",
    "blockFill",
    "blockFillOpacity",
    "blockBorder",
    "blockBorderOpacity",
    "blockSkipTopLevel",
    // indents
    "indentGuideOpacity",
    "indentGuideColor",
    "indentBaseTint",
    "indentGuideFade",
    "indentStyle",
    "indentOpacity",
    "indentHighlightCurrent",
    "indentCurrentOpacity",
    "indentWidthAuto",
    "indentWidth",
    "indentIgnoreLinesStartingWith",
    "indentErrorHighlight",
    "indentErrorColor",
    "indentErrorOpacity",
    // variables
    "variablesColorMode",
    "variablesColors",
    "variablesNeighborDistinct",
    "variablesNeighborLines",
    "variablesBackgroundMode",
    "variablesBackground",
    "variablesMinLength",
    "variablesSkipKeywords",
    "variablesSkipCapitalized",
    "variablesSkipCalls",
    "variablesSkipTypes",
    "variablesDocParams",
    "variablesDocTint",
    "variablesAvoidColors",
    "variablesAvoidHue",
    // advanced
    "tagNameExtensions",
    "tagNameBackgroundOpacity",
    "skipComments",
    "skipStrings",
    "maxFileSize",
    "disabledExtensions",
];

/// How far a caret-following feature reaches: off, only what the caret is
/// on (the selected variable, the current block), or everything.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Reach {
    #[default]
    Off,
    Caret,
    All,
}

impl Reach {
    /// `none` | `selected` / `current` | `all`; anything else is off.
    pub(crate) fn parse(v: &str) -> Self {
        match v {
            "all" => Reach::All,
            "selected" | "current" => Reach::Caret,
            _ => Reach::Off,
        }
    }
}

/// Resolved feature settings and palettes for a scan.
#[derive(Clone, Debug)]
pub(crate) struct Settings {
    /// Hash of every value, so a rescan happens when one changes.
    pub(crate) fingerprint: u64,
    // General
    /// Number of colors cycled across nesting depths.
    pub(crate) colors: usize,
    /// Comment and string exclusions for lexical scanning.
    pub(crate) skip: Skip,
    /// Maximum text length accepted by scanning.
    pub(crate) max_file_chars: usize,
    /// Darkening percentage for light-theme colors.
    pub(crate) light_darken: u32,
    // Brackets
    /// Whether bracket coloring is enabled.
    pub(crate) brackets: bool,
    /// Resolved bracket depth palette.
    pub(crate) bracket_palette: Vec<String>,
    /// Enabled bracket and lambda token kinds.
    pub(crate) kinds: Kinds,
    /// Bracket background opacity percentage.
    pub(crate) bracket_bg_opacity: u32,
    /// Whether enclosing-scope decoration is enabled.
    pub(crate) scope: bool,
    /// Draw indent guides as single-column lines.
    pub(crate) indent_line: bool,
    /// Whether markup tag coloring is enabled.
    pub(crate) tags: bool,
    /// Markup tag background opacity percentage.
    pub(crate) tag_bg_opacity: u32,
    /// File extensions eligible for tag scanning.
    pub(crate) tag_extensions: Vec<String>,
    /// File extensions excluded from coloring.
    pub(crate) disabled_ext: Vec<String>,
    /// Scope fill opacity percentage.
    pub(crate) scope_opacity: u32,
    /// highlight / border / restrain / highlight+border.
    pub(crate) scope_fill: bool,
    /// Whether to draw the enclosing-scope border.
    pub(crate) scope_border: bool,
    /// Whether to dim text outside the enclosing scope.
    pub(crate) scope_restrain: bool,
    /// Scope border opacity percentage.
    pub(crate) scope_border_strength: u32,
    /// Outside-scope dimming strength.
    pub(crate) scope_restrain_strength: u32,
    /// Color used to dim text outside the scope.
    pub(crate) scope_restrain_color: String,
    /// Clear command-toggled scope highlight/dim when the document is edited.
    pub(crate) scope_clear_on_edit: bool,
    /// Exclude identifiers recognized as type names.
    pub(crate) var_skip_types: bool,
    /// Use distinct identifier colors.
    pub(crate) var_distinct: bool,
    /// Fallback bracket background opacity percentage.
    pub(crate) fallback_opacity: u32,
    /// Extensions whose brackets the editor colors itself (overriding text
    /// colors), so they get the fallback background too.
    pub(crate) bg_extensions: Vec<String>,
    /// Optional error color for unmatched brackets.
    pub(crate) unmatched: Option<String>,
    // Caret match
    /// Whether to highlight the bracket pair at the caret.
    pub(crate) match_caret: bool,
    /// Invert caret-pair text and background colors.
    pub(crate) match_inverse: bool,
    /// Optional caret-pair foreground override.
    pub(crate) match_text: Option<String>,
    /// Caret-pair tint opacity percentage.
    pub(crate) match_tint: u32,
    // Indents
    /// Whether indent decorations are enabled.
    pub(crate) indents: bool,
    /// Resolved indent depth palette.
    pub(crate) indent_palette: Vec<String>,
    /// Configured number of spaces per indent level.
    pub(crate) indent_width: u32,
    /// Infer indent width from file contents.
    pub(crate) indent_auto: bool,
    /// Indent background opacity percentage.
    pub(crate) indent_opacity: u32,
    /// Opacity of wrong-indent highlights; 0 follows `indent_opacity` (at least 40).
    pub(crate) indent_error_opacity: u32,
    /// Optional color for partial indent blocks.
    pub(crate) indent_error: Option<String>,
    // Variables
    /// Whether identifier coloring is enabled.
    pub(crate) variables: bool,
    /// Resolved identifier color palette.
    pub(crate) var_palette: Vec<String>,
    /// Number of identifier colors to use.
    pub(crate) var_colors: usize,
    /// Minimum identifier length eligible for coloring.
    pub(crate) var_min_len: usize,
    /// Exclude language keywords from identifier coloring.
    pub(crate) var_skip_keywords: bool,
    /// Exclude capitalized identifiers.
    pub(crate) var_skip_capitalized: bool,
    /// Exclude function and macro call names.
    pub(crate) var_skip_calls: bool,
    /// Color parameter names in doc comments (`@param x`, `$x`, `[x]`).
    pub(crate) var_docs: bool,
    /// Background opacity of doc-comment parameter names.
    pub(crate) var_doc_tint: u32,
    /// Theme colors (keywords, functions, strings, numbers) variable colors keep away from.
    pub(crate) var_avoid: Vec<String>,
    /// Minimum hue distance in degrees from `var_avoid`.
    pub(crate) var_avoid_hue: f32,
    /// Variable backgrounds: none, the caret's variable (caret set) or every
    /// variable (instead of text colors).
    pub(crate) var_bg: Reach,
    /// Tint inside `{}` blocks: none, the caret's block or every block.
    pub(crate) block_fill: Reach,
    /// Opacity of block fills.
    pub(crate) block_fill_opacity: u32,
    /// Border lines on `{}` blocks: none, the caret's block or every block.
    pub(crate) block_border: Reach,
    /// Opacity of block border lines.
    pub(crate) block_border_opacity: u32,
    /// Leave top-level blocks (no enclosing `{}`) without fill or border, so
    /// the leftmost column keeps the plain indent colors.
    pub(crate) block_skip_top: bool,
    /// Per-kind palettes (Rainbow Brackets' separate round/square/squiggly/angle colors).
    pub(crate) kind_palettes: [Option<Vec<String>>; 4],
    /// Leave depth-0 brackets uncolored.
    pub(crate) skip_first_level: bool,
    /// Line prefixes excluded from indent scanning.
    pub(crate) indent_ignore: Vec<String>,
    /// Background opacity for brackets shown as tints (no text colors).
    pub(crate) forced_tint: u32,
    /// Names used within this many lines of each other get different
    /// colors (graph coloring); 0 turns it off.
    pub(crate) var_neighbor_lines: u32,
    /// Pick arrow tokens by language.
    pub(crate) arrows_auto: bool,
    /// Color anonymous-function keywords and closure pipes.
    pub(crate) anonymous: bool,
    /// Strength of the enclosing scopes' border lines; 0 turns them off.
    pub(crate) scope_border_outer: u32,
    /// Opacity of the caret's indent block; 0 turns it off.
    pub(crate) indent_current: u32,
    /// Draw indentation only near the caret, as thin guides (Rainbow
    /// Brackets' indent guide modes): every level is tinted otherwise.
    pub(crate) indent_selected: bool,
    /// With `indent_selected`, guide every level of the caret's line
    /// ("all related") instead of only the caret's block.
    pub(crate) indent_related: bool,
    /// Opacity of those guides.
    pub(crate) indent_guide_opacity: u32,
    /// Guides take the indent palette's level color instead of the bracket's.
    pub(crate) indent_guide_level_color: bool,
    /// In `related` mode, outer blocks fade (the caret's block is strongest).
    pub(crate) indent_guide_fade: bool,
    /// With `selected`/`related`, every indent keeps its faint rainbow
    /// tint; the caret's blocks are drawn stronger on top.
    pub(crate) indent_base: bool,
}

thread_local! {
    /// The active preset while settings load.
    static PRESET: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    /// Snapshot of raw host settings at the moment `reset-defaults` was invoked.
    /// Any key whose current host value still equals its snapshot entry is treated
    /// as unset (reverting to defaults) until the user edits it to a new value.
    pub(super) static RESET_SNAPSHOT: std::cell::RefCell<Option<std::collections::HashMap<&'static str, Option<String>>>> =
        const { std::cell::RefCell::new(None) };
}

/// Snapshot current host settings so `Settings::load()` treats them as defaults
/// until the user changes a setting to a new value.
pub(crate) fn capture_reset_snapshot() {
    let snap = ALL_KEYS.iter().map(|&k| (k, host::setting(k))).collect();
    RESET_SNAPSHOT.with(|s| *s.borrow_mut() = Some(snap));
}

/// Clear any active reset snapshot (used on deactivate / tests).
pub(crate) fn clear_reset_snapshot() {
    RESET_SNAPSHOT.with(|s| *s.borrow_mut() = None);
}

impl Settings {
    /// Read host settings and apply preset defaults.
    pub(crate) fn load() -> Self {
        let preset = raw_string("preset").unwrap_or_else(|| "reference".into());
        PRESET.with(|p| *p.borrow_mut() = preset.trim().to_string());
        let colors = s_num("colors", 5.0, 1.0, 32.0) as usize;
        let custom = s_str("customColors", "");
        let base = s_str("palette", DEFAULT_PALETTE);
        let gen_hue = s_str("generatorHue", "palette");
        let gen_lum = s_str("generatorLuminosity", "auto");
        let generated = || palette::generate(&gen_hue, &gen_lum, colors.max(12));
        let named = |name: &str| if name == "generated" { generated() } else { resolve(name, &custom) };
        let pick = |key: &str, default: &str| {
            let name = s_str(key, default);
            named(if name == "inherit" { &base } else { &name })
        };
        let kind = |key: &str| {
            let name = s_str(key, "inherit");
            (name != "inherit").then(|| named(&name))
        };
        let unmatched = s_bool("highlightUnmatched", true).then(|| s_color("unmatchedColor", "#ff1744")).flatten();
        let indent_error =
            s_bool("indentErrorHighlight", true).then(|| s_color("indentErrorColor", "#802020")).flatten();
        let arrow_tokens: Vec<String> =
            s_str("arrowTokens", "auto").split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
        // Read once each: every read is a host call, and settings load on
        // activation, on every change and every few seconds while editing.
        let arrows = s_bool("arrows", true);
        let scope_style = s_str("scopeStyle", "none");
        let indent_style = s_str("indentStyle", "block");
        let indents_reach = s_str("indentsReach", "all");
        let mut s = Settings {
            fingerprint: 0,
            var_neighbor_lines: if s_bool("variablesNeighborDistinct", true) {
                s_num("variablesNeighborLines", 3.0, 0.0, 50.0) as u32 + 1
            } else {
                0
            },
            scope_border_outer: if s_bool("scopeBorderOuter", true) {
                s_num("scopeBorderOuterStrength", 15.0, 5.0, 100.0) as u32
            } else {
                0
            },
            indent_current: if s_bool("indentHighlightCurrent", true) {
                match raw_number("indentCurrentOpacity").map(f64::round) {
                    Some(v) if v > 0.0 => v.min(100.0) as u32,
                    _ => preset_value("indentCurrentOpacity").and_then(|v| v.parse().ok()).unwrap_or(30),
                }
            } else {
                0
            },
            colors,
            skip: Skip { comments: s_bool("skipComments", true), strings: s_bool("skipStrings", true) },
            max_file_chars: s_num("maxFileSize", 50_000_000.0, 1_000.0, 200_000_000.0) as usize,
            light_darken: s_num("lightThemeDarken", 35.0, 0.0, 90.0) as u32,
            brackets: s_bool("brackets", true),
            bracket_palette: pick("bracketsPalette", "inherit"),
            kinds: Kinds {
                round: s_bool("roundBrackets", true),
                square: s_bool("squareBrackets", true),
                curly: s_bool("curlyBrackets", true),
                angle: s_bool("angleBrackets", true),
                angle_all: s_str("angleBracketsMode", "generics") == "all",
                arrow_fat: arrows && arrow_tokens.iter().any(|t| t == "=>" || t == "auto"),
                arrow_thin: arrows && arrow_tokens.iter().any(|t| t == "->"),
                fat_after_paren: false,
                pipes: false,
                anon: 0,
                per_kind: s_bool("bracketDepthPerKind", true),
            },
            arrows_auto: arrows && arrow_tokens.iter().any(|t| t == "auto"),
            anonymous: s_bool("anonymousFunctions", true),
            bracket_bg_opacity: s_num("bracketBackgroundOpacity", 0.0, 0.0, 100.0) as u32,
            scope: s_bool("scopeBackground", true) && scope_style != "none",
            indent_line: indent_style == "line",
            tags: s_bool("tagNames", false),
            tag_bg_opacity: s_num("tagNameBackgroundOpacity", 15.0, 0.0, 100.0) as u32,
            tag_extensions: s_str("tagNameExtensions", "html,htm,xml,xhtml,svg,vue,svelte,jsx,tsx,xaml,axaml,plist")
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
                .filter(|e| !e.is_empty())
                .collect(),
            disabled_ext: s_str("disabledExtensions", "")
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
                .filter(|e| !e.is_empty())
                .flat_map(language_extensions)
                .collect(),
            scope_opacity: s_num("scopeOpacity", 6.0, 1.0, 100.0) as u32,
            scope_fill: matches!(scope_style.as_str(), "highlight" | "highlight+border"),
            scope_border: matches!(scope_style.as_str(), "border" | "highlight+border"),
            scope_restrain: scope_style == "restrain",
            scope_border_strength: s_num("scopeBorderStrength", 70.0, 5.0, 100.0) as u32,
            scope_restrain_strength: s_num("scopeRestrainStrength", 55.0, 5.0, 100.0) as u32,
            scope_restrain_color: {
                let c = s_str("scopeRestrainColor", "#7f7f7f");
                if palette::is_hex(&c) { c[..7].to_ascii_lowercase() } else { "#7f7f7f".into() }
            },
            scope_clear_on_edit: s_bool("scopeClearOnEdit", false),
            var_skip_types: s_bool("variablesSkipTypes", true),
            var_distinct: s_str("variablesColorMode", "palette") == "distinct",
            kind_palettes: [
                kind("roundBracketsPalette"),
                kind("squareBracketsPalette"),
                kind("curlyBracketsPalette"),
                kind("angleBracketsPalette"),
            ],
            skip_first_level: s_bool("bracketsSkipFirstLevel", false),
            indent_ignore: s_str("indentIgnoreLinesStartingWith", "//, *")
                .split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect(),
            forced_tint: s_num("bracketTintOpacity", 35.0, 5.0, 100.0) as u32,
            fallback_opacity: s_num("fallbackBackgroundOpacity", 0.0, 0.0, 100.0) as u32,
            bg_extensions: s_str("bracketBackgroundExtensions", "*")
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
                .filter(|e| !e.is_empty())
                .collect(),
            unmatched,
            match_caret: s_bool("caretMatch", true),
            match_inverse: s_str("caretMatchStyle", "tint") == "inverse",
            match_text: s_color("caretMatchTextColor", "auto"),
            match_tint: s_num("caretMatchOpacity", 45.0, 5.0, 100.0) as u32,
            indents: s_bool("indents", true),
            indent_selected: indents_reach != "all",
            indent_related: indents_reach == "related",
            indent_guide_level_color: s_str("indentGuideColor", "bracket") == "indent",
            indent_guide_fade: s_bool("indentGuideFade", false),
            indent_base: s_bool("indentBaseTint", true),
            indent_guide_opacity: s_num("indentGuideOpacity", 20.0, 1.0, 100.0) as u32,
            indent_palette: pick("indentsPalette", "indent-rainbow-pastel"),
            indent_width: s_num("indentWidth", 4.0, 1.0, 16.0) as u32,
            indent_auto: s_bool("indentWidthAuto", true),
            indent_opacity: {
                // 15 (block, matching Indent Rainbow's 0x26 alpha) and 70 (line) are the style defaults.
                let style_default = if indent_style == "line" { 70.0 } else { 15.0 };
                // 0 means "from the preset / style"; any other value always wins,
                // even one that happens to equal a default.
                match raw_number("indentOpacity").map(f64::round) {
                    Some(v) if v > 0.0 => v,
                    _ => preset_value("indentOpacity").and_then(|v| v.parse().ok()).unwrap_or(style_default),
                }
                .clamp(1.0, 100.0) as u32
            },
            indent_error,
            indent_error_opacity: s_num("indentErrorOpacity", 30.0, 0.0, 100.0) as u32,
            variables: s_bool("variables", true),
            var_palette: pick("variablesPalette", "variables"),
            var_colors: s_num("variablesColors", 12.0, 1.0, 64.0) as usize,
            var_min_len: s_num("variablesMinLength", 2.0, 1.0, 32.0) as usize,
            var_skip_keywords: s_bool("variablesSkipKeywords", true),
            var_skip_capitalized: s_bool("variablesSkipCapitalized", true),
            var_skip_calls: s_bool("variablesSkipCalls", true),
            var_docs: s_bool("variablesDocParams", true),
            var_doc_tint: s_num("variablesDocTint", 45.0, 0.0, 100.0) as u32,
            var_avoid: s_str("variablesAvoidColors", AVOID_DEFAULT).split(',').map(|c| c.trim().to_ascii_lowercase()).filter(|c| palette::is_hex(c)).collect(),
            var_avoid_hue: s_num("variablesAvoidHue", 22.0, 0.0, 60.0) as f32,
            var_bg: match Reach::parse(&s_str("variablesBackgroundMode", "none")) {
                // The old switch still means "all" until a mode is picked.
                Reach::Off if s_bool("variablesBackground", false) => Reach::All,
                mode => mode,
            },
            block_fill: Reach::parse(&s_str("blockFill", "none")),
            block_fill_opacity: s_num("blockFillOpacity", 6.0, 1.0, 20.0) as u32,
            block_border: Reach::parse(&s_str("blockBorder", "none")),
            block_border_opacity: s_num("blockBorderOpacity", 35.0, 5.0, 100.0) as u32,
            block_skip_top: s_bool("blockSkipTopLevel", false),
        };
        // More colors than the palette has: the rest come from the color
        // generator instead of wrapping around (Rainbow Brackets' behavior).
        let extend_pal = |pal: &mut Vec<String>| {
            if s.colors > pal.len() {
                let n = s.colors - pal.len();
                let extra = if gen_hue == "palette" {
                    palette::extend_from(pal, n)
                } else {
                    palette::generate(&gen_hue, &gen_lum, n)
                };
                pal.extend(extra);
            }
        };
        extend_pal(&mut s.bracket_palette);
        for pal in s.kind_palettes.iter_mut().flatten() {
            extend_pal(pal);
        }
        s.fingerprint = palette::hash(&format!("{s:?}")) | 1;
        s
    }

    /// Whether a caret move can change the caret set beyond the bracket
    /// pair and scope (selected variable, current block).
    pub(crate) fn caret_extras(&self) -> bool {
        self.var_bg == Reach::Caret
            || self.blocks() && (self.block_fill == Reach::Caret || self.block_border == Reach::Caret)
    }

    /// Whether `{}` block regions are needed at all.
    pub(crate) fn blocks(&self) -> bool {
        self.brackets && self.kinds.curly && (self.block_fill != Reach::Off || self.block_border != Reach::Off)
    }

    /// Resolve the palette color for a bracket and its depth.
    pub(crate) fn bracket_color(&self, b: &Bracket) -> String {
        self.bracket_color_ref(b).to_owned()
    }

    /// Borrow a resolved color so render caches can reuse palette strings.
    pub(crate) fn bracket_color_ref(&self, b: &Bracket) -> &str {
        match (&self.unmatched, b.partner.is_none() && !b.outside) {
            (Some(c), true) => c,
            _ => {
                let k = match b.ch {
                    '(' | ')' => 0,
                    '[' | ']' => 1,
                    '{' | '}' => 2,
                    _ => 3,
                };
                let pal = self.kind_palettes[k].as_ref().unwrap_or(&self.bracket_palette);
                color_for_depth(pal, self.colors, b.depth)
            }
        }
    }

    /// Whether a bracket gets any color (first level may be left plain).
    /// Bracket kinds plus the lambda syntax of the file's language.
    pub(crate) fn kinds_for(&self, path: &str) -> Kinds {
        let ext = crate::settings::file_ext(path);
        let mut k = self.kinds;
        if is_prose_ext(&ext) {
            k.arrow_fat = false;
            k.arrow_thin = false;
            k.pipes = false;
            k.anon = 0;
            return k;
        }
        if self.arrows_auto {
            let (fat, thin) = match ext.as_str() {
                // Java/Kotlin lambdas `x ->`; Ruby stabby lambdas `->(x) {}`
                // (its `=>` is a hash rocket).
                "java" | "kt" | "kts" | "rb" | "rake" | "gemspec" => (false, true),
                // Go has no arrows; in C/C++ `->` is member access.
                "go" | "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "ino" | "m" | "mm" => (false, false),
                _ => (true, false),
            };
            k.arrow_fat = fat;
            k.arrow_thin = thin || self.kinds.arrow_thin;
        }
        k.fat_after_paren = ext == "php";
        if self.anonymous {
            // Rust closures `|a, b|`; Ruby block parameters `{ |x| }`, `do |x|`.
            k.pipes = matches!(ext.as_str(), "rs" | "rb" | "rake" | "gemspec");
            k.anon = match ext.as_str() {
                "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "vue" | "svelte" => scanner::ANON_FUNCTION,
                "php" => scanner::ANON_FUNCTION | scanner::ANON_FN,
                "kt" | "kts" => scanner::ANON_FUN,
                "go" => scanner::ANON_FUNC,
                _ => 0,
            };
        }
        k
    }

    /// Whether this bracket is enabled at its nesting level.
    pub(crate) fn colored(&self, b: &Bracket) -> bool {
        if b.ch == scanner::NOT_A_BRACKET {
            return false;
        }
        !(self.skip_first_level && b.depth == 0 && (b.partner.is_some() || b.outside))
    }

    /// Whether `i` is in the caret's bracket pair.
    pub(crate) fn in_pair(&self, brackets: &[Bracket], caret: Option<usize>, i: usize) -> bool {
        match caret {
            Some(c) if self.match_caret && c < brackets.len() => c == i || brackets[c].partner == Some(i),
            _ => false,
        }
    }
}

