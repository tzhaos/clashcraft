//! Isolated Win32 System Tray (`Shell_NotifyIconW`), native popup menu, zero-drop close-to-tray
//! window visibility (`SW_HIDE` / `SW_SHOW`), and `HKCU\...\Run\ClashCraft` autostart helpers.
//!
//! All `unsafe` Win32 FFI in the ClashCraft repository is strictly confined to this crate with
//! RAII resource guards (`PopupMenuGuard`, `RegKeyGuard`), keeping `clashcraft-core`,
//! `clashcraft-ui`, and `apps/clashcraft` 100% `#![forbid(unsafe_code)]`.

#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]

pub mod service;

pub use service::{
    TUN_SERVICE_NAME, TunServiceStatus, install_and_start_tun_service, query_tun_service_status,
    run_windows_service_dispatcher, stop_and_uninstall_tun_service,
};

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};

use parking_lot::Mutex;

/// Visual mode of the system tray icon reflecting active system traffic takeover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrayIconMode {
    /// Neither System Proxy nor TUN is enabled (Standby / Slate Gray icon).
    #[default]
    Idle,
    /// System Proxy (WinINet) is active; TUN is off (Apple System Blue icon).
    SystemProxy,
    /// TUN Virtual NIC (L3) is active; System Proxy is off (Apple Emerald Green icon).
    Tun,
    /// Both System Proxy and TUN Virtual NIC are active (Apple Indigo-Purple icon).
    SystemProxyAndTun,
}

/// Live proxy & localization snapshot mirrored to the system tray icon, menu, and tooltip.
#[derive(Clone, Debug)]
pub struct TrayVisualState {
    pub system_proxy: bool,
    pub tun_enabled: bool,
    /// `0 = Rule`, `1 = Global`, `2 = Direct`.
    pub proxy_mode: u8,
    pub is_zh: bool,
    pub tooltip: String,
    pub primary_group: String,
    pub active_node: String,
    pub quick_nodes: Vec<String>,
}

impl TrayVisualState {
    /// Resolves which mode-specific tray icon should be displayed on the Windows taskbar.
    #[must_use]
    pub const fn icon_mode(&self) -> TrayIconMode {
        match (self.system_proxy, self.tun_enabled) {
            (false, false) => TrayIconMode::Idle,
            (true, false) => TrayIconMode::SystemProxy,
            (false, true) => TrayIconMode::Tun,
            (true, true) => TrayIconMode::SystemProxyAndTun,
        }
    }
}

impl Default for TrayVisualState {
    fn default() -> Self {
        Self {
            system_proxy: false,
            tun_enabled: false,
            proxy_mode: 0,
            is_zh: true,
            tooltip: "ClashCraft".to_owned(),
            primary_group: String::new(),
            active_node: String::new(),
            quick_nodes: Vec::new(),
        }
    }
}

/// User actions emitted from the ClashCraft system tray icon or popup menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayAction {
    ShowMainWindow,
    ToggleSystemProxy,
    ToggleTun,
    SetProxyMode(u8),
    SelectNode(String, String),
    QuitApp,
}

static MAIN_WINDOW_HWND: AtomicIsize = AtomicIsize::new(0);

/// Records the top-level `HWND` of the main ClashCraft window so the tray thread and single-instance
/// IPC wakeup can hide (`SW_HIDE`) or restore (`SW_SHOW` + `SetForegroundWindow`) it instantaneously.
pub fn register_main_window_hwnd(hwnd: isize) {
    if hwnd != 0 {
        MAIN_WINDOW_HWND.store(hwnd, Ordering::Release);
    }
}

