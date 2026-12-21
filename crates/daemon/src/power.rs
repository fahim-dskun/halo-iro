//! Windows sleep / resume power-state recovery.
//!
//! Registers a hidden top-level window. Message-only windows miss these broadcasts:
//! * `PBT_APMSUSPEND`  -> push a clean blackout frame so LEDs extinguish while sleeping.
//! * `PBT_APMRESUMESUSPEND` / `PBT_APMRESUMEAUTOMATIC` -> wait 1.5 s for USB/SMBus
//!   controllers to re-enumerate, then run a clean device re-discovery so the
//!   Gigabyte X870 IT5711 direct-mode mask and peripheral handles recover.
//! * `WM_ENDSESSION` -> write black to every device before Windows powers off. Boards keep
//!   ARGB headers on standby power and hold the last frame otherwise.
//!
//! All Win32 FFI is isolated here, inside the daemon crate, per project policy.

use crate::commands::Rig;
use std::sync::Arc;

/// Start the power monitor. No-op on non-Windows hosts.
pub fn start(rig: Arc<Rig>) {
    #[cfg(windows)]
    windows::start(rig);
    #[cfg(not(windows))]
    {
        let _ = rig;
    }
}

/// Suspend hook used by both the FFI callback and tests: blackout + idle.
#[cfg(windows)]
pub fn on_suspend(rig: &Rig) {
    if let Ok(mut guard) = rig.lock() {
        if let Ok(light) = guard.as_mut() {
            light.suspend();
        }
    }
}

/// Session end hook: finish the blackout writes before the window procedure returns.
#[cfg(windows)]
pub fn on_shutdown(rig: &Rig) {
    if let Ok(mut guard) = rig.lock() {
        if let Ok(light) = guard.as_mut() {
            light.power_off();
        }
    }
}

/// Resume hook: wait for controller re-enumeration, then re-init lighting.
#[cfg(windows)]
pub fn on_resume(rig: Arc<Rig>) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let config = crate::commands::load_config().unwrap_or_default();
        let _ = crate::commands::rediscover(&rig, config);
        crate::room::resumed();
    });
}

#[cfg(windows)]
mod windows {
    use super::{on_resume, on_shutdown, on_suspend, Rig};
    use std::sync::Arc;
    use std::sync::OnceLock;

    const WM_POWERBROADCAST: u32 = 0x0218;
    /// Return value: allow the system to suspend.
    const PBT_APMQUERYSUSPEND: u32 = 0x0000;
    const PBT_APMSUSPEND: u32 = 0x0004;
    const PBT_APMRESUMESUSPEND: u32 = 0x0007;
    const PBT_APMRESUMEAUTOMATIC: u32 = 0x0012;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
    const WM_QUERYENDSESSION: u32 = 0x0011;
    const WM_ENDSESSION: u32 = 0x0022;
    const WTS_SESSION_LOCK: u32 = 0x7;
    const WTS_SESSION_UNLOCK: u32 = 0x8;

    type HWnd = isize;

    #[repr(C)]
    #[derive(Default)]
    struct Point {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct Msg {
        hwnd: HWnd,
        message: u32,
        wparam: isize,
        lparam: isize,
        time: u32,
        pt: Point,
    }

    type WndProc = unsafe extern "system" fn(HWnd, u32, isize, isize) -> isize;

    #[repr(C)]
    struct WndClassExW {
        cb_size: u32,
        style: u32,
        wnd_proc: WndProc,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: *mut std::ffi::c_void,
        h_icon: *mut std::ffi::c_void,
        h_cursor: *mut std::ffi::c_void,
        hbr_background: *mut std::ffi::c_void,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
        h_icon_sm: *mut std::ffi::c_void,
    }

    unsafe extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut std::ffi::c_void;
        fn RegisterClassExW(lpwcx: *const WndClassExW) -> u16;
        fn CreateWindowExW(
            ex_style: u32,
            class_name: *const u16,
            window_name: *const u16,
            style: u32,
            x: i32,
            y: i32,
            w: i32,
            h: i32,
            parent: HWnd,
            menu: *mut std::ffi::c_void,
            instance: *mut std::ffi::c_void,
            param: *mut std::ffi::c_void,
        ) -> HWnd;
        fn GetMessageW(msg: *mut Msg, hwnd: HWnd, filter: u32, filter_max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn WTSRegisterSessionNotification(hwnd: HWnd, flags: u32) -> i32;
        fn WTSUnRegisterSessionNotification(hwnd: HWnd) -> i32;
        fn PostQuitMessage(code: i32);
    }

    static RIG: OnceLock<Arc<Rig>> = OnceLock::new();
    static WINDOW: OnceLock<HWnd> = OnceLock::new();

