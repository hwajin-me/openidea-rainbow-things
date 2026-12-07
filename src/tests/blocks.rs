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
    for (k, v) in [("indents", "false"), ("caretMatch", "false"), ("variables", "false")] {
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
    // One item per line from its text start: the outer block's lines
    // (with the inner `{` and `}`), the inner block's line between them.
    let spans: Vec<_> = s.iter().map(span).collect();
    assert_eq!(spans, vec![(1, 4, 1, 6), (2, 4, 2, 10), (3, 8, 3, 10), (4, 4, 4, 5), (5, 4, 5, 6)], "{s:?}");
    assert!([1, 3, 4].iter().all(|&k| bg(&s[0]) == bg(&s[k])), "one block, one color");
    assert_ne!(bg(&s[0]), bg(&s[2]), "nested block in its depth color");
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
    assert_eq!(c.iter().map(span).collect::<Vec<_>>(), vec![(3, 8, 3, 10)]);
    caret(&mock, &mut plugin, &path, 5, 5);
    let c = caret_set(&mock, &path);
    assert_eq!(c.iter().map(span).collect::<Vec<_>>(), vec![(1, 4, 1, 6), (2, 4, 2, 10), (3, 8, 3, 10), (4, 4, 4, 5), (5, 4, 5, 6)], "the whole outer inside");
    caret(&mock, &mut plugin, &path, 7, 0);
    assert!(caret_set(&mock, &path).is_empty(), "outside every block");
}

#[test]
fn scope_highlight_wins_over_block_fill() {
    let (mock, mut plugin) = install_and_activate();
    blocks_only(&mock, &[("blockFill", "\"current\"")]);
    set_scope(&mock, "highlight");
    let path = open(&mock, &mut plugin, "a.rs", NESTED);
    caret(&mock, &mut plugin, &path, 3, 8);
    let c = caret_set(&mock, &path);
    // Rows 2..=4 (`if x {` .. `}`) boxed; the block fill adds nothing there.
    assert!(c.iter().all(|i| (2..=4).contains(&i.range.start.line)), "{c:?}");
    assert!(c.iter().all(|i| i.range.start.line >= 2), "nothing above the `if` row: {c:?}");
    let padded: Vec<_> = c.iter().filter(|i| i.after.is_some()).map(|i| i.range.start.line).collect();
    assert_eq!(padded, [2, 3, 4], "each row reaches the box edge");
    assert_eq!(overlaps(&c), Vec::new());
}

#[test]
fn variable_background_selected_tints_only_the_caret_name() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("indents", "false");
    mock.set_setting("caretMatch", "false");
    set_scope(&mock, "\"none\"");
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
fn variable_background_modes() {
    let (mock, mut plugin) = install_and_activate();
    let load = |mock: &MockHost, mode: Option<&str>| {
        mock.set_setting("variablesBackgroundMode", &mode.map_or("\"\"".into(), |m| format!("\"{m}\"")));
        Settings::load().var_bg
    };
    assert_eq!(load(&mock, None), Reach::Off, "default: no variable background");
    mock.set_setting("variablesBackground", "true");
    assert_eq!(load(&mock, None), Reach::Off, "the removed old switch is ignored");
    assert_eq!(load(&mock, Some("selected")), Reach::Caret);
    assert_eq!(load(&mock, Some("all")), Reach::All);
    mock.set_setting("indents", "false");
    mock.set_setting("caretMatch", "false");
    let src = "/// `foo` doc\nfn f(foo: i32) {\nlet bar = foo;\n}\n";
    let bgs = |mock: &MockHost, path: &str| all_styled(mock, path).into_iter().filter(|i| i.colors.as_ref().is_some_and(|c| c.background.is_some())).count();
    load(&mock, Some("none"));
    let path = open(&mock, &mut plugin, "a.rs", src);
    caret(&mock, &mut plugin, &path, 2, 11);
    assert_eq!(bgs(&mock, &path), 0, "none: no variable or doc-parameter backgrounds");
    load(&mock, Some("selected"));
    plugin.handle_events(&[Event::Other { kind: "settings-changed".into(), data: String::new() }], &mock.invocation());
    caret(&mock, &mut plugin, &path, 2, 4);
    caret(&mock, &mut plugin, &path, 2, 11);
    assert!(bgs(&mock, &path) > 0 && static_set(&mock, &path).is_empty(), "selected: only the caret's variable");
    load(&mock, Some("all"));
    plugin.handle_events(&[Event::Other { kind: "settings-changed".into(), data: String::new() }], &mock.invocation());
    assert!(static_set(&mock, &path).len() >= 3, "all: every variable tinted");
}

