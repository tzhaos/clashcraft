//! `mihomo` binary discovery, version probing (`-v`), local import, and official GitHub Release installer.

use std::fs::{self, File};
use std::io::{Cursor, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const MIHOMO_RELEASES_LATEST_API: &str =
    "https://api.github.com/repos/MetaCubeX/mihomo/releases/latest";
const MAX_CORE_ZIP_BYTES: u64 = 64 * 1024 * 1024;

/// Verified `mihomo` binary location and reported version string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreProbeResult {
    pub path: PathBuf,
    pub version: String,
}

/// Returns the managed core executable destination (`<data_dir>/core/mihomo.exe`).
#[must_use]
pub fn managed_core_path(data_dir: &Path) -> PathBuf {
    data_dir.join("core").join("mihomo.exe")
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
    })
}

/// Parses the version line printed by `mihomo -v` (e.g. `Mihomo Meta v1.19.2 windows amd64 ...`).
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

/// Searches known local locations for an existing verified `mihomo.exe` binary.
#[must_use]
pub fn discover_existing_core(
    data_dir: &Path,
    configured: Option<&Path>,
) -> Option<CoreProbeResult> {
    let mut candidates = Vec::new();
    if let Some(p) = configured {
        candidates.push(p.to_path_buf());
    }
    candidates.push(managed_core_path(data_dir));
    if let Ok(cur_exe) = std::env::current_exe()
        && let Some(dir) = cur_exe.parent()
    {
        candidates.push(dir.join("mihomo.exe"));
        candidates.push(dir.join("core").join("mihomo.exe"));
    }
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            candidates.push(dir.join("mihomo.exe"));
        }
    }

    for cand in candidates {
        if cand.is_file()
            && let Ok(res) = probe_core_binary(&cand)
        {
            return Some(res);
        }
    }
    None
}

/// Validates a user-selected local `mihomo.exe` and copies it atomically to `<data_dir>/core/mihomo.exe`.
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
    })
}

/// Selects the best Windows x64 `.zip` asset download URL from a GitHub Release JSON payload.
///
/// Prefers `mihomo-windows-amd64-compatible-v*.zip` (runs on all x64 CPUs including pre-AVX2),
/// falling back to `mihomo-windows-amd64-v*.zip` (excluding `go120`/`v3`-only unless needed).
#[must_use]
pub fn select_mihomo_windows_asset_url(release_json: &Value) -> Option<(String, String)> {
    let assets = release_json.get("assets")?.as_array()?;
    let mut best_compatible: Option<(String, String)> = None;
    let mut best_standard: Option<(String, String)> = None;

    for asset in assets {
        let name = asset.get("name").and_then(Value::as_str)?;
        let url = asset.get("browser_download_url").and_then(Value::as_str)?;
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".zip") || !lower.starts_with("mihomo-windows-amd64") {
            continue;
        }
        if lower.contains("go120") || lower.contains("go122") || lower.contains("alpha") {
            continue;
        }
        if lower.contains("compatible") && best_compatible.is_none() {
            best_compatible = Some((name.to_owned(), url.to_owned()));
        } else if !lower.contains("-v1-")
            && !lower.contains("-v2-")
            && !lower.contains("-v3-")
            && best_standard.is_none()
        {
            best_standard = Some((name.to_owned(), url.to_owned()));
        }
    }
    best_compatible.or(best_standard)
}

/// Downloads the official Windows x64 `mihomo` release ZIP from MetaCubeX GitHub Releases,
/// extracts `mihomo*.exe` into `<data_dir>/core/mihomo.exe`, and verifies it via `mihomo -v`.
pub fn download_official_mihomo_core(
    data_dir: &Path,
    cancel: &AtomicBool,
) -> Result<CoreProbeResult, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".to_owned());
    }
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(90)))
        .build()
        .into();

    let meta_resp = agent
        .get(MIHOMO_RELEASES_LATEST_API)
        .header("User-Agent", "ClashCraft-Core-Installer")
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Query GitHub Releases failed: {e}"))?;
    let meta_text = meta_resp
        .into_body()
        .read_to_string()
        .map_err(|e| format!("Read GitHub release JSON: {e}"))?;
    let release_json: Value =
        serde_json::from_str(&meta_text).map_err(|e| format!("Parse GitHub release JSON: {e}"))?;
    let (_asset_name, download_url) = select_mihomo_windows_asset_url(&release_json)
        .ok_or_else(|| "No Windows x64 mihomo ZIP asset found in latest release".to_owned())?;

    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".to_owned());
    }

    let zip_resp = agent
        .get(&download_url)
        .header("User-Agent", "ClashCraft-Core-Installer")
        .call()
        .map_err(|e| format!("Download mihomo archive failed: {e}"))?;
    let mut zip_bytes = Vec::new();
    let mut reader = zip_resp.into_body().into_reader();
    let mut chunk = [0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".to_owned());
        }
        let n = reader
            .read(&mut chunk)
            .map_err(|e| format!("Read mihomo ZIP stream: {e}"))?;
        if n == 0 {
            break;
        }
        if (zip_bytes.len() as u64).saturating_add(n as u64) > MAX_CORE_ZIP_BYTES {
            return Err("Downloaded mihomo archive exceeded 64 MiB safety limit".to_owned());
        }
        zip_bytes.extend_from_slice(&chunk[..n]);
    }

    extract_mihomo_exe_from_zip(data_dir, &zip_bytes)
}