/// Hides the registered main ClashCraft window to the system tray without terminating `mihomo.exe`.
pub fn hide_main_window() -> bool {
    let hwnd = MAIN_WINDOW_HWND.load(Ordering::Acquire);
    if hwnd == 0 {
        return false;
    }
    #[cfg(windows)]
    {
        win32::hide_hwnd(hwnd)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Restores and foregrounds the registered main ClashCraft window from the system tray.
pub fn show_and_focus_main_window() -> bool {
    let hwnd = MAIN_WINDOW_HWND.load(Ordering::Acquire);
    if hwnd == 0 {
        return false;
    }
    #[cfg(windows)]
    {
        win32::show_and_focus_hwnd(hwnd)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Discovers the current process's visible top-level window if not yet registered, and caches it.
pub fn discover_and_register_current_process_window() -> Option<isize> {
    let existing = MAIN_WINDOW_HWND.load(Ordering::Acquire);
    if existing != 0 {
        return Some(existing);
    }
    #[cfg(windows)]
    {
        if let Some(h) = win32::find_current_process_top_window() {
            MAIN_WINDOW_HWND.store(h, Ordering::Release);
            return Some(h);
        }
    }
    None
}

/// Returns `true` when the active Windows user UI language is Chinese (`LANG_CHINESE = 0x04`).
#[must_use]
pub fn is_system_ui_language_zh() -> bool {
    #[cfg(windows)]
    {
        win32::query_user_ui_lang_is_zh()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Checks whether `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ClashCraft` is registered.
#[must_use]
pub fn is_autostart_enabled() -> bool {
    #[cfg(windows)]
    {
        win32::query_autostart_registered()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Registers or removes `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ClashCraft` (no UAC).
pub fn set_autostart_enabled(exe_path: &Path, enabled: bool, silent_minimized: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        win32::write_autostart_registry(exe_path, enabled, silent_minimized)
    }
    #[cfg(not(windows))]
    {
        let _ = (exe_path, enabled, silent_minimized);
        Ok(())
    }
}

/// Checks whether `HKCU\Software\Classes\clash\shell\open\command` points to ClashCraft.
#[must_use]
pub fn is_clash_scheme_registered() -> bool {
    #[cfg(windows)]
    {
        win32::query_clash_scheme_registered()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Registers or unregisters `clash://` and `mihomo://` URL handlers under `HKCU\Software\Classes` (no UAC).
pub fn set_clash_scheme_registered(exe_path: &Path, enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        win32::write_clash_scheme_registry(exe_path, enabled)
    }
    #[cfg(not(windows))]
    {
        let _ = (exe_path, enabled);
        Ok(())
    }
}

/// RAII handle to the live background Win32 system tray icon & popup menu thread.
pub struct ClashTrayHost {
    shared: Arc<Mutex<TrayVisualState>>,
    rx: Receiver<TrayAction>,
    msg_hwnd: Arc<AtomicIsize>,
    worker: Option<JoinHandle<()>>,
}

impl ClashTrayHost {
    /// Spawns the in-process system tray icon host. `on_wake` is invoked immediately whenever a
    /// tray action arrives so `egui` wakes from idle without polling delay.
    #[must_use]
    pub fn spawn(initial: TrayVisualState, on_wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let shared = Arc::new(Mutex::new(initial));
        let (tx, rx) = mpsc::channel();
        let msg_hwnd = Arc::new(AtomicIsize::new(0));

        #[cfg(windows)]
        let worker = {
            let shared_cl = Arc::clone(&shared);
            let hwnd_slot = Arc::clone(&msg_hwnd);
            thread::Builder::new()
                .name("clashcraft-tray".to_owned())
                .spawn(move || {
                    win32::run_tray_message_loop(shared_cl, tx, on_wake, hwnd_slot);
                })
                .ok()
        };
        #[cfg(not(windows))]
        let worker = {
            let _ = (tx, on_wake);
            None
        };

        Self {
            shared,
            rx,
            msg_hwnd,
            worker,
        }
    }

    /// Pushes updated proxy state, dynamic mode icon, & tooltip text to the live tray icon.
    pub fn update_state(&self, next: TrayVisualState) {
        {
            let mut guard = self.shared.lock();
            if guard.system_proxy == next.system_proxy
                && guard.tun_enabled == next.tun_enabled
                && guard.proxy_mode == next.proxy_mode
                && guard.is_zh == next.is_zh
                && guard.tooltip == next.tooltip
            {
                return;
            }
            *guard = next;
        }
        #[cfg(windows)]
        {
            let h = self.msg_hwnd.load(Ordering::Acquire);
            if h != 0 {
                win32::post_refresh_tray(h);
            }
        }
    }

    /// Drains all pending tray menu / click actions without blocking.
    pub fn drain_actions(&self) -> Vec<TrayAction> {
        let mut out = Vec::new();
        while let Ok(act) = self.rx.try_recv() {
            out.push(act);
        }
        out
    }
}

impl Drop for ClashTrayHost {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            let h = self.msg_hwnd.swap(0, Ordering::AcqRel);
            if h != 0 {
                win32::post_quit_to_tray_hwnd(h);
            }
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::mpsc::Sender;

    use parking_lot::Mutex;

    use super::{TrayAction, TrayIconMode, TrayVisualState, show_and_focus_main_window};

    type Hwnd = isize;
    type Hmenu = isize;
    type Hicon = isize;
    type Hinstance = isize;
    type Hkey = isize;
    type Wparam = usize;
    type Lparam = isize;
    type Lresult = isize;

    const WM_DESTROY: u32 = 0x0002;
    const WM_CLOSE: u32 = 0x0010;
    const WM_COMMAND: u32 = 0x0111;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_CONTEXTMENU: u32 = 0x007B;
    const WM_APP: u32 = 0x8000;
    const WM_TRAY_CALLBACK: u32 = WM_APP + 41;
    const WM_TRAY_REFRESH: u32 = WM_APP + 42;

    const NIM_ADD: u32 = 0x0000_0000;
    const NIM_MODIFY: u32 = 0x0000_0001;
    const NIM_DELETE: u32 = 0x0000_0002;
    const NIF_MESSAGE: u32 = 0x0000_0001;
    const NIF_ICON: u32 = 0x0000_0002;
    const NIF_TIP: u32 = 0x0000_0004;

    const IMAGE_ICON: u32 = 1;
    const LR_DEFAULTSIZE: u32 = 0x0000_0040;
    const LR_SHARED: u32 = 0x0000_8000;
    const SM_CXSMICON: i32 = 49;
    const SM_CYSMICON: i32 = 50;

    /// Resource group IDs embedded into `clashcraft.exe` by `apps/clashcraft/build.rs`.
    const RES_ICON_APP: usize = 1;
    const RES_ICON_TRAY_IDLE: usize = 2;
    const RES_ICON_TRAY_SYSPROXY: usize = 3;
    const RES_ICON_TRAY_TUN: usize = 4;
    const RES_ICON_TRAY_DUAL: usize = 5;

    const MF_STRING: u32 = 0x0000_0000;
    const MF_GRAYED: u32 = 0x0000_0001;
    const MF_CHECKED: u32 = 0x0000_0008;
    const MF_POPUP: u32 = 0x0000_0010;
    const MF_SEPARATOR: u32 = 0x0000_0800;
    const MF_BYCOMMAND: u32 = 0x0000_0000;
    const TPM_RIGHTBUTTON: u32 = 0x0002;
    const TPM_BOTTOMALIGN: u32 = 0x0020;

    const SW_HIDE: i32 = 0;
    const SW_SHOW: i32 = 5;
    const SW_RESTORE: i32 = 9;
    const GWLP_USERDATA: i32 = -21;
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const GW_OWNER: u32 = 4;

    const HKEY_CURRENT_USER: Hkey = -2147483647i32 as isize;
    const KEY_READ: u32 = 0x20019;
    const KEY_SET_VALUE: u32 = 0x0002;
    const REG_SZ: u32 = 1;

    const CMD_SHOW: usize = 1001;
    const CMD_TOGGLE_SYS_PROXY: usize = 1003;
    const CMD_TOGGLE_TUN: usize = 1004;
    const CMD_MODE_RULE: usize = 1010;
    const CMD_MODE_GLOBAL: usize = 1011;
    const CMD_MODE_DIRECT: usize = 1012;
    const CMD_NODE_BASE: usize = 2000;
    const CMD_NODE_MAX: usize = 2032;
    const CMD_QUIT: usize = 1099;

    const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const RUN_VALUE_NAME: &str = "ClashCraft";

    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        wparam: Wparam,
        lparam: Lparam,
        time: u32,
        pt: Point,
    }

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        lpfn_wnd_proc: unsafe extern "system" fn(Hwnd, u32, Wparam, Lparam) -> Lresult,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: Hinstance,
        h_icon: Hicon,
        h_cursor: isize,
        hbr_background: isize,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: Hicon,
    }

    #[repr(C)]
    struct Guid {
        d1: u32,
        d2: u16,
        d3: u16,
        d4: [u8; 8],
    }

    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32,
        h_wnd: Hwnd,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: Hicon,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: Guid,
        h_balloon_icon: Hicon,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> Hinstance;
        fn GetCurrentProcessId() -> u32;
        fn GetUserDefaultUILanguage() -> u16;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            dw_ex_style: u32,
            lp_class_name: *const u16,
            lp_window_name: *const u16,
            dw_style: u32,
            x: i32,
            y: i32,
            n_width: i32,
            n_height: i32,
            h_wnd_parent: Hwnd,
            h_menu: Hmenu,
            h_instance: Hinstance,
            lp_param: *const c_void,
        ) -> Hwnd;
        fn DestroyWindow(h_wnd: Hwnd) -> i32;
        fn DefWindowProcW(h_wnd: Hwnd, msg: u32, w_param: Wparam, l_param: Lparam) -> Lresult;
        fn GetMessageW(lp_msg: *mut Msg, h_wnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(lp_msg: *const Msg) -> i32;
        fn DispatchMessageW(lp_msg: *const Msg) -> Lresult;
        fn PostMessageW(h_wnd: Hwnd, msg: u32, w_param: Wparam, l_param: Lparam) -> i32;
        fn PostQuitMessage(n_exit_code: i32);
        fn SetWindowLongPtrW(h_wnd: Hwnd, n_index: i32, dw_new_long: isize) -> isize;
        fn GetWindowLongPtrW(h_wnd: Hwnd, n_index: i32) -> isize;
        fn LoadImageW(
            h_inst: Hinstance,
            name: usize,
            r#type: u32,
            cx: i32,
            cy: i32,
            fu_load: u32,
        ) -> isize;
        fn GetSystemMetrics(n_index: i32) -> i32;
        fn RegisterWindowMessageW(lp_string: *const u16) -> u32;
        fn CreatePopupMenu() -> Hmenu;
        fn DestroyMenu(h_menu: Hmenu) -> i32;
        fn AppendMenuW(
            h_menu: Hmenu,
            u_flags: u32,
            u_id_new_item: usize,
            lp_new_item: *const u16,
        ) -> i32;
        fn SetMenuDefaultItem(h_menu: Hmenu, u_item: u32, f_by_pos: u32) -> i32;
        fn CheckMenuRadioItem(
            h_menu: Hmenu,
            first: u32,
            last: u32,
            check: u32,
            flags: u32,
        ) -> i32;
        fn GetCursorPos(lp_point: *mut Point) -> i32;
        fn SetForegroundWindow(h_wnd: Hwnd) -> i32;
        fn TrackPopupMenu(
            h_menu: Hmenu,
            u_flags: u32,
            x: i32,
            y: i32,
            n_reserved: i32,
            h_wnd: Hwnd,
            prc_rect: *const c_void,
        ) -> i32;
        fn ShowWindow(h_wnd: Hwnd, n_cmd_show: i32) -> i32;
        fn IsWindow(h_wnd: Hwnd) -> i32;
        fn IsIconic(h_wnd: Hwnd) -> i32;
        fn IsWindowVisible(h_wnd: Hwnd) -> i32;
        fn GetWindow(h_wnd: Hwnd, u_cmd: u32) -> Hwnd;
        fn GetWindowTextLengthW(h_wnd: Hwnd) -> i32;
        fn GetWindowThreadProcessId(h_wnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
        fn EnumWindows(
            lp_enum_func: unsafe extern "system" fn(Hwnd, Lparam) -> i32,
            l_param: Lparam,
        ) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn Shell_NotifyIconW(dw_message: u32, lp_data: *const NotifyIconDataW) -> i32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn RegOpenKeyExW(
            h_key: Hkey,
            lp_sub_key: *const u16,
            ul_options: u32,
            sam_desired: u32,
            phk_result: *mut Hkey,
        ) -> i32;
        fn RegCreateKeyExW(
            h_key: Hkey,
            lp_sub_key: *const u16,
            reserved: u32,
            lp_class: *const u16,
            dw_options: u32,
            sam_desired: u32,
            lp_security_attributes: *const c_void,
            phk_result: *mut Hkey,
            lpdw_disposition: *mut u32,
        ) -> i32;
        fn RegQueryValueExW(
            h_key: Hkey,
            lp_value_name: *const u16,
            lp_reserved: *const u32,
            lp_type: *mut u32,
            lp_data: *mut u8,
            lpcb_data: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            h_key: Hkey,
            lp_value_name: *const u16,
            reserved: u32,
            dw_type: u32,
            lp_data: *const u8,
            cb_data: u32,
        ) -> i32;
        fn RegDeleteValueW(h_key: Hkey, lp_value_name: *const u16) -> i32;
        fn RegDeleteTreeW(h_key: Hkey, lp_sub_key: *const u16) -> i32;
        fn RegCloseKey(h_key: Hkey) -> i32;
    }

    struct PopupMenuGuard(Hmenu);
    impl Drop for PopupMenuGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    let _ = DestroyMenu(self.0);
                }
            }
        }
    }

    struct RegKeyGuard(Hkey);
    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    #[derive(Clone, Copy)]
    struct TrayModeIcons {
        idle: Hicon,
        sys_proxy: Hicon,
        tun: Hicon,
        dual: Hicon,
    }

    impl TrayModeIcons {
        const fn for_mode(self, mode: TrayIconMode) -> Hicon {
            match mode {
                TrayIconMode::Idle => self.idle,
                TrayIconMode::SystemProxy => self.sys_proxy,
                TrayIconMode::Tun => self.tun,
                TrayIconMode::SystemProxyAndTun => self.dual,
            }
        }
    }

    struct TrayThreadContext {
        shared: Arc<Mutex<TrayVisualState>>,
        tx: Sender<TrayAction>,
        on_wake: Arc<dyn Fn() + Send + Sync>,
        icons: TrayModeIcons,
        wm_taskbar_created: u32,
    }

    impl TrayThreadContext {
        fn emit(&self, act: TrayAction) {
            let _ = self.tx.send(act);
            (self.on_wake)();
        }

        fn current_nid(&self, hwnd: Hwnd) -> NotifyIconDataW {
            let snap = self.shared.lock();
            let icon = self.icons.for_mode(snap.icon_mode());
            make_nid(hwnd, icon, &snap.tooltip)
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn fill_tip_buf(dst: &mut [u16; 128], text: &str) {
        dst.fill(0);
        for (slot, code) in dst
            .iter_mut()
            .take(127)
            .zip(std::ffi::OsStr::new(text).encode_wide())
        {
            *slot = code;
        }
    }

    fn make_nid(hwnd: Hwnd, icon: Hicon, tip: &str) -> NotifyIconDataW {
        let mut nid = NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            h_wnd: hwnd,
            u_id: 1,
            u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            u_callback_message: WM_TRAY_CALLBACK,
            h_icon: icon,
            sz_tip: [0; 128],
            dw_state: 0,
            dw_state_mask: 0,
            sz_info: [0; 256],
            u_timeout_or_version: 0,
            sz_info_title: [0; 64],
            dw_info_flags: 0,
            guid_item: Guid {
                d1: 0,
                d2: 0,
                d3: 0,
                d4: [0; 8],
            },
            h_balloon_icon: 0,
        };
        fill_tip_buf(&mut nid.sz_tip, tip);
        nid
    }

    pub(super) fn hide_hwnd(hwnd: Hwnd) -> bool {
        unsafe {
            if IsWindow(hwnd) == 0 {
                return false;
            }
            let _ = ShowWindow(hwnd, SW_HIDE);
            IsWindowVisible(hwnd) == 0
        }
    }

    pub(super) fn show_and_focus_hwnd(hwnd: Hwnd) -> bool {
        unsafe {
            if IsWindow(hwnd) == 0 {
                return false;
            }
            let _ = ShowWindow(hwnd, SW_SHOW);
            if IsIconic(hwnd) != 0 {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
            true
        }
    }

    struct EnumSearch {
        pid: u32,
        found: Hwnd,
    }

    unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: Lparam) -> i32 {
        let state = unsafe { &mut *(lparam as *mut EnumSearch) };
        let mut win_pid = 0u32;
        unsafe {
            let _ = GetWindowThreadProcessId(hwnd, &mut win_pid);
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            // Exclude winit's invisible-but-WS_VISIBLE `Winit Thread Event Target` tool window
            // (WS_EX_TOOLWINDOW + empty title) and any owned helper windows.
            if win_pid == state.pid
                && IsWindowVisible(hwnd) != 0
                && GetWindow(hwnd, GW_OWNER) == 0
                && (ex_style & WS_EX_TOOLWINDOW) == 0
                && GetWindowTextLengthW(hwnd) > 0
            {
                state.found = hwnd;
                return 0;
            }
        }
        1
    }

    pub(super) fn find_current_process_top_window() -> Option<Hwnd> {
        let mut search = EnumSearch {
            pid: unsafe { GetCurrentProcessId() },
            found: 0,
        };
        unsafe {
            let _ = EnumWindows(enum_proc, (&raw mut search) as Lparam);
        }
        (search.found != 0).then_some(search.found)
    }

    pub(super) fn post_refresh_tray(hwnd: Hwnd) {
        unsafe {
            let _ = PostMessageW(hwnd, WM_TRAY_REFRESH, 0, 0);
        }
    }

    pub(super) fn post_quit_to_tray_hwnd(hwnd: Hwnd) {
        unsafe {
            let _ = PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }

    pub(super) fn query_user_ui_lang_is_zh() -> bool {
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        (lang_id & 0x03FF) == 0x04
    }

    pub(super) fn query_autostart_registered() -> bool {
        let sub = to_wide(RUN_SUBKEY);
        let val = to_wide(RUN_VALUE_NAME);
        let mut hkey: Hkey = 0;
        let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_READ, &mut hkey) };
        if rc != 0 || hkey == 0 {
            return false;
        }
        let _guard = RegKeyGuard(hkey);
        let mut kind = 0u32;
        let mut len = 0u32;
        let q = unsafe {
            RegQueryValueExW(
                hkey,
                val.as_ptr(),
                ptr::null(),
                &mut kind,
                ptr::null_mut(),
                &mut len,
            )
        };
        q == 0 && len > 2
    }

    pub(super) fn write_autostart_registry(
        exe_path: &Path,
        enabled: bool,
        silent_minimized: bool,
    ) -> Result<(), String> {
        let sub = to_wide(RUN_SUBKEY);
        let val = to_wide(RUN_VALUE_NAME);
        let mut hkey: Hkey = 0;
        let rc = unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut hkey)
        };
        if rc != 0 || hkey == 0 {
            return Err(format!("Failed to open HKCU Run registry key (code {rc})"));
        }
        let _guard = RegKeyGuard(hkey);
        if enabled {
            let cmd = if silent_minimized {
                format!("\"{}\" --minimized", exe_path.display())
            } else {
                format!("\"{}\"", exe_path.display())
            };
            let wide = to_wide(&cmd);
            let byte_len = u32::try_from(wide.len() * 2).unwrap_or(0);
            let wrc = unsafe {
                RegSetValueExW(
                    hkey,
                    val.as_ptr(),
                    0,
                    REG_SZ,
                    wide.as_ptr().cast::<u8>(),
                    byte_len,
                )
            };
            if wrc != 0 {
                return Err(format!("Failed to write autostart value (code {wrc})"));
            }
        } else {
            unsafe {
                let _ = RegDeleteValueW(hkey, val.as_ptr());
            }
        }
        Ok(())
    }

    const CLASH_SCHEMES: &[&str] = &["clash", "mihomo"];

    pub(super) fn query_clash_scheme_registered() -> bool {
        let sub = to_wide("Software\\Classes\\clash\\shell\\open\\command");
        let mut hkey: Hkey = 0;
        let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_READ, &mut hkey) };
        if rc != 0 || hkey == 0 {
            return false;
        }
        let _guard = RegKeyGuard(hkey);
        let mut kind = 0u32;
        let mut len = 0u32;
        let q = unsafe {
            RegQueryValueExW(
                hkey,
                ptr::null(),
                ptr::null(),
                &mut kind,
                ptr::null_mut(),
                &mut len,
            )
        };
        if q != 0 || len < 4 {
            return false;
        }
        let mut buf = vec![0u8; len as usize];
        let q2 = unsafe {
            RegQueryValueExW(
                hkey,
                ptr::null(),
                ptr::null(),
                &mut kind,
                buf.as_mut_ptr(),
                &mut len,
            )
        };
        if q2 != 0 {
            return false;
        }
        let u16s: Vec<u16> = buf
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&v| v != 0)
            .collect();
        let val = String::from_utf16_lossy(&u16s);
        val.to_ascii_lowercase().contains("clashcraft")
    }

    pub(super) fn write_clash_scheme_registry(
        exe_path: &Path,
        enabled: bool,
    ) -> Result<(), String> {
        for &scheme in CLASH_SCHEMES {
            let root_sub = format!("Software\\Classes\\{scheme}");
            if !enabled {
                let wide = to_wide(&root_sub);
                unsafe {
                    let _ = RegDeleteTreeW(HKEY_CURRENT_USER, wide.as_ptr());
                }
                continue;
            }
            let set_sz = |hkey: Hkey, name: Option<&str>, data: &str| -> Result<(), String> {
                let w_name = name.map(to_wide);
                let name_ptr = w_name.as_ref().map_or(ptr::null(), Vec::as_ptr);
                let wide = to_wide(data);
                let byte_len = u32::try_from(wide.len() * 2).unwrap_or(0);
                let rc = unsafe {
                    RegSetValueExW(
                        hkey,
                        name_ptr,
                        0,
                        REG_SZ,
                        wide.as_ptr().cast::<u8>(),
                        byte_len,
                    )
                };
                if rc != 0 {
                    return Err(format!("RegSetValueExW({scheme}) failed with code {rc}"));
                }
                Ok(())
            };

            let mut root_key: Hkey = 0;
            let rc = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    to_wide(&root_sub).as_ptr(),
                    0,
                    ptr::null(),
                    0,
                    KEY_SET_VALUE,
                    ptr::null(),
                    &mut root_key,
                    ptr::null_mut(),
                )
            };
            if rc != 0 || root_key == 0 {
                return Err(format!("Failed to create HKCU\\{root_sub} (code {rc})"));
            }
            let _root_guard = RegKeyGuard(root_key);
            set_sz(root_key, None, "URL:ClashCraft Subscription Protocol")?;
            set_sz(root_key, Some("URL Protocol"), "")?;

            let cmd_sub = format!("{root_sub}\\shell\\open\\command");
            let mut cmd_key: Hkey = 0;
            let rc2 = unsafe {
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    to_wide(&cmd_sub).as_ptr(),
                    0,
                    ptr::null(),
                    0,
                    KEY_SET_VALUE,
                    ptr::null(),
                    &mut cmd_key,
                    ptr::null_mut(),
                )
            };
            if rc2 != 0 || cmd_key == 0 {
                return Err(format!("Failed to create HKCU\\{cmd_sub} (code {rc2})"));
            }
            let _cmd_guard = RegKeyGuard(cmd_key);
            let cmd_line = format!("\"{}\" \"%1\"", exe_path.display());
            set_sz(cmd_key, None, &cmd_line)?;
        }
        Ok(())
    }

    unsafe fn show_popup_menu(hwnd: Hwnd, ctx: &TrayThreadContext) {
        let snap = ctx.shared.lock().clone();
        let hmenu = unsafe { CreatePopupMenu() };
        if hmenu == 0 {
            return;
        }
        let _guard = PopupMenuGuard(hmenu);

        let (lbl_open, lbl_sys, lbl_tun, lbl_mode, lbl_rule, lbl_glob, lbl_dir, lbl_nodes, lbl_none, lbl_quit) =
            if snap.is_zh {
                (
                    "打开主窗口",
                    "系统代理",
                    "TUN 模式",
                    "路由模式",
                    "规则",
                    "全局",
                    "直连",
                    "节点",
                    "无可用节点",
                    "退出",
                )
            } else {
                (
                    "Open Window",
                    "System Proxy",
                    "TUN Mode",
                    "Routing Mode",
                    "Rule",
                    "Global",
                    "Direct",
                    "Nodes",
                    "No Nodes",
                    "Quit",
                )
            };

        unsafe {
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_SHOW, to_wide(lbl_open).as_ptr());
            let _ = SetMenuDefaultItem(hmenu, CMD_SHOW as u32, 0);
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());

            let sys_flags = MF_STRING | if snap.system_proxy { MF_CHECKED } else { 0 };
            let tun_flags = MF_STRING | if snap.tun_enabled { MF_CHECKED } else { 0 };
            let _ = AppendMenuW(
                hmenu,
                sys_flags,
                CMD_TOGGLE_SYS_PROXY,
                to_wide(lbl_sys).as_ptr(),
            );
            let _ = AppendMenuW(hmenu, tun_flags, CMD_TOGGLE_TUN, to_wide(lbl_tun).as_ptr());
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());

            // Routing Mode submenu (owned by hmenu once attached via MF_POPUP)
            let hmode = CreatePopupMenu();
            if hmode != 0 {
                let _ = AppendMenuW(hmode, MF_STRING, CMD_MODE_RULE, to_wide(lbl_rule).as_ptr());
                let _ = AppendMenuW(hmode, MF_STRING, CMD_MODE_GLOBAL, to_wide(lbl_glob).as_ptr());
                let _ = AppendMenuW(hmode, MF_STRING, CMD_MODE_DIRECT, to_wide(lbl_dir).as_ptr());
                let active_mode_cmd = match snap.proxy_mode {
                    1 => CMD_MODE_GLOBAL as u32,
                    2 => CMD_MODE_DIRECT as u32,
                    _ => CMD_MODE_RULE as u32,
                };
                let _ = CheckMenuRadioItem(
                    hmode,
                    CMD_MODE_RULE as u32,
                    CMD_MODE_DIRECT as u32,
                    active_mode_cmd,
                    MF_BYCOMMAND,
                );
                let _ = AppendMenuW(hmenu, MF_POPUP, hmode as usize, to_wide(lbl_mode).as_ptr());
            }

            // Nodes submenu (up to 16 quick nodes from active primary group)
            let hnodes = CreatePopupMenu();
            if hnodes != 0 {
                if snap.quick_nodes.is_empty() {
                    let _ = AppendMenuW(hnodes, MF_STRING | MF_GRAYED, 0, to_wide(lbl_none).as_ptr());
                } else {
                    let count = snap.quick_nodes.len().min(CMD_NODE_MAX - CMD_NODE_BASE);
                    let mut active_cmd = None;
                    for (idx, name) in snap.quick_nodes.iter().take(count).enumerate() {
                        let cmd_id = CMD_NODE_BASE + idx;
                        let _ = AppendMenuW(hnodes, MF_STRING, cmd_id, to_wide(name).as_ptr());
                        if name == &snap.active_node {
                            active_cmd = Some(cmd_id as u32);
                        }
                    }
                    if let Some(ac) = active_cmd {
                        let _ = CheckMenuRadioItem(
                            hnodes,
                            CMD_NODE_BASE as u32,
                            (CMD_NODE_BASE + count - 1) as u32,
                            ac,
                            MF_BYCOMMAND,
                        );
                    }
                }
                let _ = AppendMenuW(hmenu, MF_POPUP, hnodes as usize, to_wide(lbl_nodes).as_ptr());
            }

            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, ptr::null());
            let _ = AppendMenuW(hmenu, MF_STRING, CMD_QUIT, to_wide(lbl_quit).as_ptr());

            let mut pt = Point { x: 0, y: 0 };
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let _ = TrackPopupMenu(
                hmenu,
                TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                0,
                hwnd,
                ptr::null(),
            );
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: Hwnd,
        msg: u32,
        wparam: Wparam,
        lparam: Lparam,
    ) -> Lresult {
        let ptr_raw = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
        let ctx_opt = (ptr_raw != 0).then(|| unsafe { &*(ptr_raw as *const TrayThreadContext) });

        match msg {
            WM_TRAY_CALLBACK => {
                let ev = (lparam as u32) & 0xFFFF;
                if let Some(ctx) = ctx_opt {
                    if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                        let _ = show_and_focus_main_window();
                        ctx.emit(TrayAction::ShowMainWindow);
                    } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                        unsafe { show_popup_menu(hwnd, ctx) };
                    }
                }
                0
            }
            WM_TRAY_REFRESH => {
                if let Some(ctx) = ctx_opt {
                    let nid = ctx.current_nid(hwnd);
                    unsafe {
                        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
                    }
                }
                0
            }
            WM_COMMAND => {
                let cmd = wparam & 0xFFFF;
                if let Some(ctx) = ctx_opt {
                    match cmd {
                        CMD_SHOW => {
                            let _ = show_and_focus_main_window();
                            ctx.emit(TrayAction::ShowMainWindow);
                        }
                        CMD_TOGGLE_SYS_PROXY => ctx.emit(TrayAction::ToggleSystemProxy),
                        CMD_TOGGLE_TUN => ctx.emit(TrayAction::ToggleTun),
                        CMD_MODE_RULE => ctx.emit(TrayAction::SetProxyMode(0)),
                        CMD_MODE_GLOBAL => ctx.emit(TrayAction::SetProxyMode(1)),
                        CMD_MODE_DIRECT => ctx.emit(TrayAction::SetProxyMode(2)),
                        CMD_QUIT => ctx.emit(TrayAction::QuitApp),
                        n if (CMD_NODE_BASE..CMD_NODE_MAX).contains(&n) => {
                            let idx = n - CMD_NODE_BASE;
                            let snap = ctx.shared.lock().clone();
                            if !snap.primary_group.is_empty()
                                && let Some(node) = snap.quick_nodes.get(idx)
                            {
                                ctx.emit(TrayAction::SelectNode(snap.primary_group, node.clone()));
                            }
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_CLOSE => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                0
            }
            WM_DESTROY => {
                let nid = make_nid(hwnd, 0, "");
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                    PostQuitMessage(0);
                }
                0
            }
            other => {
                if let Some(ctx) = ctx_opt
                    && ctx.wm_taskbar_created != 0
                    && other == ctx.wm_taskbar_created
                {
                    let nid = ctx.current_nid(hwnd);
                    unsafe {
                        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
                    }
                    return 0;
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
        }
    }

    unsafe fn load_tray_icon_resource(
        hinst: Hinstance,
        res_id: usize,
        cx_sm: i32,
        cy_sm: i32,
        fallback: Hicon,
    ) -> Hicon {
        let loaded = unsafe {
            LoadImageW(
                hinst,
                res_id,
                IMAGE_ICON,
                cx_sm,
                cy_sm,
                if cx_sm > 0 && cy_sm > 0 {
                    LR_SHARED
                } else {
                    LR_DEFAULTSIZE | LR_SHARED
                },
            )
        };
        if loaded != 0 { loaded } else { fallback }
    }

    pub(super) fn run_tray_message_loop(
        shared: Arc<Mutex<TrayVisualState>>,
        tx: Sender<TrayAction>,
        on_wake: Arc<dyn Fn() + Send + Sync>,
        hwnd_slot: Arc<AtomicIsize>,
    ) {
        unsafe {
            let hinst = GetModuleHandleW(ptr::null());
            let class_name = to_wide("ClashCraftTrayMessageWindowClass");
            let cx_sm = GetSystemMetrics(SM_CXSMICON).max(16);
            let cy_sm = GetSystemMetrics(SM_CYSMICON).max(16);

            let sys_fallback = LoadImageW(
                0,
                32512usize,
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE | LR_SHARED,
            );
            let app_icon =
                load_tray_icon_resource(hinst, RES_ICON_APP, cx_sm, cy_sm, sys_fallback);
            let icons = TrayModeIcons {
                idle: load_tray_icon_resource(hinst, RES_ICON_TRAY_IDLE, cx_sm, cy_sm, app_icon),
                sys_proxy: load_tray_icon_resource(
                    hinst,
                    RES_ICON_TRAY_SYSPROXY,
                    cx_sm,
                    cy_sm,
                    app_icon,
                ),
                tun: load_tray_icon_resource(hinst, RES_ICON_TRAY_TUN, cx_sm, cy_sm, app_icon),
                dual: load_tray_icon_resource(hinst, RES_ICON_TRAY_DUAL, cx_sm, cy_sm, app_icon),
            };
            let wm_taskbar_created = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());

            let wc = WndClassExW {
                cb_size: std::mem::size_of::<WndClassExW>() as u32,
                style: 0,
                lpfn_wnd_proc: tray_wnd_proc,
                cb_cls_extra: 0,
                cb_wnd_extra: 0,
                h_instance: hinst,
                h_icon: app_icon,
                h_cursor: 0,
                hbr_background: 0,
                lpsz_menu_name: ptr::null(),
                lpsz_class_name: class_name.as_ptr(),
                h_icon_sm: app_icon,
            };
            let _ = RegisterClassExW(&wc);

            // Hidden top-level window (never shown, zero taskbar entry) so Explorer restarts broadcast `TaskbarCreated`.
            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                to_wide("ClashCraftTray").as_ptr(),
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                hinst,
                ptr::null(),
            );
            if hwnd == 0 {
                return;
            }

            let ctx = Box::new(TrayThreadContext {
                shared: Arc::clone(&shared),
                tx,
                on_wake,
                icons,
                wm_taskbar_created,
            });
            let initial_nid = ctx.current_nid(hwnd);
            let ctx_ptr = Box::into_raw(ctx);
            let _ = SetWindowLongPtrW(hwnd, GWLP_USERDATA, ctx_ptr as isize);

            let _ = Shell_NotifyIconW(NIM_ADD, &initial_nid);
            hwnd_slot.store(hwnd, Ordering::Release);

            let mut msg = Msg {
                hwnd: 0,
                message: 0,
                wparam: 0,
                lparam: 0,
                time: 0,
                pt: Point { x: 0, y: 0 },
            };
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                let _ = TranslateMessage(&msg);
                let _ = DispatchMessageW(&msg);
            }

            hwnd_slot.store(0, Ordering::Release);
            let _ = Box::from_raw(ctx_ptr);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{TrayIconMode, TrayVisualState};

    #[test]
    fn tray_visual_state_resolves_all_four_proxy_icon_modes() {
        let mut s = TrayVisualState::default();
        assert_eq!(s.icon_mode(), TrayIconMode::Idle);

        s.system_proxy = true;
        s.tun_enabled = false;
        assert_eq!(s.icon_mode(), TrayIconMode::SystemProxy);

        s.system_proxy = false;
        s.tun_enabled = true;
        assert_eq!(s.icon_mode(), TrayIconMode::Tun);

        s.system_proxy = true;
        s.tun_enabled = true;
        assert_eq!(s.icon_mode(), TrayIconMode::SystemProxyAndTun);
    }
}
