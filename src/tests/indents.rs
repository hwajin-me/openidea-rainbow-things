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
    assert_eq!(bg, Some(with_alpha(&default_palette()[0], 25)));
}

#[test]
fn indent_lines_are_one_column() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("indentStyle", "\"line\"");
    let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let x = 1;\n}");
    let s = styled(&mock, &path);
    assert_eq!((s[0].range.start.character, s[0].range.end.character), (0, 1));
}

