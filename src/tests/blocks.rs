// Variable background modes, block fills and block borders.

/// Static-set items only.
fn static_set(mock: &MockHost, path: &str) -> Vec<StyledDecoration> {
    mock.styled_decorations().get(&(SET.to_string(), path.to_string())).cloned().unwrap_or_default()
}

/// Caret-set items only.
fn caret_set(mock: &MockHost, path: &str) -> Vec<StyledDecoration> {
    mock.styled_decorations().get(&(CARET_SET.to_string(), path.to_string())).cloned().unwrap_or_default()
}

fn span(i: &StyledDecoration) -> (u32, u32, u32, u32) {
    (i.range.start.line, i.range.start.character, i.range.end.line, i.range.end.character)
}

fn bg(i: &StyledDecoration) -> &str {
    i.colors.as_ref().and_then(|c| c.background.as_deref()).unwrap_or("")
}

/// Only block decorations: no indents, scope, caret pair or variables.
fn blocks_only(mock: &MockHost, settings: &[(&str, &str)]) {
    for (k, v) in [("indents", "false"), ("scopeStyle", "\"none\""), ("caretMatch", "false"), ("variables", "false")] {
        mock.set_setting(k, v);
    }
    for (k, v) in settings {
        mock.set_setting(k, v);
    }
}

const NESTED: &str = "fn f() {\n    a;\n    if x {\n        b;\n    }\n    c;\n}\n";

#[test]
fn block_fill_all_paints_each_block_own_region_once() {
    let (mock, mut plugin) = install_and_activate();
    blocks_only(&mock, &[("blockFill", "\"all\"")]);
    let path = open(&mock, &mut plugin, "a.rs", NESTED);
    let s = static_set(&mock, &path);
    // The outer block up to the inner `{`, the inner block, the outer rest.
    let spans: Vec<_> = s.iter().map(span).collect();
    assert_eq!(spans, vec![(0, 8, 2, 10), (2, 10, 4, 4), (4, 4, 6, 0)], "{s:?}");
    assert_eq!(bg(&s[0]), bg(&s[2]), "one block, one color");
    assert_ne!(bg(&s[0]), bg(&s[1]), "nested block in its depth color");
    assert!(bg(&s[0]).len() == 9, "a translucent tint: {}", bg(&s[0]));
    assert!(caret_set(&mock, &path).is_empty());
}

#[test]
fn block_fill_current_follows_the_caret_in_the_caret_set() {
    let (mock, mut plugin) = install_and_activate();
    blocks_only(&mock, &[("blockFill", "\"current\""), ("blockFillOpacity", "20")]);
    let path = open(&mock, &mut plugin, "a.rs", NESTED);
    assert!(static_set(&mock, &path).is_empty());
    caret(&mock, &mut plugin, &path, 3, 8);
    let c = caret_set(&mock, &path);
    assert_eq!(c.iter().map(span).collect::<Vec<_>>(), vec![(2, 10, 4, 4)]);
    caret(&mock, &mut plugin, &path, 5, 5);
    let c = caret_set(&mock, &path);
    assert_eq!(c.iter().map(span).collect::<Vec<_>>(), vec![(0, 8, 6, 0)], "the whole outer inside");
    caret(&mock, &mut plugin, &path, 7, 0);
    assert!(caret_set(&mock, &path).is_empty(), "outside every block");
}

