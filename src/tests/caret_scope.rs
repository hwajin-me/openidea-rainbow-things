#[test]
fn bracket_at_caret() {
    let out = scan_brackets("f(x)");
    assert_eq!(scanner::bracket_at(&out, 0, 1), Some(0));
    assert_eq!(scanner::bracket_at(&out, 0, 4), Some(1));
    assert_eq!(scanner::bracket_at(&out, 0, 0), None);
}

#[test]
fn caret_pair_is_tinted_only_when_selected() {
    let (mock, mut plugin) = install_and_activate();
    set_scope(&mock, "\"none\"");
    let path = open(&mock, &mut plugin, "a.rs", "f(x)");
    caret(&mock, &mut plugin, &path, 0, 1);
    let c = default_palette()[0].clone();
    assert!(styled(&mock, &path).is_empty(), "no background by default");
    let s = all_styled(&mock, &path);
    assert_eq!(s.len(), 2, "pair still underlined by default");
    assert!(s.iter().all(|i| i.style == "underline" && i.colors.as_ref().unwrap().background.is_none()), "{s:?}");
    mock.set_setting("bracketBackgroundMode", "\"selected\"");
    plugin.handle_events(&[Event::Other { kind: "settings-changed".into(), data: String::new() }], &mock.invocation());
    caret(&mock, &mut plugin, &path, 0, 0);
    caret(&mock, &mut plugin, &path, 0, 1);
    let s = styled(&mock, &path);
    assert_eq!(s.len(), 2, "only the caret pair, no other bracket: {s:?}");
    let tint = with_alpha(&c, 45);
    assert!(s.iter().all(|i| i.colors.as_ref().unwrap().background.as_deref() == Some(tint.as_str())));
    assert!(marks(&mut plugin, &path, 1).iter().all(|m| dark(m) == c), "text keeps its rainbow color");
}

#[test]
fn caret_pair_is_inverted() {
    let (mock, mut plugin) = install_and_activate();
    set_scope(&mock, "\"none\"");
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
fn scope_highlight_tints_every_row_of_the_block_to_one_edge() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indents", "false");
    set_scope(&mock, "\"highlight\"");
    // Rows 1..=5 are the `if` block; row 3 is blank; the longest row is 2 (18 chars).
    let path = open(&mock, &mut plugin, "a.rs", "fn f() {\n    if x {\n        g(a, [b]);\n\n        h();\n    }\n}\n");
    caret(&mock, &mut plugin, &path, 2, 14);
    let s = all_styled(&mock, &path);
    let c = default_palette()[1].clone();
    let bg = with_alpha(&c, 6);
    let rows: Vec<_> = s.iter().filter(|i| i.after.is_none()).map(|i| (i.range.start.line, i.range.start.character, i.range.end.character)).collect();
    assert_eq!(rows, [(1, 0, 10), (2, 0, 18), (4, 0, 12), (5, 0, 5)], "each non-blank row from column 0 to its end");
    // Every row, blank ones too, is padded to the same right edge.
    let pads: Vec<_> = s.iter().filter_map(|i| i.after.as_ref().map(|a| (i.range.start.line, i.range.start.character as usize + a.chars().count()))).collect();
    assert_eq!(pads, [(1, 19), (2, 19), (3, 19), (4, 19), (5, 19)]);
    assert!(s.iter().all(|i| i.colors.as_ref().unwrap().background.as_deref() == Some(bg.as_str())));
    assert!(s.iter().all(|i| i.style.is_empty()), "no border marks with highlight only");
}

#[test]
fn scope_restrain_and_none() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indents", "false");
    let reload = |plugin: &mut RainbowThings| {
        let events = [Event::Other { kind: "settings-changed".to_string(), data: String::new() }];
        plugin.handle_events(&events, &mock.invocation());
    };
    let path = open(&mock, &mut plugin, "a.rs", "x;\nfn f() {\n    let a = 1;\n\n    let b = 2;\n}\nx");
    set_scope(&mock, "\"restrain\"");
    reload(&mut plugin);
    caret(&mock, &mut plugin, &path, 4, 6);
    let s: Vec<_> = all_styled(&mock, &path).into_iter().filter(|i| i.style == "muted").collect();
    assert_eq!(s.len(), 2, "{s:?}");
    assert_eq!((s[1].range.end.line, s[1].range.end.character), (6, 1));
    set_scope(&mock, "\"none\"");
    reload(&mut plugin);
    caret(&mock, &mut plugin, &path, 2, 6);
    assert!(all_styled(&mock, &path).is_empty(), "scope off: nothing");
}

