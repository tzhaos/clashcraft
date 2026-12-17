//! On-demand layered network diagnosis engine (`#![forbid(unsafe_code)]`).
//!
//! Runs concurrent probes across three layers (local settings, direct local network, and proxy /
//! subscription nodes) to attribute offline, timeout, and high-latency issues with explicit
//! confidence levels, actionable suggestions, possible hypotheses, and one-click repair actions.

use std::fs;
use std::net::{IpAddr, SocketAddr, TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::api_client::ClashApiClient;
use crate::model::{
    ClashSettings, ProfileEntry, ProxiesSnapshot, ProxyGroup, ProxyMode,
    validate_latency_test_url,
};
use crate::system_proxy::{get_live_system_proxy, is_loopback_proxy_server, wait_for_local_port};

const DEFAULT_DELAY_URL: &str = "https://www.gstatic.com/generate_204";
const CAPTIVE_URLS: &[&str] = &[
    "http://connect.rom.miui.com/generate_204",
    "http://www.msftconnecttest.com/connecttest.txt",
];
const DIRECT_HTTPS_URLS: &[&str] = &[
    "https://connect.rom.miui.com/generate_204",
    "https://connectivitycheck.platform.hicloud.com/generate_204",
    "https://www.baidu.com/",
];
const DNS_PROBE_HOSTS: &[&str] = &["www.baidu.com", "www.alidns.com"];
const ELEVATED_LATENCY_MS: u32 = 280;
const HIGH_LATENCY_MS: u32 = 600;
const HIGH_DIRECT_LATENCY_MS: u32 = 300;
const CLOCK_SKEW_WARN_SECS: i64 = 60;
const MAX_SAMPLE_NODES: usize = 6;
const MAX_TCP_PROBES: usize = 3;

/// High-level root-cause classification for a network diagnosis run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosisCategory {
    Healthy,
    LocalConfig,
    LocalNetwork,
    SubscriptionService,
    HighLatency,
    Inconclusive,
}

impl DiagnosisCategory {
    #[must_use]
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Healthy => "Healthy",
            Self::LocalConfig => "Local Settings",
            Self::LocalNetwork => "Current Network",
            Self::SubscriptionService => "Subscription / Node",
            Self::HighLatency => "High Latency",
            Self::Inconclusive => "Inconclusive",
        }
    }
}

/// Confidence level attached to the synthesized diagnosis verdict.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosisConfidence {
    High,
    Medium,
    Low,
}

impl DiagnosisConfidence {
    #[must_use]
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::High => "High Confidence",
            Self::Medium => "Medium Confidence",
            Self::Low => "Low Confidence",
        }
    }
}

/// Outcome of a single diagnostic probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
    Skipped,
}

/// Safe, explicit repair action that the UI or CLI can offer based on verified findings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RepairAction {
    StartCore,
    RepairSystemProxy,
    SwitchModeRule,
    SwitchFastestNode {
        group: String,
        node: String,
        delay_ms: u32,
    },
    UpdateActiveSubscription {
        profile_id: String,
    },
    DisableProxyTemporarily,
}

/// One structured probe evidence row inside [`DiagnosisReport`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosisCheck {
    pub id: String,
    pub layer: String,
    pub title_key: String,
    pub status: CheckStatus,
    pub latency_ms: Option<u32>,
    pub detail: String,
}

/// Complete layered network diagnosis output shared by GUI, CLI, and MCP.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosisReport {
    pub category: DiagnosisCategory,
    pub confidence: DiagnosisConfidence,
    pub summary_key: String,
    pub summary_detail: String,
    pub checks: Vec<DiagnosisCheck>,
    pub suggestions: Vec<String>,
    pub hypotheses: Vec<String>,
    pub repairs: Vec<RepairAction>,
    pub elapsed_ms: u32,
}

/// Snapshot input passed to [`run_network_diagnosis`].
#[derive(Clone, Debug)]
pub struct DiagnosisInput {
    pub settings: ClashSettings,
    pub controller_addr: Option<String>,
    pub controller_secret: String,
    pub active_profile: Option<ProfileEntry>,
    pub profile_yaml_path: Option<PathBuf>,
    pub primary_group: Option<String>,
    pub tun_verified: Option<bool>,
    pub skip_os_proxy: bool,
}

#[derive(Clone, Debug)]
struct ParsedNodeEndpoint {
    name: String,
    server: String,
    port: u16,
    node_type: String,
}

#[derive(Clone, Debug, Default)]
struct ProbeSignals {
    core_running: bool,
    mixed_port_open: bool,
    stale_loopback_proxy: bool,
    corporate_proxy_detected: Option<String>,
    env_proxy_detected: Option<String>,
    sys_proxy_active: bool,
    tun_active: bool,
    mode: ProxyMode,
    profile_missing: bool,
    profile_id: Option<String>,
    profile_is_remote: bool,
    profile_expired: bool,
    profile_quota_exhausted: bool,
    profile_empty_nodes: bool,
    dns_failed: bool,
    dns_hijacked: bool,
    captive_portal_host: Option<String>,
    direct_offline: bool,
    direct_latency_ms: Option<u32>,
    tls_mitm: bool,
    clock_skew_secs: Option<i64>,
    group_name: Option<String>,
    current_node: Option<String>,
    current_is_reject: bool,
    current_delay_ms: Option<u32>,
    current_failed: bool,
    sampled_total: usize,
    sampled_ok: usize,
    best_alt: Option<(String, u32)>,
    port443_ok: usize,
    non443_ok: usize,
    non443_fail: usize,
    udp_ok: usize,
    udp_fail: usize,
    tcp_proto_ok: usize,
    raw_tcp_ok: usize,
    raw_tcp_tested: usize,
}

struct DirectNetResult {
    checks: Vec<DiagnosisCheck>,
    dns_failed: bool,
    dns_hijacked: bool,
    captive_portal_host: Option<String>,
    direct_offline: bool,
    direct_latency_ms: Option<u32>,
    tls_mitm: bool,
    clock_skew_secs: Option<i64>,
}

struct ProxyProbeResult {
    checks: Vec<DiagnosisCheck>,
    group_name: Option<String>,
    current_node: Option<String>,
    current_is_reject: bool,
    current_delay_ms: Option<u32>,
    current_failed: bool,
    sampled_total: usize,
    sampled_ok: usize,
    best_alt: Option<(String, u32)>,
    port443_ok: usize,
    non443_ok: usize,
    non443_fail: usize,
    udp_ok: usize,
    udp_fail: usize,
    tcp_proto_ok: usize,
    raw_tcp_ok: usize,
    raw_tcp_tested: usize,
}

/// Runs the full layered diagnosis synchronously (call from a worker thread in GUI).
#[must_use]
pub fn run_network_diagnosis(input: &DiagnosisInput) -> DiagnosisReport {
    run_network_diagnosis_with_progress(input, |_| {})
}

