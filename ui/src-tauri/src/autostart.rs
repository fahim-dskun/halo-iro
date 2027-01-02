//! "Start with Windows", on by default.
//!
//! The preferred registration is a Task Scheduler logon task with "Run with highest
//! privileges". Windows starts such a task elevated without a UAC prompt, so the daemon can
//! reach PawnIO for RAM lighting at every sign-in. Creating that task needs an elevated
//! process once. Until then, or if it fails, an HKCU Run entry starts halo-iro unelevated.
//!
//! The user's choice is kept in `%APPDATA%\halo-iro\autostart` ("on" / "off"). A missing
//! file means the user never chose, and halo-iro starts with Windows by default.
//!
//! Opening a portable copy never takes startup over from an installed halo-iro. Only turning
//! the setting on in that copy does, until the installed one is opened again.

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "HaloIRO";
const TASK_NAME: &str = "halo-iro";
/// Elevated helper flag: register the logon task, then exit.
pub const REGISTER_FLAG: &str = "--register-startup-task";
/// Seconds after sign-in before the task starts, giving drivers such as PawnIO time to load.
const LOGON_DELAY: &str = "PT10S";

fn choice_path() -> Option<std::path::PathBuf> {
    let root = std::env::var_os("APPDATA").filter(|p| !p.is_empty())?;
    Some(
        std::path::PathBuf::from(root)
            .join("halo-iro")
            .join("autostart"),
    )
}

/// The user's saved choice; `true` when they never chose (on by default).
fn wanted() -> bool {
    choice_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .is_none_or(|s| s.trim() != "off")
}

fn save_choice(enabled: bool) {
    if let Some(path) = choice_path() {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, if enabled { "on" } else { "off" });
    }
}

/// Returns `true` when halo-iro is registered to start with Windows.
#[tauri::command]
pub fn get_autostart() -> bool {
    #[cfg(windows)]
    {
        task_exists() || run_value_exists()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Turns Start with Windows on or off and remembers the choice. Turning it on from an
/// unelevated window asks for administrator rights once, to create the elevated logon task;
/// if that is declined, halo-iro still starts with Windows without elevation.
#[tauri::command]
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    save_choice(enabled);
    #[cfg(windows)]
    {
        if !enabled {
            delete_task();
            remove_run_value();
            return Ok(());
        }
        if halo_bus_lamparray::launch::elevated() {
            return register_elevated();
        }
        if task_exists() {
            return Ok(());
        }
        write_run_value()?;
        // One UAC prompt now replaces a prompt at every sign-in. Declining keeps the Run entry.
        let _ = request_register();
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Ok(())
    }
}

/// Applies the saved choice at launch: registers startup by default and upgrades the Run
/// entry to the elevated task whenever halo-iro runs as administrator.
pub fn sync_on_launch() {
    #[cfg(windows)]
    {
        if !wanted() {
            return;
        }
        let local = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from);
        if exe().is_ok_and(|exe| defers_to_installed(&exe, local.as_deref())) {
            return;
        }
        if choice_path().is_some_and(|p| !p.exists()) {
            save_choice(true);
        }
        if halo_bus_lamparray::launch::elevated() {
            if !task_matches() {
                if let Err(e) = register_elevated() {
                    eprintln!("Start with Windows: {e}");
                }
            }
        } else if !task_exists() && !run_value_matches() {
            if let Err(e) = write_run_value() {
                eprintln!("Start with Windows: {e}");
            }
        }
    }
}

/// Entry point for the elevated `--register-startup-task` helper.
pub fn run_register_helper() -> i32 {
    #[cfg(windows)]
    {
        match register_elevated() {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("Start with Windows: {e}");
                1
            }
        }
    }
    #[cfg(not(windows))]
    {
        0
    }
}

/// Best-effort cleanup when the app is uninstalled.
pub fn remove_all() {
    #[cfg(windows)]
    {
        delete_task();
        remove_run_value();
    }
}

#[cfg(windows)]
fn exe() -> Result<std::path::PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("current exe: {e}"))
}

/// `exe` is a portable copy and halo-iro is also installed in its usual folder.
#[cfg(windows)]
fn defers_to_installed(exe: &std::path::Path, local_app_data: Option<&std::path::Path>) -> bool {
    use crate::updates::install_root;
    install_root(exe).is_none()
        && local_app_data.is_some_and(|dir| {
            let installed = dir.join("halo-iro\\current\\halo-iro.exe");
            installed.is_file() && install_root(&installed).is_some()
        })
}

#[cfg(windows)]
fn run_value() -> Option<String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY)
        .ok()?
        .get_value(VALUE_NAME)
        .ok()
}

#[cfg(windows)]
fn run_value_exists() -> bool {
    run_value().is_some()
}

/// What the Run entry for this executable should contain.
#[cfg(windows)]
fn run_command() -> Result<String, String> {
    Ok(format!("\"{}\" --minimized", exe()?.display()))
}

#[cfg(windows)]
fn run_value_matches() -> bool {
    run_command().is_ok_and(|command| run_value().as_deref() == Some(&command))
}

#[cfg(windows)]
fn write_run_value() -> Result<(), String> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey(RUN_KEY)
        .map_err(|e| format!("open Run key: {e}"))?;
    key.set_value(VALUE_NAME, &run_command()?)
        .map_err(|e| format!("write Run value: {e}"))
}