#[test]
fn scope_follows_edits() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    set_scope(&mock, "\"highlight\"");
    mock.set_setting("scopeTarget", "\"bracket\"");
    let path = open(&mock, &mut plugin, "a.rs", "f(a, [b])");
    caret(&mock, &mut plugin, &path, 0, 7);
    mock.open_editor(&path, "rust", "(z) f(a, [b])", &[]);
    plugin.render(&path);
    assert_eq!(styled(&mock, &path).len(), 2, "the row and its padding");
    let st = &plugin.files[&path];
    assert_eq!(st.scope.map(|i| st.brackets[i].range.start.character), Some(5), "f( ) recomputed from the caret, not the old index");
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
    assert!(all_styled(&mock, &path).iter().any(|i| i.after.is_some()), "the scope box");
}

#[test]
fn caret_indent_and_scope_highlight_together() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    set_scope(&mock, "highlight");
    mock.set_setting("indentOpacity", "10");
    plugin.settings = None;
    let text = "fn f() {\n    if a {\n        b;\n\n        c;\n    }\n}\n";
    let path = open(&mock, &mut plugin, "a.rs", text);
    caret(&mock, &mut plugin, &path, 2, 9);
    let s = styled(&mock, &path);
    // Current indent: level 1 on lines 2 and 4 (blank line 3 bridges).
    let cur: Vec<_> = s.iter().filter(|i| i.range.start.character == 4 && i.range.end.character == 5).map(|i| i.range.start.line).collect();
    assert!(cur.contains(&2) && cur.contains(&4), "{s:?}");
    // The `if` block's rows are highlighted, its indentation left to the indent tints.
    assert!(s.iter().any(|i| i.range.start.line == 2 && i.range.start.character == 8), "{s:?}");
}

#[test]
fn caret_match_can_be_disabled() {
    let (mock, mut plugin) = install_and_activate();
    set_scope(&mock, "\"none\"");
    mock.set_setting("caretMatch", "false");
    let path = open(&mock, &mut plugin, "a.rs", "f(x)");
    caret(&mock, &mut plugin, &path, 0, 1);
    assert!(styled(&mock, &path).is_empty());
}

#[test]
fn tag_scope_highlight_and_restrain_for_html_and_jsx() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indents", "false");
    mock.set_setting("scopeTarget", "\"bracket\"");
    let path = open(&mock, &mut plugin, "a.tsx", "<div><span>hi {foo(1)}</span></div>");
    // Caret on `hi` inside `<span>` (outside `{...}`): innermost scope is `<span>...</span>`.
    caret(&mock, &mut plugin, &path, 0, 12);
    plugin.run_command("scope-restrain", &mock.invocation(), None).unwrap();
    let items = all_styled(&mock, &path);
    let muted: Vec<_> = items.iter().filter(|i| i.style == "muted").collect();
    let hi: Vec<_> = items.iter().filter(|i| i.style == "highlight").collect();
    assert_eq!(muted.len(), 2, "before <span> and after </span> dimmed: {items:?}");
    assert_eq!(muted[0].range.end.character, 5, "<div> before <span>");
    assert_eq!(muted[1].range.start.character, 29, "</div> after </span>");
    assert_eq!(hi.len(), 2, "opening and closing tag highlighted: {items:?}");
    assert_eq!((hi[0].range.start.character, hi[0].range.end.character), (5, 11));
    assert_eq!((hi[1].range.start.character, hi[1].range.end.character), (22, 29));

    // Caret inside `foo(1)`: innermost scope is `(1)` rather than `<span>`.
    caret(&mock, &mut plugin, &path, 0, 19);
    let hi: Vec<_> = all_styled(&mock, &path).into_iter().filter(|i| i.style == "highlight").collect();
    assert_eq!(hi.len(), 2);
    assert_eq!((hi[0].range.start.character, hi[1].range.start.character), (18, 20));
}

#[test]
fn scope_commands_are_independent_per_file_and_clear_on_edit() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indents", "false");
    mock.set_setting("scopeClearOnEdit", "true");
    let a = open(&mock, &mut plugin, "a.rs", "fn a() {\n    let x = 1;\n}\n");
    let b = open(&mock, &mut plugin, "b.rs", "fn b() {\n    let y = 2;\n}\n");
    caret(&mock, &mut plugin, &a, 1, 6);
    caret(&mock, &mut plugin, &b, 1, 6);

    // Focus file `a` and enable restrain: only `a` is dimmed, `b` stays clean.
    mock.open_editor(&a, "rust", "fn a() {\n    let x = 1;\n}\n", &[]);
    plugin.run_command("scope-restrain", &mock.invocation(), None).unwrap();
    assert!(all_styled(&mock, &a).iter().any(|i| i.style == "muted"), "a is dimmed");
    assert!(all_styled(&mock, &b).iter().all(|i| i.style != "muted"), "b stays independent");

    // Editing `a` clears its command-toggled scope when scopeClearOnEdit is on.
    plugin.handle_events(
        &[Event::DocumentChanged(openidea_plugin::DocumentChanged {
            path: "a.rs".to_string(),
            project: Some(ROOT.to_string()),
            ..Default::default()
        })],
        &mock.invocation(),
    );
    assert!(all_styled(&mock, &a).iter().all(|i| i.style != "muted"), "edit cleared a's scope");
}


