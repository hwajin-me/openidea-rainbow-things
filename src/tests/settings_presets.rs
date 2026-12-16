#[test]
fn palettes() {
    let c = default_palette();
    assert_eq!(c[0], "#e8ba36", "Rainbow Brackets Darcula gold first");
    assert_eq!(color_for_depth(&c, 6, 6), c[0]);
    assert_eq!(color_for_depth(&c, 6, 7), c[1]);
    assert_eq!(palette::color_for_word(&c, 6, "foo"), palette::color_for_word(&c, 6, "foo"));
    assert_eq!(resolve("nope", ""), resolve("classic", ""));
    assert_eq!(resolve("custom", "#112233, bad,#AABBCCDD"), ["#112233", "#aabbcc"]);
    assert_eq!(resolve("custom", ""), resolve("classic", ""), "empty custom falls back");
    for (name, colors) in palette::PALETTES {
        assert!(colors.iter().all(|c| is_hex(c)), "{name} has an invalid color");
    }
    assert_eq!(with_alpha("#ff0000", 100), "#ff0000ff");
    assert_eq!(contrast_text("#ffd700"), "#1e1e1e");
    assert_eq!(contrast_text("#1565c0"), "#ffffff");
    assert_eq!(darken("#ffffff", 50), "#808080");
    assert_eq!(darken("#ffd700", 0), "#ffd700");
}

#[test]
fn syntax_marks_stay_inside_requested_ranges() {
    let (mock, mut plugin) = install_and_activate();
    let path = open(&mock, &mut plugin, "a.rs", "f(a)\ng(b)\nh(c)");
    let request = SyntaxDecorationRequest {
        document: SyntaxDocument { path: path.clone(), language: "rust".into(), version: 1 },
        ranges: vec![Range { start: Position::new(1, 0), end: Position::new(1, 4) }],
        nodes: Vec::new(),
    };
    let m = plugin.syntax_decorations(&request);
    assert_eq!(m.len(), 2);
    assert!(m.iter().all(|m| m.range.start.line == 1));
}

#[test]
fn settings_disable_features() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("indents", "false");
    mock.set_setting("variables", "false");
    let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let xy = 1;\n}");
    assert!(styled(&mock, &path).is_empty());
    let m = marks(&mut plugin, &path, 1);
    assert_eq!(m.len(), 4, "only brackets remain");
}

#[test]
fn identical_publishes_are_skipped() {
    let (mock, mut plugin) = install_and_activate();
    let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let x = (1);\n}");
    let before = plugin.files[&path].published;
    plugin.render(&path);
    assert_eq!(plugin.files[&path].published, before);
    assert!(before.is_some());
}

#[test]
fn languages_can_be_disabled() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("disabledExtensions", "\"md, rs\"");
    let path = open(&mock, &mut plugin, "a.rs", "fn main() {\n    let xy = (1);\n}");
    assert!(styled(&mock, &path).is_empty());
    assert!(marks(&mut plugin, &path, 1).is_empty());
    assert_eq!(plugin.files[&path].line_count(), 0, "disabled files need no line index");
}

#[test]
fn no_background_flash_on_open() {
    let (mock, mut plugin) = install_and_activate();
    mock.open_editor(&format!("{ROOT}/b.rs"), "rust", "f(x)", &[]);
    plugin.render(&format!("{ROOT}/b.rs"));
    assert!(styled(&mock, &format!("{ROOT}/b.rs")).is_empty(), "nothing to remove once text marks arrive");
}

#[test]
fn reopened_file_is_published_again() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    set_scope(&mock, "\"highlight\"");
    mock.set_setting("scopeTarget", "\"bracket\"");
    let path = open(&mock, &mut plugin, "a.rs", "f(a, [b])");
    caret(&mock, &mut plugin, &path, 0, 7);
    assert_eq!(styled(&mock, &path).len(), 2);
    let _ = host::clear_decorations(CARET_SET);
    plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
    assert_eq!(styled(&mock, &path).len(), 2, "scope is sent again");
}

