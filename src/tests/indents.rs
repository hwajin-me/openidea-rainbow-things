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
fn indents_are_styled_backgrounds() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("indentStyle", "\"block\"");
    let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let x = (1);\n}");
    let s = styled(&mock, &path);
    assert_eq!(s.len(), 1);
    let bg = s[0].colors.as_ref().and_then(|c| c.background.clone());
    assert_eq!(bg, Some(with_alpha(&resolve("indent-rainbow-pastel", "")[0], 15)));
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
fn selected_indents_follow_the_caret() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("indentsReach", "\"selected\"");
    mock.set_setting("indentStyle", "\"block\"");
    let path = open(&mock, &mut plugin, "a.rs", "fn a() {\n    if x {\n        y();\n    }\n}\nfn b() {\n    let y = 2;\n}");
    assert!(styled(&mock, &path).is_empty(), "no indent tint before the caret arrives");
    caret(&mock, &mut plugin, &path, 2, 9);
    let guides: Vec<(u32, u32, u32)> = all_styled(&mock, &path).iter()
        .filter(|d| d.range.end.character == d.range.start.character + 4)
        .map(|d| (d.range.start.line, d.range.start.character, d.range.end.character)).collect();
    // One guide at the `if` block's column, only inside it.
    assert!(guides.contains(&(2, 4, 8)), "{guides:?}");
    assert!(guides.iter().all(|g| g.0 == 2), "{guides:?}");
}

#[test]
fn related_indents_guide_every_enclosing_block() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("indentsReach", "\"related\"");
    let path = open(&mock, &mut plugin, "a.rs", "fn a() {\n    if x {\n        y();\n    }\n}");
    caret(&mock, &mut plugin, &path, 2, 9);
    let lines: Vec<(u32, u32)> = all_styled(&mock, &path).iter()
        .filter(|d| d.range.end.character == d.range.start.character + 4)
        .map(|d| (d.range.start.line, d.range.start.character)).collect();
    assert!(lines.contains(&(1, 0)) && lines.contains(&(2, 0)) && lines.contains(&(3, 0)), "outer guide too: {lines:?}");
}



#[test]
fn related_outer_blocks_fade() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("indentsReach", "\"related\"");
    mock.set_setting("indentGuideOpacity", "40");
    mock.set_setting("indentGuideFade", "true");
    let path = open(&mock, &mut plugin, "a.rs", "fn a() {\n    if x {\n        y();\n    }\n}");
    caret(&mock, &mut plugin, &path, 2, 9);
    let bg = |c: u32| all_styled(&mock, &path).iter()
        .find(|d| d.range.start.line == 2 && d.range.start.character == c && d.range.end.character == c + 4)
        .and_then(|d| d.colors.as_ref()?.background.clone()).unwrap();
    assert!(bg(4).ends_with(&format!("{:02x}", 40 * 255 / 100)) || bg(4).len() == 9, "{}", bg(4));
    assert_ne!(bg(0)[7..], bg(4)[7..], "outer block is fainter");
}

/// A caret deep in a long block still gets its guide: guides are drawn on
/// the lines around the caret, not on the block's first lines only.
#[test]
fn selected_guide_reaches_a_caret_deep_in_a_long_block() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("indentsReach", "\"selected\"");
    mock.set_setting("indentStyle", "\"block\"");
    mock.set_setting("indentBaseTint", "false");
    let mut text = String::from("fn a() {\n");
    for i in 0..5000 {
        text.push_str(&format!("    let v{i} = {i};\n"));
    }
    text.push_str("}\n");
    let path = open(&mock, &mut plugin, "a.rs", &text);
    caret(&mock, &mut plugin, &path, 4000, 6);
    let lines: Vec<u32> = all_styled(&mock, &path).iter()
        .filter(|d| (d.range.start.character, d.range.end.character) == (0, 4))
        .map(|d| d.range.start.line).collect();
    assert!(lines.contains(&4000), "guide at the caret's line");
    assert!(lines.iter().all(|l| l.abs_diff(4000) <= crate::huge::WINDOW_LINES), "only around the caret: {:?}..{:?}", lines.first(), lines.last());
}
