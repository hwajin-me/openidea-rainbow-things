#[test]
fn word_occurrences() {
    let out = scan_words("let foo = bar + foo; // nope\ns = \"not a word\";");
    let texts: Vec<&str> = out.iter().map(|w| w.text).collect();
    assert_eq!(texts, ["let", "foo", "bar", "foo", "s"]);
    let foo: Vec<(u32, u32)> =
        out.iter().filter(|w| w.text == "foo").map(|w| (w.range.start.character, w.range.end.character)).collect();
    assert_eq!(foo, [(4, 7), (16, 19)]);
    assert!(scan_words("call(x)")[0].call);
}

#[test]
fn unicode_words_use_utf16_columns() {
    let out = scan_words("let 😀aa = 1;");
    assert_eq!(out[0].text, "let");
    assert_eq!((out[1].range.start.character, out[1].range.end.character), (6, 8));
}

#[test]
fn syntax_marks_color_brackets_and_variables() {
    let (mock, mut plugin) = install_and_activate();
    let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let xy = (1);\n}");
    let m = marks(&mut plugin, &path, 1);
    let pal = default_palette();
    let brackets: Vec<_> = m.iter().filter(|m| m.range.end.character - m.range.start.character == 1).collect();
    assert_eq!(brackets.len(), 6);
    assert_eq!(dark(brackets[0]), pal[0]);
    assert_eq!(dark(brackets[3]), pal[1], "inner ( is one level deeper");
    assert!(brackets[0].foreground.as_ref().unwrap().light != pal[0], "light themes get a darker shade");
    let words: Vec<_> = m.iter().filter(|m| m.range.end.character - m.range.start.character > 1).collect();
    let starts: Vec<_> = words.iter().map(|w| (w.range.start.line, w.range.start.character)).collect();
    assert_eq!(starts, [(1, 8)], "xy only; keywords and the function name skipped");
}

#[test]
fn type_names_are_not_variables() {
    let w = scanner::scan_words("let x: Foo = bar::baz(); fn f() -> Res {} vec<u8>");
    let typed: Vec<&str> = w.iter().filter(|w| w.typed).map(|w| w.text).collect();
    assert_eq!(typed, ["Foo", "bar", "Res", "vec"]);
}

#[test]
fn variable_palette_differs_from_brackets() {
    let (_mock, _plugin) = install_and_activate();
    let s = Settings::load();
    assert!(s.var_palette.iter().all(|c| !s.bracket_palette.contains(c)));
}

#[test]
fn neighbouring_names_get_distinct_colors() {
    let (mock, mut plugin) = install_and_activate();
    let path = open(&mock, &mut plugin, "a.rs", "fn f(alpha: u8, beta: u8, gamma: u8) { alpha + beta + gamma }");
    let st = &plugin.files[&path];
    let color = |n: &str| st.words.iter().find(|(r, _)| r.start.character == "fn f(alpha: u8, beta: u8, gamma: u8) { alpha + beta + gamma }".find(n).unwrap() as u32).map(|(_, c)| c.clone()).unwrap();
    let (a, b, g) = (color("alpha"), color("beta"), color("gamma"));
    assert!(a != b && b != g && a != g);
    let again: Vec<_> = st.words.iter().filter(|(_, c)| *c == a).collect();
    assert_eq!(again.len(), 2, "one name keeps one color");
}

#[test]
fn every_preset_still_colors_brackets_and_variables() {
    for name in presets::names() {
        let (mock, mut plugin) = install_and_activate();
        mock.set_setting("preset", &format!("\"{name}\""));
        let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let xy = (1);\n}");
        let m = marks(&mut plugin, &path, 1);
        let brackets = m.iter().filter(|m| m.range.end.character - m.range.start.character == 1).count();
        assert!(brackets >= 4, "{name}: {brackets} bracket marks");
    }
}

