//! GitHub release discovery for Velopack's Windows feed. Only the installed
//! Update.exe may replace the app directory, after both processes have exited.
//! While the window is open the app offers the update. In the tray it installs
//! and restarts on its own.
use super::*;
use semver::Version;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::PathBuf,
    process::Command,
};
use tauri::Emitter;
use windows_sys::Win32::System::{
    Pipes::GetNamedPipeServerProcessId,
    Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
};

const API: &str = "https://api.github.com/repos/fahim-dskun/halo-iro/releases";
static CHECK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn asset(release: &Value, name: &str) -> Option<u64> {
    release["assets"]
        .as_array()?
        .iter()
        .find(|a| a["name"] == name)?["id"]
        .as_u64()
}

fn candidate(release: &Value, beta: bool) -> Option<Version> {
    let tag = release["tag_name"].as_str()?;
    let version = tag
        .strip_prefix('v')
        .unwrap_or(tag)
        .parse::<Version>()
        .ok()?;
    if release["draft"] != false
        || (!beta && (release["prerelease"] != false || !version.pre.is_empty()))
    {
        return None;
    }
    asset(release, "releases.win.json")?;
    Some(version)
}

fn get(agent: &ureq::Agent, id: Option<u64>) -> Result<Box<dyn Read + Send + Sync>, String> {
    let url = match id {
        Some(n) => format!("{API}/assets/{n}"),
        None => format!("{API}?per_page=100"),
    };
    let mut request = agent.get(&url).set(
        "Accept",
        if id.is_some() {
            "application/octet-stream"
        } else {
            "application/vnd.github+json"
        },
    );
    // Optional for collaborators while the repository is private. Never put
    // credentials in the installer, command line, diagnostics or config.
    if let Ok(token) = std::env::var("HALO_IRO_GITHUB_TOKEN") {
        request = request.set("Authorization", &format!("Bearer {token}"));
    }
    request
        .call()
        .map(|r| r.into_reader())
        .map_err(|e| match e {
            ureq::Error::Status(404, _) => {
                "GitHub could not find the release. Private releases require read access."
                    .to_owned()
            }
            ureq::Error::Status(code, _) => {
                format!("GitHub returned HTTP {code}. Try again later.")
            }
            _ => "Could not reach GitHub. Check your connection and try again.".to_owned(),
        })
}

fn json(agent: &ureq::Agent, id: Option<u64>) -> Result<Value, String> {
    serde_json::from_reader(get(agent, id)?.take(8 * 1024 * 1024))
        .map_err(|_| "Invalid GitHub release data.".into())
}

struct Package {
    version: Version,
    file: String,
    size: u64,
    hash: String,
    id: u64,
}

fn package(release: &Value, feed: &Value, version: Version) -> Option<Package> {
    let file = format!("halo-iro-{version}-full.nupkg");
    let row = feed["Assets"].as_array()?.iter().find(|a| {
        a["Type"] == "Full"
            && a["PackageId"] == "halo-iro"
            && a["Version"] == version.to_string()
            && a["FileName"] == file
    })?;
    Some(Package {
        id: asset(release, &file)?,
        file,
        version,
        size: row["Size"].as_u64()?,
        hash: row["SHA256"].as_str()?.to_owned(),
    })
}

/// The Velopack folder `exe` was installed into, or `None` for a portable copy.
pub(crate) fn install_root(exe: &std::path::Path) -> Option<PathBuf> {
    let current = exe.parent()?;
    let root = current.parent()?;
    (current.ends_with("current")
        && current.join("sq.version").is_file()
        && root.join("Update.exe").is_file())
    .then(|| root.to_owned())
}

fn installation() -> Option<PathBuf> {
    install_root(&std::env::current_exe().ok()?)
}

fn stage(agent: &ureq::Agent, root: &std::path::Path, pkg: &Package) -> Result<PathBuf, String> {
    let dir = root.join("packages");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(&pkg.file);
    let tmp = path.with_extension("partial");
    let mut data =
        get(agent, Some(pkg.id))?.take(pkg.size.saturating_add(1).min(512 * 1024 * 1024));
    let result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        let mut hash = Sha256::new();
        let mut buf = [0; 65536];
        loop {
            let n = data.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            file.write_all(&buf[..n])?;
        }
        file.sync_all()?;
        let len = file.metadata()?.len();
        drop(file);
        if len != pkg.size
            || !hash
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
                .eq_ignore_ascii_case(&pkg.hash)
        {
            return Err(std::io::Error::other(
                "The update failed its size or SHA-256 check.",
            ));
        }
        fs::rename(&tmp, &path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(tmp);
        return Err(e.to_string());
    }
    Ok(path)
}

fn preferences() -> Result<(bool, bool), String> {
    halo_core_types::ConfigStore::from_appdata()
        .and_then(|s| s.load())
        .map(|c| (c.auto_updates, c.beta_updates))
        .map_err(|e| e.to_string())
}