/// Extracts the first `mihomo*.exe` entry from an in-memory ZIP archive into `<data_dir>/core/mihomo.exe`
/// and verifies it with [`probe_core_binary`].
pub fn extract_mihomo_exe_from_zip(
    data_dir: &Path,
    zip_bytes: &[u8],
) -> Result<CoreProbeResult, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| format!("Invalid mihomo ZIP archive: {e}"))?;
    let mut exe_index = None;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| format!("Read ZIP entry {i}: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Read ZIP entry name: {e}"))?
            .to_ascii_lowercase();
        if !entry.is_dir() && name.ends_with(".exe") && name.contains("mihomo") {
            exe_index = Some(i);
            break;
        }
    }
    let idx = exe_index.ok_or_else(|| "ZIP archive does not contain a mihomo*.exe binary".to_owned())?;
    let dest = managed_core_path(data_dir);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Create core dir: {e}"))?;
    }
    let tmp = dest.with_extension(format!("exe.tmp.{}", std::process::id()));
    {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("Open ZIP entry: {e}"))?;
        let mut out = File::create(&tmp).map_err(|e| format!("Create temp exe: {e}"))?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("Extract mihomo.exe: {e}"))?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("Write mihomo.exe: {e}"))?;
        }
    }
    if dest.exists() {
        let _ = fs::remove_file(&dest);
    }
    fs::rename(&tmp, &dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Commit mihomo.exe: {e}")
    })?;
    probe_core_binary(&dest)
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
    use serde_json::json;

    use super::*;

    #[test]
    fn select_mihomo_windows_asset_prefers_compatible_amd64_zip() {
        let release = json!({
            "tag_name": "v1.19.2",
            "assets": [
                {
                    "name": "mihomo-linux-amd64-v1.19.2.gz",
                    "browser_download_url": "https://example.com/linux.gz"
                },
                {
                    "name": "mihomo-windows-amd64-v3-v1.19.2.zip",
                    "browser_download_url": "https://example.com/win-v3.zip"
                },
                {
                    "name": "mihomo-windows-amd64-v1.19.2.zip",
                    "browser_download_url": "https://example.com/win-std.zip"
                },
                {
                    "name": "mihomo-windows-amd64-compatible-v1.19.2.zip",
                    "browser_download_url": "https://example.com/win-compat.zip"
                }
            ]
        });
        let picked = select_mihomo_windows_asset_url(&release);
        assert_eq!(
            picked,
            Some((
                "mihomo-windows-amd64-compatible-v1.19.2.zip".to_owned(),
                "https://example.com/win-compat.zip".to_owned()
            ))
        );

        let fallback_release = json!({
            "assets": [
                {
                    "name": "mihomo-windows-amd64-v1.19.2.zip",
                    "browser_download_url": "https://example.com/win-std.zip"
                }
            ]
        });
        assert_eq!(
            select_mihomo_windows_asset_url(&fallback_release),
            Some((
                "mihomo-windows-amd64-v1.19.2.zip".to_owned(),
                "https://example.com/win-std.zip".to_owned()
            ))
        );
    }

    #[test]
    fn parse_mihomo_version_output_accepts_mihomo_and_rejects_unrelated_text() {
        assert_eq!(
            parse_mihomo_version_output("Mihomo Meta v1.19.2 windows amd64 with go1.23.5\n"),
            Some("Mihomo Meta v1.19.2".to_owned())
        );
        assert_eq!(
            parse_mihomo_version_output("Clash Meta v1.18.0 windows amd64"),
            Some("Clash Meta v1.18.0".to_owned())
        );
        assert_eq!(parse_mihomo_version_output("git version 2.47.0"), None);
    }
}
