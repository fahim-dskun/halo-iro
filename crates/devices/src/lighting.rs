use crate::{
    drunkdeer_a75::DrunkDeerA75Driver, gigabyte_ite::GigabyteIteDriver,
    virtual_rig::build_virtual_test_bench,
};
use halo_core_types::{ChannelInfo, DeviceBus, DeviceCategory as Category, DeviceDescriptor};
use halo_core_types::{
    ChannelMapping, Color, DeviceSyncMode, DeviceTemplate, HaloConfig, IdentifySession, Point2D,
    RgbDevice,
};
use halo_effect_engine::{CanvasRenderer, ScreenGrid};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Condvar, Mutex,
};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

struct DeviceMailboxState {
    stop: bool,
    pending: Vec<(u64, bool, PlannedWrite)>,
    pended_retry: Vec<(u64, bool, PlannedWrite)>,
    last_dispatched: HashMap<usize, (u64, bool, Option<Vec<Color>>)>,
}

struct DeviceWorkerHandle {
    device_id: String,
    unavailable: Arc<AtomicBool>,
    mailbox: Arc<(Mutex<DeviceMailboxState>, Condvar)>,
    outcomes: Arc<Mutex<Vec<(u64, PlannedWrite, WriteOutcome)>>>,
    join: Option<JoinHandle<Box<dyn RgbDevice>>>,
}

impl DeviceWorkerHandle {
    fn spawn(mut dev: Box<dyn RgbDevice>, bank_rev: Arc<AtomicU64>) -> Self {
        let device_id = dev.descriptor().id.clone();
        let unavailable = Arc::new(AtomicBool::new(dev.unavailable()));
        let mailbox = Arc::new((
            Mutex::new(DeviceMailboxState {
                stop: false,
                pending: Vec::new(),
                pended_retry: Vec::new(),
                last_dispatched: HashMap::new(),
            }),
            Condvar::new(),
        ));
        let outcomes = Arc::new(Mutex::new(Vec::new()));

        let w_unavailable = Arc::clone(&unavailable);
        let w_mailbox = Arc::clone(&mailbox);
        let w_outcomes = Arc::clone(&outcomes);
        let thread_name = format!(
            "halo-dev-{}",
            device_id
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .take(20)
                .collect::<String>()
        );
        let builder = std::thread::Builder::new().name(thread_name);
        let spawn_fn = move || -> Box<dyn RgbDevice> {
            let (lock, cvar) = &*w_mailbox;
            let mut batch: Vec<(u64, bool, PlannedWrite)> = Vec::new();
            // Nothing to keep alive until the first write.
            let mut last_io: Option<Instant> = None;
            loop {
                batch.clear();
                {
                    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if state.stop {
                            return dev;
                        }
                        if !state.pending.is_empty() {
                            std::mem::swap(&mut batch, &mut state.pending);
                            // Drop any stale pended_retry entries superseded by a new pending write for the same channel.
                            state.pended_retry.retain(|(_, _, rw)| {
                                !batch.iter().any(|(_, _, nw)| nw.channel == rw.channel)
                            });
                            if !state.pended_retry.is_empty() {
                                batch.append(&mut state.pended_retry);
                            }
                            break;
                        }
                        if !state.pended_retry.is_empty() {
                            let (guard, timeout_res) = cvar
                                .wait_timeout(state, Duration::from_millis(20))
                                .unwrap_or_else(|e| e.into_inner());
                            state = guard;
                            if state.stop {
                                return dev;
                            }
                            if !state.pending.is_empty() {
                                std::mem::swap(&mut batch, &mut state.pending);
                                state.pended_retry.retain(|(_, _, rw)| {
                                    !batch.iter().any(|(_, _, nw)| nw.channel == rw.channel)
                                });
                                batch.append(&mut state.pended_retry);
                                break;
                            }
                            if timeout_res.timed_out() && !state.pended_retry.is_empty() {
                                std::mem::swap(&mut batch, &mut state.pended_retry);
                                break;
                            }
                            continue;
                        }
                        let due = dev
                            .refresh_interval()
                            .zip(last_io)
                            .map(|(quiet, at)| at + quiet);
                        let Some(due) = due else {
                            state = cvar.wait(state).unwrap_or_else(|e| e.into_inner());
                            continue;
                        };
                        let now = Instant::now();
                        if now < due {
                            state = cvar
                                .wait_timeout(state, due - now)
                                .unwrap_or_else(|e| e.into_inner())
                                .0;
                            continue;
                        }
                        drop(state);
                        // A lasting fault surfaces on the next real write.
                        let _ = dev.refresh();
                        last_io = Some(Instant::now());
                        state = lock.lock().unwrap_or_else(|e| e.into_inner());
                    }
                }

                let is_unavail = dev.unavailable();
                w_unavailable.store(is_unavail, Ordering::Release);
                if is_unavail {
                    let mut out = w_outcomes.lock().unwrap_or_else(|e| e.into_inner());
                    for (rev, _, w) in batch.drain(..) {
                        out.push((rev, w, WriteOutcome::Unavailable));
                    }
                    continue;
                }

                for (rev, blackout, w) in batch.drain(..) {
                    let current_rev = bank_rev.load(Ordering::Acquire);
                    if rev != current_rev {
                        lock.lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .last_dispatched
                            .remove(&w.channel);
                        w_outcomes.lock().unwrap_or_else(|e| e.into_inner()).push((
                            rev,
                            w,
                            WriteOutcome::Pended,
                        ));
                        continue;
                    }
                    let outcome = match &w.frame {
                        None => WriteOutcome::Available,
                        Some(f) => {
                            let res = if let Some(s) = w.hardware {
                                dev.play_hardware(s)
                            } else if blackout {
                                dev.write_channel(w.channel, f).map(|()| true)
                            } else if w.static_only {
                                dev.try_write_static(w.channel, f)
                            } else {
                                dev.try_write_channel(w.channel, f)
                            };
                            match res {
                                Ok(true) => WriteOutcome::Sent,
                                Ok(false) => {
                                    // Keep the latest throttled/pended write in `pended_retry` so
                                    // one-shot static clicks complete automatically once cooldown expires.
                                    let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
                                    if !state.pending.iter().any(|(_, _, p)| p.channel == w.channel)
                                    {
                                        state
                                            .pended_retry
                                            .retain(|(_, _, p)| p.channel != w.channel);
                                        state.pended_retry.push((
                                            rev,
                                            blackout,
                                            PlannedWrite {
                                                hardware: w.hardware,
                                                static_only: w.static_only,
                                                key: w.key.clone(),
                                                device_id: w.device_id.clone(),
                                                channel: w.channel,
                                                frame: w.frame.clone(),
                                                intended: w.intended.clone(),
                                            },
                                        ));
                                    }
                                    WriteOutcome::Pended
                                }
                                Err(halo_core_types::DeviceError::TransientIo(e)) => {
                                    lock.lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .last_dispatched
                                        .remove(&w.channel);
                                    WriteOutcome::TransientFailed(e)
                                }
                                Err(e) => {
                                    lock.lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .last_dispatched
                                        .remove(&w.channel);
                                    WriteOutcome::Failed(e.to_string())
                                }
                            }
                        }
                    };
                    w_outcomes
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((rev, w, outcome));
                }
                last_io = Some(Instant::now());
                w_unavailable.store(dev.unavailable(), Ordering::Release);
            }
        };
        let join = builder
            .spawn(spawn_fn)
            .unwrap_or_else(|_| std::thread::spawn(move || unreachable!("spawn failed")));
        Self {
            device_id,
            unavailable,
            mailbox,
            outcomes,
            join: Some(join),
        }
    }

    fn enqueue(&self, revision: u64, blackout: bool, w: PlannedWrite) {
        let (lock, cvar) = &*self.mailbox;
        let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
        let same_as_last = state
            .last_dispatched
            .get(&w.channel)
            .is_some_and(|(r, b, f)| *r == revision && *b == blackout && *f == w.frame);
        if w.frame.is_some() && same_as_last {
            return;
        }
        if w.frame.is_some() {
            state
                .last_dispatched
                .insert(w.channel, (revision, blackout, w.frame.clone()));
        }
        if let Some(slot) = state
            .pending
            .iter_mut()
            .find(|(_, _, p)| p.channel == w.channel)
        {
            *slot = (revision, blackout, w);
        } else {
            state.pending.push((revision, blackout, w));
        }
        cvar.notify_one();
    }

    fn drain_outcomes(&self) -> Vec<(u64, PlannedWrite, WriteOutcome)> {
        let mut out = self.outcomes.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *out)
    }

    fn stop_and_join(&mut self) -> Option<Box<dyn RgbDevice>> {
        {
            let (lock, cvar) = &*self.mailbox;
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            state.stop = true;
            cvar.notify_all();
        }
        self.join.take().and_then(|h| h.join().ok())
    }
}

struct DeviceBank {
    handles: Mutex<Vec<Box<dyn RgbDevice>>>,
    workers: Mutex<Option<Vec<DeviceWorkerHandle>>>,
    revision: Arc<AtomicU64>,
}

impl DeviceBank {
    fn stop_workers(&self) {
        let workers = self
            .workers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(mut list) = workers {
            let mut handles = self.handles.lock().unwrap_or_else(|e| e.into_inner());
            for mut w in list.drain(..) {
                if let Some(dev) = w.stop_and_join() {
                    handles.push(dev);
                }
            }
        }
    }
}

impl Drop for DeviceBank {
    fn drop(&mut self) {
        self.stop_workers();
    }
}

pub struct RenderPlan {
    bank: Arc<DeviceBank>,
    revision: u64,
    writes: Vec<PlannedWrite>,
    blackout: bool,
}

struct PlannedWrite {
    hardware: Option<halo_core_types::HardwareScene>,
    static_only: bool,
    key: String,
    device_id: String,
    channel: usize,
    frame: Option<Vec<Color>>,
    intended: Option<Vec<Color>>,
}

impl RenderPlan {
    /// Read-only view of the planned hardware writes for tests and diagnostics:
    /// `(device_id, channel, frame)` where `frame` is `None` when the device is
    /// merely available (no color payload) this tick.
    pub fn planned_writes(&self) -> Vec<(&str, usize, Option<&[Color]>)> {
        self.writes
            .iter()
            .map(|w| (w.device_id.as_str(), w.channel, w.frame.as_deref()))
            .collect()
    }
}

enum WriteOutcome {
    Sent,
    Pended,
    TransientFailed(String),
    Available,
    Unavailable,
    Missing,
    Failed(String),
}

pub struct RenderResults {
    bank: Arc<DeviceBank>,
    revision: u64,
    outcomes: Vec<(u64, PlannedWrite, WriteOutcome)>,
}

/// One sanitized recent hardware-write result, kept for diagnostics export.
#[derive(Clone, Serialize)]
pub struct WriteRecord {
    pub device_id: String,
    pub channel: usize,
    pub outcome: String,
}

#[derive(Clone, Serialize)]
pub struct Channel {
    pub hardware_capable: bool,
    pub is_webhid_peripheral: bool,
    pub channel_id: String,
    pub default_sync_mode: DeviceSyncMode,
    #[serde(flatten)]
    pub mapping: ChannelMapping,
    pub hardware_label: String,
    pub bus: String,
    pub requires_pawnio: bool,
    pub needs_mapping: bool,
    pub max_led_count: usize,
    pub resizable: bool,
    pub reported_led_count: Option<usize>,
}
impl Channel {
    pub fn auto_count(&self, category: Category) -> usize {
        halo_core_types::recommended_led_count(category, self.reported_led_count)
            .min(self.max_led_count)
    }
}