#[test]
fn block_border_all_and_current() {
    let (mock, mut plugin) = install_and_activate();
    blocks_only(&mock, &[("blockBorder", "\"all\"")]);
    let path = open(&mock, &mut plugin, "a.rs", NESTED);
    let s = static_set(&mock, &path);
    // Outer: a bar at column 0 on lines 1..=5; inner: column 4 on line 3.
    let mut bars: Vec<_> = s.iter().map(span).collect();
    bars.sort();
    assert_eq!(bars, vec![(1, 0, 1, 1), (2, 0, 2, 1), (3, 0, 3, 1), (3, 4, 3, 5), (4, 0, 4, 1), (5, 0, 5, 1)], "{s:?}");
    assert!(s.iter().all(|i| i.style.is_empty()), "no underlines for every block");
    mock.set_setting("blockBorder", "\"current\"");
    plugin.handle_events(&[Event::Other { kind: "settings-changed".into(), data: String::new() }], &mock.invocation());
    caret(&mock, &mut plugin, &path, 3, 8);
    let c = caret_set(&mock, &path);
    assert_eq!(c.len(), 3, "two underlined braces and one bar: {c:?}");
    assert!(c[..2].iter().all(|i| i.style == "underline"));
    assert_eq!(span(&c[2]), (3, 4, 3, 5));
    assert!(static_set(&mock, &path).is_empty());
}

#[test]
fn scope_border_still_matches_its_old_output() {
    // The shared border helper keeps the scope border's items.
    let (mock, mut plugin) = install_and_activate();
    blocks_only(&mock, &[("scopeStyle", "\"highlight+border\""), ("blockFill", "\"current\"")]);
    let path = open(&mock, &mut plugin, "a.rs", NESTED);
    caret(&mock, &mut plugin, &path, 3, 8);
    let c = caret_set(&mock, &path);
    // Block fill, scope fill, two underlines, one bar, outer scope bars.
    assert_eq!(span(&c[0]), (2, 10, 4, 4));
    assert_eq!(span(&c[1]), (2, 10, 4, 4));
    assert!(c[2..4].iter().all(|i| i.style == "underline"));
    assert_eq!(span(&c[4]), (3, 4, 3, 5));
    assert!(c[5..].iter().all(|i| i.range.start.character == 0), "{c:?}");
}

#[test]
fn variable_background_selected_tints_only_the_caret_name() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("indents", "false");
    mock.set_setting("caretMatch", "false");
    mock.set_setting("scopeStyle", "\"none\"");
    mock.set_setting("variablesBackgroundMode", "\"selected\"");
    let path = open(&mock, &mut plugin, "a.rs", "let foo = 1;\nlet bar = foo + foo;\nbar(foo)\n");
    assert!(static_set(&mock, &path).is_empty(), "no static variable backgrounds");
    assert!(!plugin.files[&path].words.is_empty(), "text colors stay");
    caret(&mock, &mut plugin, &path, 0, 5);
    let c = caret_set(&mock, &path);
    let at: Vec<_> = c.iter().map(|i| (i.range.start.line, i.range.start.character)).collect();
    assert_eq!(at, vec![(0, 4), (1, 10), (1, 16), (2, 4)], "{c:?}");
    assert!(c.iter().all(|i| bg(i) == bg(&c[0]) && i.colors.as_ref().unwrap().foreground.is_none()));
    caret(&mock, &mut plugin, &path, 1, 7);
    assert_eq!(caret_set(&mock, &path).len(), 1, "bar is a call on line 2, so only its declaration");
    caret(&mock, &mut plugin, &path, 0, 11);
    assert!(caret_set(&mock, &path).is_empty(), "not on a variable");
}

#[test]
fn variable_background_all_and_old_boolean_migration() {
    let (mock, mut plugin) = install_and_activate();
    let load = |mock: &MockHost, mode: Option<&str>, old: bool| {
        mock.set_setting("variablesBackgroundMode", &mode.map_or("\"\"".into(), |m| format!("\"{m}\"")));
        mock.set_setting("variablesBackground", if old { "true" } else { "false" });
        Settings::load().var_bg
    };
    assert_eq!(load(&mock, None, false), Reach::Off);
    assert_eq!(load(&mock, None, true), Reach::All, "old switch on, mode unset");
    assert_eq!(load(&mock, Some("none"), true), Reach::All, "mode at its default: the old switch wins");
    assert_eq!(load(&mock, Some("selected"), true), Reach::Caret, "a picked mode wins");
    assert_eq!(load(&mock, Some("all"), false), Reach::All);
    // `all` keeps the old look: background tints, no text colors.
    mock.set_setting("indents", "false");
    load(&mock, None, true);
    let path = open(&mock, &mut plugin, "a.rs", "let foo = 1;\nlet bar = foo;\n");
    let s = static_set(&mock, &path);
    assert_eq!(s.len(), 3, "{s:?}");
    assert!(plugin.files[&path].words.is_empty());
}