fn discover(beta: bool, install: bool) -> Result<(Value, Option<(PathBuf, PathBuf)>), String> {
    let agent = ureq::AgentBuilder::new()
        .user_agent(concat!("halo-iro/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .timeout(Duration::from_secs(120))
        .build();
    let releases = json(&agent, None)?;
    let latest = releases
        .as_array()
        .ok_or("Invalid release list.")?
        .iter()
        .filter_map(|r| candidate(r, beta).map(|v| (v, r)))
        .filter(|(v, _)| {
            v.cmp_precedence(&Version::parse(env!("CARGO_PKG_VERSION")).unwrap())
                .is_gt()
        })
        .max_by(|a, b| a.0.cmp_precedence(&b.0));
    let Some((version, release)) = latest else {
        return Ok((serde_json::json!({"status":"You're up to date."}), None));
    };
    let feed = json(&agent, asset(release, "releases.win.json"))?;
    let pkg = package(release, &feed, version)
        .ok_or("No matching Windows package in the update feed.")?;
    let Some(root) = installation() else {
        return Ok((
            serde_json::json!({"status":format!("Version {} is available. Download the portable ZIP from GitHub Releases.",pkg.version)}),
            None,
        ));
    };
    let message = serde_json::json!({"status":format!("Version {} is available.",pkg.version),"available":true});
    if !install {
        return Ok((message, None));
    }
    let path = stage(&agent, &root, &pkg)?;
    Ok((message, Some((root, path))))
}

// Wait on the process serving this exact pipe, even when it was started by a
// previous UI instance. Never kill an unrelated process with the same name.
async fn stop_daemon() -> Result<(), String> {
    let pipe = connect().await?;
    let mut pid = 0;
    // SAFETY: pipe and pid stay valid for the call, and we own the returned handle.
    let process = unsafe {
        if GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) == 0 {
            return Err("Cannot identify the lighting daemon.".into());
        }
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if handle.is_null() {
            return Err("Cannot monitor the lighting daemon.".into());
        }
        OwnedHandle::from_raw_handle(handle)
    };
    exchange(pipe, "reload_daemon".into(), Value::Null).await?;
    for _ in 0..300 {
        // SAFETY: the owned process handle remains open throughout the wait.
        if unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } == 0 {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err("The lighting daemon is still busy. Update cancelled.".into())
}

fn window_open(app: &tauri::AppHandle) -> bool {
    app.get_webview_window("main")
        .is_some_and(|window| window.is_visible().unwrap_or(true))
}

pub fn schedule(app: tauri::AppHandle) {
    if installation().is_none() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        loop {
            // Install only while the window is hidden. An open window gets a
            // prompt and waits for Update and restart.
            let open = window_open(&app);
            match check_updates(app.clone(), !open, true).await {
                Ok(message)
                    if window_open(&app) && message["available"].as_bool() == Some(true) =>
                {
                    let _ = app.emit("update-available", &message);
                }
                Err(message) => eprintln!("Update check: {message}"),
                _ => {}
            }
            tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
        }
    });
}

#[tauri::command]
pub async fn check_updates(
    app: tauri::AppHandle,
    install: bool,
    automatic: bool,
) -> Result<Value, String> {
    let _check = CHECK
        .try_lock()
        .map_err(|_| "An update check is already running.")?;
    let (auto, beta) = preferences()?;
    if automatic && (!auto || installation().is_none()) {
        return Ok(
            serde_json::json!({"status":"Use Check for updates to check this copy manually."}),
        );
    }
    let (message, ready) = tauri::async_runtime::spawn_blocking(move || discover(beta, install))
        .await
        .map_err(|e| e.to_string())??;
    if let Some((root, path)) = ready {
        let _exclusive = IPC.write().await;
        let (enabled, channel) = preferences()?;
        if channel != beta || (automatic && !enabled) {
            return Err("Update settings changed. Check again.".into());
        }
        if automatic && window_open(&app) {
            return Ok(message);
        }
        stop_daemon().await?;
        if let Err(e) = Command::new(root.join("Update.exe"))
            .current_dir(&root)
            .args([
                "apply",
                "--waitPid",
                &std::process::id().to_string(),
                "--package",
            ])
            .arg(path)
            .args(if automatic {
                vec!["--", "--minimized"]
            } else {
                vec![]
            })
            .creation_flags(0x08000000)
            .spawn()
        {
            let _ = connect().await;
            return Err(format!("Could not start Velopack: {e}"));
        }
        UPDATING.store(true, Ordering::Release);
        app.exit(0);
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn stable_and_opt_in_channels() {
        let mut r = json!({"draft":false,"prerelease":false,"tag_name":"v1.1.0","assets":[{"name":"releases.win.json","id":1}]});
        assert!(candidate(&r, false).is_some() && candidate(&r, true).is_some());
        r["prerelease"] = json!(true);
        assert!(candidate(&r, false).is_none() && candidate(&r, true).is_some());
        r["tag_name"] = json!("v1.1.0-beta.2");
        r["prerelease"] = json!(false);
        assert!(candidate(&r, false).is_none() && candidate(&r, true).is_some());
        r["draft"] = json!(true);
        assert!(candidate(&r, true).is_none());
    }
    #[test]
    fn require_matching_full_package() {
        let name = "halo-iro-1.0.0-full.nupkg";
        let r = json!({"assets":[{"name":name,"id":2}]});
        let mut f = json!({"Assets":[{"Type":"Full","PackageId":"halo-iro","Version":"1.0.0","FileName":name,"SHA256":"abc","Size":123}]});
        assert!(package(&r, &f, Version::new(1, 0, 0)).is_some());
        f["Assets"][0]["FileName"] = json!("../other.nupkg");
        assert!(package(&r, &f, Version::new(1, 0, 0)).is_none());
    }
}
