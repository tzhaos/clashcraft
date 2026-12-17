//! Process-wide lazy singleton session & async lifecycle host for **ClashCraft** (`mihomo`).
//!
//! Guarantees:
//! - **Zero startup overhead**: allocates nothing and spawns zero threads/processes until opened or started.
//! - **On-demand WS streaming**: `/traffic` runs only while core is running & tab is active;
//!   `/connections` runs only on the `Connections` subtab; `/logs` runs only on the `Logs` subtab.
//! - **Strict exit & disable fuse**: `shutdown_and_restore()` restores the user's pre-takeover WinINet
//!   system proxy snapshot and kills `mihomo.exe` cleanly (also enforced on `Drop`).
//! - **Isolated test mode**: when `isolated == true`, never mutates real HKCU proxy or spawns `mihomo.exe`.

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

use clashcraft_core::{
    ClashApiClient, ClashCoreManager, ClashRuntimeState, ClashSettings, ConnectionsSnapshot,
    CoreConfigsSummary, CoreProbeResult, CoreRunningInfo, CoreState, CustomRule, DiagnosisInput,
    DiagnosisReport, ExitIpInfo, GITHUB_RELEASES_PAGE, LogEntry, LogLevel, ProfileEntry,
    ProfileStore, ProxiesSnapshot, ProxyMode, ReleaseUpdateInfo, RepairAction, RuleItem,
    SystemProxyController, TrafficSample, UpdateCheckResult, WsStreamConfig, check_github_release,
    clear_runtime_state, clear_stale_loopback_proxy, client_probe_service,
    client_service_start_core, client_service_stop_core, default_clash_data_dir,
    default_windows_proxy_bypass, discover_existing_core, download_verified_installer,
    generate_minimal_fallback_yaml, import_local_core, import_local_yaml_profile,
    import_remote_profile, is_portable_mode, load_runtime_state, load_settings_from_dir,
    managed_core_path, parse_clash_deep_link, probe_core_binary, probe_exit_ip,
    save_runtime_state, save_settings_to_dir, stream_ws_text_frames, synthesize_runtime_yaml,
    update_geodata_files, update_remote_profile, validate_latency_test_url, wait_for_local_port,
};
use clashcraft_tray::TunServiceStatus;
use parking_lot::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastTone {
    Info,
    Success,
    Error,
}

#[derive(Clone, Debug)]
pub struct ToastNotice {
    pub tone: ToastTone,
    pub key: Option<&'static str>,
    pub message: String,
    pub duration_secs: f32,
    pub created_at: web_time::Instant,
}

const TRAFFIC_HISTORY_CAP: usize = 60;
const LOG_BUFFER_CAP: usize = 500;

type WakeCallback = Arc<Mutex<Option<Arc<dyn Fn() + Send + Sync>>>>;

/// Sorting order for nodes inside a Clash proxy group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ProxySortMode {
    #[default]
    Default,
    Latency,
    Name,
}

impl ProxySortMode {
    pub const ALL: [Self; 3] = [Self::Default, Self::Latency, Self::Name];

    #[must_use]
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Latency => "By Latency",
            Self::Name => "By Name",
        }
    }
}

/// Modal draft state for editing an existing subscription profile's metadata.
#[derive(Clone, Debug)]
pub struct EditProfileDialogState {
    pub profile_id: String,
    pub name: String,
    pub url: String,
    pub is_remote: bool,
    pub interval_idx: usize,
    pub error: Option<String>,
}

/// Modal draft state for creating or editing a user priority rule.
#[derive(Clone, Debug)]
pub struct EditRuleDialogState {
    /// `None` = add new rule at top; `Some(idx)` = update rule at `idx`.
    pub edit_idx: Option<usize>,
    pub type_idx: usize,
    pub payload: String,
    pub policy: String,
    pub error: Option<String>,
}

/// Standard selectable priority rule types.
pub const RULE_TYPE_OPTIONS: &[&str] = &[
    "DOMAIN-SUFFIX",
    "DOMAIN",
    "DOMAIN-KEYWORD",
    "PROCESS-NAME",
    "IP-CIDR",
    "GEOSITE",
    "GEOIP",
];

/// Standard selectable subscription auto-update intervals (in hours, `0` = manual).
pub const UPDATE_INTERVAL_HOURS: &[u32] = &[0, 6, 12, 24, 72];
pub const UPDATE_INTERVAL_KEYS: &[&str] = &[
    "Manual",
    "Every 6 hours",
    "Every 12 hours",
    "Every 24 hours",
    "Every 72 hours",
];

/// Sub-tabs inside [`ClashViewTab::Rules`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RulesSubTab {
    #[default]
    Priority,
    All,
}

/// Copy target for the bottom-left endpoint popover menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProxyEnvShell {
    PowerShell,
    Bash,
    Cmd,
    Address,
}

/// Which single context menu is currently open.
#[derive(Clone, Debug, PartialEq)]
pub enum ActiveContextMenu {
    PortMenu {
        anchor: egui::Pos2,
    },
    ProxyNode {
        anchor: egui::Pos2,
        group: String,
        node: String,
    },
    Profile {
        anchor: egui::Pos2,
        profile_id: String,
    },
    Connection {
        anchor: egui::Pos2,
        conn_id: String,
        host: String,
        process: String,
    },
    PriorityRule {
        anchor: egui::Pos2,
        idx: usize,
    },
    LogRow {
        anchor: egui::Pos2,
        line_text: String,
    },
}

/// Modal draft state for importing a remote Clash subscription URL.
#[derive(Clone, Debug)]
pub struct AddSubscriptionDialogState {
    pub url: String,
    pub name: String,
    pub interval_hours: String,
    pub focus_once: bool,
    pub error: Option<String>,
}

impl Default for AddSubscriptionDialogState {
    fn default() -> Self {
        Self {
            url: String::new(),
            name: String::new(),
            interval_hours: "24".to_owned(),
            focus_once: true,
            error: None,
        }
    }
}

/// Seven flat two-character Navigator sections inside **ClashCraft** (`6 + 1`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ClashViewTab {
    #[default]
    Overview,
    Proxies,
    Profiles,
    Connections,
    Rules,
    Logs,
    Diagnostics,
    Settings,
}

impl ClashViewTab {
    pub const PRIMARY: [Self; 7] = [
        Self::Overview,
        Self::Proxies,
        Self::Profiles,
        Self::Connections,
        Self::Rules,
        Self::Logs,
        Self::Diagnostics,
    ];

    #[must_use]
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Proxies => "Nodes",
            Self::Profiles => "Subscriptions",
            Self::Connections => "Connections",
            Self::Rules => "Rules",
            Self::Logs => "Logs",
            Self::Diagnostics => "Network",
            Self::Settings => "Settings",
        }
    }
}

/// In-app GitHub Releases updater state displayed in Settings.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AppUpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseUpdateInfo),
    Downloading {
        info: ReleaseUpdateInfo,
        downloaded: u64,
        total: u64,
    },
    ReadyToInstall {
        info: ReleaseUpdateInfo,
        installer_path: PathBuf,
    },
    Error(String),
}

enum UpdateEvent {
    Checked {
        silent: bool,
        result: Result<UpdateCheckResult, String>,
    },
    Progress {
        downloaded: u64,
        total: u64,
    },
    Downloaded {
        info: ReleaseUpdateInfo,
        result: Result<PathBuf, String>,
    },
}

enum ClashEvent {
    CoreProbed(Option<CoreProbeResult>),
    CoreInstalled(Result<CoreProbeResult, String>),
    CoreStarted {
        via_service: bool,
        result: Result<CoreRunningInfo, String>,
    },
    ServiceStatusRefreshed {
        status: TunServiceStatus,
        reachable: bool,
        migrate_core: bool,
        notice: Option<(String, bool)>,
    },
    ExitIpProbed(Result<ExitIpInfo, String>),
    GeoDataUpdated(Result<usize, String>),
    BackupRestored(Result<(ClashSettings, Vec<ProfileEntry>), String>),
    ModeChanged(Result<ProxyMode, String>),
    TunPatched {
        enabled: bool,
        result: Result<(), String>,
    },
    ConfigsVerified(Result<CoreConfigsSummary, String>),
    ProxiesLoaded(Result<ProxiesSnapshot, String>),
    NodeSelected {
        group: String,
        node: String,
        result: Result<(), String>,
    },
    NodeDelayTested {
        node: String,
        result: Result<u32, String>,
    },
    GroupDelayStreamItem {
        epoch: u64,
        node: String,
        result: Result<u32, String>,
    },
    RulesLoaded(Result<Vec<RuleItem>, String>),
    ConnectionsLoaded(Result<ConnectionsSnapshot, String>),
    TrafficTick(TrafficSample),
    LogReceived(LogEntry),
    ProfilesChanged {
        profiles: Vec<ProfileEntry>,
        active_id: Option<String>,
        notice: Option<(String, bool)>,
    },
    DiagnosisCheckReady {
        epoch: u64,
        check: clashcraft_core::DiagnosisCheck,
    },
    DiagnosisFinished {
        epoch: u64,
        report: DiagnosisReport,
    },
    Update(UpdateEvent),
    Notice {
        text: String,
        is_error: bool,
    },
}