/// Filter the monitor once per capture. Publish only meaningful changes at
/// most every five seconds to devices that may store profile writes in flash.
#[derive(Default)]
struct StaticAmbient {
    filtered: Option<Color>,
    published: Option<(Instant, ScreenGrid)>,
}

impl StaticAmbient {
    fn update(&mut self, sample: Option<Color>, now: Instant) {
        let Some(sample) = sample else {
            *self = Self::default();
            return;
        };
        let next = self.filtered.map_or(sample, |old| old.lerp(sample, 0.2));
        self.filtered = Some(next);
        if let Some((last, grid)) = &self.published {
            let old = grid.pixels[0];
            let delta = old
                .r
                .abs_diff(next.r)
                .max(old.g.abs_diff(next.g))
                .max(old.b.abs_diff(next.b));
            if now.duration_since(*last) < Duration::from_secs(5) || delta < 8 {
                return;
            }
        }
        self.published = Some((
            now,
            ScreenGrid {
                width: 1,
                height: 1,
                pixels: vec![next],
            },
        ));
    }
}

pub struct Lighting {
    hardware_last: HashMap<String, halo_core_types::HardwareScene>,
    pub native_claims: Vec<String>,
    pub gpu_diagnostics: Vec<String>,
    pub ram_diagnostics: Vec<String>,
    pub loaded_plugins: Vec<crate::plugin_loader::LoadedPluginInfo>,
    pub plugin_warnings: Vec<String>,
    bank: Arc<DeviceBank>,
    lamp_names: HashMap<String, String>,
    unavailable: HashSet<String>,
    blackout: bool,
    /// Runtime idle-dimming scalar (0..=1) multiplied into global brightness.
    idle_scale: f32,
    pub channels: Vec<Channel>,
    pub config: HaloConfig,
    defaults: Vec<Channel>,
    identify: Option<IdentifySession>,
    calibration_preview: Option<Color>,
    active: bool,
    last: HashMap<String, Vec<Color>>,
    intended_last: HashMap<String, Vec<Color>>,
    clear_hidden: HashSet<String>,
    failed: std::collections::HashSet<String>,
    transient_streaks: HashMap<String, u8>,
    pub error: Option<String>,
    /// Latest downscaled desktop capture for `EffectSpec::AmbientScreen`,
    /// published by the daemon's DXGI capture worker (`crate::ambient`).
    screen: Option<halo_effect_engine::ScreenGrid>,
    target_screen: Option<ScreenGrid>,
    elapsed: f64,
    scene_time: f64,
    pub audio: [f32; 8],
    static_ambient: StaticAmbient,
    /// Ring buffer of recent sanitized write outcomes for diagnostics.
    recent: std::collections::VecDeque<WriteRecord>,
}

/// Extracts `vid:pid` (lower-case) from a HID device path such as
/// `hid\\?\hid#vid_1532&pid_0203#...`, if present.
fn hid_vid_pid(path: &str) -> Option<String> {
    let path = path.to_ascii_lowercase();
    let vid = path.split_once("vid_")?.1.get(..4)?;
    let pid = path.split_once("&pid_")?.1.get(..4)?;
    Some(format!("{vid}:{pid}"))
}

fn classify(
    d: &DeviceDescriptor,
    info: &ChannelInfo,
    hint: Option<Category>,
) -> (String, Category, bool) {
    let number = info.index + 1;
    if d.id.contains("drunkdeer-a75") {
        return ("DrunkDeer A75 Keyboard".into(), Category::Keyboard, true);
    }
    if d.bus == DeviceBus::NetworkWled {
        let name = d.model.trim();
        return (
            if name.is_empty() {
                format!("{} light", d.vendor)
            } else {
                name.to_string()
            },
            Category::LedStrip,
            true,
        );
    }
    if info.requires_user_mapping {
        let label = if info.hardware_label.starts_with("LED") {
            "Lighting Zone"
        } else {
            "ARGB Header"
        };
        return (
            format!("{} {label} {number}", d.vendor),
            Category::Other,
            false,
        );
    }
    if d.requires_pawnio || d.bus == DeviceBus::SmbusPawnIo {
        if d.id.starts_with("dimm-") {
            return (
                format!(
                    "{} {} ({})",
                    d.vendor,
                    d.model,
                    d.id.trim_start_matches("dimm-")
                ),
                Category::Ram,
                true,
            );
        }
        let generation = if d.model.contains("010") && d.model.starts_with("DIMM_") {
            "ENE"
        } else if d.model.contains("DDR5") || info.hardware_label.contains("DDR5") {
            "DDR5"
        } else {
            "RGB"
        };
        let slot =
            d.id.strip_prefix("ene-ram-")
                .and_then(|s| usize::from_str_radix(s, 16).ok())
                .map_or(number, |v| v.saturating_sub(0x70) + 1);
        return (format!("{generation} RAM {slot}"), Category::Ram, true);
    }
    if matches!(
        d.bus,
        DeviceBus::NvapiI2c | DeviceBus::AmdAdlxI2c | DeviceBus::IntelIgclI2c
    ) || d.id.contains("rtx3080")
    {
        let name = if d
            .model
            .to_ascii_lowercase()
            .starts_with(&d.vendor.to_ascii_lowercase())
        {
            d.model.clone()
        } else {
            format!("{} {}", d.vendor, d.model)
        };
        return (name, Category::Gpu, true);
    }
    let id = d.id.to_ascii_lowercase();
    let cat = hint.unwrap_or_else(|| {
        if ["pid_0203", "pid_0209", "pid_c336"]
            .iter()
            .any(|v| id.contains(v))
        {
            Category::Keyboard
        } else if d.is_webhid_peripheral {
            Category::Mouse
        } else {
            Category::Other
        }
    });
    let mut name = d.model.trim().to_owned();
    if name.is_empty() || name == "RGB peripheral" || name == "UsbHid" || name == "Per-Key Matrix" {
        name = d.vendor.clone();
    }
    if let Some(suffix) = match cat {
        Category::Mouse => Some("Mouse"),
        Category::Keyboard => Some("Keyboard"),
        Category::Headset => Some("Headset"),
        _ => None,
    } {
        if !name.to_lowercase().contains(&suffix.to_lowercase()) {
            name = format!("{name} {suffix}");
        }
    }
    (
        name,
        cat,
        cat != Category::Other || d.bus == DeviceBus::WindowsLampArray,
    )
}

impl Lighting {
    pub fn lights_on(&self) -> bool {
        self.active
    }
    pub fn channel(&self, key: &str) -> Result<&Channel, String> {
        self.channels
            .iter()
            .find(|ch| ch.channel_id == key)
            .ok_or_else(|| "Unknown channel".into())
    }
    /// Open handles to real hardware. Setting `HALO_IRO_FORCE_VIRTUAL_RIG`
    /// skips every bus I/O so IPC integration tests can run hermetically
    /// against the virtual test bench without physical RGB hardware.
    fn open_devices(
        claims: &mut Vec<String>,
        config: &HaloConfig,
        gpu_log: &mut Vec<String>,
        ram_log: &mut Vec<String>,
        plugins: &[crate::plugin_loader::DevicePluginManifest],
    ) -> Result<Vec<Box<dyn RgbDevice>>, String> {
        let mut devices: Vec<Box<dyn RgbDevice>> = Vec::new();
        if std::env::var_os("HALO_IRO_FORCE_VIRTUAL_RIG").is_some() {
            return Ok(devices);
        }
        let api = hidapi::HidApi::new().map_err(|e| e.to_string())?;
        let yielded = |vid: u16, pid: u16| {
            crate::filtered_reason(vid, pid).is_some()
                || config
                    .yielded_vid_pids
                    .iter()
                    .any(|pair| pair.eq_ignore_ascii_case(&format!("{vid:04x}:{pid:04x}")))
        };
        let mut claimed: Vec<String> = Vec::new();
        if !yielded(0x352d, 0x2383) {
            match DrunkDeerA75Driver::open(&api) {
                Ok(Some(d)) => {
                    devices.push(Box::new(d));
                    claimed.push("352d:2383".into());
                }
                Ok(None) => (),
                Err(e) => eprintln!("A75 discovery: {e}"),
            }
        }
        // Opening switches the active profile to its Custom effect (restored on drop).
        // Ace 68 Turbo and Mix 87-III are confirmed.
        for model in crate::mchose::MODELS {
            if (!model.fully_supported && !config.experimental_devices)
                || yielded(0x3837, model.pid)
            {
                continue;
            }
            match crate::mchose::MchoseKeyboard::open(&api, model) {
                Ok(Some(d)) => {
                    devices.push(Box::new(d));
                    claimed.push(format!("3837:{:04x}", model.pid));
                }
                Ok(None) => (),
                Err(e) => eprintln!("MCHOSE {} discovery: {e}", model.name),
            }
        }
        if config.experimental_devices && !yielded(0x0c45, 0x8009) {
            match crate::ak820::Ak820::open(&api) {
                Ok(Some(d)) => {
                    devices.push(Box::new(d));
                    claimed.push("0c45:8009".into());
                }
                Ok(None) => (),
                Err(e) => eprintln!("AK820 discovery: {e}"),
            }
        }
        if config.experimental_devices && !yielded(0x3554, 0xf58a) {
            match crate::vxe_mouse::VxeMouse::open(&api) {
                Ok(Some(d)) => {
                    devices.push(Box::new(d));
                    claimed.push("3554:f58a".into());
                }
                Ok(None) => (),
                Err(e) => eprintln!("VXE discovery: {e}"),
            }
        }
        if !yielded(0x048d, 0x5711) {
            match GigabyteIteDriver::open(&api) {
                Ok(Some(d)) => {
                    devices.push(Box::new(d));
                    claimed.push("048d:5711".into());
                }
                Ok(None) => (),
                Err(e) => eprintln!("X870 discovery: {e}"),
            }
        }
        // Plugin files only drive hardware while experimental devices are on.
        let plugins: &[crate::plugin_loader::DevicePluginManifest] = if config.experimental_devices
        {
            plugins
        } else {
            &[]
        };
        let peripherals = crate::peripherals::discover(
            &api,
            &|v, p| {
                yielded(v, p)
                    || claimed.contains(&format!("{v:04x}:{p:04x}"))
                    || (!config.experimental_devices && crate::registry::peripheral(v, p).is_none())
            },
            plugins,
        );
        for device in &peripherals {
            if let Some(vidpid) = hid_vid_pid(device.descriptor().id.as_str()) {
                claimed.push(vidpid);
            }
        }
        devices.extend(peripherals);
        if config.experimental_devices {
            crate::boards::discover(&api, &yielded, &mut claimed, &mut devices);
            crate::qmk_via::discover(&api, &yielded, &mut claimed, plugins, &mut devices);
            crate::hyperx_planar::discover(&api, &yielded, &mut claimed, plugins, &mut devices);
            crate::hubs::discover(&api, &yielded, &mut claimed, &mut devices);
            crate::ported::discover(&api, &yielded, &mut claimed, &mut devices);
        }
        crate::gpu::detect_hid_gpus(&api, &yielded, &mut claimed, &mut devices);
        devices.extend(crate::gpu::detect_configured(
            gpu_log,
            config.experimental_devices,
            plugins,
        ));
        devices.extend(crate::network::discover(config));
        if config.pawnio_opt_in || halo_bus_pawnio::probe_status(false).driver_installed {
            // At sign-in the PawnIO driver may still be loading; scanning now would miss RAM.
            let state = halo_bus_pawnio::wait_until_ready(halo_bus_pawnio::STARTUP_WAIT);
            if state != halo_bus_pawnio::DriverState::Running {
                ram_log.push(format!("PawnIO state before RAM discovery: {state:?}"));
            }
            match crate::ene_ram::discover_configured(true, ram_log, config.experimental_devices) {
                Ok(dimms) => devices.extend(dimms),
                Err(e) => ram_log.push(format!("RAM discovery: {e}")),
            }
        }
        // Windows LampArray must never double-drive hardware a dedicated HID
        // driver above already owns (DrunkDeer, Razer, Gigabyte ITE, ...).
        let skip: Vec<String> = config
            .yielded_vid_pids
            .iter()
            .cloned()
            .chain(["1b1c:1bf0".into()])
            .chain(claimed.iter().cloned())
            .chain(
                crate::FILTERED
                    .iter()
                    .map(|(v, p, _)| format!("{v:04x}:{p:04x}")),
            )
            .collect();
        if let Ok(arrays) = halo_bus_lamparray::discover(&skip) {
            claimed.extend(
                arrays
                    .iter()
                    .filter_map(|d| d.usb_pair())
                    .map(|(v, p)| format!("{v:04x}:{p:04x}")),
            );
            devices.extend(arrays);
        }
        *claims = claimed;
        Ok(devices)
    }