/// Runs the full layered diagnosis while streaming each completed [`DiagnosisCheck`]
/// to `on_check` as probes finish across concurrent layers.
#[must_use]
pub fn run_network_diagnosis_with_progress<F>(
    input: &DiagnosisInput,
    on_check: F,
) -> DiagnosisReport
where
    F: Fn(DiagnosisCheck) + Sync,
{
    let started = Instant::now();
    let mut signals = ProbeSignals {
        mode: input.settings.mode,
        tun_active: input.tun_verified.unwrap_or(input.settings.tun_enabled),
        ..ProbeSignals::default()
    };
    let mut checks = Vec::new();

    // Layer 1: Local core & system proxy checks (fast, < 350ms)
    let client = probe_core(input, &mut signals, &mut checks, &on_check);
    probe_system_proxy(input, &mut signals, &mut checks, &on_check);
    probe_subscription_metadata(input, &mut signals, &mut checks, &on_check);

    let endpoints = input
        .profile_yaml_path
        .as_deref()
        .map(parse_yaml_node_endpoints)
        .unwrap_or_default();
    let test_url = validate_latency_test_url(&input.settings.latency_test_url)
        .unwrap_or_else(|_| DEFAULT_DELAY_URL.to_owned());

    // Layers 2 & 3 run concurrently, streaming individual check completions as they arrive.
    let (direct_res, proxy_res) = std::thread::scope(|s| {
        let on_ref = &on_check;
        let h_direct = s.spawn(move || probe_direct_network(on_ref));
        let h_proxy = s.spawn(move || {
            if let Some(ref api) = client {
                probe_proxy_nodes(
                    api,
                    &test_url,
                    input.primary_group.as_deref(),
                    &endpoints,
                    on_ref,
                )
            } else {
                skipped_proxy_result(on_ref)
            }
        });
        (
            h_direct.join().unwrap_or_else(|_| empty_direct_result()),
            h_proxy.join().unwrap_or_else(|_| skipped_proxy_result(on_ref)),
        )
    });

    checks.extend(direct_res.checks);
    signals.dns_failed = direct_res.dns_failed;
    signals.dns_hijacked = direct_res.dns_hijacked;
    signals.captive_portal_host = direct_res.captive_portal_host;
    signals.direct_offline = direct_res.direct_offline;
    signals.direct_latency_ms = direct_res.direct_latency_ms;
    signals.tls_mitm = direct_res.tls_mitm;
    signals.clock_skew_secs = direct_res.clock_skew_secs;
    merge_proxy_signals(&mut signals, &mut checks, proxy_res);

    let mut report = synthesize_verdict(&signals, checks);
    report.elapsed_ms = started.elapsed().as_millis().min(u128::from(u32::MAX)) as u32;
    report
}

fn merge_proxy_signals(
    signals: &mut ProbeSignals,
    checks: &mut Vec<DiagnosisCheck>,
    res: ProxyProbeResult,
) {
    checks.extend(res.checks);
    signals.group_name = res.group_name;
    signals.current_node = res.current_node;
    signals.current_is_reject = res.current_is_reject;
    signals.current_delay_ms = res.current_delay_ms;
    signals.current_failed = res.current_failed;
    signals.sampled_total = res.sampled_total;
    signals.sampled_ok = res.sampled_ok;
    signals.best_alt = res.best_alt;
    signals.port443_ok = res.port443_ok;
    signals.non443_ok = res.non443_ok;
    signals.non443_fail = res.non443_fail;
    signals.udp_ok = res.udp_ok;
    signals.udp_fail = res.udp_fail;
    signals.tcp_proto_ok = res.tcp_proto_ok;
    signals.raw_tcp_ok = res.raw_tcp_ok;
    signals.raw_tcp_tested = res.raw_tcp_tested;
}

fn push_check<F: Fn(DiagnosisCheck)>(
    checks: &mut Vec<DiagnosisCheck>,
    on_check: &F,
    chk: DiagnosisCheck,
) {
    on_check(chk.clone());
    checks.push(chk);
}

fn probe_core<F: Fn(DiagnosisCheck)>(
    input: &DiagnosisInput,
    signals: &mut ProbeSignals,
    checks: &mut Vec<DiagnosisCheck>,
    on_check: &F,
) -> Option<ClashApiClient> {
    let port = input.settings.mixed_port;
    let port_open = wait_for_local_port(port, Duration::from_millis(250));
    signals.mixed_port_open = port_open;

    let mut live_client = None;
    let mut version_label = String::new();
    if let Some(ref addr) = input.controller_addr
        && !addr.is_empty()
        && let Ok(api) = ClashApiClient::new(addr, &input.controller_secret)
        && let Ok(ver) = api.get_version()
    {
        if let Ok(cfg) = api.get_configs_summary() {
            signals.mode = cfg.mode;
            signals.tun_active = cfg.tun_enabled;
        }
        version_label = ver;
        signals.core_running = true;
        live_client = Some(api);
    }

    let (status, detail) = match (signals.core_running, port_open) {
        (true, true) => (CheckStatus::Pass, format!("{version_label} · :{port}")),
        (true, false) => (CheckStatus::Warn, format!("{version_label} · :{port} closed")),
        (false, _) => (CheckStatus::Fail, "Stopped".to_owned()),
    };
    push_check(
        checks,
        on_check,
        DiagnosisCheck {
            id: "core".to_owned(),
            layer: "local".to_owned(),
            title_key: "Core & Local Port".to_owned(),
            status,
            latency_ms: None,
            detail,
        },
    );
    live_client
}

fn probe_system_proxy<F: Fn(DiagnosisCheck)>(
    input: &DiagnosisInput,
    signals: &mut ProbeSignals,
    checks: &mut Vec<DiagnosisCheck>,
    on_check: &F,
) {
    if input.skip_os_proxy {
        signals.sys_proxy_active = input.settings.system_proxy_enabled;
        push_check(
            checks,
            on_check,
            DiagnosisCheck {
                id: "system_proxy".to_owned(),
                layer: "local".to_owned(),
                title_key: "System Proxy & Route".to_owned(),
                status: CheckStatus::Skipped,
                latency_ms: None,
                detail: "Isolated".to_owned(),
            },
        );
        return;
    }

    signals.env_proxy_detected = ["HTTPS_PROXY", "HTTP_PROXY", "https_proxy", "http_proxy"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()));

    let snap = get_live_system_proxy();
    let port = input.settings.mixed_port;
    let (status, detail) = if snap.enabled {
        let srv = snap.server.trim();
        if is_loopback_proxy_server(srv, port) {
            signals.sys_proxy_active = true;
            if signals.mixed_port_open {
                (CheckStatus::Pass, srv.to_owned())
            } else {
                signals.stale_loopback_proxy = true;
                (CheckStatus::Fail, format!("{srv} (dead)"))
            }
        } else if let Some(loop_port) = extract_loopback_port(srv) {
            let alive = wait_for_local_port(loop_port, Duration::from_millis(120));
            if alive {
                (CheckStatus::Warn, format!("Other local: {srv}"))
            } else {
                signals.stale_loopback_proxy = true;
                (CheckStatus::Fail, format!("{srv} (dead)"))
            }
        } else {
            signals.corporate_proxy_detected = Some(srv.to_owned());
            (CheckStatus::Warn, format!("External: {srv}"))
        }
    } else if signals.tun_active {
        (CheckStatus::Pass, "TUN".to_owned())
    } else {
        (CheckStatus::Warn, "Off".to_owned())
    };

    push_check(
        checks,
        on_check,
        DiagnosisCheck {
            id: "system_proxy".to_owned(),
            layer: "local".to_owned(),
            title_key: "System Proxy & Route".to_owned(),
            status,
            latency_ms: None,
            detail,
        },
    );
}

