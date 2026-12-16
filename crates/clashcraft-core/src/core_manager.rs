//! `mihomo` child process lifecycle manager: free loopback port allocation, random SHA-256
//! controller secret, `-t` config validation, `CREATE_NO_WINDOW` spawning, and RAII `Drop` stop.

use std::fs::{self, File};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::api_client::ClashApiClient;
use crate::core_installer::ensure_bundled_geodata_seeded;
use crate::model::ClashSettings;
use crate::profiles::{synthesize_runtime_yaml, write_atomic_bytes};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static SECRET_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Metadata returned once a spawned `mihomo` instance responds on `GET /version`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreRunningInfo {
    pub version: String,
    pub controller_addr: String,
    pub secret: String,
    pub pid: u32,
    pub runtime_yaml_path: PathBuf,
}

/// Owns a single local `mihomo` child process and ensures clean termination on `stop()` / `Drop`.
#[derive(Default)]
pub struct ClashCoreManager {
    child: Option<Child>,
    running: Option<CoreRunningInfo>,
}

impl ClashCoreManager {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn running_info(&self) -> Option<&CoreRunningInfo> {
        self.running.as_ref()
    }

    /// Returns `true` if the child process is still alive (clears stale state if it exited).
    pub fn is_running(&mut self) -> bool {
        let Some(child) = self.child.as_mut() else {
            return false;
        };
        match child.try_wait() {
            Ok(None) => true,
            _ => {
                self.child = None;
                self.running = None;
                false
            }
        }
    }

    /// Validates a YAML configuration file using `mihomo -t -d <data_dir> -f <yaml_path>`.
    pub fn test_config(core_exe: &Path, data_dir: &Path, yaml_path: &Path) -> Result<(), String> {
        if !core_exe.is_file() {
            return Err(format!("mihomo core not found: {}", core_exe.display()));
        }
        fs::create_dir_all(data_dir).map_err(|e| format!("Create data dir: {e}"))?;
        ensure_bundled_geodata_seeded(core_exe, data_dir);
        let mut cmd = Command::new(core_exe);
        cmd.arg("-t")
            .arg("-d")
            .arg(data_dir)
            .arg("-f")
            .arg(yaml_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        apply_no_window(&mut cmd);

        let output = cmd
            .output()
            .map_err(|e| format!("Failed to launch mihomo -t: {e}"))?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let combined = format!("{stdout}\n{stderr}");
        let detail = extract_mihomo_error_summary(&combined)
            .unwrap_or_else(|| format!("mihomo -t exited with status {}", output.status));
        Err(detail)
    }

    /// Synthesizes `runtime.yaml`, seeds bundled geodata, spawns `mihomo` silently with log file
    /// redirection (preventing pipe-full deadlocks while capturing fatal startup logs), and polls
    /// `GET /version` up to 8s.
    pub fn start(
        &mut self,
        core_exe: &Path,
        data_dir: &Path,
        profile_yaml: &str,
        settings: &ClashSettings,
    ) -> Result<CoreRunningInfo, String> {
        self.stop();
        if !core_exe.is_file() {
            return Err(format!("mihomo core not found: {}", core_exe.display()));
        }
        fs::create_dir_all(data_dir).map_err(|e| format!("Create clash data dir: {e}"))?;
        ensure_bundled_geodata_seeded(core_exe, data_dir);

        let port = allocate_free_loopback_port()?;
        let controller_addr = format!("127.0.0.1:{port}");
        let secret = generate_controller_secret();
        let runtime_yaml = synthesize_runtime_yaml(profile_yaml, settings, &controller_addr, &secret);
        let runtime_yaml_path = data_dir.join("runtime.yaml");
        write_atomic_bytes(&runtime_yaml_path, runtime_yaml.as_bytes())
            .map_err(|e| format!("Write runtime.yaml: {e}"))?;

        let log_path = data_dir.join("mihomo.log");
        let (stdout_cfg, stderr_cfg) = match File::create(&log_path) {
            Ok(file) => match file.try_clone() {
                Ok(file2) => (Stdio::from(file), Stdio::from(file2)),
                Err(_) => (Stdio::from(file), Stdio::null()),
            },
            Err(_) => (Stdio::null(), Stdio::null()),
        };

        let mut cmd = Command::new(core_exe);
        cmd.arg("-d")
            .arg(data_dir)
            .arg("-f")
            .arg(&runtime_yaml_path)
            .stdin(Stdio::null())
            .stdout(stdout_cfg)
            .stderr(stderr_cfg);
        apply_no_window(&mut cmd);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn mihomo: {e}"))?;
        let pid = child.id();

        let client = ClashApiClient::new(&controller_addr, &secret)?;
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut last_err = String::new();
        while Instant::now() < deadline {
            if let Ok(Some(status)) = child.try_wait() {
                let log_text = fs::read_to_string(&log_path).unwrap_or_default();
                let detail = extract_mihomo_error_summary(&log_text)
                    .unwrap_or_else(|| format!("mihomo exited early ({status})"));
                return Err(detail);
            }
            match client.get_version() {
                Ok(version) => {
                    let info = CoreRunningInfo {
                        version,
                        controller_addr,
                        secret,
                        pid,
                        runtime_yaml_path,
                    };
                    self.child = Some(child);
                    self.running = Some(info.clone());
                    return Ok(info);
                }
                Err(err) => {
                    last_err = err;
                    thread::sleep(Duration::from_millis(80));
                }
            }
        }

        let _ = child.kill();
        let _ = child.wait();
        let log_text = fs::read_to_string(&log_path).unwrap_or_default();
        let reason = extract_mihomo_error_summary(&log_text).unwrap_or(last_err);
        Err(format!("mihomo did not become ready within 8s ({reason})"))
    }

    /// Terminates the running `mihomo` child process cleanly and reaps its exit handle.
    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.running = None;
    }
}

