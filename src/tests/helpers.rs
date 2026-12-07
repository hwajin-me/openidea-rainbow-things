use super::*;

/// Project root used by the mock host.
pub(super) const ROOT: &str = "/project";

/// Install a mock host and activate a plugin with stable test settings.
pub(super) fn install_and_activate() -> (MockHost, RainbowThings) {
    let mock = MockHost::install().with_capabilities(&["project.read", "editor.read", "events"]);
    mock.add_project(ROOT);
    // Most tests check text colors; backgrounds only where a test asks.
    mock.set_setting("bracketBackgroundMode", "\"python\"");
    mock.set_setting("preset", "\"none\"");
    // Most tests were written for one shared depth across bracket kinds.
    mock.set_setting("bracketDepthPerKind", "false");
    mock.set_setting("indentsReach", "\"all\"");
    mock.set_setting("indentBaseTint", "false");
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


/// Counts heap bytes per thread while `measure_peak` runs, so a test can
/// check a scan's peak memory without other test threads in the number.
struct Counting;

thread_local! {
    static TRACK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static LIVE: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
    static PEAK: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

fn note(delta: isize) {
    let _ = TRACK.try_with(|t| {
        if t.get() {
            let live = LIVE.get() + delta;
            LIVE.set(live);
            PEAK.set(PEAK.get().max(live));
        }
    });
}

unsafe impl std::alloc::GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: std::alloc::Layout) -> *mut u8 {
        let p = unsafe { std::alloc::System.alloc(l) };
        if !p.is_null() {
            note(l.size() as isize);
        }
        p
    }
    unsafe fn alloc_zeroed(&self, l: std::alloc::Layout) -> *mut u8 {
        let p = unsafe { std::alloc::System.alloc_zeroed(l) };
        if !p.is_null() {
            note(l.size() as isize);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: std::alloc::Layout) {
        unsafe { std::alloc::System.dealloc(p, l) };
        note(-(l.size() as isize));
    }
    unsafe fn realloc(&self, p: *mut u8, l: std::alloc::Layout, new: usize) -> *mut u8 {
        let q = unsafe { std::alloc::System.realloc(p, l, new) };
        if !q.is_null() {
            note(new as isize - l.size() as isize);
        }
        q
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// Run `f` and return its result with the peak heap growth (bytes) on this
/// thread while it ran.
pub(super) fn measure_peak<R>(f: impl FnOnce() -> R) -> (R, usize) {
    LIVE.set(0);
    PEAK.set(0);
    TRACK.set(true);
    let r = f();
    TRACK.set(false);
    (r, PEAK.get().max(0) as usize)
}

/// Set the scope checkboxes from a `+`-joined list (`highlight+indent`, `none`).
pub(super) fn set_scope(mock: &MockHost, style: &str) {
    let style = style.trim_matches('"');
    for (key, name) in [("scopeHighlight", "highlight"), ("scopeIndent", "indent"), ("scopeRestrain", "restrain")] {
        mock.set_setting(key, if style.split('+').any(|p| p == name) { "true" } else { "false" });
    }
}
