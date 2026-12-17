//! Built-in GitHub Releases updater (`#![forbid(unsafe_code)]`).
//!
//! Checks `https://api.github.com/repos/tzhaos/clashcraft/releases/latest`, verifies official
//! GitHub download hosts, streams `ClashCraft-Setup-windows-x64.exe` with live progress and
//! cancellation support, and verifies SHA-256 against `SHA256SUMS.txt` before handing off to
//! `ClashCraft-Setup --auto-update`.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const GITHUB_OWNER: &str = "tzhaos";
pub const GITHUB_REPO: &str = "clashcraft";
pub const GITHUB_RELEASES_API: &str =
    "https://api.github.com/repos/tzhaos/clashcraft/releases/latest";
pub const GITHUB_RELEASES_PAGE: &str = "https://github.com/tzhaos/clashcraft/releases";
pub const SETUP_ASSET_NAME: &str = "ClashCraft-Setup-windows-x64.exe";
pub const CHECKSUMS_ASSET_NAME: &str = "SHA256SUMS.txt";

const ALLOWED_DOWNLOAD_HOSTS: &[&str] = &[
    "github.com",
    "api.github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "github-releases.githubusercontent.com",
];

/// Metadata about a newer GitHub Release ready to download and install.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseUpdateInfo {
    pub version: String,
    pub tag_name: String,
    pub html_url: String,
    pub notes: String,
    pub asset_name: String,
    pub download_url: String,
    pub asset_size: u64,
    pub checksums_url: Option<String>,
}

/// Result returned by [`check_github_release`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCheckResult {
    UpToDate { current: String, latest: String },
    Available(ReleaseUpdateInfo),
}

#[derive(Deserialize)]
struct GhReleasePayload {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAssetPayload>,
}

#[derive(Deserialize)]
struct GhAssetPayload {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Parses a `major.minor.patch` version string (stripping leading `v`/`V` and trailing `-...`/`+...`).
#[must_use]
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// Returns `true` when `candidate` is strictly newer than `current` by SemVer.
#[must_use]
pub fn is_newer_version(current: &str, candidate: &str) -> bool {
    match (parse_semver(current), parse_semver(candidate)) {
        (Some(cur), Some(cand)) => cand > cur,
        _ => false,
    }
}

/// Verifies that a download URL uses HTTPS and points to an official GitHub release host.
#[must_use]
pub fn is_allowed_release_url(url: &str) -> bool {
    let Some(rest) = url.trim().strip_prefix("https://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    ALLOWED_DOWNLOAD_HOSTS.contains(&host.as_str())
}

/// Extracts the 64-char lowercase hex SHA-256 checksum for `asset_name` from a `SHA256SUMS.txt` body.
#[must_use]
pub fn parse_sha256_for_asset(manifest: &str, asset_name: &str) -> Option<String> {
    let target = asset_name.trim();
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name_raw) = parts.next() else {
            continue;
        };
        let name = name_raw
            .trim_start_matches('*')
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(name_raw);
        if name.eq_ignore_ascii_case(target) && is_valid_sha256_hex(hash) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn build_agent(proxy_port: Option<u16>, timeout: Duration) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let mut cfg = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .http_status_as_error(false)
        .timeout_global(Some(timeout));
    if let Some(port) = proxy_port
        && let Ok(proxy) = ureq::Proxy::new(&format!("http://127.0.0.1:{port}"))
    {
        cfg = cfg.proxy(Some(proxy));
    } else {
        cfg = cfg.proxy(None);
    }
    cfg.build().into()
}

fn fetch_text_with_fallback(
    url: &str,
    local_proxy_port: Option<u16>,
    timeout: Duration,
    accept: &str,
) -> Result<String, String> {
    if !is_allowed_release_url(url) {
        return Err("Blocked non-GitHub release URL".to_owned());
    }
    let attempt = |port: Option<u16>| -> Result<String, String> {
        let agent = build_agent(port, timeout);
        let mut resp = agent
            .get(url)
            .header("User-Agent", format!("ClashCraft/{}", env!("CARGO_PKG_VERSION")))
            .header("Accept", accept)
            .call()
            .map_err(|e| format!("Network request failed: {e}"))?;
        let code = resp.status().as_u16();
        if code == 404 {
            return Err("No published release found yet".to_owned());
        }
        if !(200..300).contains(&code) {
            return Err(format!("GitHub API returned HTTP {code}"));
        }
        resp.body_mut()
            .read_to_string()
            .map_err(|e| format!("Failed reading response body: {e}"))
    };

    if let Some(port) = local_proxy_port
        && let Ok(body) = attempt(Some(port))
    {
        return Ok(body);
    }
    attempt(None)
}

/// Checks GitHub Releases for a newer stable version of ClashCraft.
pub fn check_github_release(
    current_version: &str,
    local_proxy_port: Option<u16>,
) -> Result<UpdateCheckResult, String> {
    let raw = fetch_text_with_fallback(
        GITHUB_RELEASES_API,
        local_proxy_port,
        Duration::from_secs(12),
        "application/vnd.github+json",
    )?;
    let release: GhReleasePayload =
        serde_json::from_str(&raw).map_err(|e| format!("Invalid GitHub release JSON: {e}"))?;
    if release.draft || release.prerelease {
        return Ok(UpdateCheckResult::UpToDate {
            current: current_version.to_owned(),
            latest: current_version.to_owned(),
        });
    }
    let clean_ver = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_owned();
    if !is_newer_version(current_version, &release.tag_name) {
        return Ok(UpdateCheckResult::UpToDate {
            current: current_version.to_owned(),
            latest: clean_ver,
        });
    }

    let asset = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(SETUP_ASSET_NAME))
        .ok_or_else(|| format!("Release {} does not contain {SETUP_ASSET_NAME}", release.tag_name))?;
    if !is_allowed_release_url(&asset.browser_download_url) {
        return Err("Release asset URL is not hosted on GitHub".to_owned());
    }
    let checksums_url = release
        .assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case(CHECKSUMS_ASSET_NAME))
        .map(|a| a.browser_download_url.clone())
        .filter(|u| is_allowed_release_url(u));

    let html_url = if is_allowed_release_url(&release.html_url) {
        release.html_url
    } else {
        GITHUB_RELEASES_PAGE.to_owned()
    };

    Ok(UpdateCheckResult::Available(ReleaseUpdateInfo {
        version: clean_ver,
        tag_name: release.tag_name,
        html_url,
        notes: release.body.unwrap_or_default(),
        asset_name: asset.name.clone(),
        download_url: asset.browser_download_url.clone(),
        asset_size: asset.size,
        checksums_url,
    }))
}