impl Drop for ClashCoreManager {
    fn drop(&mut self) {
        self.stop();
    }
}

fn apply_no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

fn allocate_free_loopback_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Allocate loopback port: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Read loopback port: {e}"))?
        .port();
    Ok(port)
}

fn generate_controller_secret() -> String {
    let seq = SECRET_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut hasher = Sha256::new();
    hasher.update(b"clashcraft-secret-v1:");
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(seq.to_le_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(32);
    for b in &digest[..16] {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

/// Extracts the most relevant `level=fatal` or `level=error` `msg="..."` from `mihomo` output.
fn extract_mihomo_error_summary(raw: &str) -> Option<String> {
    for needle in ["level=fatal", "level=error"] {
        for line in raw.lines().rev() {
            if line.contains(needle) {
                if let Some((_, after_msg)) = line.split_once("msg=\"") {
                    let msg = after_msg.trim_end_matches('"').replace("\\n", " ").replace("\\\"", "\"");
                    let clean = msg.trim();
                    if !clean.is_empty() {
                        return Some(clean.to_owned());
                    }
                }
                return Some(line.trim().to_owned());
            }
        }
    }
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| {
        trimmed
            .lines()
            .last()
            .unwrap_or(trimmed)
            .trim()
            .to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_port_and_unique_secrets_generate_cleanly() -> Result<(), Box<dyn std::error::Error>> {
        let p = allocate_free_loopback_port()?;
        assert!(p > 0);
        let s1 = generate_controller_secret();
        let s2 = generate_controller_secret();
        assert_eq!(s1.len(), 32);
        assert_eq!(s2.len(), 32);
        assert_ne!(s1, s2);
        Ok(())
    }

    #[test]
    fn missing_core_exe_returns_clean_error_without_panicking() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let missing = dir.path().join("nonexistent-mihomo.exe");
        let yaml = dir.path().join("test.yaml");
        fs::write(&yaml, "proxies: []\n")?;

        assert!(ClashCoreManager::test_config(&missing, dir.path(), &yaml).is_err());

        let mut mgr = ClashCoreManager::new();
        assert!(
            mgr.start(&missing, dir.path(), "proxies: []\n", &ClashSettings::default())
                .is_err()
        );
        assert!(!mgr.is_running());
        Ok(())
    }

    #[test]
    fn real_bundled_mihomo_starts_with_fallback_and_geo_rules() -> Result<(), Box<dyn std::error::Error>> {
        let ws_core = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(Path::parent)
            .map(|ws| ws.join("assets").join("core").join("mihomo.exe"));
        let Some(core_exe) = ws_core.filter(|p| p.is_file()) else {
            return Ok(());
        };

        let dir = tempfile::tempdir()?;
        let port = allocate_free_loopback_port()?;
        let settings = ClashSettings {
            mixed_port: port,
            ..ClashSettings::default()
        };

        // 1. Default zero-subscription startup (minimal fallback YAML)
        let mut mgr = ClashCoreManager::new();
        let info = mgr.start(
            &core_exe,
            dir.path(),
            crate::profiles::generate_minimal_fallback_yaml(),
            &settings,
        )?;
        assert!(mgr.is_running());
        let client = ClashApiClient::new(&info.controller_addr, &info.secret)?;
        let snap = client.get_proxies()?;
        assert!(snap.groups.iter().any(|g| g.name == "PROXY"));
        mgr.stop();
        assert!(!mgr.is_running());

        // 2. Full GEOIP + GEOSITE startup in a fresh directory (offline geodata seeding)
        let dir2 = tempfile::tempdir()?;
        let port2 = allocate_free_loopback_port()?;
        let settings2 = ClashSettings {
            mixed_port: port2,
            ..ClashSettings::default()
        };
        let geo_yaml = concat!(
            "proxies: []\n",
            "proxy-groups:\n",
            "  - name: PROXY\n",
            "    type: select\n",
            "    proxies:\n",
            "      - DIRECT\n",
            "rules:\n",
            "  - GEOSITE,github,PROXY\n",
            "  - GEOIP,CN,DIRECT\n",
            "  - MATCH,PROXY\n",
        );
        let info2 = mgr.start(&core_exe, dir2.path(), geo_yaml, &settings2)?;
        assert!(mgr.is_running());
        assert!(dir2.path().join("geoip.metadb").is_file());
        assert!(dir2.path().join("geosite.dat").is_file());
        let rules = ClashApiClient::new(&info2.controller_addr, &info2.secret)?.get_rules()?;
        assert!(rules.len() >= 3);
        mgr.stop();
        Ok(())
    }
}