#[test]
fn presets_fill_defaults_but_user_values_win() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("preset", "\"minimal\"");
    plugin.settings = None;
    let s = plugin.settings();
    assert!(!s.variables, "minimal turns variables off");
    assert!(s.indent_line);
    assert_eq!(s.indent_opacity, 40);
    assert!(s.bracket_palette.starts_with(&resolve("soft", "")));
    mock.set_setting("variables", "false");
    mock.set_setting("palette", "\"vivid\"");
    mock.set_setting("indentOpacity", "55");
    plugin.settings = None;
    let s = plugin.settings();
    assert!(s.bracket_palette.starts_with(&resolve("vivid", "")), "a hand-picked value wins");
    assert_eq!(s.indent_opacity, 55);
    for name in presets::names() {
        for (k, v) in presets::PRESETS.iter().find(|p| p.0 == name).unwrap().2 {
            assert!(!v.is_empty(), "{name}.{k}");
            if k.ends_with("alette") {
                assert!(palette::names().any(|n| n == *v), "{name}: unknown palette {v}");
            }
        }
    }
}

#[test]
fn intellij_parity_options() {
    let (mock, mut plugin) = install_and_activate();
    // Per-kind palettes: () and [] differ at the same depth.
    mock.set_setting("squareBracketsPalette", "\"vivid\"");
    plugin.settings = None;
    let s = plugin.settings();
    let b = scanner::scan_brackets("([])");
    assert_ne!(s.bracket_color(&b[0]), s.bracket_color(&b[1]));
    assert_eq!(s.bracket_color(&b[1]), resolve("vivid", "")[1]);
    // First level left plain.
    mock.set_setting("bracketsSkipFirstLevel", "true");
    plugin.settings = None;
    let s = plugin.settings();
    assert!(!s.colored(&b[0]) && s.colored(&b[1]));
    // Generated palettes.
    let g = palette::generate("blue", "dark", 6, 0);
    assert_eq!(g.len(), 6);
    assert!(g.iter().all(|c| palette::is_hex(c)));
    assert_ne!(palette::generate("red", "auto", 3, 0), palette::generate("green", "auto", 3, 0));
    // Doc-comment lines get no indent blocks.
    let out = scanner::scan_indents_from("/**\n * a\n */\n    x", 4, 0, &["*".into()]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].range.start.line, 3);
}

#[test]
fn custom_palette_setting() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("palette", "\"custom\"");
    mock.set_setting("customColors", "\"#010203\"");
    let path = open(&mock, &mut plugin, "a.rs", "f(x)");
    assert_eq!(dark(&marks(&mut plugin, &path, 1)[0]), "#010203");
}

#[test]
fn per_feature_palette_overrides_global() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("bracketsPalette", "\"dracula\"");
    let path = open(&mock, &mut plugin, "a.rs", "f(x)");
    assert_eq!(dark(&marks(&mut plugin, &path, 1)[0]), "#ff5555");
}

#[test]
fn settings_change_reloads_and_rerenders() {
    let (mock, mut plugin) = install_and_activate();
    let path = open(&mock, &mut plugin, "a.rs", "    let xy = (1);");
    assert_eq!(styled(&mock, &path).len(), 1);
    mock.set_setting("indents", "false");
    let events = [Event::Other { kind: "settings-changed".to_string(), data: String::new() }];
    plugin.handle_events(&events, &mock.invocation());
    assert!(styled(&mock, &path).is_empty());
}

#[test]
fn document_changed_resolves_relative_path() {
    let (mock, mut plugin) = install_and_activate();
    mock.open_editor(&format!("{ROOT}/a.rs"), "rust", "fn main() {\n  x\n}", &[]);
    plugin.handle_events(
        &[Event::DocumentChanged(openidea_plugin::DocumentChanged {
            path: "a.rs".to_string(),
            project: Some(ROOT.to_string()),
            ..Default::default()
        })],
        &mock.invocation(),
    );
    assert!(!styled(&mock, &format!("{ROOT}/a.rs")).is_empty());
}

