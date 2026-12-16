//! Remote Clash subscription fetcher, YAML sanity validator, and safe pre-check rollback importer.

use std::fs;
use std::path::Path;
use std::time::Duration;

use crate::core_manager::ClashCoreManager;
use crate::model::{
    ClashSettings, ProfileEntry, SubscriptionUserInfo, parse_subscription_userinfo,
};
use crate::profiles::{ProfileStore, synthesize_runtime_yaml};

const SUBSCRIPTION_USER_AGENT: &str = "clash.meta/1.19 (ClashCraft)";
const MAX_SUBSCRIPTION_BYTES: u64 = 16 * 1024 * 1024;

/// Parses a `clash://install-config?url=...&name=...` or `mihomo://install-config?url=...` deep link.
///
/// Returns `Some((optional_name, decoded_http_url))` when the URI contains a valid HTTP(S) subscription URL.
#[must_use]
pub fn parse_clash_deep_link(raw: &str) -> Option<(Option<String>, String)> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("clash://") && !lower.starts_with("mihomo://") {
        return None;
    }
    let (_, query) = trimmed.split_once('?')?;
    let mut url: Option<String> = None;
    let mut name: Option<String> = None;
    for pair in query.split('&') {
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = percent_decode_utf8(&v.replace('+', "%20"));
        let val = val.trim().to_owned();
        if val.is_empty() {
            continue;
        }
        match key.as_str() {
            "url" => url = Some(val),
            "name" => name = Some(val),
            _ => {}
        }
    }
    let url = url?;
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return None;
    }
    Some((name, url))
}

/// Decoded remote subscription response returned by [`fetch_subscription_url`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchedSubscription {
    pub yaml: String,
    pub suggested_name: String,
    pub userinfo: Option<SubscriptionUserInfo>,
    pub update_interval_hours: u32,
}

/// Validates that downloaded/local content looks like a Clash YAML profile rather than an HTML
/// error/login page or empty file.
pub fn validate_yaml_looks_like_clash(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return Err("Profile YAML is empty".to_owned());
    }
    let head_lower: String = trimmed.chars().take(256).collect::<String>().to_ascii_lowercase();
    if head_lower.starts_with("<!doctype html")
        || head_lower.starts_with("<html")
        || head_lower.contains("<head>")
        || head_lower.contains("<body>")
    {
        return Err("Subscription returned an HTML page instead of a Clash YAML config".to_owned());
    }
    let has_yaml_key = trimmed.lines().any(|line| {
        let t = line.trim();
        !t.is_empty() && !t.starts_with('#') && t.contains(':')
    });
    if !has_yaml_key {
        return Err("Content does not appear to be valid Clash YAML".to_owned());
    }
    Ok(())
}

/// Extracts a clean profile display name from `Content-Disposition` or falls back to URL host/leaf.
#[must_use]
pub fn extract_profile_name(content_disposition: Option<&str>, url: &str) -> String {
    if let Some(cd) = content_disposition
        && let Some(parsed) = parse_content_disposition_filename(cd)
    {
        let stripped = strip_yaml_extension(&parsed);
        if !stripped.is_empty() {
            return stripped;
        }
    }
    let without_scheme = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))
        .unwrap_or(url.trim());
    let host_part = without_scheme.split('/').next().unwrap_or("");
    let host_only = host_part.split(':').next().unwrap_or("").trim();
    if !host_only.is_empty() {
        host_only.to_owned()
    } else {
        "Subscription".to_owned()
    }
}

fn parse_content_disposition_filename(header: &str) -> Option<String> {
    for part in header.split(';') {
        let trimmed = part.trim();
        if let Some(rest) = strip_ascii_prefix_ci(trimmed, "filename*=") {
            let encoded = rest
                .split("''")
                .nth(1)
                .unwrap_or(rest)
                .trim_matches('"')
                .trim();
            let decoded = percent_decode_utf8(encoded);
            if !decoded.trim().is_empty() {
                return Some(decoded.trim().to_owned());
            }
        }
    }
    for part in header.split(';') {
        let trimmed = part.trim();
        if let Some(rest) = strip_ascii_prefix_ci(trimmed, "filename=") {
            let val = rest.trim().trim_matches('"').trim();
            if !val.is_empty() {
                return Some(val.to_owned());
            }
        }
    }
    None
}

fn strip_ascii_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() < prefix.len() {
        return None;
    }
    let (head, tail) = s.split_at(prefix.len());
    head.eq_ignore_ascii_case(prefix).then_some(tail)
}

fn strip_yaml_extension(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".yaml") {
        name[..name.len() - 5].trim().to_owned()
    } else if lower.ends_with(".yml") {
        name[..name.len() - 4].trim().to_owned()
    } else {
        name.trim().to_owned()
    }
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn is_loopback_url(url: &str) -> bool {
    let rest = url
        .trim()
        .strip_prefix("http://")
        .or_else(|| url.trim().strip_prefix("https://"))
        .unwrap_or("");
    let host_port = rest.split('/').next().unwrap_or("");
    let host = host_port.split(':').next().unwrap_or("");
    host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost")
}

