//! Pure-Rust Clash runtime YAML synthesis, proxy counter, fallback config, and atomic `ProfileStore`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::model::{ClashSettings, ProfileEntry, SubscriptionUserInfo};

/// Top-level YAML keys controlled exclusively by FileCraft's runtime synthesizer.
const CONTROLLED_TOP_KEYS: &[&str] = &[
    "port",
    "socks-port",
    "redir-port",
    "tproxy-port",
    "mixed-port",
    "allow-lan",
    "bind-address",
    "mode",
    "log-level",
    "unified-delay",
    "external-controller",
    "external-controller-tls",
    "secret",
    "tun",
];

/// Returns `true` when `portable.txt` sits next to the running `clashcraft.exe` binary.
#[must_use]
pub fn is_portable_mode() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("portable.txt").is_file()))
        .unwrap_or(false)
}

/// Returns the persistent ClashCraft data directory:
/// - Portable mode (`portable.txt` next to `clashcraft.exe`): `<exe_dir>\data`
/// - Standard installed mode: `%LocalAppData%\ClashCraft`
#[must_use]
pub fn default_clash_data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && dir.join("portable.txt").is_file()
    {
        return dir.join("data");
    }
    dirs::data_local_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("ClashCraft")
}

/// Atomically writes `bytes` to `path` via a same-directory temp file with `sync_data` and retry.
pub fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("Missing storage parent directory"))?;
    fs::create_dir_all(parent)?;
    let mut last_err = None;
    for attempt in 0..4_u32 {
        let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
        tmp.as_file_mut().write_all(bytes)?;
        tmp.as_file_mut().flush()?;
        let _ = tmp.as_file().sync_data();
        match tmp.persist(path) {
            Ok(_) => return Ok(()),
            Err(persist_err) => {
                last_err = Some(persist_err.error);
                if attempt < 3 {
                    std::thread::sleep(std::time::Duration::from_millis(
                        15 * u64::from(attempt + 1),
                    ));
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| std::io::Error::other("Atomic file persist failed")))
}

/// Returns a minimal valid `mihomo` YAML profile (`DIRECT`/`REJECT`) so the core can start
/// cleanly even before the user imports their first subscription.
#[must_use]
pub const fn generate_minimal_fallback_yaml() -> &'static str {
    concat!(
        "proxies: []\n",
        "proxy-groups:\n",
        "  - name: PROXY\n",
        "    type: select\n",
        "    proxies:\n",
        "      - DIRECT\n",
        "      - REJECT\n",
        "rules:\n",
        "  - MATCH,PROXY\n",
    )
}

fn extract_top_level_key(line: &str) -> Option<&str> {
    if line.is_empty()
        || line.starts_with([' ', '\t', '#', '-'])
        || line == "---"
        || line == "..."
    {
        return None;
    }
    let (key, _) = line.split_once(':')?;
    let trimmed = key.trim().trim_matches(['"', '\'']);
    (!trimmed.is_empty()).then_some(trimmed)
}

fn is_controlled_top_key(key: &str) -> bool {
    let lower = key.to_ascii_lowercase();
    CONTROLLED_TOP_KEYS.contains(&lower.as_str())
}

