// Regressions from the full review (0.14.6).

#[test]
fn caret_and_static_sets_stay_within_the_host_limit_together() {
    let (mock, mut plugin) = install_and_activate();
    set_scope(&mock, "highlight");
    mock.set_setting("indentCurrentStyle", "\"full\"");
    mock.set_setting("blockFill", "\"current\"");
    // A static set near its own cap.
    mock.set_setting("bracketBackgroundMode", "\"all\"");
    mock.set_setting("variablesBackgroundMode", "\"all\"");
    // 4,000 deeply indented lines inside one block: thousands of items each.
    let body = "            let a = (1, [2], {3});\n".repeat(4000);
    let text = format!("fn f() {{\n    {{\n        {{\n{body}        }}\n    }}\n}}\n");
    let path = open(&mock, &mut plugin, "dense.rs", &text);
    caret(&mock, &mut plugin, &path, 2000, 14);
    let sets = mock.styled_decorations();
    let n = |set: &str| sets.get(&(set.to_string(), path.clone())).map_or(0, Vec::len);
    eprintln!("sets {} + {}", n(SET), n(CARET_SET));
    assert!(n(SET) + n(CARET_SET) <= MAX_ITEMS, "{} + {}", n(SET), n(CARET_SET));
    assert!(n(CARET_SET) > 0 && n(SET) > 0);
    assert!(!mock.logs().iter().any(|(_, m)| m.contains("failed")), "no rejected publish");
}

#[test]
fn caret_move_before_file_opened_scans_the_file() {
    let (mock, mut plugin) = install_and_activate();
    let path = format!("{ROOT}/late.rs");
    mock.open_editor(&path, "rust", "fn f() {\n    let a = (1);\n}\n", &[(1, 4, 1, 4)]);
    // A reactivated plugin: the first event is a caret move.
    caret(&mock, &mut plugin, &path, 1, 12);
    assert!(!plugin.files[&path].brackets.is_empty(), "scanned on the caret move");
}

#[test]
fn a_setting_changed_after_reset_can_return_to_its_old_value() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("brackets", "false");
    plugin.reload_settings();
    plugin.run_command("reset-defaults", &mock.invocation(), None).unwrap();
    assert!(plugin.reload_settings().brackets, "reset to the default");
    mock.set_setting("brackets", "true");
    plugin.reload_settings();
    mock.set_setting("brackets", "false");
    assert!(!plugin.reload_settings().brackets, "the user's false applies again");
}

#[test]
fn project_closed_is_subscribed() {
    let (mock, _plugin) = install_and_activate();
    assert!(mock.subscriptions().contains(&openidea_plugin::EventKind::ProjectClosed));
}

#[test]
fn window_seed_with_a_dropped_angle_pairs_closers_with_their_brace() {
    use crate::scanner::Open;
    // Above the window: `{` at 0:7, then a guessed `<` at 1:5 never closed.
    let seed = vec![Open { ch: '{', line: 0, col: 7 }, Open { ch: '<', line: 1, col: 5 }];
    let text = "    a;\n}\nb\n";
    let scanned = crate::scanner::scan(text, &crate::scanner::Lang::for_path("a.rs"), Default::default());
    let mut kinds = crate::scanner::Kinds::default();
    kinds.per_kind = true;
    let run = crate::scanner::scan_brackets_range(&scanned, kinds, 0, text.len(), 2, &seed, true);
    let mut brackets = run.brackets;
    for b in &mut brackets {
        if b.partner.is_none() {
            b.outside = true;
        }
    }
    let blocks = crate::blocks::Blocks::build(&brackets, &seed, Position::new(2, 0), Position::new(5, 0), true, true);
    assert_eq!(blocks.list.len(), 1, "{:?}", blocks.list.iter().map(|b| (b.open, b.close)).collect::<Vec<_>>());
    assert_eq!(blocks.list[0].open.start, Position::new(0, 7));
    assert_eq!(blocks.list[0].close.start, Position::new(3, 0), "closed by the window's `}}`, not spanning");
    assert_eq!(blocks.list[0].depth, 0);
}

#[test]
fn refresh_republishes_even_when_nothing_changed() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    let path = open(&mock, &mut plugin, "r.rs", "fn f() {\n    (1)\n}\n");
    assert!(!all_styled(&mock, &path).is_empty() || !marks(&mut plugin, &path, 1).is_empty());
    let _ = openidea_plugin::host::clear_decorations(SET);
    let _ = openidea_plugin::host::clear_decorations(CARET_SET);
    let before = mock.styled_decorations().len();
    plugin.run_command("refresh", &mock.invocation(), None).unwrap();
    assert!(mock.styled_decorations().len() >= before);
    assert!(plugin.files[&path].published.is_some(), "sent again");
}

#[test]
fn scope_command_in_a_comment_of_an_open_file_highlights_nothing() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indents", "false");
    let path = open(&mock, &mut plugin, "c.rs", "fn f() {\n    // note\n    let a = 1;\n}\n");
    caret(&mock, &mut plugin, &path, 1, 7);
    plugin.run_command("scope-highlight", &mock.invocation(), None).unwrap();
    assert!(all_styled(&mock, &path).iter().all(|i| i.after.is_none()), "no scope rows in a comment");
    caret(&mock, &mut plugin, &path, 2, 6);
    assert!(all_styled(&mock, &path).iter().any(|i| i.after.is_some()), "scope rows in code");
}

#[test]
fn dense_file_lines_past_the_first_window_get_items_on_a_caret_move() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indentCurrentStyle", "\"off\"");
    // 2,000 lines, five indent levels each: over the static-cap threshold.
    let text = "                    x\n".repeat(2000);
    let path = open(&mock, &mut plugin, "d.py", &text);
    let at = |mock: &MockHost| all_styled(mock, &path).iter().any(|i| i.range.start.line == 1900);
    caret(&mock, &mut plugin, &path, 0, 0);
    assert!(plugin.files[&path].published_window.is_some(), "windowed");
    caret(&mock, &mut plugin, &path, 1900, 0);
    assert!(at(&mock), "line 1900 decorated after the caret got there");
}

#[test]
fn doc_parameters_are_not_cut_out_of_a_scope_fill_without_their_tint() {
    let (mock, mut plugin) = install_and_activate();
    set_scope(&mock, "highlight");
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indents", "false");
    let text = "fn f(foo: u8) {\n    /// @param foo the foo\n    let a = foo;\n}\n";
    let path = open(&mock, &mut plugin, "p.rs", text);
    caret(&mock, &mut plugin, &path, 2, 8);
    let col = "    /// @param ".len() as u32;
    let covered = all_styled(&mock, &path).iter().any(|i| i.range.start.line == 1 && i.range.start.character <= col && col < i.range.end.character);
    assert!(covered, "the parameter name is inside the fill");
}

#[test]
fn windows_paths_close_and_extensions() {
    assert_eq!(crate::settings::file_ext("C:\\my.proj\\Makefile"), "");
    assert_eq!(crate::settings::file_ext("C:\\p\\a.RS"), "rs");
    let (mock, mut plugin) = install_and_activate();
    let path = open(&mock, &mut plugin, "w.rs", "fn w() { () }");
    let win = path.replace('/', "\\");
    plugin.handle_events(&[Event::Other { kind: "file-closed".into(), data: serde_json::to_string(&win).unwrap() }], &mock.invocation());
    assert!(!plugin.files.contains_key(&path), "a backslash path closes the file");
}
