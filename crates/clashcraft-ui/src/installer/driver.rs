//! Background direct-EXE installation/uninstallation controller and native `eframe` window host
//! for **`ClashCraft-Setup.exe`** (`#![forbid(unsafe_code)]`, zero `msiexec` required).

use std::ffi::OsString;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use clashcraft_core::default_clash_data_dir;
use craft_win_shell::{
    native_create_shortcut_lnk, native_delete_registry_key, native_desktop_dir,
    native_enumerate_all_processes_in_dir, native_enumerate_uninstall_apps, native_is_elevated,
    native_local_programs_dir, native_local_time_from_unix, native_shell_execute,
    native_shell_execute_wait, native_start_menu_programs_dir, native_terminate_pid,
    request_graceful_close_pid, wait_for_pids_exit,
};
use egui::{Context, ViewportBuilder, ViewportCommand};

use super::payload::{
    SetupPayloadSource, UNINSTALLER_EXE_NAME, deploy_clean_uninstaller_stub,
    deploy_verified_exe_to_dir, normalize_install_target_dir, resolve_setup_payload,
};
use super::{InstallerAction, show_installer_view};
use crate::fonts::{apply_crisp_text_options, ensure_fonts_installed};
use crate::icons::decode_embedded_app_icon;
use crate::xcode_theme::XcodeTheme;

pub const SETUP_WINDOW_SIZE: [f32; 2] = [564.0, 328.0];
pub const UNINSTALL_WINDOW_SIZE: [f32; 2] = [564.0, 248.0];

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const HKCU_UNINSTALL_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\ClashCraft";
const SHORTCUT_FILE_NAME: &str = "ClashCraft.lnk";
const ELEVATED_CANCELED_EXIT_CODE: u32 = 1223;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedInstall {
    pub display_version: String,
    pub install_location: Option<PathBuf>,
}

#[derive(Clone, Debug, Default)]
pub struct InstallerLaunchOptions {
    pub payload_override: Option<PathBuf>,
    pub initial_install_dir: Option<PathBuf>,
    pub uninstall_mode: bool,
    pub auto_update: bool,
    pub portable_update: bool,
    pub isolated: bool,
}

impl InstallerLaunchOptions {
    #[must_use]
    pub fn from_args(args: &[OsString]) -> Self {
        let mut opts = Self {
            uninstall_mode: is_running_as_uninstaller_binary(args.first()),
            ..Self::default()
        };
        let mut idx = 1usize;
        while idx < args.len() {
            let Some(s) = args[idx].to_str() else {
                idx += 1;
                continue;
            };
            match s {
                "--uninstall" => opts.uninstall_mode = true,
                "--auto-update" => opts.auto_update = true,
                "--portable-update" => opts.portable_update = true,
                "--isolated" => opts.isolated = true,
                "--exe" | "--payload" => {
                    if let Some(next) = args.get(idx + 1) {
                        opts.payload_override = Some(PathBuf::from(next));
                        idx += 1;
                    }
                }
                "--install-dir" => {
                    if let Some(next) = args.get(idx + 1) {
                        opts.initial_install_dir = Some(PathBuf::from(next));
                        idx += 1;
                    }
                }
                _ => {}
            }
            idx += 1;
        }
        opts
    }
}

fn is_running_as_uninstaller_binary(arg0: Option<&OsString>) -> bool {
    let check = |p: &Path| {
        p.file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|stem| stem.to_ascii_lowercase().contains("uninstall"))
    };
    if let Ok(cur) = std::env::current_exe()
        && check(&cur)
    {
        return true;
    }
    arg0.map(Path::new).is_some_and(check)
}

#[derive(Clone, Debug, PartialEq)]
pub enum InstallerStage {
    Ready,
    UninstallConfirm,
    Executing {
        is_uninstall: bool,
        phase_key: &'static str,
        progress: f32,
    },
    Completed {
        is_uninstall: bool,
        cleaned_user_data: bool,
    },
    Failed {
        is_uninstall: bool,
        message: String,
    },
}

