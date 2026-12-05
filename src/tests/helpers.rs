use super::*;

/// Project root used by the mock host.
pub(super) const ROOT: &str = "/project";

/// Install a mock host and activate a plugin with stable test settings.
pub(super) fn install_and_activate() -> (MockHost, RainbowThings) {
    let mock = MockHost::install().with_capabilities(&["project.read", "editor.read", "events"]);
    mock.add_project(ROOT);
    // Most tests check text colors; backgrounds only where a test asks.
    mock.set_setting("bracketBackgroundExtensions", "\"py,pyi,pyw\"");
    mock.set_setting("preset", "\"none\"");
    let mut plugin = RainbowThings::default();
    plugin.activate(&mock.context("hwajin.rainbow-things")).unwrap();
    (mock, plugin)
}

/// Collect both static and caret decoration sets for a file.
pub(super) fn all_styled(mock: &MockHost, path: &str) -> Vec<StyledDecoration> {
    let all = mock.styled_decorations();
    let mut v = all.get(&(CARET_SET.to_string(), path.to_string())).cloned().unwrap_or_default();
    v.extend(all.get(&(SET.to_string(), path.to_string())).cloned().unwrap_or_default());
    v
}

/// Styled items that paint a background (not the text-color fallback).
pub(super) fn styled(mock: &MockHost, path: &str) -> Vec<StyledDecoration> {
    all_styled(mock, path).into_iter().filter(|i| i.colors.as_ref().is_some_and(|c| c.background.is_some())).collect()
}

/// Resolve the default bracket palette.
pub(super) fn default_palette() -> Vec<String> {
    resolve(DEFAULT_PALETTE, "")
}

/// Open and scan a mock editor, then publish its decorations.
pub(super) fn open(mock: &MockHost, plugin: &mut RainbowThings, name: &str, text: &str) -> String {
    let path = format!("{ROOT}/{name}");
    mock.open_editor(&path, "rust", text, &[]);
    plugin.handle_events(&[Event::FileOpened(path.clone())], &mock.invocation());
    if !name.ends_with(".toml") {
        marks(plugin, &path, 1);
        plugin.render(&path);
    }
    path
}

/// Send a settled caret movement through the plugin event handler.
pub(super) fn caret(mock: &MockHost, plugin: &mut RainbowThings, path: &str, line: u32, col: u32) {
    let data = format!("{{\"path\":\"{path}\",\"line\":{line},\"col\":{col},\"settled\":true}}");
    plugin.handle_events(&[Event::Other { kind: "caret-moved".into(), data }], &mock.invocation());
}

/// Syntax marks for the whole document, as the host would ask.
pub(super) fn marks(plugin: &mut RainbowThings, path: &str, version: u64) -> Vec<SyntaxMark> {
    let request = SyntaxDecorationRequest {
        document: SyntaxDocument { path: path.into(), language: "rust".into(), version },
        ranges: vec![Range { start: Position::new(0, 0), end: Position::new(1_000, 0) }],
        nodes: Vec::new(),
    };
    plugin.syntax_decorations(&request)
}

/// Read the dark-theme foreground of a colored syntax mark.
pub(super) fn dark(m: &SyntaxMark) -> &str {
    &m.foreground.as_ref().unwrap().dark
}