#[test]
fn neighboring_variables_get_different_colors() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("variablesColors", "3");
    mock.set_setting("variablesColorMode", "\"palette\"");
    plugin.settings = None;
    let s = plugin.settings();
    // Many names on nearby lines: with 3 colors, names sharing a line
    // must still differ (each line has at most 3 names).
    let text = "alpha beta gamma\ndelta alpha\n\n\n\n\nzeta eta theta\n";
    let scanned = scanner::scan(text, &Lang::C_LIKE, Skip::default());
    let words = scanner::scan_words_in(&scanned);
    let colored = color_words(&s, "a.rs", &words, &Default::default());
    let color = |name: &str| {
        let w = words.iter().position(|w| w.text == name).unwrap();
        colored.iter().find(|(r, _)| *r == words[w].range).unwrap().1.to_string()
    };
    for (a, b) in [("alpha", "beta"), ("beta", "gamma"), ("alpha", "gamma"), ("delta", "alpha"), ("zeta", "eta"), ("eta", "theta"), ("zeta", "theta")] {
        assert_ne!(color(a), color(b), "{a} {b}");
    }
}

#[test]
fn doc_params_share_the_variable_color() {
    let src = "/**\n * @param {Item[]} items the list\n * @param count how many\n */\nfunction f(items, count) { return items.length + count; }\n";
    let sc = crate::scanner::scan(src, &crate::scanner::Lang::for_path("a.ts"), Default::default());
    let w = crate::scanner::words_with_docs(&sc, 0, src.len(), 0, true);
    let names: Vec<_> = w.iter().map(|w| (w.text, w.range.start.line, w.call)).collect();
    assert!(names.contains(&("items", 1, false)) && names.contains(&("count", 2, false)), "{names:?}");
    assert!(names.contains(&("f", 4, true)), "function name counts as a function: {names:?}");
    let (_mock, mut plugin) = install_and_activate();
    plugin.settings = None;
    let s = plugin.settings();
    let colored = color_words(&s, "a.ts", &w, &Default::default());
    let color = |line: u32, text: &str| colored.iter().find(|(r, _)| r.start.line == line && w.iter().any(|x| x.range == *r && x.text == text)).map(|(_, c)| c.to_string());
    assert_eq!(color(1, "items"), color(4, "items"));
    assert_eq!(color(2, "count"), color(4, "count"));
    // PHPDoc `Type $name` and KDoc `[name]`.
    let php = "<?php\n/** @param int|null $limit max rows */\nfunction g($limit) {}\n";
    let sc = crate::scanner::scan(php, &crate::scanner::Lang::for_path("a.php"), Default::default());
    assert!(crate::scanner::doc_params(&sc, 0, php.len(), 0).iter().any(|w| w.text == "limit"));
    let kt = "/** Sums [values] with [Offset]. */\nfun sum(values: List<Int>) = values.sum()\n";
    let sc = crate::scanner::scan(kt, &crate::scanner::Lang::for_path("a.kt"), Default::default());
    let d: Vec<_> = crate::scanner::doc_params(&sc, 0, kt.len(), 0).iter().map(|w| w.text).collect();
    assert_eq!(d, ["values"], "types in [Brackets] are left alone");
}

#[test]
fn variable_colors_avoid_keyword_and_function_hues() {
    let (_mock, mut plugin) = install_and_activate();
    plugin.settings = None;
    let s = plugin.settings();
    let src: String = (0..40).map(|i| format!("let v{i} = w{i} + u{i};\n")).collect();
    let w = crate::scanner::scan_words(&src);
    let colored = color_words(&s, "a.rs", &w, &Default::default());
    assert!(!colored.is_empty());
    for (_, c) in &colored {
        for a in &s.var_avoid {
            let d = (crate::palette::hue(c) - crate::palette::hue(a)).abs() % 360.0;
            assert!(d.min(360.0 - d) >= s.var_avoid_hue, "{c} too close to {a}");
        }
    }
}


#[test]
fn php_comparisons_are_not_macros() {
    let src = "<?php\nif ($limit !== null && $count != 0 && $ok) {}\n";
    let sc = crate::scanner::scan(src, &crate::scanner::Lang::for_path("a.php"), Default::default());
    let w = crate::scanner::words_with_docs(&sc, 0, src.len(), 0, true);
    let (_mock, mut plugin) = install_and_activate();
    plugin.settings = None;
    let s = plugin.settings();
    let colored = crate::words::color_words(&s, "a.php", &w, &Default::default());
    let names: Vec<_> = colored.iter().filter_map(|(r, _)| w.iter().find(|x| x.range == *r).map(|x| x.text)).collect();
    assert_eq!(names, ["limit", "count", "ok"], "`<?php` is skipped and `x !==` is not a macro");
}