const BLOCK_SRC: &str = "fn f() {\n    if x {\n        g(a, [b]);\n\n        h();\n    }\n}\n";

fn bg_items(mock: &MockHost, path: &str) -> Vec<StyledDecoration> {
    styled(mock, path).into_iter().filter(|i| i.style.is_empty() && i.colors.as_ref().is_some_and(|c| c.background.is_some())).collect()
}

#[test]
fn scope_block_target_fills_the_enclosing_block_not_the_call() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indents", "false");
    set_scope(&mock, "\"highlight\"");
    let path = open(&mock, &mut plugin, "a.rs", BLOCK_SRC);
    // Caret inside `[b]` of the call: the scope is the `if x { }` block.
    caret(&mock, &mut plugin, &path, 2, 14);
    let s = bg_items(&mock, &path);
    let lines: std::collections::BTreeSet<_> = s.iter().map(|i| i.range.start.line).collect();
    assert!(lines.contains(&2) && lines.contains(&4), "both inner lines filled: {s:?}");
    assert!(s.iter().all(|i| (1..=5).contains(&i.range.start.line)), "nothing outside `if` block: {s:?}");
    assert!(!s.iter().any(|i| i.range.start.line == 2 && i.range.start.character == 14 && i.range.end.character == 15),
        "not just the [b] interior: {s:?}");
    // Bracket target keeps the innermost pair.
    mock.set_setting("scopeTarget", "\"bracket\"");
    plugin.handle_events(&[Event::Other { kind: "settings-changed".into(), data: String::new() }], &mock.invocation());
    caret(&mock, &mut plugin, &path, 2, 14);
    let s = bg_items(&mock, &path);
    assert!(s.iter().all(|i| i.range.start.line == 2), "only inside [b]: {s:?}");
}

#[test]
fn scope_indent_styles_light_the_blocks_indents() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indentCurrentStyle", "\"off\"");
    mock.set_setting("indentStyle", "\"block\"");
    for (style, fill, indent) in [
        ("indent", false, true),
        ("highlight+indent", true, true),
        ("highlight", true, false),
    ] {
        set_scope(&mock, &format!("\"{style}\""));
        plugin.settings = None;
        let s = plugin.settings();
        assert_eq!((s.scope, s.scope_fill, s.scope_indent), (true, fill, indent), "{style}");
    }
    set_scope(&mock, "\"indent\"");
    plugin.settings = None;
    let path = open(&mock, &mut plugin, "a.rs", BLOCK_SRC);
    caret(&mock, &mut plugin, &path, 2, 9);
    let s = mock.styled_decorations().get(&(CARET_SET.to_string(), path.clone())).cloned().unwrap_or_default();
    // Indent cells of lines 2 and 4 (two levels each), none outside the block.
    let cells: Vec<_> = s.iter().map(|i| (i.range.start.line, i.range.start.character)).collect();
    assert_eq!(cells, [(1, 0), (2, 0), (2, 4), (4, 0), (4, 4), (5, 0)], "every row's whole indentation, `{{` and `}}` rows too");
}

#[test]
fn block_target_ignores_calls_and_one_line_braces() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indents", "false");
    set_scope(&mock, "\"highlight\"");
    // Top-level call, one-line `{ }`, and no block at all: nothing.
    let path = open(&mock, &mut plugin, "a.rs", "foo(a, [b]);\nlet s = S { x: 1 };\n");
    for (l, c) in [(0, 5), (0, 8), (1, 13)] {
        caret(&mock, &mut plugin, &path, l, c);
        assert!(all_styled(&mock, &path).is_empty(), "({l}, {c})");
    }
    let path = open(&mock, &mut plugin, "a.py", "def f():\n    g(x)\n");
    caret(&mock, &mut plugin, &path, 1, 6);
    let caret_items = mock.styled_decorations().get(&(CARET_SET.to_string(), path.clone())).cloned().unwrap_or_default();
    assert!(caret_items.is_empty(), "python call: {caret_items:?}");
    // Inside a call within a real block: the block.
    let path = open(&mock, &mut plugin, "b.rs", "fn f() {\n    g(x, |y| { y });\n}\n");
    caret(&mock, &mut plugin, &path, 1, 16);
    let rows: std::collections::BTreeSet<_> = all_styled(&mock, &path).iter().map(|i| i.range.start.line).collect();
    assert_eq!(rows.into_iter().collect::<Vec<_>>(), [0, 1, 2], "the fn block, not the one-line closure");
}

