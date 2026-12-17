//! Stateful RAII System Proxy controller with automatic pre-takeover snapshot & restore fuse.
//!
//! Snapshots the user's pre-existing Windows WinINet proxy configuration ONCE before ClashCraft
//! enables system proxy takeover (never snapshotting a stale ClashCraft loopback proxy), and
//! restores that exact snapshot on `disable_and_restore()` or `Drop` so stopping the core,
//! closing ClashCraft, or upgrading over a running instance never leaves the machine offline.

use craft_win_shell::{
    SystemProxySnapshot, native_get_system_proxy, native_is_process_elevated,
    native_restore_system_proxy, native_set_system_proxy,
};

/// Returns `true` when `server` points to ClashCraft's own local loopback proxy (`127.0.0.1:<port>`
/// or `localhost:<port>`, with or without `http://` scheme).
#[must_use]
pub fn is_loopback_proxy_server(server: &str, port: u16) -> bool {
    if port == 0 {
        return false;
    }
    let s = server.trim().to_ascii_lowercase();
    let s = s.strip_prefix("http://").unwrap_or(&s);
    let s = s.strip_suffix('/').unwrap_or(s);
    let p1 = format!("127.0.0.1:{port}");
    let p2 = format!("localhost:{port}");
    if s == p1 || s == p2 {
        return true;
    }
    // Also match Windows scheme-map values such as `http=127.0.0.1:7897;https=127.0.0.1:7897`
    s.split(';').any(|part| {
        let val = part.split_once('=').map_or(part, |(_, v)| v).trim();
        let val = val.strip_prefix("http://").unwrap_or(val);
        val == p1 || val == p2
    })
}

/// Clears any stale Windows WinINet system proxy that still points to `127.0.0.1:<port>` (e.g.
/// left behind after a crash, hard kill, or installer upgrade). Leaves third-party/corporate
/// proxies untouched. Returns `Ok(true)` if a stale proxy was cleared.
pub fn clear_stale_loopback_proxy(port: u16) -> Result<bool, String> {
    if port == 0 {
        return Ok(false);
    }
    let snap = native_get_system_proxy();
    if snap.enabled && is_loopback_proxy_server(&snap.server, port) {
        native_set_system_proxy(false, "", "")?;
        return Ok(true);
    }
    Ok(false)
}

/// Queries the current live Windows WinINet proxy snapshot.
#[must_use]
pub fn get_live_system_proxy() -> SystemProxySnapshot {
    native_get_system_proxy()
}

/// RAII Windows WinINet system proxy controller owned by the Clash session.
#[derive(Debug, Default)]
pub struct SystemProxyController {
    original_snapshot: Option<SystemProxySnapshot>,
    active: bool,
    active_port: u16,
}

impl SystemProxyController {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            original_snapshot: None,
            active: false,
            active_port: 0,
        }
    }

    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    #[must_use]
    pub const fn active_port(&self) -> u16 {
        self.active_port
    }

    #[must_use]
    pub fn original_snapshot(&self) -> Option<&SystemProxySnapshot> {
        self.original_snapshot.as_ref()
    }

    /// Captures the user's pre-existing WinINet proxy once (ignoring any stale loopback entry for
    /// `port`), then sets `127.0.0.1:<port>`.
    pub fn enable(&mut self, port: u16, bypass: &str) -> Result<(), String> {
        if port == 0 {
            return Err("Invalid mixed proxy port: 0".to_owned());
        }
        if !self.active && self.original_snapshot.is_none() {
            let mut snap = native_get_system_proxy();
            // Never record our own stale loopback proxy as the "original" state to restore later.
            if snap.enabled && is_loopback_proxy_server(&snap.server, port) {
                snap.enabled = false;
                snap.server.clear();
                snap.bypass.clear();
            }
            self.original_snapshot = Some(snap);
        }
        let server = format!("127.0.0.1:{port}");
        native_set_system_proxy(true, &server, bypass)?;
        self.active = true;
        self.active_port = port;
        Ok(())
    }

    /// Restores the pre-takeover WinINet snapshot cleanly (never restoring a stale loopback entry).
    pub fn disable_and_restore(&mut self) -> Result<(), String> {
        self.disable_and_restore_for_port(self.active_port)
    }

    /// Like [`Self::disable_and_restore`], also clearing a stale `127.0.0.1:<port_hint>` even when
    /// `self.active` was `false` (for example after a crash or external `clashcraft-cli` toggle).
    pub fn disable_and_restore_for_port(&mut self, port_hint: u16) -> Result<(), String> {
        let port = if self.active_port != 0 {
            self.active_port
        } else {
            port_hint
        };
        if !self.active && self.original_snapshot.is_none() {
            let _ = clear_stale_loopback_proxy(port);
            return Ok(());
        }
        let res = if let Some(snap) = self.original_snapshot.take() {
            if snap.enabled && is_loopback_proxy_server(&snap.server, port) {
                native_set_system_proxy(false, "", "")
            } else {
                native_restore_system_proxy(&snap)
            }
        } else {
            native_set_system_proxy(false, "", "")
        };
        self.active = false;
        self.active_port = 0;
        res
    }

    /// Synchronizes `self.active` with the real Windows WinINet state without mutating the registry,
    /// avoiding repeated conflicts when Windows Settings, another VPN, or `clashcraft-cli` changes it.
    /// Returns `true` if `is_active()` changed.
    pub fn reconcile_external_state(&mut self, port: u16) -> bool {
        if port == 0 {
            return false;
        }
        let snap = native_get_system_proxy();
        let points_to_us = snap.enabled && is_loopback_proxy_server(&snap.server, port);
        if points_to_us == self.active {
            return false;
        }
        self.active = points_to_us;
        if points_to_us {
            self.active_port = port;
        } else {
            self.active_port = 0;
            // Drop stale snapshot if an external tool or user already took over / cleared the proxy.
            self.original_snapshot = None;
        }
        true
    }

    /// Queries whether the current process holds Administrator privileges (required for TUN mode).
    #[must_use]
    pub fn is_process_elevated() -> bool {
        native_is_process_elevated()
    }
}

impl Drop for SystemProxyController {
    fn drop(&mut self) {
        if self.active {
            let _ = self.disable_and_restore();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controller_defaults_inactive_and_rejects_port_zero() {
        let mut ctrl = SystemProxyController::new();
        assert!(!ctrl.is_active());
        assert_eq!(ctrl.active_port(), 0);
        assert!(ctrl.original_snapshot().is_none());
        assert!(ctrl.enable(0, "").is_err());
        assert!(!ctrl.is_active());
        assert!(ctrl.disable_and_restore().is_ok());
    }

    #[test]
    fn loopback_matcher_detects_plain_scheme_and_map_entries() {
        assert!(is_loopback_proxy_server("127.0.0.1:7897", 7897));
        assert!(is_loopback_proxy_server("http://127.0.0.1:7897/", 7897));
        assert!(is_loopback_proxy_server("localhost:7897", 7897));
        assert!(is_loopback_proxy_server("http=127.0.0.1:7897;https=127.0.0.1:7897", 7897));
        assert!(!is_loopback_proxy_server("127.0.0.1:7890", 7897));
        assert!(!is_loopback_proxy_server("corp.proxy.local:8080", 7897));
        assert!(!is_loopback_proxy_server("", 7897));
    }
}
