mod autostart;
#[cfg(windows)]
mod updates;
static IPC: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());
static UPDATING: AtomicBool = AtomicBool::new(false);

use halo_core_types::ipc::{Reply, Request, Response, MAX_FRAME, PIPE};
use serde_json::Value;
use std::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::Duration,
};
use tauri::{
    menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Manager,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

#[cfg(windows)]
async fn connect() -> Result<tokio::net::windows::named_pipe::NamedPipeClient, String> {
    use std::os::windows::process::CommandExt;
    use tokio::net::windows::named_pipe::ClientOptions;
    static LAUNCH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    static DAEMON: tokio::sync::Mutex<Option<std::process::Child>> =
        tokio::sync::Mutex::const_new(None);
    if let Ok(c) = ClientOptions::new()
        .security_qos_flags(0x0010_0000)
        .open(PIPE)
    {
        return Ok(c);
    }
    let _lock = LAUNCH.lock().await;
    let mut spawned = false;
    // Expanded hardware probes can take longer on PCs with multiple USB/GPU devices.
    for _ in 0..1200 {
        match ClientOptions::new()
            .security_qos_flags(0x0010_0000)
            .open(PIPE)
        {
            Ok(c) => return Ok(c),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if !spawned {
                    // Wait for a previous daemon to fully exit before spawning a
                    // replacement; force-kill it only if it lingers past 4 seconds.
                    let mut guard = DAEMON.lock().await;
                    if let Some(mut child) = guard.take() {
                        let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
                        loop {
                            match child.try_wait() {
                                Ok(Some(_)) => break,
                                Ok(None) if tokio::time::Instant::now() < deadline => {
                                    tokio::time::sleep(Duration::from_millis(25)).await;
                                }
                                _ => {
                                    let _ = child.kill();
                                    let _ = child.wait();
                                    break;
                                }
                            }
                        }
                    }
                    drop(guard);
                    let exe = std::env::current_exe()
                        .map_err(|e| e.to_string())?
                        .with_file_name("halo-iro-daemon.exe");
                    let child = std::process::Command::new(exe)
                        .creation_flags(0x08000000)
                        .spawn()
                        .map_err(|e| format!("Start daemon: {e}"))?;
                    *DAEMON.lock().await = Some(child);
                    spawned = true;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(e) if e.raw_os_error() == Some(231) => {
                tokio::time::sleep(Duration::from_millis(12)).await;
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Lighting daemon did not become ready".into())
}
#[tauri::command]
async fn rpc(method: String, params: Value) -> Result<Value, String> {
    #[cfg(windows)]
    {
        let _guard = IPC.read().await;
        if UPDATING.load(Ordering::Acquire) {
            return Err("Restarting for an update.".into());
        }
        exchange(connect().await?, method, params).await
    }
    #[cfg(not(windows))]
    {
        let _ = (params, method);
        Err("Windows required".into())
    }
}

#[cfg(windows)]
async fn exchange(
    mut pipe: tokio::net::windows::named_pipe::NamedPipeClient,
    method: String,
    params: Value,
) -> Result<Value, String> {
    static ID: AtomicU64 = AtomicU64::new(1);
    let id = ID.fetch_add(1, Ordering::Relaxed);
    let request = Request::new(id, method.clone(), params);
    let mut msg = serde_json::to_vec(&request).map_err(|e| e.to_string())?;
    msg.push(b'\n');
    if msg.len() as u64 > MAX_FRAME {
        return Err("Request too large".into());
    }
    tokio::time::timeout(
        Duration::from_secs(
            if method == "rediscover_devices"
                || method == "force_close_conflicts"
                || method == "set_health_option"
                || method == "save_config"
                || method == "import_settings"
            {
                90
            } else {
                20
            },
        ),
        async {
            pipe.write_all(&msg).await.map_err(|e| e.to_string())?;
            let mut line = Vec::new();
            BufReader::new(pipe.take(MAX_FRAME + 1))
                .read_until(b'\n', &mut line)
                .await
                .map_err(|e| e.to_string())?;
            if line.len() as u64 > MAX_FRAME || line.last() != Some(&b'\n') {
                return Err("Incomplete IPC response".into());
            }
            let r: Response = serde_json::from_slice(&line).map_err(|e| e.to_string())?;
            if r.id != id || r.jsonrpc != "2.0" {
                return Err("Unexpected IPC response".into());
            }
            match r.reply {
                Reply::Result(v) => Ok(v),
                Reply::Error { message, .. } => Err(message),
            }
        },
    )
    .await
    .map_err(|_| "Lighting daemon timed out".to_string())?
}

/// Save a transfer document to the user's Downloads without overwriting files.
#[tauri::command]
fn save_transfer_file(
    app: tauri::AppHandle,
    file_name: String,
    content: String,
) -> Result<String, String> {
    use std::io::Write;
    if file_name.len() > 200
        || !file_name.ends_with(".json")
        || !file_name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
        || file_name.starts_with('.')
        || content.len() > 16 * 1024 * 1024
    {
        return Err("Invalid transfer file".into());
    }
    let dir = app.path().download_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = file_name.trim_end_matches(".json");
    for n in 0..1000 {
        let path = dir.join(if n == 0 {
            file_name.clone()
        } else {
            format!("{stem} ({n}).json")
        });
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(content.as_bytes())
                    .map_err(|e| e.to_string())?;
                file.sync_all().map_err(|e| e.to_string())?;
                return Ok(path.to_string_lossy().into_owned());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("Too many exports with the same name".into())
}

static SKIP_LAUNCH_INTRO: AtomicBool = AtomicBool::new(false);

#[tauri::command]
fn should_skip_launch_intro() -> bool {
    SKIP_LAUNCH_INTRO.load(Ordering::Relaxed)
}

fn open(app: &tauri::AppHandle) {
    SKIP_LAUNCH_INTRO.store(true, Ordering::Relaxed);
    let window = app.get_webview_window("main").or_else(|| {
        let config = app.config().app.windows.first()?;
        tauri::WebviewWindowBuilder::from_config(app, config)
            .ok()?
            .build()
            .ok()
    });
    if let Some(w) = window {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}
fn tray_icon() -> tauri::Result<tauri::image::Image<'static>> {
    #[cfg(windows)]
    let light = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|key| key.get_value::<u32, _>("SystemUsesLightTheme"))
        .is_ok_and(|value| value == 1);
    #[cfg(not(windows))]
    let light = false;
    tauri::image::Image::from_bytes(if light {
        include_bytes!("../icons/tray-light.png")
    } else {
        include_bytes!("../icons/tray-dark.png")
    })
}
/// Builds the tray menu, including a Profiles submenu built from saved scene
/// profiles (the active one gets a checkmark).
fn build_tray_menu(
    app: &tauri::AppHandle,
    profiles: &[(String, bool)],
) -> tauri::Result<Menu<tauri::Wry>> {
    let mut items: Vec<Box<dyn IsMenuItem<tauri::Wry>>> = Vec::new();
    for (id, title) in [
        ("show", "Open halo-iro"),
        ("toggle", "Toggle lights on/off"),
        ("next_effect", "Switch effect"),
    ] {
        items.push(Box::new(MenuItem::with_id(
            app,
            id,
            title,
            true,
            None::<&str>,
        )?));
    }
    items.push(Box::new(PredefinedMenuItem::separator(app)?));
    let mut profile_items: Vec<Box<dyn IsMenuItem<tauri::Wry>>> = Vec::new();
    if profiles.is_empty() {
        profile_items.push(Box::new(MenuItem::with_id(
            app,
            "no_profiles",
            "No saved profiles",
            false,
            None::<&str>,
        )?));
    } else {
        for (name, active) in profiles {
            let item = CheckMenuItem::with_id(
                app,
                format!("profile:{name}"),
                name,
                true,
                *active,
                None::<&str>,
            )?;
            profile_items.push(Box::new(item));
        }
    }
    let profile_refs: Vec<&dyn IsMenuItem<tauri::Wry>> =
        profile_items.iter().map(|item| item.as_ref()).collect();
    items.push(Box::new(Submenu::with_items(
        app,
        "Profiles",
        true,
        &profile_refs,
    )?));
    items.push(Box::new(PredefinedMenuItem::separator(app)?));
    items.push(Box::new(MenuItem::with_id(
        app,
        "quit",
        "Quit",
        true,
        None::<&str>,
    )?));
    let refs: Vec<&dyn IsMenuItem<tauri::Wry>> = items.iter().map(|item| item.as_ref()).collect();
    Menu::with_items(app, &refs)
}

/// Re-reads saved profiles over IPC and rebuilds the tray menu so profile
/// changes made anywhere (UI or tray) stay reflected, with the active one
/// checked.
async fn refresh_tray_menu(app: tauri::AppHandle) {
    let profiles: Vec<(String, bool)> = match rpc("load_config".into(), Value::Null).await {
        Ok(v) => {
            let active = v
                .get("active_profile")
                .and_then(Value::as_str)
                .map(str::to_owned);
            v.get("profiles")
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .filter_map(|row| {
                            let name = row.get("name").and_then(Value::as_str)?;
                            Some((name.to_owned(), active.as_deref() == Some(name)))
                        })
                        .collect()
                })
                .unwrap_or_default()
        }
        Err(e) => {
            eprintln!("tray profiles: {e}");
            Vec::new()
        }
    };
    if let Some(tray) = app.tray_by_id("halo") {
        if let Ok(menu) = build_tray_menu(&app, &profiles) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

#[tauri::command]
fn open_about_link(link: &str) -> Result<(), String> {
    let url = match link {
        "home" => "https://dskun.dev",
        "mochi" => "https://github.com/iimochiko",
        "github" => "https://github.com/fahim-dskun",
        _ => return Err("Unknown link".into()),
    };
    let windows = std::env::var_os("SystemRoot").ok_or("Windows folder unavailable")?;
    std::process::Command::new(std::path::PathBuf::from(windows).join("explorer.exe"))
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|err| err.to_string())
}

#[tauri::command]
fn refresh_tray(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(refresh_tray_menu(app));
}

#[tauri::command]
fn is_admin() -> bool {
    #[cfg(windows)]
    {
        halo_bus_lamparray::launch::elevated()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[tauri::command]
async fn restart_admin(app: tauri::AppHandle) -> Result<bool, String> {
    #[cfg(windows)]
    if !is_admin() && halo_bus_lamparray::launch::request_admin().map_err(|e| e.to_string())? {
        // Child waits for this instance to release the tray and single-instance mutex.
        let _ = tokio::time::timeout(
            Duration::from_secs(2),
            rpc("reload_daemon".into(), Value::Null),
        )
        .await;
        app.exit(0);
        return Ok(true);
    }
    Ok(false)
}

#[cfg(windows)]
fn hand_off_launch() -> bool {
    use halo_bus_lamparray::launch;
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--elevated-attempt") {
        if let Some(pid) = args
            .iter()
            .find_map(|a| a.strip_prefix("--wait-parent=")?.parse().ok())
        {
            launch::wait_for_parent(pid);
        }
        return false;
    }
    if is_admin()
        || args
            .iter()
            .any(|a| matches!(a.as_str(), "--minimized" | "--no-elevate"))
        || launch::existing_window()
    {
        return false;
    }
    let prompt = halo_core_types::ConfigStore::from_appdata()
        .and_then(|s| s.load())
        .is_ok_and(|cfg| cfg.prompt_admin_on_launch);
    prompt && launch::request_admin().unwrap_or(false)
}

pub fn run() {
    // Velopack fast hooks must exit before elevation, WebView, or IPC startup.
    if matches!(
        std::env::args().nth(1).as_deref(),
        Some(
            "--veloapp-install"
                | "--veloapp-obsolete"
                | "--veloapp-updated"
                | "--veloapp-uninstall"
        )
    ) {
        if std::env::args().nth(1).as_deref() == Some("--veloapp-uninstall") {
            autostart::remove_all();
        }
        return;
    }
    // Elevated one-shot helper: create the Start-with-Windows logon task, then exit.
    if std::env::args()
        .skip(1)
        .any(|a| a == autostart::REGISTER_FLAG)
    {
        std::process::exit(autostart::run_register_helper());
    }
    #[cfg(windows)]
    if hand_off_launch() {
        return;
    }
    let builder = tauri::Builder::default();
    #[cfg(windows)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || open(&handle));
    }));
    builder
        .setup(|app| {
            #[cfg(windows)]
            {
                let handle = app.handle().clone();
                halo_bus_lamparray::hotkeys::listen(move |method| {
                    let app = handle.clone();
                    tauri::async_runtime::spawn(async move {
                        match rpc(method.into(), Value::Null).await {
                            Ok(value) => {
                                use tauri::Emitter;
                                let _ = app.emit("lighting-changed", &value);
                                if method == "next_profile" {
                                    refresh_tray_menu(app).await;
                                }
                            }
                            Err(e) => eprintln!("Lighting shortcut: {e}"),
                        }
                    });
                });
            }
            // Start with Windows is on by default; upgrade to the elevated task when possible.
            std::thread::spawn(autostart::sync_on_launch);
            // `--minimized` (used by the Start-with-Windows task and registry entry):
            // start hidden in the tray without blocking daemon startup.
            if std::env::args().any(|arg| arg == "--minimized") {
                SKIP_LAUNCH_INTRO.store(true, Ordering::Relaxed);
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }
            let menu = build_tray_menu(app.handle(), &[])?;
            TrayIconBuilder::with_id("halo")
                .icon(tray_icon()?)
                .tooltip("halo-iro")
                .menu(&menu)
                .on_menu_event(|app, event| {
                    let method = event.id.as_ref().to_owned();
                    let app = app.clone();
                    if method == "show" {
                        open(&app);
                        return;
                    }
                    if let Some(name) = method.strip_prefix("profile:") {
                        let name = name.to_owned();
                        let app = app.clone();
                        tauri::async_runtime::spawn(async move {
                            use tauri::Emitter;
                            match rpc("apply_profile".into(), serde_json::json!({ "name": name }))
                                .await
                            {
                                Ok(value) => {
                                    let _ = app.emit("lighting-changed", value);
                                }
                                Err(e) => eprintln!("{e}"),
                            }
                            refresh_tray_menu(app.clone()).await;
                        });
                        return;
                    }
                    tauri::async_runtime::spawn(async move {
                        let quit = method == "quit";
                        use tauri::Emitter;
                        match rpc(method, Value::Null).await {
                            Ok(value) if !quit => {
                                let _ = app.emit("lighting-changed", value);
                            }
                            Ok(_) => (),
                            Err(e) => eprintln!("{e}"),
                        }
                        if quit {
                            app.exit(0)
                        }
                    });
                })
                .on_tray_icon_event(|tray, event| {
                    if matches!(
                        event,
                        TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        }
                    ) {
                        open(tray.app_handle());
                    }
                })
                .build(app)?;
            #[cfg(windows)]
            updates::schedule(app.handle().clone());
            // Populate the Profiles submenu once the daemon answers.
            tauri::async_runtime::spawn(refresh_tray_menu(app.handle().clone()));
            Ok(())
        })
        .on_window_event(|w, event| {
            if matches!(event, tauri::WindowEvent::CloseRequested { .. }) {
                tauri::async_runtime::spawn(async {
                    let _ = rpc("stop_identify".into(), Value::Null).await;
                });
            }
            if let tauri::WindowEvent::ThemeChanged(_) = event {
                if let Some(tray) = w.app_handle().tray_by_id("halo") {
                    if let Ok(icon) = tray_icon() {
                        let _ = tray.set_icon(Some(icon));
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            #[cfg(windows)]
            updates::check_updates,
            save_transfer_file,
            rpc,
            is_admin,
            restart_admin,
            refresh_tray,
            open_about_link,
            should_skip_launch_intro,
            autostart::get_autostart,
            autostart::set_autostart
        ])
        .build(tauri::generate_context!())
        .expect("build halo-iro")
        .run(|_, event| {
            if let tauri::RunEvent::ExitRequested {
                api, code: None, ..
            } = event
            {
                api.prevent_exit();
            }
        });
}