#[test]
fn lambda_bodies_after_thin_arrows_are_variables() {
    let w = crate::scanner::scan_words("values.filter { value -> value > floor }\nfn f() -> Option<u8> {}\n");
    let after: Vec<_> = w.iter().filter(|w| !w.typed).map(|w| w.text).collect();
    assert_eq!(after.iter().filter(|t| **t == "value").count(), 2, "{after:?}");
    assert!(w.iter().any(|w| w.text == "Option" && w.typed));
}

#[test]
fn doxygen_yard_and_rust_doc_params() {
    let cases: &[(&str, &str, &[&str])] = &[
        ("a.cpp", "/**\n * \\param count rows\n * @param[in] limit max\n * @tparam T type\n */\nint f(int count, int limit);\n", &["count", "limit", "T"]),
        ("a.c", "/// @param[in,out] buf the buffer\nvoid g(char *buf);\n", &["buf"]),
        ("a.rb", "# @param name [String] the user\n# @param age [Integer]\ndef greet(name, age) end\n", &["name", "age"]),
        ("a.rs", "/// # Arguments\n/// * `rows` - the rows\n/// - `limit` - max\n/// Uses `Vec` inside.\nfn f(rows: u8, limit: u8) {}\n", &["rows", "limit"]),
    ];
    for (path, src, want) in cases {
        let sc = crate::scanner::scan(src, &crate::scanner::Lang::for_path(path), Default::default());
        let got: Vec<_> = crate::scanner::doc_params(&sc, 0, src.len(), 0).iter().map(|w| w.text).collect();
        assert_eq!(&got, want, "{path}");
    }
}

#[test]
fn macro_type_and_doc_heuristics() {
    let w = crate::scanner::scan_words("val a = foo!!.bar; q = baz!.x; println!(\"x\"); vec![1]; ok!{}\n");
    let call = |name: &str| w.iter().find(|x| x.text == name).map(|x| x.call);
    assert_eq!((call("foo"), call("baz"), call("println"), call("vec"), call("ok")), (Some(false), Some(false), Some(true), Some(true), Some(true)));
    let w = crate::scanner::scan_words("while i < n { x << 2 }\nlet r = a ? b : c;\nd[x2:y2];\nm = {k: v};\nfn f(p: Point, q: u8): Out {}\nlet z: Zed = 1;\nconst o: { a: Num } = v;\nVec<u8>\n");
    let typed = |name: &str| w.iter().find(|x| x.text == name).map(|x| x.typed);
    for name in ["i", "n", "x", "c", "y2", "v"] {
        assert_eq!(typed(name), Some(false), "{name}");
    }
    for name in ["Point", "Out", "Zed", "Num", "Vec"] {
        assert_eq!(typed(name), Some(true), "{name}");
    }
    let php = "<?php\n/**\n * @param price Cost in $\n * @param int|null $limit max\n * @param \\App\\User $user who\n */\n";
    let sc = crate::scanner::scan(php, &crate::scanner::Lang::for_path("a.php"), Default::default());
    let got: Vec<_> = crate::scanner::doc_params(&sc, 0, php.len(), 0).iter().map(|w| w.text).collect();
    assert_eq!(got, ["price", "limit", "user"]);
}

#[test]
fn keywords_depend_on_the_language() {
    let (_mock, mut plugin) = install_and_activate();
    plugin.settings = None;
    let s = plugin.settings();
    let colored = |path: &str, src: &str| {
        let w = crate::scanner::scan_words(src);
        let c = color_words(&s, path, &w, &Default::default());
        c.iter().filter_map(|(r, _)| w.iter().find(|x| x.range == *r).map(|x| x.text.to_string())).collect::<Vec<_>>()
    };
    assert_eq!(colored("a.rb", "unless done then\n  xx = begin_at\nend\n"), ["done", "xx", "begin_at"]);
    assert_eq!(colored("a.go", "for kk := range items { ch := make(chan int) }\n"), ["kk", "items", "ch"]);
    assert_eq!(colored("a.cpp", "auto data = sizeof xx; unsigned nn = 0;\n"), ["data", "xx", "nn"]);
    // Keywords elsewhere are plain names here.
    assert_eq!(colored("a.ts", "const data = open + match + mod;\n"), ["data", "open", "match", "mod"]);
    assert_eq!(colored("a.kt", "val type = data\n"), ["type"]);
}
