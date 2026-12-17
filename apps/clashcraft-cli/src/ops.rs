//! Shared JSON operations backing both CLI subcommands and the MCP stdio server.

use std::path::PathBuf;

use clashcraft_core::{
    ClashApiClient, CustomRule, DiagnosisInput, ProfileStore, ProxyMode, SystemProxyController,
    clear_runtime_state, clear_stale_loopback_proxy, default_clash_data_dir,
    generate_minimal_fallback_yaml, get_live_system_proxy, is_loopback_proxy_server,
    load_runtime_state, load_settings_from_dir, probe_exit_ip, save_runtime_state,
    save_settings_to_dir, synthesize_runtime_yaml, update_remote_profile, write_atomic_bytes,
};
use serde_json::{Value, json};

fn connect_live_client() -> Result<(ClashApiClient, clashcraft_core::ClashRuntimeState), String> {
    let dir = default_clash_data_dir();
    let rt = load_runtime_state(&dir)
        .filter(|r| r.running && !r.controller_addr.is_empty())
        .ok_or_else(|| "ClashCraft kernel is not running".to_owned())?;
    let client = ClashApiClient::new(&rt.controller_addr, &rt.secret)?;
    Ok((client, rt))
}

pub fn get_status() -> Result<Value, String> {
    let dir = default_clash_data_dir();
    let settings = load_settings_from_dir(&dir);
    let rt = load_runtime_state(&dir);
    let win_proxy = get_live_system_proxy();
    let sys_proxy_on = win_proxy.enabled && is_loopback_proxy_server(&win_proxy.server, settings.mixed_port);

    let mut running = false;
    let mut version = Value::Null;
    let mut current_node = Value::Null;
    let mut current_delay = Value::Null;
    let mut mode = settings.mode;
    let mut tun_enabled = false;

    if let Some(ref r) = rt
        && r.running
        && let Ok(client) = ClashApiClient::new(&r.controller_addr, &r.secret)
        && let Ok(v) = client.get_version()
    {
        running = true;
        version = json!(v);
        if let Ok(cfg) = client.get_configs_summary() {
            mode = cfg.mode;
            tun_enabled = cfg.tun_enabled;
        }
        if let Ok(px) = client.get_proxies()
            && let Some(g) = px
                .groups
                .iter()
                .find(|g| !g.hidden && g.group_type.is_selectable())
                .or_else(|| px.groups.iter().find(|g| !g.hidden))
            && !g.now.is_empty()
        {
            current_node = json!(g.now);
            if let Some(d) = px.nodes.get(&g.now).and_then(|n| n.delay_ms) {
                current_delay = json!(d);
            }
        }
    }

    Ok(json!({
        "running": running,
        "version": version,
        "mode": mode.as_api_str(),
        "system_proxy": sys_proxy_on,
        "win_proxy_server": if win_proxy.enabled { json!(win_proxy.server) } else { Value::Null },
        "tun_enabled": tun_enabled,
        "mixed_port": settings.mixed_port,
        "active_profile_id": settings.active_profile_id,
        "current_node": current_node,
        "current_delay_ms": current_delay,
    }))
}

pub fn set_mode(raw: &str) -> Result<Value, String> {
    let mode = match raw.trim().to_ascii_lowercase().as_str() {
        "rule" => ProxyMode::Rule,
        "global" => ProxyMode::Global,
        "direct" => ProxyMode::Direct,
        other => return Err(format!("Invalid mode '{other}' (expected rule, global, or direct)")),
    };
    let dir = default_clash_data_dir();
    if let Ok((client, mut rt)) = connect_live_client() {
        client.patch_mode(mode)?;
        rt.mode = mode;
        let _ = save_runtime_state(&dir, &rt);
    }
    let mut settings = load_settings_from_dir(&dir);
    settings.mode = mode;
    let _ = save_settings_to_dir(&dir, &settings);
    Ok(json!({ "ok": true, "mode": mode.as_api_str() }))
}