#[test]
fn missing_capability_renders_nothing() {
    let mock = MockHost::install().with_capabilities(&[]);
    mock.open_editor("/a.rs", "rust", "fn main() {}", &[]);
    let mut plugin = RainbowThings::default();
    plugin.activate(&mock.context("hwajin.rainbow-things")).unwrap();
    assert!(mock.styled_decorations().is_empty());
    assert!(mock.subscriptions().is_empty());
}

#[test]
fn commands() {
    let (mock, mut plugin) = install_and_activate();
    let path = format!("{ROOT}/a.rs");
    mock.open_editor(&path, "rust", "  let xy = [1];", &[]);
    let out = plugin.run_command("refresh", &mock.invocation(), None).unwrap();
    assert_eq!(out.as_deref(), Some("Rainbow Things refreshed."));
    assert!(!styled(&mock, &path).is_empty());
    assert!(plugin.run_command("palettes", &mock.invocation(), None).unwrap().unwrap().contains("dracula"));
    assert!(plugin.run_command("nope", &mock.invocation(), None).is_err());
}

#[test]
fn deactivate_clears_sets() {
    let (mock, mut plugin) = install_and_activate();
    open(&mock, &mut plugin, "a.rs", "fn main() {\n  x\n}");
    assert!(!mock.styled_decorations().is_empty());
    plugin.deactivate();
    assert!(mock.styled_decorations().is_empty());
}

#[test]
fn activate_subscribes() {
    let (mock, _plugin) = install_and_activate();
    assert!(mock.subscriptions().contains(&EventKind::FileOpened));
    assert!(mock.subscriptions().contains(&EventKind::SettingsChanged));
    assert!(mock.subscriptions().contains(&EventKind::CaretMoved));
    assert!(mock.path_subscriptions().contains_key("document-changed"));
}

#[test]
fn language_names_disable_and_generator_extends_palette() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("disabledExtensions", "\"kotlin, .rs\"");
    mock.set_setting("palette", "\"vscode\"");
    mock.set_setting("colors", "8");
    plugin.settings = None;
    let s = plugin.settings();
    assert!(s.disabled_ext.iter().any(|e| e == "kt") && s.disabled_ext.iter().any(|e| e == "kts") && s.disabled_ext.iter().any(|e| e == "rs"));
    assert_eq!(s.bracket_palette.len(), 8);
    assert_ne!(s.bracket_palette[3], s.bracket_palette[0]);
}


#[test]
fn indent_opacity_set_by_hand_beats_presets_even_at_old_defaults() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("preset", "\"comfort\"");
    plugin.settings = None;
    assert_eq!(plugin.settings().indent_opacity, 7, "preset value while left at 0");
    for v in [25, 70, 3] {
        mock.set_setting("indentOpacity", &v.to_string());
        plugin.settings = None;
        assert_eq!(plugin.settings().indent_opacity, v);
    }
    mock.set_setting("indentCurrentOpacity", "30");
    mock.set_setting("indentErrorOpacity", "15");
    plugin.settings = None;
    let s = plugin.settings();
    assert_eq!((s.indent_current, s.indent_error_opacity), (30, 15));
}

#[test]
fn every_preset_uses_known_palettes() {
    let names: Vec<_> = crate::palette::names().collect();
    for (preset, _, values) in crate::presets::PRESETS {
        for (k, v) in values.iter() {
            if k.ends_with("alette") {
                assert!(names.contains(v), "{preset}: unknown palette {v}");
            }
        }
    }
}