struct ManagedWsStream {
    cancel: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl ManagedWsStream {
    fn stop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for ManagedWsStream {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Process-wide singleton host for **ClashCraft** (`mihomo`).
pub struct ClashPanelHost {
    isolated: bool,
    initialized: bool,
    data_dir: PathBuf,
    pub active_view: ClashViewTab,
    pub rules_tab: RulesSubTab,
    pub settings: ClashSettings,
    pub core_probe: Option<CoreProbeResult>,
    pub core_state: CoreState,
    pub busy_label: Option<String>,
    pub profiles: Vec<ProfileEntry>,
    pub proxies: ProxiesSnapshot,
    pub selected_group: Option<String>,
    pub collapsed_groups: std::collections::HashSet<String>,
    pub proxy_sort_mode: ProxySortMode,
    pub proxy_region_filter: String,
    pub node_search_query: String,
    pub profile_search_query: String,
    pub connections: ConnectionsSnapshot,
    pub connection_search_query: String,
    pub connections_paused: bool,
    pub selected_connection_id: Option<String>,
    pub rules: Vec<RuleItem>,
    pub rule_search_query: String,
    pub logs: VecDeque<LogEntry>,
    pub log_filter_level: Option<LogLevel>,
    pub log_search_query: String,
    pub log_paused: bool,
    pub selected_log_idx: Option<usize>,
    pub traffic_history: VecDeque<TrafficSample>,
    pub testing_nodes: std::collections::HashSet<String>,
    pub failed_delay_nodes: std::collections::HashSet<String>,
    pub testing_group: Option<String>,
    group_test_cancel: Option<Arc<AtomicBool>>,
    group_test_epoch: u64,
    group_test_remaining: usize,
    pub is_elevated: bool,
    pub tun_service_status: TunServiceStatus,
    pub service_mode_active: bool,
    pub tun_needs_elevation_action: bool,
    pub quit_for_elevation: bool,
    pub live_tun_verified: Option<bool>,
    pub exit_ip_info: Option<ExitIpInfo>,
    pub exit_ip_probing: bool,
    pub diagnosis_running: bool,
    pub diagnosis_live_checks: Vec<clashcraft_core::DiagnosisCheck>,
    pub diagnosis_report: Option<DiagnosisReport>,
    diagnosis_epoch: u64,
    pub update_state: AppUpdateState,
    update_cancel: Option<Arc<AtomicBool>>,
    startup_update_checked: bool,
    initialized_at: Option<web_time::Instant>,
    pub add_sub_dialog: Option<AddSubscriptionDialogState>,
    pub edit_profile_dialog: Option<EditProfileDialogState>,
    pub edit_rule_dialog: Option<EditRuleDialogState>,
    pub active_menu: Option<ActiveContextMenu>,
    pub quick_sub_url: String,
    pub quick_sub_error: Option<String>,
    pub show_lcd_popover: bool,
    pub show_quick_settings: bool,
    pub port_draft: String,
    pub latency_url_draft: String,
    pub bypass_draft: String,
    pub yaml_override_draft: String,
    pub rule_draft_type_idx: usize,
    pub rule_draft_payload: String,
    pub rule_draft_policy: String,

    pending_auto_start_with_tun: bool,
    last_watchdog_check: Option<web_time::Instant>,
    last_proxy_reconcile: Option<web_time::Instant>,
    core_started_at: Option<web_time::Instant>,
    auto_restart_attempts: u8,
    last_auto_update_check: Option<web_time::Instant>,
    last_auto_update_attempt: HashMap<String, i64>,
    core_manager: Arc<Mutex<ClashCoreManager>>,
    proxy_ctrl: SystemProxyController,
    active_secret: String,
    active_controller: String,
    traffic_stream: Option<ManagedWsStream>,
    connections_stream: Option<ManagedWsStream>,
    logs_stream: Option<ManagedWsStream>,

    tx: Sender<ClashEvent>,
    rx: Receiver<ClashEvent>,
    waker: WakeCallback,
    pending_notifications: Vec<ToastNotice>,
}

impl ClashPanelHost {
    /// Creates a lazy, zero-overhead host (performs zero disk/network/process I/O until opened).
    #[must_use]
    pub fn new(isolated: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            isolated,
            initialized: false,
            data_dir: default_clash_data_dir(),
            active_view: ClashViewTab::Overview,
            rules_tab: RulesSubTab::Priority,
            settings: ClashSettings::default(),
            core_probe: None,
            core_state: CoreState::Stopped,
            busy_label: None,
            profiles: Vec::new(),
            proxies: ProxiesSnapshot::default(),
            selected_group: None,
            collapsed_groups: std::collections::HashSet::new(),
            proxy_sort_mode: ProxySortMode::Latency,
            proxy_region_filter: String::new(),
            node_search_query: String::new(),
            profile_search_query: String::new(),
            connections: ConnectionsSnapshot::default(),
            connection_search_query: String::new(),
            connections_paused: false,
            selected_connection_id: None,
            rules: Vec::new(),
            rule_search_query: String::new(),
            logs: VecDeque::with_capacity(LOG_BUFFER_CAP),
            log_filter_level: None,
            log_search_query: String::new(),
            log_paused: false,
            selected_log_idx: None,
            traffic_history: VecDeque::with_capacity(TRAFFIC_HISTORY_CAP),
            testing_nodes: std::collections::HashSet::new(),
            failed_delay_nodes: std::collections::HashSet::new(),
            testing_group: None,
            group_test_cancel: None,
            group_test_epoch: 0,
            group_test_remaining: 0,
            is_elevated: false,
            tun_service_status: TunServiceStatus::NotInstalled,
            service_mode_active: false,
            tun_needs_elevation_action: false,
            quit_for_elevation: false,
            live_tun_verified: None,
            exit_ip_info: None,
            exit_ip_probing: false,
            diagnosis_running: false,
            diagnosis_live_checks: Vec::new(),
            diagnosis_report: None,
            diagnosis_epoch: 0,
            update_state: AppUpdateState::Idle,
            update_cancel: None,
            startup_update_checked: false,
            initialized_at: None,
            add_sub_dialog: None,
            edit_profile_dialog: None,
            edit_rule_dialog: None,
            active_menu: None,
            quick_sub_url: String::new(),
            quick_sub_error: None,
            show_lcd_popover: false,
            show_quick_settings: false,
            port_draft: ClashSettings::default().mixed_port.to_string(),
            latency_url_draft: ClashSettings::default().latency_test_url,
            bypass_draft: default_windows_proxy_bypass(),
            yaml_override_draft: String::new(),
            rule_draft_type_idx: 0,
            rule_draft_payload: String::new(),
            rule_draft_policy: "DIRECT".to_owned(),
            pending_auto_start_with_tun: false,
            last_watchdog_check: None,
            last_proxy_reconcile: None,
            core_started_at: None,
            auto_restart_attempts: 0,
            last_auto_update_check: None,
            last_auto_update_attempt: HashMap::new(),
            core_manager: Arc::new(Mutex::new(ClashCoreManager::new())),
            proxy_ctrl: SystemProxyController::new(),
            active_secret: String::new(),
            active_controller: String::new(),
            traffic_stream: None,
            connections_stream: None,
            logs_stream: None,
            tx,
            rx,
            waker: Arc::new(Mutex::new(None)),
            pending_notifications: Vec::new(),
        }
    }

    #[must_use]
    pub const fn is_initialized(&self) -> bool {
        self.initialized
    }

    #[must_use]
    pub const fn is_isolated(&self) -> bool {
        self.isolated
    }

    #[must_use]
    pub fn is_core_running(&self) -> bool {
        matches!(self.core_state, CoreState::Running { .. })
    }

    #[must_use]
    pub const fn is_system_proxy_active(&self) -> bool {
        self.proxy_ctrl.is_active()
    }

    #[must_use]
    pub const fn can_use_tun(&self) -> bool {
        self.is_elevated || self.service_mode_active || self.isolated
    }

    pub fn set_waker(&self, waker: Arc<dyn Fn() + Send + Sync>) {
        *self.waker.lock() = Some(waker);
    }

    /// Lazily loads persisted `settings.json`, `profiles.json`, and probes `mihomo.exe` on first open.
    pub fn ensure_initialized(&mut self) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        self.initialized_at = Some(web_time::Instant::now());
        if self.isolated {
            return;
        }
        self.is_elevated = SystemProxyController::is_process_elevated();
        self.tun_service_status = clashcraft_tray::query_tun_service_status();
        self.settings = load_settings_from_dir(&self.data_dir);
        crate::i18n::set_language_code(&self.settings.language);
        self.settings.autostart = clashcraft_tray::is_autostart_enabled();
        self.settings.register_clash_scheme = clashcraft_tray::is_clash_scheme_registered();
        if !self.settings.system_proxy_enabled {
            let _ = clashcraft_core::clear_stale_loopback_proxy(self.settings.mixed_port);
        }
        if self.pending_auto_start_with_tun && self.is_elevated {
            self.settings.tun_enabled = true;
            self.save_settings();
        }
        self.port_draft = self.settings.mixed_port.to_string();
        self.latency_url_draft = self.settings.latency_test_url.clone();
        self.bypass_draft = self.settings.system_proxy_bypass.clone();
        self.yaml_override_draft = self.settings.yaml_override.clone();
        let store = ProfileStore::new(self.data_dir.clone());
        self.profiles = store.list().unwrap_or_default();
        if self.settings.active_profile_id.is_none()
            && let Some(first) = self.profiles.first()
        {
            self.settings.active_profile_id = Some(first.id.clone());
        }
        self.probe_or_discover_core();
    }

    /// Invoked when ClashCraft launches with `--enable-tun` (e.g. elevated UAC relaunch for TUN).
    pub fn request_enable_tun_on_startup(&mut self) {
        self.pending_auto_start_with_tun = true;
        if self.isolated {
            self.settings.tun_enabled = true;
            return;
        }
        self.ensure_initialized();
        if self.is_elevated {
            self.settings.tun_enabled = true;
            self.save_settings();
            if self.core_probe.is_some() && !self.is_core_running() {
                self.pending_auto_start_with_tun = false;
                self.start_core();
            }
        }
    }

    /// Relaunches an elevated ClashCraft instance with `--enable-tun` via UAC.
    pub fn relaunch_elevated_for_tun(&mut self) {
        if self.isolated {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            self.push_error("Unable to resolve current executable path");
            return;
        };
        let exe_s = exe.to_string_lossy().into_owned();
        match craft_win_shell::native_shell_execute("runas", &exe_s, Some("--enable-tun"), None) {
            Ok(()) => {
                self.tun_needs_elevation_action = false;
                self.quit_for_elevation = true;
            }
            Err(err) => self.push_error(err),
        }
    }

    /// Synchronizes UI state after `--tray-daemon` modifies proxy mode, system proxy, or TUN externally.
    pub fn reload_external_state(&mut self) {
        if self.isolated {
            return;
        }
        let disk_settings = load_settings_from_dir(&self.data_dir);
        self.settings.mode = disk_settings.mode;
        self.settings.tun_enabled = disk_settings.tun_enabled;
        self.settings.system_proxy_enabled = disk_settings.system_proxy_enabled;
        if let Some(rt) = load_runtime_state(&self.data_dir) {
            self.settings.mode = rt.mode;
            self.settings.tun_enabled = rt.tun_enabled;
            self.settings.system_proxy_enabled = rt.system_proxy_enabled;
            self.live_tun_verified = Some(rt.tun_enabled);
        }
        if self.is_core_running() {
            self.refresh_configs_summary();
        }
    }

    /// Drains async worker & WS stream events, monitors managed kernel liveness, and aligns WS streams.
    pub fn poll(&mut self, tab_visible: bool) {
        while let Ok(ev) = self.rx.try_recv() {
            self.apply_event(ev);
        }
        if !self.isolated
            && matches!(self.core_state, CoreState::Running { .. })
            && !self.service_mode_active
            && self
                .last_watchdog_check
                .is_none_or(|t| t.elapsed().as_secs_f32() >= 2.5)
        {
            self.last_watchdog_check = Some(web_time::Instant::now());
            if !self.core_manager.lock().is_running() {
                self.stop_all_ws_streams();
                self.core_state = CoreState::Stopped;
                self.core_started_at = None;
                self.active_controller.clear();
                self.active_secret.clear();
                if self.auto_restart_attempts < 3 {
                    self.auto_restart_attempts = self.auto_restart_attempts.saturating_add(1);
                    self.start_core();
                }
            }
        }
        self.maybe_reconcile_system_proxy(tab_visible);
        self.maybe_schedule_auto_subscription_update();
        self.maybe_check_startup_update();
        self.sync_ws_streams(tab_visible);
    }

    fn maybe_check_startup_update(&mut self) {
        if self.isolated || self.startup_update_checked {
            return;
        }
        let Some(t0) = self.initialized_at else {
            return;
        };
        if t0.elapsed().as_secs() < 10 {
            return;
        }
        self.startup_update_checked = true;
        self.check_for_updates(true);
    }

    /// Queries GitHub Releases (`tzhaos/clashcraft`) off-thread for a newer version.
    pub fn check_for_updates(&mut self, silent: bool) {
        if self.isolated
            || matches!(
                self.update_state,
                AppUpdateState::Checking | AppUpdateState::Downloading { .. }
            )
        {
            return;
        }
        if !silent {
            self.update_state = AppUpdateState::Checking;
        }
        let proxy_port = self.is_core_running().then_some(self.settings.mixed_port);
        let current = env!("CARGO_PKG_VERSION").to_owned();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let result = check_github_release(&current, proxy_port);
            let _ = tx.send(ClashEvent::Update(UpdateEvent::Checked { silent, result }));
            wake(&waker);
        });
    }

    /// Downloads and SHA-256 verifies the latest release setup binary off-thread.
    pub fn download_available_update(&mut self) {
        if self.isolated {
            return;
        }
        let info = match &self.update_state {
            AppUpdateState::Available(info) => info.clone(),
            _ => return,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.update_cancel = Some(Arc::clone(&cancel));
        let total = info.asset_size;
        self.update_state = AppUpdateState::Downloading {
            info: info.clone(),
            downloaded: 0,
            total,
        };
        let updates_dir = self.data_dir.join("updates");
        let proxy_port = self.is_core_running().then_some(self.settings.mixed_port);
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let tx_p = tx.clone();
            let waker_p = Arc::clone(&waker);
            let result = download_verified_installer(
                &info,
                &updates_dir,
                proxy_port,
                &cancel,
                move |downloaded, total| {
                    let _ = tx_p.send(ClashEvent::Update(UpdateEvent::Progress {
                        downloaded,
                        total,
                    }));
                    wake(&waker_p);
                },
            );
            let _ = tx.send(ClashEvent::Update(UpdateEvent::Downloaded { info, result }));
            wake(&waker);
        });
    }

    /// Cancels an active in-app update download.
    pub fn cancel_update_download(&mut self) {
        if let Some(flag) = self.update_cancel.take() {
            flag.store(true, Ordering::Relaxed);
        }
        if let AppUpdateState::Downloading { info, .. } = self.update_state.clone() {
            self.update_state = AppUpdateState::Available(info);
        }
    }

    /// Launches the verified downloaded setup installer in seamless `--auto-update` mode.
    pub fn install_downloaded_update(&mut self) {
        if self.isolated {
            return;
        }
        let installer_path = match &self.update_state {
            AppUpdateState::ReadyToInstall { installer_path, .. } => installer_path.clone(),
            _ => return,
        };
        if !installer_path.is_file() {
            self.update_state = AppUpdateState::Error("Installer file missing".to_owned());
            return;
        }
        let mut args = String::from("--auto-update");
        if is_portable_mode() {
            args.push_str(" --portable-update");
        }
        if let Ok(cur_exe) = std::env::current_exe()
            && let Some(dir) = cur_exe.parent()
        {
            let dir_s = dir.to_string_lossy().replace('"', "");
            args.push_str(&format!(" --install-dir \"{dir_s}\""));
        }
        let exe_s = installer_path.to_string_lossy().into_owned();
        if let Err(err) = craft_win_shell::native_shell_execute("open", &exe_s, Some(&args), None) {
            self.push_error(format!("Launch updater: {err}"));
        }
    }

    /// Opens the GitHub Releases page in the default browser.
    pub fn open_releases_page(&self) {
        let url = match &self.update_state {
            AppUpdateState::Available(info)
            | AppUpdateState::Downloading { info, .. }
            | AppUpdateState::ReadyToInstall { info, .. } => info.html_url.as_str(),
            _ => GITHUB_RELEASES_PAGE,
        };
        let _ = craft_win_shell::native_shell_execute("open", url, None, None);
    }

    fn maybe_reconcile_system_proxy(&mut self, tab_visible: bool) {
        if self.isolated || !tab_visible {
            return;
        }
        if !matches!(self.core_state, CoreState::Running { .. })
            || self
                .core_started_at
                .is_none_or(|t| t.elapsed().as_secs_f32() < 4.0)
        {
            return;
        }
        if self
            .last_proxy_reconcile
            .is_some_and(|t| t.elapsed().as_secs_f32() < 2.0)
        {
            return;
        }
        self.last_proxy_reconcile = Some(web_time::Instant::now());
        if self.proxy_ctrl.reconcile_external_state(self.settings.mixed_port) {
            self.settings.system_proxy_enabled = self.proxy_ctrl.is_active();
            self.sync_runtime_state();
        }
    }

    fn maybe_schedule_auto_subscription_update(&mut self) {
        if self.isolated || self.busy_label.is_some() {
            return;
        }
        if self
            .last_auto_update_check
            .is_some_and(|t| t.elapsed().as_secs() < 60)
        {
            return;
        }
        self.last_auto_update_check = Some(web_time::Instant::now());
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        if now_unix <= 0 {
            return;
        }
        let due_id = self
            .profiles
            .iter()
            .find(|p| {
                p.url.as_deref().is_some_and(|u| !u.trim().is_empty())
                    && p.update_interval_hours > 0
                    && now_unix.saturating_sub(p.updated_at_unix)
                        >= i64::from(p.update_interval_hours) * 3600
                    && self
                        .last_auto_update_attempt
                        .get(&p.id)
                        .is_none_or(|&last| now_unix.saturating_sub(last) >= 1800)
            })
            .map(|p| p.id.clone());

        if let Some(id) = due_id {
            self.last_auto_update_attempt.insert(id.clone(), now_unix);
            self.update_profile(id);
        }
    }

    /// Handles a `clash://install-config?url=...` or `mihomo://...` deep link from the OS shell.
    pub fn handle_clash_deep_link(&mut self, raw: &str) {
        let Some((name, url)) = parse_clash_deep_link(raw) else {
            self.push_error(crate::i18n::tr("Invalid clash:// subscription link"));
            return;
        };
        self.active_view = ClashViewTab::Profiles;
        self.import_remote_profile(name, url);
        if !self.is_system_proxy_active() && !self.settings.tun_enabled {
            self.toggle_system_proxy(true);
        }
    }

    /// Adds (or updates) a user-defined custom routing rule at highest priority and hot-reloads `mihomo`.
    pub fn add_custom_rule(&mut self, rule_type: String, payload: String, policy: String) {
        let rt = rule_type.trim().to_ascii_uppercase();
        let pay = payload.trim().to_owned();
        let pol = policy.trim().to_owned();
        if rt.is_empty() || pay.is_empty() || pol.is_empty() {
            return;
        }
        self.settings.custom_rules.retain(|r| {
            !(r.rule_type.eq_ignore_ascii_case(&rt) && r.payload.eq_ignore_ascii_case(&pay))
        });
        let rule = CustomRule {
            rule_type: rt,
            payload: pay,
            policy: pol,
            enabled: true,
        };
        let summary = rule.to_clash_rule_line();
        self.settings.custom_rules.insert(0, rule);
        self.save_settings();
        if self.is_core_running() {
            self.hot_reload_active_profile();
        }
        self.push_toast(
            ToastTone::Success,
            Some("rule"),
            crate::i18n::tr_fmt("Rule added: {0}", &[("0", &summary)]),
        );
    }

    pub fn toggle_custom_rule(&mut self, idx: usize) {
        if let Some(rule) = self.settings.custom_rules.get_mut(idx) {
            rule.enabled = !rule.enabled;
            self.save_settings();
            if self.is_core_running() {
                self.hot_reload_active_profile();
            }
        }
    }

    pub fn delete_custom_rule(&mut self, idx: usize) {
        if idx < self.settings.custom_rules.len() {
            self.settings.custom_rules.remove(idx);
            self.save_settings();
            if self.is_core_running() {
                self.hot_reload_active_profile();
            }
        }
    }

    pub fn update_custom_rule(
        &mut self,
        idx: usize,
        rule_type: String,
        payload: String,
        policy: String,
    ) {
        let rt = rule_type.trim().to_ascii_uppercase();
        let pay = payload.trim().to_owned();
        let pol = policy.trim().to_owned();
        if rt.is_empty() || pay.is_empty() || pol.is_empty() {
            return;
        }
        if let Some(rule) = self.settings.custom_rules.get_mut(idx) {
            rule.rule_type = rt;
            rule.payload = pay;
            rule.policy = pol;
            self.save_settings();
            if self.is_core_running() {
                self.hot_reload_active_profile();
            }
        }
    }

    pub fn move_custom_rule_to_top(&mut self, idx: usize) {
        if idx > 0 && idx < self.settings.custom_rules.len() {
            let item = self.settings.custom_rules.remove(idx);
            self.settings.custom_rules.insert(0, item);
            self.save_settings();
            if self.is_core_running() {
                self.hot_reload_active_profile();
            }
        }
    }

    pub fn reorder_custom_rule(&mut self, from: usize, to: usize) {
        let len = self.settings.custom_rules.len();
        if from < len && to < len && from != to {
            let item = self.settings.custom_rules.remove(from);
            self.settings.custom_rules.insert(to, item);
            self.save_settings();
            if self.is_core_running() {
                self.hot_reload_active_profile();
            }
        }
    }

    /// Updates a stored profile's name, optional remote URL, and auto-update interval.
    pub fn update_profile_meta(
        &mut self,
        id: &str,
        name: String,
        url: Option<String>,
        interval_hours: u32,
    ) -> Result<(), String> {
        if self.isolated {
            if let Some(p) = self.profiles.iter_mut().find(|p| p.id == id) {
                p.name = name.trim().to_owned();
                if let Some(u) = url {
                    let ut = u.trim().to_owned();
                    p.url = (!ut.is_empty()).then_some(ut);
                }
                p.update_interval_hours = interval_hours;
            }
            return Ok(());
        }
        let store = ProfileStore::new(self.data_dir.clone());
        let updated = store.update_profile_meta(id, &name, url, interval_hours)?;
        self.profiles = updated;
        Ok(())
    }

    /// Reorders stored subscriptions by moving `from` to `to` and persisting `profiles.json`.
    pub fn reorder_profile(&mut self, from: usize, to: usize) {
        if from >= self.profiles.len() || to >= self.profiles.len() || from == to {
            return;
        }
        if self.isolated {
            let item = self.profiles.remove(from);
            self.profiles.insert(to, item);
            return;
        }
        let store = ProfileStore::new(self.data_dir.clone());
        if let Ok(updated) = store.reorder(from, to) {
            self.profiles = updated;
        }
    }

    /// Reloads a local profile YAML from disk (updating cached node count & hot-reloading if active).
    pub fn reload_local_profile(&mut self, id: &str) {
        if self.isolated {
            return;
        }
        let store = ProfileStore::new(self.data_dir.clone());
        match store.refresh_local_meta(id) {
            Ok(updated) => {
                self.profiles = updated;
                if self.settings.active_profile_id.as_deref() == Some(id) && self.is_core_running()
                {
                    self.hot_reload_active_profile();
                }
                self.push_toast(
                    ToastTone::Success,
                    Some("profile"),
                    crate::i18n::tr("Reloaded"),
                );
            }
            Err(err) => self.push_toast(ToastTone::Error, Some("profile"), err),
        }
    }

    /// Copies a stored profile's YAML file to `dest`.
    pub fn export_profile_yaml(&mut self, profile_id: &str, dest: &Path) {
        if self.isolated {
            return;
        }
        let store = ProfileStore::new(self.data_dir.clone());
        match store.read_yaml(profile_id) {
            Ok(content) => {
                if let Err(err) = fs::write(dest, content) {
                    self.push_toast(ToastTone::Error, Some("profile"), err.to_string());
                } else {
                    self.push_toast(
                        ToastTone::Success,
                        Some("profile"),
                        crate::i18n::tr("Exported"),
                    );
                }
            }
            Err(err) => self.push_toast(ToastTone::Error, Some("profile"), err),
        }
    }

    /// Persists the global YAML override block and hot-reloads `mihomo`.
    pub fn apply_yaml_override(&mut self) {
        self.settings.yaml_override = self.yaml_override_draft.clone();
        self.save_settings();
        if self.is_core_running() {
            self.hot_reload_active_profile();
        }
        self.push_success(crate::i18n::tr("YAML override applied"));
    }

    /// Saves the edited WinINet System Proxy bypass list and re-applies live if active.
    pub fn apply_bypass_settings(&mut self) {
        let cleaned = self.bypass_draft.trim();
        self.settings.system_proxy_bypass = if cleaned.is_empty() {
            default_windows_proxy_bypass()
        } else {
            cleaned.to_owned()
        };
        self.bypass_draft = self.settings.system_proxy_bypass.clone();
        self.save_settings();
        self.sync_runtime_state();
        if !self.isolated && self.proxy_ctrl.is_active() {
            let _ = self
                .proxy_ctrl
                .enable(self.settings.mixed_port, &self.settings.system_proxy_bypass);
        }
        self.push_success(crate::i18n::tr("System proxy bypass list updated"));
    }

    pub fn reset_bypass_settings(&mut self) {
        self.bypass_draft = default_windows_proxy_bypass();
        self.apply_bypass_settings();
    }

    pub fn take_notifications(&mut self) -> Vec<ToastNotice> {
        std::mem::take(&mut self.pending_notifications)
    }

    #[must_use]
    pub fn status_summary(&self) -> String {
        let mode_lbl = match self.settings.mode {
            ProxyMode::Rule => crate::i18n::tr("Rule"),
            ProxyMode::Global => crate::i18n::tr("Global"),
            ProxyMode::Direct => crate::i18n::tr("Direct"),
        };
        let sys_on =
            self.proxy_ctrl.is_active() || (self.isolated && self.settings.system_proxy_enabled);
        let tun_on = self.live_tun_verified.unwrap_or(self.settings.tun_enabled)
            && (self.is_core_running() || self.isolated);
        let takeover_lbl = match (sys_on, tun_on) {
            (true, true) => crate::i18n::tr("System Proxy + TUN"),
            (false, true) => crate::i18n::tr("TUN Active"),
            (true, false) => crate::i18n::tr("System Proxy On"),
            (false, false) => crate::i18n::tr("System Proxy Off"),
        };
        match &self.core_state {
            CoreState::Error(err) => err.clone(),
            CoreState::Starting => crate::i18n::tr("Starting proxy core...").to_owned(),
            CoreState::Running { .. } | CoreState::Stopped => {
                format!("{takeover_lbl}  ·  {mode_lbl}  ·  :{}", self.settings.mixed_port)
            }
        }
    }

    pub fn save_settings(&self) {
        if self.isolated {
            return;
        }
        let _ = save_settings_to_dir(&self.data_dir, &self.settings);
    }

    fn sync_runtime_state(&self) {
        if self.isolated {
            return;
        }
        let state = ClashRuntimeState {
            running: self.is_core_running(),
            controller_addr: self.active_controller.clone(),
            secret: self.active_secret.clone(),
            mode: self.settings.mode,
            system_proxy_enabled: self.proxy_ctrl.is_active(),
            tun_enabled: self.live_tun_verified.unwrap_or(self.settings.tun_enabled),
            mixed_port: self.settings.mixed_port,
            system_proxy_bypass: self.settings.system_proxy_bypass.clone(),
        };
        let _ = save_runtime_state(&self.data_dir, &state);
    }

    fn clear_runtime_state_file(&self) {
        if self.isolated {
            return;
        }
        let _ = clear_runtime_state(&self.data_dir);
    }

    pub fn refresh_configs_summary(&mut self) {
        let Some(client) = self.api_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let res = client.get_configs_summary();
            let _ = tx.send(ClashEvent::ConfigsVerified(res));
            wake(&waker);
        });
    }

    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Applies edited Quick Core Settings (`port_draft`, `latency_url_draft`) and hot-reloads if running.
    pub fn apply_quick_settings(&mut self) {
        let Ok(port) = self.port_draft.trim().parse::<u16>() else {
            self.push_error(crate::i18n::tr("Port must be a number between 1024 and 65535."));
            return;
        };
        if port < 1024 {
            self.push_error(crate::i18n::tr("Port must be a number between 1024 and 65535."));
            return;
        }
        let url_raw = self.latency_url_draft.trim();
        let validated_url = if url_raw.is_empty() {
            None
        } else {
            match validate_latency_test_url(url_raw) {
                Ok(valid) => Some(valid),
                Err(msg) => {
                    self.push_error(crate::i18n::tr(msg));
                    return;
                }
            }
        };
        let port_changed = self.settings.mixed_port != port;
        self.settings.mixed_port = port;
        if let Some(valid) = validated_url {
            self.settings.latency_test_url = valid.clone();
            self.latency_url_draft = valid;
        }
        self.save_settings();
        self.sync_runtime_state();
        if self.is_core_running() {
            self.hot_reload_active_profile();
            if port_changed && self.proxy_ctrl.is_active() {
                let _ = self
                    .proxy_ctrl
                    .enable(self.settings.mixed_port, &self.settings.system_proxy_bypass);
            }
        }
        self.push_success(crate::i18n::tr("Proxy settings saved"));
    }

    /// Copies a ready-to-paste terminal proxy export command (or raw endpoint) to the clipboard.
    pub fn copy_proxy_env(&mut self, ctx: &egui::Context, shell: ProxyEnvShell) {
        let port = self.settings.mixed_port;
        let text = match shell {
            ProxyEnvShell::PowerShell => format!(
                "$env:http_proxy=\"http://127.0.0.1:{port}\"; $env:https_proxy=\"http://127.0.0.1:{port}\"; $env:all_proxy=\"socks5://127.0.0.1:{port}\""
            ),
            ProxyEnvShell::Bash => format!(
                "export http_proxy=http://127.0.0.1:{port} https_proxy=http://127.0.0.1:{port} all_proxy=socks5://127.0.0.1:{port}"
            ),
            ProxyEnvShell::Cmd => format!(
                "set http_proxy=http://127.0.0.1:{port} & set https_proxy=http://127.0.0.1:{port}"
            ),
            ProxyEnvShell::Address => format!("127.0.0.1:{port}"),
        };
        ctx.copy_text(text);
        self.push_toast(ToastTone::Success, Some("copy"), format!("127.0.0.1:{port}"));
    }

    /// Copies a ready-to-paste PowerShell terminal proxy command for the local mixed port.
    pub fn copy_terminal_proxy_command(&mut self, ctx: &egui::Context) {
        self.copy_proxy_env(ctx, ProxyEnvShell::PowerShell);
    }

    /// Returns the primary selectable proxy group and its currently active node name + latency.
    #[must_use]
    pub fn primary_group(&self) -> Option<&clashcraft_core::ProxyGroup> {
        if let Some(sel) = self.selected_group.as_deref()
            && let Some(g) = self.proxies.groups.iter().find(|g| g.name == sel && !g.hidden)
        {
            return Some(g);
        }
        self.proxies
            .groups
            .iter()
            .find(|g| !g.hidden && g.group_type.is_selectable())
            .or_else(|| self.proxies.groups.iter().find(|g| !g.hidden))
    }

    #[must_use]
    pub fn active_primary_node(&self) -> Option<(String, Option<u32>)> {
        let g = self.primary_group()?;
        if g.now.is_empty() {
            return None;
        }
        let delay = self.proxies.nodes.get(&g.now).and_then(|n| n.delay_ms);
        Some((g.now.clone(), delay))
    }

    /// Triggers a context-aware refresh for the active Clash sub-view.
    pub fn refresh_current_view(&mut self) {
        match self.active_view {
            ClashViewTab::Overview => {
                if self.core_probe.is_none() {
                    self.probe_or_discover_core();
                }
                if self.is_core_running() {
                    self.refresh_proxies();
                }
            }
            ClashViewTab::Proxies => self.refresh_proxies(),
            ClashViewTab::Profiles => self.update_all_remote_profiles(),
            ClashViewTab::Connections => {
                if let Some(client) = self.api_client() {
                    let tx = self.tx.clone();
                    let waker = Arc::clone(&self.waker);
                    thread::spawn(move || {
                        let _ = tx.send(ClashEvent::ConnectionsLoaded(client.get_connections()));
                        wake(&waker);
                    });
                }
            }
            ClashViewTab::Rules => self.refresh_rules(),
            ClashViewTab::Diagnostics => self.run_network_diagnosis(),
            ClashViewTab::Logs | ClashViewTab::Settings => {}
        }
    }

    /// Updates all stored remote subscription profiles sequentially off-thread.
    pub fn update_all_remote_profiles(&mut self) {
        if self.isolated {
            return;
        }
        let remote_ids: Vec<String> = self
            .profiles
            .iter()
            .filter(|p| p.url.as_deref().is_some_and(|u| !u.trim().is_empty()))
            .map(|p| p.id.clone())
            .collect();
        if remote_ids.is_empty() {
            return;
        }
        self.busy_label = Some(crate::i18n::tr("Updating subscriptions...").to_owned());
        let data_dir = self.data_dir.clone();
        let core_exe = self.resolved_core_path();
        let settings = self.settings.clone();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let mut store = ProfileStore::new(data_dir);
            let mut updated = 0usize;
            let mut last_err = None;
            for id in remote_ids {
                match update_remote_profile(&mut store, &id, core_exe.as_deref(), &settings) {
                    Ok(_) => updated += 1,
                    Err(e) => last_err = Some(e),
                }
            }
            let profiles = store.list().unwrap_or_default();
            let notice = if let Some(err) = last_err {
                Some((err, true))
            } else {
                let n = updated.to_string();
                Some((
                    crate::i18n::tr_fmt("Updated {0} subscription(s)", &[("0", &n)]),
                    false,
                ))
            };
            let _ = tx.send(ClashEvent::ProfilesChanged {
                profiles,
                active_id: None,
                notice,
            });
            wake(&waker);
        });
    }

    /// Searches local paths for a verified `mihomo.exe` binary off-thread.
    pub fn probe_or_discover_core(&mut self) {
        if self.isolated {
            return;
        }
        let data_dir = self.data_dir.clone();
        let configured = self.settings.core_path.clone();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let res = discover_existing_core(&data_dir, configured.as_deref());
            let _ = tx.send(ClashEvent::CoreProbed(res));
            wake(&waker);
        });
    }

    /// Validates and installs a user-selected custom local `mihomo.exe` override off-thread.
    pub fn import_core_binary(&mut self, src_exe: PathBuf) {
        if self.isolated {
            return;
        }
        self.busy_label = Some(crate::i18n::tr("Validating core binary...").to_owned());
        let data_dir = self.data_dir.clone();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let res = import_local_core(&data_dir, &src_exe);
            let _ = tx.send(ClashEvent::CoreInstalled(res));
            wake(&waker);
        });
    }

    /// Switches back from a custom overridden `mihomo.exe` to the built-in bundled kernel and restarts it.
    pub fn reset_to_bundled_core(&mut self) {
        self.settings.core_path = None;
        self.save_settings();
        if !self.isolated {
            let custom = managed_core_path(&self.data_dir);
            if custom.is_file() {
                let _ = fs::remove_file(custom);
            }
            self.teardown_core_for_restart();
            self.probe_or_discover_core();
            self.push_info(crate::i18n::tr("Restored built-in Mihomo kernel"));
        }
    }

    /// Starts the managed `mihomo` kernel off-thread (via `ClashCraftTunService` when running, or locally).
    pub fn start_core(&mut self) {
        if self.isolated || matches!(self.core_state, CoreState::Starting | CoreState::Running { .. })
        {
            return;
        }
        let Some(core_exe) = self.resolved_core_path() else {
            self.push_error(crate::i18n::tr("Built-in Mihomo kernel binary was not found."));
            return;
        };
        let profile_yaml = self.load_active_profile_yaml();
        let data_dir = self.data_dir.clone();
        let settings = self.settings.clone();
        let mgr = Arc::clone(&self.core_manager);
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        self.core_state = CoreState::Starting;
        thread::spawn(move || {
            let (via_service, result) = if client_probe_service().is_some() {
                (
                    true,
                    client_service_start_core(&core_exe, &data_dir, &profile_yaml, &settings),
                )
            } else {
                (
                    false,
                    mgr.lock()
                        .start(&core_exe, &data_dir, &profile_yaml, &settings),
                )
            };
            if result.is_ok() {
                let _ = wait_for_local_port(
                    settings.mixed_port,
                    std::time::Duration::from_millis(1500),
                );
            }
            let _ = tx.send(ClashEvent::CoreStarted {
                via_service,
                result,
            });
            wake(&waker);
        });
    }

    /// Cleanly terminates the current `mihomo` process before hot-swapping the kernel binary,
    /// preserving the user's `system_proxy_enabled` preference across the restart.
    fn teardown_core_for_restart(&mut self) {
        self.cancel_active_group_test();
        self.testing_nodes.clear();
        self.stop_all_ws_streams();
        if self.service_mode_active {
            let _ = client_service_stop_core();
        }
        self.core_manager.lock().stop();
        self.core_state = CoreState::Stopped;
        self.core_started_at = None;
        self.live_tun_verified = None;
        self.active_controller.clear();
        self.active_secret.clear();
        self.auto_restart_attempts = 0;
    }

    /// Runs layered network analysis probes off-thread with per-check streaming progress.
    pub fn run_network_diagnosis(&mut self) {
        if self.diagnosis_running {
            return;
        }
        self.diagnosis_running = true;
        self.diagnosis_epoch = self.diagnosis_epoch.wrapping_add(1);
        let epoch = self.diagnosis_epoch;
        self.diagnosis_live_checks.clear();
        let active_profile = self
            .settings
            .active_profile_id
            .as_deref()
            .and_then(|id| self.profiles.iter().find(|p| p.id == id))
            .cloned();
        let profile_yaml_path = active_profile
            .as_ref()
            .map(|p| ProfileStore::new(self.data_dir.clone()).profile_yaml_path(&p.file_name));
        let controller_addr = (!self.active_controller.is_empty()).then(|| self.active_controller.clone());
        let input = DiagnosisInput {
            settings: self.settings.clone(),
            controller_addr,
            controller_secret: self.active_secret.clone(),
            active_profile,
            profile_yaml_path,
            primary_group: self.selected_group.clone(),
            tun_verified: self.live_tun_verified,
            skip_os_proxy: self.isolated,
        };
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let tx_step = tx.clone();
            let waker_step = Arc::clone(&waker);
            let report = clashcraft_core::run_network_diagnosis_with_progress(&input, move |check| {
                let _ = tx_step.send(ClashEvent::DiagnosisCheckReady { epoch, check });
                wake(&waker_step);
            });
            let _ = tx.send(ClashEvent::DiagnosisFinished { epoch, report });
            wake(&waker);
        });
    }

    /// Executes a recommended safe repair action produced by [`run_network_diagnosis`].
    pub fn apply_repair_action(&mut self, action: RepairAction) {
        match action {
            RepairAction::StartCore => self.start_core(),
            RepairAction::RepairSystemProxy => {
                if !self.isolated {
                    let _ = clear_stale_loopback_proxy(self.settings.mixed_port);
                }
                if self.is_core_running() && self.settings.system_proxy_enabled {
                    let _ = self.proxy_ctrl.reassert(
                        self.settings.mixed_port,
                        &self.settings.system_proxy_bypass,
                    );
                }
                self.push_success(crate::i18n::tr("System proxy repaired"));
            }
            RepairAction::SwitchModeRule => self.switch_mode(ProxyMode::Rule),
            RepairAction::SwitchFastestNode { group, node, .. } => {
                self.select_node(group, node);
            }
            RepairAction::UpdateActiveSubscription { profile_id } => {
                self.update_profile(profile_id);
            }
            RepairAction::DisableProxyTemporarily => {
                self.toggle_system_proxy(false);
                if self.live_tun_verified.unwrap_or(self.settings.tun_enabled) {
                    self.toggle_tun(false);
                }
            }
        }
    }

    /// Probes the current outbound exit IP, location, and latency through the local mixed proxy port.
    pub fn probe_exit_ip_now(&mut self) {
        if self.isolated || self.exit_ip_probing {
            return;
        }
        self.exit_ip_probing = true;
        let port = self.settings.mixed_port;
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let res = probe_exit_ip(port);
            let _ = tx.send(ClashEvent::ExitIpProbed(res));
            wake(&waker);
        });
    }

    /// Downloads latest official MetaCubeX `geoip.metadb` and `geosite.dat` via local proxy and hot-reloads.
    pub fn update_geodata_now(&mut self) {
        if self.isolated || self.busy_label.is_some() {
            return;
        }
        self.busy_label = Some(crate::i18n::tr("Updating GeoData...").to_owned());
        let data_dir = self.data_dir.clone();
        let port = self.settings.mixed_port;
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let res = update_geodata_files(&data_dir, port);
            let _ = tx.send(ClashEvent::GeoDataUpdated(res));
            wake(&waker);
        });
    }

    /// Installs and starts `ClashCraftTunService` (elevating once via UAC if needed) for zero-UAC TUN mode.
    pub fn install_tun_service_action(&mut self) {
        if self.isolated {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            self.push_error("Unable to resolve current executable path");
            return;
        };
        let elevated = self.is_elevated;
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let op_res = if elevated {
                clashcraft_tray::install_and_start_tun_service(&exe)
            } else {
                let exe_s = exe.to_string_lossy().into_owned();
                craft_win_shell::native_shell_execute("runas", &exe_s, Some("--install-service"), None)
            };
            if let Err(err) = op_res {
                let _ = tx.send(ClashEvent::Notice {
                    text: err,
                    is_error: true,
                });
                wake(&waker);
                return;
            }
            let mut status = clashcraft_tray::query_tun_service_status();
            let mut reachable = false;
            for _ in 0..25 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                status = clashcraft_tray::query_tun_service_status();
                if status == TunServiceStatus::Running && client_probe_service().is_some() {
                    reachable = true;
                    break;
                }
            }
            let notice = if reachable {
                Some((
                    crate::i18n::tr("TUN Service installed and running").to_owned(),
                    false,
                ))
            } else {
                None
            };
            let _ = tx.send(ClashEvent::ServiceStatusRefreshed {
                status,
                reachable,
                migrate_core: reachable,
                notice,
            });
            wake(&waker);
        });
    }

    /// Stops and removes `ClashCraftTunService` (elevating once via UAC if needed).
    pub fn uninstall_tun_service_action(&mut self) {
        if self.isolated {
            return;
        }
        let Ok(exe) = std::env::current_exe() else {
            self.push_error("Unable to resolve current executable path");
            return;
        };
        let elevated = self.is_elevated;
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let _ = client_service_stop_core();
            let op_res = if elevated {
                clashcraft_tray::stop_and_uninstall_tun_service()
            } else {
                let exe_s = exe.to_string_lossy().into_owned();
                craft_win_shell::native_shell_execute("runas", &exe_s, Some("--uninstall-service"), None)
            };
            if let Err(err) = op_res {
                let _ = tx.send(ClashEvent::Notice {
                    text: err,
                    is_error: true,
                });
                wake(&waker);
                return;
            }
            let mut status = clashcraft_tray::query_tun_service_status();
            for _ in 0..20 {
                std::thread::sleep(std::time::Duration::from_millis(200));
                status = clashcraft_tray::query_tun_service_status();
                if status == TunServiceStatus::NotInstalled {
                    break;
                }
            }
            let notice = if status == TunServiceStatus::NotInstalled {
                Some((crate::i18n::tr("TUN Service uninstalled").to_owned(), false))
            } else {
                None
            };
            let _ = tx.send(ClashEvent::ServiceStatusRefreshed {
                status,
                reachable: false,
                migrate_core: true,
                notice,
            });
            wake(&waker);
        });
    }

    /// Exports settings, custom rules, overrides, and all profiles into a single `.zip` archive off-thread.
    pub fn export_backup_zip(&mut self, dest_zip: PathBuf) {
        if self.isolated {
            return;
        }
        self.save_settings();
        let data_dir = self.data_dir.clone();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let res = write_backup_zip(&data_dir, &dest_zip);
            match res {
                Ok(()) => {
                    let _ = tx.send(ClashEvent::Notice {
                        text: crate::i18n::tr("Backup exported cleanly").to_owned(),
                        is_error: false,
                    });
                }
                Err(err) => {
                    let _ = tx.send(ClashEvent::Notice {
                        text: err,
                        is_error: true,
                    });
                }
            }
            wake(&waker);
        });
    }

    /// Restores settings, custom rules, overrides, and profiles from a `.zip` backup off-thread.
    pub fn import_backup_zip(&mut self, src_zip: PathBuf) {
        if self.isolated {
            return;
        }
        let data_dir = self.data_dir.clone();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let res = restore_backup_zip(&data_dir, &src_zip);
            let _ = tx.send(ClashEvent::BackupRestored(res));
            wake(&waker);
        });
    }

    /// Switches routing mode (`Rule` / `Global` / `Direct`) live without restarting `mihomo`.
    pub fn switch_mode(&mut self, mode: ProxyMode) {
        self.settings.mode = mode;
        self.save_settings();
        self.sync_runtime_state();
        let Some(client) = self.api_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let res = client.patch_mode(mode).map(|()| mode);
            let _ = tx.send(ClashEvent::ModeChanged(res));
            wake(&waker);
        });
    }

    /// Selects a proxy node inside a Selector group live, optionally closing stale sockets in that group.
    pub fn select_node(&mut self, group: String, node: String) {
        let Some(client) = self.api_client() else {
            return;
        };
        let auto_close = self.settings.auto_close_old_connections;
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let result = client.select_proxy(&group, &node);
            if result.is_ok()
                && auto_close
                && let Ok(conns) = client.get_connections()
            {
                for c in conns.connections {
                    if c.chains.iter().any(|ch| ch == &group) {
                        let _ = client.close_connection(&c.id);
                    }
                }
            }
            let _ = tx.send(ClashEvent::NodeSelected {
                group,
                node,
                result,
            });
            wake(&waker);
        });
    }

    fn cancel_active_group_test(&mut self) {
        if let Some(flag) = self.group_test_cancel.take() {
            flag.store(true, Ordering::Relaxed);
        }
        self.group_test_epoch = self.group_test_epoch.wrapping_add(1);
        self.group_test_remaining = 0;
        if let Some(group) = self.testing_group.take()
            && let Some(g) = self.proxies.groups.iter().find(|g| g.name == group)
        {
            for member in &g.all {
                self.testing_nodes.remove(member);
            }
        }
    }

    /// Tests single-node HTTP latency off-thread.
    pub fn test_node_delay(&mut self, node: String) {
        if self.testing_nodes.contains(&node) {
            return;
        }
        let Some(client) = self.api_client() else {
            return;
        };
        let url = match validate_latency_test_url(&self.settings.latency_test_url) {
            Ok(valid) => valid,
            Err(msg) => {
                self.push_error(crate::i18n::tr(msg));
                return;
            }
        };
        self.testing_nodes.insert(node.clone());
        let timeout = self.settings.latency_timeout_ms;
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let result = client.test_node_delay(&node, &url, timeout);
            let _ = tx.send(ClashEvent::NodeDelayTested { node, result });
            wake(&waker);
        });
    }

    /// Streams latency tests across all nodes in a proxy group using up to 8 concurrent workers.
    pub fn test_group_delay(&mut self, group: String) {
        if self.testing_group.as_deref() == Some(group.as_str()) {
            return;
        }
        let Some(client) = self.api_client() else {
            return;
        };
        let url = match validate_latency_test_url(&self.settings.latency_test_url) {
            Ok(valid) => valid,
            Err(msg) => {
                self.push_error(crate::i18n::tr(msg));
                return;
            }
        };
        let members: Vec<String> = self
            .proxies
            .groups
            .iter()
            .find(|g| g.name == group)
            .map(|g| {
                g.all
                    .iter()
                    .filter(|m| !matches!(m.as_str(), "REJECT" | "REJECT-DROP" | "PASS"))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if members.is_empty() {
            return;
        }
        self.cancel_active_group_test();
        let epoch = self.group_test_epoch;
        let cancel = Arc::new(AtomicBool::new(false));
        self.group_test_cancel = Some(Arc::clone(&cancel));
        self.testing_group = Some(group);
        self.group_test_remaining = members.len();
        for member in &members {
            self.testing_nodes.insert(member.clone());
        }
        let worker_count = members.len().min(8);
        let queue = Arc::new(Mutex::new(VecDeque::from(members)));
        let client = Arc::new(client);
        let url = Arc::new(url);
        let timeout = self.settings.latency_timeout_ms;
        for _ in 0..worker_count {
            let queue = Arc::clone(&queue);
            let client = Arc::clone(&client);
            let url = Arc::clone(&url);
            let cancel = Arc::clone(&cancel);
            let tx = self.tx.clone();
            let waker = Arc::clone(&self.waker);
            thread::spawn(move || {
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let next = queue.lock().pop_front();
                    let Some(node) = next else {
                        break;
                    };
                    let result = client.test_node_delay(&node, &url, timeout);
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let _ = tx.send(ClashEvent::GroupDelayStreamItem {
                        epoch,
                        node,
                        result,
                    });
                    wake(&waker);
                }
            });
        }
    }

    /// Toggles Windows WinINet system proxy takeover (using RAII snapshot & restore fuse).
    pub fn toggle_system_proxy(&mut self, enable: bool) {
        if self.isolated {
            self.settings.system_proxy_enabled = enable;
            return;
        }
        if enable {
            if matches!(self.core_state, CoreState::Stopped | CoreState::Error(_)) {
                self.start_core();
            }
            let was_active = self.proxy_ctrl.is_active();
            match self
                .proxy_ctrl
                .reassert(self.settings.mixed_port, &self.settings.system_proxy_bypass)
            {
                Ok(()) => {
                    self.settings.system_proxy_enabled = true;
                    self.save_settings();
                    self.sync_runtime_state();
                    if !was_active {
                        self.push_toast(
                            ToastTone::Success,
                            Some("sys_proxy"),
                            crate::i18n::tr("System Proxy enabled"),
                        );
                    }
                }
                Err(err) => self.push_toast(ToastTone::Error, Some("sys_proxy"), err),
            }
        } else {
            match self
                .proxy_ctrl
                .disable_and_restore_for_port(self.settings.mixed_port)
            {
                Ok(()) => {
                    self.settings.system_proxy_enabled = false;
                    self.save_settings();
                    self.sync_runtime_state();
                    self.push_toast(
                        ToastTone::Info,
                        Some("sys_proxy"),
                        crate::i18n::tr("System Proxy restored"),
                    );
                }
                Err(err) => self.push_toast(ToastTone::Error, Some("sys_proxy"), err),
            }
        }
    }

    /// Toggles TUN virtual NIC mode live via `PATCH /configs`, prompting for UAC elevation if needed.
    pub fn toggle_tun(&mut self, enable: bool) {
        if enable && !self.can_use_tun() {
            self.tun_needs_elevation_action = true;
            self.push_toast(
                ToastTone::Error,
                Some("tun"),
                crate::i18n::tr(
                    "TUN mode requires administrator privileges. Restart ClashCraft as Administrator to enable TUN.",
                ),
            );
            return;
        }
        self.tun_needs_elevation_action = false;
        self.settings.tun_enabled = enable;
        self.save_settings();
        self.sync_runtime_state();
        let Some(client) = self.api_client() else {
            return;
        };
        let stack = self.settings.tun_stack.clone();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let result = client.patch_tun(enable, &stack);
            let _ = tx.send(ClashEvent::TunPatched { enabled: enable, result });
            wake(&waker);
        });
    }

    /// Imports a remote subscription URL off-thread with optional `mihomo -t` validation.
    pub fn import_remote_profile(&mut self, name: Option<String>, url: String) {
        if self.isolated {
            return;
        }
        self.busy_label = Some(crate::i18n::tr("Importing subscription...").to_owned());
        let data_dir = self.data_dir.clone();
        let core_exe = self.resolved_core_path();
        let settings = self.settings.clone();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let mut store = ProfileStore::new(data_dir);
            match import_remote_profile(&mut store, name.as_deref(), &url, core_exe.as_deref(), &settings) {
                Ok(entry) => {
                    let profiles = store.list().unwrap_or_default();
                    let _ = tx.send(ClashEvent::ProfilesChanged {
                        profiles,
                        active_id: Some(entry.id),
                        notice: Some((
                            crate::i18n::tr_fmt("Imported profile: {name}", &[("name", &entry.name)]),
                            false,
                        )),
                    });
                }
                Err(err) => {
                    let _ = tx.send(ClashEvent::Notice {
                        text: err,
                        is_error: true,
                    });
                }
            }
            wake(&waker);
        });
    }

    /// Updates a stored remote subscription profile off-thread (rolls back cleanly on syntax error).
    pub fn update_profile(&mut self, profile_id: String) {
        if self.isolated {
            return;
        }
        self.busy_label = Some(crate::i18n::tr("Updating subscription...").to_owned());
        let data_dir = self.data_dir.clone();
        let core_exe = self.resolved_core_path();
        let settings = self.settings.clone();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let mut store = ProfileStore::new(data_dir);
            match update_remote_profile(&mut store, &profile_id, core_exe.as_deref(), &settings) {
                Ok(entry) => {
                    let profiles = store.list().unwrap_or_default();
                    let _ = tx.send(ClashEvent::ProfilesChanged {
                        profiles,
                        active_id: None,
                        notice: Some((
                            crate::i18n::tr_fmt("Updated profile: {name}", &[("name", &entry.name)]),
                            false,
                        )),
                    });
                }
                Err(err) => {
                    let _ = tx.send(ClashEvent::Notice {
                        text: err,
                        is_error: true,
                    });
                }
            }
            wake(&waker);
        });
    }

    /// Imports a local `.yaml` / `.yml` file off-thread.
    pub fn import_local_profile(&mut self, src_path: PathBuf) {
        if self.isolated {
            return;
        }
        self.busy_label = Some(crate::i18n::tr("Importing local profile...").to_owned());
        let data_dir = self.data_dir.clone();
        let core_exe = self.resolved_core_path();
        let settings = self.settings.clone();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let mut store = ProfileStore::new(data_dir);
            match import_local_yaml_profile(&mut store, &src_path, None, core_exe.as_deref(), &settings) {
                Ok(entry) => {
                    let profiles = store.list().unwrap_or_default();
                    let _ = tx.send(ClashEvent::ProfilesChanged {
                        profiles,
                        active_id: Some(entry.id),
                        notice: Some((
                            crate::i18n::tr_fmt("Imported profile: {name}", &[("name", &entry.name)]),
                            false,
                        )),
                    });
                }
                Err(err) => {
                    let _ = tx.send(ClashEvent::Notice {
                        text: err,
                        is_error: true,
                    });
                }
            }
            wake(&waker);
        });
    }

    /// Switches active profile and hot-reloads `runtime.yaml` if `mihomo` is running.
    pub fn activate_profile(&mut self, profile_id: String) {
        self.cancel_active_group_test();
        self.settings.active_profile_id = Some(profile_id);
        self.save_settings();
        if self.is_core_running() {
            self.hot_reload_active_profile();
        }
    }

    /// Deletes a stored profile from `ProfileStore`.
    pub fn delete_profile(&mut self, profile_id: &str) {
        if self.isolated {
            return;
        }
        let store = ProfileStore::new(self.data_dir.clone());
        match store.delete_profile(profile_id) {
            Ok(true) => {
                self.profiles = store.list().unwrap_or_default();
                if self.settings.active_profile_id.as_deref() == Some(profile_id) {
                    self.settings.active_profile_id = self.profiles.first().map(|p| p.id.clone());
                    self.save_settings();
                }
            }
            Ok(false) => {}
            Err(err) => self.push_error(err),
        }
    }

    pub fn refresh_proxies(&mut self) {
        let Some(client) = self.api_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let res = client.get_proxies();
            let _ = tx.send(ClashEvent::ProxiesLoaded(res));
            wake(&waker);
        });
    }

    pub fn refresh_rules(&mut self) {
        let Some(client) = self.api_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            let res = client.get_rules();
            let _ = tx.send(ClashEvent::RulesLoaded(res));
            wake(&waker);
        });
    }

    pub fn close_connection(&mut self, id: String) {
        let Some(client) = self.api_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            if let Err(err) = client.close_connection(&id) {
                let _ = tx.send(ClashEvent::Notice {
                    text: err,
                    is_error: true,
                });
            }
            wake(&waker);
        });
    }

    pub fn close_all_connections(&mut self) {
        let Some(client) = self.api_client() else {
            return;
        };
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            if let Err(err) = client.close_all_connections() {
                let _ = tx.send(ClashEvent::Notice {
                    text: err,
                    is_error: true,
                });
            }
            wake(&waker);
        });
    }

    /// Deterministic shutdown & WinINet system proxy restoration fuse (invoked on exit, disable, and Drop).
    pub fn shutdown_and_restore(&mut self) {
        self.cancel_active_group_test();
        self.testing_nodes.clear();
        self.stop_all_ws_streams();
        if !self.isolated {
            let _ = self
                .proxy_ctrl
                .disable_and_restore_for_port(self.settings.mixed_port);
            if self.service_mode_active {
                let _ = client_service_stop_core();
            }
        }
        self.core_manager.lock().stop();
        self.core_state = CoreState::Stopped;
        self.core_started_at = None;
        self.live_tun_verified = None;
        self.active_controller.clear();
        self.active_secret.clear();
        self.proxies = ProxiesSnapshot::default();
        self.connections = ConnectionsSnapshot::default();
        self.rules.clear();
        self.traffic_history.clear();
        self.clear_runtime_state_file();
        self.initialized = false;
    }

    fn hot_reload_active_profile(&mut self) {
        let Some(client) = self.api_client() else {
            return;
        };
        let yaml = self.load_active_profile_yaml();
        let runtime = synthesize_runtime_yaml(
            &yaml,
            &self.settings,
            &self.active_controller,
            &self.active_secret,
        );
        let runtime_path = self.data_dir.join("runtime.yaml");
        if let Err(e) = fs::write(&runtime_path, runtime.as_bytes()) {
            self.push_error(format!("Write runtime.yaml: {e}"));
            return;
        }
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        thread::spawn(move || {
            match client.reload_config(&runtime_path) {
                Ok(()) => {
                    if let Ok(snap) = client.get_proxies() {
                        let _ = tx.send(ClashEvent::ProxiesLoaded(Ok(snap)));
                    }
                    if let Ok(rules) = client.get_rules() {
                        let _ = tx.send(ClashEvent::RulesLoaded(Ok(rules)));
                    }
                }
                Err(err) => {
                    let _ = tx.send(ClashEvent::Notice {
                        text: err,
                        is_error: true,
                    });
                }
            }
            wake(&waker);
        });
    }

    fn api_client(&self) -> Option<ClashApiClient> {
        if self.active_controller.is_empty() {
            return None;
        }
        ClashApiClient::new(&self.active_controller, &self.active_secret).ok()
    }

    fn resolved_core_path(&self) -> Option<PathBuf> {
        if let Some(p) = self.core_probe.as_ref().map(|r| r.path.clone())
            && p.is_file()
        {
            return Some(p);
        }
        if let Some(p) = self.settings.core_path.clone()
            && p.is_file()
        {
            return Some(p);
        }
        None
    }

    fn load_active_profile_yaml(&self) -> String {
        let store = ProfileStore::new(self.data_dir.clone());
        if let Some(id) = self.settings.active_profile_id.as_deref()
            && let Ok(yaml) = store.read_yaml(id)
        {
            return yaml;
        }
        if let Some(first) = self.profiles.first()
            && let Ok(yaml) = store.read_yaml(&first.id)
        {
            return yaml;
        }
        generate_minimal_fallback_yaml().to_owned()
    }

    fn apply_event(&mut self, ev: ClashEvent) {
        match ev {
            ClashEvent::CoreProbed(res) => {
                // Keep `settings.core_path` as `None` when using the built-in bundled kernel so future
                // ClashCraft upgrades automatically pick up the updated bundled `mihomo.exe`.
                if let Some(ref probe) = res
                    && probe.is_bundled
                {
                    self.settings.core_path = None;
                }
                self.core_probe = res;
                // Always-on managed kernel: start `mihomo.exe` automatically as soon as ClashCraft opens.
                if self.core_probe.is_some() && !self.is_core_running() {
                    self.pending_auto_start_with_tun = false;
                    self.start_core();
                }
            }
            ClashEvent::CoreInstalled(res) => {
                self.busy_label = None;
                match res {
                    Ok(probe) => {
                        let ver = probe.version.clone();
                        self.settings.core_path = (!probe.is_bundled).then(|| probe.path.clone());
                        self.core_probe = Some(probe);
                        self.save_settings();
                        self.teardown_core_for_restart();
                        self.start_core();
                        self.push_success(crate::i18n::tr_fmt(
                            "Mihomo core ready: {ver}",
                            &[("ver", &ver)],
                        ));
                    }
                    Err(err) => self.push_error(err),
                }
            }
            ClashEvent::CoreStarted {
                via_service,
                result,
            } => self.apply_core_started(via_service, result),
            ClashEvent::ServiceStatusRefreshed {
                status,
                reachable,
                migrate_core,
                notice,
            } => {
                self.tun_service_status = status;
                self.service_mode_active = reachable;
                if let Some((msg, is_err)) = notice {
                    if is_err {
                        self.push_error(msg);
                    } else {
                        self.push_success(msg);
                    }
                }
                if migrate_core {
                    self.teardown_core_for_restart();
                    self.start_core();
                }
            }
            ClashEvent::ExitIpProbed(res) => {
                self.exit_ip_probing = false;
                match res {
                    Ok(info) => self.exit_ip_info = Some(info),
                    Err(err) => self.push_error(err),
                }
            }
            ClashEvent::GeoDataUpdated(res) => {
                self.busy_label = None;
                match res {
                    Ok(n) => {
                        if self.is_core_running() {
                            self.hot_reload_active_profile();
                        }
                        let ns = n.to_string();
                        self.push_success(crate::i18n::tr_fmt(
                            "Updated {0} GeoData database(s)",
                            &[("0", &ns)],
                        ));
                    }
                    Err(err) => self.push_error(err),
                }
            }
            ClashEvent::BackupRestored(res) => match res {
                Ok((restored_settings, restored_profiles)) => {
                    self.settings = restored_settings;
                    self.profiles = restored_profiles;
                    self.port_draft = self.settings.mixed_port.to_string();
                    self.latency_url_draft = self.settings.latency_test_url.clone();
                    self.bypass_draft = self.settings.system_proxy_bypass.clone();
                    self.yaml_override_draft = self.settings.yaml_override.clone();
                    crate::i18n::set_language_code(&self.settings.language);
                    if self.is_core_running() {
                        self.hot_reload_active_profile();
                    }
                    self.push_success(crate::i18n::tr("Backup restored cleanly"));
                }
                Err(err) => self.push_error(err),
            },
            ClashEvent::ModeChanged(Err(err)) => {
                self.push_toast(ToastTone::Error, Some("mode"), err);
            }
            ClashEvent::ModeChanged(Ok(_)) => {
                self.sync_runtime_state();
            }
            ClashEvent::TunPatched { enabled, result } => match result {
                Ok(()) => {
                    self.live_tun_verified = Some(enabled);
                    self.sync_runtime_state();
                    self.refresh_configs_summary();
                    if enabled {
                        self.push_toast(
                            ToastTone::Success,
                            Some("tun"),
                            crate::i18n::tr("TUN mode enabled"),
                        );
                    } else {
                        self.push_toast(
                            ToastTone::Info,
                            Some("tun"),
                            crate::i18n::tr("TUN mode disabled"),
                        );
                    }
                }
                Err(err) => {
                    self.settings.tun_enabled = !enabled;
                    self.save_settings();
                    self.sync_runtime_state();
                    self.push_toast(ToastTone::Error, Some("tun"), err);
                }
            },
            ClashEvent::ConfigsVerified(Ok(cfg)) => {
                self.settings.mode = cfg.mode;
                self.live_tun_verified = Some(cfg.tun_enabled);
                self.sync_runtime_state();
            }
            ClashEvent::ConfigsVerified(Err(_)) => {}
            ClashEvent::ProxiesLoaded(Ok(snap)) => {
                if self.selected_group.as_deref().is_none_or(|g| {
                    !snap.groups.iter().any(|item| item.name == g && !item.hidden)
                }) {
                    self.selected_group = snap
                        .groups
                        .iter()
                        .find(|g| !g.hidden)
                        .map(|g| g.name.clone());
                }
                self.proxies = snap;
            }
            ClashEvent::ProxiesLoaded(Err(err)) => self.push_error(err),
            ClashEvent::NodeSelected {
                group,
                node,
                result,
            } => match result {
                Ok(()) => {
                    if let Some(g) = self.proxies.groups.iter_mut().find(|g| g.name == group) {
                        g.now = node;
                    }
                }
                Err(err) => self.push_error(err),
            },
            ClashEvent::NodeDelayTested { node, result } => {
                self.testing_nodes.remove(&node);
                if let Some(item) = self.proxies.nodes.get_mut(&node) {
                    match result {
                        Ok(ms) if ms > 0 => {
                            item.delay_ms = Some(ms);
                            self.failed_delay_nodes.remove(&node);
                        }
                        _ => {
                            item.delay_ms = None;
                            self.failed_delay_nodes.insert(node);
                        }
                    }
                }
            }
            ClashEvent::GroupDelayStreamItem {
                epoch,
                node,
                result,
            } => {
                self.apply_group_delay_stream_item(epoch, &node, result);
            }
            ClashEvent::RulesLoaded(Ok(rules)) => self.rules = rules,
            ClashEvent::RulesLoaded(Err(err)) => self.push_error(err),
            ClashEvent::ConnectionsLoaded(Ok(snap)) => self.apply_connections_snapshot(snap),
            ClashEvent::ConnectionsLoaded(Err(_)) => {}
            ClashEvent::TrafficTick(sample) => {
                if self.traffic_history.len() >= TRAFFIC_HISTORY_CAP {
                    self.traffic_history.pop_front();
                }
                self.traffic_history.push_back(sample);
            }
            ClashEvent::LogReceived(entry) => {
                if !self.log_paused {
                    if self.logs.len() >= LOG_BUFFER_CAP {
                        self.logs.pop_front();
                    }
                    self.logs.push_back(entry);
                }
            }
            ClashEvent::ProfilesChanged {
                profiles,
                active_id,
                notice,
            } => self.apply_profiles_changed(profiles, active_id, notice),
            ClashEvent::DiagnosisCheckReady { epoch, check } => {
                self.apply_diagnosis_check_ready(epoch, check);
            }
            ClashEvent::DiagnosisFinished { epoch, report } => {
                self.apply_diagnosis_finished(epoch, report);
            }
            ClashEvent::Update(ev) => {
                self.apply_update_event(ev);
            }
            ClashEvent::Notice { text, is_error } => {
                self.busy_label = None;
                if is_error {
                    self.push_error(text);
                } else {
                    self.push_info(text);
                }
            }
        }
    }

    fn apply_diagnosis_check_ready(
        &mut self,
        epoch: u64,
        check: clashcraft_core::DiagnosisCheck,
    ) {
        if epoch != self.diagnosis_epoch || !self.diagnosis_running {
            return;
        }
        if let Some(existing) = self
            .diagnosis_live_checks
            .iter_mut()
            .find(|c| c.id == check.id)
        {
            *existing = check;
        } else {
            self.diagnosis_live_checks.push(check);
        }
    }

    fn apply_diagnosis_finished(&mut self, epoch: u64, report: DiagnosisReport) {
        if epoch == self.diagnosis_epoch {
            self.diagnosis_running = false;
            self.diagnosis_live_checks.clear();
            self.diagnosis_report = Some(report);
        }
    }

    fn apply_update_event(&mut self, ev: UpdateEvent) {
        match ev {
            UpdateEvent::Checked { silent, result } => match result {
                Ok(UpdateCheckResult::Available(info)) => {
                    let ver = info.version.clone();
                    self.update_state = AppUpdateState::Available(info);
                    self.push_toast(
                        ToastTone::Info,
                        Some("app_update"),
                        crate::i18n::tr_fmt("New version available: v{ver}", &[("ver", &ver)]),
                    );
                }
                Ok(UpdateCheckResult::UpToDate { .. }) => {
                    if !silent {
                        self.update_state = AppUpdateState::UpToDate;
                        self.push_toast(
                            ToastTone::Success,
                            Some("app_update"),
                            crate::i18n::tr("Up to date").to_owned(),
                        );
                    }
                }
                Err(err) => {
                    if !silent {
                        self.update_state = AppUpdateState::Error(err.clone());
                        self.push_error(err);
                    }
                }
            },
            UpdateEvent::Progress { downloaded, total } => {
                if let AppUpdateState::Downloading {
                    downloaded: ref mut d,
                    total: ref mut t,
                    ..
                } = self.update_state
                {
                    *d = downloaded;
                    *t = total;
                }
            }
            UpdateEvent::Downloaded { info, result } => {
                self.update_cancel = None;
                match result {
                    Ok(installer_path) => {
                        self.update_state = AppUpdateState::ReadyToInstall {
                            info,
                            installer_path,
                        };
                        self.push_toast(
                            ToastTone::Success,
                            Some("app_update"),
                            crate::i18n::tr("Update ready").to_owned(),
                        );
                    }
                    Err(err) => {
                        if err == "Download canceled" {
                            self.update_state = AppUpdateState::Available(info);
                        } else {
                            self.update_state = AppUpdateState::Error(err.clone());
                            self.push_error(err);
                        }
                    }
                }
            }
        }
    }

    fn apply_core_started(&mut self, via_service: bool, result: Result<CoreRunningInfo, String>) {
        self.service_mode_active = via_service;
        if via_service {
            self.tun_service_status = TunServiceStatus::Running;
        }
        match result {
            Ok(info) => {
                self.auto_restart_attempts = 0;
                self.active_controller = info.controller_addr.clone();
                self.active_secret = info.secret;
                self.core_state = CoreState::Running {
                    version: info.version,
                    controller_addr: info.controller_addr,
                    pid: info.pid,
                };
                self.core_started_at = Some(web_time::Instant::now());
                self.refresh_proxies();
                self.refresh_rules();
                self.refresh_configs_summary();
                if !self.isolated && self.settings.system_proxy_enabled {
                    let _ = self.proxy_ctrl.reassert(
                        self.settings.mixed_port,
                        &self.settings.system_proxy_bypass,
                    );
                }
                self.sync_runtime_state();
            }
            Err(err) => {
                self.core_state = CoreState::Error(err.clone());
                self.clear_runtime_state_file();
                self.push_error(err);
            }
        }
    }

    fn apply_group_delay_stream_item(
        &mut self,
        epoch: u64,
        node: &str,
        result: Result<u32, String>,
    ) {
        if epoch != self.group_test_epoch {
            return;
        }
        self.testing_nodes.remove(node);
        self.record_node_delay(node, result.unwrap_or(0));
        self.group_test_remaining = self.group_test_remaining.saturating_sub(1);
        if self.group_test_remaining == 0 {
            self.testing_group = None;
            self.group_test_cancel = None;
        }
    }

    fn record_node_delay(&mut self, name: &str, ms: u32) {
        if let Some(node) = self.proxies.nodes.get_mut(name) {
            if ms > 0 {
                node.delay_ms = Some(ms);
                self.failed_delay_nodes.remove(name);
            } else {
                node.delay_ms = None;
                self.failed_delay_nodes.insert(name.to_owned());
            }
        }
    }

    fn apply_profiles_changed(
        &mut self,
        profiles: Vec<ProfileEntry>,
        active_id: Option<String>,
        notice: Option<(String, bool)>,
    ) {
        self.busy_label = None;
        self.profiles = profiles;
        if let Some(id) = active_id {
            self.settings.active_profile_id = Some(id);
            self.save_settings();
        }
        if self.is_core_running() {
            self.hot_reload_active_profile();
        }
        if let Some((msg, is_err)) = notice {
            if is_err {
                self.push_error(msg);
            } else {
                self.push_success(msg);
            }
        }
    }

    fn apply_connections_snapshot(&mut self, snap: ConnectionsSnapshot) {
        if !self.connections_paused {
            self.connections = snap;
        }
    }

    fn sync_ws_streams(&mut self, tab_visible: bool) {
        let running = self.is_core_running() && !self.active_controller.is_empty();
        let want_traffic = running && tab_visible;
        let want_connections = running
            && tab_visible
            && matches!(self.active_view, ClashViewTab::Overview | ClashViewTab::Connections);
        let want_logs = running && tab_visible && self.active_view == ClashViewTab::Logs;

        if want_traffic && self.traffic_stream.is_none() {
            self.traffic_stream = Some(self.spawn_traffic_stream());
        } else if !want_traffic && let Some(mut s) = self.traffic_stream.take() {
            s.stop();
        }

        if want_connections && self.connections_stream.is_none() {
            self.connections_stream = Some(self.spawn_connections_stream());
        } else if !want_connections && let Some(mut s) = self.connections_stream.take() {
            s.stop();
        }

        if want_logs && self.logs_stream.is_none() {
            self.logs_stream = Some(self.spawn_logs_stream());
        } else if !want_logs && let Some(mut s) = self.logs_stream.take() {
            s.stop();
        }
    }

    fn stop_all_ws_streams(&mut self) {
        if let Some(mut s) = self.traffic_stream.take() {
            s.stop();
        }
        if let Some(mut s) = self.connections_stream.take() {
            s.stop();
        }
        if let Some(mut s) = self.logs_stream.take() {
            s.stop();
        }
    }

    fn spawn_traffic_stream(&self) -> ManagedWsStream {
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let addr = self.active_controller.clone();
        let secret = self.active_secret.clone();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        let handle = thread::spawn(move || {
            let _ = stream_ws_text_frames(
                WsStreamConfig {
                    controller_addr: &addr,
                    path_and_query: "/traffic",
                    secret: &secret,
                },
                &cancel_bg,
                |msg| {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(msg) {
                        let sample = TrafficSample {
                            up_bytes_per_sec: v.get("up").and_then(serde_json::Value::as_u64).unwrap_or(0),
                            down_bytes_per_sec: v.get("down").and_then(serde_json::Value::as_u64).unwrap_or(0),
                        };
                        let _ = tx.send(ClashEvent::TrafficTick(sample));
                        wake(&waker);
                    }
                },
            );
        });
        ManagedWsStream {
            cancel,
            handle: Some(handle),
        }
    }

    fn spawn_connections_stream(&self) -> ManagedWsStream {
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let addr = self.active_controller.clone();
        let secret = self.active_secret.clone();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        let handle = thread::spawn(move || {
            let _ = stream_ws_text_frames(
                WsStreamConfig {
                    controller_addr: &addr,
                    path_and_query: "/connections",
                    secret: &secret,
                },
                &cancel_bg,
                |msg| {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(msg) {
                        let snap = clashcraft_core::api_client::parse_connections_json(&v);
                        let _ = tx.send(ClashEvent::ConnectionsLoaded(Ok(snap)));
                        wake(&waker);
                    }
                },
            );
        });
        ManagedWsStream {
            cancel,
            handle: Some(handle),
        }
    }

    fn spawn_logs_stream(&self) -> ManagedWsStream {
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let addr = self.active_controller.clone();
        let secret = self.active_secret.clone();
        let tx = self.tx.clone();
        let waker = Arc::clone(&self.waker);
        let handle = thread::spawn(move || {
            let _ = stream_ws_text_frames(
                WsStreamConfig {
                    controller_addr: &addr,
                    path_and_query: "/logs?level=info",
                    secret: &secret,
                },
                &cancel_bg,
                |msg| {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(msg) {
                        let level = v
                            .get("type")
                            .and_then(serde_json::Value::as_str)
                            .map(LogLevel::from_api_str)
                            .unwrap_or(LogLevel::Info);
                        let payload = v
                            .get("payload")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        let ts = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs() as i64);
                        let _ = tx.send(ClashEvent::LogReceived(LogEntry {
                            level,
                            payload,
                            timestamp_secs: ts,
                        }));
                        wake(&waker);
                    }
                },
            );
        });
        ManagedWsStream {
            cancel,
            handle: Some(handle),
        }
    }

    /// Re-verifies a manually supplied path on disk without copying.
    pub fn probe_explicit_path(&self, path: &Path) -> Result<CoreProbeResult, String> {
        probe_core_binary(path)
    }

    pub fn push_toast(
        &mut self,
        tone: ToastTone,
        key: Option<&'static str>,
        msg: impl Into<String>,
    ) {
        if let Some(k) = key {
            self.pending_notifications.retain(|n| n.key != Some(k));
        }
        let duration_secs = match tone {
            ToastTone::Error => 4.5,
            ToastTone::Success => 2.4,
            ToastTone::Info => 2.2,
        };
        self.pending_notifications.push(ToastNotice {
            tone,
            key,
            message: msg.into(),
            duration_secs,
            created_at: web_time::Instant::now(),
        });
    }

    pub fn push_info(&mut self, msg: impl Into<String>) {
        self.push_toast(ToastTone::Info, None, msg);
    }

    pub fn push_success(&mut self, msg: impl Into<String>) {
        self.push_toast(ToastTone::Success, None, msg);
    }

    pub fn push_error(&mut self, msg: impl Into<String>) {
        self.push_toast(ToastTone::Error, None, msg);
    }
}

