//! Runtime localization (`System / 简体中文 / English`) for ClashCraft.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU8, Ordering};

use rustc_hash::FxHashMap;

const LANG_SYSTEM: u8 = 0;
const LANG_ZH: u8 = 1;
const LANG_EN: u8 = 2;

static ACTIVE_LANG: AtomicU8 = AtomicU8::new(LANG_SYSTEM);

static ZH_MAP: LazyLock<FxHashMap<&'static str, &'static str>> = LazyLock::new(|| {
    let raw = include_str!("../i18n/zh.tsv");
    let mut map = FxHashMap::default();
    for line in raw.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let trimmed = line.strip_prefix('\t').unwrap_or(line);
        if let Some((en, zh)) = trimmed.split_once('\t')
            && !en.is_empty()
            && !zh.is_empty()
        {
            map.insert(en, zh);
        }
    }
    map
});

fn system_prefers_zh() -> bool {
    for var in ["LC_ALL", "LANG", "LANGUAGE"] {
        if let Ok(val) = std::env::var(var)
            && val.to_ascii_lowercase().contains("zh")
        {
            return true;
        }
    }
    clashcraft_tray::is_system_ui_language_zh()
}

/// Sets the active language (`"system"`, `"zh"`, or `"en"`).
pub fn set_language_code(code: &str) {
    let v = match code.trim().to_ascii_lowercase().as_str() {
        "zh" | "zh-cn" | "zh-hans" => LANG_ZH,
        "en" | "en-us" => LANG_EN,
        _ => LANG_SYSTEM,
    };
    ACTIVE_LANG.store(v, Ordering::Relaxed);
}

/// Returns `true` when the resolved UI language is Simplified Chinese.
#[must_use]
pub fn is_zh() -> bool {
    match ACTIVE_LANG.load(Ordering::Relaxed) {
        LANG_ZH => true,
        LANG_EN => false,
        _ => system_prefers_zh(),
    }
}

/// Translates an English source string into the active UI language.
#[must_use]
pub fn tr(key: &'static str) -> &'static str {
    if is_zh() {
        ZH_MAP.get(key).copied().unwrap_or(key)
    } else {
        key
    }
}

/// Translates a runtime-owned English catalog key (e.g. from `clashcraft-core` diagnostics).
#[must_use]
pub fn tr_dyn(key: &str) -> &str {
    if is_zh() {
        ZH_MAP.get(key).copied().unwrap_or(key)
    } else {
        key
    }
}

/// Translates a template string containing `{name}` placeholders.
#[must_use]
pub fn tr_fmt(key: &'static str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = tr(key).to_owned();
    for &(name, val) in args {
        let token = format!("{{{name}}}");
        out = out.replace(&token, &val.to_string());
    }
    out
}

/// Formats a byte count into clean binary/decimal units (`0 B`, `42.5 KB`, `12.8 MB`, `1.42 GB`).
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format_trimmed_1(b / KB, "KB")
    } else if b < GB {
        format_trimmed_1(b / MB, "MB")
    } else if b < TB {
        format_trimmed_1(b / GB, "GB")
    } else {
        format_trimmed_1(b / TB, "TB")
    }
}

fn format_trimmed_1(val: f64, unit: &str) -> String {
    let rounded = (val * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < 0.05 {
        format!("{} {unit}", rounded.round() as u64)
    } else {
        format!("{rounded:.1} {unit}")
    }
}

/// Formats subscription quota concisely (`42.8 / 200 GB` when units match, else `512 MB / 200 GB`).
#[must_use]
pub fn format_quota(used: u64, total: u64) -> String {
    let u = format_bytes(used);
    let t = format_bytes(total);
    if let (Some((u_num, u_unit)), Some((_t_num, t_unit))) = (u.split_once(' '), t.split_once(' '))
        && u_unit == t_unit
    {
        return format!("{u_num} / {t}");
    }
    format!("{u} / {t}")
}

/// Formats a Unix epoch timestamp (`i64`) into a concise relative time (`12 分钟前`, `3 小时前`).
#[must_use]
pub fn format_relative_time(unix_secs: i64) -> String {
    if unix_secs <= 0 {
        return "—".to_owned();
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let diff = (now - unix_secs).max(0);
    if is_zh() {
        if diff < 60 {
            "刚刚".to_owned()
        } else if diff < 3600 {
            format!("{} 分钟前", diff / 60)
        } else if diff < 86400 {
            format!("{} 小时前", diff / 3600)
        } else {
            format!("{} 天前", diff / 86400)
        }
    } else if diff < 60 {
        "Just now".to_owned()
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86400 {
        format!("{}h ago", diff / 3600)
    } else {
        format!("{}d ago", diff / 86400)
    }
}

/// Formats a Unix epoch timestamp (`i64`) into `YYYY-MM-DD HH:MM`.
#[must_use]
pub fn format_unix_time(unix_secs: i64) -> String {
    if unix_secs <= 0 {
        return "-".to_owned();
    }
    let Some((y, m, d, hh, mm)) = craft_win_shell::native_local_time_from_unix(unix_secs) else {
        return "-".to_owned();
    };
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}")
}