fn probe_subscription_metadata<F: Fn(DiagnosisCheck)>(
    input: &DiagnosisInput,
    signals: &mut ProbeSignals,
    checks: &mut Vec<DiagnosisCheck>,
    on_check: &F,
) {
    let Some(ref prof) = input.active_profile else {
        signals.profile_missing = true;
        push_check(
            checks,
            on_check,
            DiagnosisCheck {
                id: "subscription".to_owned(),
                layer: "subscription".to_owned(),
                title_key: "Active Subscription".to_owned(),
                status: CheckStatus::Fail,
                latency_ms: None,
                detail: "None".to_owned(),
            },
        );
        return;
    };
    signals.profile_id = Some(prof.id.clone());
    signals.profile_is_remote = prof.url.is_some();

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let (status, detail) = if let Some(ref ui) = prof.userinfo
        && let Some(exp) = ui.expire_unix
        && exp < now
    {
        signals.profile_expired = true;
        (CheckStatus::Fail, format!("{} · Expired", prof.name))
    } else if let Some(ref ui) = prof.userinfo
        && ui.total > 0
        && ui.used_bytes() >= ui.total
    {
        signals.profile_quota_exhausted = true;
        (CheckStatus::Fail, format!("{} · Quota full", prof.name))
    } else if prof.node_count == 0 {
        signals.profile_empty_nodes = true;
        (CheckStatus::Fail, format!("{} · 0 nodes", prof.name))
    } else {
        (
            CheckStatus::Pass,
            format!("{} · {}", prof.name, prof.node_count),
        )
    };

    push_check(
        checks,
        on_check,
        DiagnosisCheck {
            id: "subscription".to_owned(),
            layer: "subscription".to_owned(),
            title_key: "Active Subscription".to_owned(),
            status,
            latency_ms: None,
            detail,
        },
    );
}

fn build_direct_agent(timeout_ms: u64, max_redirects: u32) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder()
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .https_only(false)
        .proxy(None)
        .max_redirects(max_redirects)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_millis(timeout_ms)))
        .build()
        .into()
}

fn empty_direct_result() -> DirectNetResult {
    DirectNetResult {
        checks: Vec::new(),
        dns_failed: false,
        dns_hijacked: false,
        captive_portal_host: None,
        direct_offline: false,
        direct_latency_ms: None,
        tls_mitm: false,
        clock_skew_secs: None,
    }
}

fn probe_direct_network<F: Fn(DiagnosisCheck) + Sync>(on_check: &F) -> DirectNetResult {
    let (dns_out, captive_out, https_out) = std::thread::scope(|s| {
        let h_dns = s.spawn(move || {
            let (dns_failed, dns_hijacked, dns_ms, dns_detail) = run_dns_probe();
            let chk = DiagnosisCheck {
                id: "dns".to_owned(),
                layer: "network".to_owned(),
                title_key: "DNS Resolution".to_owned(),
                status: if dns_failed || dns_hijacked {
                    CheckStatus::Fail
                } else if dns_ms.is_some_and(|m| m > 400) {
                    CheckStatus::Warn
                } else {
                    CheckStatus::Pass
                },
                latency_ms: dns_ms,
                detail: dns_detail,
            };
            on_check(chk.clone());
            (dns_failed, dns_hijacked, chk)
        });
        let h_cap = s.spawn(move || {
            let (captive_host, captive_ms) = run_captive_probe();
            let chk = DiagnosisCheck {
                id: "captive_portal".to_owned(),
                layer: "network".to_owned(),
                title_key: "Captive Portal".to_owned(),
                status: if captive_host.is_some() {
                    CheckStatus::Fail
                } else {
                    CheckStatus::Pass
                },
                latency_ms: captive_ms,
                detail: captive_host
                    .clone()
                    .map_or_else(|| "None".to_owned(), |h| format!("Redirect -> {h}")),
            };
            on_check(chk.clone());
            (captive_host, chk)
        });
        let h_https = s.spawn(move || {
            let (direct_offline, tls_mitm, direct_ms, clock_skew, https_detail) =
                run_direct_https_probe();
            let https_chk = DiagnosisCheck {
                id: "direct_https".to_owned(),
                layer: "network".to_owned(),
                title_key: "Direct Internet".to_owned(),
                status: if direct_offline || tls_mitm {
                    CheckStatus::Fail
                } else if direct_ms.is_some_and(|m| m > HIGH_DIRECT_LATENCY_MS) {
                    CheckStatus::Warn
                } else {
                    CheckStatus::Pass
                },
                latency_ms: direct_ms,
                detail: https_detail,
            };
            on_check(https_chk.clone());
            let clock_chk = match clock_skew {
                Some(skew) => DiagnosisCheck {
                    id: "clock_skew".to_owned(),
                    layer: "local".to_owned(),
                    title_key: "System Clock".to_owned(),
                    status: if skew.abs() > CLOCK_SKEW_WARN_SECS {
                        CheckStatus::Fail
                    } else {
                        CheckStatus::Pass
                    },
                    latency_ms: None,
                    detail: format!("{skew:+} s"),
                },
                None => DiagnosisCheck {
                    id: "clock_skew".to_owned(),
                    layer: "local".to_owned(),
                    title_key: "System Clock".to_owned(),
                    status: CheckStatus::Skipped,
                    latency_ms: None,
                    detail: "Skipped".to_owned(),
                },
            };
            on_check(clock_chk.clone());
            (
                direct_offline,
                tls_mitm,
                direct_ms,
                clock_skew,
                https_chk,
                clock_chk,
            )
        });
        (h_dns.join().ok(), h_cap.join().ok(), h_https.join().ok())
    });

    let mut checks = Vec::with_capacity(4);
    let (dns_failed, dns_hijacked) = if let Some((f, h, chk)) = dns_out {
        checks.push(chk);
        (f, h)
    } else {
        (false, false)
    };
    let captive_host = if let Some((host, chk)) = captive_out {
        checks.push(chk);
        host
    } else {
        None
    };
    let (direct_offline, tls_mitm, direct_ms, clock_skew) =
        if let Some((off, mitm, ms, skew, https_chk, clock_chk)) = https_out {
            checks.push(https_chk);
            checks.push(clock_chk);
            (off, mitm, ms, skew)
        } else {
            (true, false, None, None)
        };

    DirectNetResult {
        checks,
        dns_failed,
        dns_hijacked,
        captive_portal_host: captive_host,
        direct_offline,
        direct_latency_ms: direct_ms,
        tls_mitm,
        clock_skew_secs: clock_skew,
    }
}

fn run_dns_probe() -> (bool, bool, Option<u32>, String) {
    let t0 = Instant::now();
    for host in DNS_PROBE_HOSTS {
        if let Ok(addrs) = (*host, 443_u16).to_socket_addrs() {
            let list: Vec<SocketAddr> = addrs.collect();
            if let Some(first) = list.first() {
                let ms = t0.elapsed().as_millis().min(99_999) as u32;
                let ip = first.ip();
                if ip.is_unspecified() || ip.is_loopback() {
                    return (false, true, Some(ms), format!("{host} -> {ip}"));
                }
                return (false, false, Some(ms), format!("{ip}"));
            }
        }
    }
    (true, false, None, "Lookup failed".to_owned())
}

fn run_captive_probe() -> (Option<String>, Option<u32>) {
    let agent = build_direct_agent(2500, 0);
    for url in CAPTIVE_URLS {
        let t0 = Instant::now();
        if let Ok(resp) = agent.get(*url).header("User-Agent", "ClashCraft/1.0").call() {
            let ms = t0.elapsed().as_millis().min(99_999) as u32;
            let code = resp.status().as_u16();
            if matches!(code, 301 | 302 | 303 | 307 | 308) {
                let loc = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("portal");
                let host = extract_host_from_url(loc).unwrap_or("portal").to_owned();
                return (Some(host), Some(ms));
            }
            if code == 204 || code == 200 {
                return (None, Some(ms));
            }
        }
    }
    (None, None)
}