#[test]
fn reset_to_defaults_restores_upstream_defaults_and_allows_new_edits() {
    let mock = MockHost::install().with_capabilities(&["project.read", "editor.read", "events"]);
    mock.add_project(ROOT);
    mock.set_setting("preset", "\"dracula\"");
    mock.set_setting("palette", "\"vivid\"");
    mock.set_setting("colors", "12");
    mock.set_setting("variables", "false");
    mock.set_setting("indentOpacity", "80");
    mock.set_setting("tagNames", "true");
    let mut plugin = RainbowThings::default();
    plugin.activate(&mock.context("hwajin.rainbow-things")).unwrap();
    let before = plugin.settings();
    assert!(!before.variables);
    assert_eq!(before.colors, 12);
    assert_eq!(before.indent_opacity, 80);
    assert!(before.tags);

    let msg = plugin.run_command("reset-defaults", &mock.invocation(), None).unwrap();
    assert!(msg.as_deref().unwrap_or("").contains("default"));

    let after = plugin.settings();
    assert!(after.variables, "variables restored to default");
    assert_eq!(after.colors, 5, "Rainbow Brackets default 5 levels");
    assert_eq!(after.indent_opacity, 15, "Indent Rainbow pastel default 15%");
    assert!(!after.tags, "Rainbow Brackets rainbowifyTagNameInXML default false");
    assert!(!after.indent_selected, "Indent Rainbow highlights all lines");
    assert!(!after.var_distinct, "Rainbow Variable palette mode");
    assert_eq!(after.bracket_palette[0], "#e8ba36", "Rainbow Brackets Darcula gold");
    assert_eq!(after.indent_palette[0], "#c7ceea", "Indent Rainbow pastel");
    assert_eq!(after.indent_error.as_deref(), Some("#802020"));
    assert_eq!(after.indent_error_opacity, 30);
    assert_eq!(after.indent_ignore, vec!["//", "*"]);

    // Subsequent edit to a new value takes effect while other keys stay at defaults.
    mock.set_setting("colors", "9");
    plugin.settings = None;
    let edited = plugin.settings();
    assert_eq!(edited.colors, 9);
    assert!(edited.variables);
}

#[test]
fn generated_palettes_and_per_kind_extension_work() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("variablesPalette", "\"generated\"");
    mock.set_setting("generatorHue", "\"blue\"");
    mock.set_setting("palette", "\"generated\"");
    mock.set_setting("colors", "15");
    mock.set_setting("roundBracketsPalette", "\"vscode\"");
    plugin.settings = None;
    let s = plugin.settings();
    assert_eq!(s.bracket_palette.len(), 15);
    assert_ne!(s.bracket_palette[0], s.bracket_palette[12], "generated >12 must not repeat index 0");
    assert_ne!(s.var_palette, resolve("classic", ""), "variablesPalette=generated must not fall back to classic");
    assert_eq!(s.kind_palettes[0].as_ref().unwrap().len(), 15, "per-kind palette extends to colors");
}

#[test]
fn schema_keys_and_preset_values_match_all_keys() {
    let mut schema_props = serde_json::Map::new();
    for file in ["overview", "colors", "brackets", "caret", "indents", "variables", "advanced"] {
        let path = format!("settings/{file}.schema.json");
        let raw = std::fs::read_to_string(&path).unwrap();
        let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
        for (k, v) in val["properties"].as_object().unwrap() {
            schema_props.insert(k.clone(), v.clone());
        }
    }
    let all_keys: std::collections::HashSet<&str> = crate::settings::ALL_KEYS.iter().copied().collect();
    for k in schema_props.keys() {
        assert!(all_keys.contains(k.as_str()), "ALL_KEYS missing schema key {k}");
    }
    for &k in crate::settings::ALL_KEYS {
        assert!(schema_props.contains_key(k), "ALL_KEYS has unknown key {k}");
    }
    for (preset, _, values) in crate::presets::PRESETS {
        for &(k, v) in *values {
            let prop = schema_props.get(k).unwrap_or_else(|| panic!("{preset}: unknown key {k}"));
            if let Some(en) = prop.get("enum").and_then(|e| e.as_array()) {
                assert!(en.iter().any(|e| e.as_str() == Some(v)), "{preset}.{k} = {v:?} not in schema enum");
            }
        }
    }
}