enum WorkerMsg {
    FolderPicked(PathBuf),
    Phase {
        phase_key: &'static str,
        progress: f32,
    },
    Finished {
        is_uninstall: bool,
        result: Result<bool, String>,
    },
}

pub struct InstallerSession {
    pub stage: InstallerStage,
    pub detected: Option<DetectedInstall>,
    pub payload_source: Result<SetupPayloadSource, String>,
    pub install_dir_input: String,
    pub create_desktop_shortcut: bool,
    pub launch_at_signin: bool,
    pub install_tun_service: bool,
    pub register_clash_scheme: bool,
    pub launch_on_finish: bool,
    pub remove_user_data: bool,
    pub browse_pending: bool,
    pub auto_update: bool,
    pub portable_update: bool,
    pub isolated: bool,
    auto_started: bool,
    tx: Sender<WorkerMsg>,
    rx: Receiver<WorkerMsg>,
}

impl InstallerSession {
    #[must_use]
    pub fn new(opts: InstallerLaunchOptions) -> Self {
        let detected = if opts.isolated {
            None
        } else {
            detect_existing_clashcraft_install()
        };
        let payload_source = if opts.isolated && opts.payload_override.is_none() {
            Ok(SetupPayloadSource::ExternalFile(PathBuf::from(
                "ClashCraft.exe",
            )))
        } else {
            resolve_setup_payload(opts.payload_override.as_deref())
        };

        let default_dir = opts
            .initial_install_dir
            .or_else(|| detected.as_ref().and_then(|d| d.install_location.clone()))
            .unwrap_or_else(default_per_user_install_dir);

        let stage = if opts.uninstall_mode {
            InstallerStage::UninstallConfirm
        } else {
            InstallerStage::Ready
        };
        let (tx, rx) = mpsc::channel();
        Self {
            stage,
            detected,
            payload_source,
            install_dir_input: default_dir.to_string_lossy().into_owned(),
            create_desktop_shortcut: true,
            launch_at_signin: !opts.isolated && clashcraft_tray::is_autostart_enabled(),
            install_tun_service: true,
            register_clash_scheme: true,
            launch_on_finish: true,
            remove_user_data: false,
            browse_pending: false,
            auto_update: opts.auto_update && !opts.uninstall_mode,
            portable_update: opts.portable_update,
            isolated: opts.isolated,
            auto_started: false,
            tx,
            rx,
        }
    }