type DirectHttpsOutcome = (bool, bool, Option<u32>, Option<i64>, String);

fn run_direct_https_probe() -> DirectHttpsOutcome {
    let results: Vec<DirectHttpsOutcome> = std::thread::scope(|s| {
        let handles: Vec<_> = DIRECT_HTTPS_URLS
            .iter()
            .map(|&url| s.spawn(move || probe_single_direct_https(url)))
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });
    if let Some(best) = results
        .iter()
        .filter(|(offline, tls, ..)| !*offline && !*tls)
        .min_by_key(|(_, _, ms, ..)| ms.unwrap_or(u32::MAX))
    {
        return best.clone();
    }
    let saw_tls = results.iter().any(|(_, tls, ..)| *tls);
    let detail = if saw_tls {
        "TLS error".to_owned()
    } else {
        "Unreachable".to_owned()
    };
    (!saw_tls, saw_tls, None, None, detail)
}

fn probe_single_direct_https(url: &str) -> (bool, bool, Option<u32>, Option<i64>, String) {
    let agent = build_direct_agent(3000, 1);
    let t0 = Instant::now();
    match agent.get(url).header("User-Agent", "ClashCraft/1.0").call() {
        Ok(resp) => {
            let ms = t0.elapsed().as_millis().min(99_999) as u32;
            let skew = resp
                .headers()
                .get("date")
                .and_then(|v| v.to_str().ok())
                .and_then(parse_http_date_unix)
                .map(|srv| {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(srv, |d| d.as_secs() as i64);
                    now - srv
                });
            let code = resp.status().as_u16();
            (false, false, Some(ms), skew, format!("HTTP {code}"))
        }
        Err(err) => {
            let lc = err.to_string().to_ascii_lowercase();
            let is_tls = lc.contains("certificate")
                || lc.contains("tls")
                || lc.contains("issuer")
                || lc.contains("handshake");
            (!is_tls, is_tls, None, None, "Unreachable".to_owned())
        }
    }
}

fn skipped_proxy_result<F: Fn(DiagnosisCheck)>(on_check: &F) -> ProxyProbeResult {
    let cur = DiagnosisCheck {
        id: "current_node".to_owned(),
        layer: "subscription".to_owned(),
        title_key: "Current Node".to_owned(),
        status: CheckStatus::Skipped,
        latency_ms: None,
        detail: "Core stopped".to_owned(),
    };
    let smp = DiagnosisCheck {
        id: "sample_nodes".to_owned(),
        layer: "subscription".to_owned(),
        title_key: "Other Nodes (Sample)".to_owned(),
        status: CheckStatus::Skipped,
        latency_ms: None,
        detail: "Core stopped".to_owned(),
    };
    on_check(cur.clone());
    on_check(smp.clone());
    ProxyProbeResult {
        checks: vec![cur, smp],
        group_name: None,
        current_node: None,
        current_is_reject: false,
        current_delay_ms: None,
        current_failed: false,
        sampled_total: 0,
        sampled_ok: 0,
        best_alt: None,
        port443_ok: 0,
        non443_ok: 0,
        non443_fail: 0,
        udp_ok: 0,
        udp_fail: 0,
        tcp_proto_ok: 0,
        raw_tcp_ok: 0,
        raw_tcp_tested: 0,
    }
}

fn select_target_group<'a>(
    snap: &'a ProxiesSnapshot,
    preferred: Option<&str>,
) -> Option<&'a ProxyGroup> {
    if let Some(name) = preferred
        && let Some(g) = snap.groups.iter().find(|g| g.name == name)
    {
        return Some(g);
    }
    snap.groups
        .iter()
        .find(|g| !g.hidden && g.group_type.is_selectable())
        .or_else(|| snap.groups.iter().find(|g| !g.hidden))
}

fn probe_proxy_nodes<F: Fn(DiagnosisCheck) + Sync>(
    api: &ClashApiClient,
    test_url: &str,
    preferred_group: Option<&str>,
    endpoints: &[ParsedNodeEndpoint],
    on_check: &F,
) -> ProxyProbeResult {
    let mut res = ProxyProbeResult {
        checks: Vec::new(),
        group_name: None,
        current_node: None,
        current_is_reject: false,
        current_delay_ms: None,
        current_failed: false,
        sampled_total: 0,
        sampled_ok: 0,
        best_alt: None,
        port443_ok: 0,
        non443_ok: 0,
        non443_fail: 0,
        udp_ok: 0,
        udp_fail: 0,
        tcp_proto_ok: 0,
        raw_tcp_ok: 0,
        raw_tcp_tested: 0,
    };
    let Ok(snap) = api.get_proxies() else {
        return skipped_proxy_result(on_check);
    };
    let Some(group) = select_target_group(&snap, preferred_group) else {
        return res;
    };
    res.group_name = Some(group.name.clone());
    let now = group.now.trim();
    if now.is_empty() {
        return res;
    }
    res.current_node = Some(now.to_owned());

    if matches!(now, "REJECT" | "REJECT-DROP") {
        res.current_is_reject = true;
        push_check(
            &mut res.checks,
            on_check,
            DiagnosisCheck {
                id: "current_node".to_owned(),
                layer: "local".to_owned(),
                title_key: "Current Node".to_owned(),
                status: CheckStatus::Fail,
                latency_ms: None,
                detail: now.to_owned(),
            },
        );
        return res;
    }

    let sample_names = pick_diverse_samples(&group.all, now, endpoints, &snap);
    let (cur_delay, sample_delays) = std::thread::scope(|s| {
        let h_cur = s.spawn(|| api.test_node_delay(now, test_url, 3500));
        let handles: Vec<_> = sample_names
            .iter()
            .map(|n| s.spawn(move || (n.clone(), api.test_node_delay(n, test_url, 3500))))
            .collect();
        let cur = h_cur.join().ok().and_then(Result::ok);
        record_current_node_check(&mut res, now, cur, on_check);
        let alts: Vec<(String, Option<u32>)> = handles
            .into_iter()
            .filter_map(|h| h.join().ok().map(|(n, r)| (n, r.ok())))
            .collect();
        (cur, alts)
    });

    record_sample_checks(&mut res, &sample_delays, endpoints, cur_delay, on_check);
    if res.current_failed && res.sampled_ok == 0 {
        probe_raw_tcp_endpoints(&mut res, now, &sample_names, endpoints, on_check);
    }
    res
}

fn record_current_node_check<F: Fn(DiagnosisCheck)>(
    res: &mut ProxyProbeResult,
    now: &str,
    delay: Option<u32>,
    on_check: &F,
) {
    match delay {
        Some(ms) if ms > 0 => {
            res.current_delay_ms = Some(ms);
            let status = if ms > ELEVATED_LATENCY_MS {
                CheckStatus::Warn
            } else {
                CheckStatus::Pass
            };
            push_check(
                &mut res.checks,
                on_check,
                DiagnosisCheck {
                    id: "current_node".to_owned(),
                    layer: "subscription".to_owned(),
                    title_key: "Current Node".to_owned(),
                    status,
                    latency_ms: Some(ms),
                    detail: truncate_label(now, 24),
                },
            );
        }
        _ => {
            res.current_failed = true;
            push_check(
                &mut res.checks,
                on_check,
                DiagnosisCheck {
                    id: "current_node".to_owned(),
                    layer: "subscription".to_owned(),
                    title_key: "Current Node".to_owned(),
                    status: CheckStatus::Fail,
                    latency_ms: None,
                    detail: format!("{} · Timeout", truncate_label(now, 18)),
                },
            );
        }
    }
}

