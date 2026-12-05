//! Rainbow Things — rainbow brackets, indentation and variables for every language.
//!
//! Two host channels, because each paints only one thing:
//! - **Syntax decorations** (API 1.20) set the *text* color of brackets and
//!   identifiers. They win over the theme's token colors, which styled
//!   decorations cannot.
//! - **Styled decorations** (API 1.17) paint *backgrounds*: indentation tints,
//!   the caret's bracket pair (inverted: bracket color behind contrasting
//!   text, like Rainbow Brackets for JetBrains IDEs) and optional tints.
//!
//! Both read one per-file scan, keyed by the editor's buffer version.

mod palette;
mod presets;
mod scanner;

use std::collections::HashMap;

use openidea_plugin::host;
use openidea_plugin::syntax_decorations::{SyntaxDecorationRequest, SyntaxDecorations, SyntaxMark};
use openidea_plugin::{DecorationColors, LogLevel, NotificationLevel, StyledDecoration};
use openidea_plugin::{Error, Event, EventKind, Invocation, Plugin, Range};

use palette::{color_for_depth, color_for_word, contrast_text, darken, is_hex, resolve, with_alpha};
use std::rc::Rc;
use scanner::{Bracket, Kinds, Lang, Skip, KEYWORDS};

/// The one styled decoration set (backgrounds).
const SET: &str = "rainbow-things";
/// The caret pair and scope: a separate, tiny set so a caret move
/// republishes a few items instead of every indent and bracket.
const CARET_SET: &str = "rainbow-things-caret";

/// Default palette: the Rainbow Brackets (JetBrains) colors.
const DEFAULT_PALETTE: &str = "jetbrains";

/// The host keeps at most 10,000 styled items per file and 10,000 syntax marks per call.
const MAX_ITEMS: usize = 10_000;
/// Above this many background items only a window of lines is published.
const WINDOW_THRESHOLD: usize = 3_000;
/// Files above this many bytes run in huge mode: one indexing pass, then
/// brackets, words and indents only for the lines around the caret. This
/// keeps memory far below the host's 256 MiB plugin limit for files with
/// millions of lines.
const HUGE_BYTES: usize = 4_000_000;
/// Lines between bracket-stack checkpoints in huge mode.
const CHECKPOINT_LINES: u32 = 256;
/// Lines on each side of the caret in that window.
const WINDOW_LINES: u32 = 300;

#[derive(Clone, Debug)]
struct Settings {
    /// Hash of every value, so a rescan happens when one changes.
    fingerprint: u64,
    // General
    colors: usize,
    skip: Skip,
    max_file_chars: usize,
    light_darken: u32,
    // Brackets
    brackets: bool,
    bracket_palette: Vec<String>,
    kinds: Kinds,
    bracket_bg_opacity: u32,
    scope: bool,
    indent_line: bool,
    tags: bool,
    tag_bg_opacity: u32,
    tag_extensions: Vec<String>,
    disabled_ext: Vec<String>,
    scope_opacity: u32,
    /// highlight / border / restrain / highlight+border.
    scope_fill: bool,
    scope_border: bool,
    scope_restrain: bool,
    scope_border_strength: u32,
    scope_restrain_strength: u32,
    scope_restrain_color: String,
    var_skip_types: bool,
    var_distinct: bool,
    fallback_opacity: u32,
    /// Extensions whose brackets the editor colors itself (overriding text
    /// colors), so they get the fallback background too.
    bg_extensions: Vec<String>,
    unmatched: Option<String>,
    // Caret match
    match_caret: bool,
    match_inverse: bool,
    match_text: Option<String>,
    match_tint: u32,
    // Indents
    indents: bool,
    indent_palette: Vec<String>,
    indent_width: u32,
    indent_auto: bool,
    indent_opacity: u32,
    indent_error: Option<String>,
    // Variables
    variables: bool,
    var_palette: Vec<String>,
    var_colors: usize,
    var_min_len: usize,
    var_skip_keywords: bool,
    var_skip_capitalized: bool,
    var_skip_calls: bool,
    var_background: bool,
    /// Per-kind palettes (Rainbow Brackets' separate round/square/squiggly/angle colors).
    kind_palettes: [Option<Vec<String>>; 4],
    /// Leave depth-0 brackets uncolored.
    skip_first_level: bool,
    indent_ignore: Vec<String>,
    /// Background opacity for brackets shown as tints (no text colors).
    forced_tint: u32,
}

thread_local! {
    /// The active preset while settings load.
    static PRESET: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// The preset's value for a setting the user left unset or at its default.
fn preset_value(key: &str) -> Option<&'static str> {
    PRESET.with(|p| presets::value(&p.borrow(), key))
}

fn s_bool(key: &str, default: bool) -> bool {
    match host::setting_bool(key) {
        Some(v) if v != default => v,
        _ => preset_value(key).map_or(default, |v| v == "true"),
    }
}

fn s_num(key: &str, default: f64, min: f64, max: f64) -> f64 {
    let v = match host::setting_number(key) {
        Some(v) if v.round() != default.round() => v,
        _ => preset_value(key).and_then(|v| v.parse().ok()).unwrap_or(default),
    };
    v.round().clamp(min, max)
}

fn s_str(key: &str, default: &str) -> String {
    match host::setting_string(key).filter(|s| !s.trim().is_empty()) {
        Some(v) if v != default => v,
        _ => preset_value(key).unwrap_or(default).into(),
    }
}

/// A hex color setting; empty or invalid means `None`.
fn s_color(key: &str, default: &str) -> Option<String> {
    let v = s_str(key, default);
    is_hex(&v).then(|| v[..7].to_ascii_lowercase())
}

impl Settings {
    fn load() -> Self {
        let preset = host::setting_string("preset").unwrap_or_else(|| "comfort".into());
        PRESET.with(|p| *p.borrow_mut() = preset.trim().to_string());
        let custom = s_str("customColors", "");
        let base = s_str("palette", DEFAULT_PALETTE);
        let generated = || {
            palette::generate(&s_str("generatorHue", "random"), &s_str("generatorLuminosity", "auto"), 12)
        };
        let named = |name: &str| if name == "generated" { generated() } else { resolve(name, &custom) };
        let pick = |key: &str| {
            let name = s_str(key, "inherit");
            named(if name == "inherit" { &base } else { &name })
        };
        let kind = |key: &str| {
            let name = s_str(key, "inherit");
            (name != "inherit").then(|| named(&name))
        };
        let unmatched = s_bool("highlightUnmatched", true).then(|| s_color("unmatchedColor", "#ff1744")).flatten();
        let indent_error =
            s_bool("indentErrorHighlight", true).then(|| s_color("indentErrorColor", "#ff1744")).flatten();
        let mut s = Settings {
            fingerprint: 0,
            colors: s_num("colors", 6.0, 1.0, 16.0) as usize,
            skip: Skip { comments: s_bool("skipComments", true), strings: s_bool("skipStrings", true) },
            max_file_chars: s_num("maxFileSize", 50_000_000.0, 1_000.0, 200_000_000.0) as usize,
            light_darken: s_num("lightThemeDarken", 35.0, 0.0, 90.0) as u32,
            brackets: s_bool("brackets", true),
            bracket_palette: pick("bracketsPalette"),
            kinds: Kinds {
                round: s_bool("roundBrackets", true),
                square: s_bool("squareBrackets", true),
                curly: s_bool("curlyBrackets", true),
                angle: s_bool("angleBrackets", true),
                angle_all: s_str("angleBracketsMode", "generics") == "all",
            },
            bracket_bg_opacity: s_num("bracketBackgroundOpacity", 0.0, 0.0, 100.0) as u32,
            scope: s_bool("scopeBackground", true) && s_str("scopeStyle", "highlight") != "none",
            indent_line: s_str("indentStyle", "block") == "line",
            tags: s_bool("tagNames", true),
            tag_bg_opacity: s_num("tagNameBackgroundOpacity", 30.0, 0.0, 100.0) as u32,
            tag_extensions: s_str("tagNameExtensions", "html,htm,xml,xhtml,svg,vue,svelte,jsx,tsx,xaml,axaml,plist")
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
                .filter(|e| !e.is_empty())
                .collect(),
            disabled_ext: s_str("disabledExtensions", "")
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
                .filter(|e| !e.is_empty())
                .collect(),
            scope_opacity: s_num("scopeOpacity", 10.0, 1.0, 100.0) as u32,
            scope_fill: matches!(s_str("scopeStyle", "highlight").as_str(), "highlight" | "highlight+border"),
            scope_border: matches!(s_str("scopeStyle", "highlight").as_str(), "border" | "highlight+border"),
            scope_restrain: s_str("scopeStyle", "highlight") == "restrain",
            scope_border_strength: s_num("scopeBorderStrength", 70.0, 5.0, 100.0) as u32,
            scope_restrain_strength: s_num("scopeRestrainStrength", 55.0, 5.0, 100.0) as u32,
            scope_restrain_color: {
                let c = s_str("scopeRestrainColor", "#7f7f7f");
                if palette::is_hex(&c) { c[..7].to_ascii_lowercase() } else { "#7f7f7f".into() }
            },
            var_skip_types: s_bool("variablesSkipTypes", true),
            var_distinct: s_str("variablesColorMode", "distinct") == "distinct",
            kind_palettes: [
                kind("roundBracketsPalette"),
                kind("squareBracketsPalette"),
                kind("curlyBracketsPalette"),
                kind("angleBracketsPalette"),
            ],
            skip_first_level: s_bool("bracketsSkipFirstLevel", false),
            indent_ignore: s_str("indentIgnoreLinesStartingWith", "*")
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
            indent_palette: pick("indentsPalette"),
            indent_width: s_num("indentWidth", 4.0, 1.0, 16.0) as u32,
            indent_auto: s_bool("indentWidthAuto", true),
            indent_opacity: {
                // 25 (block) and 70 (line) both count as the default.
                let style_default = if s_str("indentStyle", "block") == "line" { 70.0 } else { 25.0 };
                match host::setting_number("indentOpacity").map(f64::round) {
                    Some(v) if v != 25.0 && v != 70.0 => v,
                    _ => preset_value("indentOpacity").and_then(|v| v.parse().ok()).unwrap_or(style_default),
                }
                .clamp(1.0, 100.0) as u32
            },
            indent_error,
            variables: s_bool("variables", true),
            var_palette: {
                let name = s_str("variablesPalette", "variables");
                resolve(if name == "inherit" { &base } else { &name }, &custom)
            },
            var_colors: s_num("variablesColors", 12.0, 1.0, 32.0) as usize,
            var_min_len: s_num("variablesMinLength", 2.0, 1.0, 32.0) as usize,
            var_skip_keywords: s_bool("variablesSkipKeywords", true),
            var_skip_capitalized: s_bool("variablesSkipCapitalized", true),
            var_skip_calls: s_bool("variablesSkipCalls", false),
            var_background: s_bool("variablesBackground", false),
        };
        s.fingerprint = palette::hash(&format!("{s:?}")) | 1;
        s
    }