    pub fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::FolderPicked(dir) => {
                    self.browse_pending = false;
                    let target = if dir
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case("ClashCraft"))
                    {
                        dir
                    } else {
                        dir.join("ClashCraft")
                    };
                    self.install_dir_input = target.to_string_lossy().into_owned();
                }
                WorkerMsg::Phase {
                    phase_key,
                    progress,
                } => {
                    if let InstallerStage::Executing {
                        phase_key: ref mut pk,
                        progress: ref mut pr,
                        ..
                    } = self.stage
                    {
                        *pk = phase_key;
                        *pr = progress;
                    }
                }
                WorkerMsg::Finished {
                    is_uninstall,
                    result,
                } => match result {
                    Ok(cleaned_user_data) => {
                        self.stage = InstallerStage::Completed {
                            is_uninstall,
                            cleaned_user_data,
                        };
                    }
                    Err(message) => {
                        self.stage = InstallerStage::Failed {
                            is_uninstall,
                            message,
                        };
                    }
                },
            }
        }
    }

    pub fn handle_action(&mut self, action: InstallerAction, ctx: &Context) -> bool {
        match action {
            InstallerAction::None => false,
            InstallerAction::BrowseInstallDir => {
                if self.browse_pending || self.isolated {
                    return false;
                }
                self.browse_pending = true;
                let tx = self.tx.clone();
                let ctx_cl = ctx.clone();
                let start = PathBuf::from(self.install_dir_input.trim());
                thread::spawn(move || {
                    let mut dlg = rfd::FileDialog::new();
                    if start.is_dir() {
                        dlg = dlg.set_directory(&start);
                    } else if let Some(p) = start.parent()
                        && p.is_dir()
                    {
                        dlg = dlg.set_directory(p);
                    }
                    if let Some(folder) = dlg.pick_folder() {
                        let _ = tx.send(WorkerMsg::FolderPicked(folder));
                    }
                    ctx_cl.request_repaint();
                });
                false
            }
            InstallerAction::StartInstall => {
                self.begin_install(ctx);
                false
            }
            InstallerAction::StartUninstall => {
                self.begin_uninstall(ctx);
                false
            }
            InstallerAction::Retry => {
                self.stage = if matches!(
                    self.stage,
                    InstallerStage::Failed {
                        is_uninstall: true,
                        ..
                    }
                ) {
                    InstallerStage::UninstallConfirm
                } else {
                    InstallerStage::Ready
                };
                false
            }
            InstallerAction::Finish { launch_app } => {
                if launch_app && !self.isolated {
                    self.spawn_installed_clashcraft();
                }
                true
            }
            InstallerAction::CloseWindow => {
                !matches!(self.stage, InstallerStage::Executing { .. })
            }
        }
    }

    fn begin_install(&mut self, ctx: &Context) {
        let source = match &self.payload_source {
            Ok(s) => s.clone(),
            Err(err) => {
                self.stage = InstallerStage::Failed {
                    is_uninstall: false,
                    message: err.clone(),
                };
                return;
            }
        };
        let target_dir = normalize_install_target_dir(&self.install_dir_input);
        if target_dir.as_os_str().is_empty() {
            self.stage = InstallerStage::Failed {
                is_uninstall: false,
                message: "Installation folder cannot be empty.".to_owned(),
            };
            return;
        }
        self.install_dir_input = target_dir.to_string_lossy().into_owned();
        if self.isolated {
            self.stage = InstallerStage::Completed {
                is_uninstall: false,
                cleaned_user_data: false,
            };
            return;
        }

        self.stage = InstallerStage::Executing {
            is_uninstall: false,
            phase_key: "Verifying package integrity...",
            progress: 0.08,
        };
        let flags = InstallFlags {
            create_desktop: self.create_desktop_shortcut,
            launch_at_signin: self.launch_at_signin,
            install_tun_service: self.install_tun_service,
            register_clash_scheme: self.register_clash_scheme,
            portable_update: self.portable_update,
        };
        let tx = self.tx.clone();
        let ctx_cl = ctx.clone();
        thread::spawn(move || {
            let res = run_direct_install_job(&source, &target_dir, flags, &tx, &ctx_cl)
                .map(|()| false);
            let _ = tx.send(WorkerMsg::Finished {
                is_uninstall: false,
                result: res,
            });
            ctx_cl.request_repaint();
        });
    }

    fn begin_uninstall(&mut self, ctx: &Context) {
        if self.isolated {
            self.stage = InstallerStage::Completed {
                is_uninstall: true,
                cleaned_user_data: self.remove_user_data,
            };
            return;
        }
        let entry = self.detected.clone().unwrap_or_else(|| DetectedInstall {
            display_version: env!("CARGO_PKG_VERSION").to_owned(),
            install_location: std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(Path::to_path_buf)),
        });
        let remove_data = self.remove_user_data;
        self.stage = InstallerStage::Executing {
            is_uninstall: true,
            phase_key: "Closing running ClashCraft instances...",
            progress: 0.12,
        };
        let tx = self.tx.clone();
        let ctx_cl = ctx.clone();
        thread::spawn(move || {
            let res = run_direct_uninstall_job(&entry, remove_data, Some((&tx, &ctx_cl)));
            let _ = tx.send(WorkerMsg::Finished {
                is_uninstall: true,
                result: res,
            });
            ctx_cl.request_repaint();
        });
    }

    fn spawn_installed_clashcraft(&self) {
        let dir = normalize_install_target_dir(&self.install_dir_input);
        let candidate = dir.join("clashcraft.exe");
        if candidate.is_file() {
            let exe_s = candidate.to_string_lossy().into_owned();
            let dir_s = dir.to_string_lossy().into_owned();
            let _ = native_shell_execute("open", &exe_s, None, Some(&dir_s));
        }
    }
}

