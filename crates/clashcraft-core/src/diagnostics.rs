//! Real proxy-routed Exit IP / Geolocation probe and official MetaCubeX GeoData updater.

use std::io::Read as _;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::profiles::write_atomic_bytes;

const MAX_GEODATA_BYTES: u64 = 64 * 1024 * 1024;
const MIN_VALID_GEODATA_BYTES: usize = 64 * 1024;

const GEODATA_SOURCES: &[(&str, &str)] = &[
    (
        "geoip.metadb",
        "https://github.com/MetaCubeX/meta-rules-dat/releases/latest/download/geoip.metadb",
    ),
    (
        "geosite.dat",
        "https://github.com/MetaCubeX/meta-rules-dat/releases/latest/download/geosite.dat",
    ),
];

/// Verified outbound IP, geographic location, ISP, and round-trip latency through ClashCraft.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExitIpInfo {
    pub ip: String,
    pub country_code: String,
    pub country: String,
    pub city: String,
    pub isp: String,
    pub latency_ms: u32,
}

impl ExitIpInfo {
    /// Formats a compact human-readable one-line badge such as `JP Tokyo · 203.0.113.1 · 48ms`.
    #[must_use]
    pub fn compact_label(&self) -> String {
        let loc = match (self.country_code.is_empty(), self.city.is_empty()) {
            (false, false) => format!("{} {}", self.country_code, self.city),
            (false, true) => self.country_code.clone(),
            (true, false) => self.city.clone(),
            (true, true) => self.country.clone(),
        };
        if loc.is_empty() {
            format!("{} · {}ms", self.ip, self.latency_ms)
        } else {
            format!("{loc} · {} · {}ms", self.ip, self.latency_ms)
        }
    }
}

fn build_http_agent(mixed_port: u16, timeout_secs: u64) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    let mut cfg = ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(false)
        .timeout_global(Some(Duration::from_secs(timeout_secs.max(4))));
    if mixed_port > 0
        && let Ok(proxy) = ureq::Proxy::new(&format!("http://127.0.0.1:{mixed_port}"))
    {
        cfg = cfg.proxy(Some(proxy));
    }
    cfg.build().into()
}

/// Parses JSON responses from `ipwho.is` or `ipinfo.io/json` into [`ExitIpInfo`].
#[must_use]
pub fn parse_exit_ip_json(v: &serde_json::Value, latency_ms: u32) -> Option<ExitIpInfo> {
    let ip = v
        .get("ip")
        .and_then(serde_json::Value::as_str)?
        .trim()
        .to_owned();
    if ip.is_empty() {
        return None;
    }
    let country_code = v
        .get("country_code")
        .or_else(|| v.get("country"))
        .and_then(serde_json::Value::as_str)
        .map(|s| s.trim().to_ascii_uppercase())
        .filter(|s| s.len() <= 3)
        .unwrap_or_default();
    let country = v
        .get("country")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    let city = v
        .get("city")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    let isp = v
        .get("connection")
        .and_then(|c| c.get("isp").or_else(|| c.get("org")))
        .or_else(|| v.get("org"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();

    Some(ExitIpInfo {
        ip,
        country_code,
        country,
        city,
        isp,
        latency_ms,
    })
}

/// Probes the current outbound exit IP and geographic location routed through `127.0.0.1:{mixed_port}`.
pub fn probe_exit_ip(mixed_port: u16) -> Result<ExitIpInfo, String> {
    let agent = build_http_agent(mixed_port, 10);
    let endpoints = ["https://ipwho.is/", "https://ipinfo.io/json"];
    let mut last_err = "Exit IP probe failed".to_owned();

    for url in endpoints {
        let t0 = Instant::now();
        match agent
            .get(url)
            .header("User-Agent", "ClashCraft/1.0")
            .header("Accept", "application/json")
            .call()
        {
            Ok(mut resp) => {
                let elapsed = t0.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
                let mut body = String::new();
                if resp
                    .body_mut()
                    .as_reader()
                    .take(64 * 1024)
                    .read_to_string(&mut body)
                    .is_ok()
                    && let Ok(json) = serde_json::from_str::<serde_json::Value>(&body)
                    && let Some(info) = parse_exit_ip_json(&json, elapsed)
                {
                    return Ok(info);
                }
                last_err = format!("Unexpected JSON payload from {url}");
            }
            Err(err) => {
                last_err = format!("{url}: {err}");
            }
        }
    }
    Err(last_err)
}

/// Downloads and atomically updates official MetaCubeX `geoip.metadb` and `geosite.dat` into `data_dir`.
pub fn update_geodata_files(data_dir: &Path, mixed_port: u16) -> Result<usize, String> {
    let proxy_agent = build_http_agent(mixed_port, 45);
    let direct_agent = build_http_agent(0, 45);
    let mut updated = 0usize;

    for &(file_name, url) in GEODATA_SOURCES {
        let resp = proxy_agent
            .get(url)
            .header("User-Agent", "ClashCraft/1.0")
            .call()
            .or_else(|_| {
                direct_agent
                    .get(url)
                    .header("User-Agent", "ClashCraft/1.0")
                    .call()
            })
            .map_err(|e| format!("Failed downloading {file_name}: {e}"))?;

        let mut bytes = Vec::new();
        resp.into_body()
            .into_reader()
            .take(MAX_GEODATA_BYTES)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("Failed reading {file_name}: {e}"))?;

        if bytes.len() < MIN_VALID_GEODATA_BYTES {
            return Err(format!(
                "Downloaded {file_name} is unexpectedly small ({} bytes)",
                bytes.len()
            ));
        }
        write_atomic_bytes(&data_dir.join(file_name), &bytes)
            .map_err(|e| format!("Failed saving {file_name}: {e}"))?;
        updated += 1;
    }

    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_exit_ip_json_supports_ipwhois_and_ipinfo() {
        let ipwhois = serde_json::json!({
            "ip": "203.0.113.42",
            "country": "Japan",
            "country_code": "JP",
            "city": "Tokyo",
            "connection": { "isp": "Example Cloud JP" }
        });
        let info = parse_exit_ip_json(&ipwhois, 48);
        assert_eq!(
            info,
            Some(ExitIpInfo {
                ip: "203.0.113.42".to_owned(),
                country_code: "JP".to_owned(),
                country: "Japan".to_owned(),
                city: "Tokyo".to_owned(),
                isp: "Example Cloud JP".to_owned(),
                latency_ms: 48,
            })
        );
        if let Some(i) = info {
            assert_eq!(i.compact_label(), "JP Tokyo · 203.0.113.42 · 48ms");
        }

        let ipinfo = serde_json::json!({
            "ip": "198.51.100.7",
            "city": "Singapore",
            "country": "SG",
            "org": "AS13335 Cloudflare"
        });
        let info2 = parse_exit_ip_json(&ipinfo, 62);
        assert_eq!(
            info2.map(|i| i.compact_label()),
            Some("SG Singapore · 198.51.100.7 · 62ms".to_owned())
        );
    }
}
