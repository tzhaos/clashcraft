//! Headless `#![forbid(unsafe_code)]` Clash (`mihomo`) proxy kernel management crate for FileCraft.
//!
//! Architecture:
//! - [`model`]: Strongly typed settings, profiles, proxy groups/nodes, connections, rules, traffic, and core state
//! - [`profiles`]: Pure-Rust runtime YAML synthesizer, proxy counter, fallback config, and atomic `ProfileStore`
//! - [`api_client`]: Loopback-only `mihomo` REST controller client (`Bearer` auth, `.proxy(None)` anti-loop)
//! - [`ws_stream`]: Pure-Rust RFC 6455 loopback WebSocket client for `/traffic`, `/connections`, `/logs`
//! - [`core_manager`]: `mihomo` child process lifecycle manager (`-t` config validation, `CREATE_NO_WINDOW`, `Drop` cleanup)

#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod api_client;
pub mod core_installer;
pub mod core_manager;
pub mod diagnostics;
pub mod model;
pub mod network_analysis;
pub mod profiles;
pub mod runtime_state;
pub mod service_ipc;
pub mod subscriptions;
pub mod system_proxy;
pub mod updater;
pub mod ws_stream;

pub use api_client::{
    ClashApiClient, CoreConfigsSummary, percent_encode_path_segment, percent_encode_query_value,
};
pub use core_installer::{
    CoreProbeResult, bundled_core_candidates, discover_existing_core, import_local_core,
    is_bundled_core_path, managed_core_path, parse_mihomo_version_output, probe_core_binary,
};
pub use core_manager::{ClashCoreManager, CoreRunningInfo};
pub use diagnostics::{ExitIpInfo, parse_exit_ip_json, probe_exit_ip, update_geodata_files};
pub use network_analysis::{
    CheckStatus, DiagnosisCategory, DiagnosisCheck, DiagnosisConfidence, DiagnosisInput,
    DiagnosisReport, RepairAction, run_network_diagnosis, run_network_diagnosis_with_progress,
};
pub use model::{
    ActiveConnection, ClashSettings, ConnectionsSnapshot, CoreState, CustomRule, LogEntry,
    LogLevel, ProfileEntry, ProxiesSnapshot, ProxyGroup, ProxyGroupType, ProxyMode, ProxyNode,
    RuleItem, SubscriptionUserInfo, TrafficSample, default_windows_proxy_bypass,
    expected_status_for_delay_url, parse_subscription_userinfo, validate_latency_test_url,
};
pub use profiles::{
    ProfileStore, count_yaml_proxies, default_clash_data_dir, generate_minimal_fallback_yaml,
    is_portable_mode, synthesize_runtime_yaml, write_atomic_bytes,
};
pub use runtime_state::{
    ClashRuntimeState, clear_runtime_state, load_runtime_state, load_settings_from_dir,
    mode_from_tray_u8, mode_to_tray_u8, runtime_state_path, save_runtime_state,
    save_settings_to_dir,
};
pub use service_ipc::{
    SERVICE_IPC_ADDR, ServiceHealth, client_probe_service, client_service_start_core,
    client_service_stop_core, run_service_ipc_server, service_token_path,
};
pub use subscriptions::{
    FetchedSubscription, extract_profile_name, fetch_subscription_url, import_local_yaml_profile,
    import_remote_profile, parse_clash_deep_link, update_remote_profile,
    validate_yaml_looks_like_clash,
};
pub use system_proxy::{
    SystemProxyController, clear_stale_loopback_proxy, get_live_system_proxy,
    is_loopback_proxy_server, wait_for_local_port,
};
pub use updater::{
    CHECKSUMS_ASSET_NAME, GITHUB_RELEASES_API, GITHUB_RELEASES_PAGE, ReleaseUpdateInfo,
    SETUP_ASSET_NAME, UpdateCheckResult, check_github_release, compute_file_sha256,
    download_verified_installer, is_allowed_release_url, is_newer_version, parse_semver,
    parse_sha256_for_asset,
};
pub use ws_stream::{WsStreamConfig, stream_ws_text_frames};