fn default_per_user_install_dir() -> PathBuf {
    native_local_programs_dir()
        .or_else(|| dirs::data_local_dir().map(|d| d.join("Programs")))
        .unwrap_or_else(|| PathBuf::from(r"C:\ClashCraft"))
        .join("ClashCraft")
}

pub fn detect_existing_clashcraft_install() -> Option<DetectedInstall> {
    for raw in native_enumerate_uninstall_apps() {
        let leaf = raw
            .registry_subkey
            .rsplit('\\')
            .next()
            .unwrap_or(&raw.registry_subkey);
        if raw.display_name.trim().eq_ignore_ascii_case("ClashCraft")
            || leaf.eq_ignore_ascii_case("ClashCraft")
        {
            let loc = raw.install_location;
            let ver = if raw.display_version.trim().is_empty() {
                env!("CARGO_PKG_VERSION").to_owned()
            } else {
                raw.display_version.trim().to_owned()
            };
            return Some(DetectedInstall {
                display_version: ver,
                install_location: loc,
            });
        }
    }
    let fallback = default_per_user_install_dir();
    if fallback.join("clashcraft.exe").is_file() {
        return Some(DetectedInstall {
            display_version: env!("CARGO_PKG_VERSION").to_owned(),
            install_location: Some(fallback),
        });
    }
    None
}

fn emit_phase(
    notify: Option<(&Sender<WorkerMsg>, &Context)>,
    phase_key: &'static str,
    progress: f32,
) {
    if let Some((tx, ctx)) = notify {
        let _ = tx.send(WorkerMsg::Phase {
            phase_key,
            progress,
        });
        ctx.request_repaint();
    }
}

fn probe_dir_writable(dir: &Path) -> bool {
    let mut cur = Some(dir);
    while let Some(p) = cur {
        if p.exists() {
            if !p.is_dir() {
                return false;
            }
            let probe = p.join(format!(".clashcraft_write_probe_{}", std::process::id()));
            return match fs::write(&probe, b"ok") {
                Ok(()) => {
                    let _ = fs::remove_file(&probe);
                    true
                }
                Err(_) => false,
            };
        }
        cur = p.parent();
    }
    false
}

fn terminate_processes_in_dir(dir: &Path) {
    if !dir.is_dir() {
        return;
    }
    let self_pid = std::process::id();
    let pids: Vec<u32> = native_enumerate_all_processes_in_dir(dir, self_pid)
        .into_iter()
        .map(|p| p.pid)
        .filter(|&pid| pid != self_pid)
        .collect();
    if pids.is_empty() {
        return;
    }
    for &pid in &pids {
        let _ = request_graceful_close_pid(pid);
    }
    let remaining = wait_for_pids_exit(&pids, Duration::from_millis(900));
    if !remaining.is_empty() {
        for &pid in &remaining {
            let _ = native_terminate_pid(pid);
        }
        let _ = wait_for_pids_exit(&remaining, Duration::from_millis(900));
    }
}

fn clear_user_stale_proxy_state() {
    let data_dir = default_clash_data_dir();
    let settings = clashcraft_core::load_settings_from_dir(&data_dir);
    let _ = clashcraft_core::clear_stale_loopback_proxy(settings.mixed_port);
    if settings.mixed_port != 7897 {
        let _ = clashcraft_core::clear_stale_loopback_proxy(7897);
    }
    let _ = clashcraft_core::clear_runtime_state(&data_dir);
}