#[test]
fn markdown_and_gitignore_suppress_excessive_rainbow() {
    let (mock, mut plugin) = install_and_activate();

    // .gitignore: completely skipped (no variables, brackets, indents or backgrounds).
    let gi = open(&mock, &mut plugin, ".gitignore", "target/\nnode_modules/\n  *.log\n(foo)\n");
    assert!(marks(&mut plugin, &gi, 1).is_empty(), ".gitignore gets no syntax marks");
    assert!(styled(&mock, &gi).is_empty(), ".gitignore gets no styled backgrounds");

    // Markdown: no variables, no arrows, no unmatched-bracket errors, no indent-error highlights, no forced bracket tints.
    mock.set_setting("indentWidthAuto", "false");
    let md = open(
        &mock,
        &mut plugin,
        "README.md",
        "# Title\nSee [link](url) and A -> B and 1) item\n   partial indent\n    full indent\n",
    );
    let m = marks(&mut plugin, &md, 1);
    // Only the 4 matched brackets `[`, `]`, `(`, `)` are colored; no prose words, no `->`, no unmatched `)`.
    assert_eq!(m.len(), 4, "only matched brackets in markdown: {m:?}");
    let s = styled(&mock, &md);
    // Only the full indent line gets a background; partial indent and forced bracket tints are suppressed.
    assert_eq!(s.len(), 1, "only clean indent in markdown: {s:?}");
    assert_eq!(s[0].range.start.line, 3);
}

#[test]
fn background_mode_and_indent_current_style_selects() {
    let (mock, mut plugin) = install_and_activate();
    for (mode, want, opacity) in [("none", Reach::Off, 0), ("selected", Reach::Caret, 0), ("all", Reach::All, 20)] {
        mock.set_setting("bracketBackgroundMode", &format!("\"{mode}\""));
        plugin.settings = None;
        let s = plugin.settings();
        assert_eq!((s.bracket_bg, s.bracket_bg_opacity), (want, opacity), "{mode}");
    }
    for (style, on, full) in [("off", false, false), ("guide", true, false), ("full", true, true)] {
        mock.set_setting("indentCurrentStyle", &format!("\"{style}\""));
        plugin.settings = None;
        let s = plugin.settings();
        assert_eq!((s.indent_current > 0, s.indent_current_full), (on, full), "{style}");
    }
}

#[test]
fn states_of_closed_files_are_bounded() {
    let (mock, mut plugin) = install_and_activate();
    // The mock host has one editor: opening a file closes the last one, and
    // no close event is sent. States pile up only to the slack, then go.
    for i in 0..40 {
        open(&mock, &mut plugin, &format!("f{i}.rs"), "fn f() { (1) }\n");
        assert!(plugin.files.len() <= 10, "{} states after {i} opens", plugin.files.len());
    }
    assert!(plugin.marked.len() <= plugin.files.len() + 1);
}

fn prime_set(mock: &MockHost, path: &str) -> Vec<StyledDecoration> {
    mock.styled_decorations().get(&(PRIME_SET.to_string(), path.to_string())).cloned().unwrap_or_default()
}

#[test]
fn opened_file_is_primed_with_text_colors_until_marks_arrive() {
    let (mock, mut plugin) = install_and_activate();
    let line = "<a><b>x</b></a>\n";
    let path = format!("{ROOT}/p.xml");
    mock.open_editor(&path, "xml", &line.repeat(400), &[]);
    plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
    let p = prime_set(&mock, &path);
    assert!(!p.is_empty(), "colored before any mark request");
    assert!(p.iter().all(|i| i.colors.as_ref().is_some_and(|c| c.foreground.is_some())), "text colors");
    assert!(p.iter().all(|i| i.range.start.line <= 120), "only the first lines in view");
    let m = marks(&mut plugin, &path, 1);
    assert!(!m.is_empty());
    assert!(!prime_set(&mock, &path).is_empty(), "kept during the mark request");
    caret(&mock, &mut plugin, &path, 3, 1);
    assert!(prime_set(&mock, &path).is_empty(), "dropped once marks took over");
}