impl Drop for ClashPanelHost {
    fn drop(&mut self) {
        self.shutdown_and_restore();
    }
}

fn wake(waker: &WakeCallback) {
    if let Some(f) = waker.lock().clone() {
        f();
    }
}

fn write_backup_zip(data_dir: &Path, dest_zip: &Path) -> Result<(), String> {
    use std::io::Write as _;
    let file = fs::File::create(dest_zip).map_err(|e| format!("Create backup zip: {e}"))?;
    let mut writer = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    for rel in ["settings.json", "profiles.json"] {
        let p = data_dir.join(rel);
        if p.is_file()
            && let Ok(bytes) = fs::read(&p)
        {
            writer
                .start_file(rel, opts)
                .map_err(|e| format!("Zip {rel}: {e}"))?;
            writer
                .write_all(&bytes)
                .map_err(|e| format!("Write zip {rel}: {e}"))?;
        }
    }

    let profiles_dir = data_dir.join("profiles");
    if let Ok(entries) = fs::read_dir(&profiles_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && let Some(name) = path.file_name().and_then(|n| n.to_str())
                && let Ok(bytes) = fs::read(&path)
            {
                let zip_name = format!("profiles/{name}");
                writer
                    .start_file(&zip_name, opts)
                    .map_err(|e| format!("Zip {zip_name}: {e}"))?;
                writer
                    .write_all(&bytes)
                    .map_err(|e| format!("Write zip {zip_name}: {e}"))?;
            }
        }
    }

    writer
        .finish()
        .map_err(|e| format!("Finalize backup zip: {e}"))?;
    Ok(())
}

