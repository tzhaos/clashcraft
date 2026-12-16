//! Isolated Win32 Service Control Manager (SCM) lifecycle helpers for `ClashCraftTunService`,
//! enabling zero-UAC silent TUN virtual NIC toggling from non-elevated GUI sessions.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Registered Windows Service name for ClashCraft's optional elevated TUN core helper.
pub const TUN_SERVICE_NAME: &str = "ClashCraftTunService";

/// Observed installation & execution state of `ClashCraftTunService`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TunServiceStatus {
    #[default]
    NotInstalled,
    Stopped,
    Running,
}

/// Queries `ClashCraftTunService` state without requiring administrator privileges.
#[must_use]
pub fn query_tun_service_status() -> TunServiceStatus {
    #[cfg(windows)]
    {
        win32_scm::query_status()
    }
    #[cfg(not(windows))]
    {
        TunServiceStatus::NotInstalled
    }
}

/// Installs (or updates) and starts `ClashCraftTunService` (requires elevated privileges).
pub fn install_and_start_tun_service(exe_path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        win32_scm::install_and_start(exe_path)
    }
    #[cfg(not(windows))]
    {
        let _ = exe_path;
        Err("Windows Service mode is only supported on Windows".to_owned())
    }
}

/// Stops and removes `ClashCraftTunService` cleanly (requires elevated privileges).
pub fn stop_and_uninstall_tun_service() -> Result<(), String> {
    #[cfg(windows)]
    {
        win32_scm::stop_and_delete()
    }
    #[cfg(not(windows))]
    {
        Err("Windows Service mode is only supported on Windows".to_owned())
    }
}

/// Enters the Windows SCM `StartServiceCtrlDispatcherW` loop for `clashcraft.exe --run-service`.
pub fn run_windows_service_dispatcher(worker: fn(Arc<AtomicBool>)) -> Result<(), String> {
    #[cfg(windows)]
    {
        win32_scm::run_dispatcher(worker)
    }
    #[cfg(not(windows))]
    {
        let _ = worker;
        Err("Windows Service mode is only supported on Windows".to_owned())
    }
}

#[cfg(windows)]
mod win32_scm {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::time::Duration;

    use parking_lot::Mutex;

    use super::{TUN_SERVICE_NAME, TunServiceStatus};

    type ScHandle = isize;
    type ServiceStatusHandle = isize;

    const SC_MANAGER_CONNECT: u32 = 0x0001;
    const SC_MANAGER_CREATE_SERVICE: u32 = 0x0002;
    const SC_MANAGER_ALL_ACCESS: u32 = 0x000F_003F;

    const SERVICE_QUERY_STATUS: u32 = 0x0004;
    const SERVICE_START: u32 = 0x0010;
    const SERVICE_STOP: u32 = 0x0020;
    const SERVICE_CHANGE_CONFIG: u32 = 0x0002;
    const DELETE: u32 = 0x0001_0000;
    const SERVICE_ALL_ACCESS: u32 = 0x000F_01FF;

    const SERVICE_WIN32_OWN_PROCESS: u32 = 0x0000_0010;
    const SERVICE_AUTO_START: u32 = 0x0000_0002;
    const SERVICE_ERROR_NORMAL: u32 = 0x0000_0001;

    const SERVICE_STOPPED: u32 = 1;
    const SERVICE_START_PENDING: u32 = 2;
    const SERVICE_STOP_PENDING: u32 = 3;
    const SERVICE_RUNNING: u32 = 4;

    const SERVICE_CONTROL_STOP: u32 = 1;
    const SERVICE_CONTROL_SHUTDOWN: u32 = 5;
    const SERVICE_ACCEPT_STOP: u32 = 0x0000_0001;
    const SERVICE_ACCEPT_SHUTDOWN: u32 = 0x0000_0004;

    #[repr(C)]
    struct ServiceStatus {
        dw_service_type: u32,
        dw_current_state: u32,
        dw_controls_accepted: u32,
        dw_win32_exit_code: u32,
        dw_service_specific_exit_code: u32,
        dw_check_point: u32,
        dw_wait_hint: u32,
    }