fn record_sample_checks<F: Fn(DiagnosisCheck)>(
    res: &mut ProxyProbeResult,
    samples: &[(String, Option<u32>)],
    endpoints: &[ParsedNodeEndpoint],
    cur_delay: Option<u32>,
    on_check: &F,
) {
    if samples.is_empty() {
        push_check(
            &mut res.checks,
            on_check,
            DiagnosisCheck {
                id: "sample_nodes".to_owned(),
                layer: "subscription".to_owned(),
                title_key: "Other Nodes (Sample)".to_owned(),
                status: CheckStatus::Skipped,
                latency_ms: None,
                detail: "None".to_owned(),
            },
        );
        return;
    }
    res.sampled_total = samples.len();
    for (name, delay) in samples {
        let ep = endpoints.iter().find(|e| e.name == *name);
        let ok = delay.is_some_and(|m| m > 0);
        if let Some(ms) = *delay
            && ms > 0
        {
            res.sampled_ok += 1;
            if res.best_alt.as_ref().is_none_or(|(_, b)| ms < *b) {
                res.best_alt = Some((name.clone(), ms));
            }
        }
        if let Some(ep) = ep {
            tally_endpoint_outcome(res, ep, ok);
        }
    }
    if let Some(cur) = &res.current_node
        && let Some(ep) = endpoints.iter().find(|e| e.name == *cur)
    {
        tally_endpoint_outcome(res, ep, cur_delay.is_some_and(|m| m > 0));
    }

    let detail = match &res.best_alt {
        Some((_, best_ms)) => format!("{}/{} ok · best {best_ms} ms", res.sampled_ok, res.sampled_total),
        None => format!("0/{} ok", res.sampled_total),
    };
    let status = if res.sampled_ok == 0 {
        CheckStatus::Fail
    } else if res.sampled_ok * 2 < res.sampled_total {
        CheckStatus::Warn
    } else {
        CheckStatus::Pass
    };
    push_check(
        &mut res.checks,
        on_check,
        DiagnosisCheck {
            id: "sample_nodes".to_owned(),
            layer: "subscription".to_owned(),
            title_key: "Other Nodes (Sample)".to_owned(),
            status,
            latency_ms: res.best_alt.as_ref().map(|(_, m)| *m),
            detail,
        },
    );
}

fn tally_endpoint_outcome(res: &mut ProxyProbeResult, ep: &ParsedNodeEndpoint, ok: bool) {
    if is_udp_protocol(&ep.node_type) {
        if ok {
            res.udp_ok += 1;
        } else {
            res.udp_fail += 1;
        }
    } else if ok {
        res.tcp_proto_ok += 1;
    }
    if ep.port == 443 {
        if ok {
            res.port443_ok += 1;
        }
    } else if ok {
        res.non443_ok += 1;
    } else {
        res.non443_fail += 1;
    }
}

fn probe_raw_tcp_endpoints<F: Fn(DiagnosisCheck)>(
    res: &mut ProxyProbeResult,
    now: &str,
    samples: &[String],
    endpoints: &[ParsedNodeEndpoint],
    on_check: &F,
) {
    let mut targets: Vec<&ParsedNodeEndpoint> = Vec::new();
    for name in std::iter::once(now).chain(samples.iter().map(String::as_str)) {
        if targets.len() >= MAX_TCP_PROBES {
            break;
        }
        if let Some(ep) = endpoints.iter().find(|e| e.name == name)
            && !is_udp_protocol(&ep.node_type)
            && ep.port > 0
            && !targets
                .iter()
                .any(|t| t.server == ep.server && t.port == ep.port)
        {
            targets.push(ep);
        }
    }
    if targets.is_empty() {
        return;
    }
    let ok_count: usize = std::thread::scope(|s| {
        let handles: Vec<_> = targets
            .iter()
            .map(|ep| s.spawn(move || raw_tcp_reachable(&ep.server, ep.port)))
            .collect();
        handles
            .into_iter()
            .filter_map(|h| h.join().ok())
            .filter(|ok| *ok)
            .count()
    });
    res.raw_tcp_tested = targets.len();
    res.raw_tcp_ok = ok_count;
    push_check(
        &mut res.checks,
        on_check,
        DiagnosisCheck {
            id: "port_contrast".to_owned(),
            layer: "network".to_owned(),
            title_key: "Node TCP Reachability".to_owned(),
            status: if ok_count == 0 {
                CheckStatus::Fail
            } else if ok_count < targets.len() {
                CheckStatus::Warn
            } else {
                CheckStatus::Pass
            },
            latency_ms: None,
            detail: format!("{ok_count}/{} TCP ok", targets.len()),
        },
    );
}

fn raw_tcp_reachable(server: &str, port: u16) -> bool {
    let Ok(mut addrs) = (server, port).to_socket_addrs() else {
        return false;
    };
    let Some(addr) = addrs.next() else {
        return false;
    };
    if matches!(addr.ip(), IpAddr::V4(v4) if v4.is_loopback() || v4.is_unspecified())
        || matches!(addr.ip(), IpAddr::V6(v6) if v6.is_loopback() || v6.is_unspecified())
    {
        return false;
    }
    TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok()
}

fn is_info_banner_node(name: &str) -> bool {
    let lc = name.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "剩余流量",
        "套餐到期",
        "到期时间",
        "过期时间",
        "距离",
        "重置",
        "官网",
        "网址",
        "公告",
        "失联",
        "expire",
        "traffic",
        "website",
    ];
    PATTERNS.iter().any(|p| name.contains(p) || lc.contains(p))
}

fn pick_diverse_samples(
    all: &[String],
    now: &str,
    endpoints: &[ParsedNodeEndpoint],
    snap: &ProxiesSnapshot,
) -> Vec<String> {
    let candidates: Vec<&String> = all
        .iter()
        .filter(|m| {
            let s = m.as_str();
            if s == now
                || matches!(s, "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS")
                || is_info_banner_node(s)
            {
                return false;
            }
            !snap.nodes.get(s).is_some_and(|n| {
                matches!(
                    n.node_type.as_str(),
                    "Selector" | "URLTest" | "Fallback" | "LoadBalance" | "Relay" | "Compatible"
                )
            })
        })
        .collect();
    if candidates.len() <= MAX_SAMPLE_NODES {
        return candidates.into_iter().cloned().collect();
    }
    let mut picked: Vec<String> = Vec::with_capacity(MAX_SAMPLE_NODES);
    let mut try_add = |pred: &dyn Fn(&ParsedNodeEndpoint) -> bool| {
        if picked.len() >= MAX_SAMPLE_NODES {
            return;
        }
        if let Some(c) = candidates.iter().find(|name| {
            !picked.contains(name)
                && endpoints
                    .iter()
                    .find(|e| e.name == name.as_str())
                    .is_some_and(pred)
        }) {
            picked.push((*c).clone());
        }
    };
    try_add(&|e| e.port == 443 && !is_udp_protocol(&e.node_type));
    try_add(&|e| e.port != 443 && !is_udp_protocol(&e.node_type));
    try_add(&|e| is_udp_protocol(&e.node_type));

    let step = (candidates.len() / MAX_SAMPLE_NODES).max(1);
    for (idx, c) in candidates.iter().enumerate() {
        if picked.len() >= MAX_SAMPLE_NODES {
            break;
        }
        if idx.is_multiple_of(step) && !picked.contains(c) {
            picked.push((*c).clone());
        }
    }
    for c in candidates {
        if picked.len() >= MAX_SAMPLE_NODES {
            break;
        }
        if !picked.contains(c) {
            picked.push(c.clone());
        }
    }
    picked
}

