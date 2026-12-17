//! Strongly typed data models for Clash (`mihomo`) settings, subscriptions, proxies, rules,
//! connections, logs, and core runtime status.

use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Validates a user-supplied HTTP/HTTPS latency probe URL, rejecting non-HTTP schemes,
/// credentials, control/whitespace characters, and localhost/loopback/unspecified hosts.
pub fn validate_latency_test_url(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    let rest = if trimmed.len() > 8 && trimmed.as_bytes()[..8].eq_ignore_ascii_case(b"https://") {
        &trimmed[8..]
    } else if trimmed.len() > 7 && trimmed.as_bytes()[..7].eq_ignore_ascii_case(b"http://") {
        &trimmed[7..]
    } else {
        return Err("Latency test URL must start with http:// or https://");
    };
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("Latency test URL is invalid");
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return Err("Latency test URL is invalid");
    }
    let Some(host) = extract_url_host(authority) else {
        return Err("Latency test URL is invalid");
    };
    if is_loopback_or_unspecified_host(host) {
        return Err("Latency test URL cannot target localhost or loopback");
    }
    Ok(trimmed.to_owned())
}

fn extract_url_host(authority: &str) -> Option<&str> {
    let host = if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        &after_open[..close]
    } else {
        authority.split(':').next()?
    };
    (!host.is_empty()).then_some(host)
}

fn is_loopback_or_unspecified_host(host: &str) -> bool {
    let lc = host.trim_end_matches('.').to_ascii_lowercase();
    if lc == "localhost" || lc.ends_with(".localhost") {
        return true;
    }
    if let Ok(ip) = lc.parse::<std::net::IpAddr>() {
        let canonical = ip.to_canonical();
        return canonical.is_loopback() || canonical.is_unspecified();
    }
    false
}

/// Returns the expected HTTP status specification for a Mihomo `/delay` probe URL.
#[must_use]
pub fn expected_status_for_delay_url(test_url: &str) -> &'static str {
    let after_scheme = test_url
        .find("://")
        .and_then(|i| test_url.get(i + 3..))
        .unwrap_or(test_url);
    let path_start = after_scheme.find('/').unwrap_or(after_scheme.len());
    let path_and_query = &after_scheme[path_start..];
    let path_end = path_and_query
        .find(['?', '#'])
        .unwrap_or(path_and_query.len());
    let path = path_and_query[..path_end].to_ascii_lowercase();
    if path.ends_with("/generate_204")
        || path.ends_with("/gen_204")
        || path == "generate_204"
        || path == "gen_204"
    {
        "204"
    } else {
        "200-399"
    }
}

/// Standard Windows loopback and private LAN bypass list for `ProxyOverride`.
#[must_use]
pub fn default_windows_proxy_bypass() -> String {
    "localhost;127.*;10.*;172.16.*;172.17.*;172.18.*;172.19.*;172.20.*;172.21.*;172.22.*;172.23.*;172.24.*;172.25.*;172.26.*;172.27.*;172.28.*;172.29.*;172.30.*;172.31.*;192.168.*;<local>"
        .to_owned()
}

/// Clash routing mode (`rule` / `global` / `direct`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProxyMode {
    #[default]
    Rule,
    Global,
    Direct,
}

impl ProxyMode {
    #[must_use]
    pub const fn as_api_str(self) -> &'static str {
        match self {
            Self::Rule => "rule",
            Self::Global => "global",
            Self::Direct => "direct",
        }
    }

    #[must_use]
    pub fn from_api_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "global" => Self::Global,
            "direct" => Self::Direct,
            _ => Self::Rule,
        }
    }
}

fn default_mixed_port() -> u16 {
    7897
}

fn default_tun_stack() -> String {
    "mixed".to_owned()
}

fn default_latency_test_url() -> String {
    "https://www.gstatic.com/generate_204".to_owned()
}

fn default_latency_timeout_ms() -> u32 {
    5000
}

fn default_true() -> bool {
    true
}

fn default_system_str() -> String {
    "system".to_owned()
}