    fn bracket_color(&self, b: &Bracket) -> String {
        match (&self.unmatched, b.partner.is_none() && !b.outside) {
            (Some(c), true) => c.clone(),
            _ => {
                let k = match b.ch {
                    '(' | ')' => 0,
                    '[' | ']' => 1,
                    '{' | '}' => 2,
                    _ => 3,
                };
                let pal = self.kind_palettes[k].as_ref().unwrap_or(&self.bracket_palette);
                color_for_depth(pal, self.colors, b.depth).to_string()
            }
        }
    }

    /// Whether a bracket gets any color (first level may be left plain).
    fn colored(&self, b: &Bracket) -> bool {
        !(self.skip_first_level && b.depth == 0 && (b.partner.is_some() || b.outside))
    }

    /// Whether `i` is in the caret's bracket pair.
    fn in_pair(&self, brackets: &[Bracket], caret: Option<usize>, i: usize) -> bool {
        match caret {
            Some(c) if self.match_caret && c < brackets.len() => c == i || brackets[c].partner == Some(i),
            _ => false,
        }
    }
}

fn deco(range: Range, fg: Option<String>, bg: Option<String>) -> StyledDecoration {
    StyledDecoration {
        range,
        style: String::new(),
        hover: None,
        after: None,
        markdown_hover: None,
        colors: Some(DecorationColors { foreground: fg, background: bg }),
    }
}

/// A cheap fingerprint of decoration items (no string formatting).
fn digest(items: &[StyledDecoration]) -> u64 {
    let mut h = 0xcbf29ce484222325u64 ^ items.len() as u64;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x100000001b3);
    };
    for i in items {
        mix(((i.range.start.line as u64) << 32) | i.range.start.character as u64);
        mix(((i.range.end.line as u64) << 32) | i.range.end.character as u64);
        if let Some(c) = &i.colors {
            mix(c.background.as_deref().map_or(0, palette::hash));
            mix(c.foreground.as_deref().map_or(1, palette::hash));
        }
        mix(i.style.len() as u64);
    }
    h
}

/// Colors for identifier occurrences after the variable filters.
fn color_words(
    settings: &Settings,
    path: &str,
    all: &[scanner::WordOccurrence],
    tag_starts: &std::collections::HashSet<(u32, u32)>,
) -> Vec<(Range, Rc<str>)> {
    // Name-only filters and colors are decided once per distinct
    // name; occurrences share the color through an Rc.
    let mut seen: HashMap<&str, Option<Rc<str>>> = HashMap::new();
    let mut colored = 0usize;
    let salt = palette::hash(path) as usize % 7;
    let mut words = Vec::with_capacity(all.len());
    for w in all {
        if (settings.var_skip_calls && w.call)
            || (settings.var_skip_types && w.typed)
            || tag_starts.contains(&(w.range.start.line, w.range.start.character))
        {
            continue;
        }
        let c = seen.entry(w.text).or_insert_with(|| {
            let t = w.text;
            let skip = t.chars().count() < settings.var_min_len
                || (settings.var_skip_keywords && KEYWORDS.contains(&t))
                || (settings.var_skip_capitalized && t.starts_with(|c: char| c.is_uppercase()))
                || t.chars().all(|c| c == '_');
            if skip {
                return None;
            }
            // In `distinct` mode names get successive golden-angle
            // hues in order of first appearance, so the parameters
            // and locals of one block all differ.
            let c = if settings.var_distinct {
                palette::distinct(colored + salt, 0.55, 0.74)
            } else {
                color_for_word(&settings.var_palette, settings.var_colors, t).to_string()
            };
            colored += 1;
            Some(Rc::from(c))
        });
        if let Some(c) = c {
            words.push((w.range, c.clone()));
        }
    }
    words
}

/// Index of a huge file: enough to scan any window of lines quickly.
///
/// The host gives each plugin call a fixed CPU budget, which one pass over a
/// file with millions of lines can exceed. So the file is lexed and indexed
/// in pieces: on open only up to the visible lines, then a few megabytes
/// more on each later event until the whole file is done.
struct Huge {
    text: String,
    lang: Lang,
    code: scanner::Bits,
    /// Bytes before this are lexed.
    lexed: usize,
    /// Byte offset of every line start.
    line_starts: Vec<u32>,
    /// Brackets open at the start of every `CHECKPOINT_LINES`-th line, for
    /// the indexed part of the file.
    checkpoints: Vec<Vec<scanner::Open>>,
    /// Brackets open where indexing stopped.
    stack: Vec<scanner::Open>,
    /// Brackets known to match nothing.
    unmatched: std::collections::HashSet<(u32, u32)>,
    indent_unit: u32,
    /// The lines whose brackets, words and indents are in the state.
    built: (u32, u32),
    /// The window was built before indexing reached it (indents only).
    pending: bool,
}

/// Most bytes indexed in one call, so a jump far into an unindexed file
/// never exceeds the host's per-call CPU budget; the rest follows on later
/// events.
const MAX_INDEX_BYTES_PER_CALL: usize = 15_000_000;

thread_local! {
    /// Bytes still allowed to be indexed in the current host call.
    static INDEX_BUDGET: std::cell::Cell<usize> = const { std::cell::Cell::new(MAX_INDEX_BYTES_PER_CALL) };
}

/// Start of a host call: the full indexing budget is available again.
fn reset_index_budget() {
    INDEX_BUDGET.with(|b| b.set(MAX_INDEX_BYTES_PER_CALL));
}
/// Bytes indexed per call after the first.
const INDEX_STEP_BYTES: usize = 3_000_000;

impl Huge {
    fn new(text: String, path: &str, settings: &Settings) -> Huge {
        let mut line_starts = vec![0u32];
        line_starts.extend(text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i as u32 + 1));
        let indent_unit = settings
            .indent_auto
            .then(|| {
                let mut end = text.len().min(1_000_000);
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                scanner::detect_indent(&text[..end])
            })
            .flatten()
            .unwrap_or(settings.indent_width);
        Huge {
            code: scanner::Bits::ones(text.len()),
            text,
            lang: Lang::for_path(path),
            lexed: 0,
            line_starts,
            checkpoints: Vec::new(),
            stack: Vec::new(),
            unmatched: Default::default(),
            indent_unit,
            built: (1, 0),
            pending: false,
        }
    }

    fn lines(&self) -> u32 {
        self.line_starts.len() as u32
    }

    fn byte(&self, line: u32) -> usize {
        self.line_starts.get(line as usize).map_or(self.text.len(), |b| *b as usize)
    }

    fn complete(&self) -> bool {
        self.checkpoints.len() as u32 * CHECKPOINT_LINES >= self.lines()
    }

    fn lex_to(&mut self, to: usize, skip: Skip) {
        if self.lexed < to {
            self.lexed = scanner::lex_range(&self.text, &self.lang, skip, &mut self.code, self.lexed, to);
        }
    }

    /// Index checkpoints until line `line` is covered and, beyond that, about
    /// `extra` more bytes. Returns whether the index just became complete.
    fn advance(&mut self, settings: &Settings, line: u32, extra: usize) -> bool {
        if self.complete() {
            return false;
        }
        let mut budget_end: Option<usize> = None;
        let begin = self.byte(self.checkpoints.len() as u32 * CHECKPOINT_LINES);
        let cap = begin + INDEX_BUDGET.with(|b| b.get());
        while !self.complete() {
            let start = self.checkpoints.len() as u32 * CHECKPOINT_LINES;
            if self.byte(start) >= cap {
                break;
            }
            if start > line {
                let end = *budget_end.get_or_insert(self.byte(start) + extra);
                if self.byte(start) >= end {
                    break;
                }
            }
            let next = (start + CHECKPOINT_LINES).min(self.lines());
            let (from, to) = (self.byte(start), self.byte(next));
            self.lex_to(to, settings.skip);
            self.checkpoints.push(self.stack.clone());
            if settings.brackets {
                let scanned = scanner::Scanned { text: &self.text, code: std::mem::take(&mut self.code) };
                let run = scanner::scan_brackets_range(&scanned, settings.kinds, from, to, start, &self.stack, false);
                self.code = scanned.code;
                self.unmatched.extend(run.unmatched);
                self.stack = run.stack;
            }
        }
        let spent = self.byte(self.checkpoints.len() as u32 * CHECKPOINT_LINES) - begin;
        INDEX_BUDGET.with(|b| b.set(b.get().saturating_sub(spent)));
        if self.complete() {
            self.unmatched.extend(self.stack.iter().map(|o| (o.line, o.col)));
            return true;
        }
        false
    }
}

/// What a file's last scan left behind.
#[derive(Default)]
struct FileState {
    /// Editor buffer version the scan was made for, when known.
    version: Option<u64>,
    brackets: Vec<Bracket>,
    /// Colored identifiers: range and color.
    words: Vec<(Range, Rc<str>)>,
    /// Indent blocks, sorted by line; turned into items only when published.
    indents: Vec<scanner::IndentBlock>,
    /// Variable and tag backgrounds when enabled.
    backgrounds: Vec<StyledDecoration>,
    /// The bracket index the caret is on.
    caret: Option<usize>,
    /// Whether the last publish already knew the host colors this file's text.
    published_marked: bool,
    /// The opening bracket of the scope around the caret.
    scope: Option<usize>,
    /// Hash of the scanned text, to skip rescans of unchanged text.
    text_hash: u64,
    /// Hash of the last published items, to skip identical publishes
    /// (each one repaints the editor and flickers).
    published: Option<u64>,
    caret_published: Option<u64>,
    /// Last caret position, to recompute the pair and scope after a rescan.
    caret_pos: Option<(u32, u32)>,
    /// Lines whose backgrounds are published in a large file.
    window: (u32, u32),
    /// Set for huge files; see `Huge`.
    huge: Option<Box<Huge>>,
    /// Per line: leading whitespace width (UTF-16) and whether it is blank.
    lines: Vec<(u32, bool, u32)>,
}

/// A fast hash of a whole text (8 bytes per step), to skip rescans.
fn text_hash(text: &str) -> u64 {
    let b = text.as_bytes();
    let mut h = 0xcbf29ce484222325u64 ^ b.len() as u64;
    let mut chunks = b.chunks_exact(8);
    for c in &mut chunks {
        h = (h ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x100000001b3).rotate_left(23);
    }
    for x in chunks.remainder() {
        h = (h ^ *x as u64).wrapping_mul(0x100000001b3);
    }
    h
}

