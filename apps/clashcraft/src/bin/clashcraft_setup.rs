//! Standalone Setup Assistant & Uninstaller (`ClashCraft-Setup.exe` / `ClashCraft-Uninstall.exe`).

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

use clashcraft_ui::installer::driver::{
    InstallerLaunchOptions, run_elevated_deploy_worker_cli, run_elevated_remove_worker_cli,
    run_installer_app, run_quiet_uninstall_cli,
};
use clashcraft_ui::installer::payload::pack_embedded_setup_exe;

fn main() -> ExitCode {
    let raw_args: Vec<OsString> = std::env::args_os().collect();
    let first_flag = raw_args.get(1).and_then(|a| a.to_str());

    if first_flag == Some("--pack-setup") {
        let (Some(stub), Some(payload), Some(out)) =
            (raw_args.get(2), raw_args.get(3), raw_args.get(4))
        else {
            eprintln!(
                "Usage: clashcraft-setup --pack-setup <stub.exe> <clashcraft.exe> <out.exe> [<mihomo.exe>]"
            );
            return ExitCode::FAILURE;
        };
        let mihomo = raw_args.get(5).map(PathBuf::from);
        return match pack_embedded_setup_exe(
            &PathBuf::from(stub),
            &PathBuf::from(payload),
            mihomo.as_deref(),
            &PathBuf::from(out),
        ) {
            Ok(_) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("ClashCraft setup packer failed: {err}");
                ExitCode::FAILURE
            }
        };
    }

    if first_flag == Some("--elevated-deploy-dir") {
        let Some(dir_os) = raw_args.get(2) else {
            return ExitCode::FAILURE;
        };
        return match run_elevated_deploy_worker_cli(&PathBuf::from(dir_os)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("ClashCraft elevated deploy failed: {err}");
                ExitCode::FAILURE
            }
        };
    }

    if first_flag == Some("--elevated-remove-dir") {
        let Some(dir_os) = raw_args.get(2) else {
            return ExitCode::FAILURE;
        };
        return match run_elevated_remove_worker_cli(&PathBuf::from(dir_os)) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("ClashCraft elevated remove failed: {err}");
                ExitCode::FAILURE
            }
        };
    }

    if first_flag == Some("--uninstall-quiet") {
        return match run_quiet_uninstall_cli() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("ClashCraft quiet uninstall failed: {err}");
                ExitCode::FAILURE
            }
        };
    }

    let opts = InstallerLaunchOptions::from_args(&raw_args);
    if let Err(err) = run_installer_app(opts) {
        eprintln!("ClashCraft Setup failed: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