    unsafe extern "system" fn wnd_proc(
        hwnd: HWnd,
        msg: u32,
        wparam: isize,
        lparam: isize,
    ) -> isize {
        if msg == WM_WTSSESSION_CHANGE {
            match wparam as u32 {
                WTS_SESSION_LOCK => {
                    if let Some(rig) = RIG.get() {
                        on_suspend(rig);
                    }
                    return 0;
                }
                WTS_SESSION_UNLOCK => {
                    if let Some(rig) = RIG.get() {
                        if let Ok(mut guard) = rig.lock() {
                            if let Ok(light) = guard.as_mut() {
                                light.enable();
                            }
                        }
                    }
                    return 0;
                }
                _ => {}
            }
        }
        if msg == WM_QUERYENDSESSION {
            return 1;
        }
        if msg == WM_ENDSESSION {
            if wparam == 0 {
                return 0;
            }
            if let Some(rig) = RIG.get() {
                on_shutdown(rig);
            }
            unsafe {
                WTSUnRegisterSessionNotification(hwnd);
                PostQuitMessage(0);
            }
            return 0;
        }
        if msg == WM_POWERBROADCAST {
            match wparam as u32 {
                PBT_APMQUERYSUSPEND => return 1,
                PBT_APMSUSPEND => {
                    if let Some(rig) = RIG.get() {
                        on_suspend(rig);
                    }
                    return 1;
                }
                PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC => {
                    if let Some(rig) = RIG.get() {
                        on_resume(rig.clone());
                    }
                    return 1;
                }
                _ => {}
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe extern "system" {
        fn DefWindowProcW(hwnd: HWnd, msg: u32, wparam: isize, lparam: isize) -> isize;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Spawn the message-only power-monitor thread. Idempotent: a second call
    /// (e.g. integration tests reusing the process) is a no-op.
    pub fn start(rig: Arc<Rig>) {
        if RIG.set(rig).is_err() {
            return;
        }
        std::thread::spawn(|| {
            unsafe {
                let class_name = wide("HaloIroPowerMonitor");
                let wc = WndClassExW {
                    cb_size: std::mem::size_of::<WndClassExW>() as u32,
                    style: 0,
                    wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: GetModuleHandleW(std::ptr::null()),
                    h_icon: std::ptr::null_mut(),
                    h_cursor: std::ptr::null_mut(),
                    hbr_background: std::ptr::null_mut(),
                    lpsz_menu_name: std::ptr::null(),
                    lpsz_class_name: class_name.as_ptr(),
                    h_icon_sm: std::ptr::null_mut(),
                };
                RegisterClassExW(&wc);
                let hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    class_name.as_ptr(),
                    std::ptr::null(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    std::ptr::null_mut(),
                    wc.h_instance,
                    std::ptr::null_mut(),
                );
                if hwnd == 0 {
                    return;
                }
                let _ = WINDOW.set(hwnd);
                // Blank the LEDs on session lock, restore on unlock.
                WTSRegisterSessionNotification(hwnd, 0);
                let mut msg = Msg::default();
                // Runs for the daemon's lifetime; WM_QUIT ends the loop on
                // clean shutdown attempts.
                while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        });
    }

    // The window procedure always targets the process-wide RIG. Serialize
    // broadcasts and inspect that same rig, including when a test runs alone.
    #[cfg(test)]
    pub(super) fn test_rig() -> (std::sync::MutexGuard<'static, ()>, &'static Arc<Rig>) {
        use std::sync::Mutex;
        static SERIAL: Mutex<()> = Mutex::new(());
        let guard = SERIAL.lock().unwrap();
        let rig = RIG.get_or_init(|| {
            std::env::set_var("HALO_IRO_FORCE_VIRTUAL_RIG", "1");
            let light = halo_devices::lighting::Lighting::discover(Default::default()).unwrap();
            Arc::new(Mutex::new(Ok(light)))
        });
        rig.lock().unwrap().as_mut().unwrap().enable();
        (guard, rig)
    }

    /// Test helper: dispatch a synthetic power broadcast through the wndproc.
    #[cfg(test)]
    pub fn send_power_broadcast(code: u32) {
        unsafe {
            wnd_proc(0, WM_POWERBROADCAST, code as isize, 0);
        }
    }

    /// Test helper: dispatch a synthetic session lock/unlock through the wndproc.
    #[cfg(test)]
    pub fn send_session_change(code: u32) {
        unsafe {
            wnd_proc(0, WM_WTSSESSION_CHANGE, code as isize, 0);
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    #[cfg(windows)]
    fn suspend_blacks_out_next_plan() {
        let (_guard, rig) = super::windows::test_rig();
        super::windows::send_power_broadcast(0x0004); // PBT_APMSUSPEND
        let plan = {
            let mut guard = rig.lock().unwrap();
            guard.as_mut().unwrap().render_plan(0.5)
        };
        let writes = plan.planned_writes();
        assert!(
            writes.iter().any(|(_, _, frame)| frame.is_some()),
            "suspend must plan at least one color write"
        );
        for (_, _, frame) in &writes {
            if let Some(colors) = frame {
                assert!(
                    colors.iter().all(|c| *c == halo_core_types::Color::BLACK),
                    "suspend blackout frames must be fully BLACK"
                );
            }
        }
    }
}

#[cfg(test)]
mod session_tests {

    #[test]
    #[cfg(windows)]
    fn session_lock_blacks_out_leds_and_unlock_is_safe() {
        let (_guard, rig) = super::windows::test_rig();
        super::windows::send_session_change(0x7); // WTS_SESSION_LOCK
        let plan = {
            let mut guard = rig.lock().unwrap();
            guard.as_mut().unwrap().render_plan(0.5)
        };
        assert!(plan
            .planned_writes()
            .iter()
            .any(|(_, _, frame)| frame.is_some()));
        for (_, _, frame) in &plan.planned_writes() {
            if let Some(colors) = frame {
                assert!(
                    colors.iter().all(|c| *c == halo_core_types::Color::BLACK),
                    "session lock must black out all LEDs"
                );
            }
        }
        super::windows::send_session_change(0x8); // WTS_SESSION_UNLOCK
        assert!(rig.lock().unwrap().as_ref().unwrap().lights_on());
    }
}
