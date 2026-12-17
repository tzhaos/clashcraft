//! Lightweight AI-friendly CLI & MCP stdio server for **ClashCraft** (`#![forbid(unsafe_code)]`).

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

mod mcp;
pub mod ops;

use std::process::ExitCode;

use serde_json::{Value, json};

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let json_mode = raw.iter().any(|a| a == "--json");
    let args: Vec<&str> = raw
        .iter()
        .map(String::as_str)
        .filter(|a| *a != "--json")
        .collect();

    if args.is_empty() || matches!(args[0], "-h" | "--help" | "help") {
        print_help();
        return ExitCode::SUCCESS;
    }

    if args[0] == "mcp" {
        return match mcp::run_stdio_server() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        };
    }

    if args[0] == "env" {
        let shell = args.get(1).copied().unwrap_or("powershell");
        let port = clashcraft_core::load_settings_from_dir(&clashcraft_core::default_clash_data_dir())
            .mixed_port;
        let cmd = match shell.to_ascii_lowercase().as_str() {
            "bash" | "sh" | "zsh" => format!(
                "export http_proxy=http://127.0.0.1:{port} https_proxy=http://127.0.0.1:{port} all_proxy=socks5://127.0.0.1:{port}"
            ),
            "cmd" => format!(
                "set http_proxy=http://127.0.0.1:{port} & set https_proxy=http://127.0.0.1:{port}"
            ),
            _ => format!(
                "$env:http_proxy=\"http://127.0.0.1:{port}\"; $env:https_proxy=\"http://127.0.0.1:{port}\"; $env:all_proxy=\"socks5://127.0.0.1:{port}\""
            ),
        };
        if json_mode {
            println!("{}", json!({ "shell": shell, "port": port, "command": cmd }));
        } else {
            println!("{cmd}");
        }
        return ExitCode::SUCCESS;
    }

    let res = dispatch_cli(&args);
    match res {
        Ok(val) => {
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&val).unwrap_or_default());
            } else {
                print_human(args[0], &val);
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            if json_mode {
                eprintln!("{}", json!({ "error": err }));
            } else {
                eprintln!("error: {err}");
            }
            ExitCode::FAILURE
        }
    }
}

fn dispatch_cli(args: &[&str]) -> Result<Value, String> {
    match args[0] {
        "status" => ops::get_status(),
        "mode" => match args.get(1).copied() {
            None => ops::get_status().map(|s| json!({ "mode": s["mode"] })),
            Some(m) => ops::set_mode(m),
        },
        "proxy" => match args.get(1).copied().unwrap_or("status") {
            "on" | "enable" | "true" => ops::set_system_proxy(true),
            "off" | "disable" | "false" => ops::set_system_proxy(false),
            "status" => ops::get_status().map(|s| json!({ "system_proxy": s["system_proxy"], "mixed_port": s["mixed_port"] })),
            other => Err(format!("Usage: clashcraft-cli proxy <on|off|status> (got '{other}')")),
        },
        "tun" => match args.get(1).copied().unwrap_or("status") {
            "on" | "enable" | "true" => ops::set_tun(true),
            "off" | "disable" | "false" => ops::set_tun(false),
            "status" => ops::get_status().map(|s| json!({ "tun_enabled": s["tun_enabled"] })),
            other => Err(format!("Usage: clashcraft-cli tun <on|off|status> (got '{other}')")),
        },
        "groups" => ops::list_groups(),
        "nodes" => ops::list_nodes(args.get(1).copied()),
        "select" => {
            let (Some(&g), Some(&n)) = (args.get(1), args.get(2)) else {
                return Err("Usage: clashcraft-cli select <group> <node>".to_owned());
            };
            ops::select_node(g, n)
        }
        "test" => {
            let Some(&target) = args.get(1) else {
                return Err("Usage: clashcraft-cli test <group-or-node>".to_owned());
            };
            ops::test_latency(target)
        }
        "profiles" => match args.get(1).copied().unwrap_or("list") {
            "list" => ops::list_profiles(),
            "update" => ops::update_profiles(args.get(2).copied().filter(|s| *s != "all")),
            "use" => {
                let Some(&id) = args.get(2) else {
                    return Err("Usage: clashcraft-cli profiles use <id>".to_owned());
                };
                ops::use_profile(id)
            }
            other => Err(format!("Unknown profiles subcommand: {other}")),
        },
        "rules" => match args.get(1).copied().unwrap_or("list") {
            "list" => ops::list_rules(),
            "add" => {
                let (Some(&rt), Some(&pay), Some(&pol)) = (args.get(2), args.get(3), args.get(4))
                else {
                    return Err("Usage: clashcraft-cli rules add <type> <payload> <policy>".to_owned());
                };
                ops::add_rule(rt, pay, pol)
            }
            "delete" => {
                let idx = args
                    .get(2)
                    .and_then(|s| s.parse::<usize>().ok())
                    .ok_or_else(|| "Usage: clashcraft-cli rules delete <index>".to_owned())?;
                ops::delete_rule(idx)
            }
            other => Err(format!("Unknown rules subcommand: {other}")),
        },
        "connections" => match args.get(1).copied() {
            Some("close-all") => ops::close_all_connections(),
            _ => ops::list_connections(),
        },
        "exit-ip" => ops::probe_exit_ip_json(),
        "diagnose" => ops::diagnose_network(),
        "repair-proxy" => ops::repair_proxy(),
        "quit" => ops::quit_gui(),
        other => Err(format!("Unknown command: {other}. Run `clashcraft-cli --help`.")),
    }
}