fn yaml_escape_double_quoted(raw: &str) -> String {
    raw.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Synthesizes a clean runtime YAML for `mihomo` without mutating the user's original profile.
///
/// - Strips conflicting runtime-controlled keys (`port`, `mixed-port`, `external-controller`, `secret`, `tun`, ...)
/// - Applies optional global `settings.yaml_override` top-level blocks (stripping overridden keys from the base profile)
/// - Prepends enabled `settings.custom_rules` at the very top of `rules:` so user rules always take precedence
///   and survive subscription refreshes.
#[must_use]
pub fn synthesize_runtime_yaml(
    profile_yaml: &str,
    settings: &ClashSettings,
    controller_addr: &str,
    secret: &str,
) -> String {
    let profile_yaml = profile_yaml.strip_prefix('\u{FEFF}').unwrap_or(profile_yaml);

    // Collect top-level keys declared in `settings.yaml_override` (excluding runtime-controlled keys)
    let mut override_lines: Vec<&str> = Vec::new();
    let mut override_keys: Vec<String> = Vec::new();
    let mut skip_ov_block = false;
    for raw_line in settings.yaml_override.strip_prefix('\u{FEFF}').unwrap_or(&settings.yaml_override).lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed == "---" || trimmed == "..." {
            continue;
        }
        if let Some(key) = extract_top_level_key(line) {
            if is_controlled_top_key(key) {
                skip_ov_block = true;
                continue;
            }
            skip_ov_block = false;
            override_keys.push(key.to_ascii_lowercase());
            override_lines.push(line);
        } else if !skip_ov_block {
            override_lines.push(line);
        }
    }

    let enabled_custom_rules: Vec<String> = settings
        .custom_rules
        .iter()
        .filter(|r| r.enabled && !r.payload.trim().is_empty() && !r.policy.trim().is_empty())
        .map(crate::model::CustomRule::to_clash_rule_line)
        .collect();

    let mut filtered_lines: Vec<String> = Vec::new();
    let mut skipping_block = false;
    let mut saw_doc_sep = false;
    let mut injected_custom_rules = false;

    for raw_line in profile_yaml.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed == "---" && !saw_doc_sep && filtered_lines.is_empty() {
            saw_doc_sep = true;
            continue;
        }
        if let Some(key) = extract_top_level_key(line) {
            let key_lower = key.to_ascii_lowercase();
            skipping_block = is_controlled_top_key(key) || override_keys.contains(&key_lower);
            if skipping_block {
                continue;
            }
            if key_lower == "rules" && !enabled_custom_rules.is_empty() {
                filtered_lines.push("rules:".to_owned());
                for rule_line in &enabled_custom_rules {
                    filtered_lines.push(format!("  - {}", yaml_escape_rule_item(rule_line)));
                }
                injected_custom_rules = true;
                continue;
            }
            filtered_lines.push(line.to_owned());
        } else if skipping_block {
            continue;
        } else {
            filtered_lines.push(line.to_owned());
        }
    }

    // If user overrode `rules:` inside `yaml_override`, prepend custom rules right there; otherwise append a `rules:` block.
    let mut final_override_lines: Vec<String> = Vec::with_capacity(override_lines.len() + enabled_custom_rules.len());
    for line in override_lines {
        if let Some(key) = extract_top_level_key(line)
            && key.eq_ignore_ascii_case("rules")
            && !enabled_custom_rules.is_empty()
            && !injected_custom_rules
        {
            final_override_lines.push("rules:".to_owned());
            for rule_line in &enabled_custom_rules {
                final_override_lines.push(format!("  - {}", yaml_escape_rule_item(rule_line)));
            }
            injected_custom_rules = true;
            continue;
        }
        final_override_lines.push(line.to_owned());
    }

    let bind_addr = if settings.allow_lan { "*" } else { "127.0.0.1" };
    let tun_stack = match settings.tun_stack.trim().to_ascii_lowercase().as_str() {
        "system" => "system",
        "gvisor" => "gvisor",
        _ => "mixed",
    };

    let mut out = String::with_capacity(profile_yaml.len() + settings.yaml_override.len() + 640);
    out.push_str("# Generated by ClashCraft Runtime Synthesizer (do not edit)\n");
    out.push_str(&format!("mixed-port: {}\n", settings.mixed_port));
    out.push_str(&format!("allow-lan: {}\n", settings.allow_lan));
    out.push_str(&format!("bind-address: \"{bind_addr}\"\n"));
    out.push_str(&format!("mode: {}\n", settings.mode.as_api_str()));
    out.push_str("log-level: info\n");
    out.push_str(&format!("unified-delay: {}\n", settings.unified_delay));
    out.push_str(&format!(
        "external-controller: \"{}\"\n",
        yaml_escape_double_quoted(controller_addr)
    ));
    out.push_str(&format!(
        "secret: \"{}\"\n",
        yaml_escape_double_quoted(secret)
    ));
    out.push_str("tun:\n");
    out.push_str(&format!("  enable: {}\n", settings.tun_enabled));
    out.push_str(&format!("  stack: {tun_stack}\n"));
    out.push_str("  auto-route: true\n");
    out.push_str("  auto-detect-interface: true\n");
    out.push_str("  dns-hijack:\n");
    out.push_str("    - any:53\n");
    out.push('\n');

    for line in filtered_lines {
        out.push_str(&line);
        out.push('\n');
    }

    if !final_override_lines.is_empty() {
        out.push_str("\n# ClashCraft Global YAML Override\n");
        for line in final_override_lines {
            out.push_str(&line);
            out.push('\n');
        }
    }

    if !enabled_custom_rules.is_empty() && !injected_custom_rules {
        out.push_str("\nrules:\n");
        for rule_line in &enabled_custom_rules {
            out.push_str(&format!("  - {}\n", yaml_escape_rule_item(rule_line)));
        }
    }
    out
}