#[test]
fn no_block_scope_inside_comments() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indents", "false");
    set_scope(&mock, "highlight");
    let src = "fn f() {\n    // note (a) { b }\n    let x = 1; /* c\n    d */\n    let y = \"// no\";\n}\n";
    let path = open(&mock, &mut plugin, "a.rs", src);
    let scoped = |mock: &MockHost| !all_styled(mock, &path).is_empty();
    caret(&mock, &mut plugin, &path, 2, 6);
    assert!(scoped(&mock), "code: block shown");
    for (l, c) in [(1, 6), (1, 13), (2, 17), (3, 5)] {
        caret(&mock, &mut plugin, &path, l, c);
        assert!(!scoped(&mock), "comment at ({l}, {c})");
    }
    caret(&mock, &mut plugin, &path, 4, 15);
    assert!(scoped(&mock), "a string holding // is not a comment");
    caret(&mock, &mut plugin, &path, 2, 6);
    assert!(scoped(&mock), "back in code");
}


/// Highlight Current Scope on a line longer than the padding cap (UTF-16
/// columns) must not underflow the padding width.
fn scope_command_on_long_line(body: &str) {
    let (mock, mut plugin) = install_and_activate();
    let text = format!("fn main() {{\n    let value = \"{body}\";\n    let b = 1;\n}}\n");
    let path = open(&mock, &mut plugin, "long.rs", &text);
    caret(&mock, &mut plugin, &path, 1, 6);
    plugin.run_command("scope-highlight", &mock.invocation(), None).unwrap();
    let items = all_styled(&mock, &path);
    assert!(items.iter().filter_map(|i| i.after.as_ref()).all(|a| a.len() <= 401), "bounded padding");
    assert!(items.iter().any(|i| i.after.is_some()), "short rows still padded");
}

#[test]
fn scope_command_on_long_ascii_line() {
    scope_command_on_long_line(&"x".repeat(500));
}

#[test]
fn scope_command_on_long_non_bmp_line() {
    scope_command_on_long_line(&"😀".repeat(250));
}

#[test]
fn scope_frame_tracks_the_inner_block_and_skips_comments() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("scopeBorder", "true");
    mock.set_setting("indents", "false");
    mock.set_setting("caretMatch", "false");
    let path = open(&mock, &mut plugin, "frame.rs", "fn f() {\n  if yes {\n    go();\n\n    // hidden\n  }\n}");
    caret(&mock, &mut plugin, &path, 2, 5);
    let items = caret_set(&mock, &path);
    let ends: Vec<_> = items.iter().filter_map(|i| i.after.as_ref().map(|a| (i.range.start.line, a.chars().last().unwrap()))).collect();
    assert_eq!(ends, [(1, '┐'), (2, '│'), (3, '│'), (4, '│'), (5, '┘')]);
    assert!(items.iter().any(|i| i.after.as_ref().is_some_and(|a| a.starts_with('│'))));
    assert!(!items.iter().any(|i| i.range.start.line == 2 && i.range.end.character > 1 && i.after.is_none()));
    caret(&mock, &mut plugin, &path, 4, 9);
    assert!(caret_set(&mock, &path).is_empty());
}

#[test]
fn inline_frame_stops_at_the_selected_brackets() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("scopeBorder", "true");
    mock.set_setting("scopeTarget", "\"bracket\"");
    mock.set_setting("caretMatch", "false");
    let path = open(&mock, &mut plugin, "frame.rs", "before(foo[xx]) + tail");
    caret(&mock, &mut plugin, &path, 0, 12);
    let items = caret_set(&mock, &path);
    assert_eq!(items.len(), 1);
    assert_eq!(span(&items[0]), (0, 10, 0, 14));
}

#[test]
fn scope_padding_and_style_changes_invalidate_the_digest() {
    let mut item = crate::render::deco(Range::default(), None, None);
    item.after = Some("   ".into());
    item.style = "added".into();
    let before = digest(&[item.clone()]);
    item.after = Some("  │".into());
    assert_ne!(before, digest(&[item.clone()]));
    item.after = Some("   ".into());
    item.style = "muted".into();
    assert_ne!(before, digest(&[item]));
}

#[test]
fn scope_frame_does_not_double_tint_indents() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("scopeBorder", "true");
    mock.set_setting("indentCurrentStyle", "\"off\"");
    mock.set_setting("caretMatch", "false");
    let path = open(&mock, &mut plugin, "frame.rs", "fn f() {\n    go();\n}");
    caret(&mock, &mut plugin, &path, 1, 5);
    let items = all_styled(&mock, &path);
    assert!(items.iter().any(|i| i.after.is_some()));
    assert!(overlaps(&items).is_empty());
}
