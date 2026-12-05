use super::*;
use crate::palette::{contrast_text, is_hex, resolve};
use crate::settings::DEFAULT_PALETTE;
use crate::huge::MAX_INDEX_BYTES_PER_CALL;
use openidea_plugin::mock::MockHost;
use openidea_plugin::syntax_decorations::SyntaxDocument;
use openidea_plugin::Position;
use scanner::{scan_brackets, scan_indents, scan_words, Kinds, Skip};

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
    assert_eq!(palette::color_for_word(&c, 6, "foo"), palette::color_for_word(&c, 6, "foo"));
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
    assert_eq!(starts, [(1, 8)], "xy only; keywords and the function name skipped");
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
    assert!(s.bracket_palette.starts_with(&resolve("soft", "")));
    mock.set_setting("variables", "false");
    mock.set_setting("palette", "\"vivid\"");
    mock.set_setting("indentOpacity", "55");
    plugin.settings = None;
    let s = plugin.settings();
    assert!(s.bracket_palette.starts_with(&resolve("vivid", "")), "a hand-picked value wins");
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
fn arrows_take_the_depth_color() {
    let s = scanner::scan("const f = (a) => [b => b, c >= d, e == f];", &Lang::C_LIKE, Skip::default());
    let run = scanner::scan_brackets_range(&s, Kinds::default(), 0, s.text.len(), 0, &[], true);
    let cols: Vec<_> = run.arrows.iter().map(|(r, d)| (r.start.character, r.end.character, *d)).collect();
    assert_eq!(cols, vec![(14, 16, 0), (20, 22, 1)]);
    let thin = Kinds { arrow_fat: false, arrow_thin: true, ..Kinds::default() };
    let s = scanner::scan("fn f() -> u8 { a => b }", &Lang::C_LIKE, Skip::default());
    let run = scanner::scan_brackets_range(&s, thin, 0, s.text.len(), 0, &[], true);
    assert_eq!(run.arrows.len(), 1);
    assert_eq!(run.arrows[0].0.start.character, 7);
}

#[test]
fn scope_commands_toggle() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indents", "false");
    let path = open(&mock, &mut plugin, "a.rs", "fn f() {\n    let a = 1;\n}\nx");
    caret(&mock, &mut plugin, &path, 1, 6);
    plugin.run_command("scope-restrain", &mock.invocation(), None).unwrap();
    assert!(all_styled(&mock, &path).iter().any(|i| i.style == "muted"));
    plugin.run_command("scope-restrain", &mock.invocation(), None).unwrap();
    assert!(all_styled(&mock, &path).iter().all(|i| i.style != "muted"));
    plugin.run_command("scope-highlight", &mock.invocation(), None).unwrap();
    assert!(all_styled(&mock, &path).iter().any(|i| i.style == "underline"));
}

#[test]
fn lambdas_per_language() {
    let (mock, mut plugin) = install_and_activate();
    let _ = &mock;
    let s = plugin.settings();
    let arrows = |path: &str, code: &str| -> Vec<String> {
        let lang = Lang::for_path(path);
        let sc = scanner::scan(code, &lang, Skip::default());
        let run = scanner::scan_brackets_range(&sc, s.kinds_for(path), 0, code.len(), 0, &[], true);
        let lines: Vec<&str> = code.split('\n').collect();
        run.arrows
            .iter()
            .map(|(r, _)| lines[r.start.line as usize].chars().skip(r.start.character as usize).take((r.end.character - r.start.character) as usize).collect())
            .collect()
    };
    assert_eq!(arrows("a.kt", "list.map { x -> x * 2 }.filter(fun(y) = y > 0)"), ["->", "fun"]);
    assert_eq!(arrows("A.java", "list.forEach(x -> print(x)); a = b >= c;"), ["->"]);
    assert_eq!(arrows("a.rs", "let f = |a, b| a + b; let g = move || 1; match x { A | B => 1 }; if a || b {}"), ["|", "|", "||", "=>"]);
    assert_eq!(arrows("a.rs", "let f = |\n    a: i32,\n    b: i32,\n| a + b;"), ["|", "|"]);
    assert_eq!(arrows("a.go", "func main() {\n\tgo func() { x() }()\n\tf := func(a int) int { return a }\n}"), ["func", "func"]);
    assert_eq!(arrows("a.php", "$f = fn($x) => $x * 2; $a = ['k' => 1]; $g = function($y) { return $y; };"), ["fn", "=>", "function"]);
    assert_eq!(arrows("a.php", "$h = fn($x): int => $x; $m = [foo() => 1];"), ["fn", "=>"]);
    assert_eq!(arrows("a.ts", "const f = function (a) { return (b) => b; }; function named() {}"), ["function", "=>"]);
}