fn print_human(cmd: &str, val: &Value) {
    match cmd {
        "status" => {
            println!(
                "running={} version={} mode={} proxy={} tun={} port={} node={}",
                val["running"].as_bool().unwrap_or(false),
                val["version"].as_str().unwrap_or("-"),
                val["mode"].as_str().unwrap_or("-"),
                val["system_proxy"].as_bool().unwrap_or(false),
                val["tun_enabled"].as_bool().unwrap_or(false),
                val["mixed_port"].as_u64().unwrap_or(7897),
                val["current_node"].as_str().unwrap_or("-"),
            );
        }
        "groups" => {
            if let Some(arr) = val["groups"].as_array() {
                for g in arr {
                    let delay = g["delay_ms"]
                        .as_u64()
                        .map_or_else(|| "-".to_owned(), |d| format!("{d} ms"));
                    println!(
                        "{:<20} -> {:<30} {}",
                        g["name"].as_str().unwrap_or(""),
                        g["now"].as_str().unwrap_or("-"),
                        delay
                    );
                }
            }
        }
        "nodes" => {
            if let Some(arr) = val["nodes"].as_array() {
                for n in arr {
                    let mark = if n["active"].as_bool().unwrap_or(false) { "*" } else { " " };
                    let delay = n["delay_ms"]
                        .as_u64()
                        .map_or_else(|| "-".to_owned(), |d| format!("{d} ms"));
                    println!(
                        "{mark} {:<36} {:<10} {}",
                        n["name"].as_str().unwrap_or(""),
                        n["type"].as_str().unwrap_or(""),
                        delay
                    );
                }
            }
        }
        "diagnose" => {
            println!(
                "[{} / {}] {} ({} ms)",
                val["category"].as_str().unwrap_or("unknown"),
                val["confidence"].as_str().unwrap_or("unknown"),
                val["summary_key"].as_str().unwrap_or(""),
                val["elapsed_ms"].as_u64().unwrap_or(0),
            );
            if let Some(detail) = val["summary_detail"].as_str()
                && !detail.is_empty()
            {
                println!("  {detail}");
            }
            if let Some(checks) = val["checks"].as_array() {
                for c in checks {
                    let st = c["status"].as_str().unwrap_or("?");
                    let ms = c["latency_ms"]
                        .as_u64()
                        .map_or_else(String::new, |m| format!(" ({m} ms)"));
                    println!(
                        "  [{st:<7}] {}: {}{ms}",
                        c["title_key"].as_str().unwrap_or(""),
                        c["detail"].as_str().unwrap_or(""),
                    );
                }
            }
            if let Some(hyps) = val["hypotheses"].as_array()
                && !hyps.is_empty()
            {
                println!("Possible causes:");
                for h in hyps {
                    println!("  * {}", h.as_str().unwrap_or(""));
                }
            }
            if let Some(sugs) = val["suggestions"].as_array()
                && !sugs.is_empty()
            {
                println!("Suggestions:");
                for s in sugs {
                    println!("  * {}", s.as_str().unwrap_or(""));
                }
            }
        }
        _ => println!("{}", serde_json::to_string_pretty(val).unwrap_or_default()),
    }
}

fn print_help() {
    println!(
        "clashcraft-cli {} — CLI & MCP server for ClashCraft

USAGE:
  clashcraft-cli <command> [args] [--json]

COMMANDS:
  status                              Show kernel, mode, proxy, TUN, port & active node
  mode [rule|global|direct]           Get or switch routing mode
  proxy <on|off|status>               Toggle Windows WinINet system proxy safely
  tun <on|off|status>                 Toggle TUN virtual NIC mode
  groups                              List proxy policy groups
  nodes [group]                       List nodes in a policy group
  select <group> <node>               Switch active node in a group
  test <group-or-node>                Test latency for a group or node
  profiles [list|update [id]|use id]  Manage remote subscriptions & local YAML profiles
  rules [list|add t p pol|delete i]   List, add, or delete priority routing rules
  connections [close-all]             List or close active connections
  env [powershell|bash|cmd]           Print proxy export command
  exit-ip                             Probe real outbound IP & geolocation
  diagnose                            Run layered network analysis (local/network/subscription)
  repair-proxy                        Clear any stale loopback Windows system proxy
  quit                                Cleanly exit the running ClashCraft GUI
  mcp                                 Start MCP JSON-RPC 2.0 server over stdio",
        env!("CARGO_PKG_VERSION")
    );
}
