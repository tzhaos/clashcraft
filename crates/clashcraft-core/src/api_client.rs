//! Loopback-only REST controller client for `mihomo` (Clash Meta) using `ureq`.
//!
//! Explicitly sets `.proxy(None)` on the `ureq::Agent` so requests to `127.0.0.1` never loop
//! back through the Windows system proxy even when FileCraft's Clash proxy is enabled.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::model::{
    ActiveConnection, ConnectionsSnapshot, ProxiesSnapshot, ProxyGroup, ProxyGroupType, ProxyMode,
    ProxyNode, RuleItem,
};

/// Percent-encodes a single URL path segment (RFC 3986 unreserved characters preserved).
#[must_use]
pub fn percent_encode_path_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Percent-encodes a URL query parameter value.
#[must_use]
pub fn percent_encode_query_value(input: &str) -> String {
    percent_encode_path_segment(input)
}

fn is_loopback_base_url(base_url: &str) -> bool {
    let rest = base_url
        .strip_prefix("http://")
        .or_else(|| base_url.strip_prefix("https://"))
        .unwrap_or("");
    let host_port = rest.split('/').next().unwrap_or("");
    let host = if let Some(stripped) = host_port.strip_prefix('[') {
        stripped.split(']').next().unwrap_or("")
    } else {
        host_port.split(':').next().unwrap_or("")
    };
    host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost") || host == "::1"
}

/// Verified live configuration summary fetched from `GET /configs`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoreConfigsSummary {
    pub mode: ProxyMode,
    pub mixed_port: u16,
    pub allow_lan: bool,
    pub tun_enabled: bool,
}

/// HTTP REST client for a running local `mihomo` controller (`http://127.0.0.1:<port>`).
#[derive(Clone, Debug)]
pub struct ClashApiClient {
    base_url: String,
    secret: String,
    agent: ureq::Agent,
}

impl ClashApiClient {
    /// Creates a loopback-only REST client with `.proxy(None)` anti-loop protection.
    pub fn new(controller_addr: &str, secret: impl Into<String>) -> Result<Self, String> {
        let trimmed = controller_addr.trim().trim_end_matches('/');
        let base_url = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            trimmed.to_owned()
        } else {
            format!("http://{trimmed}")
        };
        if !is_loopback_base_url(&base_url) {
            return Err(format!(
                "Refused non-loopback Clash controller URL: {base_url}"
            ));
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(None)
            .https_only(false)
            .timeout_global(Some(Duration::from_secs(10)))
            .build()
            .into();
        Ok(Self {
            base_url,
            secret: secret.into(),
            agent,
        })
    }

    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    #[must_use]
    pub fn secret(&self) -> &str {
        &self.secret
    }

    fn auth_header(&self) -> Option<String> {
        (!self.secret.is_empty()).then(|| format!("Bearer {}", self.secret))
    }

    fn get_json(&self, path_and_query: &str, timeout_ms: Option<u32>) -> Result<Value, String> {
        let url = format!("{}{path_and_query}", self.base_url);
        let mut req = self.agent.get(&url);
        if let Some(auth) = self.auth_header() {
            req = req.header("Authorization", &auth);
        }
        if let Some(ms) = timeout_ms {
            let budget = Duration::from_millis(u64::from(ms).saturating_add(2_500));
            req = req.config().timeout_global(Some(budget)).build();
        }
        let resp = req.call().map_err(|e| format!("GET {path_and_query}: {e}"))?;
        let text = resp
            .into_body()
            .read_to_string()
            .map_err(|e| format!("Read {path_and_query}: {e}"))?;
        serde_json::from_str(&text).map_err(|e| format!("Parse {path_and_query}: {e}"))
    }

    fn send_json_no_body(
        &self,
        method: &str,
        path_and_query: &str,
        payload: &Value,
    ) -> Result<(), String> {
        let url = format!("{}{path_and_query}", self.base_url);
        let body = serde_json::to_string(payload).map_err(|e| format!("Serialize JSON: {e}"))?;
        let res = match method {
            "PATCH" => {
                let mut req = self
                    .agent
                    .patch(&url)
                    .header("Content-Type", "application/json");
                if let Some(auth) = self.auth_header() {
                    req = req.header("Authorization", &auth);
                }
                req.send(&body)
            }
            "PUT" => {
                let mut req = self
                    .agent
                    .put(&url)
                    .header("Content-Type", "application/json");
                if let Some(auth) = self.auth_header() {
                    req = req.header("Authorization", &auth);
                }
                req.send(&body)
            }
            _ => return Err(format!("Unsupported HTTP method: {method}")),
        };
        res.map(|_| ())
            .map_err(|e| format!("{method} {path_and_query}: {e}"))
    }