/// One user-authored custom routing rule prepended ahead of subscription rules during synthesis.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomRule {
    pub rule_type: String,
    pub payload: String,
    pub policy: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl CustomRule {
    /// Formats the rule as a Clash/Mihomo `rules:` list item (appending `,no-resolve` for CIDR rules).
    #[must_use]
    pub fn to_clash_rule_line(&self) -> String {
        let rt = self.rule_type.trim().to_ascii_uppercase();
        let payload = self.payload.trim();
        let policy = self.policy.trim();
        if (rt == "IP-CIDR" || rt == "IP-CIDR6") && !policy.to_ascii_lowercase().contains("no-resolve") {
            format!("{rt},{payload},{policy},no-resolve")
        } else {
            format!("{rt},{payload},{policy}")
        }
    }
}

/// Persisted user configuration for standalone **ClashCraft**.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClashSettings {
    #[serde(default = "default_mixed_port")]
    pub mixed_port: u16,
    pub allow_lan: bool,
    pub mode: ProxyMode,
    pub tun_enabled: bool,
    #[serde(default = "default_tun_stack")]
    pub tun_stack: String,
    pub system_proxy_enabled: bool,
    #[serde(default = "default_windows_proxy_bypass")]
    pub system_proxy_bypass: String,
    #[serde(default = "default_latency_test_url")]
    pub latency_test_url: String,
    #[serde(default = "default_latency_timeout_ms")]
    pub latency_timeout_ms: u32,
    /// When `true`, emits `unified-delay: true` so Mihomo measures post-handshake RTT.
    #[serde(default = "default_true")]
    pub unified_delay: bool,
    pub core_path: Option<PathBuf>,
    pub active_profile_id: Option<String>,
    #[serde(default = "default_true")]
    pub auto_start_core: bool,
    #[serde(default = "default_true")]
    pub close_to_tray: bool,
    pub autostart: bool,
    pub silent_start: bool,
    #[serde(default = "default_system_str")]
    pub language: String,
    #[serde(default = "default_system_str")]
    pub appearance_mode: String,
    pub sidebar_collapsed: bool,
    /// Sidebar display state: `0` = Expanded (`196px`), `1` = Icon Rail (`64px`), `2` = Hidden (`0px`).
    #[serde(default)]
    pub sidebar_mode: u8,
    /// User-defined routing rules prepended at highest priority (survives subscription updates).
    #[serde(default)]
    pub custom_rules: Vec<CustomRule>,
    /// Optional global YAML top-level blocks merged into runtime.yaml (e.g. `dns:`, `sniffer:`, `hosts:`).
    #[serde(default)]
    pub yaml_override: String,
    /// Close active sockets routed through a group when switching to another node.
    #[serde(default = "default_true")]
    pub auto_close_old_connections: bool,
    /// Hide proxy nodes whose latency probe failed/timed out in the Proxies view.
    #[serde(default)]
    pub hide_unavailable_nodes: bool,
    /// Mirrors HKCU `clash://` & `mihomo://` URL protocol handler registration.
    #[serde(default)]
    pub register_clash_scheme: bool,
    /// When `true`, renders the Subscriptions page as a responsive card grid instead of a list.
    #[serde(default)]
    pub profiles_grid_view: bool,
}

impl Default for ClashSettings {
    fn default() -> Self {
        Self {
            mixed_port: default_mixed_port(),
            allow_lan: false,
            mode: ProxyMode::Rule,
            tun_enabled: false,
            tun_stack: default_tun_stack(),
            system_proxy_enabled: false,
            system_proxy_bypass: default_windows_proxy_bypass(),
            latency_test_url: default_latency_test_url(),
            latency_timeout_ms: default_latency_timeout_ms(),
            unified_delay: true,
            core_path: None,
            active_profile_id: None,
            auto_start_core: true,
            close_to_tray: true,
            autostart: false,
            silent_start: false,
            language: default_system_str(),
            appearance_mode: default_system_str(),
            sidebar_collapsed: false,
            sidebar_mode: 0,
            custom_rules: Vec::new(),
            yaml_override: String::new(),
            auto_close_old_connections: true,
            hide_unavailable_nodes: false,
            register_clash_scheme: false,
            profiles_grid_view: false,
        }
    }
}

/// Subscription quota and expiration metadata parsed from the `Subscription-Userinfo` HTTP header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubscriptionUserInfo {
    pub upload: u64,
    pub download: u64,
    pub total: u64,
    pub expire_unix: Option<i64>,
}

impl SubscriptionUserInfo {
    #[must_use]
    pub const fn used_bytes(self) -> u64 {
        self.upload.saturating_add(self.download)
    }

