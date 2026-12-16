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
    mock.set_setting("bracketBackgroundMode", "\"all\"");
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

/// Depth and character of every bracket in a full scan of `slice`, by column.
fn slice_depths(slice: &str, path: &str) -> HashMap<u32, (char, usize)> {
    let scanned = scanner::scan(slice, &Lang::for_path(path), Skip::default());
    scanner::scan_brackets_in(&scanned, Kinds::default()).iter().map(|b| (b.range.start.character, (b.ch, b.depth as usize))).collect()
}

/// Most bytes one span build may scan: up to a mark, then the span.
const SPAN_SCAN_LIMIT: usize = crate::huge::MARK_BYTES + (256 << 10) + 64;

/// A single-line ASCII file built as `prefix + unit * k + suffix`: checks
/// that the span around `col` is colored with the depths of a full scan of
/// a small slice (`prefix` plus a few units; every unit is balanced).
fn check_span(plugin: &RainbowThings, path: &str, text: &str, prefix: &str, unit: &str, col: u32) {
    let st = &plugin.files[path];
    let h = st.huge.as_ref().expect("windowed");
    assert!(!h.pending && h.span.is_some(), "a byte span is built");
    let near = st.brackets.iter().filter(|b| b.range.start.character.abs_diff(col) < 512).count();
    assert!(near > 20, "brackets around the caret: {near}");
    assert!(st.brackets.len() + st.words.len() < crate::MAX_ITEMS, "{} brackets, {} words", st.brackets.len(), st.words.len());
    let full = slice_depths(&format!("{prefix}{}", unit.repeat(3)), path);
    let (p, u) = (prefix.len() as u32, unit.len() as u32);
    for b in &st.brackets {
        let at = b.range.start.character;
        assert_eq!(b.range.start.line, 0);
        assert_eq!(text.as_bytes()[at as usize] as char, b.ch, "bracket position {at}");
        if at >= p && (at as usize) < text.len() - 16 {
            assert_eq!((b.ch, b.depth as usize), full[&(p + u + (at - p) % u)], "depth at {at}");
        }
        assert!(b.partner.is_some() || b.outside, "matched at {at}");
    }
}