#[test]
fn python_and_huge_files_are_not_primed() {
    let (mock, mut plugin) = install_and_activate();
    let path = format!("{ROOT}/p.py");
    mock.open_editor(&path, "python", "f(x)\n", &[]);
    plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
    assert!(prime_set(&mock, &path).is_empty());
    let md = format!("{ROOT}/n.md");
    mock.open_editor(&md, "markdown", "a (b) [c]\n", &[]);
    plugin.handle_events(&[Event::FileOpened(md.clone())], &mock.invocation());
    assert!(prime_set(&mock, &md).is_empty(), "prose");
}

#[test]
fn prime_is_cleared_when_settings_turn_it_off() {
    let (mock, mut plugin) = install_and_activate();
    let path = format!("{ROOT}/q.rs");
    mock.open_editor(&path, "rust", "f(g(x))\n", &[]);
    plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
    assert!(!prime_set(&mock, &path).is_empty());
    mock.set_setting("bracketBackgroundMode", "\"all\"");
    plugin.handle_events(&[Event::Other { kind: "settings-changed".into(), data: String::new() }], &mock.invocation());
    assert!(prime_set(&mock, &path).is_empty(), "no stale prime once bracket backgrounds take over");
}

#[test]
fn all_sets_together_fit_the_host_item_limit() {
    assert!(crate::render::STATIC_CAP + crate::render::CARET_CAP + crate::render::PRIME_CAP <= MAX_ITEMS);
}

#[test]
fn prime_is_cleared_on_a_caret_move_with_caret_features_off() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("caretMatch", "false");
    mock.set_setting("indentCurrentStyle", "\"off\"");
    let path = format!("{ROOT}/c.rs");
    mock.open_editor(&path, "rust", "f(g(x))\n", &[]);
    plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
    assert!(!prime_set(&mock, &path).is_empty());
    marks(&mut plugin, &path, 1);
    caret(&mock, &mut plugin, &path, 0, 1);
    assert!(prime_set(&mock, &path).is_empty());
}

#[test]
fn focusing_an_open_editor_resends_nothing() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("bracketBackgroundMode", "\"all\"");
    let path = open(&mock, &mut plugin, "f.rs", "f(g(x))\n");
    let _ = host::clear_decorations(SET);
    plugin.handle_events(&[Event::EditorFocused(Some(path.clone()))], &mock.invocation());
    assert!(styled(&mock, &path).is_empty(), "unchanged set not sent again");
}

#[test]
fn random_palettes_are_stable_until_the_seed_changes() {
    let (mock, _) = install_and_activate();
    mock.set_setting("palette", "\"generated\"");
    mock.set_setting("generatorHue", "\"random\"");
    mock.set_setting("generatorLuminosity", "\"random\"");
    mock.set_setting("indentsPalette", "\"custom\"");
    mock.set_setting("customColors", "\"#123456,#654321\"");
    mock.set_setting("colors", "32");
    let a = Settings::load();
    let b = Settings::load();
    assert_eq!(a.fingerprint, b.fingerprint);
    assert_eq!(a.indent_palette.len(), 32);
    assert_eq!(a.bracket_palette.iter().collect::<std::collections::HashSet<_>>().len(), 32);
    mock.set_setting("generatorSeed", "42");
    let c = Settings::load();
    assert_ne!(a.bracket_palette, c.bracket_palette);
    assert_eq!(&c.indent_palette[..2], ["#123456", "#654321"]);
    assert_ne!(a.indent_palette[2], c.indent_palette[2]);
    let dark = palette::generate("monochrome", "dark", 32, 0);
    let light = palette::generate("monochrome", "light", 32, 0);
    assert!(dark.iter().zip(light).all(|(d, l)| palette::rgb(d).0 < palette::rgb(&l).0));
    assert_eq!(dark.iter().collect::<std::collections::HashSet<_>>().len(), 32);
}