    fn delete_req(&self, path_and_query: &str) -> Result<(), String> {
        let url = format!("{}{path_and_query}", self.base_url);
        let mut req = self.agent.delete(&url);
        if let Some(auth) = self.auth_header() {
            req = req.header("Authorization", &auth);
        }
        req.call()
            .map(|_| ())
            .map_err(|e| format!("DELETE {path_and_query}: {e}"))
    }

    /// Fetches the running `mihomo` kernel version (`GET /version`).
    pub fn get_version(&self) -> Result<String, String> {
        let val = self.get_json("/version", None)?;
        let ver = val
            .get("version")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned();
        Ok(ver)
    }

    /// Fetches live runtime configuration summary (`GET /configs`).
    pub fn get_configs_summary(&self) -> Result<CoreConfigsSummary, String> {
        let val = self.get_json("/configs", None)?;
        let mode = val
            .get("mode")
            .and_then(Value::as_str)
            .map(ProxyMode::from_api_str)
            .unwrap_or(ProxyMode::Rule);
        let mixed_port = val
            .get("mixed-port")
            .and_then(Value::as_u64)
            .and_then(|n| u16::try_from(n).ok())
            .unwrap_or(0);
        let allow_lan = val
            .get("allow-lan")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let tun_enabled = val
            .get("tun")
            .and_then(|t| t.get("enable"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        Ok(CoreConfigsSummary {
            mode,
            mixed_port,
            allow_lan,
            tun_enabled,
        })
    }

    /// Switches routing mode live (`PATCH /configs` `{"mode":"rule"|"global"|"direct"}`).
    pub fn patch_mode(&self, mode: ProxyMode) -> Result<(), String> {
        self.patch_configs(&json!({ "mode": mode.as_api_str() }))
    }

    /// Toggles TUN virtual NIC mode live (`PATCH /configs` `{"tun":{...}}`).
    pub fn patch_tun(&self, enabled: bool, stack: &str) -> Result<(), String> {
        let stack_norm = if stack.trim().is_empty() {
            "mixed"
        } else {
            stack.trim()
        };
        self.patch_configs(&json!({
            "tun": {
                "enable": enabled,
                "stack": stack_norm,
                "auto-route": true,
                "auto-detect-interface": true,
                "dns-hijack": ["any:53"]
            }
        }))
    }

    /// Patches arbitrary runtime config fields (`PATCH /configs`).
    pub fn patch_configs(&self, body: &Value) -> Result<(), String> {
        self.send_json_no_body("PATCH", "/configs", body)
    }

    /// Hot-reloads a synthesized runtime YAML file (`PUT /configs?force=true`).
    pub fn reload_config(&self, runtime_path: &Path) -> Result<(), String> {
        let path_str = runtime_path.to_string_lossy().into_owned();
        self.send_json_no_body("PUT", "/configs?force=true", &json!({ "path": path_str }))
    }

    /// Fetches all proxy groups and individual nodes (`GET /proxies`).
    pub fn get_proxies(&self) -> Result<ProxiesSnapshot, String> {
        let root = self.get_json("/proxies", None)?;
        let Some(map) = root.get("proxies").and_then(Value::as_object) else {
            return Ok(ProxiesSnapshot::default());
        };
        Ok(parse_proxies_object(map))
    }

    /// Switches the active node inside a Selector group (`PUT /proxies/{group}`).
    pub fn select_proxy(&self, group: &str, node: &str) -> Result<(), String> {
        let path = format!("/proxies/{}", percent_encode_path_segment(group));
        self.send_json_no_body("PUT", &path, &json!({ "name": node }))
    }

    /// Measures single-node HTTP latency in milliseconds (`GET /proxies/{node}/delay`).
    pub fn test_node_delay(
        &self,
        node: &str,
        test_url: &str,
        timeout_ms: u32,
    ) -> Result<u32, String> {
        let valid_url = crate::model::validate_latency_test_url(test_url)?;
        let expected = crate::model::expected_status_for_delay_url(&valid_url);
        let path = format!(
            "/proxies/{}/delay?url={}&timeout={}&expected={}",
            percent_encode_path_segment(node),
            percent_encode_query_value(&valid_url),
            timeout_ms.max(500),
            percent_encode_query_value(expected),
        );
        let val = self.get_json(&path, Some(timeout_ms))?;
        val.get("delay")
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| "Missing delay field in response".to_owned())
    }

    /// Measures latencies across an entire proxy group (`GET /group/{group}/delay`).
    pub fn test_group_delay(
        &self,
        group: &str,
        test_url: &str,
        timeout_ms: u32,
    ) -> Result<HashMap<String, u32>, String> {
        let valid_url = crate::model::validate_latency_test_url(test_url)?;
        let expected = crate::model::expected_status_for_delay_url(&valid_url);
        let path = format!(
            "/group/{}/delay?url={}&timeout={}&expected={}",
            percent_encode_path_segment(group),
            percent_encode_query_value(&valid_url),
            timeout_ms.max(500),
            percent_encode_query_value(expected),
        );
        let val = self.get_json(&path, Some(timeout_ms.saturating_add(3000)))?;
        let mut delays = HashMap::new();
        if let Some(obj) = val.as_object() {
            for (k, v) in obj {
                if let Some(ms) = v.as_u64().and_then(|n| u32::try_from(n).ok()) {
                    delays.insert(k.clone(), ms);
                }
            }
        }
        Ok(delays)
    }

    /// Fetches all active routing rules (`GET /rules`).
    pub fn get_rules(&self) -> Result<Vec<RuleItem>, String> {
        let root = self.get_json("/rules", None)?;
        let mut out = Vec::new();
        if let Some(arr) = root.get("rules").and_then(Value::as_array) {
            for item in arr {
                out.push(RuleItem {
                    rule_type: item
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    payload: item
                        .get("payload")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    proxy: item
                        .get("proxy")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                });
            }
        }
        Ok(out)
    }

    /// Fetches the current active connections snapshot (`GET /connections`).
    pub fn get_connections(&self) -> Result<ConnectionsSnapshot, String> {
        let root = self.get_json("/connections", None)?;
        Ok(parse_connections_json(&root))
    }

    /// Closes a single active connection by ID (`DELETE /connections/{id}`).
    pub fn close_connection(&self, id: &str) -> Result<(), String> {
        let path = format!("/connections/{}", percent_encode_path_segment(id));
        self.delete_req(&path)
    }

    /// Closes all active connections (`DELETE /connections`).
    pub fn close_all_connections(&self) -> Result<(), String> {
        self.delete_req("/connections")
    }
}

fn last_history_delay(obj: &serde_json::Map<String, Value>) -> Option<u32> {
    let history = obj.get("history")?.as_array()?;
    let last = history.last()?;
    let delay = last.get("delay")?.as_u64()?;
    (delay > 0).then(|| u32::try_from(delay).ok()).flatten()
}

fn parse_proxies_object(map: &serde_json::Map<String, Value>) -> ProxiesSnapshot {
    let mut groups = Vec::new();
    let mut nodes = HashMap::new();

    // If `GLOBAL` exists and lists groups in user-configured order, preserve that order first.
    let global_order: Vec<String> = map
        .get("GLOBAL")
        .and_then(|g| g.get("all"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default();

    for (name, val) in map {
        let Some(obj) = val.as_object() else {
            continue;
        };
        let raw_type = obj.get("type").and_then(Value::as_str).unwrap_or_default();
        let udp = obj.get("udp").and_then(Value::as_bool).unwrap_or(false);
        let delay_ms = last_history_delay(obj);

        nodes.insert(
            name.clone(),
            ProxyNode {
                name: name.clone(),
                node_type: raw_type.to_owned(),
                udp,
                delay_ms,
            },
        );

        if let Some(all_arr) = obj.get("all").and_then(Value::as_array) {
            let all: Vec<String> = all_arr
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect();
            let now = obj
                .get("now")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let hidden = obj.get("hidden").and_then(Value::as_bool).unwrap_or(false);
            groups.push(ProxyGroup {
                name: name.clone(),
                group_type: ProxyGroupType::from_api_str(raw_type),
                now,
                all,
                hidden,
            });
        }
    }

    groups.sort_by(|a, b| {
        let rank_a = group_sort_rank(&a.name, &global_order);
        let rank_b = group_sort_rank(&b.name, &global_order);
        rank_a.cmp(&rank_b).then_with(|| a.name.cmp(&b.name))
    });

    ProxiesSnapshot { groups, nodes }
}

fn group_sort_rank(name: &str, global_order: &[String]) -> (u8, usize) {
    if name == "GLOBAL" {
        return (2, usize::MAX);
    }
    if let Some(pos) = global_order.iter().position(|n| n == name) {
        (0, pos)
    } else {
        (1, usize::MAX)
    }
}

/// Parses a `mihomo` `/connections` JSON payload (shared by REST `GET /connections` and WebSocket).
#[must_use]
pub fn parse_connections_json(root: &Value) -> ConnectionsSnapshot {
    let download_total = root
        .get("downloadTotal")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let upload_total = root
        .get("uploadTotal")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let mut connections = Vec::new();
    if let Some(arr) = root.get("connections").and_then(Value::as_array) {
        for item in arr {
            let meta = item.get("metadata");
            let process = meta
                .and_then(|m| m.get("process"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToOwned::to_owned)
                .or_else(|| {
                    meta.and_then(|m| m.get("processPath"))
                        .and_then(Value::as_str)
                        .and_then(|p| std::path::Path::new(p).file_name())
                        .and_then(|f| f.to_str())
                        .map(ToOwned::to_owned)
                })
                .unwrap_or_default();
            let host = meta
                .and_then(|m| m.get("host"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let destination_ip = meta
                .and_then(|m| m.get("destinationIP"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let destination_port = meta
                .and_then(|m| m.get("destinationPort"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let network = meta
                .and_then(|m| m.get("network"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let conn_type = meta
                .and_then(|m| m.get("type"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let chains = item
                .get("chains")
                .and_then(Value::as_array)
                .map(|c| {
                    c.iter()
                        .filter_map(Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            connections.push(ActiveConnection {
                id: item
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                process,
                host,
                destination_ip,
                destination_port,
                network,
                conn_type,
                rule: item
                    .get("rule")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                rule_payload: item
                    .get("rulePayload")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                chains,
                upload: item.get("upload").and_then(Value::as_u64).unwrap_or(0),
                download: item.get("download").and_then(Value::as_u64).unwrap_or(0),
                start: item
                    .get("start")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            });
        }
    }
    ConnectionsSnapshot {
        download_total,
        upload_total,
        connections,
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    use super::*;

    type MockServerHandle = (String, Arc<Mutex<Vec<String>>>, thread::JoinHandle<()>);

    fn spawn_mock_clash_server(
        expected_secret: &'static str,
        req_count: usize,
    ) -> Result<MockServerHandle, Box<dyn std::error::Error>> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?.to_string();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_bg = Arc::clone(&seen);

        let handle = thread::spawn(move || {
            for _ in 0..req_count {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let Ok(cloned) = stream.try_clone() else {
                    break;
                };
                let mut reader = BufReader::new(cloned);
                let mut req_line = String::new();
                if reader.read_line(&mut req_line).is_err() {
                    break;
                }
                let req_line_trim = req_line.trim().to_owned();
                let mut content_len = 0usize;
                let mut auth_ok = false;
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).is_err() || h == "\r\n" || h.is_empty() {
                        break;
                    }
                    let lower = h.to_ascii_lowercase();
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                    if lower.starts_with("authorization:")
                        && h.trim().ends_with(&format!("Bearer {expected_secret}"))
                    {
                        auth_ok = true;
                    }
                }
                if content_len > 0 {
                    let mut body = vec![0u8; content_len];
                    let _ = reader.read_exact(&mut body);
                }
                if let Ok(mut guard) = seen_bg.lock() {
                    guard.push(req_line_trim.clone());
                }

                let (status, body) = if !auth_ok {
                    ("401 Unauthorized", r#"{"message":"Unauthorized"}"#)
                } else if req_line_trim.starts_with("GET /version ") {
                    ("200 OK", r#"{"meta":true,"version":"v1.19.2"}"#)
                } else if req_line_trim.starts_with("GET /configs ") {
                    (
                        "200 OK",
                        r#"{"mode":"global","mixed-port":7897,"allow-lan":true,"tun":{"enable":true,"stack":"mixed"}}"#,
                    )
                } else if req_line_trim.starts_with("GET /proxies ") {
                    (
                        "200 OK",
                        r#"{"proxies":{"GLOBAL":{"type":"Selector","now":"PROXY","all":["PROXY","DIRECT"]},"PROXY":{"type":"Selector","now":"HK-01","all":["HK-01","DIRECT"]},"HK-01":{"type":"Shadowsocks","udp":true,"history":[{"delay":42}]},"DIRECT":{"type":"Direct","udp":true}}}"#,
                    )
                } else if req_line_trim.starts_with("PUT /proxies/PROXY ")
                    || req_line_trim.starts_with("PATCH /configs ")
                    || req_line_trim.starts_with("DELETE /connections/c1 ")
                {
                    ("204 No Content", "")
                } else if req_line_trim.starts_with("GET /proxies/HK-01/delay?") {
                    ("200 OK", r#"{"delay":38}"#)
                } else if req_line_trim.starts_with("GET /rules ") {
                    (
                        "200 OK",
                        r#"{"rules":[{"type":"DomainSuffix","payload":"google.com","proxy":"PROXY"}]}"#,
                    )
                } else {
                    ("404 Not Found", r#"{"message":"not found"}"#)
                };

                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = stream.flush();
            }
        });

        Ok((addr, seen, handle))
    }

    #[test]
    fn api_client_rejects_non_loopback_controller() {
        assert!(ClashApiClient::new("192.168.1.5:9090", "sec").is_err());
        assert!(ClashApiClient::new("http://example.com:9090", "sec").is_err());
        assert!(ClashApiClient::new("127.0.0.1:9090", "sec").is_ok());
    }

    #[test]
    fn api_client_roundtrips_version_proxies_select_mode_delay_rules_and_delete()
    -> Result<(), Box<dyn std::error::Error>> {
        let (addr, seen, handle) = spawn_mock_clash_server("test-secret-42", 7)?;
        let client = ClashApiClient::new(&addr, "test-secret-42")?;

        assert_eq!(client.get_version()?, "v1.19.2");

        let snap = client.get_proxies()?;
        assert_eq!(snap.groups.len(), 2);
        assert_eq!(snap.groups[0].name, "PROXY");
        assert_eq!(snap.groups[0].now, "HK-01");
        assert_eq!(snap.nodes.get("HK-01").and_then(|n| n.delay_ms), Some(42));

        client.select_proxy("PROXY", "HK-01")?;
        client.patch_mode(ProxyMode::Global)?;
        assert_eq!(
            client.test_node_delay("HK-01", "https://www.gstatic.com/generate_204", 3000)?,
            38
        );
        let rules = client.get_rules()?;
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].payload, "google.com");

        client.close_connection("c1")?;
        let _ = handle.join();
        assert_eq!(seen.lock().map(|g| g.len()).unwrap_or(0), 7);
        Ok(())
    }

    #[test]
    fn api_client_roundtrips_get_configs_summary_and_patch_tun()
    -> Result<(), Box<dyn std::error::Error>> {
        let (addr, seen, handle) = spawn_mock_clash_server("tun-secret", 2)?;
        let client = ClashApiClient::new(&addr, "tun-secret")?;

        client.patch_tun(true, "mixed")?;
        let cfg = client.get_configs_summary()?;
        assert_eq!(cfg.mode, ProxyMode::Global);
        assert_eq!(cfg.mixed_port, 7897);
        assert!(cfg.allow_lan);
        assert!(cfg.tun_enabled);

        let _ = handle.join();
        let reqs = seen.lock().map(|g| g.clone()).unwrap_or_default();
        assert_eq!(reqs.len(), 2);
        assert!(reqs[0].starts_with("PATCH /configs "));
        assert!(reqs[1].starts_with("GET /configs "));
        Ok(())
    }
}