#[test]
fn minified_single_line_is_colored_around_the_caret() {
    let (mock, mut plugin) = install_and_activate();
    let prefix = "(function(){var o={a:[";
    let unit = "fn1(xs[1],{key:(yy)}),gg({zz:[aa,(bb)]}),";
    let mut text = String::from(prefix);
    while text.len() < 5_000_000 {
        text.push_str(unit);
    }
    text.push_str("]}})();");
    assert!(text.len() > HUGE_BYTES && !text.contains('\n'));
    let (path, peak) = measure_peak(|| open(&mock, &mut plugin, "min.js", &text));
    assert!(peak < crate::state::ITEM_BUDGET / 2, "open peak {} MiB", peak >> 20);
    let col = 2_500_000;
    crate::state::SPAN_SCAN_BYTES.set(0);
    let ((), peak) = measure_peak(|| caret(&mock, &mut plugin, &path, 0, col));
    eprintln!("minified: caret peak {} KiB, span scan {} KiB", peak >> 10, crate::state::SPAN_SCAN_BYTES.get() >> 10);
    assert!(peak < 8 << 20, "caret move peak {} KiB", peak >> 10);
    assert!(crate::state::SPAN_SCAN_BYTES.get() <= SPAN_SCAN_LIMIT, "scanned {}", crate::state::SPAN_SCAN_BYTES.get());
    check_span(&plugin, &path, &text, prefix, unit, col);
    assert!(plugin.files[&path].scope.is_some(), "the caret's scope is found");
    // Marks for the visible line color brackets and words around the
    // caret, words at their real columns.
    let line = Range { start: Position::new(0, 0), end: Position::new(1, 0) };
    let m = plugin.marks(&path, 1, &[line]);
    assert!(m.len() < crate::MAX_ITEMS);
    assert!(m.iter().filter(|m| m.range.start.character.abs_diff(col) < 512).count() > 20, "marks around the caret");
    let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let words = &plugin.files[&path].words;
    assert!(words.len() > 100);
    for w in words {
        let (a, b) = (w.0.start.character as usize, w.0.end.character as usize);
        assert!(text.as_bytes()[a..b].iter().all(|&c| ident(c)) && !ident(text.as_bytes()[a - 1]), "word at {a}");
    }
    // Small moves keep the span; moving along the line moves it.
    let built = plugin.files[&path].huge.as_ref().unwrap().span;
    caret(&mock, &mut plugin, &path, 0, col + 10);
    assert_eq!(plugin.files[&path].huge.as_ref().unwrap().span, built, "a small move keeps the span");
    // A horizontal scroll requests another part of the same line.
    let visible = Range { start: Position::new(0, 500_000), end: Position::new(0, 501_000) };
    let scrolled = plugin.marks(&path, 1, &[visible]);
    assert!(scrolled.len() > 20, "marks in the scrolled columns");
    caret(&mock, &mut plugin, &path, 0, col + 11);
    check_span(&plugin, &path, &text, prefix, unit, col + 11);
    let far = 4_200_007;
    caret(&mock, &mut plugin, &path, 0, far);
    check_span(&plugin, &path, &text, prefix, unit, far);
    assert!(!plugin.files[&path].brackets.iter().any(|b| b.range.start.character.abs_diff(col) < 512), "the old span is gone");
    assert!(all_styled(&mock, &path).len() < crate::MAX_ITEMS);
    // At the end of the line the closers match the prefix's openers.
    caret(&mock, &mut plugin, &path, 0, text.len() as u32 - 1);
    let tail: Vec<(char, usize)> = plugin.files[&path].brackets.iter().rev().take(6).map(|b| (b.ch, b.depth as usize)).collect();
    assert_eq!(tail, [(')', 0), ('(', 0), (')', 0), ('}', 1), ('}', 2), (']', 3)]);
}

#[test]
fn dense_single_line_below_the_size_limit_is_colored_around_the_caret() {
    let (mock, mut plugin) = install_and_activate();
    let unit = "((((([[[[[{{{{{}}}}}]]]]])))))";
    let text = unit.repeat(3_000_000 / unit.len());
    assert!(text.len() < HUGE_BYTES);
    let (path, peak) = measure_peak(|| open(&mock, &mut plugin, "dense.rs", &text));
    eprintln!("dense: open peak {} MiB", peak >> 20);
    assert!(peak < crate::state::ITEM_BUDGET / 2, "peak {} MiB", peak >> 20);
    let col = 1_500_013;
    crate::state::SPAN_SCAN_BYTES.set(0);
    let ((), peak) = measure_peak(|| caret(&mock, &mut plugin, &path, 0, col));
    eprintln!("dense: caret peak {} KiB, span scan {} KiB", peak >> 10, crate::state::SPAN_SCAN_BYTES.get() >> 10);
    assert!(peak < 8 << 20, "caret move peak {} KiB", peak >> 10);
    assert!(crate::state::SPAN_SCAN_BYTES.get() <= SPAN_SCAN_LIMIT);
    check_span(&plugin, &path, &text, "", unit, col);
    assert!(plugin.files[&path].caret.is_some(), "the caret's bracket pair is found");
    let line = Range { start: Position::new(0, 0), end: Position::new(1, 0) };
    let m = plugin.marks(&path, 1, &[line]);
    assert!(m.iter().any(|m| m.range.start.character == col), "the caret's bracket is colored");
    assert!(all_styled(&mock, &path).len() < crate::MAX_ITEMS);
}