#[cfg(windows)]
fn remove_run_value() {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    if let Ok((key, _)) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN_KEY) {
        // Ignoring "not found" keeps this idempotent.
        let _ = key.delete_value(VALUE_NAME);
    }
}

#[cfg(windows)]
fn schtasks() -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let mut cmd =
        std::process::Command::new(std::path::PathBuf::from(system).join("System32\\schtasks.exe"));
    cmd.creation_flags(0x08000000) // CREATE_NO_WINDOW
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    cmd
}

#[cfg(windows)]
fn task_xml_text() -> Option<String> {
    let out = schtasks()
        .args(["/Query", "/TN", TASK_NAME, "/XML"])
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(windows)]
fn task_exists() -> bool {
    task_xml_text().is_some()
}

/// The task exists, runs elevated and points at this executable.
#[cfg(windows)]
fn task_matches() -> bool {
    let Ok(exe) = exe() else { return false };
    task_xml_text().is_some_and(|xml| {
        xml.contains("HighestAvailable") && xml.contains(&xml_escape(&exe.display().to_string()))
    })
}

#[cfg(windows)]
fn delete_task() {
    let _ = schtasks()
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .output();
}

#[cfg(windows)]
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(windows)]
fn current_user() -> Option<String> {
    let user = std::env::var("USERNAME").ok()?;
    Some(match std::env::var("USERDOMAIN") {
        Ok(domain) if !domain.is_empty() => format!("{domain}\\{user}"),
        _ => user,
    })
}

/// Task definition: at this user's sign-in, after a short delay, run halo-iro minimized
/// with highest privileges, on battery too, with no time limit.
#[cfg(windows)]
fn task_xml(exe: &std::path::Path, user: &str) -> String {
    let dir = xml_escape(
        &exe.parent()
            .map(|d| d.display().to_string())
            .unwrap_or_default(),
    );
    let exe = xml_escape(&exe.display().to_string());
    let user = xml_escape(user);
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>halo-iro</Author>
    <Description>Starts halo-iro lighting at sign-in with administrator rights, without a UAC prompt.</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
      <Delay>{LOGON_DELAY}</Delay>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>"{exe}"</Command>
      <Arguments>--minimized</Arguments>
      <WorkingDirectory>{dir}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// Creates (or replaces) the elevated logon task and removes the unelevated Run entry.
/// Requires an elevated process.
#[cfg(windows)]
fn register_elevated() -> Result<(), String> {
    let exe = exe()?;
    let user = current_user().ok_or("Unknown Windows user")?;
    let xml = task_xml(&exe, &user);
    // schtasks reads task XML as UTF-16 LE with a byte-order mark.
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(xml.encode_utf16().flat_map(u16::to_le_bytes));
    let path = std::env::temp_dir().join(format!("halo-iro-task-{}.xml", std::process::id()));
    std::fs::write(&path, bytes).map_err(|e| format!("write task file: {e}"))?;
    let out = schtasks()
        .args(["/Create", "/TN", TASK_NAME, "/F", "/XML"])
        .arg(&path)
        .output();
    let _ = std::fs::remove_file(&path);
    let out = out.map_err(|e| format!("run schtasks: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        // Keep halo-iro starting with Windows even if the elevated task could not be made.
        if !run_value_exists() {
            let _ = write_run_value();
        }
        return Err(format!("create startup task: {msg}"));
    }
    remove_run_value();
    Ok(())
}

/// Starts an elevated copy of halo-iro that only registers the task. `Ok(false)` if declined.
#[cfg(windows)]
fn request_register() -> std::io::Result<bool> {
    halo_bus_lamparray::launch::run_elevated_helper(REGISTER_FLAG)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn portable_copies_leave_startup_to_an_installed_halo_iro() {
        let root = std::env::temp_dir().join(format!("halo-iro-startup-{}", std::process::id()));
        let app = root.join("halo-iro");
        let installed = app.join("current").join("halo-iro.exe");
        let portable = root.join("test-build").join("halo-iro.exe");
        std::fs::create_dir_all(installed.parent().unwrap()).unwrap();
        let alone = defers_to_installed(&portable, Some(&root));
        for file in [
            installed.clone(),
            app.join("current").join("sq.version"),
            app.join("Update.exe"),
        ] {
            std::fs::write(file, "").unwrap();
        }
        let beside = defers_to_installed(&portable, Some(&root));
        let itself = defers_to_installed(&installed, Some(&root));
        std::fs::remove_dir_all(&root).unwrap();
        assert!(!alone, "a portable copy on its own still registers");
        assert!(beside, "a portable copy must not replace the installed one");
        assert!(!itself, "the installed copy always registers itself");
        assert!(!defers_to_installed(&portable, None));
    }

    #[test]
    fn task_xml_runs_elevated_at_logon_and_escapes_paths() {
        let xml = task_xml(
            std::path::Path::new(r"C:\Users\A&B\halo-iro\current\halo-iro.exe"),
            r"PC\A&B",
        );
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<LogonTrigger>"));
        assert!(xml.contains(r"<UserId>PC\A&amp;B</UserId>"));
        assert!(
            xml.contains(r#"<Command>"C:\Users\A&amp;B\halo-iro\current\halo-iro.exe"</Command>"#)
        );
        assert!(xml.contains("<Arguments>--minimized</Arguments>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(!xml.contains("A&B"));
    }
}