/// Leading whitespace width, blankness and UTF-16 length of one line.
fn line_metrics(l: &str) -> (u32, bool, u32) {
    let l = l.strip_suffix('\r').unwrap_or(l);
    let b = l.as_bytes();
    let lead = b.iter().take_while(|c| **c == b' ' || **c == b'\t').count();
    let ascii = l.is_ascii();
    let len = if ascii { b.len() } else { l.encode_utf16().count() };
    let blank = if ascii { b[lead..].iter().all(u8::is_ascii_whitespace) } else { l.trim().is_empty() };
    (lead as u32, blank, len as u32)
}

impl FileState {
    fn line_info(&self, line: u32) -> Option<(u32, bool, u32)> {
        match &self.huge {
            Some(h) if line < h.lines() => {
                let (a, b) = (h.byte(line), h.byte(line + 1));
                Some(line_metrics(h.text[a..b].trim_end_matches('\n')))
            }
            Some(_) => None,
            None => self.lines.get(line as usize).copied(),
        }
    }

    fn line_count(&self) -> u32 {
        self.huge.as_ref().map_or(self.lines.len() as u32, |h| h.lines())
    }
}

#[derive(Default)]
struct RainbowThings {
    settings: Option<Settings>,
    files: HashMap<String, FileState>,
    /// Outcome of recent publishes, for the refresh report.
    report: Vec<String>,
    /// A failure was already shown as a notification.
    notified: bool,
    /// Files the host asked syntax marks for, so their text colors show.
    /// Others (languages without a syntax tree, e.g. TOML) get tinted
    /// bracket backgrounds instead.
    marked: std::collections::HashSet<String>,
}

impl RainbowThings {
    /// Settings are re-read on every scan so a changed value applies even
    /// when the host does not deliver a settings-changed event.
    fn settings(&mut self) -> Settings {
        let s = Settings::load();
        self.settings = Some(s.clone());
        s
    }

    fn current_settings(&mut self) -> Settings {
        match &self.settings {
            Some(s) => s.clone(),
            None => self.settings(),
        }
    }

    /// Scan a file into its state; false when it cannot be read.
    fn scan(&mut self, path: &str, version: Option<u64>) -> bool {
        let settings = self.settings();
        let Some(project) = host::project_of(path) else {
            host::log(LogLevel::Info, &format!("rainbow-things: {path} is outside every project"));
            return false;
        };
        let mut doc = match project.document(path) {
            Ok(d) => d,
            Err(e) => {
                host::log(LogLevel::Info, &format!("rainbow-things: cannot read {path}: {e:?}"));
                return false;
            }
        };
        let text = &doc.text;
        let hash = text_hash(text) ^ settings.fingerprint;
        let state = self.files.entry(path.to_string()).or_default();
        if state.text_hash == hash && hash != 0 {
            state.version = version.or(state.version);
            return true;
        }
        state.text_hash = hash;
        state.version = version;
        state.brackets.clear();
        state.words.clear();
        state.backgrounds.clear();
        state.indents.clear();
        state.huge = None;
        state.lines = if text.len() > HUGE_BYTES { Vec::new() } else { text.split('\n').map(line_metrics).collect() };
        let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if text.len() > settings.max_file_chars || settings.disabled_ext.contains(&ext) {
            state.caret = None;
            return true;
        }
        if text.len() > 1_000_000 {
            host::log(LogLevel::Info, &format!("rainbow-things: scanning {path} ({} bytes)", text.len()));
        }
        if text.len() > HUGE_BYTES {
            let text = std::mem::take(&mut doc.text);
            state.huge = Some(Box::new(Huge::new(text, path, &settings)));
            if state.window.1 == 0 {
                let l = state.caret_pos.map_or(0, |(l, _)| l);
                state.window = (l.saturating_sub(WINDOW_LINES), l + WINDOW_LINES);
            }
            Self::build_window(&settings, state, path);
            host::log(LogLevel::Info, &format!("rainbow-things: huge file ready: {path}"));
            return true;
        }
        let scanned = scanner::scan(text, &Lang::for_path(path), settings.skip);
        if settings.brackets {
            state.brackets = scanner::scan_brackets_in(&scanned, settings.kinds);
        }
        if state.window.1 == 0 {
            let l = state.caret_pos.map_or(0, |(l, _)| l);
            state.window = (l.saturating_sub(WINDOW_LINES), l + WINDOW_LINES);
        }
        // Bracket indices change with the text: recompute from the caret.
        match state.caret_pos {
            Some((l, c)) => {
                state.caret = scanner::bracket_at(&state.brackets, l, c);
                state.scope = scanner::scope_at(&state.brackets, l, c);
            }
            None => {
                state.caret = None;
                state.scope = None;
            }
        }
        if settings.indents {
            let unit = settings.indent_auto.then(|| scanner::detect_indent(text)).flatten().unwrap_or(settings.indent_width);
            state.indents = scanner::scan_indents_from(text, unit, 0, &settings.indent_ignore);
        }
        let tag_words: Vec<(Range, Rc<str>)> = if settings.brackets && settings.tags && settings.tag_extensions.contains(&ext) {
            scanner::scan_tags(text)
                .into_iter()
                .map(|t| (t.range, Rc::from(color_for_depth(&settings.bracket_palette, settings.colors, t.depth))))
                .collect()
        } else {
            Vec::new()
        };
        let tag_starts: std::collections::HashSet<(u32, u32)> =
            tag_words.iter().map(|(r, _)| (r.start.line, r.start.character)).collect();
        if settings.variables {
            let words = color_words(&settings, path, &scanner::scan_words_in(&scanned), &tag_starts).into_iter();
            if settings.var_background {
                state.backgrounds.extend(words.map(|(r, c)| deco(r, None, Some(with_alpha(&c, 30)))));
            } else {
                state.words = words.collect();
            }
        }
        if settings.tag_bg_opacity > 0 {
            // The editor's markup highlighting wins over plugin text colors
            // for tag names, so the depth color is also shown as a tint.
            state.backgrounds.extend(tag_words.iter().map(|(r, c)| deco(*r, Some(c.to_string()), Some(with_alpha(c, settings.tag_bg_opacity)))));
        }
        state.words.extend(tag_words);
        // Sorted, so syntax-mark requests binary-search their ranges.
        state.words.sort_by_key(|(r, _)| (r.start.line, r.start.character));
        true
    }

    /// Huge mode: brackets, words and indents for the window's lines only.
    fn build_window(settings: &Settings, state: &mut FileState, path: &str) {
        let Some(h) = state.huge.as_mut() else { return };
        let n = h.lines();
        let (lo, hi) = state.window;
        let target = hi.min(n.saturating_sub(1));
        h.advance(settings, target, 0);
        let indexed = h.checkpoints.len() as u32 * CHECKPOINT_LINES;
        // Not indexed up to here yet: indents only (they need no lexing);
        // the rest appears once indexing catches up.
        let ready = indexed > hi.min(n.saturating_sub(1)) || h.complete();
        h.pending = !ready;
        if ready {
            h.lex_to(h.byte((hi + 1).min(n)), settings.skip);
        }
        let first = (lo / CHECKPOINT_LINES).min(h.checkpoints.len().saturating_sub(1) as u32);
        let a = first * CHECKPOINT_LINES;
        let b = (hi + 1).min(n);
        h.built = (a, b);
        let (from, to) = (h.byte(a), h.byte(b));
        let scanned = scanner::Scanned { text: &h.text, code: std::mem::take(&mut h.code) };
        state.brackets.clear();
        state.indents.clear();
        state.words.clear();
        state.backgrounds.clear();
        if !ready {
            if settings.indents {
                state.indents = scanner::scan_indents_from(&h.text[from..to], h.indent_unit, a, &settings.indent_ignore);
            }
            h.code = scanned.code;
            state.caret = None;
            state.scope = None;
            return;
        }
        if settings.brackets {
            let open = h.checkpoints.get(first as usize).map_or(&[][..], |c| &c[..]);
            let mut run = scanner::scan_brackets_range(&scanned, settings.kinds, from, to, a, open, true);
            for br in &mut run.brackets {
                // Still open at the window's end, but closed further down.
                // Until the whole file is indexed it is assumed to close.
                if br.partner.is_none() && !br.outside && matches!(br.ch, '(' | '[' | '{' | '<') {
                    br.outside = !h.complete() || !h.unmatched.contains(&(br.range.start.line, br.range.start.character));
                }
            }
            state.brackets = run.brackets;
        }
        if settings.indents {
            state.indents = scanner::scan_indents_from(&h.text[from..to], h.indent_unit, a, &settings.indent_ignore);
        }
        if settings.variables {
            let words = scanner::scan_words_range(&scanned, from, to, a);
            let words = color_words(settings, path, &words, &Default::default());
            if settings.var_background {
                state.backgrounds.extend(words.into_iter().map(|(r, c)| deco(r, None, Some(with_alpha(&c, 30)))));
            } else {
                state.words = words;
            }
        }
        h.code = scanned.code;
        match state.caret_pos {
            Some((l, c)) => {
                state.caret = scanner::bracket_at(&state.brackets, l, c);
                state.scope = scanner::scope_at(&state.brackets, l, c);
            }
            None => {
                state.caret = None;
                state.scope = None;
            }
        }
    }

    /// Static background items: everything that does not follow the caret.
    fn styled_items(settings: &Settings, state: &FileState, marked: bool, forced: bool) -> Vec<StyledDecoration> {
        let bracket_items = settings.brackets
            && (settings.bracket_bg_opacity > 0 || (!marked && (settings.fallback_opacity > 0 || forced)));
        let total = state.backgrounds.len() + state.indents.len() + if bracket_items { state.brackets.len() } else { 0 };
        // Large files: the editor slows down with tens of thousands of
        // backgrounds, so only lines around the caret get them. The window
        // is applied before any item is built or cloned.
        let window = (total > WINDOW_THRESHOLD).then_some(state.window);
        let mut items = Self::all_static(settings, state, marked, forced, window);
        items.truncate(MAX_ITEMS - 16);
        items
    }

