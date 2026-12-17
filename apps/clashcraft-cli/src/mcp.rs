//! Model Context Protocol (MCP) JSON-RPC 2.0 stdio server (`clashcraft-cli mcp`).
//!
//! Speaks newline-delimited JSON-RPC 2.0 over stdin/stdout (never writing logs to stdout) so any
//! MCP-compatible AI client (Claude Desktop, Cursor, Antigravity, Codex, etc.) can inspect and
//! safely control ClashCraft.

use std::io::{self, BufRead, Write};

use serde_json::{Value, json};

use crate::ops;

const PROTOCOL_VERSION: &str = "2024-11-05";

pub fn run_stdio_server() -> Result<(), String> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());

    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|e| format!("stdin read error: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                let resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {err}") }
                });
                write_json_line(&mut out, &resp)?;
                continue;
            }
        };
        if let Some(resp) = handle_request(&req) {
            write_json_line(&mut out, &resp)?;
        }
    }
    Ok(())
}

fn write_json_line(out: &mut impl Write, val: &Value) -> Result<(), String> {
    let s = serde_json::to_string(val).map_err(|e| e.to_string())?;
    writeln!(out, "{s}").map_err(|e| e.to_string())?;
    out.flush().map_err(|e| e.to_string())
}

fn handle_request(req: &Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(Value::Null);

    // JSON-RPC notifications (no `id`) receive no response.
    let id = id?;
    if method.starts_with("notifications/") {
        return None;
    }

    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": { "tools": {} },
            "serverInfo": {
                "name": "clashcraft",
                "version": env!("CARGO_PKG_VERSION")
            }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => Ok(dispatch_tool_call(&params)),
        _ => Err((-32601, format!("Method not found: {method}"))),
    };

    Some(match result {
        Ok(res) => json!({ "jsonrpc": "2.0", "id": id, "result": res }),
        Err((code, msg)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": msg }
        }),
    })
}

fn dispatch_tool_call(params: &Value) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

    let outcome = match name {
        "get_status" => ops::get_status(),
        "set_mode" => {
            let mode = str_arg(&args, "mode");
            ops::set_mode(&mode)
        }
        "set_system_proxy" => {
            let enabled = args.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            ops::set_system_proxy(enabled)
        }
        "set_tun" => {
            let enabled = args.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            ops::set_tun(enabled)
        }
        "list_groups" => ops::list_groups(),
        "list_nodes" => {
            let group = args.get("group").and_then(Value::as_str);
            ops::list_nodes(group)
        }
        "select_node" => {
            let group = str_arg(&args, "group");
            let node = str_arg(&args, "node");
            ops::select_node(&group, &node)
        }
        "test_latency" => {
            let target = str_arg(&args, "target");
            ops::test_latency(&target)
        }
        "list_profiles" => ops::list_profiles(),
        "update_profiles" => {
            let id = args.get("id").and_then(Value::as_str);
            ops::update_profiles(id)
        }
        "add_rule" => {
            let rule_type = str_arg(&args, "rule_type");
            let payload = str_arg(&args, "payload");
            let policy = str_arg(&args, "policy");
            ops::add_rule(&rule_type, &payload, &policy)
        }
        "list_connections" => ops::list_connections(),
        "probe_exit_ip" => ops::probe_exit_ip_json(),
        "diagnose_network" => ops::diagnose_network(),
        "repair_proxy" => ops::repair_proxy(),
        _ => Err(format!("Unknown tool: {name}")),
    };

    match outcome {
        Ok(val) => json!({
            "content": [{ "type": "text", "text": serde_json::to_string_pretty(&val).unwrap_or_default() }],
            "isError": false
        }),
        Err(err) => json!({
            "content": [{ "type": "text", "text": err }],
            "isError": true
        }),
    }
}