#[test]
fn caret_moves_only_touch_the_caret_set() {
    let (mock, mut plugin) = install_and_activate();
    blocks_only(&mock, &[("blockFill", "\"all\""), ("blockBorder", "\"current\""), ("variables", "true"), ("variablesBackgroundMode", "\"selected\"")]);
    let path = open(&mock, &mut plugin, "a.rs", &NESTED.repeat(30));
    caret(&mock, &mut plugin, &path, 3, 8);
    assert!(!static_set(&mock, &path).is_empty());
    // Wipe the host's static set: static items that changed with the caret
    // would be sent again (publishing skips only identical items).
    openidea_plugin::host::set_styled_decorations(&path, SET, &[]).unwrap();
    let mut seen = std::collections::HashSet::new();
    for (l, c) in [(3, 8), (10, 8), (12, 4), (1, 4), (40, 8), (8, 11)] {
        caret(&mock, &mut plugin, &path, l, c);
        let items = caret_set(&mock, &path);
        assert!(!items.is_empty(), "caret set at {l}:{c}");
        seen.insert(format!("{items:?}"));
        assert!(static_set(&mock, &path).is_empty(), "static set untouched by the caret move to {l}:{c}");
    }
    assert!(seen.len() >= 4, "the caret set follows the caret");
}

#[test]
fn block_items_respect_max_items_on_a_big_file() {
    let (mock, mut plugin) = install_and_activate();
    blocks_only(&mock, &[("blockFill", "\"all\""), ("blockBorder", "\"all\"")]);
    // Deep nesting: many fill segments and many bars per line.
    let unit = "fn f() {\n    if a {\n        if b {\n            if c {\n                x;\n            }\n        }\n    }\n}\n";
    let text = unit.repeat(20_000);
    let path = open(&mock, &mut plugin, "big.rs", &text);
    caret(&mock, &mut plugin, &path, 90_004, 16);
    let s = static_set(&mock, &path);
    assert!(s.len() <= MAX_ITEMS - 16 && s.len() > 100, "{}", s.len());
    let above = s.iter().filter(|i| i.range.start.line < 90_004).count();
    let below = s.iter().filter(|i| i.range.start.line > 90_004).count();
    assert!(above > 0 && below > 0, "centered on the caret: {above} above, {below} below");
    assert!(s.iter().all(|i| i.range.start.line + WINDOW_LINES >= 90_004 && i.range.end.line <= 90_004 + WINDOW_LINES + 1));
    // Fill segments never overlap.
    let mut fills: Vec<_> = s.iter().filter(|i| i.range.start.line != i.range.end.line || i.range.end.character > i.range.start.character + 1).map(|i| (i.range.start, i.range.end)).collect();
    fills.sort();
    assert!(fills.windows(2).all(|w| w[0].1 <= w[1].0), "disjoint fills");
}