    #[repr(C)]
    struct ServiceTableEntryW {
        lp_service_name: *const u16,
        lp_service_proc: Option<unsafe extern "system" fn(u32, *mut *mut u16)>,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLastError() -> u32;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenSCManagerW(
            lp_machine_name: *const u16,
            lp_database_name: *const u16,
            dw_desired_access: u32,
        ) -> ScHandle;
        fn OpenServiceW(
            h_sc_manager: ScHandle,
            lp_service_name: *const u16,
            dw_desired_access: u32,
        ) -> ScHandle;
        fn CreateServiceW(
            h_sc_manager: ScHandle,
            lp_service_name: *const u16,
            lp_display_name: *const u16,
            dw_desired_access: u32,
            dw_service_type: u32,
            dw_start_type: u32,
            dw_error_control: u32,
            lp_binary_path_name: *const u16,
            lp_load_order_group: *const u16,
            lpdw_tag_id: *mut u32,
            lp_dependencies: *const u16,
            lp_service_start_name: *const u16,
            lp_password: *const u16,
        ) -> ScHandle;
        fn ChangeServiceConfigW(
            h_service: ScHandle,
            dw_service_type: u32,
            dw_start_type: u32,
            dw_error_control: u32,
            lp_binary_path_name: *const u16,
            lp_load_order_group: *const u16,
            lpdw_tag_id: *mut u32,
            lp_dependencies: *const u16,
            lp_service_start_name: *const u16,
            lp_password: *const u16,
            lp_display_name: *const u16,
        ) -> i32;
        fn StartServiceW(
            h_service: ScHandle,
            dw_num_service_args: u32,
            lp_service_arg_vectors: *const *const u16,
        ) -> i32;
        fn ControlService(
            h_service: ScHandle,
            dw_control: u32,
            lp_service_status: *mut ServiceStatus,
        ) -> i32;
        fn DeleteService(h_service: ScHandle) -> i32;
        fn QueryServiceStatus(h_service: ScHandle, lp_service_status: *mut ServiceStatus) -> i32;
        fn CloseServiceHandle(h_sc_object: ScHandle) -> i32;
        fn StartServiceCtrlDispatcherW(lp_service_start_table: *const ServiceTableEntryW) -> i32;
        fn RegisterServiceCtrlHandlerW(
            lp_service_name: *const u16,
            lp_handler_proc: unsafe extern "system" fn(u32),
        ) -> ServiceStatusHandle;
        fn SetServiceStatus(
            h_service_status: ServiceStatusHandle,
            lp_service_status: *const ServiceStatus,
        ) -> i32;
    }

