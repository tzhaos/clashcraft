//! Authenticated loopback HTTP IPC between the non-elevated ClashCraft GUI and the optional
//! `ClashCraftTunService` Windows Service (`clashcraft.exe --run-service`) for zero-UAC TUN mode.

use std::fs;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::core_manager::{ClashCoreManager, CoreRunningInfo};
use crate::model::ClashSettings;
use crate::profiles::write_atomic_bytes;

/// Fixed loopback endpoint listened on by `ClashCraftTunService`.
pub const SERVICE_IPC_ADDR: &str = "127.0.0.1:37897";

const MAX_IPC_BODY_BYTES: usize = 8 * 1024 * 1024;

/// Shared path storing the random per-boot service bearer token (`%ProgramData%\ClashCraft\service.token`).
#[must_use]
pub fn service_token_path() -> PathBuf {
    let base = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("ClashCraft").join("service.token")
}

/// Live status payload returned by `GET /health` on `ClashCraftTunService`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceHealth {
    pub running: bool,
    pub info: Option<CoreRunningInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ServiceStartRequest {
    core_exe: PathBuf,
    data_dir: PathBuf,
    profile_yaml: String,
    settings: ClashSettings,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct ServiceApiResponse<T> {
    ok: bool,
    data: Option<T>,
    error: Option<String>,
}

fn generate_service_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0u128, |d| d.as_nanos());
    let mut h = Sha256::new();
    h.update(nanos.to_le_bytes());
    h.update(std::process::id().to_le_bytes());
    h.update(b"clashcraft-tun-service-v1");
    let digest = h.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

fn read_service_token(token_path: &Path) -> Option<String> {
    let raw = fs::read_to_string(token_path).ok()?;
    let trimmed = raw.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Runs the authenticated loopback IPC server inside `ClashCraftTunService` until `stop_flag` is set.
pub fn run_service_ipc_server(stop_flag: Arc<AtomicBool>) -> Result<(), String> {
    run_service_ipc_server_on(SERVICE_IPC_ADDR, &service_token_path(), stop_flag)
}

fn run_service_ipc_server_on(
    bind_addr: &str,
    token_path: &Path,
    stop_flag: Arc<AtomicBool>,
) -> Result<(), String> {
    let token = generate_service_token();
    write_atomic_bytes(token_path, token.as_bytes())
        .map_err(|e| format!("Write service token {}: {e}", token_path.display()))?;

    let listener =
        TcpListener::bind(bind_addr).map_err(|e| format!("Bind service IPC {bind_addr}: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("Set nonblocking IPC listener: {e}"))?;

    let mut core_mgr = ClashCoreManager::new();
    let mut running_info: Option<CoreRunningInfo> = None;

    while !stop_flag.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                handle_ipc_connection(stream, &token, &mut core_mgr, &mut running_info);
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(60));
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(120));
            }
        }
    }

    core_mgr.stop();
    let _ = fs::remove_file(token_path);
    Ok(())
}

