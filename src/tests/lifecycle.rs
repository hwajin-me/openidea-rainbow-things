#[test]
fn background_change_of_unopened_file_keeps_no_state() {
    let (mock, mut plugin) = install_and_activate();
    mock.add_file(&format!("{ROOT}/b.rs"), "fn b() { () }");
    plugin.handle_events(
        &[Event::DocumentChanged(openidea_plugin::DocumentChanged {
            path: "b.rs".to_string(),
            project: Some(ROOT.to_string()),
            ..Default::default()
        })],
        &mock.invocation(),
    );
    assert!(!plugin.files.contains_key(&format!("{ROOT}/b.rs")));
}

#[test]
fn file_closed_forgets_state_and_marks() {
    let (mock, mut plugin) = install_and_activate();
    let path = open(&mock, &mut plugin, "c.rs", "fn c() { () }");
    plugin.marked.insert(path.clone());
    let data = serde_json::to_string(&path).unwrap();
    plugin.handle_events(&[Event::Other { kind: "file-closed".into(), data }], &mock.invocation());
    assert!(!plugin.files.contains_key(&path));
    assert!(!plugin.marked.contains(&path));
    // A project-relative path is matched too.
    let path = open(&mock, &mut plugin, "d.rs", "fn d() {}");
    plugin.handle_events(&[Event::Other { kind: "file-closed".into(), data: "\"d.rs\"".into() }], &mock.invocation());
    assert!(!plugin.files.contains_key(&path));
    // Ambiguous: two open files end with `g.rs`; neither is dropped.
    plugin.files.insert("/a/g.rs".into(), Default::default());
    plugin.files.insert("/b/g.rs".into(), Default::default());
    plugin.handle_events(&[Event::Other { kind: "file-closed".into(), data: "\"g.rs\"".into() }], &mock.invocation());
    assert!(plugin.files.contains_key("/a/g.rs") && plugin.files.contains_key("/b/g.rs"));
}

#[test]
fn project_closed_forgets_its_files() {
    let (mock, mut plugin) = install_and_activate();
    let path = open(&mock, &mut plugin, "e.rs", "fn e() {}");
    plugin.marked.insert(path.clone());
    plugin.files.insert("/other/x.rs".into(), Default::default());
    plugin.handle_events(&[Event::ProjectClosed(ROOT.to_string())], &mock.invocation());
    assert!(!plugin.files.contains_key(&path));
    assert!(plugin.marked.is_empty());
    assert!(plugin.files.contains_key("/other/x.rs"));
}

#[test]
fn huge_index_caps_unclosed_bracket_depth() {
    let (mock, mut plugin) = install_and_activate();
    let line = "(\n";
    let text = line.repeat(HUGE_BYTES / line.len() + 1000);
    let path = open(&mock, &mut plugin, "deep.rs", &text);
    for _ in 0..200 {
        reset_index_budget();
        plugin.continue_indexing();
    }
    let h = plugin.files[&path].huge.as_ref().unwrap();
    assert!(h.checkpoints.iter().all(|c| c.len() <= crate::huge::MAX_OPEN_DEPTH));
    // At most one full depth per checkpoint, plus small fixed overhead.
    let max = h.checkpoints.len() * (crate::huge::MAX_OPEN_DEPTH * 12 + 64);
    assert!(h.checkpoint_bytes() <= max, "{} > {max}", h.checkpoint_bytes());
    assert!(h.checkpoints.len() > 100);
}

#[test]
fn settings_change_keeps_the_caret() {
    let (mock, mut plugin) = install_and_activate();
    let path = open(&mock, &mut plugin, "f.rs", "fn f() {\n  (x)\n}\n");
    plugin.files.get_mut(&path).unwrap().caret_pos = Some((1, 3));
    plugin.handle_events(&[Event::Other { kind: "settings-changed".into(), data: String::new() }], &mock.invocation());
    assert_eq!(plugin.files[&path].caret_pos, Some((1, 3)));
}

#[test]
fn file_growing_past_the_size_limit_drops_its_scope() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("maxFileSize", "1000");
    plugin.reload_settings();
    let path = open(&mock, &mut plugin, "s.rs", "fn a() { let x = (1); }\n");
    caret(&mock, &mut plugin, &path, 0, 19);
    let big = format!("fn a() {{ let x = (1); }}\n{}", "// pad\n".repeat(300));
    mock.open_editor(&path, "rust", &big, &[]);
    plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
    caret(&mock, &mut plugin, &path, 0, 19);
}
