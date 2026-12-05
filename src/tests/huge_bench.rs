#[test]
fn huge_files_match_a_full_scan_in_their_window() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("variables", "false");
    // Nested blocks that span checkpoints, plus an unmatched `)` early on.
    let mut text = String::from("x)\nfn outer() {\n");
    while text.len() < HUGE_BYTES + 100_000 {
        text.push_str("    if a { g(vec![(1)]) }\n");
    }
    text.push_str("}\n");
    let path = open(&mock, &mut plugin, "huge.rs", &text);
    let full = scanner::scan_brackets_in(&scanner::scan(&text, &Lang::for_path("a.rs"), Skip::default()), Kinds::default());
    let full: HashMap<(u32, u32), &Bracket> = full.iter().map(|b| ((b.range.start.line, b.range.start.character), b)).collect();
    let check = |plugin: &RainbowThings| {
        let st = &plugin.files[&path];
        assert!(st.huge.is_some());
        assert!(!st.brackets.is_empty());
        for b in &st.brackets {
            let f = full[&(b.range.start.line, b.range.start.character)];
            assert_eq!(f.depth, b.depth, "{:?}", b.range);
            assert_eq!(f.partner.is_none(), b.partner.is_none() && !b.outside, "matched state of {:?}", b.range);
        }
    };
    check(&plugin);
    assert!(plugin.files[&path].brackets.iter().any(|b| b.partner.is_none() && !b.outside), "the stray ) stays unmatched");
    caret(&mock, &mut plugin, &path, 150_000, 9);
    check(&plugin);
    let st = &plugin.files[&path];
    assert!(st.huge.as_ref().unwrap().built.0 <= 150_000 && st.huge.as_ref().unwrap().built.1 > 150_000);
    assert!(st.caret.is_some(), "caret on `{{` of line 150000");
    let outer = st.brackets.iter().find(|b| b.depth == 0 && b.ch == '{');
    assert!(outer.is_none_or(|b| b.outside), "outer fn brace is outside this window");
    for _ in 0..10 {
        caret(&mock, &mut plugin, &path, 150_000, 10);
    }
    assert!(plugin.files[&path].huge.as_ref().unwrap().complete(), "indexing finishes over later events");
    caret(&mock, &mut plugin, &path, 1, 11);
    check(&plugin);
}

#[test]
fn far_jumps_in_huge_files_are_indexed_over_several_calls() {
    let (mock, mut plugin) = install_and_activate();
    let unit = "fn f(a: u8) {\n    let x = [(a + 1)];\n}\n";
    let text = unit.repeat(3 * MAX_INDEX_BYTES_PER_CALL / unit.len());
    let last = text.lines().count() as u32 - 2;
    let path = open(&mock, &mut plugin, "far.rs", &text);
    caret(&mock, &mut plugin, &path, last, 4);
    let st = &plugin.files[&path];
    assert!(st.huge.as_ref().unwrap().pending, "too far for one call: indents only");
    assert!(st.brackets.is_empty() && !st.indents.is_empty());
    for _ in 0..10 {
        caret(&mock, &mut plugin, &path, last, 5);
    }
    let st = &plugin.files[&path];
    assert!(!st.huge.as_ref().unwrap().pending);
    assert!(!st.brackets.is_empty(), "brackets appear once indexing catches up");
    assert!(st.brackets.iter().all(|b| b.depth < 3));
}

#[test]
#[ignore]
fn bench_two_million_lines() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("maxFileSize", "100000000");
    let text = "fn f(a: u8) {\n    let x = [(a + 1)];\n}\n".repeat(700_000);
    let t = std::time::Instant::now();
    let path = open(&mock, &mut plugin, "huge.rs", &text);
    eprintln!("open+scan+render: {:?}", t.elapsed());
    let t = std::time::Instant::now();
    caret(&mock, &mut plugin, &path, 1_500_000, 4);
    eprintln!("caret jump: {:?}", t.elapsed());
    let t = std::time::Instant::now();
    marks(&mut plugin, &path, 1);
    eprintln!("marks: {:?}", t.elapsed());
}