    fn all_static(
        settings: &Settings,
        state: &FileState,
        marked: bool,
        forced: bool,
        window: Option<(u32, u32)>,
    ) -> Vec<StyledDecoration> {
        let inside = |r: &Range| window.map_or(true, |(lo, hi)| r.end.line >= lo && r.start.line <= hi);
        let mut items = Vec::new();
        if settings.brackets {
            let from = window.map_or(0, |(lo, _)| state.brackets.partition_point(|b| b.range.start.line < lo));
            for b in &state.brackets[from..] {
                if window.is_some_and(|(_, hi)| b.range.start.line > hi) {
                    break;
                }
                if !inside(&b.range) || !settings.colored(b) {
                    continue;
                }
                let color = settings.bracket_color(b);
                if settings.bracket_bg_opacity > 0 {
                    items.push(deco(b.range, Some(color.clone()), Some(with_alpha(&color, settings.bracket_bg_opacity))));
                } else if !marked && (settings.fallback_opacity > 0 || forced) {
                    let bg = with_alpha(&color, if forced { settings.forced_tint } else { settings.fallback_opacity });
                    items.push(deco(b.range, Some(color), Some(bg)));
                }
            }
        }
        let from = window.map_or(0, |(lo, _)| state.indents.partition_point(|b| b.range.start.line < lo));
        for b in &state.indents[from..] {
            if window.is_some_and(|(_, hi)| b.range.start.line > hi) {
                break;
            }
            items.push(Self::indent_item(settings, b));
        }
        items.extend(state.backgrounds.iter().filter(|i| inside(&i.range)).cloned());
        items
    }

    fn indent_item(settings: &Settings, b: &scanner::IndentBlock) -> StyledDecoration {
        let bg = match (&settings.indent_error, b.partial) {
            (Some(err), true) => with_alpha(err, settings.indent_opacity.max(40)),
            _ => with_alpha(color_for_depth(&settings.indent_palette, settings.colors, b.level), settings.indent_opacity),
        };
        let mut range = b.range;
        if settings.indent_line && !b.partial {
            range.end = openidea_plugin::Position::new(range.start.line, range.start.character + 1);
        }
        deco(range, None, Some(bg))
    }

    /// A border around the scope: the pair gets a strong tint, a bar runs down
    /// the scope's column on every inner line, and both bracket lines are
    /// underlined (decorations have no box style).
    fn border_items(
        settings: &Settings,
        state: &FileState,
        open: &scanner::Bracket,
        close: &scanner::Bracket,
        color: &str,
        items: &mut Vec<StyledDecoration>,
    ) {
        let strong = with_alpha(color, settings.scope_border_strength);
        for b in [open, close] {
            let mut item = deco(b.range, None, Some(strong.clone()));
            item.style = "underline".into();
            items.push(item);
        }
        let (top, bottom) = (open.range.start.line, close.range.start.line);
        if bottom <= top + 1 {
            return;
        }
        let close_lead = state.line_info(bottom).map_or(0, |l| l.0);
        let col = close_lead.min(open.range.start.character);
        for line in top + 1..bottom {
            let Some((lead, blank, _)) = state.line_info(line) else { break };
            if blank || lead <= col {
                continue;
            }
            let start = openidea_plugin::Position::new(line, col);
            let end = openidea_plugin::Position::new(line, col + 1);
            items.push(deco(Range { start, end }, None, Some(strong.clone())));
        }
    }

    /// Items that follow the caret: its bracket pair and the scope around it.
    fn caret_items(settings: &Settings, state: &FileState) -> Vec<StyledDecoration> {
        let mut items = Vec::new();
        if !settings.brackets {
            return items;
        }
        if settings.scope {
            if let Some(o) = state.scope {
                let b = &state.brackets[o];
                if let Some(p) = b.partner {
                    let color = settings.bracket_color(b);
                    let close = &state.brackets[p];
                    let range = Range { start: b.range.end, end: close.range.start };
                    if settings.scope_fill && range.start != range.end {
                        items.push(deco(range, None, Some(with_alpha(&color, settings.scope_opacity))));
                    }
                    if settings.scope_border {
                        Self::border_items(settings, state, b, close, &color, &mut items);
                    }
                    if settings.scope_restrain {
                        // Dim everything outside the scope, like Rainbow Brackets' restrain.
                        let fg = with_alpha(&settings.scope_restrain_color, settings.scope_restrain_strength);
                        let last = state.line_count().saturating_sub(1);
                        let end = openidea_plugin::Position::new(last, state.line_info(last).map_or(0, |l| l.2));
                        let zero = openidea_plugin::Position::new(0, 0);
                        for r in [Range { start: zero, end: b.range.start }, Range { start: close.range.end, end }] {
                            if r.start != r.end {
                                let mut item = deco(r, Some(fg.clone()), None);
                                item.style = "muted".into();
                                items.push(item);
                            }
                        }
                    }
                }
            }
        }
        if let Some(c) = state.caret.filter(|_| settings.match_caret) {
            let pair = [Some(c), state.brackets.get(c).and_then(|b| b.partner)];
            for b in pair.into_iter().flatten().filter_map(|i| state.brackets.get(i)) {
                let color = settings.bracket_color(b);
                let bg = if settings.match_inverse { color.clone() } else { with_alpha(&color, settings.match_tint) };
                // The editor's own matching-bracket background sits on top of
                // ours, so an underline in the bracket color marks the pair too.
                let mut item = deco(b.range, Some(Self::pair_text(settings, &color)), Some(bg));
                item.style = "underline".into();
                items.push(item);
            }
        }
        items
    }

    fn publish_caret(&mut self, path: &str) {
        let settings = self.current_settings();
        let Some(state) = self.files.get_mut(path) else { return };
        let items = Self::caret_items(&settings, state);
        let digest = digest(&items);
        if state.caret_published == Some(digest) {
            return;
        }
        match host::set_styled_decorations(path, CARET_SET, &items) {
            Ok(()) => state.caret_published = Some(digest),
            Err(e) => {
                state.caret_published = None;
                host::log(LogLevel::Warn, &format!("rainbow-things: caret set for {path} failed: {e:?}"));
            }
        }
    }

    /// Text color of the caret pair: the configured one, or black/white for contrast.
    fn pair_text(settings: &Settings, color: &str) -> String {
        if !settings.match_inverse {
            return color.to_string();
        }
        settings.match_text.clone().unwrap_or_else(|| contrast_text(color).into())
    }

    fn publish(&mut self, path: &str) {
        let settings = self.current_settings();
        let Some(state) = self.files.get(path) else { return };
        let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        // Huge files get no syntax marks (the host turns code insight off),
        // so their brackets are always shown as tints.
        let forced = settings.bg_extensions.iter().any(|e| e == "*" || *e == ext)
            || self.files.get(path).is_some_and(|s| s.huge.is_some());
        let marked = self.marked.contains(path) && !forced;
        let items = Self::styled_items(&settings, state, marked, forced);
        let n = items.len();
        let digest = digest(&items);
        if state.published == Some(digest) {
            return;
        }
        match host::set_styled_decorations(path, SET, &items) {
            Ok(()) => {
                if let Some(state) = self.files.get_mut(path) {
                    state.published_marked = self.marked.contains(path);
                    state.published = Some(digest);
                }
                self.report.push(format!("{n} ok"))
            }
            Err(e) => {
                let msg = format!("{path}: {n} items failed: {e:?}");
                host::log(LogLevel::Warn, &format!("rainbow-things: {msg}"));
                if !self.notified {
                    self.notified = true;
                    host::notify(NotificationLevel::Warning, "Rainbow Things", &msg);
                }
                self.report.push(format!("FAILED {msg}"));
            }
        }
        if self.report.len() > 64 {
            self.report.drain(..32);
        }
    }

    fn render(&mut self, path: &str) {
        if self.scan(path, None) {
            self.publish(path);
            self.publish_caret(path);
        }
    }

    /// Re-publish when the caret settles on a different bracket.
    fn caret_moved(&mut self, path: &str, line: u32, col: u32) {
        let settings = self.current_settings();
        let huge = self.files.get(path).is_some_and(|s| s.huge.is_some());
        if !huge && (!settings.brackets || !(settings.match_caret || settings.scope)) {
            return;
        }
        if !self.files.contains_key(path) {
            self.render(path);
        }
        let Some(state) = self.files.get_mut(path) else { return };
        state.caret_pos = Some((line, col));
        let mut rebuilt = false;
        if let Some(h) = &state.huge {
            let (a, b) = h.built;
            let quarter = WINDOW_LINES / 2;
            if line < a + quarter && a > 0 || line + quarter > b {
                state.window = (line.saturating_sub(WINDOW_LINES), line + WINDOW_LINES);
                Self::build_window(&settings, state, path);
                rebuilt = true;
            }
        }
        let now = scanner::bracket_at(&state.brackets, line, col);
        let scope = scanner::scope_at(&state.brackets, line, col);
        if !rebuilt && now == state.caret && scope == state.scope && state.published_marked == self.marked.contains(path) {
            return;
        }
        let (lo, hi) = state.window;
        let quarter = WINDOW_LINES / 2;
        let shift = line < lo + quarter && lo > 0 || line + quarter > hi;
        if shift || hi == 0 {
            state.window = (line.saturating_sub(WINDOW_LINES), line + WINDOW_LINES);
        }
        let remark = shift || rebuilt || state.published_marked != self.marked.contains(path);
        state.caret = now;
        state.scope = scope;
        if remark {
            self.publish(path);
        }
        self.publish_caret(path);
    }

    /// Text-color marks inside the requested ranges.
    fn marks(&mut self, path: &str, version: u64, ranges: &[Range]) -> Vec<SyntaxMark> {
        let fresh = self.files.get(path).is_some_and(|s| s.version == Some(version));
        if !fresh && !self.scan(path, Some(version)) {
            return Vec::new();
        }
        // No styled publish here: changing the editor while the host waits
        // for these marks makes it drop them as stale. The fallback
        // backgrounds go away at the next caret move or edit instead.
        self.marked.insert(path.to_string());
        let settings = self.current_settings();
        if let (Some(state), Some(q)) = (self.files.get_mut(path), ranges.first()) {
            if let Some(h) = &state.huge {
                let (a, b) = h.built;
                let last = ranges.iter().map(|r| r.end.line).max().unwrap_or(q.end.line);
                if q.start.line < a || last >= b {
                    let mid = (q.start.line + last) / 2;
                    state.window = (mid.saturating_sub(WINDOW_LINES), mid + WINDOW_LINES);
                    Self::build_window(&settings, state, path);
                }
            }
        }
        let Some(state) = self.files.get(path) else { return Vec::new() };
        let key = |r: &Range| (r.start.line, r.start.character);
        let end = |r: &Range| (r.end.line, r.end.character);
        let mark = |range: Range, color: &str| {
            SyntaxMark::colored(range, color.to_string(), darken(color, settings.light_darken))
        };
        // Both lists are sorted by start: only the slice inside each
        // requested range is visited (visible lines, not the whole file).
        let mut out = Vec::new();
        for q in ranges {
            let (lo, hi) = (key(q), end(q));
            let from = state.brackets.partition_point(|b| key(&b.range) < lo);
            for (i, b) in state.brackets.iter().enumerate().skip(from) {
                if key(&b.range) > hi {
                    break;
                }
                if end(&b.range) > hi || (!settings.colored(b) && !settings.in_pair(&state.brackets, state.caret, i)) {
                    continue;
                }
                let color = settings.bracket_color(b);
                if settings.in_pair(&state.brackets, state.caret, i) {
                    let text = Self::pair_text(&settings, &color);
                    out.push(SyntaxMark::colored(b.range, text.clone(), text));
                } else {
                    out.push(mark(b.range, &color));
                }
            }
            let from = state.words.partition_point(|(r, _)| key(r) < lo);
            for (r, c) in &state.words[from..] {
                if key(r) > hi {
                    break;
                }
                if end(r) <= hi {
                    out.push(mark(*r, c));
                }
            }
        }
        out.truncate(MAX_ITEMS);
        out
    }

