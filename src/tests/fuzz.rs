/// Random documents, settings, edits, caret moves and commands through the
/// plugin's public entry points. Run with overflow checks:
/// `FUZZ_ITERS=2000 cargo test --profile checked fuzz_public_entry -- --ignored --nocapture`.
#[test]
#[ignore]
fn fuzz_public_entry() {
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
    }
    // Every schema setting with a value it allows.
    let mut keys: Vec<(String, Vec<String>)> = Vec::new();
    for page in [
        include_str!("../../settings/overview.schema.json"),
        include_str!("../../settings/colors.schema.json"),
        include_str!("../../settings/brackets.schema.json"),
        include_str!("../../settings/caret.schema.json"),
        include_str!("../../settings/indents.schema.json"),
        include_str!("../../settings/variables.schema.json"),
        include_str!("../../settings/advanced.schema.json"),
    ] {
        let v: serde_json::Value = serde_json::from_str(page).unwrap();
        for (k, p) in v["properties"].as_object().unwrap() {
            let vals: Vec<String> = if let Some(e) = p["enum"].as_array() {
                e.iter().map(|x| x.to_string()).collect()
            } else {
                match p["type"].as_str() {
                    Some("boolean") => vec!["true".into(), "false".into()],
                    Some("integer" | "number") => {
                        let lo = p["minimum"].as_f64().unwrap_or(0.0);
                        let hi = p["maximum"].as_f64().unwrap_or(lo + 100.0);
                        vec![format!("{}", lo as i64), format!("{}", hi as i64), format!("{}", ((lo + hi) / 2.0) as i64)]
                    }
                    _ => continue,
                }
            };
            keys.push((k.clone(), vals));
        }
    }
    let pieces: &[&str] = &[
        "{", "}", "(", ")", "[", "]", "<", ">", "=>", "->", "|x|", "fn ", "function ", "lambda ", "def ", "if ", "let ", "const ",
        "\"", "'", "`", "/*", "*/", "//", "#", "<!--", "-->", "<div>", "</div>", "<a/>", "\n", "\r\n", "\n\n", "    ", "\t", "  ",
        "abc", "value", "x_1", "😀", "한글", "é", "\u{200b}", ";", ",", ".", ":", "=", "r#\"", "\"#", "'''", "\"\"\"", "${", "\\",
        "@param a", "/** a */", "<T>", "Vec<Vec<u8>>",
    ];
    let exts = ["rs", "py", "ts", "tsx", "js", "html", "xml", "go", "c", "java", "kt", "md", "txt", "json", "toml", "yaml", "rb", "sh", "css", "vue"];
    let commands = ["refresh", "refresh-all", "scope-highlight", "scope-restrain", "scope-clear", "palettes", "preview"];
    let iters: usize = std::env::var("FUZZ_ITERS").ok().and_then(|v| v.parse().ok()).unwrap_or(200);
    let seed: u64 = std::env::var("FUZZ_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0x9E37_79B9_7F4A_7C15);
    let mut rng = Rng(seed);
    let (mut steps, mut items) = (0usize, 0usize);
    for it in 0..iters {
        let (mock, mut plugin) = install_and_activate();
        for _ in 0..rng.below(12) {
            let (k, vals) = &keys[rng.below(keys.len())];
            mock.set_setting(k, &vals[rng.below(vals.len())]);
        }
        plugin.handle_events(&[Event::Other { kind: "settings-changed".into(), data: String::new() }], &mock.invocation());
        let make = |rng: &mut Rng| {
            let mut t = String::new();
            for _ in 0..rng.below(400) {
                if rng.below(40) == 0 {
                    t.push_str(&"y".repeat(rng.below(900)));
                } else {
                    t.push_str(pieces[rng.below(pieces.len())]);
                }
            }
            t
        };
        let ext = exts[rng.below(exts.len())];
        let name = format!("f{it}.{ext}");
        let mut text = make(&mut rng);
        // Every 150th document goes over the 4 MB huge-file threshold.
        if it % 150 == 149 {
            let unit = format!("{text}\n");
            text = unit.repeat(4_300_000 / unit.len().max(1) + 1);
        }
        let path = open(&mock, &mut plugin, &name, &text);
        let mut version = 1u64;
        for step in 0..rng.below(25) {
            let ctx = format!("seed {seed} iter {it} step {step} ext {ext}");
            match rng.below(6) {
                0 | 1 => {
                    let lines = text.split('\n').count() as u32;
                    let line = rng.below(lines as usize + 3) as u32;
                    let col = rng.below(1000) as u32;
                    caret(&mock, &mut plugin, &path, line, col);
                }
                2 => {
                    // Splice random text in at a char boundary.
                    let cut = text.char_indices().map(|(i, _)| i).nth(rng.below(text.chars().count() + 1)).unwrap_or(text.len());
                    let end = text[cut..].char_indices().map(|(i, _)| cut + i).nth(rng.below(20)).unwrap_or(text.len());
                    let ins = make(&mut rng);
                    text.replace_range(cut..end, &ins[..ins.char_indices().map(|(i, _)| i).nth(rng.below(30)).unwrap_or(ins.len())]);
                    mock.open_editor(&path, "rust", &text, &[]);
                    version += 1;
                    for _ in 1..version {
                        mock.type_in_editor("");
                    }
                    plugin.handle_events(
                        &[Event::DocumentChanged(openidea_plugin::DocumentChanged { path: path.clone(), ..Default::default() })],
                        &mock.invocation(),
                    );
                    let _ = marks(&mut plugin, &path, version);
                }
                3 => {
                    let _ = plugin.run_command(commands[rng.below(commands.len())], &mock.invocation(), None);
                }
                4 => {
                    let lens: Vec<u32> = text.split('\n').map(|l| l.encode_utf16().count() as u32).collect();
                    for m in marks(&mut plugin, &path, version) {
                        let ok = |p: openidea_plugin::Position| lens.get(p.line as usize).is_some_and(|&n| p.character <= n);
                        assert!(m.range.start <= m.range.end && ok(m.range.start) && ok(m.range.end), "{ctx}: mark {:?} outside", m.range);
                    }
                }
                _ => {
                    plugin.handle_events(&[Event::EditorFocused(Some(path.clone()))], &mock.invocation());
                }
            }
            // Items the host would refuse.
            steps += 1;
            for set in [SET, CARET_SET] {
                let n = mock.styled_decorations().get(&(set.to_string(), path.clone())).map_or(0, Vec::len);
                assert!(n <= MAX_ITEMS, "{ctx}: {n} items in {set}");
            }
            let all = all_styled(&mock, &path);
            items += all.len();
            // Each line's UTF-16 length, a trailing `\r` included.
            let lens: Vec<u32> = text.split('\n').map(|l| l.encode_utf16().count() as u32).collect();
            let inside = |p: openidea_plugin::Position| lens.get(p.line as usize).is_some_and(|&n| p.character <= n);
            for i in all {
                assert!(i.range.start <= i.range.end, "{ctx}: inverted range {:?}", i.range);
                assert!(inside(i.range.start) && inside(i.range.end), "{ctx}: {:?} outside the document ({} lines) style {} text {:?}", i.range, lens.len(), i.style, text.split('\n').nth(i.range.start.line as usize).map(|l| l.chars().take(80).collect::<String>()));
                if let Some(a) = &i.after {
                    assert!(a.len() <= 4096, "{ctx}: after label of {} bytes", a.len());
                }
            }
        }
    }
    eprintln!("fuzz: {iters} docs, {steps} steps, {items} items checked");
}