#[test]
fn large_files_publish_a_window_around_the_caret() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("variables", "false");
    let text = "fn f() {\n    let x = (1);\n}\n".repeat(12000);
    let path = open(&mock, &mut plugin, "big.rs", &text);
    let lines = |m: &MockHost| all_styled(m, &path).iter().map(|i| i.range.start.line).max().unwrap();
    assert!(lines(&mock) <= WINDOW_LINES, "only the top window at first");
    caret(&mock, &mut plugin, &path, 30000, 0);
    let s = all_styled(&mock, &path);
    assert!(s.iter().all(|i| i.range.start.line + WINDOW_LINES >= 30000 && i.range.start.line <= 30000 + WINDOW_LINES));
    assert!(!s.is_empty());
}

#[test]
fn dense_window_stays_centered_on_the_caret() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("variables", "false");
    mock.set_setting("bracketBackgroundOpacity", "30");
    // About 20 brackets a line: 1,200 lines would be far over the limit.
    let text = "f((a[1]), (b[2]), {c}, (d[3]), [e], (g))\n".repeat(20000);
    let path = open(&mock, &mut plugin, "dense.rs", &text);
    caret(&mock, &mut plugin, &path, 10000, 0);
    let s = all_styled(&mock, &path);
    assert!(s.len() <= MAX_ITEMS && s.len() > MAX_ITEMS / 2, "{}", s.len());
    let above = s.iter().filter(|i| i.range.start.line < 10000).count();
    let below = s.iter().filter(|i| i.range.start.line > 10000).count();
    assert!(above > 0 && below > 0 && above.abs_diff(below) * 4 < s.len(), "above {above}, below {below}");
}

/// Indent rainbow and rainbow variables on the largest fully scanned file
/// (just under the huge-file limit): what every edit costs.
#[test]
#[ignore]
fn bench_indents_and_variables() {
    let unit = "    /**\n     * @param items the rows\n     */\n    function total(items, count) {\n        for (const item of items) {\n            if (item.qty > count) { sum += item.price * item.qty; }\n        }\n    }\n";
    let mut src = String::new();
    while src.len() + unit.len() < crate::huge::HUGE_BYTES {
        src.push_str(unit);
    }
    let lines = src.lines().count();
    let (_mock, mut plugin) = install_and_activate();
    plugin.settings = None;
    let s = plugin.settings();
    let t = std::time::Instant::now();
    let sc = crate::scanner::scan(&src, &crate::scanner::Lang::for_path("a.ts"), s.skip);
    let scan = t.elapsed();
    let t = std::time::Instant::now();
    let ind = crate::scanner::scan_indents_from(&src, 4, 0, &s.indent_ignore);
    let indents = t.elapsed();
    let t = std::time::Instant::now();
    let w = crate::scanner::words_with_docs(&sc, 0, src.len(), 0, true);
    let words = t.elapsed();
    let colored = color_words(&s, "a.ts", &w, &Default::default());
    let vars = t.elapsed();
    println!("{lines} lines, {} MB: lex {scan:?}, indents {indents:?} ({} blocks), variables {vars:?} (words {words:?}; {} colored)", src.len() >> 20, ind.len(), colored.len());
}

/// Scan every source file under `RAINBOW_CORPUS` and report brackets left
/// unmatched (compiling code should have none) and the slowest files.
#[test]
#[ignore]
fn corpus_unmatched_brackets() {
    let Ok(root) = std::env::var("RAINBOW_CORPUS") else { return };
    let _mock = MockHost::install();
    let settings = crate::settings::Settings::load();
    let mut files = Vec::new();
    let mut dirs = vec![std::path::PathBuf::from(root)];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if p.is_dir() { if !name.starts_with('.') && name != "target" && name != "node_modules" { dirs.push(p); } }
            else if ["rs", "kt", "java", "ts", "tsx", "js", "py", "go", "swift", "php", "rb", "c", "cpp", "h"].iter().any(|x| name.ends_with(&format!(".{x}"))) { files.push(p); }
        }
    }
    let (mut bad, mut total, mut slow) = (0, 0, Vec::new());
    for p in &files {
        let Ok(text) = std::fs::read_to_string(p) else { continue };
        let path = p.to_string_lossy();
        let t = std::time::Instant::now();
        let s = scanner::scan(&text, &Lang::for_path(&path), settings.skip);
        let run = scanner::scan_brackets_range(&s, settings.kinds_for(&path), 0, text.len(), 0, &[], true);
        slow.push((t.elapsed(), path.to_string()));
        total += 1;
        let un: Vec<_> = run.brackets.iter().filter(|b| b.partner.is_none() && !b.outside && matches!(b.ch, '(' | ')' | '[' | ']' | '{' | '}')).collect();
        if !un.is_empty() {
            bad += 1;
            println!("UNMATCHED {} x{}", path, un.len());
            for b in un.iter().take(3) {
                let line = text.lines().nth(b.range.start.line as usize).unwrap_or("");
                println!("  at {}:{} {:?}", b.range.start.line + 1, b.range.start.character, line.trim().chars().take(120).collect::<String>());
            }
        }
    }
    slow.sort();
    for (d, p) in slow.iter().rev().take(3) { println!("SLOW {d:?} {p}"); }
    println!("files {total}, with unmatched {bad}");
}