    fn render_open(&mut self) {
        let paths: Vec<String> = match host::open_editors() {
            Ok(editors) => editors.into_iter().map(|e| e.path).collect(),
            Err(_) => return,
        };
        for path in &paths {
            self.render(path);
        }
    }

    fn resolve(project: Option<&str>, path: &str) -> String {
        match project.filter(|_| !path.starts_with('/')) {
            Some(root) => format!("{}/{}", root.trim_end_matches('/'), path),
            None => path.to_string(),
        }
    }
}

/// `{path, line, col, settled}` of a caret-moved event.
fn parse_caret(data: &str) -> Option<(String, u32, u32, bool)> {
    let v: serde_json::Value = serde_json::from_str(data).ok()?;
    Some((
        v.get("path")?.as_str()?.to_string(),
        v.get("line")?.as_u64()? as u32,
        v.get("col")?.as_u64()? as u32,
        v.get("settled").and_then(|s| s.as_bool()).unwrap_or(true),
    ))
}

impl SyntaxDecorations for RainbowThings {
    fn syntax_decorations(&mut self, request: &SyntaxDecorationRequest) -> Vec<SyntaxMark> {
        reset_index_budget();
        let doc = &request.document;
        self.marks(&doc.path, doc.version, &request.ranges)
    }
}

impl Plugin for RainbowThings {
    fn activate(&mut self, _ctx: &openidea_plugin::Context) -> Result<(), Error> {
        reset_index_budget();
        self.settings = Some(Settings::load());
        let events = host::subscribe(EventKind::FileOpened).is_ok();
        let _ = host::subscribe(EventKind::FileClosed);
        let _ = host::subscribe(EventKind::SettingsChanged);
        let _ = host::subscribe(EventKind::CaretMoved);
        let _ = host::subscribe(EventKind::EditorFocused);
        let _ = host::subscribe_paths("document-changed", &["**/*"]);
        // Ticks keep indexing huge files while the editor is idle.
        if events {
            let _ = host::subscribe(EventKind::Scheduled);
        }
        self.render_open();
        Ok(())
    }

    fn deactivate(&mut self) {
        let _ = host::clear_decorations(SET);
        let _ = host::clear_decorations(CARET_SET);
        self.files.clear();
    }

    fn run_command(&mut self, id: &str, ctx: &Invocation, _arg: Option<&str>) -> Result<Option<String>, Error> {
        reset_index_budget();
        match id {
            "refresh" => {
                self.report.clear();
                match ctx.editor() {
                    Some(editor) => self.render(&editor.path()),
                    None => self.render_open(),
                }
                if let Some(fail) = self.report.iter().rev().find(|r| r.starts_with("FAILED")) {
                    return Ok(Some(format!("Rainbow Things: {fail}")));
                }
                Ok(Some("Rainbow Things refreshed.".into()))
            }
            "refresh-all" => {
                self.render_open();
                Ok(Some("Rainbow Things refreshed all editors.".into()))
            }
            "palettes" => Ok(Some(format!(
                "Palettes: {}, custom",
                palette::names().collect::<Vec<_>>().join(", ")
            ))),
            _ => Err(Error::NotFound(id.into())),
        }
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        reset_index_budget();
        self.handle(events, ctx);
        self.continue_indexing();
    }
}

impl RainbowThings {
    /// Index a piece more of each huge file; once one is fully indexed its
    /// window is rebuilt, so brackets that never close get the error color.
    fn continue_indexing(&mut self) {
        let settings = self.current_settings();
        let mut done = Vec::new();
        for (path, st) in self.files.iter_mut() {
            if let Some(h) = st.huge.as_mut() {
                let finished = h.advance(&settings, 0, INDEX_STEP_BYTES);
                let caught_up = h.pending && h.checkpoints.len() as u32 * CHECKPOINT_LINES > st.window.1.min(h.lines().saturating_sub(1));
                if finished || caught_up {
                    Self::build_window(&settings, st, path);
                    done.push(path.clone());
                }
            }
        }
        for path in done {
            self.publish(&path);
            self.publish_caret(&path);
        }
    }

    fn handle(&mut self, events: &[Event], ctx: &Invocation) {
        // A reactivated plugin (after idle reclaim) has no caret yet: take
        // it from the focused editor, so a huge file's window is built where
        // the user is, not at the top.
        if let Some(ed) = ctx.editor() {
            let path = ed.path();
            if let Some(r) = ed.selections().ok().and_then(|s| s.into_iter().next()) {
                let st = self.files.entry(path).or_default();
                if st.caret_pos.is_none() {
                    st.caret_pos = Some((r.start.line, r.start.character));
                    let l = r.start.line;
                    st.window = (l.saturating_sub(WINDOW_LINES), l + WINDOW_LINES);
                }
            }
        }
        for event in events {
            match event {
                Event::FileOpened(path) => {
                    // A reopened editor starts without our decorations:
                    // forget what was published so it is sent again.
                    if let Some(st) = self.files.get_mut(path.as_str()) {
                        st.published = None;
                        st.caret_published = None;
                    }
                    self.render(path);
                    // The caret may already sit on a bracket (opened at a line).
                    if let Some(editor) = ctx.editor().filter(|e| e.path() == *path) {
                        if let Some(r) = editor.selections().ok().and_then(|s| s.into_iter().next()) {
                            self.caret_moved(path, r.start.line, r.start.character);
                        }
                    }
                }
                Event::DocumentChanged(change) => {
                    let path = Self::resolve(change.project.as_deref(), &change.path);
                    self.render(&path);
                }
                Event::Other { kind, .. } if kind == "settings-changed" => {
                    self.settings = Some(Settings::load());
                    self.files.clear();
                    self.render_open();
                }
                Event::Other { kind, data } if kind == "caret-moved" => {
                    if let Some((path, line, col, _)) = parse_caret(data) {
                        self.caret_moved(&path, line, col);
                    }
                }
                Event::EditorFocused(Some(path)) => {
                    if let Some(st) = self.files.get_mut(path.as_str()) {
                        st.published = None;
                        st.caret_published = None;
                    }
                    self.render(path);
                }
                Event::Other { kind, data } if kind == "file-closed" => {
                    self.files.remove(data.trim_matches('"'));
                }
                _ => {}
            }
        }
    }
}