pub fn set_system_proxy(enable: bool) -> Result<Value, String> {
    let dir = default_clash_data_dir();
    let mut settings = load_settings_from_dir(&dir);
    let mut ctrl = SystemProxyController::new();
    if enable {
        let (client, _) = connect_live_client()?;
        let _ = client.get_version()?;
        ctrl.enable(settings.mixed_port, &settings.system_proxy_bypass)?;
        // Intentionally disarm Drop so the proxy remains active after the CLI process exits.
        std::mem::forget(ctrl);
    } else {
        let _ = clear_stale_loopback_proxy(settings.mixed_port)?;
    }
    settings.system_proxy_enabled = enable;
    let _ = save_settings_to_dir(&dir, &settings);
    if let Some(mut rt) = load_runtime_state(&dir) {
        rt.system_proxy_enabled = enable;
        let _ = save_runtime_state(&dir, &rt);
    }
    Ok(json!({ "ok": true, "system_proxy": enable, "mixed_port": settings.mixed_port }))
}

pub fn set_tun(enable: bool) -> Result<Value, String> {
    let dir = default_clash_data_dir();
    let mut settings = load_settings_from_dir(&dir);
    let (client, mut rt) = connect_live_client()?;
    client.patch_tun(enable, &settings.tun_stack)?;
    settings.tun_enabled = enable;
    let _ = save_settings_to_dir(&dir, &settings);
    rt.tun_enabled = enable;
    let _ = save_runtime_state(&dir, &rt);
    Ok(json!({ "ok": true, "tun_enabled": enable }))
}

pub fn list_groups() -> Result<Value, String> {
    let (client, _) = connect_live_client()?;
    let px = client.get_proxies()?;
    let groups: Vec<Value> = px
        .groups
        .iter()
        .filter(|g| !g.hidden)
        .map(|g| {
            let delay = px.nodes.get(&g.now).and_then(|n| n.delay_ms);
            json!({
                "name": g.name,
                "type": g.group_type.as_display_str(),
                "selectable": g.group_type.is_selectable(),
                "now": g.now,
                "delay_ms": delay,
                "node_count": g.all.len(),
            })
        })
        .collect();
    Ok(json!({ "groups": groups }))
}

pub fn list_nodes(group_opt: Option<&str>) -> Result<Value, String> {
    let (client, _) = connect_live_client()?;
    let px = client.get_proxies()?;
    let group = if let Some(name) = group_opt {
        px.groups
            .iter()
            .find(|g| g.name == name)
            .ok_or_else(|| format!("Group not found: {name}"))?
    } else {
        px.groups
            .iter()
            .find(|g| !g.hidden && g.group_type.is_selectable())
            .or_else(|| px.groups.iter().find(|g| !g.hidden))
            .ok_or_else(|| "No proxy groups available".to_owned())?
    };
    let nodes: Vec<Value> = group
        .all
        .iter()
        .map(|name| {
            let info = px.nodes.get(name);
            json!({
                "name": name,
                "active": name == &group.now,
                "type": info.map_or("", |n| n.node_type.as_str()),
                "udp": info.is_some_and(|n| n.udp),
                "delay_ms": info.and_then(|n| n.delay_ms),
            })
        })
        .collect();
    Ok(json!({ "group": group.name, "now": group.now, "nodes": nodes }))
}

pub fn select_node(group: &str, node: &str) -> Result<Value, String> {
    if group.trim().is_empty() || node.trim().is_empty() {
        return Err("group and node must not be empty".to_owned());
    }
    let (client, _) = connect_live_client()?;
    client.select_proxy(group, node)?;
    Ok(json!({ "ok": true, "group": group, "node": node }))
}

pub fn test_latency(target: &str) -> Result<Value, String> {
    let dir = default_clash_data_dir();
    let settings = load_settings_from_dir(&dir);
    let (client, _) = connect_live_client()?;
    let px = client.get_proxies()?;
    if px.groups.iter().any(|g| g.name == target) {
        let map = client.test_group_delay(target, &settings.latency_test_url, settings.latency_timeout_ms)?;
        Ok(json!({ "group": target, "delays_ms": map }))
    } else {
        let ms = client.test_node_delay(target, &settings.latency_test_url, settings.latency_timeout_ms)?;
        Ok(json!({ "node": target, "delay_ms": ms }))
    }
}