fn synthesize_verdict(s: &ProbeSignals, checks: Vec<DiagnosisCheck>) -> DiagnosisReport {
    if let Some(r) = verdict_local_or_subscription_meta(s, &checks) {
        return r;
    }
    if let Some(r) = verdict_direct_network(s, &checks) {
        return r;
    }
    if let Some(r) = verdict_routing_mode(s, &checks) {
        return r;
    }
    if let Some(r) = verdict_node_failures(s, &checks) {
        return r;
    }
    verdict_latency_or_healthy(s, checks)
}

fn verdict_local_or_subscription_meta(
    s: &ProbeSignals,
    checks: &[DiagnosisCheck],
) -> Option<DiagnosisReport> {
    if !s.core_running {
        let mut repairs = Vec::new();
        if s.stale_loopback_proxy {
            repairs.push(RepairAction::RepairSystemProxy);
        }
        repairs.push(RepairAction::StartCore);
        let summary = if s.stale_loopback_proxy {
            "Kernel is stopped while system proxy still points to a dead local port"
        } else {
            "ClashCraft kernel is not running"
        };
        return Some(make_report(
            (DiagnosisCategory::LocalConfig, DiagnosisConfidence::High),
            (summary, String::new()),
            checks.to_vec(),
            &["Start the kernel or repair the system proxy to restore connectivity"],
            &["The background kernel exited unexpectedly or another app stopped it"],
            repairs,
        ));
    }
    if s.stale_loopback_proxy {
        return Some(make_report(
            (DiagnosisCategory::LocalConfig, DiagnosisConfidence::High),
            ("System proxy points to an unreachable local port", String::new()),
            checks.to_vec(),
            &["Repair system proxy to clear stale loopback settings"],
            &["Another proxy app exited without restoring Windows proxy settings"],
            vec![RepairAction::RepairSystemProxy],
        ));
    }
    if let Some(skew) = s.clock_skew_secs
        && skew.abs() > CLOCK_SKEW_WARN_SECS
        && s.current_failed
    {
        return Some(make_report(
            (DiagnosisCategory::LocalConfig, DiagnosisConfidence::High),
            ("System clock is out of sync", format!("{skew:+} s")),
            checks.to_vec(),
            &["Enable automatic time sync in Windows Settings"],
            &["TLS and VMess protocols reject connections when clock drift exceeds 60 seconds"],
            Vec::new(),
        ));
    }
    if s.profile_missing || s.profile_expired || s.profile_quota_exhausted || s.profile_empty_nodes {
        let summary = if s.profile_expired {
            "Active subscription has expired"
        } else if s.profile_quota_exhausted {
            "Active subscription traffic quota is exhausted"
        } else if s.profile_missing {
            "No active subscription selected"
        } else {
            "Active subscription contains no proxy nodes"
        };
        let mut repairs = Vec::new();
        if s.profile_is_remote
            && let Some(ref id) = s.profile_id
        {
            repairs.push(RepairAction::UpdateActiveSubscription {
                profile_id: id.clone(),
            });
        }
        return Some(make_report(
            (DiagnosisCategory::SubscriptionService, DiagnosisConfidence::High),
            (summary, String::new()),
            checks.to_vec(),
            &["Update the subscription or check your plan status with the provider"],
            &["The subscription metadata may be outdated if you recently renewed"],
            repairs,
        ));
    }
    None
}

fn verdict_direct_network(
    s: &ProbeSignals,
    checks: &[DiagnosisCheck],
) -> Option<DiagnosisReport> {
    if let Some(ref host) = s.captive_portal_host {
        return Some(make_report(
            (DiagnosisCategory::LocalNetwork, DiagnosisConfidence::High),
            ("Current network requires web login (captive portal)", host.clone()),
            checks.to_vec(),
            &["Temporarily turn off the proxy and finish logging in via browser"],
            &["Hotel, cafe, or guest Wi-Fi is redirecting traffic before authentication"],
            vec![RepairAction::DisableProxyTemporarily],
        ));
    }
    if s.dns_failed || s.dns_hijacked {
        let summary = if s.dns_hijacked {
            "DNS resolution appears hijacked or redirected"
        } else {
            "DNS resolution failed on the current network"
        };
        return Some(make_report(
            (DiagnosisCategory::LocalNetwork, DiagnosisConfidence::High),
            (summary, String::new()),
            checks.to_vec(),
            &["Check Wi-Fi/Ethernet DNS settings or switch to a public DNS like 223.5.5.5"],
            &[
                "The local router or corporate DNS server is unreachable",
                "Local network policy is filtering or intercepting DNS queries",
            ],
            Vec::new(),
        ));
    }
    if s.direct_offline && s.current_delay_ms.is_none() && s.sampled_ok == 0 {
        let (summary, detail, hypotheses): (&str, String, &[&str]) =
            if let Some(ref corp) = s.corporate_proxy_detected {
                (
                    "Direct internet is blocked; an external proxy is configured",
                    corp.clone(),
                    &[
                        "Your company network requires outbound traffic to pass through a corporate proxy",
                        "ClashCraft cannot reach proxy nodes without chaining through that upstream proxy",
                    ],
                )
            } else {
                (
                    "No direct internet connection on the current network",
                    String::new(),
                    &[
                        "Local Wi-Fi, Ethernet, or router upstream link is disconnected",
                        "Current firewall blocks direct outbound HTTPS (port 443)",
                    ],
                )
            };
        return Some(make_report(
            (DiagnosisCategory::LocalNetwork, DiagnosisConfidence::High),
            (summary, detail),
            checks.to_vec(),
            &["Check your router/Wi-Fi connection or try switching to a mobile hotspot"],
            hypotheses,
            Vec::new(),
        ));
    }
    None
}

fn verdict_routing_mode(
    s: &ProbeSignals,
    checks: &[DiagnosisCheck],
) -> Option<DiagnosisReport> {
    if s.current_is_reject {
        return Some(make_report(
            (DiagnosisCategory::LocalConfig, DiagnosisConfidence::High),
            ("Current node is set to REJECT", String::new()),
            checks.to_vec(),
            &["Switch to an available proxy node or DIRECT"],
            &[],
            Vec::new(),
        ));
    }
    if s.mode == ProxyMode::Direct {
        return Some(make_report(
            (DiagnosisCategory::LocalConfig, DiagnosisConfidence::Medium),
            ("Routing mode is set to Direct (traffic bypasses proxy)", String::new()),
            checks.to_vec(),
            &["Switch routing mode back to Rule or Global"],
            &[],
            vec![RepairAction::SwitchModeRule],
        ));
    }
    if !s.sys_proxy_active && !s.tun_active {
        return Some(make_report(
            (DiagnosisCategory::LocalConfig, DiagnosisConfidence::Medium),
            ("Neither System Proxy nor TUN mode is enabled", String::new()),
            checks.to_vec(),
            &["Enable System Proxy or TUN mode on the Overview page"],
            &["Apps will bypass ClashCraft unless configured with a manual proxy"],
            Vec::new(),
        ));
    }
    None
}