fn handle_ipc_connection(
    mut stream: TcpStream,
    expected_token: &str,
    core_mgr: &mut ClashCoreManager,
    running_info: &mut Option<CoreRunningInfo>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let Ok((method, path, auth, body)) = read_http_request(&mut stream) else {
        let _ = write_json_response(&mut stream, 400, &ServiceApiResponse::<()> {
            ok: false,
            data: None,
            error: Some("Malformed HTTP request".to_owned()),
        });
        return;
    };

    let expected_header = format!("Bearer {expected_token}");
    if auth.as_deref() != Some(expected_header.as_str()) {
        let _ = write_json_response(&mut stream, 401, &ServiceApiResponse::<()> {
            ok: false,
            data: None,
            error: Some("Unauthorized".to_owned()),
        });
        return;
    }

    match (method.as_str(), path.as_str()) {
        ("GET", "/health") => {
            let alive = core_mgr.is_running();
            if !alive {
                *running_info = None;
            }
            let _ = write_json_response(
                &mut stream,
                200,
                &ServiceApiResponse {
                    ok: true,
                    data: Some(ServiceHealth {
                        running: alive,
                        info: running_info.clone(),
                    }),
                    error: None,
                },
            );
        }
        ("POST", "/start") => match serde_json::from_slice::<ServiceStartRequest>(&body) {
            Ok(req) => match core_mgr.start(
                &req.core_exe,
                &req.data_dir,
                &req.profile_yaml,
                &req.settings,
            ) {
                Ok(info) => {
                    *running_info = Some(info.clone());
                    let _ = write_json_response(
                        &mut stream,
                        200,
                        &ServiceApiResponse {
                            ok: true,
                            data: Some(info),
                            error: None,
                        },
                    );
                }
                Err(err) => {
                    *running_info = None;
                    let _ = write_json_response(
                        &mut stream,
                        500,
                        &ServiceApiResponse::<CoreRunningInfo> {
                            ok: false,
                            data: None,
                            error: Some(err),
                        },
                    );
                }
            },
            Err(err) => {
                let _ = write_json_response(
                    &mut stream,
                    400,
                    &ServiceApiResponse::<CoreRunningInfo> {
                        ok: false,
                        data: None,
                        error: Some(format!("Invalid start payload: {err}")),
                    },
                );
            }
        },
        ("POST", "/stop") => {
            core_mgr.stop();
            *running_info = None;
            let _ = write_json_response(
                &mut stream,
                200,
                &ServiceApiResponse {
                    ok: true,
                    data: Some(()),
                    error: None,
                },
            );
        }
        _ => {
            let _ = write_json_response(
                &mut stream,
                404,
                &ServiceApiResponse::<()> {
                    ok: false,
                    data: None,
                    error: Some("Not found".to_owned()),
                },
            );
        }
    }
}

fn read_http_request(
    stream: &mut TcpStream,
) -> Result<(String, String, Option<String>, Vec<u8>), String> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    reader
        .read_line(&mut request_line)
        .map_err(|e| format!("Read request line: {e}"))?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().ok_or("Missing method")?.to_owned();
    let path = parts.next().ok_or("Missing path")?.to_owned();

    let mut content_length = 0usize;
    let mut auth = None;
    loop {
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .map_err(|e| format!("Read header: {e}"))?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "content-length" {
                content_length = val.parse::<usize>().unwrap_or(0);
            } else if key == "authorization" {
                auth = Some(val.to_owned());
            }
        }
    }

    if content_length > MAX_IPC_BODY_BYTES {
        return Err("Request body exceeds maximum IPC size".to_owned());
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader
            .read_exact(&mut body)
            .map_err(|e| format!("Read body: {e}"))?;
    }
    Ok((method, path, auth, body))
}

fn write_json_response<T: Serialize>(
    stream: &mut TcpStream,
    status: u16,
    payload: &T,
) -> Result<(), String> {
    let body = serde_json::to_vec(payload).map_err(|e| format!("Serialize IPC response: {e}"))?;
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(&body))
        .and_then(|()| stream.flush())
        .map_err(|e| format!("Write IPC response: {e}"))
}

fn service_agent(timeout_ms: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_millis(timeout_ms)))
        .build()
        .into()
}

/// Probes whether `ClashCraftTunService` is running locally and accepts our authenticated token.
#[must_use]
pub fn client_probe_service() -> Option<ServiceHealth> {
    client_probe_service_on(SERVICE_IPC_ADDR, &service_token_path())
}