#[test]
fn caret_moves_only_touch_the_caret_set() {
    let (mock, mut plugin) = install_and_activate();
    blocks_only(&mock, &[("blockFill", "\"current\""), ("indents", "true"), ("indentCurrentStyle", "\"off\""), ("variables", "true"), ("variablesBackgroundMode", "\"selected\"")]);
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
    blocks_only(&mock, &[("blockFill", "\"all\"")]);
    // Deep nesting: many fill segments and many bars per line.
    let unit = "fn f() {\n    if a {\n        if b {\n            if c {\n                x;\n            }\n        }\n    }\n}\n";
    let text = unit.repeat(20_000);
    let path = open(&mock, &mut plugin, "big.rs", &text);
    caret(&mock, &mut plugin, &path, 90_004, 16);
    let s = static_set(&mock, &path);
    assert!(s.len() <= MAX_ITEMS - crate::render::CARET_CAP && s.len() > 100, "{}", s.len());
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
    blocks_only(&mock, &[("blockFill", "\"all\"")]);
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
    assert!(!s.is_empty() && s.len() <= MAX_ITEMS - crate::render::CARET_CAP);
    assert!(s.iter().all(|i| i.range.start.line + WINDOW_LINES + CHECKPOINT_LINES >= line && i.range.end.line <= line + WINDOW_LINES + 1), "window only");
    assert!(s.iter().any(|i| span(i) == (line, 8, line, 10)), "the caret's inner block filled");
    assert!(s.iter().all(|i| i.range.start.line == i.range.end.line), "per-line items");
    assert_eq!(overlaps(&s), Vec::new(), "one layer per cell");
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
    let blocks = Blocks::build(&brackets, &seed, Position::new(3, 0), Position::new(9, 0), true, true);
    let outer = blocks.at(Position::new(4, 2)).expect("enclosing block found inside the window");
    assert_eq!(blocks.list[outer].open.start, Position::new(0, 7), "real `{{` position kept");
    assert!(blocks.fill.iter().any(|(r, k)| *k as usize == outer && r.start <= Position::new(4, 2) && Position::new(4, 2) < r.end), "y is filled");
    let inner = blocks.at(Position::new(3, 2)).unwrap();
    assert_eq!(blocks.list[inner].open.start, Position::new(1, 7), "closer of a block opened above keeps its `{{`");
}

#[test]
fn skip_top_level_blocks_leaves_top_level_unfilled() {
    let text = "fn a() {\n    b();\n    if x {\n        y();\n    }\n}\n";
    let lines = |skip: &str| {
        let (mock, mut plugin) = install_and_activate();
        blocks_only(&mock, &[("blockFill", "\"all\""), ("blockSkipTopLevel", skip)]);
        let path = open(&mock, &mut plugin, "a.rs", text);
        static_set(&mock, &path).iter().map(|i| i.range.start.line).collect::<std::collections::BTreeSet<_>>()
    };
    assert!(lines("false").contains(&1), "the fn block filled by default");
    let skipped = lines("true");
    assert!(!skipped.contains(&1) && skipped.contains(&3), "only the inner block when skipping top level: {skipped:?}");
}

/// Cells painted by more than one background item.
fn overlaps(items: &[StyledDecoration]) -> Vec<(u32, u32)> {
    let mut seen = std::collections::HashMap::new();
    for i in items.iter().filter(|i| !bg(i).is_empty()) {
        assert_eq!(i.range.start.line, i.range.end.line, "single-line backgrounds: {i:?}");
        for c in i.range.start.character..i.range.end.character {
            *seen.entry((i.range.start.line, c)).or_insert(0) += 1;
        }
    }
    let mut v: Vec<_> = seen.into_iter().filter(|(_, n)| *n > 1).map(|(c, _)| c).collect();
    v.sort();
    v
}

/// Nested blocks with blank lines, a closure and a shared column (`{{`).
const DEEP: &str = "fn f(a: u8) {\n    let total = a;\n\n    if a > 1 {\n        let v = total + a;\n        for i in 0..v {\n            g(i, total);\n        }\n    }\n    {{\n        total\n    }}\n}\n";