fn yaml_escape_rule_item(rule: &str) -> String {
    if rule.contains([':', '#', '"', '\'']) {
        format!("\"{}\"", yaml_escape_double_quoted(rule))
    } else {
        rule.to_owned()
    }
}

/// Lightweight approximate proxy node counter for Profile cards (counts list entries under `proxies:`).
#[must_use]
pub fn count_yaml_proxies(yaml: &str) -> usize {
    let mut in_proxies = false;
    let mut count = 0usize;
    let mut list_indent: Option<usize> = None;

    for raw_line in yaml.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(key) = extract_top_level_key(line) {
            in_proxies = key.eq_ignore_ascii_case("proxies");
            list_indent = None;
            continue;
        }
        if !in_proxies {
            continue;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start_matches(' ').len();
        if trimmed.starts_with("- ") || trimmed == "-" {
            match list_indent {
                None => {
                    list_indent = Some(indent);
                    count += 1;
                }
                Some(base) if indent == base => {
                    count += 1;
                }
                Some(_) => {}
            }
        }
    }
    count
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ProfilesIndexFile {
    #[serde(default)]
    profiles: Vec<ProfileEntry>,
}

/// Atomic file-backed profile repository stored at `<data_dir>/profiles.json` + `<data_dir>/profiles/<id>.yaml`.
#[derive(Clone, Debug)]
pub struct ProfileStore {
    data_dir: PathBuf,
}

impl ProfileStore {
    #[must_use]
    pub fn new(data_dir: PathBuf) -> Self {
        Self { data_dir }
    }

    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    #[must_use]
    pub fn profiles_dir(&self) -> PathBuf {
        self.data_dir.join("profiles")
    }

    #[must_use]
    pub fn index_path(&self) -> PathBuf {
        self.data_dir.join("profiles.json")
    }

    #[must_use]
    pub fn profile_yaml_path(&self, file_name: &str) -> PathBuf {
        self.profiles_dir().join(file_name)
    }

    /// Loads all stored profiles (returns empty list when index file does not exist yet).
    pub fn list(&self) -> Result<Vec<ProfileEntry>, String> {
        let path = self.index_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = fs::read_to_string(&path).map_err(|e| format!("Read profiles.json: {e}"))?;
        let parsed: ProfilesIndexFile =
            serde_json::from_str(&raw).map_err(|e| format!("Parse profiles.json: {e}"))?;
        Ok(parsed.profiles)
    }

    /// Reads the raw YAML text of a stored profile by `id`.
    pub fn read_yaml(&self, id: &str) -> Result<String, String> {
        let entries = self.list()?;
        let entry = entries
            .iter()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("Profile not found: {id}"))?;
        fs::read_to_string(self.profile_yaml_path(&entry.file_name))
            .map_err(|e| format!("Read profile YAML: {e}"))
    }

    /// Creates or updates a profile entry and atomically writes both its YAML file and `profiles.json`.
    pub fn save_profile(
        &self,
        id: Option<String>,
        name: String,
        url: Option<String>,
        yaml_content: &str,
        userinfo: Option<SubscriptionUserInfo>,
        update_interval_hours: u32,
    ) -> Result<ProfileEntry, String> {
        fs::create_dir_all(self.profiles_dir())
            .map_err(|e| format!("Create profiles dir: {e}"))?;
        let mut entries = self.list().unwrap_or_default();
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);

        let profile_id = id.unwrap_or_else(|| generate_profile_id(&entries, now_unix));
        let file_name = format!("{profile_id}.yaml");
        let yaml_path = self.profile_yaml_path(&file_name);
        atomic_write_bytes(&yaml_path, yaml_content.as_bytes())?;

        let node_count = count_yaml_proxies(yaml_content);
        let display_name = if name.trim().is_empty() {
            profile_id.clone()
        } else {
            name.trim().to_owned()
        };
        let entry = ProfileEntry {
            id: profile_id.clone(),
            name: display_name,
            url,
            file_name,
            updated_at_unix: now_unix,
            update_interval_hours: update_interval_hours.max(1),
            userinfo,
            node_count,
        };

        if let Some(existing) = entries.iter_mut().find(|p| p.id == profile_id) {
            *existing = entry.clone();
        } else {
            entries.push(entry.clone());
        }
        self.write_index(&entries)?;
        Ok(entry)
    }

    /// Renames a stored profile cleanly.
    pub fn rename_profile(&self, id: &str, new_name: &str) -> Result<(), String> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err("Profile name cannot be empty".to_owned());
        }
        let mut entries = self.list()?;
        let item = entries
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("Profile not found: {id}"))?;
        item.name = trimmed.to_owned();
        self.write_index(&entries)
    }

    /// Updates a stored profile's name, optional remote URL, and auto-update interval.
    pub fn update_profile_meta(
        &self,
        id: &str,
        new_name: &str,
        new_url: Option<String>,
        interval_hours: u32,
    ) -> Result<Vec<ProfileEntry>, String> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err("Profile name cannot be empty".to_owned());
        }
        let mut entries = self.list()?;
        let item = entries
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("Profile not found: {id}"))?;
        item.name = trimmed.to_owned();
        if let Some(u) = new_url {
            let ut = u.trim().to_owned();
            item.url = (!ut.is_empty()).then_some(ut);
        }
        item.update_interval_hours = interval_hours;
        self.write_index(&entries)?;
        Ok(entries)
    }

    /// Reorders stored profiles by moving the entry at `from` to index `to`.
    pub fn reorder(&self, from: usize, to: usize) -> Result<Vec<ProfileEntry>, String> {
        let mut entries = self.list()?;
        if from >= entries.len() || to >= entries.len() || from == to {
            return Ok(entries);
        }
        let item = entries.remove(from);
        entries.insert(to, item);
        self.write_index(&entries)?;
        Ok(entries)
    }

    /// Re-reads a stored profile's YAML file from disk to refresh its cached `node_count` and
    /// `updated_at_unix` (useful after editing a local YAML file externally).
    pub fn refresh_local_meta(&self, id: &str) -> Result<Vec<ProfileEntry>, String> {
        let mut entries = self.list()?;
        let item = entries
            .iter_mut()
            .find(|p| p.id == id)
            .ok_or_else(|| format!("Profile not found: {id}"))?;
        let yaml_path = self.profile_yaml_path(&item.file_name);
        let raw = fs::read_to_string(&yaml_path)
            .map_err(|e| format!("Read profile YAML: {e}"))?;
        item.node_count = count_yaml_proxies(&raw);
        item.updated_at_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        self.write_index(&entries)?;
        Ok(entries)
    }

    /// Deletes a stored profile and its YAML file.
    pub fn delete_profile(&self, id: &str) -> Result<bool, String> {
        let mut entries = self.list()?;
        let Some(pos) = entries.iter().position(|p| p.id == id) else {
            return Ok(false);
        };
        let removed = entries.remove(pos);
        let yaml_path = self.profile_yaml_path(&removed.file_name);
        if yaml_path.exists() {
            let _ = fs::remove_file(&yaml_path);
        }
        self.write_index(&entries)?;
        Ok(true)
    }

    fn write_index(&self, entries: &[ProfileEntry]) -> Result<(), String> {
        fs::create_dir_all(&self.data_dir).map_err(|e| format!("Create clash dir: {e}"))?;
        let payload = serde_json::to_string_pretty(&ProfilesIndexFile {
            profiles: entries.to_vec(),
        })
        .map_err(|e| format!("Serialize profiles.json: {e}"))?;
        atomic_write_bytes(&self.index_path(), payload.as_bytes())
    }
}