fn gracefully_stop_running_instances(target_dir: &Path) {
    // 1. Ask any running ClashCraft GUI instance (even hidden in tray or in another folder)
    //    to exit cleanly via IPC so `shutdown_and_restore()` restores the Windows system proxy
    //    and stops `mihomo.exe` without leaving the user offline.
    let quit_tok = PathBuf::from("__CLASHCRAFT_QUIT__");
    let signaled = craft_app_kit::try_forward_to_running("clashcraft", &[quit_tok]);
    let _ = clashcraft_core::client_service_stop_core();
    if signaled && target_dir.is_dir() {
        // Also post a WM_CLOSE nudge to wake a hidden (SW_HIDE) eframe message loop so it drains
        // `__CLASHCRAFT_QUIT__` immediately and runs `shutdown_and_restore()` cleanly.
        let self_pid = std::process::id();
        for p in native_enumerate_all_processes_in_dir(target_dir, self_pid) {
            if p.pid != self_pid {
                let _ = request_graceful_close_pid(p.pid);
            }
        }
        for _ in 0..25 {
            if native_enumerate_all_processes_in_dir(target_dir, self_pid)
                .into_iter()
                .all(|p| p.pid == self_pid)
            {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    terminate_processes_in_dir(target_dir);
    // Also stop any stray `mihomo.exe` running from `%LOCALAPPDATA%\ClashCraft` (custom/managed core)
    // so two kernel processes never compete for `mixed-port`.
    let data_dir = default_clash_data_dir();
    if !data_dir
        .to_string_lossy()
        .eq_ignore_ascii_case(&target_dir.to_string_lossy())
    {
        terminate_processes_in_dir(&data_dir);
    }

    // 2. Safety fuse: if a prior instance was hard-killed or crashed with WinINet proxy still
    //    pointing at ClashCraft's loopback port, clear it immediately so Windows stays online.
    clear_user_stale_proxy_state();
}

#[derive(Clone, Copy)]
struct InstallFlags {
    create_desktop: bool,
    launch_at_signin: bool,
    install_tun_service: bool,
    register_clash_scheme: bool,
    portable_update: bool,
}

fn run_direct_install_job(
    source: &SetupPayloadSource,
    target_dir: &Path,
    flags: InstallFlags,
    tx: &Sender<WorkerMsg>,
    ctx: &Context,
) -> Result<(), String> {
    let notify = Some((tx, ctx));
    emit_phase(notify, "Closing running ClashCraft instances...", 0.22);
    gracefully_stop_running_instances(target_dir);

    let needs_elevated = !probe_dir_writable(target_dir) && !native_is_elevated();
    emit_phase(notify, "Deploying ClashCraft binaries...", 0.48);

    let (installed_exe, installed_size) = if needs_elevated {
        let size = invoke_elevated_deploy_worker(target_dir)?;
        (target_dir.join("clashcraft.exe"), size)
    } else {
        let pair = deploy_verified_exe_to_dir(source, target_dir)?;
        if !flags.portable_update
            && let Ok(cur_exe) = std::env::current_exe()
        {
            let _ = deploy_clean_uninstaller_stub(&cur_exe, target_dir);
        }
        pair
    };
    // Run inside the interactive (un-elevated) user session after deployment completes so if an
    // elevated worker terminated an old `Program Files` instance, this user's HKCU WinINet proxy
    // is guaranteed clean before launching the upgraded binary.
    clear_user_stale_proxy_state();
    if flags.portable_update {
        emit_phase(notify, "Deploying ClashCraft binaries...", 0.96);
        return Ok(());
    }
    let uninst_exe = target_dir.join(UNINSTALLER_EXE_NAME);

    emit_phase(
        notify,
        "Creating shortcuts and system registration...",
        0.80,
    );
    create_install_shortcuts(&installed_exe, target_dir, flags.create_desktop);
    register_windows_uninstall(&installed_exe, &uninst_exe, target_dir, installed_size);
    let _ = clashcraft_tray::set_autostart_enabled(&installed_exe, flags.launch_at_signin, false);
    if flags.register_clash_scheme {
        let _ = clashcraft_tray::set_clash_scheme_registered(&installed_exe, true);
    }
    if flags.install_tun_service && native_is_elevated() {
        let _ = clashcraft_tray::install_and_start_tun_service(&installed_exe);
    }

    emit_phase(
        notify,
        "Creating shortcuts and system registration...",
        0.96,
    );
    Ok(())
}

fn invoke_elevated_deploy_worker(target_dir: &Path) -> Result<u64, String> {
    let cur_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_s = cur_exe.to_string_lossy().into_owned();
    let dir_clean = target_dir.to_string_lossy().replace('"', "");
    let args = format!("--elevated-deploy-dir \"{dir_clean}\"");
    let code = native_shell_execute_wait("runas", &exe_s, Some(&args), None)
        .map_err(|_| "Administrator permission is required for the selected folder.".to_owned())?;
    if code == ELEVATED_CANCELED_EXIT_CODE {
        return Err("Installation was canceled.".to_owned());
    }
    if code != 0 {
        return Err(format!("Elevated deployment failed (code {code})."));
    }
    Ok(fs::metadata(target_dir.join("clashcraft.exe")).map_or(0, |m| m.len()))
}

pub fn run_elevated_deploy_worker_cli(target_dir: &Path) -> Result<(), String> {
    let normalized = normalize_install_target_dir(&target_dir.to_string_lossy());
    if normalized.as_os_str().is_empty() {
        return Err("Empty installation directory".to_owned());
    }
    gracefully_stop_running_instances(&normalized);
    let source = resolve_setup_payload(None)?;
    let _ = deploy_verified_exe_to_dir(&source, &normalized)?;
    if let Ok(cur_exe) = std::env::current_exe() {
        let _ = deploy_clean_uninstaller_stub(&cur_exe, &normalized);
    }
    Ok(())
}

pub fn run_elevated_remove_worker_cli(target_dir: &Path) -> Result<(), String> {
    if !is_safe_to_delete_clashcraft_dir(target_dir) {
        return Ok(());
    }
    gracefully_stop_running_instances(target_dir);
    remove_install_dir_files(target_dir);
    Ok(())
}

pub fn run_quiet_uninstall_cli() -> Result<(), String> {
    let Some(entry) = detect_existing_clashcraft_install() else {
        return Ok(());
    };
    run_direct_uninstall_job(&entry, false, None).map(|_| ())
}

fn create_install_shortcuts(installed_exe: &Path, work_dir: &Path, create_desktop: bool) {
    if let Some(programs) = native_start_menu_programs_dir() {
        let _ = fs::create_dir_all(&programs);
        let start_lnk = programs.join(SHORTCUT_FILE_NAME);
        let _ = native_create_shortcut_lnk(&start_lnk, installed_exe, work_dir, None, "ClashCraft");
    }
    if let Some(desktop) = native_desktop_dir() {
        let desk_lnk = desktop.join(SHORTCUT_FILE_NAME);
        if create_desktop {
            let _ =
                native_create_shortcut_lnk(&desk_lnk, installed_exe, work_dir, None, "ClashCraft");
        } else if desk_lnk.is_file() {
            let _ = fs::remove_file(desk_lnk);
        }
    }
}

fn register_windows_uninstall(
    installed_exe: &Path,
    uninst_exe: &Path,
    install_dir: &Path,
    exe_size_bytes: u64,
) {
    let version = env!("CARGO_PKG_VERSION");
    let dir_s = install_dir.to_string_lossy().into_owned();
    let icon_s = format!("{},0", installed_exe.display());
    let uninst_target = if uninst_exe.is_file() {
        uninst_exe
    } else {
        installed_exe
    };
    let uninst_cmd = format!("\"{}\" --uninstall", uninst_target.display());
    let quiet_cmd = format!("\"{}\" --uninstall-quiet", uninst_target.display());
    let size_kb = (exe_size_bytes / 1024).max(1024).to_string();
    let ymd = current_yyyymmdd();

    let _ = set_hkcu_uninstall_reg("DisplayName", "REG_SZ", "ClashCraft");
    let _ = set_hkcu_uninstall_reg("DisplayVersion", "REG_SZ", version);
    let _ = set_hkcu_uninstall_reg("Publisher", "REG_SZ", "XCraft");
    let _ = set_hkcu_uninstall_reg("InstallLocation", "REG_SZ", &dir_s);
    let _ = set_hkcu_uninstall_reg("DisplayIcon", "REG_SZ", &icon_s);
    let _ = set_hkcu_uninstall_reg("UninstallString", "REG_SZ", &uninst_cmd);
    let _ = set_hkcu_uninstall_reg("QuietUninstallString", "REG_SZ", &quiet_cmd);
    let _ = set_hkcu_uninstall_reg("EstimatedSize", "REG_DWORD", &size_kb);
    let _ = set_hkcu_uninstall_reg("NoModify", "REG_DWORD", "1");
    let _ = set_hkcu_uninstall_reg("NoRepair", "REG_DWORD", "1");
    if !ymd.is_empty() {
        let _ = set_hkcu_uninstall_reg("InstallDate", "REG_SZ", &ymd);
    }
}

fn set_hkcu_uninstall_reg(name: &str, reg_type: &str, data: &str) -> bool {
    Command::new("reg.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args([
            "add",
            HKCU_UNINSTALL_KEY,
            "/v",
            name,
            "/t",
            reg_type,
            "/d",
            data,
            "/f",
        ])
        .status()
        .is_ok_and(|s| s.success())
}

fn remove_windows_uninstall_registration() {
    for raw in native_enumerate_uninstall_apps() {
        let leaf = raw
            .registry_subkey
            .rsplit('\\')
            .next()
            .unwrap_or(&raw.registry_subkey);
        if !raw.windows_installer && leaf.eq_ignore_ascii_case("ClashCraft") {
            let _ = native_delete_registry_key(raw.hive, raw.view, &raw.registry_subkey);
        }
    }
    let _ = Command::new("reg.exe")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["delete", HKCU_UNINSTALL_KEY, "/f"])
        .status();
}

fn run_direct_uninstall_job(
    entry: &DetectedInstall,
    remove_user_data: bool,
    notify: Option<(&Sender<WorkerMsg>, &Context)>,
) -> Result<bool, String> {
    if let Some(ref dir) = entry.install_location {
        gracefully_stop_running_instances(dir);
    }
    // Also stop any running mihomo.exe inside `%LOCALAPPDATA%\ClashCraft`
    let data_dir = default_clash_data_dir();
    gracefully_stop_running_instances(&data_dir);

    emit_phase(
        notify,
        "Creating shortcuts and system registration...",
        0.50,
    );
    let _ = clashcraft_tray::set_autostart_enabled(Path::new("clashcraft.exe"), false, false);
    remove_shortcuts();
    remove_windows_uninstall_registration();

    if let Some(ref dir) = entry.install_location
        && dir.exists()
        && is_safe_to_delete_clashcraft_dir(dir)
    {
        if !probe_dir_writable(dir) && !native_is_elevated() {
            if let Ok(cur_exe) = std::env::current_exe() {
                let exe_s = cur_exe.to_string_lossy().into_owned();
                let dir_clean = dir.to_string_lossy().replace('"', "");
                let args = format!("--elevated-remove-dir \"{dir_clean}\"");
                let _ = native_shell_execute_wait("runas", &exe_s, Some(&args), None);
            }
        } else {
            remove_install_dir_files(dir);
        }
    }
    clear_user_stale_proxy_state();

    let mut cleaned_data = false;
    if remove_user_data && data_dir.is_dir() && is_safe_to_delete_clashcraft_dir(&data_dir) {
        cleaned_data = fs::remove_dir_all(&data_dir).is_ok();
    }
    Ok(cleaned_data)
}

fn remove_shortcuts() {
    if let Some(programs) = native_start_menu_programs_dir() {
        let _ = fs::remove_file(programs.join(SHORTCUT_FILE_NAME));
    }
    if let Some(desktop) = native_desktop_dir() {
        let _ = fs::remove_file(desktop.join(SHORTCUT_FILE_NAME));
    }
}

fn is_safe_to_delete_clashcraft_dir(dir: &Path) -> bool {
    let mut depth = 0usize;
    for comp in dir.components() {
        if matches!(comp, std::path::Component::Normal(_)) {
            depth += 1;
        }
    }
    if depth < 2 {
        return false;
    }
    let leaf = dir.file_name().and_then(|s| s.to_str()).unwrap_or("");
    leaf.to_ascii_lowercase().contains("clashcraft")
        || dir.join("clashcraft.exe").is_file()
        || dir.join(UNINSTALLER_EXE_NAME).is_file()
}

fn remove_install_dir_files(dir: &Path) {
    if !is_safe_to_delete_clashcraft_dir(dir) || !dir.is_dir() {
        return;
    }
    let cur_exe = std::env::current_exe().ok();
    let running_inside = cur_exe.as_ref().is_some_and(|exe| {
        exe.parent().is_some_and(|p| {
            p.to_string_lossy()
                .eq_ignore_ascii_case(&dir.to_string_lossy())
        })
    });

    if !running_inside {
        let _ = fs::remove_dir_all(dir);
        return;
    }

    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if cur_exe.as_ref().is_some_and(|exe| {
                exe.to_string_lossy()
                    .eq_ignore_ascii_case(&p.to_string_lossy())
            }) {
                continue;
            }
            if p.is_dir() {
                let _ = fs::remove_dir_all(&p);
            } else {
                let _ = fs::remove_file(&p);
            }
        }
    }

    if let Some(self_exe) = cur_exe {
        let self_s = self_exe.to_string_lossy().replace('"', "");
        let dir_s = dir.to_string_lossy().replace('"', "");
        let script = format!(
            "ping 127.0.0.1 -n 3 > nul & del /f /q \"{self_s}\" > nul 2>&1 & rmdir \"{dir_s}\" > nul 2>&1"
        );
        let _ = Command::new("cmd.exe")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["/C", &script])
            .spawn();
    }
}