#[test]
fn per_line_fill_starts_at_the_text_and_skips_blank_lines() {
    let (mock, mut plugin) = install_and_activate();
    blocks_only(&mock, &[("blockFill", "\"all\"")]);
    let path = open(&mock, &mut plugin, "a.rs", DEEP);
    let s = static_set(&mock, &path);
    let st = &plugin.files[&path];
    assert!(!s.is_empty());
    for i in &s {
        let (lead, blank, len) = st.line_info(i.range.start.line).unwrap();
        assert_eq!(i.range.start.line, i.range.end.line, "{i:?}");
        assert!(!blank, "blank lines get no fill: {i:?}");
        assert!(i.range.start.character >= lead, "never over indentation: {i:?}");
        assert!(i.range.end.character <= len && i.range.start.character < i.range.end.character, "{i:?}");
    }
    let lines: Vec<u32> = s.iter().map(|i| i.range.start.line).collect();
    assert!(!lines.contains(&2), "blank line 2 skipped");
    assert!(!lines.contains(&0), "nothing after the opening `{{` at the line end");
    // Line 4 is the `if` block's first inner line: from its text start.
    assert!(s.iter().any(|i| span(i) == (4, 8, 4, 26)), "{s:?}");
    assert_eq!(overlaps(&s), Vec::new(), "fills of nested blocks never stack");
}

#[test]
fn no_cell_gets_two_background_layers() {
    let (mock, mut plugin) = install_and_activate();
    let common = [("indents", "true"), ("indentCurrentStyle", "\"off\""), ("caretMatch", "false"), ("variablesBackgroundMode", "\"selected\"")];
    for (k, v) in common {
        mock.set_setting(k, v);
    }
    mock.set_setting("blockFill", "\"all\"");
    let path = open(&mock, &mut plugin, "a.rs", DEEP);
    // On `total` (line 6): the selected variable's occurrences.
    caret(&mock, &mut plugin, &path, 6, 18);
    let (s, c) = (static_set(&mock, &path), caret_set(&mock, &path));
    assert!(s.iter().any(|i| bg(i).len() == 9 && i.range.start.character == 0), "indent tints and bars present");
    assert!(c.len() >= 3, "selected variable tinted: {c:?}");
    assert_eq!(overlaps(&s), Vec::new(), "static set: fills, bars and indent tints never stack: {s:?}");
    assert_eq!(overlaps(&c), Vec::new(), "caret set");
    // Every bar cell is its own: no indent tint under it.
    let n_bars = s.iter().filter(|i| i.range.end.character == i.range.start.character + 1).count();
    assert!(n_bars > 0);
    // Caret-set fills (current block, scope highlight) go around the
    // selected variable, the static tints and each other.
    mock.set_setting("blockFill", "\"current\"");
    set_scope(&mock, "\"highlight\"");
    mock.set_setting("scopeTarget", "\"bracket\"");
    plugin.handle_events(&[Event::Other { kind: "settings-changed".into(), data: String::new() }], &mock.invocation());
    caret(&mock, &mut plugin, &path, 6, 18);
    let mut all = static_set(&mock, &path);
    let c = caret_set(&mock, &path);
    assert!(c.iter().any(|i| i.range.start.line == 4), "current block filled: {c:?}");
    assert!(c.iter().any(|i| i.range.start.line == 6 && i.after.is_some()), "scope highlight on the caret's row: {c:?}");
    all.extend(c);
    assert_eq!(overlaps(&all), Vec::new(), "static and caret sets together: {all:?}");
}

#[test]
fn per_line_block_items_respect_max_items_with_indents() {
    let (mock, mut plugin) = install_and_activate();
    blocks_only(&mock, &[("blockFill", "\"all\""), ("indents", "true")]);
    let text = DEEP.repeat(15_000);
    let path = open(&mock, &mut plugin, "big.rs", &text);
    let line = 13 * 7_000 + 6;
    caret(&mock, &mut plugin, &path, line, 18);
    let s = static_set(&mock, &path);
    assert!(s.len() <= MAX_ITEMS - crate::render::CARET_CAP && s.len() > 1_000, "{}", s.len());
    assert!(s.iter().any(|i| i.range.start.line == line && i.range.start.character == 12), "the caret line filled");
    assert!(s.iter().all(|i| i.range.start.line + WINDOW_LINES >= line && i.range.end.line <= line + WINDOW_LINES), "window only");
    assert_eq!(overlaps(&s), Vec::new());
}