#[test]
fn single_line_past_the_call_budget_is_spanned_after_indexing() {
    let (mock, mut plugin) = install_and_activate();
    let prefix = "[{";
    let unit = "a(b,[c]),";
    let mut text = String::from(prefix);
    while text.len() < MAX_INDEX_BYTES_PER_CALL + 5_000_000 {
        text.push_str(unit);
    }
    text.push_str("}]");
    let path = open(&mock, &mut plugin, "big.js", &text);
    let col = text.len() as u32 - 1_000_000;
    for _ in 0..4 {
        caret(&mock, &mut plugin, &path, 0, col);
    }
    let h = plugin.files[&path].huge.as_ref().unwrap();
    assert!(h.complete());
    // Marks every 64 KiB inside the line (and where a call's budget ended),
    // each with the two outer brackets open.
    let every = (text.len() - 1) / crate::huge::MARK_BYTES;
    assert!((every..every + 3).contains(&h.marks.len()), "{} marks", h.marks.len());
    assert!(h.marks.iter().all(|m| (2..=4).contains(&m.stack.len())));
    check_span(&plugin, &path, &text, prefix, unit, col);
}

#[test]
fn long_lines_span_follows_the_caret_and_scrolled_ranges() {
    let (mock, mut plugin) = install_and_activate();
    let line = format!("{{{}}}\n", "a(b,[c]),".repeat(200_000 / 9));
    let text = line.repeat(25);
    assert!(text.len() > HUGE_BYTES);
    let path = open(&mock, &mut plugin, "lines.js", &text);
    let near = |plugin: &RainbowThings, l: u32, c: u32| {
        plugin.files[&path].brackets.iter().filter(|b| b.range.start.line == l && b.range.start.character.abs_diff(c) < 512).count()
    };
    caret(&mock, &mut plugin, &path, 10, 100_000);
    assert!(plugin.files[&path].huge.as_ref().unwrap().span.is_some());
    assert!(near(&plugin, 10, 100_000) > 20);
    // Every line is `{ ... }`: depth 1 inside it.
    assert!(plugin.files[&path].brackets.iter().all(|b| b.depth >= 1 || matches!(b.ch, '{' | '}')));
    // A scrolled-to range without the caret gets a span at its middle line.
    let far = Range { start: Position::new(20, 0), end: Position::new(23, 0) };
    let m = plugin.marks(&path, 1, &[far]);
    assert!(m.iter().any(|m| m.range.start.line == 21), "the scrolled-to lines are colored");
    let st = &plugin.files[&path];
    let open21 = st.brackets.iter().find(|b| b.range.start == Position::new(21, 0)).expect("line 21 opens");
    assert_eq!((open21.ch, open21.depth), ('{', 0));
    assert!(st.brackets.iter().filter(|b| b.range.start.line == 20).all(|b| b.depth >= 1 || b.ch == '}'));
    // The caret's next move brings the span back to it.
    caret(&mock, &mut plugin, &path, 10, 100_002);
    assert!(near(&plugin, 10, 100_000) > 20);
}

/// Every feature on (backgrounds, all angle brackets, indent tints):
/// open, caret moves, edits and marks on a normal and a huge file.
#[test]
#[ignore]
fn bench_all_features() {
    let (mock, mut plugin) = install_and_activate();
    for (k, v) in [
        ("preset", "none"), ("maxFileSize", "100000000"), ("variablesBackgroundMode", "all"),
        ("blockFill", "all"),
        ("bracketBackgroundOpacity", "35"), ("fallbackBackgroundOpacity", "25"), ("angleBracketsMode", "all"),
        ("indentOpacity", "20"), ("indentCurrentOpacity", "40"), ("indentErrorOpacity", "50"),
        ("scopeHighlight", "true"), ("caretMatchStyle", "inverse"),
    ] {
        mock.set_setting(k, v);
    }
    plugin.reload_settings();
    let unit = "    /**\n     * @param items the rows\n     */\n    function total(items: Array<Row>, count: number) {\n        for (const item of items) {\n            if (item.qty > count) { sum += item.price * item.qty; }\n        }\n        return <Cell value={sum}>it's {count}</Cell>;\n    }\n";
    let rounds = std::env::var("ROUNDS").ok().and_then(|r| r.parse().ok()).unwrap_or(3);
    for (name, size) in [("p.tsx", 3_000_000usize), ("h.tsx", 12_000_000)] {
        let text = unit.repeat(size / unit.len());
        let t = std::time::Instant::now();
        let path = open(&mock, &mut plugin, name, &text);
        let opened = t.elapsed();
        let t = std::time::Instant::now();
        for i in 0..rounds {
            caret(&mock, &mut plugin, &path, 1000 + i * 3000, 12);
            marks(&mut plugin, &path, i as u64 + 1);
        }
        let carets = t.elapsed() / rounds;
        let t = std::time::Instant::now();
        for i in 0..rounds {
            let edited = format!("{text}// {i}\n");
            mock.open_editor(&path, "typescriptreact", &edited, &[]);
            plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
        }
        let edits = t.elapsed() / rounds;
        eprintln!("{name} {} MB: open {opened:?}, caret+marks {carets:?}, edit rescan {edits:?}, styled {}", size / 1_000_000, all_styled(&mock, &path).len());
    }
}