fn str_arg(args: &Value, key: &str) -> String {
    args.get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "get_status",
            "description": "Get ClashCraft runtime status: kernel running state, version, routing mode, system proxy, TUN, mixed port, active profile, current node and latency.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "set_mode",
            "description": "Switch ClashCraft routing mode.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["rule", "global", "direct"] }
                },
                "required": ["mode"]
            }
        },
        {
            "name": "set_system_proxy",
            "description": "Enable or safely disable the Windows WinINet system proxy pointing to ClashCraft's local mixed port.",
            "inputSchema": {
                "type": "object",
                "properties": { "enabled": { "type": "boolean" } },
                "required": ["enabled"]
            }
        },
        {
            "name": "set_tun",
            "description": "Enable or disable ClashCraft TUN virtual network interface mode (requires elevation or installed TUN service).",
            "inputSchema": {
                "type": "object",
                "properties": { "enabled": { "type": "boolean" } },
                "required": ["enabled"]
            }
        },
        {
            "name": "list_groups",
            "description": "List visible proxy policy groups and each group's currently selected node and latency.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "list_nodes",
            "description": "List proxy nodes in a policy group (defaults to the primary selectable group) with protocol and latency.",
            "inputSchema": {
                "type": "object",
                "properties": { "group": { "type": "string" } }
            }
        },
        {
            "name": "select_node",
            "description": "Select an active proxy node inside a Selector policy group.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "group": { "type": "string" },
                    "node": { "type": "string" }
                },
                "required": ["group", "node"]
            }
        },
        {
            "name": "test_latency",
            "description": "Run a latency delay test for a policy group name or a single proxy node name.",
            "inputSchema": {
                "type": "object",
                "properties": { "target": { "type": "string" } },
                "required": ["target"]
            }
        },
        {
            "name": "list_profiles",
            "description": "List all stored remote subscriptions and local YAML profiles with node counts and quota usage.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "update_profiles",
            "description": "Refresh one remote subscription by ID, or all remote subscriptions when omitted.",
            "inputSchema": {
                "type": "object",
                "properties": { "id": { "type": "string" } }
            }
        },
        {
            "name": "add_rule",
            "description": "Prepend a high-priority custom routing rule (e.g. DOMAIN-SUFFIX, PROCESS-NAME, IP-CIDR, GEOSITE) and hot-reload the running kernel.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "rule_type": { "type": "string", "enum": ["DOMAIN-SUFFIX", "DOMAIN", "DOMAIN-KEYWORD", "PROCESS-NAME", "IP-CIDR", "GEOSITE", "GEOIP"] },
                    "payload": { "type": "string" },
                    "policy": { "type": "string" }
                },
                "required": ["rule_type", "payload", "policy"]
            }
        },
        {
            "name": "list_connections",
            "description": "List active proxied/direct connections with process name, destination, matched rule, node chain, and traffic totals.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "probe_exit_ip",
            "description": "Probe the real outbound IP address, city/country, ISP, and RTT routed through ClashCraft's mixed port.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "diagnose_network",
            "description": "Run an on-demand layered network diagnosis across local settings (core, system proxy, clock skew), direct network (DNS, captive portal, HTTPS/TLS, baseline RTT), and proxy/subscription nodes (current node, diverse sample, raw TCP reachability). Returns category, confidence, evidence checks, possible causes, suggestions, and safe repair actions.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "repair_proxy",
            "description": "Emergency recovery: clear any stale Windows WinINet proxy pointing to ClashCraft's dead loopback port while leaving third-party proxies untouched.",
            "inputSchema": { "type": "object", "properties": {} }
        }
    ])
}

#[cfg(test)]
mod tests {
    use super::handle_request;
    use serde_json::json;

    #[test]
    fn mcp_initialize_and_tools_list_return_valid_schema() {
        let init = handle_request(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }));
        assert!(init.as_ref().is_some_and(|v| v["result"]["serverInfo"]["name"] == "clashcraft"));

        let list = handle_request(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
        let count = list
            .as_ref()
            .and_then(|v| v["result"]["tools"].as_array())
            .map_or(0, Vec::len);
        assert!(count >= 14);
        assert!(handle_request(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
    }
}