fn verdict_node_failures(
    s: &ProbeSignals,
    checks: &[DiagnosisCheck],
) -> Option<DiagnosisReport> {
    if !s.current_failed {
        return None;
    }
    if s.sampled_ok > 0 {
        let mut repairs = Vec::new();
        let mut detail = String::new();
        if let (Some(group), Some((node, ms))) = (&s.group_name, &s.best_alt) {
            detail = format!("{node} · {ms} ms");
            repairs.push(RepairAction::SwitchFastestNode {
                group: group.clone(),
                node: node.clone(),
                delay_ms: *ms,
            });
        }
        if s.udp_fail > 0 && s.udp_ok == 0 && s.tcp_proto_ok > 0 {
            return Some(make_report(
                (DiagnosisCategory::LocalNetwork, DiagnosisConfidence::Medium),
                ("UDP proxy nodes failed while TCP nodes work", detail),
                checks.to_vec(),
                &["Switch to a working TCP node"],
                &["Current network likely blocks or throttles UDP traffic (Hysteria2/TUIC)"],
                repairs,
            ));
        }
        if s.non443_fail > 0 && s.non443_ok == 0 && s.port443_ok > 0 {
            return Some(make_report(
                (DiagnosisCategory::LocalNetwork, DiagnosisConfidence::Medium),
                ("Non-443 ports timed out while port 443 nodes work", detail),
                checks.to_vec(),
                &["Switch to a node running on port 443"],
                &["Corporate or campus firewall likely restricts outbound ports to 80/443"],
                repairs,
            ));
        }
        return Some(make_report(
            (DiagnosisCategory::SubscriptionService, DiagnosisConfidence::High),
            ("Current node timed out while other nodes are healthy", detail),
            checks.to_vec(),
            &["Switch to the fastest available node"],
            &["The selected node may be temporarily offline, overloaded, or rate-limited"],
            repairs,
        ));
    }

    if s.tls_mitm {
        return Some(make_report(
            (DiagnosisCategory::LocalNetwork, DiagnosisConfidence::Medium),
            ("Direct HTTPS failed TLS verification (possible SSL inspection)", String::new()),
            checks.to_vec(),
            &["Test on a mobile hotspot to confirm whether the current network intercepts TLS"],
            &[
                "Corporate firewall may be performing HTTPS/SSL inspection",
                "Local system time or root certificates may be outdated",
            ],
            Vec::new(),
        ));
    }
    let mut repairs = Vec::new();
    if s.profile_is_remote
        && let Some(ref id) = s.profile_id
    {
        repairs.push(RepairAction::UpdateActiveSubscription {
            profile_id: id.clone(),
        });
    }
    if s.raw_tcp_tested > 0 && s.raw_tcp_ok > 0 {
        return Some(make_report(
            (DiagnosisCategory::SubscriptionService, DiagnosisConfidence::Medium),
            (
                "Node ports are reachable but proxy handshake timed out",
                format!("{}/{} TCP ok", s.raw_tcp_ok, s.raw_tcp_tested),
            ),
            checks.to_vec(),
            &[
                "Update the subscription to fetch the latest node credentials",
                "If still failing, test on a mobile hotspot",
            ],
            &[
                "Node password, UUID, or port changed on the provider side",
                "Provider upstream gateway is temporarily down",
                "Current network DPI drops traffic after initial TCP handshake",
            ],
            repairs,
        ));
    }
    Some(make_report(
        (DiagnosisCategory::Inconclusive, DiagnosisConfidence::Medium),
        ("Direct internet works, but all tested nodes timed out", String::new()),
        checks.to_vec(),
        &[
            "Switch to a mobile hotspot and re-run: if it works, the current network is blocking proxy traffic",
            "Try updating the subscription",
        ],
        &[
            "Current network firewall blocks proxy ports or overseas IPs",
            "Subscription service is experiencing an outage or account restriction",
        ],
        repairs,
    ))
}

fn verdict_latency_or_healthy(
    s: &ProbeSignals,
    checks: Vec<DiagnosisCheck>,
) -> DiagnosisReport {
    let direct_ms = s.direct_latency_ms.unwrap_or(0);
    if direct_ms > HIGH_DIRECT_LATENCY_MS {
        return make_report(
            (DiagnosisCategory::LocalNetwork, DiagnosisConfidence::Medium),
            ("Direct internet baseline latency is high", format!("Direct {direct_ms} ms")),
            checks,
            &["Check Wi-Fi signal strength or pause heavy downloads on the local network"],
            &[
                "Local Wi-Fi interference or congested router/LAN",
                "ISP or corporate bandwidth throttling",
            ],
            Vec::new(),
        );
    }
    if let Some(cur_ms) = s.current_delay_ms
        && cur_ms > ELEVATED_LATENCY_MS
    {
        let mut repairs = Vec::new();
        let mut detail = format!("{cur_ms} ms");
        if let (Some(group), Some((node, best_ms))) = (&s.group_name, &s.best_alt)
            && best_ms.saturating_add(120) < cur_ms
        {
            detail = format!("{cur_ms} ms -> {best_ms} ms");
            repairs.push(RepairAction::SwitchFastestNode {
                group: group.clone(),
                node: node.clone(),
                delay_ms: *best_ms,
            });
            return make_report(
                (DiagnosisCategory::HighLatency, DiagnosisConfidence::High),
                ("Current node is slow; a faster node is available", detail),
                checks,
                &["Switch to the faster node"],
                &["The selected node is congested or taking a longer route"],
                repairs,
            );
        }
        let summary = if cur_ms > HIGH_LATENCY_MS {
            "Proxy latency is very high"
        } else {
            "Proxy latency is slightly elevated"
        };
        return make_report(
            (DiagnosisCategory::HighLatency, DiagnosisConfidence::Medium),
            (summary, detail),
            checks,
            &["Try a geographically closer region (e.g. HK/JP/SG)"],
            &[
                "Peak-hour congestion on international transit links",
                "Selected node region is physically distant",
            ],
            repairs,
        );
    }

    let detail = match (s.direct_latency_ms, s.current_delay_ms) {
        (Some(d), Some(n)) => format!("Direct {d} ms · Node {n} ms"),
        (_, Some(n)) => format!("Node {n} ms"),
        (Some(d), _) => format!("Direct {d} ms"),
        _ => String::new(),
    };
    let mut report = make_report(
        (DiagnosisCategory::Healthy, DiagnosisConfidence::High),
        ("Network and active proxy node look healthy", detail),
        checks,
        &[],
        &[],
        Vec::new(),
    );
    if let Some(ref env_p) = s.env_proxy_detected {
        report
            .hypotheses
            .push(format!("HTTP_PROXY is set in environment: {env_p}"));
    }
    report
}

fn make_report(
    class: (DiagnosisCategory, DiagnosisConfidence),
    summary: (&str, String),
    checks: Vec<DiagnosisCheck>,
    suggestions: &[&str],
    hypotheses: &[&str],
    repairs: Vec<RepairAction>,
) -> DiagnosisReport {
    DiagnosisReport {
        category: class.0,
        confidence: class.1,
        summary_key: summary.0.to_owned(),
        summary_detail: summary.1,
        checks,
        suggestions: suggestions.iter().map(|s| (*s).to_owned()).collect(),
        hypotheses: hypotheses.iter().map(|s| (*s).to_owned()).collect(),
        repairs,
        elapsed_ms: 0,
    }
}