fn restore_backup_zip(
    data_dir: &Path,
    src_zip: &Path,
) -> Result<(ClashSettings, Vec<ProfileEntry>), String> {
    use std::io::Read as _;
    let file = fs::File::open(src_zip).map_err(|e| format!("Open backup zip: {e}"))?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Read backup zip: {e}"))?;
    fs::create_dir_all(data_dir.join("profiles"))
        .map_err(|e| format!("Create data dir: {e}"))?;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("Read zip entry: {e}"))?;
        let name = entry
            .name()
            .map_err(|e| format!("Invalid zip entry name: {e}"))?
            .replace('\\', "/");
        if name.contains("..") || name.starts_with('/') {
            continue;
        }
        let target = if name == "settings.json" || name == "profiles.json" {
            data_dir.join(&name)
        } else if let Some(leaf) = name.strip_prefix("profiles/")
            && !leaf.is_empty()
            && !leaf.contains('/')
        {
            data_dir.join("profiles").join(leaf)
        } else {
            continue;
        };
        let mut buf = Vec::new();
        entry
            .read_to_end(&mut buf)
            .map_err(|e| format!("Extract {name}: {e}"))?;
        clashcraft_core::write_atomic_bytes(&target, &buf)
            .map_err(|e| format!("Save {name}: {e}"))?;
    }

    let settings = load_settings_from_dir(data_dir);
    let profiles = ProfileStore::new(data_dir.to_path_buf())
        .list()
        .unwrap_or_default();
    Ok((settings, profiles))
}