pub fn list_profiles() -> Result<Value, String> {
    let dir = default_clash_data_dir();
    let settings = load_settings_from_dir(&dir);
    let store = ProfileStore::new(dir);
    let list = store.list()?;
    let items: Vec<Value> = list
        .iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "active": settings.active_profile_id.as_deref() == Some(p.id.as_str()),
                "is_remote": p.url.is_some(),
                "node_count": p.node_count,
                "updated_at_unix": p.updated_at_unix,
                "userinfo": p.userinfo.map(|u| json!({
                    "used_bytes": u.used_bytes(),
                    "total_bytes": u.total,
                    "expire_unix": u.expire_unix,
                })),
            })
        })
        .collect();
    Ok(json!({ "profiles": items }))
}

pub fn update_profiles(id_opt: Option<&str>) -> Result<Value, String> {
    let dir = default_clash_data_dir();
    let settings = load_settings_from_dir(&dir);
    let mut store = ProfileStore::new(dir);
    let list = store.list()?;
    let targets: Vec<String> = if let Some(id) = id_opt {
        vec![id.to_owned()]
    } else {
        list.into_iter()
            .filter(|p| p.url.is_some())
            .map(|p| p.id)
            .collect()
    };
    let mut updated = Vec::new();
    let mut errors = Vec::new();
    for id in targets {
        match update_remote_profile(&mut store, &id, None, &settings) {
            Ok(entry) => updated.push(entry.name),
            Err(err) => errors.push(format!("{id}: {err}")),
        }
    }
    let _ = reload_active_if_running();
    Ok(json!({ "updated": updated, "errors": errors }))
}

pub fn use_profile(id: &str) -> Result<Value, String> {
    let dir = default_clash_data_dir();
    let store = ProfileStore::new(dir.clone());
    let list = store.list()?;
    if !list.iter().any(|p| p.id == id) {
        return Err(format!("Profile not found: {id}"));
    }
    let mut settings = load_settings_from_dir(&dir);
    settings.active_profile_id = Some(id.to_owned());
    save_settings_to_dir(&dir, &settings)?;
    let _ = reload_active_if_running();
    Ok(json!({ "ok": true, "active_profile_id": id }))
}

pub fn list_rules() -> Result<Value, String> {
    let dir = default_clash_data_dir();
    let settings = load_settings_from_dir(&dir);
    let custom: Vec<Value> = settings
        .custom_rules
        .iter()
        .enumerate()
        .map(|(i, r)| {
            json!({
                "index": i,
                "type": r.rule_type,
                "payload": r.payload,
                "policy": r.policy,
                "enabled": r.enabled,
            })
        })
        .collect();
    let active_count = connect_live_client()
        .ok()
        .and_then(|(c, _)| c.get_rules().ok())
        .map_or(0, |r| r.len());
    Ok(json!({ "priority_rules": custom, "active_rule_count": active_count }))
}

pub fn add_rule(rule_type: &str, payload: &str, policy: &str) -> Result<Value, String> {
    let rt = rule_type.trim().to_ascii_uppercase();
    let pay = payload.trim().to_owned();
    let pol = policy.trim().to_owned();
    if rt.is_empty() || pay.is_empty() || pol.is_empty() {
        return Err("rule_type, payload, and policy must not be empty".to_owned());
    }
    let dir = default_clash_data_dir();
    let mut settings = load_settings_from_dir(&dir);
    settings
        .custom_rules
        .retain(|r| !(r.rule_type.eq_ignore_ascii_case(&rt) && r.payload.eq_ignore_ascii_case(&pay)));
    let rule = CustomRule {
        rule_type: rt,
        payload: pay,
        policy: pol,
        enabled: true,
    };
    let line = rule.to_clash_rule_line();
    settings.custom_rules.insert(0, rule);
    save_settings_to_dir(&dir, &settings)?;
    let _ = reload_active_if_running();
    Ok(json!({ "ok": true, "rule": line }))
}

pub fn delete_rule(idx: usize) -> Result<Value, String> {
    let dir = default_clash_data_dir();
    let mut settings = load_settings_from_dir(&dir);
    if idx >= settings.custom_rules.len() {
        return Err(format!("Rule index out of range: {idx}"));
    }
    let removed = settings.custom_rules.remove(idx);
    save_settings_to_dir(&dir, &settings)?;
    let _ = reload_active_if_running();
    Ok(json!({ "ok": true, "removed": removed.to_clash_rule_line() }))
}

