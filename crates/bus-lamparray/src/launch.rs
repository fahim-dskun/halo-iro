//! Windows desktop launch boundary. Never accept an executable or arguments from IPC.
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::{CloseHandle, ERROR_CANCELLED},
        System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
        UI::{
            Shell::{IsUserAnAdmin, ShellExecuteW},
            WindowsAndMessaging::{FindWindowW, SW_SHOWNORMAL},
        },
    },
};

pub fn elevated() -> bool {
    // SAFETY: tests membership of the effective token, with no borrowed handles.
    unsafe { IsUserAnAdmin().as_bool() }
}
pub fn existing_window() -> bool {
    // Match the single-instance plugin's message window for this identifier.
    unsafe { FindWindowW(w!("dev.haloiro.app-sic"), w!("dev.haloiro.app-siw")).is_ok() }
}
pub fn wait_for_parent(pid: u32) {
    // SAFETY: synchronize-only handle, closed locally. A missing PID has exited.
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, 10000);
            let _ = CloseHandle(h);
        }
    }
}
/// Runs this executable elevated with one fixed helper flag. `Ok(false)` if the user declines.
/// Callers pass a compile-time constant; never forward IPC input here.
pub fn run_elevated_helper(flag: &'static str) -> std::io::Result<bool> {
    let exe = HSTRING::from(std::env::current_exe()?.as_os_str());
    let args = HSTRING::from(flag);
    // SAFETY: all strings live through this call. Only launch the current executable.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            &exe,
            &args,
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_HIDE,
        )
    };
    if result.0 as usize > 32 {
        return Ok(true);
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_CANCELLED.0 as i32) {
        Ok(false)
    } else {
        Err(error)
    }
}

pub fn request_admin() -> std::io::Result<bool> {
    let exe = HSTRING::from(std::env::current_exe()?.as_os_str());
    let args = HSTRING::from(format!(
        "--elevated-attempt --wait-parent={}",
        std::process::id()
    ));
    // SAFETY: all strings live through this call. Only launch the current executable.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            &exe,
            &args,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as usize > 32 {
        return Ok(true);
    }
    let error = std::io::Error::last_os_error();
    if error.raw_os_error() == Some(ERROR_CANCELLED.0 as i32) {
        Ok(false)
    } else {
        Err(error)
    }
}