    #[must_use]
    pub fn used_fraction(self) -> f32 {
        if self.total == 0 {
            return 0.0;
        }
        (self.used_bytes() as f64 / self.total as f64).clamp(0.0, 1.0) as f32
    }
}

/// Parses standard Clash `Subscription-Userinfo` headers:
/// `upload=1234; download=5678; total=10737418240; expire=1767225600`.
#[must_use]
pub fn parse_subscription_userinfo(header: &str) -> Option<SubscriptionUserInfo> {
    let mut info = SubscriptionUserInfo::default();
    let mut matched_any = false;
    for part in header.split(';') {
        let Some((k, v)) = part.split_once('=') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        match key.as_str() {
            "upload" => {
                if let Ok(n) = val.parse::<u64>() {
                    info.upload = n;
                    matched_any = true;
                }
            }
            "download" => {
                if let Ok(n) = val.parse::<u64>() {
                    info.download = n;
                    matched_any = true;
                }
            }
            "total" => {
                if let Ok(n) = val.parse::<u64>() {
                    info.total = n;
                    matched_any = true;
                }
            }
            "expire" => {
                if let Ok(ts) = val.parse::<i64>() {
                    info.expire_unix = (ts > 0).then_some(ts);
                    matched_any = true;
                }
            }
            _ => {}
        }
    }
    matched_any.then_some(info)
}

/// Stored Clash subscription or local YAML profile descriptor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfileEntry {
    pub id: String,
    pub name: String,
    pub url: Option<String>,
    pub file_name: String,
    pub updated_at_unix: i64,
    pub update_interval_hours: u32,
    pub userinfo: Option<SubscriptionUserInfo>,
    pub node_count: usize,
}

impl Default for ProfileEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            url: None,
            file_name: String::new(),
            updated_at_unix: 0,
            update_interval_hours: 24,
            userinfo: None,
            node_count: 0,
        }
    }
}

/// Classification of a Clash proxy policy group returned by `GET /proxies`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProxyGroupType {
    Selector,
    UrlTest,
    Fallback,
    LoadBalance,
    Other(String),
}

impl ProxyGroupType {
    #[must_use]
    pub fn from_api_str(raw: &str) -> Self {
        match raw.trim() {
            "Selector" => Self::Selector,
            "URLTest" => Self::UrlTest,
            "Fallback" => Self::Fallback,
            "LoadBalance" => Self::LoadBalance,
            other => Self::Other(other.to_owned()),
        }
    }

    #[must_use]
    pub fn as_display_str(&self) -> &str {
        match self {
            Self::Selector => "Selector",
            Self::UrlTest => "URLTest",
            Self::Fallback => "Fallback",
            Self::LoadBalance => "LoadBalance",
            Self::Other(s) => s.as_str(),
        }
    }

    #[must_use]
    pub const fn is_selectable(&self) -> bool {
        matches!(self, Self::Selector)
    }
}

/// One policy group (e.g. `PROXY`, `Auto`, `Streaming`) from `GET /proxies`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyGroup {
    pub name: String,
    pub group_type: ProxyGroupType,
    pub now: String,
    pub all: Vec<String>,
    pub hidden: bool,
}

/// One individual proxy node (or built-in target like `DIRECT`/`REJECT`) from `GET /proxies`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProxyNode {
    pub name: String,
    pub node_type: String,
    pub udp: bool,
    pub delay_ms: Option<u32>,
}

/// Parsed snapshot of `GET /proxies` split into ordered policy groups and a node lookup map.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProxiesSnapshot {
    pub groups: Vec<ProxyGroup>,
    pub nodes: HashMap<String, ProxyNode>,
}

/// One active TCP/UDP connection reported by `GET /connections` or `/connections` WebSocket.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActiveConnection {
    pub id: String,
    pub process: String,
    pub host: String,
    pub destination_ip: String,
    pub destination_port: String,
    pub network: String,
    pub conn_type: String,
    pub rule: String,
    pub rule_payload: String,
    pub chains: Vec<String>,
    pub upload: u64,
    pub download: u64,
    pub start: String,
}

/// Aggregate active connections & cumulative traffic counters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConnectionsSnapshot {
    pub download_total: u64,
    pub upload_total: u64,
    pub connections: Vec<ActiveConnection>,
}

