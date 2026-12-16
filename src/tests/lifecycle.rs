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

/// Send the host's change event for the mock editor's current version.
fn changed(mock: &MockHost, plugin: &mut RainbowThings, name: &str) {
    let change = openidea_plugin::DocumentChanged {
        path: name.to_string(),
        project: Some(ROOT.to_string()),
        version: mock.editor_version(),
        ..Default::default()
    };
    plugin.handle_events(&[Event::DocumentChanged(change)], &mock.invocation());
}

#[test]
fn an_edit_reads_the_document_once() {
    let (mock, mut plugin) = install_and_activate();
    let path = open(&mock, &mut plugin, "r.rs", "fn r() { (1) }\n");
    let reads = || crate::state::DOC_READS.get();
    // The edit's render reads the text; the marks request for the same
    // version that follows reuses it.
    mock.type_in_editor("fn s() { [2] }\n");
    let before = reads();
    changed(&mock, &mut plugin, "r.rs");
    let m = marks(&mut plugin, &path, mock.editor_version());
    assert_eq!(reads() - before, 1, "render and marks share one read");
    assert!(m.iter().any(|m| m.range.start.line == 1));
    // The text moves on between the render and the request: it rescans.
    mock.type_in_editor("fn t() { {3} }\n");
    changed(&mock, &mut plugin, "r.rs");
    mock.type_in_editor("fn u() { (4) }\n");
    let before = reads();
    let m = marks(&mut plugin, &path, mock.editor_version());
    assert_eq!(reads() - before, 1);
    assert!(m.iter().any(|m| m.range.start.line == 3), "the newest line is colored");
    assert_eq!(plugin.files[&path].version, Some(mock.editor_version()));
}

#[test]
fn bracket_dense_file_stays_under_the_memory_budget() {
    let (mock, mut plugin) = install_and_activate();
    // 30 brackets on every 31-byte line: about 2.9M brackets in 3 MB. A
    // whole-text scan of it peaked at about 240 MiB.
    let line = "((((([[[[[{{{{{}}}}}]]]]])))))\n";
    let text = line.repeat(3_000_000 / line.len());
    let mid = text.lines().count() as u32 / 2;
    assert!(text.len() < HUGE_BYTES);
    let (path, peak) = measure_peak(|| open(&mock, &mut plugin, "dense.rs", &text));
    assert!(peak < crate::state::ITEM_BUDGET / 2, "peak {} MiB", peak >> 20);
    assert!(plugin.files[&path].huge.is_some(), "windowed below the size limit");
    // A far jump may take a few calls of indexing.
    for _ in 0..10 {
        caret(&mock, &mut plugin, &path, mid, 3);
    }
    let st = &plugin.files[&path];
    assert!(!st.huge.as_ref().unwrap().pending);
    assert!(st.brackets.iter().any(|b| b.range.start.line == mid));
    assert!(st.caret.is_some(), "the caret's bracket pair is found");
    let near = Range { start: Position::new(mid - 2, 0), end: Position::new(mid + 3, 0) };
    let m = plugin.marks(&path, 1, &[near]);
    assert_eq!(m.iter().filter(|m| m.range.start.line == mid).count(), 30, "every bracket around the caret is colored");
    assert!(all_styled(&mock, &path).iter().any(|i| i.range.start.line == mid));
}

#[test]
fn only_dense_files_below_the_size_limit_are_windowed() {
    // Ordinary code just under the limit keeps the whole-text scan.
    let unit = "    /**\n     * @param items the rows\n     */\n    function total(items, count) {\n        for (const item of items) {\n            if (item.qty > count) { sum += item.price * item.qty; }\n        }\n    }\n";
    let dense_words = "a b c d e f g h i j k l m n o p\n".repeat(3_000_000 / 32);
    let dense_indents: String = (0..3_900_000 / 40).map(|i| format!("{}x\n", " ".repeat(i % 38))).collect();
    for (name, text, windowed) in [
        ("code.ts", unit.repeat(3_900_000 / unit.len()), false),
        ("words.rs", dense_words, true),
        ("indents.py", dense_indents, true),
    ] {
        let (mock, mut plugin) = install_and_activate();
        assert!(text.len() < HUGE_BYTES);
        let (path, peak) = measure_peak(|| open(&mock, &mut plugin, name, &text));
        assert_eq!(plugin.files[&path].huge.is_some(), windowed, "{name}");
        assert!(peak < crate::state::ITEM_BUDGET + (16 << 20), "{name}: peak {} MiB", peak >> 20);
    }
}


#[test]
fn activation_then_open_and_focus_do_not_repaint_the_static_set() {
    let (mock, _) = install_and_activate();
    let path = format!("{ROOT}/first.rs");
    mock.open_editor(&path, "rust", "fn f() {\n    x();\n}", &[]);
    let mut plugin = RainbowThings::default();
    plugin.activate(&mock.context("hwajin.rainbow-things")).unwrap();
    assert!(!static_set(&mock, &path).is_empty());
    let before = plugin.report.len();
    plugin.handle_events(&[Event::FileOpened(path.clone()), Event::EditorFocused(Some(path.clone()))], &mock.invocation());
    assert_eq!(plugin.report.len(), before);
    assert!(!prime_set(&mock, &path).is_empty());
}

#[test]
fn new_file_avoids_empty_decoration_writes() {
    let (mock, mut plugin) = install_and_activate();
    let path = format!("{ROOT}/plain.rs");
    mock.open_editor(&path, "rust", "f(x)", &[]);
    plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
    let sets = mock.styled_decorations();
    assert!(!sets.contains_key(&(CARET_SET.into(), path.clone())));
    assert!(!sets.contains_key(&(SET.into(), path.clone())));
    assert!(!prime_set(&mock, &path).is_empty());
}

#[test]
fn reopening_an_edited_file_clears_stale_sets() {
    let (mock, mut plugin) = install_and_activate();
    let path = format!("{ROOT}/again.rs");
    mock.open_editor(&path, "rust", "fn f() {\n    x();\n}", &[]);
    plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
    assert!(!static_set(&mock, &path).is_empty());
    assert!(plugin.marks(&path, 1, &[]).is_empty());
    plugin.render(&path);
    assert!(!prime_set(&mock, &path).is_empty());
    mock.open_editor(&path, "rust", "", &[]);
    plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
    assert!(static_set(&mock, &path).is_empty());
    assert!(prime_set(&mock, &path).is_empty());
}
