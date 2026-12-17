//! Opt-in PawnIO SMBus bridge & mandatory global hardware bus mutexes.
//!
//! Safety rules (see docs/HARDWARE_PLAYBOOK.md):
//! 1. PawnIO is strictly opt-in via user checkbox in Installer or Settings.
//! 2. Never bundle the signed PawnIO installer inside a GPLv3 release; instead
//!    direct/fetch the official installer from namazso/PawnIO.Setup or winget.
//! 3. Every SMBus transaction MUST hold `Global\Access_SMBUS.HTP.Method`.
//! 4. DDR5 SPD5118 hub page register (`MR11`) MUST be preserved and restored.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{BusGuard, Controller};

pub const GLOBAL_SMBUS_MUTEX: &str = r"Global\Access_SMBUS.HTP.Method";
pub const GLOBAL_ISABUS_MUTEX: &str = r"Global\Access_ISABUS.HTP.Method";
pub const PAWNIO_WINGET_ID: &str = "namazso.PawnIO";
pub const PAWNIO_OFFICIAL_RELEASES_URL: &str =
    "https://github.com/namazso/PawnIO.Setup/releases/latest";
pub const PAWNIO_MODULES_RELEASES_URL: &str =
    "https://github.com/namazso/PawnIO.Modules/releases/latest";