/// Computes the lowercase hex SHA-256 digest of a file on disk.
pub fn compute_file_sha256(path: &Path) -> Result<String, String> {
    let mut f = File::open(path).map_err(|e| format!("Cannot open file for SHA-256: {e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("Read error while hashing: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Streams the setup installer into `updates_dir`, verifies SHA-256 against `SHA256SUMS.txt`
/// (when available), and returns the verified executable path.
pub fn download_verified_installer<F>(
    info: &ReleaseUpdateInfo,
    updates_dir: &Path,
    local_proxy_port: Option<u16>,
    cancel: &AtomicBool,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(u64, u64),
{
    if !is_allowed_release_url(&info.download_url) {
        return Err("Blocked non-GitHub installer URL".to_owned());
    }
    fs::create_dir_all(updates_dir)
        .map_err(|e| format!("Failed creating updates folder: {e}"))?;

    let expected_sha = if let Some(ref sums_url) = info.checksums_url {
        let txt = fetch_text_with_fallback(
            sums_url,
            local_proxy_port,
            Duration::from_secs(15),
            "text/plain",
        )?;
        parse_sha256_for_asset(&txt, &info.asset_name)
    } else {
        None
    };

    let safe_ver: String = info
        .version
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    let final_path = updates_dir.join(format!("ClashCraft-Setup-{safe_ver}.exe"));

    // Reuse an already-downloaded file if its SHA-256 matches the release manifest.
    if final_path.is_file()
        && let Some(ref exp) = expected_sha
        && compute_file_sha256(&final_path).is_ok_and(|got| got == *exp)
    {
        let sz = fs::metadata(&final_path).map_or(info.asset_size, |m| m.len());
        on_progress(sz, sz.max(1));
        return Ok(final_path);
    }

    cleanup_old_updates(updates_dir, &final_path);
    let part_path = updates_dir.join(format!("ClashCraft-Setup-{safe_ver}.exe.part"));
    let _ = fs::remove_file(&part_path);

    let res = stream_download_once(
        &info.download_url,
        info.asset_size,
        &part_path,
        local_proxy_port,
        cancel,
        &mut on_progress,
    )
    .or_else(|first_err| {
        if cancel.load(Ordering::Relaxed) || local_proxy_port.is_none() {
            return Err(first_err);
        }
        let _ = fs::remove_file(&part_path);
        stream_download_once(
            &info.download_url,
            info.asset_size,
            &part_path,
            None,
            cancel,
            &mut on_progress,
        )
    });

    let actual_sha = match res {
        Ok(sha) => sha,
        Err(err) => {
            let _ = fs::remove_file(&part_path);
            return Err(err);
        }
    };

    if let Some(ref exp) = expected_sha
        && actual_sha != *exp
    {
        let _ = fs::remove_file(&part_path);
        return Err("Installer SHA-256 verification failed".to_owned());
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path)
        .map_err(|e| format!("Failed finalizing downloaded installer: {e}"))?;
    Ok(final_path)
}

fn stream_download_once<F>(
    url: &str,
    hint_size: u64,
    part_path: &Path,
    proxy_port: Option<u16>,
    cancel: &AtomicBool,
    on_progress: &mut F,
) -> Result<String, String>
where
    F: FnMut(u64, u64),
{
    let agent = build_agent(proxy_port, Duration::from_secs(300));
    let mut resp = agent
        .get(url)
        .header("User-Agent", format!("ClashCraft/{}", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|e| format!("Download failed: {e}"))?;
    let code = resp.status().as_u16();
    if !(200..300).contains(&code) {
        return Err(format!("Download server returned HTTP {code}"));
    }
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(hint_size);

    let mut file =
        File::create(part_path).map_err(|e| format!("Cannot create temporary file: {e}"))?;
    let mut reader = resp.body_mut().as_reader();
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded = 0u64;
    let mut last_reported = 0u64;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Download canceled".to_owned());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("Download interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("Disk write error: {e}"))?;
        hasher.update(&buf[..n]);
        downloaded = downloaded.saturating_add(n as u64);
        if downloaded.saturating_sub(last_reported) >= 128 * 1024 || downloaded == total {
            last_reported = downloaded;
            on_progress(downloaded, total.max(downloaded));
        }
    }
    file.flush().map_err(|e| format!("Disk flush error: {e}"))?;
    if downloaded < 1024 * 64 {
        return Err("Downloaded installer is unexpectedly small".to_owned());
    }
    on_progress(downloaded, total.max(downloaded));
    Ok(hex_lower(&hasher.finalize()))
}

fn cleanup_old_updates(updates_dir: &Path, keep_path: &Path) {
    let Ok(entries) = fs::read_dir(updates_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p != keep_path && p.is_file() {
            let _ = fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prerelease_suffix() {
        assert_eq!(parse_semver("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver("1.0.0-rc.1"), Some((1, 0, 0)));
        assert!(is_newer_version("1.0.0", "v1.0.1"));
        assert!(is_newer_version("1.0.0", "v1.1.0"));
        assert!(!is_newer_version("1.0.0", "v1.0.0"));
        assert!(!is_newer_version("1.2.0", "v1.1.9"));
    }

    #[test]
    fn sha256_manifest_parser_matches_exact_asset_and_rejects_bad_hex() {
        let good_hex = "a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90";
        let text = format!(
            "# release checksums\n\
             {good_hex}  ClashCraft-Setup-windows-x64.exe\n\
             deadbeef  ClashCraft-windows-x64.msi\n"
        );
        assert_eq!(
            parse_sha256_for_asset(&text, SETUP_ASSET_NAME),
            Some(good_hex.to_owned())
        );
        assert_eq!(
            parse_sha256_for_asset(&text, "ClashCraft-windows-x64.msi"),
            None
        );
    }

    #[test]
    fn release_url_allowlist_accepts_github_and_rejects_arbitrary_hosts() {
        assert!(is_allowed_release_url(GITHUB_RELEASES_API));
        assert!(is_allowed_release_url(
            "https://github.com/tzhaos/clashcraft/releases/download/v1.0.0/ClashCraft-Setup-windows-x64.exe"
        ));
        assert!(is_allowed_release_url(
            "https://objects.githubusercontent.com/github-production-release-asset-2e65be/123"
        ));
        assert!(!is_allowed_release_url(
            "http://github.com/tzhaos/clashcraft/releases/latest"
        ));
        assert!(!is_allowed_release_url(
            "https://evil.example.com/ClashCraft-Setup-windows-x64.exe"
        ));
    }
}