#[test]
fn kotlin_file_publishes_arrows() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("preset", "\"comfort\"");
    mock.set_setting("bracketBackgroundExtensions", "\"*\"");
    plugin.settings = None;
    let text = "fun main() {\n    val xs = listOf(1).map { x -> x * 2 }.filter(fun(y: Int): Boolean { return y > 2 })\n}\n";
    let path = open(&mock, &mut plugin, "demo.kt", text);
    let s = all_styled(&mock, &path);
    let has = |line: u32, col: u32| s.iter().any(|i| i.range.start.line == line && i.range.start.character == col);
    assert!(has(1, 31), "-> missing: {s:?}");
    assert!(has(1, 49), "fun missing: {s:?}");
}

#[test]
fn neighboring_variables_get_different_colors() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("variablesColors", "3");
    mock.set_setting("variablesColorMode", "\"palette\"");
    plugin.settings = None;
    let s = plugin.settings();
    // Many names on nearby lines: with 3 colors, names sharing a line
    // must still differ (each line has at most 3 names).
    let text = "alpha beta gamma\ndelta alpha\n\n\n\n\nzeta eta theta\n";
    let scanned = scanner::scan(text, &Lang::C_LIKE, Skip::default());
    let words = scanner::scan_words_in(&scanned);
    let colored = color_words(&s, "a.rs", &words, &Default::default());
    let color = |name: &str| {
        let w = words.iter().position(|w| w.text == name).unwrap();
        colored.iter().find(|(r, _)| *r == words[w].range).unwrap().1.to_string()
    };
    for (a, b) in [("alpha", "beta"), ("beta", "gamma"), ("alpha", "gamma"), ("delta", "alpha"), ("zeta", "eta"), ("eta", "theta"), ("zeta", "theta")] {
        assert_ne!(color(a), color(b), "{a} {b}");
    }
}

#[test]
fn caret_indent_block_and_outer_borders() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("scopeStyle", "\"border\"");
    mock.set_setting("indentOpacity", "10");
    plugin.settings = None;
    let text = "fn f() {\n    if a {\n        b;\n\n        c;\n    }\n}\n";
    let path = open(&mock, &mut plugin, "a.rs", text);
    caret(&mock, &mut plugin, &path, 2, 9);
    let s = styled(&mock, &path);
    // Current indent: level 1 on lines 2 and 4 (blank line 3 bridges).
    let cur: Vec<_> = s.iter().filter(|i| i.range.start.character == 4 && i.style.is_empty()).map(|i| i.range.start.line).collect();
    assert!(cur.contains(&2) && cur.contains(&4), "{s:?}");
    // The outer `{` of fn gets a faint line at column 0 on lines 1..6.
    let outer = s.iter().filter(|i| i.range.start.character == 0 && i.range.end.character == 1).count();
    assert!(outer >= 4, "{s:?}");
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

#[test]
fn rainbow_brackets_cross_check() {
    // Comparisons are neither colored nor flagged as unmatched.
    let b = scanner::scan_brackets("if (i<n) { f(a<b) }");
    let (_mock, mut plugin) = install_and_activate();
    let s = plugin.settings();
    assert!(b.iter().all(|x| x.ch != '<' || !s.colored(x)), "{b:?}");
    assert!(b.iter().filter(|x| x.ch != scanner::NOT_A_BRACKET).all(|x| x.partner.is_some()), "{b:?}");
    // Generics still pair up.
    let b = scanner::scan_brackets("let v: Vec<u8> = x;");
    assert!(b.iter().any(|x| x.ch == '<' && x.partner.is_some()));
    // Kotlin `{ x -> }`: the arrow has its brace's depth.
    let sc = scanner::scan("f({ x -> x })", &Lang::C_LIKE, Skip::default());
    let k = Kinds { arrow_thin: true, ..Kinds::default() };
    let run = scanner::scan_brackets_range(&sc, k, 0, sc.text.len(), 0, &[], true);
    let brace = run.brackets.iter().find(|x| x.ch == '{').unwrap();
    assert_eq!(run.arrows[0].1, brace.depth);
    // Rainbow Brackets' light scheme for its dark colors.
    assert_eq!(palette::light_of("#e8ba36"), Some("#3f9101"));
    assert_eq!(palette::light_of("#123456"), None);
}

#[test]
fn language_names_disable_and_generator_extends_palette() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("disabledExtensions", "\"kotlin, .rs\"");
    mock.set_setting("palette", "\"vscode\"");
    mock.set_setting("colors", "8");
    plugin.settings = None;
    let s = plugin.settings();
    assert!(s.disabled_ext.iter().any(|e| e == "kt") && s.disabled_ext.iter().any(|e| e == "kts") && s.disabled_ext.iter().any(|e| e == "rs"));
    assert_eq!(s.bracket_palette.len(), 8);
    assert_ne!(s.bracket_palette[3], s.bracket_palette[0]);
}

