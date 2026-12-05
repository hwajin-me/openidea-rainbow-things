//! Reading raw setting values from the host, with presets and bounds.
use super::*;

/// The preset's value for a setting the user left unset or at its default.
pub(super) fn preset_value(key: &str) -> Option<&'static str> {
    PRESET.with(|p| presets::value(&p.borrow(), key))
}

pub(super) fn s_bool(key: &str, default: bool) -> bool {
    match host::setting_bool(key) {
        Some(v) if v != default => v,
        _ => preset_value(key).map_or(default, |v| v == "true"),
    }
}

pub(super) fn s_num(key: &str, default: f64, min: f64, max: f64) -> f64 {
    let v = match host::setting_number(key) {
        Some(v) if v.round() != default.round() => v,
        _ => preset_value(key).and_then(|v| v.parse().ok()).unwrap_or(default),
    };
    v.round().clamp(min, max)
}

pub(super) fn s_str(key: &str, default: &str) -> String {
    match host::setting_string(key).filter(|s| !s.trim().is_empty()) {
        Some(v) if v != default => v,
        _ => preset_value(key).unwrap_or(default).into(),
    }
}

/// A hex color setting; empty or invalid means `None`.
pub(super) fn s_color(key: &str, default: &str) -> Option<String> {
    let v = s_str(key, default);
    is_hex(&v).then(|| v[..7].to_ascii_lowercase())
}
