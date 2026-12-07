#[test]
fn brackets_have_no_background_by_default() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    for name in ["b.rs", "c.ts", "d.toml"] {
        let path = open(&mock, &mut plugin, name, "f(x)\nlet g = (a) => a;\n");
        caret(&mock, &mut plugin, &path, 1, 0);
        assert!(styled(&mock, &path).iter().all(|i| i.colors.as_ref().is_none_or(|c| c.background.is_none())), "{name}");
    }
}

#[test]
fn bracket_depths() {
    let out = scan_brackets("a(b[c])d(e)");
    let depths: Vec<usize> = out.iter().map(|b| b.depth as usize).collect();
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
fn html_tag_names_follow_depth() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("tagNames", "true");
    let path = open(&mock, &mut plugin, "a.html", "<div><span>x</span></div>");
    let m = marks(&mut plugin, &path, 1);
    let p = default_palette();
    let tag = |c: u32| m.iter().find(|m| m.range.start.character == c).map(|m| dark(m).to_string());
    assert_eq!(tag(1), Some(p[0].clone()));
    assert_eq!(tag(6), Some(p[1].clone()));
    assert_eq!(tag(21), Some(p[0].clone()), "</div");
}

#[test]
fn brackets_and_arrows_get_backgrounds_with_all() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("bracketBackgroundMode", "\"all\"");
    set_scope(&mock, "\"none\"");
    let path = open(&mock, &mut plugin, "a.ts", "f(x)\nconst g = (a) => a;\n");
    let s = styled(&mock, &path);
    assert_eq!(s.iter().filter(|i| i.colors.as_ref().is_some_and(|c| c.background.is_some())).count(), 5, "4 brackets + arrow: {s:?}");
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
fn bracket_background_option() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("bracketBackgroundOpacity", "30");
    let path = open(&mock, &mut plugin, "a.rs", "f(x)");
    assert!(styled(&mock, &path).is_empty(), "opacity alone does nothing with mode none");
    mock.set_setting("bracketBackgroundMode", "\"all\"");
    plugin.handle_events(&[Event::Other { kind: "settings-changed".into(), data: String::new() }], &mock.invocation());
    let c = default_palette()[0].clone();
    let s = styled(&mock, &path);
    assert_eq!(s.len(), 2);
    assert!(s.iter().all(|i| i.colors.as_ref().unwrap().background.as_deref() == Some(with_alpha(&c, 30).as_str())));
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
    assert_eq!(run.arrows[0].1, brace.depth as usize);
    // Rainbow Brackets' light scheme for its dark colors.
    assert_eq!(palette::light_of("#e8ba36"), Some("#3f9101"));
    assert_eq!(palette::light_of("#123456"), None);
}

#[test]
fn fifteen_depths_get_distinct_colors() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("colors", "15");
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
fn per_kind_depth_matches_rainbow_brackets() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("bracketDepthPerKind", "true");
    plugin.reload_settings();
    let path = open(&mock, &mut plugin, "a.rs", "#[derive(Debug)]\nfn f(a: Vec<(u8, u8)>) { g(h(1)) }\n");
    let depths: Vec<_> = plugin.files[&path].brackets.iter().map(|b| (b.ch, b.depth)).collect();
    assert_eq!(&depths[..4], &[('[', 0), ('(', 0), (')', 0), (']', 0)], "{depths:?}");
    assert!(depths.contains(&('(', 1)), "nested round brackets still go deeper: {depths:?}");
    assert!(depths.contains(&('{', 0)), "{depths:?}");
}

#[test]
fn python_brackets_and_arrows_get_tints_automatically() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    // Python's highlighting paints over plugin text colors: brackets are
    // tinted even with the bracket background mode at `none`.
    let path = open(&mock, &mut plugin, "a.py", "f(x)\ng = lambda a: [a]\n");
    let s = styled(&mock, &path);
    assert_eq!(s.len(), 4, "f( ) and [ ]: {s:?}");
    let c = default_palette()[0].clone();
    assert_eq!(s[0].colors.as_ref().unwrap().background.as_deref(), Some(with_alpha(&c, 35).as_str()));
    // Variables keep no background unless asked for.
    assert!(s.iter().all(|i| i.range.end.character - i.range.start.character == 1), "brackets only, no word tints: {s:?}");
}