/// Official signed module names from `namazso/PawnIO.Modules`.
pub const MODULE_AMD_PIIX4: &str = "SmbusPIIX4.bin";
pub const MODULE_INTEL_I801: &str = "SmbusI801.bin";
pub const MODULE_NUVOTON_NCT6793: &str = "SmbusNCT6793.bin";
pub const MODULE_INTEL_SKYLAKE_IMC: &str = "SmbusIntelSkylakeIMC.bin";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PawnIoStatus {
    pub user_opted_in: bool,
    pub driver_installed: bool,
    pub state: DriverState,
    pub detail: String,
    pub winget_command: String,
    pub official_url: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DriverState {
    Running,
    Registered,
    NotInstalled,
    ServiceStopped,
    AccessDenied,
    Unavailable,
}

#[derive(Debug, Error)]
pub enum PawnIoError {
    #[error("PawnIO is disabled by user preference")]
    OptedOut,
    #[error("PawnIO driver is not installed on this machine")]
    NotInstalled,
    #[error("Access denied to PawnIO. Quit halo-iro from the tray and run halo-iro or the RAM test as Administrator.")]
    AccessDenied,
    #[error("PawnIO is installed but its service is stopped. Start the PawnIO service and retry.")]
    ServiceStopped,
    #[error("could not acquire global mutex {0} within timeout")]
    MutexTimeout(&'static str),
    #[error("PawnIO is installed. Current service state: {0}. Wait for it to reach Running.")]
    ServiceUnavailable(u32),
    #[error("SMBus I/O error: {0}")]
    SmbusIo(String),
}

/// Detect whether the PawnIO kernel service/device is present on Windows.
pub fn probe_status(user_opted_in: bool) -> PawnIoStatus {
    #[cfg(windows)]
    {
        status_from(user_opted_in, windows::service_state(), || {
            windows::open_device().map(drop)
        })
    }
    #[cfg(not(windows))]
    {
        status_from(user_opted_in, Err(PawnIoError::NotInstalled), || {
            Err(PawnIoError::NotInstalled)
        })
    }
}

fn status_from(
    user_opted_in: bool,
    service: Result<DriverState, PawnIoError>,
    check_access: impl FnOnce() -> Result<(), PawnIoError>,
) -> PawnIoStatus {
    let driver_installed = matches!(
        service,
        Ok(_) | Err(PawnIoError::ServiceStopped | PawnIoError::ServiceUnavailable(_))
    );
    let service = service.and_then(|state| {
        if user_opted_in {
            check_access().map(|()| DriverState::Running)
        } else {
            Ok(state)
        }
    });
    let state = match &service {
        Ok(s) => *s,
        Err(PawnIoError::NotInstalled) => DriverState::NotInstalled,
        Err(PawnIoError::ServiceStopped) => DriverState::ServiceStopped,
        Err(PawnIoError::AccessDenied) => DriverState::AccessDenied,
        Err(_) => DriverState::Unavailable,
    };
    PawnIoStatus {
        user_opted_in,
        driver_installed,
        state,
        detail: service.err().map(|e| e.to_string()).unwrap_or_else(|| {
            if state == DriverState::Registered {
                "PawnIO is installed. Windows restricted the service status query.".into()
            } else {
                "PawnIO service is running".into()
            }
        }),
        winget_command: format!("winget install --id {PAWNIO_WINGET_ID} --exact"),
        official_url: PAWNIO_OFFICIAL_RELEASES_URL.to_string(),
    }
}

/// How long [`wait_until_ready`] waits for a PawnIO service that is still coming up.
pub const STARTUP_WAIT: std::time::Duration = std::time::Duration::from_secs(60);
/// Windows uptime under which a stopped PawnIO service is treated as "not started yet".
const BOOT_WINDOW: std::time::Duration = std::time::Duration::from_secs(300);

/// Blocks until the PawnIO service can be used, so RAM discovery right after sign-in
/// does not run before the driver has loaded.
///
/// Returns at once when PawnIO is not installed or already running. Otherwise it polls
/// while the service is starting, or while it is stopped during the first minutes
/// after boot, for at most `timeout`. Returns the last observed state.
pub fn wait_until_ready(timeout: std::time::Duration) -> DriverState {
    #[cfg(windows)]
    {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let state = windows::service_state();
            let waiting = match &state {
                Err(PawnIoError::ServiceUnavailable(_)) => true,
                Err(PawnIoError::ServiceStopped) => windows::uptime() < BOOT_WINDOW,
                _ => false,
            };
            if !waiting || std::time::Instant::now() >= deadline {
                return match state {
                    Ok(s) => s,
                    Err(PawnIoError::NotInstalled) => DriverState::NotInstalled,
                    Err(PawnIoError::ServiceStopped) => DriverState::ServiceStopped,
                    Err(PawnIoError::AccessDenied) => DriverState::AccessDenied,
                    Err(_) => DriverState::Unavailable,
                };
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (timeout, BOOT_WINDOW);
        DriverState::NotInstalled
    }
}

/// Unified SMBus transport implemented for AMD FCH (PIIX4) and Intel (i801)
/// so both DDR4 and DDR5 RAM kits work identically across AMD and Intel PCs.
pub trait SmbusAdapter: Send + Sync {
    fn adapter_name(&self) -> &str;
    fn read_byte_data(&mut self, addr_7bit: u8, command: u8) -> Result<u8, PawnIoError>;
    fn write_byte_data(&mut self, addr_7bit: u8, command: u8, value: u8)
        -> Result<(), PawnIoError>;
    fn write_block_data(
        &mut self,
        addr_7bit: u8,
        command: u8,
        data: &[u8],
    ) -> Result<(), PawnIoError>;
}

/// Directory where halo-iro stores its opt-in fetched PawnIO micro-modules.
pub fn modules_dir() -> std::path::PathBuf {
    std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("halo-iro")
        .join("pawnio-modules")
}

/// Candidate directories searched for the signed SMBus modules, in order.
pub fn module_search_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = vec![modules_dir()];
    dirs.push(std::path::PathBuf::from(r"C:\Program Files\PawnIO\Modules"));
    dirs.push(std::path::PathBuf::from(r"C:\Program Files\PawnIO"));
    #[cfg(windows)]
    if let Some(dir) = windows::service_module_dir() {
        dirs.push(dir.join("Modules"));
        dirs.push(dir);
    }
    if let Ok(exe) = std::env::current_exe() {
        dirs.push(exe.parent().map_or_else(
            || std::path::PathBuf::from("pawnio-modules"),
            |dir| dir.join("pawnio-modules"),
        ));
    }
    dirs
}

/// Finds a PawnIO micro-module in the first candidate directory that has it.
pub fn locate_module(name: &str) -> Option<std::path::PathBuf> {
    module_search_dirs()
        .into_iter()
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

pub struct ModuleStatus {
    pub ready: bool,
    pub dir: std::path::PathBuf,
    pub missing: Vec<String>,
}

/// Reports whether the signed SMBus modules are available locally.
pub fn module_status() -> ModuleStatus {
    let dir = modules_dir();
    let missing: Vec<String> = [MODULE_AMD_PIIX4, MODULE_INTEL_I801]
        .into_iter()
        .filter(|name| locate_module(name).is_none())
        .map(str::to_string)
        .collect();
    ModuleStatus {
        ready: missing.is_empty(),
        dir,
        missing,
    }
}

/// Extracts `(asset name, browser_download_url)` pairs from a GitHub
/// "latest release" JSON payload. Pure string parsing, no network involved.
pub fn parse_release_assets(json: &str) -> Vec<(String, String)> {
    let mut assets = Vec::new();
    let mut rest = json;
    while let Some(pos) = rest.find("\"browser_download_url\"") {
        let Some(colon) = rest[pos..].find(':') else {
            break;
        };
        let quoted = &rest[pos + colon + 1..];
        let Some(start) = quoted.find('"') else { break };
        let tail = &quoted[start + 1..];
        let Some(end) = tail.find('"') else { break };
        let url = tail[..end].replace("\\/", "/");
        // The asset name field precedes its `browser_download_url`, so the
        // closest `"name"` occurrence before `pos` wins: rsplit yields the
        // fragment after the LAST delimiter first (`.next()`), and that
        // fragment starts with the `: "Name.bin"` value we want.
        let name = rest[..pos]
            .rsplit("\"name\"")
            .next()
            .and_then(|chunk| {
                let colon = chunk.find(':')?;
                let quoted = &chunk[colon + 1..];
                let start = quoted.find('"')?;
                let tail = &quoted[start + 1..];
                let end = tail.find('"')?;
                Some(tail[..end].to_string())
            })
            .unwrap_or_default();
        assets.push((name, url));
        rest = &rest[pos + 1..];
    }
    assets
}

/// Direct `.bin` SMBus module assets listed in a GitHub release, resolved to
/// the canonical module filenames, matched case-insensitively.
pub fn bin_module_assets(json: &str) -> Vec<(&'static str, String)> {
    parse_release_assets(json)
        .into_iter()
        .filter_map(|(name, url)| {
            let canonical = if name.eq_ignore_ascii_case(MODULE_AMD_PIIX4) {
                MODULE_AMD_PIIX4
            } else if name.eq_ignore_ascii_case(MODULE_INTEL_I801) {
                MODULE_INTEL_I801
            } else {
                return None;
            };
            url.starts_with("https://").then_some((canonical, url))
        })
        .collect()
}

/// URL of the first `.zip` release asset, if the release carries one.
pub fn zip_asset_url(json: &str) -> Option<String> {
    parse_release_assets(json)
        .into_iter()
        .find(|(name, _)| name.to_ascii_lowercase().ends_with(".zip"))
        .map(|(_, url)| url)
}

/// Downloads the official signed SMBus modules from PawnIO.Modules releases.
/// The binaries are never bundled with halo-iro (GPLv3): they stay opt-in.
pub fn fetch_modules() -> Result<(), PawnIoError> {
    #[cfg(windows)]
    {
        windows::fetch_signed_modules()
    }
    #[cfg(not(windows))]
    {
        let _ = PawnIoError::NotInstalled;
        Err(PawnIoError::NotInstalled)
    }
}

/// Ensures the signed SMBus modules are available, fetching them when the
/// user opted in and the modules are missing.
pub fn ensure_modules(user_opted_in: bool) -> Result<(), PawnIoError> {
    if !module_status().missing.is_empty() {
        if !user_opted_in {
            return Err(PawnIoError::OptedOut);
        }
        fetch_modules()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registered_service_and_device_permissions_are_separate() {
        let status = status_from(false, Ok(DriverState::Running), || {
            panic!("Device opened without opt-in")
        });
        assert!(status.driver_installed);
        assert_eq!(status.state, DriverState::Running);
        let denied = status_from(true, Ok(DriverState::Registered), || {
            Err(PawnIoError::AccessDenied)
        });
        assert!(denied.driver_installed);
        assert_eq!(denied.state, DriverState::AccessDenied);
        assert!(denied.detail.contains("Administrator"));
    }
    #[test]
    fn missing_and_stopped_services_do_not_open_a_device() {
        for (err, state, installed) in [
            (PawnIoError::NotInstalled, DriverState::NotInstalled, false),
            (
                PawnIoError::ServiceStopped,
                DriverState::ServiceStopped,
                true,
            ),
        ] {
            let status = status_from(true, Err(err), || {
                panic!("Device opened without a running service")
            });
            assert_eq!((status.state, status.driver_installed), (state, installed));
        }
    }

    #[test]
    fn direct_bin_assets_resolve_without_a_zip() {
        let json = r#"{
            "tag_name": "v1.2",
            "assets": [
                { "name": "SmbusI801.bin",
                  "browser_download_url": "https://github.com/namazso/PawnIO.Modules/releases/download/v1.2/SmbusI801.bin" },
                { "name": "SmbusPIIX4.bin",
                  "browser_download_url": "https://github.com/namazso/PawnIO.Modules/releases/download/v1.2/SmbusPIIX4.bin" }
            ]
        }"#;
        let assets = bin_module_assets(json);
        assert_eq!(assets.len(), 2);
        let names: Vec<&str> = assets.iter().map(|(name, _)| *name).collect();
        assert!(names.contains(&MODULE_AMD_PIIX4));
        assert!(names.contains(&MODULE_INTEL_I801));
        for (_, url) in &assets {
            assert!(url.starts_with("https://github.com/"));
            assert!(url.ends_with(".bin"));
        }
        assert!(zip_asset_url(json).is_none());
    }

    #[test]
    fn direct_asset_match_is_case_insensitive_and_zip_still_falls_back() {
        let mixed_case = r#"{
            "assets": [
                { "name": "smbuspiix4.BIN",
                  "browser_download_url": "https://github.com/namazso/PawnIO.Modules/releases/download/v2/SMBUSPIIX4.BIN" }
            ]
        }"#;
        let assets = bin_module_assets(mixed_case);
        assert_eq!(assets.len(), 1);
        assert_eq!(assets[0].0, MODULE_AMD_PIIX4);
        assert!(assets[0].1.ends_with("SMBUSPIIX4.BIN"));

        let zip_only = r#"{
            "assets": [
                { "name": "pawnio-modules-1.2.zip",
                  "browser_download_url": "https://github.com/namazso/PawnIO.Modules/releases/download/v1.2/pawnio-modules-1.2.zip" }
            ]
        }"#;
        assert!(bin_module_assets(zip_only).is_empty());
        assert!(zip_asset_url(zip_only).is_some());
    }
}
