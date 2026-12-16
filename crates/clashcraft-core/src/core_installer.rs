//! Built-in bundled `mihomo.exe` kernel discovery, version probing (`-v`), and optional custom local binary override.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Offline GeoIP & GeoSite database filenames shipped alongside `mihomo.exe`.
pub const BUNDLED_GEODATA_FILES: &[&str] = &[
    "geoip.metadb",
    "geosite.dat",
    "country.mmdb",
    "geoip.dat",
];

/// Copies any bundled offline GeoIP/GeoSite database files sitting alongside `core_exe` (or in the
/// bundled core directory) into `data_dir` if not yet present, so `GEOIP` / `GEOSITE` rules start
/// in milliseconds completely offline without attempting to download from GitHub on first launch.
pub fn ensure_bundled_geodata_seeded(core_exe: &Path, data_dir: &Path) {
    let _ = fs::create_dir_all(data_dir);
    let mut search_dirs = Vec::new();
    if let Some(parent) = core_exe.parent() {
        search_dirs.push(parent.to_path_buf());
    }
    for cand in bundled_core_candidates() {
        if let Some(parent) = cand.parent()
            && !search_dirs.iter().any(|d| same_path_ci(d, parent))
        {
            search_dirs.push(parent.to_path_buf());
        }
    }

    for &file_name in BUNDLED_GEODATA_FILES {
        let dest = data_dir.join(file_name);
        if dest.metadata().is_ok_and(|m| m.is_file() && m.len() > 64) {
            continue;
        }
        for dir in &search_dirs {
            let src = dir.join(file_name);
            if src.metadata().is_ok_and(|m| m.is_file() && m.len() > 64) {
                let tmp = data_dir.join(format!("{file_name}.tmp.{}", std::process::id()));
                if fs::copy(&src, &tmp).is_ok() {
                    let _ = fs::rename(&tmp, &dest);
                } else {
                    let _ = fs::remove_file(&tmp);
                }
                break;
            }
        }
    }
}

/// Verified `mihomo` binary location and reported version string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreProbeResult {
    pub path: PathBuf,
    pub version: String,
    pub is_bundled: bool,
}

/// Returns the user-overridden custom core destination (`<data_dir>/core/mihomo.exe`).
#[must_use]
pub fn managed_core_path(data_dir: &Path) -> PathBuf {
    data_dir.join("core").join("mihomo.exe")
}

/// Resolves the built-in `mihomo.exe` shipped alongside `clashcraft.exe` (or inside workspace `assets/core/` during `cargo run`).
#[must_use]
pub fn bundled_core_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(cur_exe) = std::env::current_exe()
        && let Some(dir) = cur_exe.parent()
    {
        out.push(dir.join("mihomo.exe"));
        out.push(dir.join("core").join("mihomo.exe"));
        // Dev `target/debug/clashcraft.exe` -> `<workspace>/assets/core/mihomo.exe`
        if let Some(ws) = dir.parent().and_then(Path::parent) {
            out.push(ws.join("assets").join("core").join("mihomo.exe"));
        }
    }
    out
}

/// Checks whether `exe_path` refers to the built-in bundled `mihomo.exe` rather than a custom override.
#[must_use]
pub fn is_bundled_core_path(exe_path: &Path) -> bool {
    bundled_core_candidates()
        .iter()
        .any(|cand| same_path_ci(cand, exe_path))
}

/// Executes `<exe_path> -v` silently (`CREATE_NO_WINDOW`) and validates it is a `mihomo` / Clash Meta binary.
pub fn probe_core_binary(exe_path: &Path) -> Result<CoreProbeResult, String> {
    if !exe_path.is_file() {
        return Err(format!("Core binary not found: {}", exe_path.display()));
    }
    let mut cmd = Command::new(exe_path);
    cmd.arg("-v")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    apply_no_window(&mut cmd);

    let output = cmd
        .output()
        .map_err(|e| format!("Failed to run {}: {e}", exe_path.display()))?;
    if !output.status.success() {
        return Err(format!("Binary exited with {}", output.status));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}\n{stderr}");
    let Some(version) = parse_mihomo_version_output(&combined) else {
        return Err("Selected executable is not a valid Mihomo / Clash Meta core".to_owned());
    };
    Ok(CoreProbeResult {
        path: exe_path.to_path_buf(),
        version,
        is_bundled: is_bundled_core_path(exe_path),
    })
}

/// Parses the version line printed by `mihomo -v` (e.g. `Mihomo Meta v1.19.35 windows amd64 ...`).
#[must_use]
pub fn parse_mihomo_version_output(raw: &str) -> Option<String> {
    for line in raw.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("mihomo") || lower.contains("clash meta") || lower.contains("clash.meta") {
            let short = trimmed
                .split_whitespace()
                .take(3)
                .collect::<Vec<_>>()
                .join(" ");
            return Some(if short.is_empty() {
                trimmed.to_owned()
            } else {
                short
            });
        }
    }
    None
}

/// Resolves the active `mihomo.exe` kernel:
/// 1. Explicit user override (`configured`), if set and valid;
/// 2. Built-in bundled `mihomo.exe` shipped right next to `clashcraft.exe`;
/// 3. User-imported fallback `<data_dir>/core/mihomo.exe`.
#[must_use]
pub fn discover_existing_core(
    data_dir: &Path,
    configured: Option<&Path>,
) -> Option<CoreProbeResult> {
    let mut candidates = Vec::new();
    if let Some(p) = configured {
        candidates.push(p.to_path_buf());
    }
    candidates.extend(bundled_core_candidates());
    candidates.push(managed_core_path(data_dir));

    for cand in candidates {
        if cand.is_file()
            && let Ok(res) = probe_core_binary(&cand)
        {
            return Some(res);
        }
    }
    None
}

/// Validates a user-selected custom `mihomo.exe` and copies it atomically to `<data_dir>/core/mihomo.exe`.
pub fn import_local_core(data_dir: &Path, src_exe: &Path) -> Result<CoreProbeResult, String> {
    let probed = probe_core_binary(src_exe)?;
    let dest = managed_core_path(data_dir);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Create core dir: {e}"))?;
    }
    if !same_path_ci(src_exe, &dest) {
        let tmp = dest.with_extension(format!("exe.tmp.{}", std::process::id()));
        fs::copy(src_exe, &tmp).map_err(|e| format!("Copy core binary: {e}"))?;
        if dest.exists() {
            let _ = fs::remove_file(&dest);
        }
        fs::rename(&tmp, &dest).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("Install core binary: {e}")
        })?;
    }
    Ok(CoreProbeResult {
        path: dest,
        version: probed.version,
        is_bundled: false,
    })
}

fn same_path_ci(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn apply_no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_mihomo_version_output_accepts_mihomo_and_rejects_unrelated_text() {
        assert_eq!(
            parse_mihomo_version_output("Mihomo Meta v1.19.35 windows amd64 with go1.26.12\n"),
            Some("Mihomo Meta v1.19.35".to_owned())
        );
        assert_eq!(
            parse_mihomo_version_output("Clash Meta v1.18.0 windows amd64"),
            Some("Clash Meta v1.18.0".to_owned())
        );
        assert_eq!(parse_mihomo_version_output("git version 2.47.0"), None);
    }
}