    pub fn discover(config: HaloConfig) -> Result<Self, String> {
        Self::discover_with(config, |_, _, _, _| vec![])
    }
    pub fn discover_with(
        config: HaloConfig,
        extend: impl FnOnce(
            &HaloConfig,
            &[String],
            &[String],
            &[Box<dyn RgbDevice>],
        ) -> Vec<Box<dyn RgbDevice>>,
    ) -> Result<Self, String> {
        let mut claims = vec![];
        let mut gpu_diagnostics = vec![];
        let mut ram_diagnostics = vec![];
        let (manifests, loaded_plugins, plugin_warnings) =
            crate::plugin_loader::load_user_plugins();
        let mut devices = Self::open_devices(
            &mut claims,
            &config,
            &mut gpu_diagnostics,
            &mut ram_diagnostics,
            &manifests,
        )?;
        let extra = extend(&config, &claims, &gpu_diagnostics, &devices);
        devices.extend(extra);
        let mut rig = Self::from_devices(config, devices)?;
        rig.native_claims = claims;
        rig.gpu_diagnostics = gpu_diagnostics;
        rig.ram_diagnostics = ram_diagnostics;
        rig.loaded_plugins = loaded_plugins;
        rig.plugin_warnings = plugin_warnings;
        Ok(rig)
    }

    fn from_devices(
        config: HaloConfig,
        mut devices: Vec<Box<dyn RgbDevice>>,
    ) -> Result<Self, String> {
        let mut templates = Vec::new();
        if devices.is_empty() {
            (devices, templates) = build_virtual_test_bench();
        }
        let mut defaults = Vec::new();
        for dev in &devices {
            let d = dev.descriptor();
            for info in &d.channels {
                let mut mapping = templates
                    .iter()
                    .find(|m| m.device_id == d.id && m.channel_index == info.index)
                    .cloned()
                    .unwrap_or_else(|| ChannelMapping {
                        sync_mode: None,
                        led_count_calibrated: false,
                        device_id: d.id.clone(),
                        channel_index: info.index,
                        nickname: None,
                        auto_nickname: String::new(),
                        category: Default::default(),
                        auto_classified: false,
                        hidden: false,
                        locked: false,
                        physical_positions: vec![],
                        template: if d.requires_pawnio {
                            DeviceTemplate::RamStick
                        } else if d.id.contains("drunkdeer") {
                            DeviceTemplate::Keyboard
                        } else {
                            DeviceTemplate::LedStrip
                        },
                        led_count: info.default_led_count,
                        mirrored_copies: 1,
                        position: Point2D {
                            x: 0.15 + (defaults.len() % 4) as f32 * 0.22,
                            y: 0.28 + (defaults.len() / 4) as f32 * 0.25,
                        },
                        scale: 1.0,
                        rotation_deg: 0.0,
                        enabled: true,
                    });
                let (name, category, known) = classify(d, info, dev.category());
                let reported_led_count = dev.reported_led_count(info);
                mapping.led_count =
                    halo_core_types::recommended_led_count(category, reported_led_count)
                        .min(info.max_led_count);
                mapping.auto_nickname = name;
                mapping.category = category;
                mapping.auto_classified = known;
                mapping.physical_positions = dev.physical_positions().to_vec();
                mapping.template = match category {
                    Category::Keyboard => DeviceTemplate::Keyboard,
                    Category::Mouse => DeviceTemplate::Mouse,
                    Category::Gpu => DeviceTemplate::Gpu,
                    Category::Ram => DeviceTemplate::RamStick,
                    _ => mapping.template,
                };
                defaults.push(Channel {
                    hardware_capable: dev.hardware_capable(),
                    is_webhid_peripheral: d.is_webhid_peripheral,
                    channel_id: HaloConfig::mapping_key(&d.id, info.index),
                    default_sync_mode: info.default_sync_mode,
                    mapping,
                    hardware_label: info.hardware_label.clone(),
                    bus: if d.id.starts_with("virtual::") {
                        "Virtual".into()
                    } else {
                        format!("{:?}", d.bus)
                    },
                    requires_pawnio: d.requires_pawnio,
                    needs_mapping: info.requires_user_mapping,
                    max_led_count: info.max_led_count,
                    resizable: info.resizable,
                    reported_led_count,
                });
            }
        }
        apply_smart_default_layout(&mut defaults);
        let lamp_names = devices
            .iter()
            .map(|d| d.descriptor())
            .filter(|d| matches!(d.bus, halo_core_types::DeviceBus::WindowsLampArray))
            .map(|d| (d.id.clone(), d.model.clone()))
            .collect();
        let mut rig = Self {
            bank: Arc::new(DeviceBank {
                handles: Mutex::new(devices),
                workers: Mutex::new(None),
                revision: Arc::new(AtomicU64::new(0)),
            }),
            lamp_names,
            unavailable: HashSet::new(),
            blackout: false,
            idle_scale: 1.0,
            defaults,
            channels: Vec::new(),
            config: HaloConfig::default(),
            identify: None,
            calibration_preview: None,
            active: false,
            last: HashMap::new(),
            intended_last: HashMap::new(),
            clear_hidden: HashSet::new(),
            failed: Default::default(),
            transient_streaks: HashMap::new(),
            error: None,
            screen: None,
            target_screen: None,
            elapsed: 0.,
            scene_time: 0.,
            audio: [0.; 8],
            static_ambient: StaticAmbient::default(),
            native_claims: vec![],
            hardware_last: Default::default(),
            gpu_diagnostics: vec![],
            ram_diagnostics: vec![],
            loaded_plugins: vec![],
            plugin_warnings: vec![],
            recent: std::collections::VecDeque::new(),
        };
        rig.apply(config);
        Ok(rig)
    }