/// One routing rule entry returned by `GET /rules`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleItem {
    pub rule_type: String,
    pub payload: String,
    pub proxy: String,
}

/// Severity level for `mihomo` `/logs` stream entries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LogLevel {
    Debug,
    #[default]
    Info,
    Warning,
    Error,
}

impl LogLevel {
    #[must_use]
    pub fn from_api_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "debug" => Self::Debug,
            "warning" | "warn" => Self::Warning,
            "error" | "err" => Self::Error,
            _ => Self::Info,
        }
    }

    #[must_use]
    pub const fn as_label(self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warning => "WARN",
            Self::Error => "ERROR",
        }
    }
}

/// One real-time log line emitted by `mihomo`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogEntry {
    pub level: LogLevel,
    pub payload: String,
    pub timestamp_secs: i64,
}

/// One 1-second real-time throughput sample from `/traffic`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrafficSample {
    pub up_bytes_per_sec: u64,
    pub down_bytes_per_sec: u64,
}

/// Lifecycle state of the managed `mihomo` kernel process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum CoreState {
    #[default]
    Stopped,
    Starting,
    Running {
        version: String,
        controller_addr: String,
        pid: u32,
    },
    Error(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscription_userinfo_parses_full_reordered_and_malformed_headers() {
        let full = parse_subscription_userinfo(
            "upload=1073741824; download=2147483648; total=10737418240; expire=1767225600",
        );
        assert_eq!(
            full,
            Some(SubscriptionUserInfo {
                upload: 1_073_741_824,
                download: 2_147_483_648,
                total: 10_737_418_240,
                expire_unix: Some(1_767_225_600),
            })
        );
        if let Some(u) = full {
            assert_eq!(u.used_bytes(), 3_221_225_472);
            assert!((u.used_fraction() - 0.3).abs() < 0.001);
        }

        let reordered = parse_subscription_userinfo("TOTAL=500; Download = 250; Upload=50");
        assert_eq!(
            reordered,
            Some(SubscriptionUserInfo {
                upload: 50,
                download: 250,
                total: 500,
                expire_unix: None,
            })
        );

        let zero_expire = parse_subscription_userinfo("total=100; expire=0");
        assert_eq!(
            zero_expire,
            Some(SubscriptionUserInfo {
                upload: 0,
                download: 0,
                total: 100,
                expire_unix: None,
            })
        );

        assert_eq!(parse_subscription_userinfo("not-a-valid-header"), None);
        assert_eq!(parse_subscription_userinfo(""), None);
    }

    #[test]
    fn latency_test_url_validation_and_expected_status() {
        assert_eq!(
            validate_latency_test_url("  https://www.gstatic.com/generate_204 "),
            Ok("https://www.gstatic.com/generate_204".to_owned())
        );
        assert_eq!(
            validate_latency_test_url("http://cp.cloudflare.com/generate_204"),
            Ok("http://cp.cloudflare.com/generate_204".to_owned())
        );
        assert_eq!(
            validate_latency_test_url("HTTPS://example.com:8443/health?ok=1"),
            Ok("HTTPS://example.com:8443/health?ok=1".to_owned())
        );
        for bad in [
            "",
            "file:///etc/passwd",
            "ftp://example.com/a",
            "https://example.com/a b",
            "https://user:pass@example.com/a",
            "https://",
            "https://[::1",
            "http://localhost/generate_204",
            "http://sub.localhost./generate_204",
            "http://127.0.0.1:8080/test",
            "http://127.0.0.2/test",
            "http://0.0.0.0/test",
            "http://[::1]:9090/test",
            "http://[::ffff:127.0.0.1]/test",
        ] {
            assert!(
                validate_latency_test_url(bad).is_err(),
                "expected {bad:?} to be rejected"
            );
        }

        assert_eq!(
            expected_status_for_delay_url("https://www.gstatic.com/generate_204"),
            "204"
        );
        assert_eq!(
            expected_status_for_delay_url("https://connectivitycheck.gstatic.com/gen_204?t=1"),
            "204"
        );
        assert_eq!(
            expected_status_for_delay_url("https://example.com/health"),
            "200-399"
        );
        assert_eq!(
            expected_status_for_delay_url("https://example.com"),
            "200-399"
        );
    }
}
