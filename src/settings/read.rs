//! Reading raw setting values from the host, with presets, reset-snapshot and bounds.
use super::*;

/// Raw host setting value, returning `None` if it still matches the snapshot
/// recorded by `reset-defaults` (so the setting stays at its built-in default
/// until the user changes it to a new value).
pub(super) fn raw_setting(key: &str) -> Option<String> {
    let cur = host::setting(key);
    // Once the user sets a key to another value it is theirs again, even
    // if they later return to the value it had before the reset.
    let masked = RESET_SNAPSHOT.with(|s| {
        let mut s = s.borrow_mut();
        let Some(map) = s.as_mut() else { return false };
        match map.get(key) {
            Some(saved) if *saved == cur => true,
            Some(_) => {
                map.remove(key);
                false
            }
            None => false,
        }
    });
    if masked { None } else { cur }
}

pub(super) fn raw_bool(key: &str) -> Option<bool> {
    raw_setting(key).and_then(|v| v.parse().ok())
}

pub(super) fn raw_number(key: &str) -> Option<f64> {
    raw_setting(key).and_then(|v| v.parse().ok())
}

pub(super) fn raw_string(key: &str) -> Option<String> {
    let v = raw_setting(key)?;
    serde_json::from_str::<String>(&v).ok().or(Some(v))
}

/// The preset's value for a setting the user left unset or at its default.
pub(super) fn preset_value(key: &str) -> Option<&'static str> {
    PRESET.with(|p| presets::value(&p.borrow(), key))
}

pub(super) fn s_bool(key: &str, default: bool) -> bool {
    match raw_bool(key) {
        Some(v) if v != default => v,
        _ => preset_value(key).map_or(default, |v| v == "true"),
    }
}

pub(super) fn s_num(key: &str, default: f64, min: f64, max: f64) -> f64 {
    let v = match raw_number(key) {
        Some(v) if v.round() != default.round() => v,
        _ => preset_value(key).and_then(|v| v.parse().ok()).unwrap_or(default),
    };
    v.round().clamp(min, max)
}

pub(super) fn s_str(key: &str, default: &str) -> String {
    match raw_string(key).filter(|s| !s.trim().is_empty()) {
        Some(v) if v != default => v,
        _ => preset_value(key).unwrap_or(default).into(),
    }
}

/// A hex color setting; empty or invalid means `None`.
pub(super) fn s_color(key: &str, default: &str) -> Option<String> {
    let v = s_str(key, default);
    is_hex(&v).then(|| v[..7].to_ascii_lowercase())
}