#[test]
fn huge_file_blocks_stay_in_the_window() {
    let (mock, mut plugin) = install_and_activate();
    blocks_only(&mock, &[("blockFill", "\"all\""), ("blockBorder", "\"current\"")]);
    let mut text = String::from("x\nfn outer() {\n");
    while text.len() < HUGE_BYTES + 100_000 {
        text.push_str("    if a {\n        b;\n    }\n");
    }
    text.push_str("}\n");
    let path = open(&mock, &mut plugin, "huge.rs", &text);
    // Line 300_003 is `b;` inside an inner block (lines 2 + 3k open one).
    let line = 300_003;
    for _ in 0..12 {
        caret(&mock, &mut plugin, &path, line, 8);
    }
    let st = &plugin.files[&path];
    assert!(st.huge.is_some());
    let (a, b) = st.huge.as_ref().unwrap().built;
    assert!(a <= line && line < b);
    // Blocks opened above the window keep their real `{` (the outer function).
    assert!(st.blocks.list.iter().all(|k| k.close.end.line <= b));
    assert!(st.blocks.list.iter().any(|k| k.open.start.line == 1), "enclosing fn block kept");
    assert!(st.blocks.list.iter().filter(|k| k.open.start.line < a).count() <= 1);
    let s = static_set(&mock, &path);
    assert!(!s.is_empty() && s.len() <= MAX_ITEMS - 16);
    assert!(s.iter().all(|i| i.range.start.line + WINDOW_LINES + CHECKPOINT_LINES >= line && i.range.end.line <= line + WINDOW_LINES + 1), "window only");
    assert!(s.iter().any(|i| span(i) == (line - 1, 10, line + 1, 4)), "the caret's inner block filled");
    let c = caret_set(&mock, &path);
    assert_eq!(c.len(), 3, "current block border: {c:?}");
    assert_eq!(span(&c[2]), (line, 4, line, 5));
}

#[test]
fn window_inside_a_block_keeps_the_enclosing_block() {
    use crate::blocks::Blocks;
    use crate::scanner::{Lang, Open, Skip};
    let text = "fn f() {\n  if a {\n    x\n  }\n  y\n  if b {\n   z\n  }\n  w\n}\n";
    let from = text.match_indices('\n').nth(2).unwrap().0 + 1; // line 3
    let to = text.match_indices('\n').nth(8).unwrap().0 + 1; // through line 8
    let scanned = crate::scanner::scan(text, &Lang::for_path("a.rs"), Skip::default());
    let seed = vec![Open { ch: '{', line: 0, col: 7 }, Open { ch: '{', line: 1, col: 7 }];
    let kinds = crate::scanner::Kinds::default();
    let run = crate::scanner::scan_brackets_range(&scanned, kinds, from, to, 3, &seed, true);
    let mut brackets = run.brackets;
    for b in &mut brackets {
        if b.partner.is_none() {
            b.outside = true;
        }
    }
    let blocks = Blocks::build(&brackets, &seed, Position::new(3, 0), Position::new(9, 0), true);
    let outer = blocks.at(Position::new(4, 2)).expect("enclosing block found inside the window");
    assert_eq!(blocks.list[outer].open.start, Position::new(0, 7), "real `{{` position kept");
    assert!(blocks.fill.iter().any(|(r, k)| *k as usize == outer && r.start <= Position::new(4, 2) && Position::new(4, 2) < r.end), "y is filled");
    let inner = blocks.at(Position::new(3, 2)).unwrap();
    assert_eq!(blocks.list[inner].open.start, Position::new(1, 7), "closer of a block opened above keeps its `{{`");
}

#[test]
fn skip_top_level_blocks_leaves_the_leftmost_column_plain() {
    let text = "fn a() {\n    if x {\n        y();\n    }\n}\n";
    let count = |skip: &str| {
        let (mock, mut plugin) = install_and_activate();
        blocks_only(&mock, &[("blockFill", "\"all\""), ("blockBorder", "\"all\""), ("blockSkipTopLevel", skip)]);
        let path = open(&mock, &mut plugin, "a.rs", text);
        let s = static_set(&mock, &path);
        (s.len(), s.iter().any(|i| i.range.start.character == 0 && i.range.start.line > 0))
    };
    let (all, left) = count("false");
    let (skipped, left_skipped) = count("true");
    assert!(left, "top-level border bar at column 0 by default");
    assert!(!left_skipped, "no column-0 bar when skipping top level");
    assert!(skipped > 0 && skipped < all, "inner block still drawn: {skipped} of {all}");
}