#[test]
#[ignore]
fn bench_index_throughput() {
    let _mock = MockHost::install();
    let settings = crate::settings::Settings::load();
    let text = "fn f(a: u8) {\n    let x = [(a + 1)]; // c\n    let s = \"str\";\n}\n".repeat(400_000);
    let lang = Lang::for_path("a.rs");
    let t = std::time::Instant::now();
    let s = scanner::scan(&text, &lang, settings.skip);
    let lex = t.elapsed();
    let t = std::time::Instant::now();
    let run = scanner::scan_brackets_range(&s, settings.kinds, 0, text.len(), 0, &[], false);
    let br = t.elapsed();
    let mb = text.len() as f64 / 1e6;
    eprintln!("{mb:.0} MB: lex {lex:?} ({:.0} MB/s), brackets {br:?} ({:.0} MB/s), open {}", mb / lex.as_secs_f64(), mb / br.as_secs_f64(), run.stack.len());
}

#[test]
#[ignore]
fn profile_variables_loop() {
    let unit = "    /**\n     * @param items the rows\n     */\n    function total(items, count) {\n        for (const item of items) {\n            if (item.qty > count) { sum += item.price * item.qty; }\n        }\n    }\n";
    let src = unit.repeat(crate::huge::HUGE_BYTES / unit.len() - 1);
    let (_mock, mut plugin) = install_and_activate();
    plugin.settings = None;
    let s = plugin.settings();
    let sc = crate::scanner::scan(&src, &crate::scanner::Lang::for_path("a.ts"), s.skip);
    for _ in 0..60 {
        let w = crate::scanner::words_with_docs(&sc, 0, src.len(), 0, true);
        std::hint::black_box(color_words(&s, "a.ts", &w, &Default::default()));
    }
}

#[test]
#[ignore]
fn real_file_marks() {
    let Ok(file) = std::env::var("RAINBOW_FILE") else { return };
    let text = std::fs::read_to_string(&file).unwrap();
    let (mock, mut plugin) = install_and_activate();
    let t = std::time::Instant::now();
    let path = open(&mock, &mut plugin, "real.rs", &text);
    let opened = t.elapsed();
    let m = marks(&mut plugin, &path, 0);
    println!("{} bytes: open+scan+render {opened:?}, marks {:?}", text.len(), t.elapsed() - opened);
    let names: Vec<_> = m.iter().filter(|x| x.range.start.line >= 20 && x.range.start.line <= 30).map(|x| (x.range.start.line, x.range.start.character, dark(x).to_string())).collect();
    println!("marks {} ; lines 20-30: {:?}", m.len(), names);
}

#[test]
#[ignore]
fn profile_full_rescan_loop() {
    let unit = "    /**\n     * @param items the rows\n     */\n    function total(items, count) {\n        for (const item of items) {\n            if (item.qty > count) { sum += item.price * item.qty; }\n        }\n    }\n";
    let base = unit.repeat(crate::huge::HUGE_BYTES / unit.len() - 1);
    let (mock, mut plugin) = install_and_activate();
    let path = format!("{ROOT}/p.ts");
    mock.open_editor(&path, "typescript", &base, &[]);
    for i in 0..30 {
        // A different text each time, so nothing is skipped as unchanged.
        let text = format!("{base}// {i}\n");
        mock.open_editor(&path, "typescript", &text, &[]);
        plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
    }
}