fn is_udp_protocol(node_type: &str) -> bool {
    matches!(
        node_type.trim().to_ascii_lowercase().as_str(),
        "hysteria" | "hysteria2" | "hy2" | "tuic" | "wireguard"
    )
}

fn extract_loopback_port(server: &str) -> Option<u16> {
    for part in server.split(';') {
        let val = part.split_once('=').map_or(part, |(_, v)| v).trim();
        let val = val
            .strip_prefix("http://")
            .or_else(|| val.strip_prefix("https://"))
            .unwrap_or(val)
            .trim_end_matches('/');
        if let Some(p) = val
            .strip_prefix("127.0.0.1:")
            .or_else(|| val.strip_prefix("localhost:"))
            && let Ok(num) = p.parse::<u16>()
        {
            return Some(num);
        }
    }
    None
}

fn extract_host_from_url(raw: &str) -> Option<&str> {
    let after = raw
        .find("://")
        .and_then(|i| raw.get(i + 3..))
        .unwrap_or(raw);
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    let auth = after.get(..end)?;
    let host = auth.split(':').next()?;
    (!host.is_empty()).then_some(host)
}

fn truncate_label(s: &str, max_chars: usize) -> String {
    let mut out: String = s.chars().take(max_chars).collect();
    if s.chars().count() > max_chars {
        out.push('…');
    }
    out
}

/// Lightweight best-effort parser extracting `(name, server, port, type)` from Clash `proxies:` YAML.
fn parse_yaml_node_endpoints(path: &Path) -> Vec<ParsedNodeEndpoint> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut in_proxies = false;
    let mut cur = ParsedNodeEndpoint {
        name: String::new(),
        server: String::new(),
        port: 0,
        node_type: String::new(),
    };
    let flush = |out: &mut Vec<ParsedNodeEndpoint>, cur: &mut ParsedNodeEndpoint| {
        if !cur.name.is_empty() && !cur.server.is_empty() && cur.port > 0 {
            out.push(cur.clone());
        }
        cur.name.clear();
        cur.server.clear();
        cur.port = 0;
        cur.node_type.clear();
    };

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            if trimmed == "proxies:" {
                in_proxies = true;
                continue;
            }
            if in_proxies && trimmed.ends_with(':') {
                flush(&mut out, &mut cur);
                break;
            }
            continue;
        }
        if !in_proxies {
            continue;
        }
        if let Some(inline) = trimmed.strip_prefix("- {").and_then(|s| s.strip_suffix('}')) {
            flush(&mut out, &mut cur);
            if let Some(ep) = parse_inline_yaml_map(inline) {
                out.push(ep);
            }
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- ") {
            flush(&mut out, &mut cur);
            apply_yaml_kv(&mut cur, rest);
        } else {
            apply_yaml_kv(&mut cur, trimmed);
        }
    }
    flush(&mut out, &mut cur);
    out
}

fn parse_inline_yaml_map(body: &str) -> Option<ParsedNodeEndpoint> {
    let mut ep = ParsedNodeEndpoint {
        name: String::new(),
        server: String::new(),
        port: 0,
        node_type: String::new(),
    };
    for part in body.split(',') {
        apply_yaml_kv(&mut ep, part.trim());
    }
    (!ep.name.is_empty() && !ep.server.is_empty() && ep.port > 0).then_some(ep)
}

fn apply_yaml_kv(ep: &mut ParsedNodeEndpoint, kv: &str) {
    let Some((k, v)) = kv.split_once(':') else {
        return;
    };
    let val = v.trim().trim_matches('"').trim_matches('\'').trim();
    match k.trim() {
        "name" if ep.name.is_empty() => ep.name = val.to_owned(),
        "server" if ep.server.is_empty() => ep.server = val.to_owned(),
        "port" if ep.port == 0 => {
            if let Ok(p) = val.parse::<u16>() {
                ep.port = p;
            }
        }
        "type" if ep.node_type.is_empty() => ep.node_type = val.to_owned(),
        _ => {}
    }
}

/// Parses an RFC 7231 IMF-fixdate header (`Thu, 17 Dec 2026 08:55:00 GMT`) into Unix seconds.
pub(crate) fn parse_http_date_unix(raw: &str) -> Option<i64> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() < 5 {
        return None;
    }
    let day: i64 = parts.get(1)?.parse().ok()?;
    let month: i64 = match *parts.get(2)? {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts.get(3)?.parse().ok()?;
    let hms: Vec<&str> = parts.get(4)?.split(':').collect();
    let hour: i64 = hms.first()?.parse().ok()?;
    let min: i64 = hms.get(1)?.parse().ok()?;
    let sec: i64 = hms.get(2)?.parse().ok()?;
    let days = days_from_civil(year, month, day)?;
    Some(days * 86_400 + hour * 3_600 + min * 60 + sec)
}

fn days_from_civil(y: i64, m: i64, d: i64) -> Option<i64> {
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || y < 1970 {
        return None;
    }
    let y = y - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = m + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_healthy() -> ProbeSignals {
        ProbeSignals {
            core_running: true,
            mixed_port_open: true,
            sys_proxy_active: true,
            mode: ProxyMode::Rule,
            direct_latency_ms: Some(25),
            current_node: Some("HK-01".to_owned()),
            current_delay_ms: Some(48),
            group_name: Some("PROXY".to_owned()),
            sampled_total: 4,
            sampled_ok: 4,
            ..ProbeSignals::default()
        }
    }

    #[test]
    fn http_date_and_verdict_synthesizer_cover_core_scenarios() {
        assert_eq!(
            parse_http_date_unix("Thu, 01 Jan 1970 00:00:10 GMT"),
            Some(10)
        );
        assert_eq!(
            parse_http_date_unix("Thu, 17 Dec 2026 08:55:00 GMT"),
            Some(1_797_497_700)
        );

        let ok = synthesize_verdict(&base_healthy(), Vec::new());
        assert_eq!(ok.category, DiagnosisCategory::Healthy);

        let mut portal = base_healthy();
        portal.captive_portal_host = Some("login.corp.local".to_owned());
        let r = synthesize_verdict(&portal, Vec::new());
        assert_eq!(r.category, DiagnosisCategory::LocalNetwork);
        assert!(r.repairs.contains(&RepairAction::DisableProxyTemporarily));

        let mut single_dead = base_healthy();
        single_dead.current_failed = true;
        single_dead.current_delay_ms = None;
        single_dead.sampled_ok = 2;
        single_dead.best_alt = Some(("JP-01".to_owned(), 55));
        let r = synthesize_verdict(&single_dead, Vec::new());
        assert_eq!(r.category, DiagnosisCategory::SubscriptionService);
        assert!(matches!(
            r.repairs.first(),
            Some(RepairAction::SwitchFastestNode { node, .. }) if node == "JP-01"
        ));

        let mut all_dead = base_healthy();
        all_dead.current_failed = true;
        all_dead.current_delay_ms = None;
        all_dead.sampled_ok = 0;
        let r = synthesize_verdict(&all_dead, Vec::new());
        assert_eq!(r.category, DiagnosisCategory::Inconclusive);
        assert!(!r.hypotheses.is_empty());

        let mut slow = base_healthy();
        slow.current_delay_ms = Some(480);
        slow.best_alt = Some(("SG-01".to_owned(), 62));
        let r = synthesize_verdict(&slow, Vec::new());
        assert_eq!(r.category, DiagnosisCategory::HighLatency);
        assert!(matches!(
            r.repairs.first(),
            Some(RepairAction::SwitchFastestNode { node, .. }) if node == "SG-01"
        ));
    }
}