#[test]
#[ignore]
fn bench_typical_file_edits_and_caret() {
    let (mock, mut plugin) = install_and_activate();
    for (k, v) in [("scopeHighlight", "true"), ("scopeIndent", "true"), ("variablesBackgroundMode", "\"selected\"")] {
        mock.set_setting(k, v);
    }
    plugin.reload_settings();
    let unit = "    /// Sum the rows.\n    fn total(items: &[Row], count: usize) -> u64 {\n        let mut sum = 0;\n        for item in items.iter().filter(|r| r.qty > count) {\n            if item.qty > 0 { sum += item.price * item.qty; } // add\n        }\n        sum\n    }\n";
    let text = format!("impl Rows {{\n{}}}\n", unit.repeat(4000));
    let t = std::time::Instant::now();
    let path = open(&mock, &mut plugin, "mid.rs", &text);
    eprintln!("open 32k lines: {:?}", t.elapsed());
    let t = std::time::Instant::now();
    for i in 0..20u32 {
        let edited = text.replacen("sum += item", &format!("sum += {i} + item"), 1);
        mock.open_editor(&path, "rust", &edited, &[]);
        plugin.render(&path);
    }
    eprintln!("edit re-render x20: {:?}", t.elapsed() / 20);
    let t = std::time::Instant::now();
    for i in 0..500u32 {
        caret(&mock, &mut plugin, &path, 1000 + (i * 7) % 3000, 12);
    }
    eprintln!("caret move x500: {:?}", t.elapsed() / 500);
}

#[test]
#[ignore]
fn bench_memory_report() {
    let (mock, mut plugin) = install_and_activate();
    for (k, v) in [("scopeHighlight", "true"), ("variablesBackgroundMode", "\"selected\"")] { mock.set_setting(k, v); }
    plugin.reload_settings();
    let unit = "    /// Sum the rows.\n    fn total(items: &[Row], count: usize) -> u64 {\n        let mut sum = 0;\n        for item in items.iter().filter(|r| r.qty > count) {\n            if item.qty > 0 { sum += item.price * item.qty; } // add\n        }\n        sum\n    }\n";
    let text = format!("impl Rows {{\n{}}}\n", unit.repeat(4000));
    let path = open(&mock, &mut plugin, "mid.rs", &text);
    caret(&mock, &mut plugin, &path, 100, 12);
    let st = &plugin.files[&path];
    macro_rules! rep { ($($f:ident),*) => { $( eprintln!("{:>12} len {:>8} cap {:>8} elem {:>3}B -> {:>9} B", stringify!($f), st.$f.len(), st.$f.capacity(), std::mem::size_of_val(&st.$f[0]), st.$f.capacity() * std::mem::size_of_val(&st.$f[0])); )* } }
    rep!(brackets, words, indents, lines, comments);
    eprintln!("arrows {} doc_words {} backgrounds {} tag_pairs {}", st.arrows.len(), st.doc_words.len(), st.backgrounds.len(), st.tag_pairs.len());
    eprintln!("var_sel at len {} cap {} by_name cap {}", st.var_sel.at.len(), st.var_sel.at.capacity(), st.var_sel.by_name.capacity());
    eprintln!("blocks list {} fill {}", st.blocks.list.len(), st.blocks.fill.len());
    eprintln!("text bytes {}", text.len());
}