pub fn list_connections() -> Result<Value, String> {
    let (client, _) = connect_live_client()?;
    let snap = client.get_connections()?;
    let items: Vec<Value> = snap
        .connections
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "process": c.process,
                "host": c.host,
                "destination_ip": c.destination_ip,
                "port": c.destination_port,
                "network": c.network,
                "rule": c.rule,
                "rule_payload": c.rule_payload,
                "chains": c.chains,
                "upload": c.upload,
                "download": c.download,
            })
        })
        .collect();
    Ok(json!({
        "count": items.len(),
        "upload_total": snap.upload_total,
        "download_total": snap.download_total,
        "connections": items,
    }))
}

pub fn close_all_connections() -> Result<Value, String> {
    let (client, _) = connect_live_client()?;
    client.close_all_connections()?;
    Ok(json!({ "ok": true }))
}

pub fn probe_exit_ip_json() -> Result<Value, String> {
    let settings = load_settings_from_dir(&default_clash_data_dir());
    let info = probe_exit_ip(settings.mixed_port)?;
    Ok(json!({
        "ip": info.ip,
        "country_code": info.country_code,
        "country": info.country,
        "city": info.city,
        "isp": info.isp,
        "latency_ms": info.latency_ms,
    }))
}

pub fn diagnose_network() -> Result<Value, String> {
    let dir = default_clash_data_dir();
    let settings = load_settings_from_dir(&dir);
    let rt = load_runtime_state(&dir);
    let store = ProfileStore::new(dir);
    let profiles = store.list().unwrap_or_default();
    let active_profile = settings
        .active_profile_id
        .as_deref()
        .and_then(|id| profiles.into_iter().find(|p| p.id == id));
    let profile_yaml_path = active_profile
        .as_ref()
        .map(|p| store.profile_yaml_path(&p.file_name));
    let (controller_addr, controller_secret) = match rt {
        Some(r) if r.running && !r.controller_addr.is_empty() => (Some(r.controller_addr), r.secret),
        _ => (None, String::new()),
    };
    let input = DiagnosisInput {
        settings,
        controller_addr,
        controller_secret,
        active_profile,
        profile_yaml_path,
        primary_group: None,
        tun_verified: None,
        skip_os_proxy: false,
    };
    let report = clashcraft_core::run_network_diagnosis(&input);
    serde_json::to_value(report).map_err(|e| e.to_string())
}

pub fn repair_proxy() -> Result<Value, String> {
    let dir = default_clash_data_dir();
    let settings = load_settings_from_dir(&dir);
    let mut cleared = clear_stale_loopback_proxy(settings.mixed_port)?;
    if settings.mixed_port != 7897 {
        cleared |= clear_stale_loopback_proxy(7897)?;
    }
    if connect_live_client().is_err() {
        let _ = clear_runtime_state(&dir);
    }
    Ok(json!({ "ok": true, "cleared_stale_proxy": cleared }))
}

pub fn quit_gui() -> Result<Value, String> {
    let tok = PathBuf::from("__CLASHCRAFT_QUIT__");
    let sent = craft_app_kit::try_forward_to_running("clashcraft", &[tok]);
    Ok(json!({ "ok": true, "signaled": sent }))
}

fn reload_active_if_running() -> Result<(), String> {
    let dir = default_clash_data_dir();
    let (client, rt) = connect_live_client()?;
    let settings = load_settings_from_dir(&dir);
    let store = ProfileStore::new(dir.clone());
    let base_yaml = settings
        .active_profile_id
        .as_deref()
        .and_then(|id| store.read_yaml(id).ok())
        .unwrap_or_else(|| generate_minimal_fallback_yaml().to_owned());
    let runtime_yaml = synthesize_runtime_yaml(&base_yaml, &settings, &rt.controller_addr, &rt.secret);
    let runtime_path = dir.join("runtime.yaml");
    write_atomic_bytes(&runtime_path, runtime_yaml.as_bytes()).map_err(|e| e.to_string())?;
    client.reload_config(&runtime_path)
}
