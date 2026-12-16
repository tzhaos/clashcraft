//! Stateful RAII System Proxy controller with automatic pre-takeover snapshot & restore fuse.
//!
//! Snapshots the user's pre-existing Windows WinINet proxy configuration ONCE before FileCraft
//! enables system proxy takeover, and restores that exact snapshot on `disable_and_restore()` or
//! `Drop` so stopping the core or closing FileCraft never leaves the machine without internet.

use craft_win_shell::{
    SystemProxySnapshot, native_get_system_proxy, native_is_process_elevated,
    native_restore_system_proxy, native_set_system_proxy,
};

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

    /// Captures the user's pre-existing WinINet proxy once, then sets `127.0.0.1:<port>`.
    pub fn enable(&mut self, port: u16, bypass: &str) -> Result<(), String> {
        if port == 0 {
            return Err("Invalid mixed proxy port: 0".to_owned());
        }
        if !self.active && self.original_snapshot.is_none() {
            self.original_snapshot = Some(native_get_system_proxy());
        }
        let server = format!("127.0.0.1:{port}");
        native_set_system_proxy(true, &server, bypass)?;
        self.active = true;
        self.active_port = port;
        Ok(())
    }

    /// Restores the pre-takeover WinINet snapshot cleanly (or disables proxy if none was captured).
    pub fn disable_and_restore(&mut self) -> Result<(), String> {
        if !self.active && self.original_snapshot.is_none() {
            return Ok(());
        }
        let res = if let Some(snap) = self.original_snapshot.take() {
            native_restore_system_proxy(&snap)
        } else {
            native_set_system_proxy(false, "", "")
        };
        self.active = false;
        self.active_port = 0;
        res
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
}