fn client_probe_service_on(addr: &str, token_path: &Path) -> Option<ServiceHealth> {
    let token = read_service_token(token_path)?;
    let agent = service_agent(450);
    let url = format!("http://{addr}/health");
    let mut resp = agent
        .get(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .call()
        .ok()?;
    if resp.status().as_u16() != 200 {
        return None;
    }
    let body = resp.body_mut().read_to_string().ok()?;
    let parsed: ServiceApiResponse<ServiceHealth> = serde_json::from_str(&body).ok()?;
    if parsed.ok { parsed.data } else { None }
}

/// Asks `ClashCraftTunService` to start `mihomo.exe` with elevated privileges (zero UAC).
pub fn client_service_start_core(
    core_exe: &Path,
    data_dir: &Path,
    profile_yaml: &str,
    settings: &ClashSettings,
) -> Result<CoreRunningInfo, String> {
    client_service_start_core_on(
        SERVICE_IPC_ADDR,
        &service_token_path(),
        core_exe,
        data_dir,
        profile_yaml,
        settings,
    )
}

fn client_service_start_core_on(
    addr: &str,
    token_path: &Path,
    core_exe: &Path,
    data_dir: &Path,
    profile_yaml: &str,
    settings: &ClashSettings,
) -> Result<CoreRunningInfo, String> {
    let token =
        read_service_token(token_path).ok_or_else(|| "TUN service token not found".to_owned())?;
    let agent = service_agent(12_000);
    let url = format!("http://{addr}/start");
    let payload = serde_json::to_vec(&ServiceStartRequest {
        core_exe: core_exe.to_path_buf(),
        data_dir: data_dir.to_path_buf(),
        profile_yaml: profile_yaml.to_owned(),
        settings: settings.clone(),
    })
    .map_err(|e| format!("Serialize start request: {e}"))?;

    let mut resp = agent
        .post(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .send(payload.as_slice())
        .map_err(|e| format!("Service IPC /start failed: {e}"))?;
    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Read service IPC response: {e}"))?;
    let parsed: ServiceApiResponse<CoreRunningInfo> =
        serde_json::from_str(&body).map_err(|e| format!("Parse service IPC response: {e}"))?;
    if parsed.ok
        && let Some(info) = parsed.data
    {
        Ok(info)
    } else {
        Err(parsed
            .error
            .unwrap_or_else(|| "Service failed to start core".to_owned()))
    }
}

/// Asks `ClashCraftTunService` to stop the managed `mihomo.exe` child process cleanly.
pub fn client_service_stop_core() -> Result<(), String> {
    client_service_stop_core_on(SERVICE_IPC_ADDR, &service_token_path())
}

fn client_service_stop_core_on(addr: &str, token_path: &Path) -> Result<(), String> {
    let token =
        read_service_token(token_path).ok_or_else(|| "TUN service token not found".to_owned())?;
    let agent = service_agent(2_500);
    let url = format!("http://{addr}/stop");
    let _ = agent
        .post(&url)
        .header("Authorization", &format!("Bearer {token}"))
        .send_empty()
        .map_err(|e| format!("Service IPC /stop failed: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_ipc_roundtrips_health_rejects_bad_token_and_stops_cleanly()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let token_path = dir.path().join("service.token");
        let probe = TcpListener::bind("127.0.0.1:0")?;
        let port = probe.local_addr()?.port();
        drop(probe);
        let addr = format!("127.0.0.1:{port}");

        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = Arc::clone(&stop);
        let addr_bg = addr.clone();
        let tok_bg = token_path.clone();
        let server = std::thread::spawn(move || {
            let _ = run_service_ipc_server_on(&addr_bg, &tok_bg, stop_bg);
        });

        let mut health = None;
        for _ in 0..30 {
            if let Some(h) = client_probe_service_on(&addr, &token_path) {
                health = Some(h);
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        assert_eq!(
            health,
            Some(ServiceHealth {
                running: false,
                info: None
            })
        );

        // Wrong token must be rejected with 401
        let bad_resp = service_agent(1000)
            .get(&format!("http://{addr}/health"))
            .header("Authorization", "Bearer wrong-token")
            .call()?;
        assert_eq!(bad_resp.status().as_u16(), 401);

        client_service_stop_core_on(&addr, &token_path)?;
        stop.store(true, Ordering::Release);
        let _ = server.join();
        Ok(())
    }
}