/// Fetches a remote Clash subscription URL with `User-Agent: clash.meta/1.19 (FileCraft)`,
/// parsing `Subscription-Userinfo`, `Content-Disposition`, and `profile-update-interval`.
pub fn fetch_subscription_url(url: &str, timeout_secs: u64) -> Result<FetchedSubscription, String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
        return Err("Subscription URL must start with http:// or https://".to_owned());
    }
    let loopback = is_loopback_url(trimmed);
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let mut builder = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(false)
        .timeout_global(Some(Duration::from_secs(timeout_secs.max(5))));
    if loopback {
        builder = builder.proxy(None);
    }
    let agent: ureq::Agent = builder.build().into();

    let resp = agent
        .get(trimmed)
        .header("User-Agent", SUBSCRIPTION_USER_AGENT)
        .call()
        .map_err(|e| format!("Failed to download subscription: {e}"))?;

    let userinfo = resp
        .headers()
        .get("subscription-userinfo")
        .and_then(|v| v.to_str().ok())
        .and_then(parse_subscription_userinfo);
    let cd = resp
        .headers()
        .get("content-disposition")
        .and_then(|v| v.to_str().ok())
        .map(ToOwned::to_owned);
    let update_interval_hours = resp
        .headers()
        .get("profile-update-interval")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u32>().ok())
        .filter(|&h| h > 0)
        .unwrap_or(24);

    let yaml = resp
        .into_body()
        .with_config()
        .limit(MAX_SUBSCRIPTION_BYTES)
        .read_to_string()
        .map_err(|e| format!("Failed to read subscription body: {e}"))?;

    validate_yaml_looks_like_clash(&yaml)?;
    let suggested_name = extract_profile_name(cd.as_deref(), trimmed);
    Ok(FetchedSubscription {
        yaml,
        suggested_name,
        userinfo,
        update_interval_hours,
    })
}

fn precheck_yaml_with_core(
    data_dir: &Path,
    yaml_content: &str,
    core_exe: Option<&Path>,
    settings: &ClashSettings,
) -> Result<(), String> {
    let Some(exe) = core_exe.filter(|p| p.is_file()) else {
        return Ok(());
    };
    fs::create_dir_all(data_dir).map_err(|e| format!("Create clash dir: {e}"))?;
    let staged = data_dir.join(format!("precheck_{}.yaml", std::process::id()));
    let synthesized = synthesize_runtime_yaml(yaml_content, settings, "127.0.0.1:0", "precheck");
    fs::write(&staged, synthesized.as_bytes())
        .map_err(|e| format!("Write precheck YAML: {e}"))?;
    let res = ClashCoreManager::test_config(exe, data_dir, &staged);
    let _ = fs::remove_file(&staged);
    res
}

/// Imports a remote Clash subscription URL with optional `mihomo -t` syntax pre-check before saving.
pub fn import_remote_profile(
    store: &mut ProfileStore,
    name_override: Option<&str>,
    url: &str,
    core_exe: Option<&Path>,
    settings: &ClashSettings,
) -> Result<ProfileEntry, String> {
    let fetched = fetch_subscription_url(url, 20)?;
    precheck_yaml_with_core(store.data_dir(), &fetched.yaml, core_exe, settings)?;
    let name = name_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or(fetched.suggested_name, ToOwned::to_owned);
    store.save_profile(
        None,
        name,
        Some(url.trim().to_owned()),
        &fetched.yaml,
        fetched.userinfo,
        fetched.update_interval_hours,
    )
}

/// Updates an existing remote profile in place; preserves the previous working YAML if download
/// or `mihomo -t` syntax validation fails (automatic rollback).
pub fn update_remote_profile(
    store: &mut ProfileStore,
    profile_id: &str,
    core_exe: Option<&Path>,
    settings: &ClashSettings,
) -> Result<ProfileEntry, String> {
    let existing = store
        .list()?
        .into_iter()
        .find(|p| p.id == profile_id)
        .ok_or_else(|| format!("Profile not found: {profile_id}"))?;
    let url = existing
        .url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "Local profile has no remote subscription URL".to_owned())?;

    let fetched = fetch_subscription_url(url, 20)?;
    precheck_yaml_with_core(store.data_dir(), &fetched.yaml, core_exe, settings)?;
    store.save_profile(
        Some(existing.id),
        existing.name,
        Some(url.to_owned()),
        &fetched.yaml,
        fetched.userinfo.or(existing.userinfo),
        fetched.update_interval_hours,
    )
}