    pub fn apply(&mut self, mut config: HaloConfig) {
        for ch in &self.channels {
            if !ch.mapping.hidden
                && config
                    .mappings
                    .get(&ch.channel_id)
                    .is_some_and(|m| m.hidden)
            {
                self.clear_hidden.insert(ch.channel_id.clone());
            }
        }
        self.channels = self.defaults.clone();
        for ch in &mut self.channels {
            if let Some(m) = config.mappings.get(&HaloConfig::mapping_key(
                &ch.mapping.device_id,
                ch.mapping.channel_index,
            )) {
                if m.device_id == ch.mapping.device_id
                    && m.channel_index == ch.mapping.channel_index
                {
                    let mut saved = m.clone();
                    if saved.auto_nickname.is_empty() {
                        saved.category = ch.mapping.category;
                        if saved.nickname.as_deref() == Some(&ch.hardware_label)
                            || matches!(
                                saved.nickname.as_deref(),
                                Some("UsbHid" | "Per-Key Matrix")
                            )
                        {
                            saved.nickname = None;
                        }
                    }
                    if !ch.resizable || !saved.led_count_calibrated {
                        saved.led_count = ch.auto_count(saved.category);
                        saved.led_count_calibrated = false;
                    } else {
                        saved.led_count = saved.led_count.clamp(1, ch.max_led_count);
                    }
                    saved.auto_nickname = std::mem::take(&mut ch.mapping.auto_nickname);
                    saved.auto_classified = ch.mapping.auto_classified;
                    saved.physical_positions = std::mem::take(&mut ch.mapping.physical_positions);
                    ch.mapping = saved;
                    ch.needs_mapping = false;
                }
            }
            let key = HaloConfig::mapping_key(&ch.mapping.device_id, ch.mapping.channel_index);
            ch.mapping.sync_mode = Some(
                config
                    .device_overrides
                    .get(&key)
                    .and_then(|o| o.sync_mode)
                    .or(ch.mapping.sync_mode)
                    .unwrap_or(ch.default_sync_mode),
            );
        }
        self.clear_hidden
            .retain(|key| config.mappings.get(key).is_some_and(|m| m.hidden));
        relocate_stale_network_lights(&self.defaults, &mut self.channels, &mut config);
        if self.config.color_calibrations != config.color_calibrations {
            self.last.clear();
        }
        self.config = config;
        // A paint edit must not force identical frames onto unrelated static keyboards.
        // The diff in render_plan determines which channels actually changed.
        self.bank.revision.fetch_add(1, Ordering::AcqRel);
    }
    pub fn reset_channel(&self, c: &mut HaloConfig, key: &str) -> Result<(), std::io::Error> {
        let d = self
            .defaults
            .iter()
            .find(|ch| ch.channel_id == key)
            .ok_or_else(|| std::io::Error::other("Unknown layout channel"))?;
        if let Some(m) = c.mappings.get_mut(key) {
            if m.locked {
                return Err(std::io::Error::other("Device is locked"));
            }
            m.position = d.mapping.position;
            m.rotation_deg = 0.;
            m.scale = d.mapping.scale;
        }
        Ok(())
    }
    pub fn reset_layout(&self, c: &mut HaloConfig) {
        for ch in &self.defaults {
            if let Some(m) = c.mappings.get_mut(&ch.channel_id) {
                if m.locked {
                    continue;
                }
                m.position = ch.mapping.position;
                m.scale = ch.mapping.scale;
                m.rotation_deg = 0.;
            }
        }
    }
    pub fn start(&mut self, id: String, index: usize) -> Result<(), String> {
        let ch = self
            .channels
            .iter()
            .find(|c| c.mapping.device_id == id && c.mapping.channel_index == index)
            .ok_or("Unknown channel")?;
        if ch.mapping.hidden || !ch.mapping.enabled {
            return Err("Restore this channel before identifying it".into());
        }
        if ch.requires_pawnio && !self.config.pawnio_opt_in {
            return Err("PawnIO is disabled".into());
        }
        self.identify = Some(IdentifySession {
            device_id: id,
            channel_index: index,
            calibrate_led_count: None,
        });
        self.invalidate_plan();
        Ok(())
    }
    pub fn unavailable_lamps(&self) -> Vec<String> {
        self.unavailable
            .iter()
            .filter_map(|id| self.lamp_names.get(id).cloned())
            .collect()
    }
    fn invalidate_plan(&mut self) {
        self.bank.revision.fetch_add(1, Ordering::AcqRel);
        self.last.clear();
        self.intended_last.clear();
    }
    pub fn set_calibration_preview(&mut self, color: Option<Color>) {
        self.calibration_preview = color;
        self.invalidate_plan();
    }
    pub fn calibration_preview(&self) -> Option<Color> {
        self.calibration_preview
    }
    /// Called outside the rig lock before opening replacement handles.
    pub fn retire(&mut self) {
        self.invalidate_plan();
        self.bank.stop_workers();
        self.bank
            .handles
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
    pub fn enable(&mut self) {
        self.active = true;
        self.blackout = false;
        self.failed.clear();
        self.transient_streaks.clear();
        self.error = None;
        self.invalidate_plan();
    }
    pub fn toggle(&mut self) -> Result<bool, String> {
        if !self.active {
            self.enable();
            return Ok(true);
        }
        self.active = false;
        self.blackout = true;
        self.identify = None;
        self.calibration_preview = None;
        self.failed.clear();
        self.invalidate_plan();
        Ok(false)
    }
    pub fn stop(&mut self) {
        if self.identify.take().is_some() {
            self.invalidate_plan();
        }
    }
    /// Windows sleep requested: render one clean blackout frame and stay idle
    /// until the daemon re-discovers hardware after resume.
    pub fn suspend(&mut self) {
        self.active = false;
        self.blackout = true;
        self.identify = None;
        self.calibration_preview = None;
        self.failed.clear();
        self.invalidate_plan();
    }
    /// Windows is ending the session. Standby power keeps controllers lit with their last
    /// frame, so write black to every channel before returning.
    pub fn power_off(&mut self) {
        self.suspend();
        let plan = self.render_plan(self.scene_time);
        let results = Self::write_plan(plan, &AtomicBool::new(false));
        self.apply_outcomes(results);
    }
    pub fn calibrate(&mut self, id: &str, index: usize, n: usize) -> Result<(), String> {
        let s = self.identify.as_mut().ok_or("No identify session")?;
        let ch = self
            .channels
            .iter()
            .find(|c| c.mapping.device_id == id && c.mapping.channel_index == index)
            .ok_or("Unknown channel")?;
        if s.device_id != id
            || s.channel_index != index
            || !ch.resizable
            || !(1..=ch.max_led_count).contains(&n)
        {
            return Err("Invalid calibration target or count".into());
        }
        s.calibrate_led_count = Some(n);
        Ok(())
    }
    /// Set the runtime idle-dimming scalar (0..=1). 1.0 = full brightness.
    pub fn set_idle_scale(&mut self, v: f32) {
        self.idle_scale = v.clamp(0.0, 1.0);
    }

    /// Update the `AmbientScreen` monitor grid from the capture worker.
    pub fn set_screen(&mut self, grid: Option<halo_effect_engine::ScreenGrid>) {
        self.static_ambient
            .update(grid.as_ref().and_then(ScreenGrid::average), Instant::now());
        self.target_screen = grid;
        if self.target_screen.is_none() {
            self.screen = None;
        }
    }

    pub fn room_sample(&self, pt: Option<halo_core_types::Point2D>) -> Color {
        let cfg = &self.config;
        let globals = halo_effect_engine::RenderGlobals {
            primary: cfg.primary_color,
            secondary: cfg.secondary_color,
            brightness: 1.,
            speed: 1.,
        };
        let sample = if pt.is_none()
            && matches!(
                cfg.active_effect,
                halo_core_types::EffectSpec::AmbientScreen { .. }
            ) {
            self.screen.as_ref().and_then(ScreenGrid::average)
        } else {
            None
        };
        sample
            .map(|color| {
                halo_effect_engine::tint_ambient_color(color, cfg.active_effect.palette_colors())
            })
            .unwrap_or_else(|| {
                halo_effect_engine::sample_live(
                    pt.unwrap_or_default(),
                    &cfg.active_effect,
                    self.scene_time as f32,
                    &globals,
                    self.screen.as_ref(),
                    &self.audio,
                )
            })
            .scale(cfg.brightness)
    }
    pub fn room_ambient(&self) -> Option<Color> {
        self.screen.as_ref().and_then(ScreenGrid::average)
    }
    pub fn room_level(&self) -> f32 {
        if self.blackout {
            0.
        } else {
            self.idle_scale
        }
    }
    pub fn preview_field(&self) -> Option<Vec<Color>> {
        if !matches!(
            self.config.active_effect,
            halo_core_types::EffectSpec::AmbientScreen { .. }
        ) {
            return None;
        }
        self.screen.as_ref().map(|grid| {
            (0..144)
                .map(|i| grid.sample((i % 16) as f32 / 15., (i / 16) as f32 / 8.))
                .collect()
        })
    }
    pub fn preview(&self) -> (f64, f32, HashMap<String, Vec<Color>>) {
        let mut frames = HashMap::new();
        for ch in &self.channels {
            let k = &ch.channel_id;
            let effect = self
                .config
                .device_overrides
                .get(k)
                .and_then(|v| v.effect_override.as_ref())
                .unwrap_or(&self.config.active_effect);
            if !ch.mapping.hidden
                && (self.identify.is_some()
                    || ch.mapping.sync_mode == Some(DeviceSyncMode::StaticOnly)
                    || matches!(effect, halo_core_types::EffectSpec::AmbientScreen { .. }))
            {
                if let Some(f) = self.intended_last.get(k).or_else(|| self.last.get(k)) {
                    frames.insert(k.clone(), f.clone());
                }
            }
        }
        (
            self.scene_time,
            if self.blackout { 0. } else { self.idle_scale },
            frames,
        )
    }

    pub fn tick(&mut self, t: f64) -> RenderPlan {
        // Integrate speed instead of multiplying the entire uptime on each edit.
        let delta = (t - self.elapsed).max(0.);
        self.scene_time += delta * f64::from(self.config.speed.clamp(0.1, 3.));
        let dt = delta.min(0.05) as f32;
        self.elapsed = t;
        if let Some(target) = &self.target_screen {
            match &mut self.screen {
                Some(old) if old.width == target.width && old.height == target.height => {
                    let alpha = 1. - (-dt / 0.18).exp();
                    for (c, next) in old.pixels.iter_mut().zip(&target.pixels) {
                        let step = c.lerp(*next, alpha);
                        *c = if step == *c { *next } else { step };
                    }
                }
                _ => self.screen = Some(target.clone()),
            }
        }
        self.render_plan(self.scene_time)
    }

    /// Preview the actual last submitted solid color, including idle and blackout.
    pub fn static_colors(&self) -> HashMap<String, Color> {
        self.channels
            .iter()
            .filter(|ch| ch.mapping.sync_mode == Some(DeviceSyncMode::StaticOnly))
            .filter_map(|ch| {
                let key = HaloConfig::mapping_key(&ch.mapping.device_id, ch.mapping.channel_index);
                let color = *self
                    .intended_last
                    .get(&key)
                    .or_else(|| self.last.get(&key))?
                    .first()?;
                Some((key, color))
            })
            .collect()
    }

    fn hardware_scene(&self, ch: &Channel) -> Option<halo_core_types::HardwareScene> {
        let m = &ch.mapping;
        if !ch.hardware_capable
            || !self.active
            || self.blackout
            || m.hidden
            || !m.enabled
            || self.identify.is_some()
            || self.calibration_preview.is_some()
        {
            return None;
        }
        let mode = *self.config.gpu_modes.get(&ch.channel_id)?;
        let brightness = self.idle_scale
            * self.config.brightness
            * self
                .config
                .device_overrides
                .get(&ch.channel_id)
                .and_then(|o| o.brightness_override)
                .unwrap_or(1.);
        (brightness > 0.).then_some(halo_core_types::HardwareScene {
            mode,
            primary: self.config.primary_color,
            secondary: self.config.secondary_color,
            brightness,
            speed: self.config.speed,
        })
    }

    fn onboard_scene(&self, ch: &Channel) -> Option<halo_core_types::Handoff> {
        use halo_core_types::{EffectSpec, Handoff};
        let m = &ch.mapping;
        if !self.config.keep_hardware_animating_on_quit
            || !self.active
            || self.blackout
            || m.hidden
            || !m.enabled
            || ch.is_webhid_peripheral
            || (m.sync_mode == Some(DeviceSyncMode::StaticOnly)
                && !m.device_id.starts_with("qmk-via-"))
            || self.failed.contains(&m.device_id)
            || (ch.requires_pawnio && !self.config.pawnio_opt_in)
        {
            return None;
        }
        let cfg = &self.config;
        let (effect, b) = halo_effect_engine::apply_device_override(
            &cfg.active_effect,
            cfg.brightness,
            cfg.device_overrides.get(&ch.channel_id),
        );
        let (primary, secondary, gain, rate) = match &effect {
            EffectSpec::BreathingHalo {
                primary,
                secondary,
                brightness,
                speed,
                ..
            } => (*primary, *secondary, *brightness, *speed),
            EffectSpec::SpectrumWave {
                brightness, speed, ..
            }
            | EffectSpec::HaloIro {
                brightness, speed, ..
            }
            | EffectSpec::HaloIroV2 {
                brightness, speed, ..
            }
            | EffectSpec::PastelDiffusion {
                brightness, speed, ..
            } => (cfg.primary_color, cfg.secondary_color, *brightness, *speed),
            EffectSpec::RainbowCycle { speed, .. } => {
                (cfg.primary_color, cfg.secondary_color, 1., *speed)
            }
            _ => return None,
        };
        let cal = self.config.color_calibrations.get(&ch.channel_id);
        let apply_cal = |c: Color| cal.map_or(c, |k| k.apply(c));
        let brightness = (b * self.idle_scale * gain).clamp(0., 1.);
        (brightness > 0.).then_some(Handoff {
            effect,
            primary: apply_cal(primary),
            secondary: apply_cal(secondary),
            brightness,
            speed: (cfg.speed * rate).clamp(0.1, 3.),
        })
    }

    /// Called after joining the render thread, with exclusive ownership of the retired rig.
    pub fn finish_quit(&mut self) {
        use halo_core_types::EffectSpec;
        self.bank.stop_workers();
        let was_identifying = self.identify.take().is_some();
        let pending = self.render_plan(self.scene_time);
        let mut animations = Vec::new();
        let mut devices = self.bank.handles.lock().unwrap_or_else(|e| e.into_inner());
        for ch in &self.channels {
            let m = &ch.mapping;
            if self.failed.contains(&m.device_id)
                || (ch.requires_pawnio && !self.config.pawnio_opt_in)
            {
                continue;
            }
            let Some(d) = devices
                .iter_mut()
                .find(|d| d.descriptor().id == m.device_id)
            else {
                continue;
            };
            if d.unavailable() {
                continue;
            }
            if self.hardware_scene(ch).is_some() {
                if !self.config.keep_hardware_animating_on_quit {
                    let _ = d.write_channel(
                        m.channel_index,
                        &[self.config.primary_color.scale(self.config.brightness)],
                    );
                }
                continue;
            }
            let custom = self.config.device_overrides.get(&ch.channel_id);
            let spec = custom
                .and_then(|o| o.effect_override.as_ref())
                .unwrap_or(&self.config.active_effect);
            // Finish a pending still edit or blackout, and never leave an identify pulse behind.
            let still = matches!(
                spec,
                EffectSpec::CustomLeds {
                    animation: halo_core_types::CustomAnimationMode::Static,
                    ..
                } | EffectSpec::SolidColor
                    | EffectSpec::StaticColor { .. }
            ) || custom.is_some_and(|o| o.color_override.is_some())
                || m.sync_mode == Some(DeviceSyncMode::StaticOnly);
            let result = if let Some(scene) = self.onboard_scene(ch) {
                animations.push((m.device_id.as_str(), m.channel_index, scene));
                continue;
            } else if was_identifying || still || m.hidden || self.blackout || self.idle_scale == 0.
            {
                if let Some(frame) = pending
                    .writes
                    .iter()
                    .find(|w| w.key == ch.channel_id)
                    .and_then(|w| w.frame.as_ref())
                {
                    d.write_channel(m.channel_index, frame)
                } else {
                    Ok(())
                }
            } else {
                Ok(())
            };
            if let Err(err) = result {
                eprintln!("Quit handoff failed for {}: {err}", ch.channel_id)
            }
        }
        // Finish ALL direct frames first. A direct write on one header can reselect
        // direct mode for every header on the same board.
        for (id, index, scene) in animations {
            if let Some(d) = devices.iter_mut().find(|d| d.descriptor().id == id) {
                if let Err(err) = d.handoff_channel(index, &scene) {
                    eprintln!("Quit handoff failed for {id} channel {index}: {err}")
                }
            }
        }
    }

    pub fn render_plan(&self, t: f64) -> RenderPlan {
        let mut writes = Vec::new();
        for ch in &self.channels {
            let m = &ch.mapping;
            if (m.hidden && !self.clear_hidden.contains(&ch.channel_id))
                || (ch.requires_pawnio && !self.config.pawnio_opt_in)
                || self.failed.contains(&m.device_id)
            {
                continue;
            }
            let key = HaloConfig::mapping_key(&m.device_id, m.channel_index);
            let identifying_this = self
                .identify
                .as_ref()
                .is_some_and(|s| s.device_id == m.device_id && s.channel_index == m.channel_index);
            let hardware = self.hardware_scene(ch);
            if hardware.is_some()
                && hardware.as_ref() == self.hardware_last.get(&key)
                && self.last.contains_key(&key)
            {
                continue;
            }
            let (frame, intended) = if let Some(s) = hardware {
                let c = vec![s.primary.scale(s.brightness)];
                (Some(c.clone()), Some(c))
            } else if m.hidden {
                let off = vec![Color::BLACK; m.led_count];
                (Some(off.clone()), Some(off))
            } else if self.active || self.identify.is_some() {
                let intended_colors = if self.identify.is_none() {
                    if let Some(ref_color) = self.calibration_preview {
                        vec![ref_color.scale(self.idle_scale); m.led_count]
                    } else {
                        let (effect, brightness) = halo_effect_engine::apply_device_override(
                            &self.config.active_effect,
                            self.config.brightness.clamp(0.0, 1.0),
                            self.config.device_overrides.get(&key),
                        );
                        let globals = halo_effect_engine::RenderGlobals {
                            brightness: (brightness * self.idle_scale).clamp(0.0, 1.0),
                            speed: 1.0,
                            primary: self.config.primary_color,
                            secondary: self.config.secondary_color,
                        };
                        let screen = if m.sync_mode == Some(DeviceSyncMode::StaticOnly) {
                            self.static_ambient.published.as_ref().map(|(_, grid)| grid)
                        } else {
                            self.screen.as_ref()
                        };
                        CanvasRenderer::new().render_live(
                            m,
                            &effect,
                            self.identify.as_ref(),
                            t,
                            &globals,
                            screen,
                            &self.audio,
                        )
                    }
                } else {
                    let (effect, brightness) = halo_effect_engine::apply_device_override(
                        &self.config.active_effect,
                        self.config.brightness.clamp(0.0, 1.0),
                        self.config.device_overrides.get(&key),
                    );
                    let globals = halo_effect_engine::RenderGlobals {
                        brightness: (brightness * self.idle_scale).clamp(0.0, 1.0),
                        speed: 1.0,
                        primary: self.config.primary_color,
                        secondary: self.config.secondary_color,
                    };
                    CanvasRenderer::new().render_live(
                        m,
                        &effect,
                        self.identify.as_ref(),
                        t,
                        &globals,
                        self.screen.as_ref(),
                        &self.audio,
                    )
                };
                let mut colors = intended_colors.clone();
                if !identifying_this {
                    if let Some(cal) = self.config.color_calibrations.get(&key) {
                        cal.apply_slice(&mut colors);
                    }
                }
                let changed =
                    self.hardware_last.contains_key(&key) || self.last.get(&key) != Some(&colors);
                if changed {
                    (Some(colors), Some(intended_colors))
                } else {
                    (None, None)
                }
            } else if self.blackout && !self.last.contains_key(&key) {
                let off = vec![Color::BLACK; m.led_count];
                (Some(off.clone()), Some(off))
            } else {
                (None, None)
            };
            if frame.is_some() || self.lamp_names.contains_key(&m.device_id) {
                writes.push(PlannedWrite {
                    hardware,
                    static_only: m.sync_mode == Some(DeviceSyncMode::StaticOnly),
                    key,
                    device_id: m.device_id.clone(),
                    channel: m.channel_index,
                    frame,
                    intended,
                });
            }
        }
        RenderPlan {
            bank: Arc::clone(&self.bank),
            revision: self.bank.revision.load(Ordering::Acquire),
            writes,
            blackout: self.blackout && self.identify.is_none(),
        }
    }

    /// Dispatch frame writes onto per-device non-blocking workers with latest-frame
    /// coalescing so slow SMBus/I2C transfers never stall fast USB HID animation.
    pub fn dispatch_plan(plan: RenderPlan, stopping: &AtomicBool) -> RenderResults {
        let RenderPlan {
            bank,
            revision,
            writes,
            blackout,
        } = plan;
        let mut outcomes = Vec::with_capacity(writes.len());
        if !stopping.load(Ordering::Acquire) {
            let mut guard = bank.workers.lock().unwrap_or_else(|e| e.into_inner());
            let workers = guard.get_or_insert_with(|| {
                let mut handles = bank.handles.lock().unwrap_or_else(|e| e.into_inner());
                handles
                    .drain(..)
                    .map(|dev| DeviceWorkerHandle::spawn(dev, Arc::clone(&bank.revision)))
                    .collect()
            });
            for worker in workers.iter() {
                outcomes.extend(worker.drain_outcomes());
            }
            if bank.revision.load(Ordering::Acquire) == revision {
                for w in writes {
                    if let Some(worker) = workers.iter().find(|wk| wk.device_id == w.device_id) {
                        if w.frame.is_none() {
                            let status = if worker.unavailable.load(Ordering::Acquire) {
                                WriteOutcome::Unavailable
                            } else {
                                WriteOutcome::Available
                            };
                            outcomes.push((revision, w, status));
                        } else {
                            worker.enqueue(revision, blackout, w);
                        }
                    } else {
                        outcomes.push((revision, w, WriteOutcome::Missing));
                    }
                }
            }
        }
        RenderResults {
            bank,
            revision,
            outcomes,
        }
    }

    /// Synchronous blocking execution preserved for deterministic tests and one-shot calls.
    pub fn write_plan(plan: RenderPlan, stopping: &AtomicBool) -> RenderResults {
        let RenderPlan {
            bank,
            revision,
            writes,
            blackout,
        } = plan;
        bank.stop_workers();
        let mut outcomes = Vec::with_capacity(writes.len());
        if !writes.is_empty() {
            let mut devices = bank.handles.lock().unwrap_or_else(|e| e.into_inner());
            let mut failed = HashSet::new();
            for w in writes {
                if stopping.load(Ordering::Acquire)
                    || bank.revision.load(Ordering::Acquire) != revision
                {
                    break;
                }
                if failed.contains(&w.device_id) {
                    continue;
                }
                let outcome = match devices
                    .iter_mut()
                    .find(|d| d.descriptor().id == w.device_id)
                {
                    None => WriteOutcome::Missing,
                    Some(d) if d.unavailable() => WriteOutcome::Unavailable,
                    Some(d) => match &w.frame {
                        None => WriteOutcome::Available,
                        Some(f) => {
                            let result = if let Some(s) = w.hardware {
                                d.play_hardware(s)
                            } else if blackout {
                                d.write_channel(w.channel, f).map(|()| true)
                            } else if w.static_only {
                                d.try_write_static(w.channel, f)
                            } else {
                                d.try_write_channel(w.channel, f)
                            };
                            match result {
                                Ok(true) => WriteOutcome::Sent,
                                Ok(false) => WriteOutcome::Pended,
                                Err(halo_core_types::DeviceError::TransientIo(e)) => {
                                    WriteOutcome::TransientFailed(e)
                                }
                                Err(e) => {
                                    failed.insert(w.device_id.clone());
                                    WriteOutcome::Failed(e.to_string())
                                }
                            }
                        }
                    },
                };
                outcomes.push((revision, w, outcome));
            }
        }
        RenderResults {
            bank,
            revision,
            outcomes,
        }
    }

    pub fn apply_outcomes(&mut self, results: RenderResults) {
        if !Arc::ptr_eq(&self.bank, &results.bank) {
            return;
        }
        let current_rev = self.bank.revision.load(Ordering::Acquire);
        if current_rev != results.revision && results.outcomes.is_empty() {
            return;
        }
        for (outcome_rev, w, outcome) in results.outcomes {
            if outcome_rev != current_rev {
                // An older transfer may have reached the wire during an edit.
                self.last.remove(&w.key);
                self.intended_last.remove(&w.key);
                continue;
            }
            let label = match &outcome {
                WriteOutcome::Sent => "sent".to_string(),
                WriteOutcome::Pended => "pended".to_string(),
                WriteOutcome::TransientFailed(e) => format!("transient failure: {e}"),
                WriteOutcome::Available => "available".to_string(),
                WriteOutcome::Unavailable => "unavailable".to_string(),
                WriteOutcome::Missing => "missing".to_string(),
                WriteOutcome::Failed(e) => format!("failed: {e}"),
            };
            self.recent.push_back(WriteRecord {
                device_id: w.device_id.clone(),
                channel: w.channel,
                outcome: label,
            });
            if self.recent.len() > 64 {
                self.recent.pop_front();
            }
            if matches!(outcome, WriteOutcome::Unavailable) {
                self.unavailable.insert(w.device_id);
                self.last.remove(&w.key);
                continue;
            }
            self.unavailable.remove(&w.device_id);
            match outcome {
                WriteOutcome::Sent => {
                    if let Some(s) = w.hardware {
                        self.hardware_last.insert(w.key.clone(), s);
                    } else {
                        self.hardware_last.remove(&w.key);
                    }
                    self.clear_hidden.remove(&w.key);
                    self.transient_streaks.remove(&w.device_id);
                    if self.failed.is_empty()
                        && self
                            .error
                            .as_deref()
                            .is_some_and(|msg| msg.starts_with(&w.device_id))
                    {
                        self.error = None;
                    }
                    if let Some(colors) = w.frame {
                        self.last.insert(w.key.clone(), colors);
                    }
                    if let Some(intended) = w.intended {
                        self.intended_last.insert(w.key, intended);
                    }
                }
                WriteOutcome::Pended | WriteOutcome::Missing => {
                    self.last.remove(&w.key);
                    self.intended_last.remove(&w.key);
                }
                WriteOutcome::TransientFailed(e) => {
                    self.last.remove(&w.key);
                    self.intended_last.remove(&w.key);
                    let streak = self
                        .transient_streaks
                        .entry(w.device_id.clone())
                        .or_insert(0);
                    *streak = streak.saturating_add(1);
                    if *streak >= 2 {
                        self.error = Some(format!("{}: {e}", w.device_id));
                    }
                }
                WriteOutcome::Failed(e) => {
                    self.error = Some(format!("{}: {e}", w.device_id));
                    self.failed.insert(w.device_id);
                }
                WriteOutcome::Available | WriteOutcome::Unavailable => {}
            }
        }
    }

    /// Recent sanitized write outcomes (newest last) for diagnostics export.
    pub fn recent_writes(&self) -> Vec<WriteRecord> {
        self.recent.iter().cloned().collect()
    }
}

fn smart_default_scale(cat: halo_core_types::DeviceCategory) -> f32 {
    use halo_core_types::DeviceCategory as Cat;
    match cat {
        Cat::CaseFans | Cat::AioCooler => 1.35,
        Cat::Ram => 1.75,
        Cat::Gpu => 1.85,
        Cat::Motherboard => 1.25,
        Cat::LedStrip => 1.5,
        Cat::Keyboard => 1.75,
        Cat::Mouse => 1.35,
        Cat::Headset => 1.3,
        Cat::DeskMat => 2.0,
        Cat::Other => 1.2,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NetworkLightKind {
    Bulb,
    Panel,
    Bar,
    Strip,
}

fn is_network_channel(ch: &Channel) -> bool {
    ch.mapping.device_id.starts_with("net-") || ch.bus == "NetworkWled"
}

fn network_light_kind(ch: &Channel) -> Option<NetworkLightKind> {
    if !is_network_channel(ch) {
        return None;
    }
    let text = format!(
        "{} {} {} {}",
        ch.mapping.device_id,
        ch.hardware_label,
        ch.mapping.auto_nickname,
        ch.mapping.nickname.as_deref().unwrap_or("")
    )
    .to_ascii_lowercase();
    Some(if text.contains("nanoleaf") {
        NetworkLightKind::Panel
    } else if text.contains("elgato") {
        NetworkLightKind::Bar
    } else if ch.mapping.led_count <= 1
        || text.contains("yeelight")
        || text.contains("wiz")
        || text.contains("govee")
        || text.contains("lifx")
        || text.contains("hue")
        || text.contains("kasa")
        || text.contains("bulb")
    {
        NetworkLightKind::Bulb
    } else {
        NetworkLightKind::Strip
    })
}

fn network_light_scale(kind: NetworkLightKind) -> f32 {
    match kind {
        NetworkLightKind::Bulb => 1.0,
        NetworkLightKind::Panel => 1.15,
        NetworkLightKind::Bar => 1.2,
        NetworkLightKind::Strip => 1.35,
    }
}

fn network_light_position(kind: NetworkLightKind, n: usize, hidden: bool) -> Point2D {
    if hidden {
        return Point2D { x: 0.50, y: 0.50 };
    }
    let n = n as f32;
    match kind {
        NetworkLightKind::Bulb => Point2D {
            x: (0.18 + n * 0.16).min(0.82),
            y: if n < 5.0 { 0.70 } else { 0.58 },
        },
        NetworkLightKind::Panel => Point2D {
            x: (0.22 + n * 0.18).min(0.82),
            y: 0.50,
        },
        NetworkLightKind::Bar => Point2D {
            x: (0.20 + n * 0.20).min(0.82),
            y: 0.60,
        },
        NetworkLightKind::Strip => Point2D {
            x: (0.22 + n * 0.22).min(0.82),
            y: 0.78,
        },
    }
}

/// A bulb saved by the old strip layout still sits on the ARGB row at strip
/// scale. Move that leftover default onto the light's own spot. A position the
/// user already changed stays put.
fn relocate_stale_network_lights(
    defaults: &[Channel],
    channels: &mut [Channel],
    config: &mut HaloConfig,
) {
    for ch in channels.iter_mut() {
        let Some(kind) = network_light_kind(ch) else {
            continue;
        };
        if kind == NetworkLightKind::Strip {
            continue;
        }
        let on_old_strip_row =
            (ch.mapping.position.y - 0.87).abs() < 0.02 && (ch.mapping.scale - 1.5).abs() < 0.05;
        if !on_old_strip_row {
            continue;
        }
        let Some(default) = defaults
            .iter()
            .find(|item| item.channel_id == ch.channel_id)
        else {
            continue;
        };
        ch.mapping.position = default.mapping.position;
        ch.mapping.scale = default.mapping.scale;
        if let Some(saved) = config.mappings.get_mut(&ch.channel_id) {
            saved.position = ch.mapping.position;
            saved.scale = ch.mapping.scale;
        }
    }
}

fn is_peripheral_category(cat: halo_core_types::DeviceCategory) -> bool {
    use halo_core_types::DeviceCategory as Cat;
    matches!(
        cat,
        Cat::Keyboard | Cat::Mouse | Cat::Headset | Cat::DeskMat
    )
}

/// Arrange Casing and Peripheral channels into realistic visual proportions so
/// gradients sweep across multi-LED GPUs, RAM, fans, and keyboards out of the box.
fn apply_smart_default_layout(defaults: &mut [Channel]) {
    use halo_core_types::DeviceCategory as Cat;
    let mut casing_indices = Vec::new();
    let mut peripheral_indices = Vec::new();
    for (idx, ch) in defaults.iter_mut().enumerate() {
        ch.mapping.scale = if let Some(kind) = network_light_kind(ch) {
            network_light_scale(kind)
        } else {
            smart_default_scale(ch.mapping.category)
        };
        if is_peripheral_category(ch.mapping.category) {
            peripheral_indices.push(idx);
        } else {
            casing_indices.push(idx);
        }
    }

    // Group counters inside Casing so multiple units of the same kind fan out cleanly.
    let mut fans_seen = 0usize;
    let mut ram_seen = 0usize;
    let mut gpu_seen = 0usize;
    let mut mobo_seen = 0usize;
    let mut strip_seen = 0usize;
    let mut bulb_seen = 0usize;
    let mut panel_seen = 0usize;
    let mut bar_seen = 0usize;
    let mut light_strip_seen = 0usize;
    for &idx in &casing_indices {
        let ch = &mut defaults[idx];
        if let Some(kind) = network_light_kind(ch) {
            let n = match kind {
                NetworkLightKind::Bulb => {
                    let n = bulb_seen;
                    bulb_seen += 1;
                    n
                }
                NetworkLightKind::Panel => {
                    let n = panel_seen;
                    panel_seen += 1;
                    n
                }
                NetworkLightKind::Bar => {
                    let n = bar_seen;
                    bar_seen += 1;
                    n
                }
                NetworkLightKind::Strip => {
                    let n = light_strip_seen;
                    light_strip_seen += 1;
                    n
                }
            };
            ch.mapping.position = network_light_position(kind, n, ch.mapping.hidden);
            continue;
        }
        ch.mapping.position = match ch.mapping.category {
            Cat::CaseFans | Cat::AioCooler => {
                let n = fans_seen;
                fans_seen += 1;
                Point2D {
                    x: (0.24 + (n as f32) * 0.22).min(0.84),
                    y: 0.28,
                }
            }
            Cat::Ram => {
                let n = ram_seen;
                ram_seen += 1;
                Point2D {
                    x: (0.56 + (n as f32) * 0.065).min(0.84),
                    y: 0.30,
                }
            }
            Cat::Motherboard => {
                let n = mobo_seen;
                mobo_seen += 1;
                Point2D {
                    x: (0.78 - (n as f32) * 0.12).max(0.20),
                    y: 0.30,
                }
            }
            Cat::Gpu => {
                let n = gpu_seen;
                gpu_seen += 1;
                Point2D {
                    x: 0.50,
                    y: (0.70 + (n as f32) * 0.14).min(0.88),
                }
            }
            Cat::LedStrip | Cat::Other => {
                let n = strip_seen;
                strip_seen += 1;
                Point2D {
                    x: if ch.mapping.hidden {
                        0.50
                    } else {
                        (0.25 + (n as f32) * 0.26).min(0.84)
                    },
                    y: 0.87,
                }
            }
            _ => Point2D { x: 0.50, y: 0.50 },
        };
    }

    let mut kb_seen = 0usize;
    let mut mouse_seen = 0usize;
    let mut headset_seen = 0usize;
    let mut mat_seen = 0usize;
    for &idx in &peripheral_indices {
        let ch = &mut defaults[idx];
        ch.mapping.position = match ch.mapping.category {
            Cat::Keyboard => {
                let n = kb_seen;
                kb_seen += 1;
                Point2D {
                    x: 0.41,
                    y: (0.56 + (n as f32) * 0.22).min(0.85),
                }
            }
            Cat::Mouse => {
                let n = mouse_seen;
                mouse_seen += 1;
                Point2D {
                    x: 0.79,
                    y: (0.58 + (n as f32) * 0.20).min(0.85),
                }
            }
            Cat::Headset => {
                let n = headset_seen;
                headset_seen += 1;
                Point2D {
                    x: (0.18 + (n as f32) * 0.20).min(0.82),
                    y: 0.24,
                }
            }
            Cat::DeskMat => {
                let n = mat_seen;
                mat_seen += 1;
                Point2D {
                    x: 0.50,
                    y: (0.58 + (n as f32) * 0.18).min(0.86),
                }
            }
            _ => Point2D { x: 0.50, y: 0.50 },
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn quit_resolves_overrides_and_honors_opt_out_static_and_blackout() {
        use halo_core_types::{DeviceOverride, EffectSpec};
        let mut cfg = HaloConfig {
            active_effect: EffectSpec::RainbowCycle {
                speed: 1.,
                palette: None,
            },
            brightness: 0.8,
            ..Default::default()
        };
        let mut rig = Lighting::from_devices(cfg.clone(), vec![]).unwrap();
        rig.enable();
        let key = "virtual::gigabyte-x870-ite::0";
        let scene = |r: &Lighting| r.onboard_scene(r.channel(key).unwrap());
        assert!(scene(&rig).is_some());
        assert!(rig
            .onboard_scene(rig.channel("virtual::drunkdeer-a75::0").unwrap())
            .is_none());
        cfg.device_overrides.insert(
            key.into(),
            DeviceOverride {
                brightness_override: Some(0.5),
                ..Default::default()
            },
        );
        rig.apply(cfg.clone());
        assert_eq!(scene(&rig).unwrap().brightness, 0.4);
        cfg.device_overrides.get_mut(key).unwrap().effect_override = Some(EffectSpec::CustomLeds {
            per_led_colors: vec![Color::WHITE],
            animation: Default::default(),
            motion: Default::default(),
            speed: 1.0,
            sensitivity: 1.0,
        });
        rig.apply(cfg.clone());
        assert!(scene(&rig).is_none());
        cfg.device_overrides.clear();
        cfg.keep_hardware_animating_on_quit = false;
        rig.apply(cfg.clone());
        assert!(scene(&rig).is_none());
        cfg.keep_hardware_animating_on_quit = true;
        rig.apply(cfg);
        rig.suspend();
        assert!(scene(&rig).is_none());
    }

    #[test]
    fn power_off_writes_black_to_every_channel() {
        use halo_core_types::EffectSpec;
        let mut rig = Lighting::from_devices(
            HaloConfig {
                active_effect: EffectSpec::RainbowCycle {
                    speed: 1.,
                    palette: None,
                },
                keep_hardware_animating_on_quit: true,
                ..Default::default()
            },
            vec![],
        )
        .unwrap();
        rig.enable();
        rig.apply_outcomes(Lighting::write_plan(
            rig.render_plan(0.),
            &AtomicBool::new(false),
        ));
        rig.power_off();
        assert!(!rig.lights_on());
        let visible = rig
            .channels
            .iter()
            .filter(|c| !c.mapping.hidden && !c.requires_pawnio)
            .count();
        assert!(visible > 0);
        assert_eq!(rig.last.len(), visible);
        assert!(rig
            .last
            .values()
            .all(|frame| frame.iter().all(|c| *c == Color::BLACK)));
    }

    #[test]
    fn worker_refreshes_a_still_color_only_after_a_write() {
        use halo_core_types::DeviceError;
        struct Quiet(DeviceDescriptor, std::sync::mpsc::Sender<&'static str>);
        impl RgbDevice for Quiet {
            fn descriptor(&self) -> &DeviceDescriptor {
                &self.0
            }
            fn write_channel(&mut self, _: usize, _: &[Color]) -> Result<(), DeviceError> {
                let _ = self.1.send("write");
                Ok(())
            }
            fn refresh_interval(&self) -> Option<Duration> {
                Some(Duration::from_millis(20))
            }
            fn refresh(&mut self) -> Result<(), DeviceError> {
                let _ = self.1.send("refresh");
                Ok(())
            }
        }
        let descriptor = build_virtual_test_bench().0[0].descriptor().clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = DeviceWorkerHandle::spawn(
            Box::new(Quiet(descriptor.clone(), tx)),
            Arc::new(AtomicU64::new(0)),
        );
        assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
        worker.enqueue(
            0,
            false,
            PlannedWrite {
                hardware: None,
                static_only: false,
                key: "k".into(),
                device_id: descriptor.id,
                channel: 0,
                frame: Some(vec![Color::WHITE]),
                intended: None,
            },
        );
        let wait = Duration::from_secs(5);
        assert_eq!(rx.recv_timeout(wait), Ok("write"));
        assert_eq!(rx.recv_timeout(wait), Ok("refresh"));
        assert_eq!(rx.recv_timeout(wait), Ok("refresh"));
    }

    #[test]
    fn brush_changes_do_not_resend_unrelated_static_frames() {
        use halo_core_types::{DeviceOverride, EffectSpec};
        let mut rig = Lighting::from_devices(
            HaloConfig {
                active_effect: EffectSpec::SolidColor,
                ..Default::default()
            },
            vec![],
        )
        .unwrap();
        rig.enable();
        rig.apply_outcomes(Lighting::write_plan(
            rig.render_plan(0.),
            &AtomicBool::new(false),
        ));
        let mut cfg = rig.config.clone();
        let key = "virtual::gigabyte-x870-ite::0";
        cfg.device_overrides.insert(
            key.into(),
            DeviceOverride {
                effect_override: Some(EffectSpec::CustomLeds {
                    per_led_colors: vec![Color::BLACK; 12],
                    animation: Default::default(),
                    motion: Default::default(),
                    speed: 1.0,
                    sensitivity: 1.0,
                }),
                ..Default::default()
            },
        );
        rig.apply(cfg);
        let plan = rig.render_plan(1.);
        assert_eq!(plan.writes.len(), 1);
        assert_eq!(plan.writes[0].key, key);
    }

    #[test]
    fn speed_edit_preserves_phase() {
        let mut rig = Lighting::from_devices(
            HaloConfig {
                speed: 1.,
                ..Default::default()
            },
            vec![],
        )
        .unwrap();
        rig.tick(1000.);
        rig.apply(HaloConfig {
            speed: 2.,
            ..Default::default()
        });
        rig.tick(1000.01);
        assert!((rig.preview().0 - 1000.02).abs() < 0.000001);
    }

    #[test]
    fn auto_counts_respect_calibration_and_device_reset_is_local() {
        let mut rig = Lighting::from_devices(HaloConfig::default(), vec![]).unwrap();
        let key = "virtual::gigabyte-x870-ite::0";
        let default = rig.channel(key).unwrap().mapping.clone();
        let mut cfg = rig.config.clone();
        let mut m = default.clone();
        m.category = Category::LedStrip;
        m.nickname = Some("Desk".into());
        m.position.x = 0.01;
        cfg.mappings.insert(key.into(), m.clone());
        rig.apply(cfg.clone());
        assert_eq!(rig.channel(key).unwrap().mapping.led_count, 30);
        m.led_count = 19;
        m.led_count_calibrated = true;
        m.category = Category::CaseFans;
        cfg.mappings.insert(key.into(), m);
        cfg.device_overrides.insert(
            key.into(),
            halo_core_types::DeviceOverride {
                sync_mode: Some(DeviceSyncMode::StaticOnly),
                ..Default::default()
            },
        );
        cfg.device_overrides
            .insert("other".into(), Default::default());
        rig.apply(cfg.clone());
        assert_eq!(rig.channel(key).unwrap().mapping.led_count, 19);
        cfg.reset_device_defaults(key);
        assert!(cfg.device_overrides.contains_key("other"));
        rig.apply(cfg);
        assert_eq!(rig.channel(key).unwrap().mapping, default);
    }

    #[test]
    fn auto_names_passive_classification_and_universal_static_override() {
        let mut rig = Lighting::from_devices(HaloConfig::default(), vec![]).unwrap();
        let k = rig.channel("virtual::drunkdeer-a75::0").unwrap();
        assert!(k.is_webhid_peripheral && k.mapping.auto_classified);
        assert_eq!(k.mapping.auto_nickname, "DrunkDeer A75 Keyboard");
        let key = "virtual::gigabyte-x870-ite::0";
        let fans = rig.channel(key).unwrap();
        assert!(!fans.mapping.auto_classified);
        assert_eq!(fans.mapping.auto_nickname, "Gigabyte ARGB Header 1");
        let mut cfg = rig.config.clone();
        cfg.device_overrides.insert(
            key.into(),
            halo_core_types::DeviceOverride {
                sync_mode: Some(DeviceSyncMode::StaticOnly),
                ..Default::default()
            },
        );
        rig.apply(cfg.clone());
        rig.enable();
        let colors = rig
            .render_plan(1.)
            .writes
            .into_iter()
            .find(|w| w.key == key)
            .unwrap()
            .frame
            .unwrap();
        assert!(colors.iter().all(|c| *c == cfg.primary_color));
        let mut m = rig.channel(key).unwrap().mapping.clone();
        m.hidden = true;
        cfg.mappings.insert(key.into(), m);
        rig.apply(cfg);
        assert!(rig.start("virtual::gigabyte-x870-ite".into(), 0).is_err());
        let clear = rig.render_plan(2.);
        assert!(clear
            .writes
            .iter()
            .find(|w| w.key == key)
            .unwrap()
            .frame
            .as_ref()
            .unwrap()
            .iter()
            .all(|c| *c == Color::BLACK));
        rig.apply_outcomes(Lighting::write_plan(clear, &AtomicBool::new(false)));
        assert!(!rig.render_plan(3.).writes.iter().any(|w| w.key == key));
    }

    #[test]
    fn static_keyboard_only_writes_on_change_and_blacks_out() {
        let mut rig = Lighting::from_devices(HaloConfig::default(), vec![]).unwrap();
        rig.enable();
        let id = "virtual::drunkdeer-a75";
        let key = HaloConfig::mapping_key(id, 0);
        let stop = AtomicBool::new(false);
        let commit = |rig: &mut Lighting, t| {
            let plan = rig.render_plan(t);
            let frame = plan
                .writes
                .iter()
                .find(|w| w.device_id == id)
                .and_then(|w| w.frame.clone());
            rig.apply_outcomes(Lighting::write_plan(plan, &stop));
            frame
        };
        let color = rig.config.primary_color.scale(rig.config.brightness);
        assert_eq!(commit(&mut rig, 0.), Some(vec![color; 82]));
        assert_eq!(rig.static_colors()[&key], color);
        for tick in 1..=60 {
            assert_eq!(commit(&mut rig, tick as f64 / 60.), None);
        }
        rig.set_idle_scale(0.);
        assert_eq!(commit(&mut rig, 2.), Some(vec![Color::BLACK; 82]));
        assert_eq!(commit(&mut rig, 3.), None);
        rig.set_idle_scale(1.);
        assert_eq!(commit(&mut rig, 4.), Some(vec![color; 82]));
        rig.toggle().unwrap();
        assert_eq!(commit(&mut rig, 5.), Some(vec![Color::BLACK; 82]));
        assert_eq!(commit(&mut rig, 6.), None);
    }

    #[test]
    fn static_ambient_averages_and_suppresses_noisy_capture_updates() {
        let grid = ScreenGrid {
            width: 2,
            height: 1,
            pixels: vec![Color::BLACK, Color::WHITE],
        };
        let mut ambient = StaticAmbient::default();
        let now = Instant::now();
        let gray = Color::new(128, 128, 128);
        ambient.update(grid.average(), now);
        ambient.update(Some(Color::WHITE), now + Duration::from_secs(1));
        assert_eq!(ambient.published.as_ref().unwrap().1.pixels, [gray]);
        ambient.update(Some(Color::WHITE), now + Duration::from_secs(5));
        let next = ambient.published.as_ref().unwrap().1.pixels[0];
        assert!(next.r > 128 && next.r < 255);
        ambient.update(
            Some(Color::new(next.r + 1, next.g, next.b)),
            now + Duration::from_secs(11),
        );
        assert_eq!(ambient.published.unwrap().1.pixels, [next]);
    }

    #[test]
    fn auto_nicknames_multi_vendor_gpus_and_motherboard_zones() {
        let gpu_desc = |vendor: &str, model: &str| DeviceDescriptor {
            is_webhid_peripheral: false,
            default_sync_mode: DeviceSyncMode::FullDynamic,
            id: format!("gpu-{}", vendor.to_ascii_lowercase()),
            vendor: vendor.into(),
            model: model.into(),
            bus: DeviceBus::NvapiI2c,
            requires_pawnio: false,
            fully_supported: true,
            channels: vec![ChannelInfo {
                index: 0,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                hardware_label: "GPU Shroud".into(),
                default_led_count: 1,
                max_led_count: 1,
                resizable: false,
                requires_user_mapping: false,
            }],
        };
        for (vendor, model, expected) in [
            ("MSI", "RTX 3080 Suprim", "MSI RTX 3080 Suprim"),
            ("ASUS", "ROG / Aura GPU", "ASUS ROG / Aura GPU"),
            ("EVGA", "iCX3 GPU", "EVGA iCX3 GPU"),
            ("EVGA", "EVGA iCX3 GPU", "EVGA iCX3 GPU"),
        ] {
            let d = gpu_desc(vendor, model);
            let (name, cat, known) = classify(&d, &d.channels[0], None);
            assert_eq!(name, expected);
            assert_eq!(cat, Category::Gpu);
            assert!(known);
        }

        for (vendor, label, expected) in [
            ("ASUS", "ARGB 1", "ASUS ARGB Header 1"),
            ("MSI", "JRGB 1", "MSI ARGB Header 1"),
            ("ASRock", "RGB LED 1", "ASRock ARGB Header 1"),
            ("Gigabyte", "LED1", "Gigabyte Lighting Zone 1"),
        ] {
            let d = DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("board-{}", vendor.to_ascii_lowercase()),
                vendor: vendor.into(),
                model: "Board".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: true,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: label.into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: true,
                }],
            };
            let (name, cat, known) = classify(&d, &d.channels[0], None);
            assert_eq!(name, expected);
            assert_eq!(cat, Category::Other);
            assert!(!known);
        }

        let bulb = DeviceDescriptor {
            is_webhid_peripheral: false,
            default_sync_mode: DeviceSyncMode::FullDynamic,
            id: "net-yeelight-192-168-0-58".into(),
            vendor: "Yeelight".into(),
            model: "yeelight bulb".into(),
            bus: DeviceBus::NetworkWled,
            requires_pawnio: false,
            fully_supported: true,
            channels: vec![ChannelInfo {
                index: 0,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                hardware_label: "yeelight bulb (192.168.0.58:55443)".into(),
                default_led_count: 1,
                max_led_count: 490,
                resizable: false,
                requires_user_mapping: true,
            }],
        };
        let (name, cat, known) = classify(&bulb, &bulb.channels[0], None);
        assert_eq!(name, "yeelight bulb");
        assert_eq!(cat, Category::LedStrip);
        assert!(known);
    }

    #[test]
    fn slow_device_worker_never_stalls_fast_usb_hid_frames() {
        use std::sync::atomic::AtomicUsize;

        struct MockDev {
            desc: DeviceDescriptor,
            delay: Duration,
            writes: Arc<AtomicUsize>,
        }
        impl RgbDevice for MockDev {
            fn descriptor(&self) -> &DeviceDescriptor {
                &self.desc
            }
            fn write_channel(
                &mut self,
                _ch: usize,
                _leds: &[Color],
            ) -> Result<(), halo_core_types::DeviceError> {
                if !self.delay.is_zero() {
                    std::thread::sleep(self.delay);
                }
                self.writes.fetch_add(1, Ordering::Relaxed);
                Ok(())
            }
        }

        let slow_writes = Arc::new(AtomicUsize::new(0));
        let fast_writes = Arc::new(AtomicUsize::new(0));
        let make_desc = |id: &str, bus: DeviceBus| DeviceDescriptor {
            is_webhid_peripheral: false,
            default_sync_mode: DeviceSyncMode::FullDynamic,
            id: id.into(),
            vendor: "Test".into(),
            model: id.into(),
            bus,
            requires_pawnio: false,
            fully_supported: true,
            channels: vec![ChannelInfo {
                index: 0,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                hardware_label: "Zone".into(),
                default_led_count: 1,
                max_led_count: 1,
                resizable: false,
                requires_user_mapping: false,
            }],
        };
        let devs: Vec<Box<dyn RgbDevice>> = vec![
            Box::new(MockDev {
                desc: make_desc("slow-i2c", DeviceBus::NvapiI2c),
                delay: Duration::from_millis(160),
                writes: Arc::clone(&slow_writes),
            }),
            Box::new(MockDev {
                desc: make_desc("fast-hid", DeviceBus::UsbHid),
                delay: Duration::ZERO,
                writes: Arc::clone(&fast_writes),
            }),
        ];
        let mut rig = Lighting::from_devices(
            HaloConfig {
                active_effect: halo_core_types::EffectSpec::RainbowCycle {
                    speed: 2.0,
                    palette: None,
                },
                ..Default::default()
            },
            devs,
        )
        .unwrap();
        rig.enable();
        let stop = AtomicBool::new(false);
        let start = Instant::now();
        let mut max_dispatch = Duration::ZERO;
        for i in 0..14 {
            let t0 = Instant::now();
            let plan = rig.render_plan(i as f64 * 0.1);
            let res = Lighting::dispatch_plan(plan, &stop);
            max_dispatch = max_dispatch.max(t0.elapsed());
            rig.apply_outcomes(res);
            std::thread::sleep(Duration::from_millis(16));
        }
        assert!(
            max_dispatch < Duration::from_millis(25),
            "dispatch stalled for {max_dispatch:?}"
        );
        std::thread::sleep(Duration::from_millis(30));
        let final_res = Lighting::dispatch_plan(rig.render_plan(1.5), &stop);
        rig.apply_outcomes(final_res);
        assert!(
            fast_writes.load(Ordering::Relaxed) >= 8,
            "fast HID writes ({}) stalled behind slow I2C writes ({})",
            fast_writes.load(Ordering::Relaxed),
            slow_writes.load(Ordering::Relaxed)
        );
        assert!(
            slow_writes.load(Ordering::Relaxed) <= 3,
            "slow device should coalesce frames while busy (got {})",
            slow_writes.load(Ordering::Relaxed)
        );
        assert!(start.elapsed() < Duration::from_secs(2));
        rig.finish_quit();
    }

    #[test]
    fn smart_default_layout_gives_proportional_scales_and_separates_zones() {
        let rig = Lighting::from_devices(HaloConfig::default(), vec![]).unwrap();
        let ram = rig.channel("virtual::gskill-z5-neo-ddr5::0").unwrap();
        let gpu = rig.channel("virtual::msi-rtx3080-suprim::0").unwrap();
        let fans = rig.channel("virtual::gigabyte-x870-ite::0").unwrap();
        let kb = rig.channel("virtual::drunkdeer-a75::0").unwrap();
        assert!(fans.mapping.scale < 1.6);
        assert!(gpu.mapping.scale > 1.5);
        assert!(ram.mapping.scale > 1.4);
        assert!(kb.mapping.scale > 1.4);
        assert!((fans.mapping.position.x - ram.mapping.position.x).abs() > 0.15);
    }

    #[test]
    fn per_device_color_calibration_applies_independently_without_mutating_intended_preview() {
        struct CalMockDev {
            desc: DeviceDescriptor,
        }
        impl RgbDevice for CalMockDev {
            fn descriptor(&self) -> &DeviceDescriptor {
                &self.desc
            }
            fn write_channel(
                &mut self,
                _ch: usize,
                _leds: &[Color],
            ) -> Result<(), halo_core_types::DeviceError> {
                Ok(())
            }
        }
        let make_dev = |id: &str, mode: DeviceSyncMode| -> Box<dyn RgbDevice> {
            Box::new(CalMockDev {
                desc: DeviceDescriptor {
                    is_webhid_peripheral: mode == DeviceSyncMode::StaticOnly,
                    default_sync_mode: mode,
                    id: id.into(),
                    vendor: "Test".into(),
                    model: id.into(),
                    bus: DeviceBus::UsbHid,
                    requires_pawnio: false,
                    fully_supported: true,
                    channels: vec![ChannelInfo {
                        index: 0,
                        default_sync_mode: mode,
                        hardware_label: "Zone".into(),
                        default_led_count: 1,
                        max_led_count: 1,
                        resizable: false,
                        requires_user_mapping: false,
                    }],
                },
            })
        };
        let mut cfg = HaloConfig {
            active_effect: halo_core_types::EffectSpec::SolidColor,
            primary_color: Color::new(200, 100, 240),
            ..Default::default()
        };
        cfg.color_calibrations.insert(
            "fan-a::0".into(),
            halo_core_types::ColorCalibration {
                r: 1.0,
                g: 0.8,
                b: 0.5,
            },
        );
        let mut rig = Lighting::from_devices(
            cfg,
            vec![
                make_dev("fan-a", DeviceSyncMode::StaticOnly),
                make_dev("gpu-b", DeviceSyncMode::StaticOnly),
            ],
        )
        .unwrap();
        rig.enable();
        let stop = AtomicBool::new(false);
        let plan = rig.render_plan(0.0);
        let writes = plan.planned_writes();
        let fan_write = writes.iter().find(|w| w.0 == "fan-a").unwrap().2.unwrap();
        let gpu_write = writes.iter().find(|w| w.0 == "gpu-b").unwrap().2.unwrap();
        assert_eq!(fan_write[0], Color::new(200, 80, 120));
        assert_eq!(gpu_write[0], Color::new(200, 100, 240));

        let res = Lighting::write_plan(plan, &stop);
        rig.apply_outcomes(res);
        // UI preview / static_colors must retain intended uncalibrated colors (no double-calibration).
        let statics = rig.static_colors();
        assert_eq!(statics.get("fan-a::0"), Some(&Color::new(200, 100, 240)));
        assert_eq!(statics.get("gpu-b::0"), Some(&Color::new(200, 100, 240)));

        // Calibration preview mode overrides scene temporarily with solid reference color + per-device calibration.
        rig.set_calibration_preview(Some(Color::new(160, 50, 200)));
        let cal_plan = rig.render_plan(0.1);
        let cal_writes = cal_plan.planned_writes();
        assert_eq!(
            cal_writes
                .iter()
                .find(|w| w.0 == "fan-a")
                .unwrap()
                .2
                .unwrap()[0],
            Color::new(160, 40, 100)
        );
        assert_eq!(
            cal_writes
                .iter()
                .find(|w| w.0 == "gpu-b")
                .unwrap()
                .2
                .unwrap()[0],
            Color::new(160, 50, 200)
        );
        rig.set_calibration_preview(None);
        rig.finish_quit();
    }

    fn layout_channel(id: &str, name: &str, bus: &str, category: Category, leds: usize) -> Channel {
        Channel {
            hardware_capable: true,
            is_webhid_peripheral: false,
            channel_id: format!("{id}::0"),
            default_sync_mode: DeviceSyncMode::FullDynamic,
            mapping: ChannelMapping {
                sync_mode: None,
                device_id: id.into(),
                channel_index: 0,
                nickname: None,
                auto_nickname: name.into(),
                category,
                auto_classified: true,
                hidden: false,
                locked: false,
                physical_positions: vec![],
                template: halo_core_types::DeviceTemplate::LedStrip,
                led_count: leds,
                led_count_calibrated: false,
                mirrored_copies: 1,
                position: Point2D { x: 0.5, y: 0.5 },
                scale: 1.0,
                rotation_deg: 0.0,
                enabled: true,
            },
            hardware_label: name.into(),
            bus: bus.into(),
            requires_pawnio: false,
            needs_mapping: false,
            max_led_count: 490,
            resizable: leds > 1,
            reported_led_count: Some(leds),
        }
    }

    #[test]
    fn network_bulbs_get_their_own_spot_off_the_argb_row() {
        let mut channels = vec![
            layout_channel(
                "msi-header",
                "MSI ARGB Header 4",
                "USB HID",
                Category::Other,
                30,
            ),
            layout_channel(
                "net-yeelight-1797551970561",
                "yeelight bulb",
                "NetworkWled",
                Category::LedStrip,
                30,
            ),
            layout_channel(
                "net-nanoleaf-1",
                "Nanoleaf",
                "NetworkWled",
                Category::LedStrip,
                12,
            ),
            layout_channel(
                "net-elgato-1",
                "Elgato Key Light",
                "NetworkWled",
                Category::LedStrip,
                1,
            ),
        ];
        apply_smart_default_layout(&mut channels);
        let header = &channels[0].mapping;
        let bulb = &channels[1].mapping;
        let panel = &channels[2].mapping;
        let bar = &channels[3].mapping;
        assert!((header.position.y - 0.87).abs() < 0.001);
        assert!((header.scale - 1.2).abs() < 0.001);
        assert!((bulb.position.y - 0.87).abs() > 0.05);
        assert!((bulb.scale - 1.0).abs() < 0.001);
        assert!(
            (bulb.position.x - header.position.x).abs() > 0.04
                || (bulb.position.y - header.position.y).abs() > 0.04
        );
        assert!((panel.scale - 1.15).abs() < 0.001);
        assert!((bar.scale - 1.2).abs() < 0.001);
        assert!(bulb.position.y < 0.84 && panel.position.y < 0.84 && bar.position.y < 0.84);
    }

    #[test]
    fn a_bulb_left_on_the_old_strip_slot_moves_to_its_own_spot() {
        let defaults = {
            let mut channels = vec![layout_channel(
                "net-yeelight-1797551970561",
                "yeelight bulb",
                "NetworkWled",
                Category::LedStrip,
                30,
            )];
            apply_smart_default_layout(&mut channels);
            channels
        };
        let mut channels = defaults.clone();
        channels[0].mapping.position = Point2D { x: 0.84, y: 0.87 };
        channels[0].mapping.scale = 1.5;
        let mut config = HaloConfig::default();
        config
            .mappings
            .insert(channels[0].channel_id.clone(), channels[0].mapping.clone());
        relocate_stale_network_lights(&defaults, &mut channels, &mut config);
        assert_eq!(channels[0].mapping.position, defaults[0].mapping.position);
        assert_eq!(channels[0].mapping.scale, defaults[0].mapping.scale);

        channels[0].mapping.position = Point2D { x: 0.40, y: 0.40 };
        channels[0].mapping.scale = 1.1;
        relocate_stale_network_lights(&defaults, &mut channels, &mut config);
        assert_eq!(channels[0].mapping.position, Point2D { x: 0.40, y: 0.40 });
        assert!((channels[0].mapping.scale - 1.1).abs() < 0.001);
    }
}