fn generate_profile_id(existing: &[ProfileEntry], now_unix: i64) -> String {
    let mut seq = 1u32;
    loop {
        let cand = format!("p{now_unix}_{seq}");
        if !existing.iter().any(|p| p.id == cand) {
            return cand;
        }
        seq = seq.saturating_add(1);
    }
}

fn atomic_write_bytes(target: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp_name = format!(
        "{}.tmp.{}",
        target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".to_owned()),
        std::process::id()
    );
    let tmp = target.with_file_name(tmp_name);
    fs::write(&tmp, bytes).map_err(|e| format!("Write temp {}: {e}", tmp.display()))?;
    if target.exists() {
        let _ = fs::remove_file(target);
    }
    fs::rename(&tmp, target).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Commit {}: {e}", target.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesize_runtime_yaml_strips_conflicting_keys_and_preserves_body() {
        let raw = r#"---
port: 7890
socks-port: 7891
mixed-port: 9999
allow-lan: true
bind-address: "*"
mode: global
log-level: debug
external-controller: 0.0.0.0:9090
secret: "old-secret"
tun:
  enable: false
  stack: system
  dns-hijack:
    - 8.8.8.8:53
dns:
  enable: true
  nameserver:
    - 223.5.5.5
proxies:
  - name: "HK-01"
    type: ss
    server: 1.2.3.4
    port: 443
  - name: "JP-01"
    type: vmess
    server: 5.6.7.8
    port: 443
proxy-groups:
  - name: PROXY
    type: select
    proxies:
      - HK-01
      - JP-01
rules:
  - DOMAIN-SUFFIX,google.com,PROXY
  - MATCH,DIRECT
"#;
        let settings = ClashSettings {
            mixed_port: 7897,
            allow_lan: false,
            mode: crate::model::ProxyMode::Rule,
            tun_enabled: true,
            tun_stack: "gvisor".to_owned(),
            ..ClashSettings::default()
        };

        let out = synthesize_runtime_yaml(raw, &settings, "127.0.0.1:41234", "sec-xyz");
        assert!(out.contains("mixed-port: 7897"));
        assert!(out.contains("allow-lan: false"));
        assert!(out.contains("bind-address: \"127.0.0.1\""));
        assert!(out.contains("mode: rule"));
        assert!(out.contains("external-controller: \"127.0.0.1:41234\""));
        assert!(out.contains("secret: \"sec-xyz\""));
        assert!(out.contains("  enable: true"));
        assert!(out.contains("  stack: gvisor"));

        // Conflicting old values stripped cleanly.
        assert!(!out.contains("mixed-port: 9999"));
        assert!(!out.contains("socks-port: 7891"));
        assert!(!out.contains("old-secret"));
        assert!(!out.contains("0.0.0.0:9090"));
        assert!(!out.contains("8.8.8.8:53"));

        // User sections preserved untouched.
        assert!(out.contains("dns:\n  enable: true"));
        assert!(out.contains("HK-01"));
        assert!(out.contains("JP-01"));
        assert!(out.contains("DOMAIN-SUFFIX,google.com,PROXY"));
        assert_eq!(count_yaml_proxies(raw), 2);
    }

    #[test]
    fn synthesize_runtime_yaml_prepends_custom_rules_and_merges_yaml_override() {
        let base = concat!(
            "dns:\n",
            "  enable: true\n",
            "  nameserver:\n",
            "    - 114.114.114.114\n",
            "proxies: []\n",
            "rules:\n",
            "  - MATCH,PROXY\n",
        );
        let settings = ClashSettings {
            custom_rules: vec![
                crate::model::CustomRule {
                    rule_type: "DOMAIN-SUFFIX".to_owned(),
                    payload: "corp.internal".to_owned(),
                    policy: "DIRECT".to_owned(),
                    enabled: true,
                },
                crate::model::CustomRule {
                    rule_type: "IP-CIDR".to_owned(),
                    payload: "10.0.0.0/8".to_owned(),
                    policy: "DIRECT".to_owned(),
                    enabled: true,
                },
                crate::model::CustomRule {
                    rule_type: "DOMAIN".to_owned(),
                    payload: "disabled.example".to_owned(),
                    policy: "REJECT".to_owned(),
                    enabled: false,
                },
            ],
            yaml_override: "dns:\n  enable: true\n  enhanced-mode: fake-ip\n  nameserver:\n    - 223.5.5.5\n".to_owned(),
            ..ClashSettings::default()
        };

        let out = synthesize_runtime_yaml(base, &settings, "127.0.0.1:19999", "s");
        assert!(!out.contains("114.114.114.114"));
        assert!(out.contains("enhanced-mode: fake-ip"));
        assert!(out.contains("223.5.5.5"));
        let p_custom = out.find("DOMAIN-SUFFIX,corp.internal,DIRECT").unwrap_or(usize::MAX);
        let p_cidr = out.find("IP-CIDR,10.0.0.0/8,DIRECT,no-resolve").unwrap_or(usize::MAX);
        let p_match = out.find("MATCH,PROXY").unwrap_or(0);
        assert!(p_custom < p_match);
        assert!(p_cidr < p_match);
        assert!(!out.contains("disabled.example"));
    }

    #[test]
    fn minimal_fallback_yaml_preserves_indentation_and_has_no_duplicate_top_keys() {
        let fb = generate_minimal_fallback_yaml();
        assert!(fb.contains("  - name: PROXY\n    type: select\n    proxies:\n      - DIRECT\n"));
        let top_proxies_count = fb
            .lines()
            .filter(|l| *l == "proxies: []" || *l == "proxies:")
            .count();
        assert_eq!(top_proxies_count, 1);
    }

    #[test]
    fn profile_store_crud_roundtrip_works_in_temp_dir() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let store = ProfileStore::new(dir.path().to_path_buf());
        assert!(store.list()?.is_empty());

        let yaml = "proxies:\n  - name: NodeA\n    type: ss\n  - name: NodeB\n    type: trojan\n";
        let info = SubscriptionUserInfo {
            upload: 100,
            download: 200,
            total: 1000,
            expire_unix: Some(1_800_000_000),
        };
        let saved = store.save_profile(
            None,
            "My Sub".to_owned(),
            Some("https://example.com/sub".to_owned()),
            yaml,
            Some(info),
            12,
        )?;
        assert_eq!(saved.name, "My Sub");
        assert_eq!(saved.node_count, 2);
        assert_eq!(saved.userinfo, Some(info));

        let listed = store.list()?;
        assert_eq!(listed.len(), 1);
        assert_eq!(store.read_yaml(&saved.id)?, yaml);

        store.rename_profile(&saved.id, "Renamed Sub")?;
        assert_eq!(store.list()?[0].name, "Renamed Sub");

        assert!(store.delete_profile(&saved.id)?);
        assert!(store.list()?.is_empty());
        assert!(!store.profile_yaml_path(&saved.file_name).exists());
        Ok(())
    }
}