#[test]
fn fifteen_depths_get_distinct_colors() {
    let (_mock, mut plugin) = install_and_activate();
    plugin.settings = None;
    let s = plugin.settings();
    assert_eq!(s.colors, 15);
    let pal = &s.bracket_palette;
    assert!(pal.len() >= 15);
    let mut seen = std::collections::HashSet::new();
    for d in 0..15 {
        assert!(seen.insert(crate::palette::color_for_depth(pal, s.colors, d).to_string()), "depth {d} repeats");
    }
    // 15 levels in one line all colored, the 16th wraps to the first color.
    let text = format!("{}{}", "(".repeat(16), ")".repeat(16));
    let scanned = crate::scanner::scan(&text, &crate::scanner::Lang::for_path("a.ts"), s.skip);
    let run = crate::scanner::scan_brackets_range(&scanned, s.kinds_for("a.ts"), 0, text.len(), 0, &[], true);
    assert_eq!(run.brackets.iter().map(|b| b.depth).max(), Some(15));
    assert_eq!(crate::palette::color_for_depth(pal, s.colors, 15), crate::palette::color_for_depth(pal, s.colors, 0));
}

#[test]
fn doc_params_share_the_variable_color() {
    let src = "/**\n * @param {Item[]} items the list\n * @param count how many\n */\nfunction f(items, count) { return items.length + count; }\n";
    let sc = crate::scanner::scan(src, &crate::scanner::Lang::for_path("a.ts"), Default::default());
    let w = crate::scanner::words_with_docs(&sc, 0, src.len(), 0, true);
    let names: Vec<_> = w.iter().map(|w| (w.text, w.range.start.line, w.call)).collect();
    assert!(names.contains(&("items", 1, false)) && names.contains(&("count", 2, false)), "{names:?}");
    assert!(names.contains(&("f", 4, true)), "function name counts as a function: {names:?}");
    let (_mock, mut plugin) = install_and_activate();
    plugin.settings = None;
    let s = plugin.settings();
    let colored = color_words(&s, "a.ts", &w, &Default::default());
    let color = |line: u32, text: &str| colored.iter().find(|(r, _)| r.start.line == line && w.iter().any(|x| x.range == *r && x.text == text)).map(|(_, c)| c.to_string());
    assert_eq!(color(1, "items"), color(4, "items"));
    assert_eq!(color(2, "count"), color(4, "count"));
    // PHPDoc `Type $name` and KDoc `[name]`.
    let php = "<?php\n/** @param int|null $limit max rows */\nfunction g($limit) {}\n";
    let sc = crate::scanner::scan(php, &crate::scanner::Lang::for_path("a.php"), Default::default());
    assert!(crate::scanner::doc_params(&sc, 0, php.len(), 0).iter().any(|w| w.text == "limit"));
    let kt = "/** Sums [values] with [Offset]. */\nfun sum(values: List<Int>) = values.sum()\n";
    let sc = crate::scanner::scan(kt, &crate::scanner::Lang::for_path("a.kt"), Default::default());
    let d: Vec<_> = crate::scanner::doc_params(&sc, 0, kt.len(), 0).iter().map(|w| w.text).collect();
    assert_eq!(d, ["values"], "types in [Brackets] are left alone");
}

#[test]
fn variable_colors_avoid_keyword_and_function_hues() {
    let (_mock, mut plugin) = install_and_activate();
    plugin.settings = None;
    let s = plugin.settings();
    let src: String = (0..40).map(|i| format!("let v{i} = w{i} + u{i};\n")).collect();
    let w = crate::scanner::scan_words(&src);
    let colored = color_words(&s, "a.rs", &w, &Default::default());
    assert!(!colored.is_empty());
    for (_, c) in &colored {
        for a in &s.var_avoid {
            let d = (crate::palette::hue(c) - crate::palette::hue(a)).abs() % 360.0;
            assert!(d.min(360.0 - d) >= s.var_avoid_hue, "{c} too close to {a}");
        }
    }
}

/// Indent rainbow and rainbow variables on the largest fully scanned file
/// (just under the huge-file limit): what every edit costs.
#[test]
#[ignore]
fn bench_indents_and_variables() {
    let unit = "    /**\n     * @param items the rows\n     */\n    function total(items, count) {\n        for (const item of items) {\n            if (item.qty > count) { sum += item.price * item.qty; }\n        }\n    }\n";
    let mut src = String::new();
    while src.len() + unit.len() < crate::huge::HUGE_BYTES {
        src.push_str(unit);
    }
    let lines = src.lines().count();
    let (_mock, mut plugin) = install_and_activate();
    plugin.settings = None;
    let s = plugin.settings();
    let t = std::time::Instant::now();
    let sc = crate::scanner::scan(&src, &crate::scanner::Lang::for_path("a.ts"), s.skip);
    let scan = t.elapsed();
    let t = std::time::Instant::now();
    let ind = crate::scanner::scan_indents_from(&src, 4, 0, &s.indent_ignore);
    let indents = t.elapsed();
    let t = std::time::Instant::now();
    let w = crate::scanner::words_with_docs(&sc, 0, src.len(), 0, true);
    let colored = color_words(&s, "a.ts", &w, &Default::default());
    let vars = t.elapsed();
    println!("{lines} lines, {} MB: lex {scan:?}, indents {indents:?} ({} blocks), variables {vars:?} ({} colored)", src.len() >> 20, ind.len(), colored.len());
}
