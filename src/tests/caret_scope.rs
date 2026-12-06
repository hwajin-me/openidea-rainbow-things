#[test]
fn bracket_at_caret() {
    let out = scan_brackets("f(x)");
    assert_eq!(scanner::bracket_at(&out, 0, 1), Some(0));
    assert_eq!(scanner::bracket_at(&out, 0, 4), Some(1));
    assert_eq!(scanner::bracket_at(&out, 0, 0), None);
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
    mock.set_setting("scopeStyle", "\"highlight\"");
    let path = open(&mock, &mut plugin, "a.rs", "f(a, [b, c])");
    caret(&mock, &mut plugin, &path, 0, 7);
    let s = styled(&mock, &path);
    assert_eq!(s.len(), 1);
    assert_eq!((s[0].range.start.character, s[0].range.end.character), (6, 10), "inside [ ]");
    let c = default_palette()[1].clone();
    assert_eq!(s[0].colors.as_ref().unwrap().background.as_deref(), Some(with_alpha(&c, 6).as_str()));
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
fn scope_follows_edits() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("scopeStyle", "\"highlight\"");
    let path = open(&mock, &mut plugin, "a.rs", "f(a, [b])");
    caret(&mock, &mut plugin, &path, 0, 7);
    mock.open_editor(&path, "rust", "(z) f(a, [b])", &[]);
    plugin.render(&path);
    let s = styled(&mock, &path);
    assert_eq!(s.len(), 1);
    assert_eq!(s[0].range.start.character, 6, "inside f( ), recomputed from the caret, not the old index");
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
fn caret_match_can_be_disabled() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("scopeBackground", "false");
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