/// Imports a local `.yaml` / `.yml` file into the profile store with optional `mihomo -t` pre-check.
pub fn import_local_yaml_profile(
    store: &mut ProfileStore,
    src_path: &Path,
    name_override: Option<&str>,
    core_exe: Option<&Path>,
    settings: &ClashSettings,
) -> Result<ProfileEntry, String> {
    let yaml = fs::read_to_string(src_path).map_err(|e| format!("Read local YAML: {e}"))?;
    validate_yaml_looks_like_clash(&yaml)?;
    precheck_yaml_with_core(store.data_dir(), &yaml, core_exe, settings)?;
    let fallback_name = src_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Local Profile".to_owned());
    let name = name_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or(fallback_name, ToOwned::to_owned);
    store.save_profile(None, name, None, &yaml, None, 24)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::thread;

    use super::*;

    #[test]
    fn remote_import_parses_headers_and_rolls_back_on_html_error_update()
    -> Result<(), Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let call_num = Arc::new(AtomicUsize::new(0));
        let call_bg = Arc::clone(&call_num);

        let server = thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let Ok(cloned) = stream.try_clone() else {
                    break;
                };
                let mut reader = BufReader::new(cloned);
                let mut saw_ua = false;
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_err() || line == "\r\n" || line.is_empty() {
                        break;
                    }
                    if line.to_ascii_lowercase().starts_with("user-agent:")
                        && line.contains("clash.meta")
                    {
                        saw_ua = true;
                    }
                }
                let idx = call_bg.fetch_add(1, Ordering::Relaxed);
                let resp = if !saw_ua {
                    "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_owned()
                } else if idx == 0 {
                    let body = "proxies:\n  - name: HK-1\n    type: ss\n  - name: JP-1\n    type: vmess\nrules:\n  - MATCH,DIRECT\n";
                    format!(
                        "HTTP/1.1 200 OK\r\n\
                         Content-Type: text/yaml\r\n\
                         Content-Disposition: attachment; filename*=UTF-8''My%20Airport.yaml\r\n\
                         Subscription-Userinfo: upload=1024; download=2048; total=1048576; expire=1800000000\r\n\
                         profile-update-interval: 12\r\n\
                         Content-Length: {}\r\n\
                         Connection: close\r\n\r\n{body}",
                        body.len()
                    )
                } else {
                    let html = "<!DOCTYPE html><html><body>502 Bad Gateway</body></html>";
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                        html.len()
                    )
                };
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });

        let dir = tempfile::tempdir()?;
        let mut store = ProfileStore::new(dir.path().to_path_buf());
        let url = format!("http://{addr}/sub");
        let settings = ClashSettings::default();

        let imported = import_remote_profile(&mut store, None, &url, None, &settings)?;
        assert_eq!(imported.name, "My Airport");
        assert_eq!(imported.node_count, 2);
        assert_eq!(imported.update_interval_hours, 12);
        assert_eq!(
            imported.userinfo,
            Some(SubscriptionUserInfo {
                upload: 1024,
                download: 2048,
                total: 1_048_576,
                expire_unix: Some(1_800_000_000),
            })
        );
        let original_yaml = store.read_yaml(&imported.id)?;

        // Second fetch returns an HTML error page -> must fail AND keep original YAML intact.
        let update_res = update_remote_profile(&mut store, &imported.id, None, &settings);
        assert!(update_res.is_err());
        assert_eq!(store.read_yaml(&imported.id)?, original_yaml);

        let _ = server.join();
        Ok(())
    }

    #[test]
    fn import_local_yaml_profile_roundtrips_and_rejects_html()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let mut store = ProfileStore::new(dir.path().join("clash"));
        let yaml_path = dir.path().join("office.yaml");
        fs::write(
            &yaml_path,
            "proxies:\n  - name: Office\n    type: trojan\nrules:\n  - MATCH,DIRECT\n",
        )?;
        let entry =
            import_local_yaml_profile(&mut store, &yaml_path, None, None, &ClashSettings::default())?;
        assert_eq!(entry.name, "office");
        assert_eq!(entry.node_count, 1);
        assert!(entry.url.is_none());

        let bad_path = dir.path().join("bad.yaml");
        fs::write(&bad_path, "<html><body>Not YAML</body></html>")?;
        assert!(
            import_local_yaml_profile(&mut store, &bad_path, None, None, &ClashSettings::default())
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn parse_clash_deep_link_decodes_url_and_name() {
        let link = "clash://install-config?url=https%3A%2F%2Fedge.example.com%2Fsub%3Ftoken%3Dabc%26flag%3Dclash&name=Nebula+Pro";
        assert_eq!(
            parse_clash_deep_link(link),
            Some((
                Some("Nebula Pro".to_owned()),
                "https://edge.example.com/sub?token=abc&flag=clash".to_owned()
            ))
        );
        assert_eq!(
            parse_clash_deep_link("mihomo://install-config?url=http%3A%2F%2F127.0.0.1%2Fa.yaml"),
            Some((None, "http://127.0.0.1/a.yaml".to_owned()))
        );
        assert_eq!(parse_clash_deep_link("clash://install-config?url=ftp://bad"), None);
        assert_eq!(parse_clash_deep_link("https://example.com/sub"), None);
    }
}