    struct ScHandleGuard(ScHandle);
    impl Drop for ScHandleGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    let _ = CloseServiceHandle(self.0);
                }
            }
        }
    }

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn empty_status(state: u32, controls: u32) -> ServiceStatus {
        ServiceStatus {
            dw_service_type: SERVICE_WIN32_OWN_PROCESS,
            dw_current_state: state,
            dw_controls_accepted: controls,
            dw_win32_exit_code: 0,
            dw_service_specific_exit_code: 0,
            dw_check_point: 0,
            dw_wait_hint: 0,
        }
    }

    pub(super) fn query_status() -> TunServiceStatus {
        let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) };
        if scm == 0 {
            return TunServiceStatus::NotInstalled;
        }
        let _scm_guard = ScHandleGuard(scm);
        let name = to_wide(TUN_SERVICE_NAME);
        let svc = unsafe { OpenServiceW(scm, name.as_ptr(), SERVICE_QUERY_STATUS) };
        if svc == 0 {
            return TunServiceStatus::NotInstalled;
        }
        let _svc_guard = ScHandleGuard(svc);
        let mut st = empty_status(SERVICE_STOPPED, 0);
        if unsafe { QueryServiceStatus(svc, &mut st) } == 0 {
            return TunServiceStatus::Stopped;
        }
        if st.dw_current_state == SERVICE_RUNNING || st.dw_current_state == SERVICE_START_PENDING {
            TunServiceStatus::Running
        } else {
            TunServiceStatus::Stopped
        }
    }

    pub(super) fn install_and_start(exe_path: &Path) -> Result<(), String> {
        let scm = unsafe {
            OpenSCManagerW(
                ptr::null(),
                ptr::null(),
                SC_MANAGER_ALL_ACCESS | SC_MANAGER_CREATE_SERVICE,
            )
        };
        if scm == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("OpenSCManagerW failed (Win32 error {err})"));
        }
        let _scm_guard = ScHandleGuard(scm);

        let name = to_wide(TUN_SERVICE_NAME);
        let display = to_wide("ClashCraft TUN Core Service");
        let bin_cmd = to_wide(&format!("\"{}\" --run-service", exe_path.display()));

        let mut svc = unsafe {
            OpenServiceW(
                scm,
                name.as_ptr(),
                SERVICE_ALL_ACCESS | SERVICE_CHANGE_CONFIG | SERVICE_START | SERVICE_QUERY_STATUS,
            )
        };
        if svc != 0 {
            unsafe {
                let _ = ChangeServiceConfigW(
                    svc,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    bin_cmd.as_ptr(),
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                    display.as_ptr(),
                );
            }
        } else {
            svc = unsafe {
                CreateServiceW(
                    scm,
                    name.as_ptr(),
                    display.as_ptr(),
                    SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    bin_cmd.as_ptr(),
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null(),
                    ptr::null(),
                    ptr::null(),
                )
            };
        }
        if svc == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("CreateServiceW failed (Win32 error {err})"));
        }
        let _svc_guard = ScHandleGuard(svc);

        let mut st = empty_status(SERVICE_STOPPED, 0);
        let _ = unsafe { QueryServiceStatus(svc, &mut st) };
        if st.dw_current_state != SERVICE_RUNNING {
            let ok = unsafe { StartServiceW(svc, 0, ptr::null()) };
            if ok == 0 {
                let err = unsafe { GetLastError() };
                // ERROR_SERVICE_ALREADY_RUNNING = 1056
                if err != 1056 {
                    return Err(format!("StartServiceW failed (Win32 error {err})"));
                }
            }
            for _ in 0..30 {
                std::thread::sleep(Duration::from_millis(120));
                if unsafe { QueryServiceStatus(svc, &mut st) } != 0
                    && st.dw_current_state == SERVICE_RUNNING
                {
                    break;
                }
            }
        }
        Ok(())
    }

    pub(super) fn stop_and_delete() -> Result<(), String> {
        let scm = unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_ALL_ACCESS) };
        if scm == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("OpenSCManagerW failed (Win32 error {err})"));
        }
        let _scm_guard = ScHandleGuard(scm);
        let name = to_wide(TUN_SERVICE_NAME);
        let svc = unsafe {
            OpenServiceW(
                scm,
                name.as_ptr(),
                SERVICE_STOP | SERVICE_QUERY_STATUS | DELETE,
            )
        };
        if svc == 0 {
            return Ok(());
        }
        let _svc_guard = ScHandleGuard(svc);

        let mut st = empty_status(SERVICE_STOPPED, 0);
        unsafe {
            let _ = ControlService(svc, SERVICE_CONTROL_STOP, &mut st);
        }
        for _ in 0..25 {
            if unsafe { QueryServiceStatus(svc, &mut st) } != 0
                && st.dw_current_state == SERVICE_STOPPED
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }

        if unsafe { DeleteService(svc) } == 0 {
            let err = unsafe { GetLastError() };
            // ERROR_SERVICE_MARKED_FOR_DELETE = 1072
            if err != 1072 {
                return Err(format!("DeleteService failed (Win32 error {err})"));
            }
        }
        Ok(())
    }

    type ServiceWorkerFn = fn(Arc<AtomicBool>);

    static SERVICE_STATUS_HDL: AtomicIsize = AtomicIsize::new(0);
    static SERVICE_WORKER_SLOT: Mutex<Option<ServiceWorkerFn>> = Mutex::new(None);
    static SERVICE_STOP_FLAG: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

    unsafe extern "system" fn service_ctrl_handler(control: u32) {
        if control == SERVICE_CONTROL_STOP || control == SERVICE_CONTROL_SHUTDOWN {
            if let Some(flag) = SERVICE_STOP_FLAG.lock().as_ref() {
                flag.store(true, Ordering::Release);
            }
            let h = SERVICE_STATUS_HDL.load(Ordering::Acquire);
            if h != 0 {
                let st = empty_status(SERVICE_STOP_PENDING, 0);
                unsafe {
                    let _ = SetServiceStatus(h, &st);
                }
            }
        }
    }

    unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
        let name = to_wide(TUN_SERVICE_NAME);
        let h = unsafe { RegisterServiceCtrlHandlerW(name.as_ptr(), service_ctrl_handler) };
        if h == 0 {
            return;
        }
        SERVICE_STATUS_HDL.store(h, Ordering::Release);

        let stop_flag = Arc::new(AtomicBool::new(false));
        *SERVICE_STOP_FLAG.lock() = Some(Arc::clone(&stop_flag));

        let running = empty_status(
            SERVICE_RUNNING,
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN,
        );
        unsafe {
            let _ = SetServiceStatus(h, &running);
        }

        if let Some(worker) = *SERVICE_WORKER_SLOT.lock() {
            worker(stop_flag);
        }

        let stopped = empty_status(SERVICE_STOPPED, 0);
        unsafe {
            let _ = SetServiceStatus(h, &stopped);
        }
        SERVICE_STATUS_HDL.store(0, Ordering::Release);
    }

    pub(super) fn run_dispatcher(worker: fn(Arc<AtomicBool>)) -> Result<(), String> {
        *SERVICE_WORKER_SLOT.lock() = Some(worker);
        let name = to_wide(TUN_SERVICE_NAME);
        let table = [
            ServiceTableEntryW {
                lp_service_name: name.as_ptr(),
                lp_service_proc: Some(service_main),
            },
            ServiceTableEntryW {
                lp_service_name: ptr::null(),
                lp_service_proc: None,
            },
        ];
        if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
            let err = unsafe { GetLastError() };
            return Err(format!("StartServiceCtrlDispatcherW failed (Win32 error {err})"));
        }
        Ok(())
    }
}