openidea_plugin::register_plugin!(RainbowThings, syntax_decorations);

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;
    use openidea_plugin::syntax_decorations::SyntaxDocument;
    use openidea_plugin::Position;
    use scanner::{scan_brackets, scan_indents, scan_words};

    const ROOT: &str = "/project";

    fn install_and_activate() -> (MockHost, RainbowThings) {
        let mock = MockHost::install().with_capabilities(&["project.read", "editor.read", "events"]);
        mock.add_project(ROOT);
        // Most tests check text colors; backgrounds only where a test asks.
        mock.set_setting("bracketBackgroundExtensions", "\"py,pyi,pyw\"");
        mock.set_setting("preset", "\"none\"");
        let mut plugin = RainbowThings::default();
        plugin.activate(&mock.context("hwajin.rainbow-things")).unwrap();
        (mock, plugin)
    }

    fn all_styled(mock: &MockHost, path: &str) -> Vec<StyledDecoration> {
        let all = mock.styled_decorations();
        let mut v = all.get(&(CARET_SET.to_string(), path.to_string())).cloned().unwrap_or_default();
        v.extend(all.get(&(SET.to_string(), path.to_string())).cloned().unwrap_or_default());
        v
    }

    /// Styled items that paint a background (not the text-color fallback).
    fn styled(mock: &MockHost, path: &str) -> Vec<StyledDecoration> {
        all_styled(mock, path).into_iter().filter(|i| i.colors.as_ref().is_some_and(|c| c.background.is_some())).collect()
    }

    #[test]
    fn python_brackets_get_backgrounds() {
        let (mock, mut plugin) = install_and_activate();
        let path = open(&mock, &mut plugin, "a.py", "f(x)");
        assert_eq!(styled(&mock, &path).len(), 2, "the editor overrides Python bracket text colors");
    }

    #[test]
    fn styled_text_fallback_for_tree_less_languages() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("fallbackBackgroundOpacity", "35");
        let path = open(&mock, &mut plugin, "a.toml", "a = [1, [2]]");
        let pal = default_palette();
        let bg: Vec<_> = styled(&mock, &path).into_iter().filter_map(|i| i.colors.and_then(|c| c.background)).collect();
        let t = |c: &str| with_alpha(c, 35);
        assert_eq!(bg, [t(&pal[0]), t(&pal[1]), t(&pal[1]), t(&pal[0])]);
        marks(&mut plugin, &path, 1);
        caret(&mock, &mut plugin, &path, 0, 0);
        assert!(styled(&mock, &path).is_empty(), "text colors replace the fallback once the host asks");
    }

    fn default_palette() -> Vec<String> {
        resolve(DEFAULT_PALETTE, "")
    }

    fn open(mock: &MockHost, plugin: &mut RainbowThings, name: &str, text: &str) -> String {
        let path = format!("{ROOT}/{name}");
        mock.open_editor(&path, "rust", text, &[]);
        plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
        if !name.ends_with(".toml") {
            marks(plugin, &path, 1);
            plugin.render(&path);
        }
        path
    }

    fn caret(mock: &MockHost, plugin: &mut RainbowThings, path: &str, line: u32, col: u32) {
        let data = format!("{{\"path\":\"{path}\",\"line\":{line},\"col\":{col},\"settled\":true}}");
        plugin.handle_events(&[Event::Other { kind: "caret-moved".into(), data }], &mock.invocation());
    }

    /// Syntax marks for the whole document, as the host would ask.
    fn marks(plugin: &mut RainbowThings, path: &str, version: u64) -> Vec<SyntaxMark> {
        let request = SyntaxDecorationRequest {
            document: SyntaxDocument { path: path.into(), language: "rust".into(), version },
            ranges: vec![Range { start: Position::new(0, 0), end: Position::new(1_000, 0) }],
            nodes: Vec::new(),
        };
        plugin.syntax_decorations(&request)
    }

    fn dark(m: &SyntaxMark) -> &str {
        &m.foreground.as_ref().unwrap().dark
    }

    #[test]
    fn bracket_depths() {
        let out = scan_brackets("a(b[c])d(e)");
        let depths: Vec<usize> = out.iter().map(|b| b.depth).collect();
        let starts: Vec<u32> = out.iter().map(|b| b.range.start.character).collect();
        assert_eq!(depths, [0, 1, 1, 0, 0, 0]);
        assert_eq!(starts, [1, 3, 5, 6, 8, 10]);
        assert_eq!(out[0].partner, Some(3));
        assert_eq!(out[1].partner, Some(2));
    }

    #[test]
    fn brackets_skip_strings_and_comments() {
        let out = scan_brackets("// (\n\"[\"\n'{'\n/* } */");
        assert!(out.is_empty(), "brackets inside strings/comments must be skipped: {out:?}");
    }

    #[test]
    fn rust_lifetimes_are_not_strings() {
        let s = scanner::scan("fn f<'a>(x: &'a str) -> [u8; 2] { 'b' }", &Lang::for_path("a.rs"), Skip::default());
        let chars: String = scanner::scan_brackets_in(&s, Kinds::default()).iter().map(|b| b.ch).collect();
        assert_eq!(chars, "<>()[]{}");
    }

    #[test]
    fn language_comment_rules() {
        let n = |path: &str, text: &str| {
            let s = scanner::scan(text, &Lang::for_path(path), Skip::default());
            scanner::scan_brackets_in(&s, Kinds::default()).len()
        };
        assert_eq!(n("a.py", "x = (1) # (\n"), 2);
        assert_eq!(n("a.sql", "select (1) -- (\n"), 2);
        assert_eq!(n("a.lua", "f(1) --[[ ( ]]\n"), 2);
        assert_eq!(n("a.html", "<!-- ( --><b>(x)</b>"), 2);
        assert_eq!(n("a.clj", "(defn f [x] x) ; (\n"), 4);
        assert_eq!(n("a.hs", "f (x) {- ( -}"), 2);
        assert_eq!(n("Makefile", "a: $(b) # (\n"), 2);
        assert_eq!(n("a.ml", "f (x) (* ( *)"), 2);
    }

    #[test]
    fn bracket_kinds_can_be_disabled() {
        let s = scanner::scan("a(b[c]{d})", &Lang::C_LIKE, Skip::default());
        let kinds = Kinds { square: false, curly: false, ..Kinds::default() };
        assert_eq!(scanner::scan_brackets_in(&s, kinds).len(), 2);
    }

    #[test]
    fn angle_all_mode_colors_comparisons() {
        let s = scanner::scan("a < b > c", &Lang::C_LIKE, Skip::default());
        let all = Kinds { angle_all: true, ..Kinds::default() };
        assert_eq!(scanner::scan_brackets_in(&s, all).len(), 2);
        assert_eq!(scanner::scan_brackets_in(&s, Kinds::default()).len(), 0);
    }

    #[test]
    fn escaped_quote_does_not_open_string() {
        assert_eq!(scan_brackets("s = \"a\\\"(b)\"").len(), 0);
        let out = scan_brackets("f(\"\")");
        assert_eq!(out.iter().map(|b| b.range.start.character).collect::<Vec<_>>(), [1, 4]);
    }

    #[test]
    fn unmatched_close_gets_inner_depth() {
        let out = scan_brackets(")");
        assert_eq!((out[0].depth, out[0].partner), (0, None));
        let out = scan_brackets("(]");
        assert_eq!(out.iter().map(|b| b.depth).collect::<Vec<_>>(), [0, 0]);
    }

    #[test]
    fn angle_brackets_only_for_generics() {
        let out = scan_brackets("if a < b && c > d { x -> y; z => w; 1 << 2 }");
        assert_eq!(out.len(), 2, "only braces expected: {out:?}");
        let out = scan_brackets("Vec<Option<u8>>");
        assert_eq!(out.iter().map(|b| b.depth).collect::<Vec<_>>(), [0, 1, 1, 0]);
        assert_eq!(scan_brackets("(a<b)").last().map(|b| b.depth), Some(0));
    }

    #[test]
    fn bracket_at_caret() {
        let out = scan_brackets("f(x)");
        assert_eq!(scanner::bracket_at(&out, 0, 1), Some(0));
        assert_eq!(scanner::bracket_at(&out, 0, 4), Some(1));
        assert_eq!(scanner::bracket_at(&out, 0, 0), None);
    }

    #[test]
    fn indent_blocks() {
        let out = scan_indents("a\n  b\n    c\n\td\n\t\te", 2);
        let levels: Vec<(u32, u32, u32, usize)> = out
            .iter()
            .map(|b| (b.range.start.line, b.range.start.character, b.range.end.character, b.level))
            .collect();
        assert_eq!(levels, [(1, 0, 2, 0), (2, 0, 2, 0), (2, 2, 4, 1), (3, 0, 1, 0), (4, 0, 1, 0), (4, 1, 2, 1)]);
    }

    #[test]
    fn partial_space_run_is_flagged() {
        let out = scan_indents("   a", 2);
        let blocks: Vec<_> =
            out.iter().map(|b| (b.range.start.character, b.range.end.character, b.level, b.partial)).collect();
        assert_eq!(blocks, [(0, 2, 0, false), (2, 3, 1, true)]);
    }

    #[test]
    fn detects_indent_unit() {
        assert_eq!(scanner::detect_indent("a\n  b\n    c\n  d"), Some(2));
        assert_eq!(scanner::detect_indent("a\n    b\n        c"), Some(4));
        assert_eq!(scanner::detect_indent("plain"), None);
    }

    #[test]
    fn two_space_files_have_no_indent_errors() {
        let (mock, mut plugin) = install_and_activate();
        let path = open(&mock, &mut plugin, "a.rs", "f {\n  g {\n    h\n  }\n}");
        let err = with_alpha("#ff1744", 40);
        assert!(styled(&mock, &path).iter().all(|i| i.colors.as_ref().unwrap().background.as_deref() != Some(err.as_str())));
    }

    #[test]
    fn no_indent_no_blocks() {
        assert!(scan_indents("plain text\nno leading whitespace", 4).is_empty());
        assert!(scan_indents("", 4).is_empty());
        assert!(scan_indents("    \n", 4).is_empty(), "blank lines get no blocks");
    }

    #[test]
    fn word_occurrences() {
        let out = scan_words("let foo = bar + foo; // nope\ns = \"not a word\";");
        let texts: Vec<&str> = out.iter().map(|w| w.text).collect();
        assert_eq!(texts, ["let", "foo", "bar", "foo", "s"]);
        let foo: Vec<(u32, u32)> =
            out.iter().filter(|w| w.text == "foo").map(|w| (w.range.start.character, w.range.end.character)).collect();
        assert_eq!(foo, [(4, 7), (16, 19)]);
        assert!(scan_words("call(x)")[0].call);
    }

    #[test]
    fn unicode_words_use_utf16_columns() {
        let out = scan_words("let 😀aa = 1;");
        assert_eq!(out[0].text, "let");
        assert_eq!((out[1].range.start.character, out[1].range.end.character), (6, 8));
    }

    #[test]
    fn palettes() {
        let c = default_palette();
        assert_eq!(c[0], "#ffd700", "Rainbow Brackets gold first");
        assert_eq!(color_for_depth(&c, 6, 6), c[0]);
        assert_eq!(color_for_depth(&c, 6, 7), c[1]);
        assert_eq!(color_for_word(&c, 6, "foo"), color_for_word(&c, 6, "foo"));
        assert_eq!(resolve("nope", ""), resolve("classic", ""));
        assert_eq!(resolve("custom", "#112233, bad,#AABBCCDD"), ["#112233", "#aabbcc"]);
        assert_eq!(resolve("custom", ""), resolve("classic", ""), "empty custom falls back");
        for (name, colors) in palette::PALETTES {
            assert!(colors.iter().all(|c| is_hex(c)), "{name} has an invalid color");
        }
        assert_eq!(with_alpha("#ff0000", 100), "#ff0000ff");
        assert_eq!(contrast_text("#ffd700"), "#1e1e1e");
        assert_eq!(contrast_text("#1565c0"), "#ffffff");
        assert_eq!(darken("#ffffff", 50), "#808080");
        assert_eq!(darken("#ffd700", 0), "#ffd700");
    }

    #[test]
    fn syntax_marks_color_brackets_and_variables() {
        let (mock, mut plugin) = install_and_activate();
        let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let xy = (1);\n}");
        let m = marks(&mut plugin, &path, 1);
        let pal = default_palette();
        let brackets: Vec<_> = m.iter().filter(|m| m.range.end.character - m.range.start.character == 1).collect();
        assert_eq!(brackets.len(), 6);
        assert_eq!(dark(brackets[0]), pal[0]);
        assert_eq!(dark(brackets[3]), pal[1], "inner ( is one level deeper");
        assert!(brackets[0].foreground.as_ref().unwrap().light != pal[0], "light themes get a darker shade");
        let words: Vec<_> = m.iter().filter(|m| m.range.end.character - m.range.start.character > 1).collect();
        let starts: Vec<_> = words.iter().map(|w| (w.range.start.line, w.range.start.character)).collect();
        assert_eq!(starts, [(0, 3), (1, 8)], "main and xy; keywords skipped");
    }

    #[test]
    fn syntax_marks_stay_inside_requested_ranges() {
        let (mock, mut plugin) = install_and_activate();
        let path = open(&mock, &mut plugin, "a.rs", "f(a)\ng(b)\nh(c)");
        let request = SyntaxDecorationRequest {
            document: SyntaxDocument { path: path.clone(), language: "rust".into(), version: 1 },
            ranges: vec![Range { start: Position::new(1, 0), end: Position::new(1, 4) }],
            nodes: Vec::new(),
        };
        let m = plugin.syntax_decorations(&request);
        assert_eq!(m.len(), 2);
        assert!(m.iter().all(|m| m.range.start.line == 1));
    }

    #[test]
    fn indents_are_styled_backgrounds() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("indentStyle", "\"block\"");
        let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let x = (1);\n}");
        let s = styled(&mock, &path);
        assert_eq!(s.len(), 1);
        let bg = s[0].colors.as_ref().and_then(|c| c.background.clone());
        assert_eq!(bg, Some(with_alpha(&default_palette()[0], 25)));
    }

    #[test]
    fn settings_disable_features() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("indents", "false");
        mock.set_setting("variables", "false");
        let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let xy = 1;\n}");
        assert!(styled(&mock, &path).is_empty());
        let m = marks(&mut plugin, &path, 1);
        assert_eq!(m.len(), 4, "only brackets remain");
    }

    #[test]
    fn caret_pair_is_tinted_by_default() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("scopeBackground", "false");
        let path = open(&mock, &mut plugin, "a.rs", "f(x)");
        caret(&mock, &mut plugin, &path, 0, 1);
        let c = default_palette()[0].clone();
        let s = styled(&mock, &path);
        assert_eq!(s.len(), 2);
        let tint = with_alpha(&c, 45);
        assert!(s.iter().all(|i| i.colors.as_ref().unwrap().background.as_deref() == Some(tint.as_str())));
        assert!(marks(&mut plugin, &path, 1).iter().all(|m| dark(m) == c), "text keeps its rainbow color");
    }

    #[test]
    fn caret_pair_is_inverted() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("scopeBackground", "false");
        mock.set_setting("caretMatchStyle", "\"inverse\"");
        let path = open(&mock, &mut plugin, "a.rs", "f(x)");
        caret(&mock, &mut plugin, &path, 0, 1);
        let c = default_palette()[0].clone();
        let s = styled(&mock, &path);
        assert_eq!(s.len(), 2, "the pair gets backgrounds");
        for item in &s {
            assert_eq!(item.colors.as_ref().unwrap().background.as_deref(), Some(c.as_str()));
        }
        let m = marks(&mut plugin, &path, 1);
        assert!(m.iter().filter(|m| m.range.end.character - m.range.start.character == 1).all(|m| dark(m) == contrast_text(&c)));
        caret(&mock, &mut plugin, &path, 0, 0);
        assert!(styled(&mock, &path).is_empty());
        let m = marks(&mut plugin, &path, 1);
        assert!(m.iter().all(|m| dark(m) != contrast_text(&c)));
    }

    #[test]
    fn scope_around_caret_gets_background() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("caretMatch", "false");
        let path = open(&mock, &mut plugin, "a.rs", "f(a, [b, c])");
        caret(&mock, &mut plugin, &path, 0, 7);
        let s = styled(&mock, &path);
        assert_eq!(s.len(), 1);
        assert_eq!((s[0].range.start.character, s[0].range.end.character), (6, 10), "inside [ ]");
        let c = default_palette()[1].clone();
        assert_eq!(s[0].colors.as_ref().unwrap().background.as_deref(), Some(with_alpha(&c, 10).as_str()));
        caret(&mock, &mut plugin, &path, 0, 3);
        assert_eq!(styled(&mock, &path)[0].range.start.character, 2, "inside ( )");
    }

    #[test]
    fn scope_styles_border_and_restrain() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("caretMatch", "false");
        mock.set_setting("indents", "false");
        mock.set_setting("scopeStyle", "\"border\"");
        let reload = |plugin: &mut RainbowThings| {
            let events = [Event::Other { kind: "settings-changed".to_string(), data: String::new() }];
            plugin.handle_events(&events, &mock.invocation());
        };
        let path = open(&mock, &mut plugin, "a.rs", "fn f() {\n    let a = 1;\n\n    let b = 2;\n}\nx");
        caret(&mock, &mut plugin, &path, 1, 6);
        let s = styled(&mock, &path);
        // Two underlined brackets and a bar on the two non-blank inner lines.
        assert_eq!(s.len(), 4, "{s:?}");
        assert!(s[..2].iter().all(|i| i.style == "underline"));
        assert_eq!((s[2].range.start.line, s[2].range.start.character, s[2].range.end.character), (1, 0, 1));
        assert_eq!(s[3].range.start.line, 3);
        mock.set_setting("scopeStyle", "\"restrain\"");
        reload(&mut plugin);
        caret(&mock, &mut plugin, &path, 3, 6);
        let s: Vec<_> = all_styled(&mock, &path).into_iter().filter(|i| i.style == "muted").collect();
        assert_eq!(s.len(), 2, "{s:?}");
        assert_eq!((s[1].range.end.line, s[1].range.end.character), (5, 1));
        mock.set_setting("scopeStyle", "\"none\"");
        reload(&mut plugin);
        caret(&mock, &mut plugin, &path, 1, 6);
        assert!(all_styled(&mock, &path).iter().all(|i| i.style != "muted" && i.style != "underline"));
    }

    #[test]
    fn type_names_are_not_variables() {
        let w = scanner::scan_words("let x: Foo = bar::baz(); fn f() -> Res {} vec<u8>");
        let typed: Vec<&str> = w.iter().filter(|w| w.typed).map(|w| w.text).collect();
        assert_eq!(typed, ["Foo", "bar", "Res", "vec"]);
    }

    #[test]
    fn variable_palette_differs_from_brackets() {
        let (_mock, _plugin) = install_and_activate();
        let s = Settings::load();
        assert!(s.var_palette.iter().all(|c| !s.bracket_palette.contains(c)));
    }

    #[test]
    fn identical_publishes_are_skipped() {
        let (mock, mut plugin) = install_and_activate();
        let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let x = (1);\n}");
        let before = plugin.files[&path].published;
        plugin.render(&path);
        assert_eq!(plugin.files[&path].published, before);
        assert!(before.is_some());
    }

    #[test]
    fn languages_can_be_disabled() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("disabledExtensions", "\"md, rs\"");
        let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let xy = (1);\n}");
        assert!(styled(&mock, &path).is_empty());
        assert!(marks(&mut plugin, &path, 1).is_empty());
    }

    #[test]
    fn html_tag_names_follow_depth() {
        let (mock, mut plugin) = install_and_activate();
        let path = open(&mock, &mut plugin, "a.html", "<div><span>x</span></div>");
        let m = marks(&mut plugin, &path, 1);
        let p = default_palette();
        let tag = |c: u32| m.iter().find(|m| m.range.start.character == c).map(|m| dark(m).to_string());
        assert_eq!(tag(1), Some(p[0].clone()));
        assert_eq!(tag(6), Some(p[1].clone()));
        assert_eq!(tag(21), Some(p[0].clone()), "</div");
    }

    #[test]
    fn indent_lines_are_one_column() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("indentStyle", "\"line\"");
        let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let x = 1;\n}");
        let s = styled(&mock, &path);
        assert_eq!((s[0].range.start.character, s[0].range.end.character), (0, 1));
    }

    #[test]
    fn no_background_flash_on_open() {
        let (mock, mut plugin) = install_and_activate();
        mock.open_editor(&format!("{ROOT}/b.rs"), "rust", "f(x)", &[]);
        plugin.render(&format!("{ROOT}/b.rs"));
        assert!(styled(&mock, &format!("{ROOT}/b.rs")).is_empty(), "nothing to remove once text marks arrive");
    }

    #[test]
    fn brackets_get_backgrounds_everywhere_by_default() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("bracketBackgroundExtensions", "\"*\"");
        mock.set_setting("scopeBackground", "false");
        let path = open(&mock, &mut plugin, "a.rs", "f(x)");
        assert_eq!(styled(&mock, &path).len(), 2, "language servers override bracket text colors");
    }

    #[test]
    fn neighbouring_names_get_distinct_colors() {
        let (mock, mut plugin) = install_and_activate();
        let path = open(&mock, &mut plugin, "a.rs", "fn f(alpha: u8, beta: u8, gamma: u8) { alpha + beta + gamma }");
        let st = &plugin.files[&path];
        let color = |n: &str| st.words.iter().find(|(r, _)| r.start.character == "fn f(alpha: u8, beta: u8, gamma: u8) { alpha + beta + gamma }".find(n).unwrap() as u32).map(|(_, c)| c.clone()).unwrap();
        let (a, b, g) = (color("alpha"), color("beta"), color("gamma"));
        assert!(a != b && b != g && a != g);
        let again: Vec<_> = st.words.iter().filter(|(_, c)| *c == a).collect();
        assert_eq!(again.len(), 2, "one name keeps one color");
    }

    #[test]
    fn reopened_file_is_published_again() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("caretMatch", "false");
        let path = open(&mock, &mut plugin, "a.rs", "f(a, [b])");
        caret(&mock, &mut plugin, &path, 0, 7);
        assert_eq!(styled(&mock, &path).len(), 1);
        let _ = host::clear_decorations(CARET_SET);
        plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
        assert_eq!(styled(&mock, &path).len(), 1, "scope is sent again");
    }

    #[test]
    fn scope_follows_edits() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("caretMatch", "false");
        let path = open(&mock, &mut plugin, "a.rs", "f(a, [b])");
        caret(&mock, &mut plugin, &path, 0, 7);
        mock.open_editor(&path, "rust", "(z) f(a, [b])", &[]);
        plugin.render(&path);
        let s = styled(&mock, &path);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].range.start.character, 6, "inside f( ), recomputed from the caret, not the old index");
    }

    #[test]
    fn presets_fill_defaults_but_user_values_win() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("preset", "\"minimal\"");
        plugin.settings = None;
        let s = plugin.settings();
        assert!(!s.variables, "minimal turns variables off");
        assert!(s.indent_line);
        assert_eq!(s.indent_opacity, 40);
        assert_eq!(s.bracket_palette, resolve("soft", ""));
        mock.set_setting("variables", "false");
        mock.set_setting("palette", "\"vivid\"");
        mock.set_setting("indentOpacity", "55");
        plugin.settings = None;
        let s = plugin.settings();
        assert_eq!(s.bracket_palette, resolve("vivid", ""), "a hand-picked value wins");
        assert_eq!(s.indent_opacity, 55);
        for name in presets::names() {
            for (k, v) in presets::PRESETS.iter().find(|p| p.0 == name).unwrap().2 {
                assert!(!v.is_empty(), "{name}.{k}");
                if k.ends_with("alette") {
                    assert!(palette::names().any(|n| n == *v), "{name}: unknown palette {v}");
                }
            }
        }
    }

    #[test]
    fn huge_files_match_a_full_scan_in_their_window() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("variables", "false");
        // Nested blocks that span checkpoints, plus an unmatched `)` early on.
        let mut text = String::from("x)\nfn outer() {\n");
        while text.len() < HUGE_BYTES + 100_000 {
            text.push_str("    if a { g(vec![(1)]) }\n");
        }
        text.push_str("}\n");
        let path = open(&mock, &mut plugin, "huge.rs", &text);
        let full = scanner::scan_brackets_in(&scanner::scan(&text, &Lang::for_path("a.rs"), Skip::default()), Kinds::default());
        let full: HashMap<(u32, u32), &Bracket> = full.iter().map(|b| ((b.range.start.line, b.range.start.character), b)).collect();
        let check = |plugin: &RainbowThings| {
            let st = &plugin.files[&path];
            assert!(st.huge.is_some());
            assert!(!st.brackets.is_empty());
            for b in &st.brackets {
                let f = full[&(b.range.start.line, b.range.start.character)];
                assert_eq!(f.depth, b.depth, "{:?}", b.range);
                assert_eq!(f.partner.is_none(), b.partner.is_none() && !b.outside, "matched state of {:?}", b.range);
            }
        };
        check(&plugin);
        assert!(plugin.files[&path].brackets.iter().any(|b| b.partner.is_none() && !b.outside), "the stray ) stays unmatched");
        caret(&mock, &mut plugin, &path, 150_000, 9);
        check(&plugin);
        let st = &plugin.files[&path];
        assert!(st.huge.as_ref().unwrap().built.0 <= 150_000 && st.huge.as_ref().unwrap().built.1 > 150_000);
        assert!(st.caret.is_some(), "caret on `{{` of line 150000");
        let outer = st.brackets.iter().find(|b| b.depth == 0 && b.ch == '{');
        assert!(outer.is_none_or(|b| b.outside), "outer fn brace is outside this window");
        for _ in 0..10 {
            caret(&mock, &mut plugin, &path, 150_000, 10);
        }
        assert!(plugin.files[&path].huge.as_ref().unwrap().complete(), "indexing finishes over later events");
        caret(&mock, &mut plugin, &path, 1, 11);
        check(&plugin);
    }

    #[test]
    fn every_preset_still_colors_brackets_and_variables() {
        for name in presets::names() {
            let (mock, mut plugin) = install_and_activate();
            mock.set_setting("preset", &format!("\"{name}\""));
            let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let xy = (1);\n}");
            let m = marks(&mut plugin, &path, 1);
            let brackets = m.iter().filter(|m| m.range.end.character - m.range.start.character == 1).count();
            assert!(brackets >= 4, "{name}: {brackets} bracket marks");
        }
    }

    #[test]
    fn far_jumps_in_huge_files_are_indexed_over_several_calls() {
        let (mock, mut plugin) = install_and_activate();
        let unit = "fn f(a: u8) {\n    let x = [(a + 1)];\n}\n";
        let text = unit.repeat(3 * MAX_INDEX_BYTES_PER_CALL / unit.len());
        let last = text.lines().count() as u32 - 2;
        let path = open(&mock, &mut plugin, "far.rs", &text);
        caret(&mock, &mut plugin, &path, last, 4);
        let st = &plugin.files[&path];
        assert!(st.huge.as_ref().unwrap().pending, "too far for one call: indents only");
        assert!(st.brackets.is_empty() && !st.indents.is_empty());
        for _ in 0..10 {
            caret(&mock, &mut plugin, &path, last, 5);
        }
        let st = &plugin.files[&path];
        assert!(!st.huge.as_ref().unwrap().pending);
        assert!(!st.brackets.is_empty(), "brackets appear once indexing catches up");
        assert!(st.brackets.iter().all(|b| b.depth < 3));
    }

    #[test]
    fn intellij_parity_options() {
        let (mock, mut plugin) = install_and_activate();
        // Per-kind palettes: () and [] differ at the same depth.
        mock.set_setting("squareBracketsPalette", "\"vivid\"");
        plugin.settings = None;
        let s = plugin.settings();
        let b = scanner::scan_brackets("([])");
        assert_ne!(s.bracket_color(&b[0]), s.bracket_color(&b[1]));
        assert_eq!(s.bracket_color(&b[1]), resolve("vivid", "")[1]);
        // First level left plain.
        mock.set_setting("bracketsSkipFirstLevel", "true");
        plugin.settings = None;
        let s = plugin.settings();
        assert!(!s.colored(&b[0]) && s.colored(&b[1]));
        // Generated palettes.
        let g = palette::generate("blue", "dark", 6);
        assert_eq!(g.len(), 6);
        assert!(g.iter().all(|c| palette::is_hex(c)));
        assert_ne!(palette::generate("red", "auto", 3), palette::generate("green", "auto", 3));
        // Doc-comment lines get no indent blocks.
        let out = scanner::scan_indents_from("/**\n * a\n */\n    x", 4, 0, &["*".into()]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].range.start.line, 3);
    }

    #[test]
    #[ignore]
    fn bench_two_million_lines() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("maxFileSize", "100000000");
        let text = "fn f(a: u8) {\n    let x = [(a + 1)];\n}\n".repeat(700_000);
        let t = std::time::Instant::now();
        let path = open(&mock, &mut plugin, "huge.rs", &text);
        eprintln!("open+scan+render: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        caret(&mock, &mut plugin, &path, 1_500_000, 4);
        eprintln!("caret jump: {:?}", t.elapsed());
        let t = std::time::Instant::now();
        marks(&mut plugin, &path, 1);
        eprintln!("marks: {:?}", t.elapsed());
    }

    #[test]
    fn large_files_publish_a_window_around_the_caret() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("variables", "false");
        let text = "fn f() {\n    let x = (1);\n}\n".repeat(12000);
        let path = open(&mock, &mut plugin, "big.rs", &text);
        let lines = |m: &MockHost| all_styled(m, &path).iter().map(|i| i.range.start.line).max().unwrap();
        assert!(lines(&mock) <= WINDOW_LINES, "only the top window at first");
        caret(&mock, &mut plugin, &path, 30000, 0);
        let s = all_styled(&mock, &path);
        assert!(s.iter().all(|i| i.range.start.line + WINDOW_LINES >= 30000 && i.range.start.line <= 30000 + WINDOW_LINES));
        assert!(!s.is_empty());
    }

    #[test]
    fn caret_match_can_be_disabled() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("scopeBackground", "false");
        mock.set_setting("caretMatch", "false");
        let path = open(&mock, &mut plugin, "a.rs", "f(x)");
        caret(&mock, &mut plugin, &path, 0, 1);
        assert!(styled(&mock, &path).is_empty());
    }

    #[test]
    fn unmatched_bracket_gets_error_color() {
        let (mock, mut plugin) = install_and_activate();
        let path = open(&mock, &mut plugin, "a.rs", "f(x))");
        let m = marks(&mut plugin, &path, 1);
        let b: Vec<_> = m.iter().filter(|m| m.range.end.character - m.range.start.character == 1).collect();
        assert_eq!(dark(b[2]), "#ff1744");
    }

    #[test]
    fn custom_palette_setting() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("palette", "\"custom\"");
        mock.set_setting("customColors", "\"#010203\"");
        let path = open(&mock, &mut plugin, "a.rs", "f(x)");
        assert_eq!(dark(&marks(&mut plugin, &path, 1)[0]), "#010203");
    }

    #[test]
    fn per_feature_palette_overrides_global() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("bracketsPalette", "\"dracula\"");
        let path = open(&mock, &mut plugin, "a.rs", "f(x)");
        assert_eq!(dark(&marks(&mut plugin, &path, 1)[0]), "#ff5555");
    }

    #[test]
    fn bracket_background_option() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("bracketBackgroundOpacity", "30");
        let path = open(&mock, &mut plugin, "a.rs", "f(x)");
        assert_eq!(styled(&mock, &path).len(), 2);
    }

    #[test]
    fn settings_change_reloads_and_rerenders() {
        let (mock, mut plugin) = install_and_activate();
        let path = open(&mock, &mut plugin, "a.rs", "    let xy = (1);");
        assert_eq!(styled(&mock, &path).len(), 1);
        mock.set_setting("indents", "false");
        let events = [Event::Other { kind: "settings-changed".to_string(), data: String::new() }];
        plugin.handle_events(&events, &mock.invocation());
        assert!(styled(&mock, &path).is_empty());
    }

    #[test]
    fn document_changed_resolves_relative_path() {
        let (mock, mut plugin) = install_and_activate();
        mock.open_editor(&format!("{ROOT}/a.rs"), "rust", "fn main() {\n  x\n}", &[]);
        plugin.handle_events(
            &[Event::DocumentChanged(openidea_plugin::DocumentChanged {
                path: "a.rs".to_string(),
                project: Some(ROOT.to_string()),
                ..Default::default()
            })],
            &mock.invocation(),
        );
        assert!(!styled(&mock, &format!("{ROOT}/a.rs")).is_empty());
    }

    #[test]
    fn missing_capability_renders_nothing() {
        let mock = MockHost::install().with_capabilities(&[]);
        mock.open_editor("/a.rs", "rust", "fn main() {}", &[]);
        let mut plugin = RainbowThings::default();
        plugin.activate(&mock.context("hwajin.rainbow-things")).unwrap();
        assert!(mock.styled_decorations().is_empty());
        assert!(mock.subscriptions().is_empty());
    }

    #[test]
    fn commands() {
        let (mock, mut plugin) = install_and_activate();
        let path = format!("{ROOT}/a.rs");
        mock.open_editor(&path, "rust", "  let xy = [1];", &[]);
        let out = plugin.run_command("refresh", &mock.invocation(), None).unwrap();
        assert_eq!(out.as_deref(), Some("Rainbow Things refreshed."));
        assert!(!styled(&mock, &path).is_empty());
        assert!(plugin.run_command("palettes", &mock.invocation(), None).unwrap().unwrap().contains("dracula"));
        assert!(plugin.run_command("nope", &mock.invocation(), None).is_err());
    }

    #[test]
    fn deactivate_clears_sets() {
        let (mock, mut plugin) = install_and_activate();
        open(&mock, &mut plugin, "a.rs", "fn main() {\n  x\n}");
        assert!(!mock.styled_decorations().is_empty());
        plugin.deactivate();
        assert!(mock.styled_decorations().is_empty());
    }

    #[test]
    fn activate_subscribes() {
        let (mock, _plugin) = install_and_activate();
        assert!(mock.subscriptions().contains(&EventKind::FileOpened));
        assert!(mock.subscriptions().contains(&EventKind::SettingsChanged));
        assert!(mock.subscriptions().contains(&EventKind::CaretMoved));
        assert!(mock.path_subscriptions().contains_key("document-changed"));
    }
}
