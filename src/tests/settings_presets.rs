#[test]
fn styled_text_fallback_for_tree_less_languages() {
    let (mock, mut plugin) = install_and_activate();
    mock.set_setting("fallbackBackgroundOpacity", "35");
    let path = open(&mock, &mut plugin, "a.toml", "a = [1, [2]]");
    let pal = default_palette();
    let bg: Vec<_> = styled(&mock, &path).into_iter().filter_map(|i| i.colors.and_then(|c| c.background)).collect();
    let t = |c: &str| with_alpha(c, 35);
    assert_eq!(bg, [t(&pal[0]), t(&pal[1]), t(&pal[1]), t(&pal[0])]);
    marks(&mut plugin, &path, 1);
    caret(&mock, &mut plugin, &path, 0, 0);
    assert!(styled(&mock, &path).is_empty(), "text colors replace the fallback once the host asks");
}

#[test]
fn palettes() {
    let c = default_palette();
    assert_eq!(c[0], "#ffd700", "Rainbow Brackets gold first");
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
    let path = open(&mock, &mut plugin, "a.rs", "f(a, [b])");
    caret(&mock, &mut plugin, &path, 0, 7);
    assert_eq!(styled(&mock, &path).len(), 1);
    let _ = host::clear_decorations(CARET_SET);
    plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
    assert_eq!(styled(&mock, &path).len(), 1, "scope is sent again");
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
    let g = palette::generate("blue", "dark", 6);
    assert_eq!(g.len(), 6);
    assert!(g.iter().all(|c| palette::is_hex(c)));
    assert_ne!(palette::generate("red", "auto", 3), palette::generate("green", "auto", 3));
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
