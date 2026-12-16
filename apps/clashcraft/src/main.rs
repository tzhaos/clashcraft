//! **ClashCraft** native desktop entrypoint.

#![cfg_attr(windows, windows_subsystem = "windows")]
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clashcraft_ui::installer::driver::{
    InstallerLaunchOptions, run_installer_app, run_quiet_uninstall_cli,
};
use clashcraft_ui::{ClashLaunchOptions, run_clashcraft_app};

fn main() -> ExitCode {
    let raw_args: Vec<OsString> = std::env::args_os().collect();
    let cli_args = raw_args.get(1..).unwrap_or(&[]);

    // Windows Service Mode (`ClashCraftTunService`) CLI subcommands for zero-UAC TUN management:
    if cli_args.iter().any(|a| a.to_str() == Some("--run-service")) {
        return match clashcraft_tray::run_windows_service_dispatcher(|stop_flag| {
            let _ = clashcraft_core::run_service_ipc_server(stop_flag);
        }) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("ClashCraft TUN Service failed: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if cli_args.iter().any(|a| a.to_str() == Some("--install-service")) {
        let Ok(exe) = std::env::current_exe() else {
            return ExitCode::FAILURE;
        };
        return match clashcraft_tray::install_and_start_tun_service(&exe) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("Install ClashCraft TUN Service failed: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if cli_args.iter().any(|a| a.to_str() == Some("--uninstall-service")) {
        return match clashcraft_tray::stop_and_uninstall_tun_service() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("Uninstall ClashCraft TUN Service failed: {err}");
                ExitCode::FAILURE
            }
        };
    }

    // Fallback uninstall support if `clashcraft.exe --uninstall` or `--uninstall-quiet` is invoked directly.
    if cli_args.iter().any(|a| a.to_str() == Some("--uninstall-quiet")) {
        return match run_quiet_uninstall_cli() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("ClashCraft quiet uninstall failed: {err}");
                ExitCode::FAILURE
            }
        };
    }
    if cli_args.iter().any(|a| a.to_str() == Some("--uninstall")) {
        let mut opts = InstallerLaunchOptions::from_args(&raw_args);
        opts.uninstall_mode = true;
        return match run_installer_app(opts) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("ClashCraft Uninstaller failed: {err}");
                ExitCode::FAILURE
            }
        };
    }

    let mut isolated = false;
    let mut start_minimized = false;
    let mut enable_tun = false;
    let mut deep_link_url: Option<String> = None;
    for arg in cli_args {
        match arg.to_str() {
            Some("--isolated") => isolated = true,
            Some("--minimized" | "--silent") => start_minimized = true,
            Some("--enable-tun") => enable_tun = true,
            Some(s)
                if s.to_ascii_lowercase().starts_with("clash://")
                    || s.to_ascii_lowercase().starts_with("mihomo://") =>
            {
                deep_link_url = Some(s.to_owned());
            }
            _ => {}
        }
    }

    // Single-instance wakeup: if an instance is already running in the tray, restore & focus it!
    // When `--enable-tun` is launched via UAC elevation, give the un-elevated instance a brief
    // moment to release the single-instance pipe before taking ownership.
    if !isolated {
        if enable_tun {
            std::thread::sleep(Duration::from_millis(450));
        } else {
            let token = deep_link_url
                .as_ref()
                .map_or_else(|| PathBuf::from("__CLASHCRAFT_SHOW__"), PathBuf::from);
            if craft_app_kit::try_forward_to_running("clashcraft", std::slice::from_ref(&token)) {
                return ExitCode::SUCCESS;
            }
        }
    }

    let opts = ClashLaunchOptions {
        isolated,
        start_minimized,
        enable_tun,
        deep_link_url,
    };
    if let Err(err) = run_clashcraft_app(opts) {
        eprintln!("ClashCraft failed to start: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