fn current_yyyymmdd() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    if secs <= 0 {
        return String::new();
    }
    let Some((y, m, d, _, _)) = native_local_time_from_unix(secs) else {
        return String::new();
    };
    format!("{y:04}{m:02}{d:02}")
}

struct SetupEframeApp {
    session: InstallerSession,
}

impl eframe::App for SetupEframeApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ensure_fonts_installed(&ctx);
        if self.session.auto_update && !self.session.auto_started {
            self.session.auto_started = true;
            self.session.begin_install(&ctx);
        }
        self.session.poll();
        if self.session.auto_update
            && matches!(
                self.session.stage,
                InstallerStage::Completed {
                    is_uninstall: false,
                    ..
                }
            )
        {
            if !self.session.isolated {
                self.session.spawn_installed_clashcraft();
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }
        let is_dark = ctx.theme() == egui::Theme::Dark;
        apply_crisp_text_options(&ctx, is_dark);
        let theme = XcodeTheme::new(is_dark);

        let mut action = InstallerAction::None;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme.window_bg))
            .show(ui, |ui| {
                action = show_installer_view(ui, &mut self.session, true, &theme);
            });

        if self.session.handle_action(action, &ctx) {
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }
}

/// Launches the standalone `ClashCraft-Setup` desktop window.
pub fn run_installer_app(opts: InstallerLaunchOptions) -> eframe::Result {
    let title = if opts.uninstall_mode {
        "ClashCraft Uninstaller"
    } else {
        "ClashCraft Setup"
    };
    let win_size = if opts.uninstall_mode {
        UNINSTALL_WINDOW_SIZE
    } else {
        SETUP_WINDOW_SIZE
    };
    let mut viewport = ViewportBuilder::default()
        .with_title(title)
        .with_inner_size(win_size)
        .with_min_inner_size(win_size)
        .with_resizable(false)
        .with_decorations(false);
    if let Some(icon) = decode_embedded_app_icon() {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }
    let mut native_opts = eframe::NativeOptions {
        viewport,
        centered: true,
        ..eframe::NativeOptions::default()
    };
    crate::clamp_wgpu_setup_device_limits(&mut native_opts.wgpu_options.wgpu_setup);
    let session = InstallerSession::new(opts);
    eframe::run_native(
        title,
        native_opts,
        Box::new(move |_cc| Ok(Box::new(SetupEframeApp { session }))),
    )
}
