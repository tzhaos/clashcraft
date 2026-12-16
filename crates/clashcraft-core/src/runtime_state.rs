//! Cross-process runtime state snapshot (`runtime_state.json`) & shared `settings.json` I/O
//! shared between the FileCraft GUI (`ClashPanelHost`) and the lightweight `--tray-daemon`.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{ClashSettings, ProxyMode, default_windows_proxy_bypass};

/// Live Clash runtime state written atomically to `<data_dir>/runtime_state.json`
/// so `--tray-daemon` can render accurate checkmarks and patch `mihomo` without booting the GUI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClashRuntimeState {
    pub running: bool,
    pub controller_addr: String,
    pub secret: String,
    pub mode: ProxyMode,
    pub system_proxy_enabled: bool,
    pub tun_enabled: bool,
    pub mixed_port: u16,
    pub system_proxy_bypass: String,
}

impl Default for ClashRuntimeState {
    fn default() -> Self {
        Self {
            running: false,
            controller_addr: String::new(),
            secret: String::new(),
            mode: ProxyMode::Rule,
            system_proxy_enabled: false,
            tun_enabled: false,
            mixed_port: 7897,
            system_proxy_bypass: default_windows_proxy_bypass(),
        }
    }
}

/// Converts [`ProxyMode`] into the compact `u8` used by `TrayDaemonConfig::clash_mode`.
#[must_use]
pub const fn mode_to_tray_u8(mode: ProxyMode) -> u8 {
    match mode {
        ProxyMode::Rule => 0,
        ProxyMode::Global => 1,
        ProxyMode::Direct => 2,
    }
}

/// Converts a `TrayDaemonConfig::clash_mode` `u8` back into [`ProxyMode`].
#[must_use]
pub const fn mode_from_tray_u8(raw: u8) -> ProxyMode {
    match raw {
        1 => ProxyMode::Global,
        2 => ProxyMode::Direct,
        _ => ProxyMode::Rule,
    }
}

/// Returns the canonical path `<data_dir>/runtime_state.json`.
#[must_use]
pub fn runtime_state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("runtime_state.json")
}

/// Atomically writes [`ClashRuntimeState`] to `<data_dir>/runtime_state.json`.
pub fn save_runtime_state(data_dir: &Path, state: &ClashRuntimeState) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|e| format!("Create Clash data dir: {e}"))?;
    let path = runtime_state_path(data_dir);
    let tmp = data_dir.join("runtime_state.json.tmp");
    let raw = serde_json::to_string_pretty(state)
        .map_err(|e| format!("Serialize runtime_state.json: {e}"))?;
    fs::write(&tmp, raw.as_bytes()).map_err(|e| format!("Write runtime_state.json.tmp: {e}"))?;
    if fs::rename(&tmp, &path).is_err() {
        fs::write(&path, raw.as_bytes()).map_err(|e| format!("Write runtime_state.json: {e}"))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

/// Loads `<data_dir>/runtime_state.json`, returning `None` if absent or unreadable.
#[must_use]
pub fn load_runtime_state(data_dir: &Path) -> Option<ClashRuntimeState> {
    let raw = fs::read_to_string(runtime_state_path(data_dir)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Removes `<data_dir>/runtime_state.json` cleanly when the Clash core stops or exits.
pub fn clear_runtime_state(data_dir: &Path) -> Result<(), String> {
    let path = runtime_state_path(data_dir);
    if !path.exists() {
        return Ok(());
    }
    fs::remove_file(&path).map_err(|e| format!("Remove runtime_state.json: {e}"))
}

/// Loads `<data_dir>/settings.json`, falling back to defaults if absent or invalid.
#[must_use]
pub fn load_settings_from_dir(data_dir: &Path) -> ClashSettings {
    let path = data_dir.join("settings.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Atomically persists `<data_dir>/settings.json`.
pub fn save_settings_to_dir(data_dir: &Path, settings: &ClashSettings) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|e| format!("Create Clash data dir: {e}"))?;
    let path = data_dir.join("settings.json");
    let tmp = data_dir.join("settings.json.tmp");
    let raw = serde_json::to_string_pretty(settings)
        .map_err(|e| format!("Serialize settings.json: {e}"))?;
    fs::write(&tmp, raw.as_bytes()).map_err(|e| format!("Write settings.json.tmp: {e}"))?;
    if fs::rename(&tmp, &path).is_err() {
        fs::write(&path, raw.as_bytes()).map_err(|e| format!("Write settings.json: {e}"))?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_state_roundtrip_and_clear_work_atomically()
    -> Result<(), Box<dyn std::error::Error>> {
        let tmp = tempfile::tempdir()?;
        assert!(load_runtime_state(tmp.path()).is_none());

        let state = ClashRuntimeState {
            running: true,
            controller_addr: "127.0.0.1:19090".to_owned(),
            secret: "fc-secret-xyz".to_owned(),
            mode: ProxyMode::Global,
            system_proxy_enabled: true,
            tun_enabled: true,
            mixed_port: 7897,
            system_proxy_bypass: default_windows_proxy_bypass(),
        };
        save_runtime_state(tmp.path(), &state)?;
        let loaded = load_runtime_state(tmp.path());
        assert_eq!(loaded, Some(state));

        clear_runtime_state(tmp.path())?;
        assert!(load_runtime_state(tmp.path()).is_none());
        // Clearing an already-absent file succeeds cleanly.
        clear_runtime_state(tmp.path())?;
        Ok(())
    }

    #[test]
    fn tray_mode_u8_roundtrips_all_modes() {
        for mode in [ProxyMode::Rule, ProxyMode::Global, ProxyMode::Direct] {
            assert_eq!(mode_from_tray_u8(mode_to_tray_u8(mode)), mode);
        }
        assert_eq!(mode_from_tray_u8(99), ProxyMode::Rule);
    }
}
