//! MCHOSE Ace 68 Turbo 16K (3837:3026) and Mix 87-III (3837:300D), per the "GLW" protocol of
//! MCHOSE's M HUB web driver.
//!
//! Reports are 64 bytes on interface 1 (usage page 0x0001, usage 0x0000, no report ID):
//! `[0x55, cmd, 0, checksum, len, offset_lo, offset_hi, 0, data...]`, where the checksum is the
//! byte sum of `[len, offset_lo, offset_hi, 0, data...]`. Replies start with `0xAA, cmd, status`.
//!
//! Live colors use the volatile "music" command (0xDD) and only show while the active profile's
//! lighting effect is Custom (0). Opening the driver switches that profile to Custom; dropping it
//! writes the user's original lighting settings back.
//!
//! The music overlay lapses back to the profile's stored Custom colors when no new colors
//! arrive, so a keepalive thread resends the last frame after half a second without writes.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const VID: u16 = 0x3837;
const REQUEST: u8 = 0x55;
const REPLY: u8 = 0xAA;
const CMD_BASE: u8 = 0x04;
const CMD_GET_FUNC_CONFIG: u8 = 0x05;
const CMD_SET_FUNC_CONFIG: u8 = 0x06;
const CMD_MUSIC_COLORS: u8 = 0xDD;
/// Data bytes that fit in one report after the 8-byte header.
const MAX_DATA: usize = 56;
/// Color chunks stay whole RGB triplets.
const COLOR_CHUNK: usize = 54;
/// Size of one profile's function-config block, and of the bytes we read and restore.
const FUNC_CONFIG_STRIDE: u16 = 64;
const FUNC_CONFIG_LEN: usize = 56;
const EFFECT_BYTE: usize = 8;
const CUSTOM_EFFECT: u8 = 0;
/// Light slots sent per frame: five full color chunks, covering the highest used slot (88 on the Mix 87).
const LIGHT_SLOTS: usize = 90;
const REPLY_TIMEOUT_MS: i32 = 200;
/// Longest silence before the last frame is sent again.
const KEEPALIVE: Duration = Duration::from_millis(500);

/// Per-key lights as (name, light slot, key center x, key center y) in key units. Slots come from
/// M HUB's Ace 68 Turbo default-key table and centers from its `layout-ace68_turbo_16k` layout;
/// "Light1".."Light4" are the spacebar's extra light segments.
const KEYS: [(&str, u8, f32, f32); 72] = [
    ("Esc", 0, 1.31, 1.381),
    ("1", 10, 2.405, 1.381),
    ("2", 20, 3.5, 1.381),
    ("3", 30, 4.595, 1.381),
    ("4", 40, 5.69, 1.381),
    ("5", 50, 6.786, 1.381),
    ("6", 60, 7.881, 1.381),
    ("7", 70, 8.976, 1.381),
    ("8", 1, 10.071, 1.381),
    ("9", 11, 11.167, 1.381),
    ("0", 21, 12.262, 1.381),
    ("-", 31, 13.357, 1.381),
    ("=", 41, 14.452, 1.381),
    ("Backspace", 51, 16.071, 1.381),
    ("Insert", 71, 17.69, 1.381),
    ("Tab", 2, 1.571, 2.476),
    ("Q", 12, 2.929, 2.476),
    ("W", 22, 4.024, 2.476),
    ("E", 32, 5.119, 2.476),
    ("R", 42, 6.214, 2.476),
    ("T", 52, 7.31, 2.476),
    ("Y", 62, 8.405, 2.476),
    ("U", 72, 9.5, 2.476),
    ("I", 3, 10.595, 2.476),
    ("O", 13, 11.69, 2.476),
    ("P", 23, 12.786, 2.476),
    ("[", 33, 13.881, 2.476),
    ("]", 43, 14.976, 2.476),
    ("\\", 53, 16.333, 2.476),
    ("Delete", 63, 17.69, 2.476),
    ("Caps", 4, 1.714, 3.571),
    ("A", 14, 3.214, 3.571),
    ("S", 24, 4.31, 3.571),
    ("D", 34, 5.405, 3.571),
    ("F", 44, 6.5, 3.571),
    ("G", 54, 7.595, 3.571),
    ("H", 64, 8.69, 3.571),
    ("J", 74, 9.786, 3.571),
    ("K", 5, 10.881, 3.571),
    ("L", 15, 11.976, 3.571),
    (";", 25, 13.071, 3.571),
    ("'", 35, 14.167, 3.571),
    ("Enter", 45, 15.929, 3.571),
    ("PgUp", 55, 17.69, 3.571),
    ("LShift", 6, 1.976, 4.667),
    ("Z", 26, 3.738, 4.667),
    ("X", 36, 4.833, 4.667),
    ("C", 46, 5.929, 4.667),
    ("V", 56, 7.024, 4.667),
    ("B", 66, 8.119, 4.667),
    ("N", 76, 9.214, 4.667),
    ("M", 7, 10.31, 4.667),
    (",", 17, 11.405, 4.667),
    (".", 27, 12.5, 4.667),
    ("/", 37, 13.595, 4.667),
    ("RShift", 47, 15.095, 4.667),
    ("Up", 57, 16.595, 4.667),
    ("PgDn", 65, 17.69, 4.667),
    ("LCtrl", 8, 1.452, 5.762),
    ("Win", 18, 2.833, 5.762),
    ("LAlt", 28, 4.214, 5.762),
    ("Light1", 82, 5.619, 5.762),
    ("Light2", 83, 6.952, 5.762),
    ("Space", 38, 8.286, 5.762),
    ("Light3", 84, 9.619, 5.762),
    ("Light4", 85, 10.952, 5.762),
    ("RAlt", 48, 12.214, 5.762),
    ("Fn", 58, 13.31, 5.762),
    ("RCtrl", 68, 14.405, 5.762),
    ("Left", 78, 15.5, 5.762),
    ("Down", 67, 16.595, 5.762),
    ("Right", 77, 17.69, 5.762),
];

type KeyMap = &'static [(&'static str, u8, f32, f32)];

/// Mix 87-III lights. The slot is M HUB's default-key index (the same index the music command
/// addresses on the Ace 68). Centers are the key rectangles from that table. RT is the indicator
/// above the function row.
const MIX87_KEYS: [(&str, u8, f32, f32); 88] = [
    ("RT", 88, 13.875, 0.375),
    ("Esc", 0, 0.5, 1.75),
    ("F1", 1, 2.5, 1.75),
    ("F2", 2, 3.5, 1.75),
    ("F3", 3, 4.5, 1.75),
    ("F4", 4, 5.5, 1.75),
    ("F5", 5, 7.25, 1.75),
    ("F6", 6, 8.25, 1.75),
    ("F7", 7, 9.25, 1.75),
    ("F8", 8, 10.25, 1.75),
    ("F9", 9, 12.0, 1.75),
    ("F10", 10, 13.0, 1.75),
    ("F11", 11, 14.0, 1.75),
    ("F12", 72, 15.0, 1.75),
    ("PrtSc", 75, 16.0, 1.75),
    ("Scroll", 78, 17.0, 1.75),
    ("Pause", 79, 18.0, 1.75),
    ("`", 12, 0.5, 3.0),
    ("1", 13, 1.5, 3.0),
    ("2", 14, 2.5, 3.0),
    ("3", 15, 3.5, 3.0),
    ("4", 16, 4.5, 3.0),
    ("5", 17, 5.5, 3.0),
    ("6", 18, 6.5, 3.0),
    ("7", 19, 7.5, 3.0),
    ("8", 20, 8.5, 3.0),
    ("9", 21, 9.5, 3.0),
    ("0", 22, 10.5, 3.0),
    ("-", 23, 11.5, 3.0),
    ("=", 73, 12.5, 3.0),
    ("Backspace", 74, 14.25, 3.0),
    ("Insert", 80, 16.0, 3.0),
    ("Home", 81, 17.0, 3.0),
    ("PgUp", 82, 18.0, 3.0),
    ("Tab", 24, 0.75, 4.0),
    ("Q", 25, 2.0, 4.0),
    ("W", 26, 3.0, 4.0),
    ("E", 27, 4.0, 4.0),
    ("R", 28, 5.0, 4.0),
    ("T", 29, 6.0, 4.0),
    ("Y", 30, 7.0, 4.0),
    ("U", 31, 8.0, 4.0),
    ("I", 32, 9.0, 4.0),
    ("O", 33, 10.0, 4.0),
    ("P", 34, 11.0, 4.0),
    ("[", 35, 12.0, 4.0),
    ("]", 76, 13.0, 4.0),
    ("\\", 77, 14.375, 4.0),
    ("Delete", 83, 16.0, 4.0),
    ("End", 84, 17.0, 4.0),
    ("PgDn", 85, 18.0, 4.0),
    ("Caps", 36, 0.875, 5.0),
    ("A", 37, 2.25, 5.0),
    ("S", 38, 3.25, 5.0),
    ("D", 39, 4.25, 5.0),
    ("F", 40, 5.25, 5.0),
    ("G", 41, 6.25, 5.0),
    ("H", 42, 7.25, 5.0),
    ("J", 43, 8.25, 5.0),
    ("K", 44, 9.25, 5.0),
    ("L", 45, 10.25, 5.0),
    (";", 46, 11.25, 5.0),
    ("'", 47, 12.25, 5.0),
    ("Enter", 71, 14.125, 5.0),
    ("LShift", 48, 1.125, 6.0),
    ("Z", 49, 2.75, 6.0),
    ("X", 50, 3.75, 6.0),
    ("C", 51, 4.75, 6.0),
    ("V", 52, 5.75, 6.0),
    ("B", 53, 6.75, 6.0),
    ("N", 54, 7.75, 6.0),
    ("M", 55, 8.75, 6.0),
    (",", 56, 9.75, 6.0),
    (".", 57, 10.75, 6.0),
    ("/", 58, 11.75, 6.0),
    ("RShift", 59, 13.75, 6.0),
    ("Up", 69, 17.0, 6.0),
    ("LCtrl", 60, 0.625, 7.0),
    ("LWin", 61, 1.875, 7.0),
    ("LAlt", 62, 3.125, 7.0),
    ("Space", 63, 7.0, 7.0),
    ("RAlt", 64, 10.875, 7.0),
    ("Fn", 65, 12.125, 7.0),
    ("Menu", 86, 13.375, 7.0),
    ("RCtrl", 66, 14.875, 7.0),
    ("Left", 67, 16.0, 7.0),
    ("Down", 68, 17.0, 7.0),
    ("Right", 70, 18.0, 7.0),
];

pub(crate) struct Model {
    pub(crate) pid: u16,
    id: &'static str,
    pub(crate) name: &'static str,
    keys: KeyMap,
    pub(crate) fully_supported: bool,
}

const ACE68: Model = Model {
    pid: 0x3026,
    id: "mchose-ace68-turbo",
    name: "Ace 68 Turbo 16K",
    keys: &KEYS,
    fully_supported: false,
};

const MIX87: Model = Model {
    pid: 0x300D,
    id: "mchose-mix87-iii",
    name: "Mix 87-III",
    keys: &MIX87_KEYS,
    fully_supported: true,
};

pub(crate) const MODELS: &[Model] = &[ACE68, MIX87];

/// Key centers scaled to -0.5..0.5 across the board's width, keeping its proportions.
fn key_positions(keys: KeyMap) -> Vec<Point2D> {
    let (min_x, max_x) = keys.iter().fold((f32::MAX, f32::MIN), |(lo, hi), key| {
        (lo.min(key.2), hi.max(key.2))
    });
    let (min_y, max_y) = keys.iter().fold((f32::MAX, f32::MIN), |(lo, hi), key| {
        (lo.min(key.3), hi.max(key.3))
    });
    let span = max_x - min_x;
    keys.iter()
        .map(|&(_, _, x, y)| Point2D {
            x: (x - min_x) / span - 0.5,
            y: (y - (min_y + max_y) / 2.0) / span,
        })
        .collect()
}

fn io(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(e.to_string())
}

fn transient(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::TransientIo(e.to_string())
}

/// One output report, with hidapi's leading report-ID byte (0: the interface has no IDs).
fn request(cmd: u8, offset: u16, payload: Payload) -> [u8; 65] {
    let [lo, hi] = offset.to_le_bytes();
    let (len, data): (u8, &[u8]) = match payload {
        Payload::Read(len) => (len, &[]),
        Payload::Write(data) => (data.len() as u8, data),
    };
    let mut report = [0u8; 65];
    report[1..5].copy_from_slice(&[REQUEST, cmd, 0, 0]);
    report[5..9].copy_from_slice(&[len, lo, hi, 0]);
    report[9..9 + data.len()].copy_from_slice(data);
    report[4] = report[5..9 + data.len()]
        .iter()
        .fold(0u8, |sum, b| sum.wrapping_add(*b));
    report
}

#[derive(Clone, Copy)]
enum Payload<'a> {
    Read(u8),
    Write(&'a [u8]),
}

trait Transport {
    fn send(&mut self, report: &[u8; 65]) -> Result<(), DeviceError>;
    fn receive(&mut self, buf: &mut [u8; 64], timeout_ms: i32) -> Result<usize, DeviceError>;
}

impl Transport for HidDevice {
    fn send(&mut self, report: &[u8; 65]) -> Result<(), DeviceError> {
        match self.write(report).map_err(transient)? {
            n if n >= 64 => Ok(()),
            n => Err(DeviceError::TransientIo(format!(
                "short MCHOSE report ({n})"
            ))),
        }
    }
    fn receive(&mut self, buf: &mut [u8; 64], timeout_ms: i32) -> Result<usize, DeviceError> {
        self.read_timeout(buf, timeout_ms).map_err(transient)
    }
}

/// Sends one command and returns the reply's data bytes once the keyboard acknowledges it.
fn command(
    hid: &mut impl Transport,
    cmd: u8,
    offset: u16,
    payload: Payload,
) -> Result<Vec<u8>, DeviceError> {
    let mut buf = [0u8; 64];
    // Drop stale replies so the next one belongs to this request.
    for _ in 0..8 {
        if hid.receive(&mut buf, 0)? == 0 {
            break;
        }
    }
    hid.send(&request(cmd, offset, payload))?;
    for _ in 0..8 {
        let n = hid.receive(&mut buf, REPLY_TIMEOUT_MS)?;
        if n == 0 {
            break;
        }
        if n < 8 || buf[0] != REPLY || buf[1] != cmd {
            continue;
        }
        if buf[2] != 0 {
            return Err(DeviceError::TransientIo(format!(
                "MCHOSE command {cmd:#04x} failed with status {:#04x}",
                buf[2]
            )));
        }
        let len = usize::from(buf[4]).min(n - 8);
        return Ok(buf[8..8 + len].to_vec());
    }
    Err(DeviceError::TransientIo(format!(
        "MCHOSE command {cmd:#04x} got no reply"
    )))
}

fn read_func_config(hid: &mut impl Transport, profile: u8) -> Result<Vec<u8>, DeviceError> {
    let offset = FUNC_CONFIG_STRIDE * u16::from(profile);
    let config = command(
        hid,
        CMD_GET_FUNC_CONFIG,
        offset,
        Payload::Read(FUNC_CONFIG_LEN as u8),
    )?;
    if config.len() != FUNC_CONFIG_LEN {
        return Err(io(format!(
            "MCHOSE profile {profile} config is {} bytes",
            config.len()
        )));
    }
    Ok(config)
}

fn write_func_config(
    hid: &mut impl Transport,
    profile: u8,
    config: &[u8],
) -> Result<(), DeviceError> {
    let offset = FUNC_CONFIG_STRIDE * u16::from(profile);
    command(hid, CMD_SET_FUNC_CONFIG, offset, Payload::Write(config)).map(|_| ())
}

/// The lighting settings that were active before halo-iro switched the profile to Custom.
struct Takeover {
    profile: u8,
    original: Vec<u8>,
}

fn take_over(hid: &mut impl Transport) -> Result<Option<Takeover>, DeviceError> {
    let base = command(hid, CMD_BASE, 0, Payload::Read(MAX_DATA as u8))?;
    let profile = *base.first().ok_or_else(|| io("empty MCHOSE base info"))?;
    if profile > 3 {
        return Err(io(format!("MCHOSE reports active profile {profile}")));
    }
    let original = read_func_config(hid, profile)?;
    if original[EFFECT_BYTE] == CUSTOM_EFFECT {
        return Ok(None);
    }
    let mut custom = original.clone();
    custom[EFFECT_BYTE] = CUSTOM_EFFECT;
    write_func_config(hid, profile, &custom)?;
    Ok(Some(Takeover { profile, original }))
}

/// Sends one color per key; unused light slots stay dark.
fn send_colors(
    hid: &mut impl Transport,
    keys: KeyMap,
    colors: &[Color],
) -> Result<(), DeviceError> {
    if colors.len() != keys.len() {
        return Err(io(format!(
            "MCHOSE needs {} key colors, received {}",
            keys.len(),
            colors.len()
        )));
    }
    let mut frame = [0u8; LIGHT_SLOTS * 3];
    for (&(_, slot, _, _), c) in keys.iter().zip(colors) {
        let at = usize::from(slot) * 3;
        frame[at..at + 3].copy_from_slice(&[c.r, c.g, c.b]);
    }
    for (i, chunk) in frame.chunks(COLOR_CHUNK).enumerate() {
        let offset = (i * COLOR_CHUNK) as u16;
        command(hid, CMD_MUSIC_COLORS, offset, Payload::Write(chunk))?;
    }
    Ok(())
}

/// State shared with the keepalive thread.
struct Shared {
    handle: HidDevice,
    keys: KeyMap,
    last: Option<Vec<Color>>,
    sent_at: Instant,
}

pub struct MchoseKeyboard {
    descriptor: DeviceDescriptor,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    keepalive: Option<std::thread::JoinHandle<()>>,
    takeover: Option<Takeover>,
    positions: Vec<Point2D>,
}

/// Resends the last frame whenever the engine has been quiet for `KEEPALIVE`.
fn keepalive(shared: &Mutex<Shared>, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
        let Ok(mut s) = shared.lock() else {
            return;
        };
        if s.sent_at.elapsed() < KEEPALIVE {
            continue;
        }
        let Some(frame) = s.last.clone() else {
            continue;
        };
        s.sent_at = Instant::now();
        let keys = s.keys;
        if let Err(e) = send_colors(&mut s.handle, keys, &frame) {
            eprintln!("MCHOSE keepalive: {e}");
        }
    }
}

impl MchoseKeyboard {
    fn descriptor_info(model: &Model) -> DeviceDescriptor {
        DeviceDescriptor {
            is_webhid_peripheral: true,
            default_sync_mode: DeviceSyncMode::FullDynamic,
            id: model.id.into(),
            vendor: "MCHOSE".into(),
            model: model.name.into(),
            bus: DeviceBus::UsbHid,
            requires_pawnio: false,
            fully_supported: model.fully_supported,
            channels: vec![ChannelInfo {
                default_sync_mode: DeviceSyncMode::FullDynamic,
                index: 0,
                hardware_label: "Per-Key Matrix".into(),
                default_led_count: model.keys.len(),
                max_led_count: model.keys.len(),
                resizable: false,
                requires_user_mapping: false,
            }],
        }
    }

    pub(crate) fn open(api: &HidApi, model: &Model) -> Result<Option<Self>, DeviceError> {
        let Some(info) = api.device_list().find(|info| {
            (info.vendor_id(), info.product_id(), info.interface_number()) == (VID, model.pid, 1)
                && (info.usage_page(), info.usage()) == (0x0001, 0x0000)
        }) else {
            return Ok(None);
        };
        let mut handle = api.open_path(info.path()).map_err(io)?;
        let takeover = take_over(&mut handle)?;
        let shared = Arc::new(Mutex::new(Shared {
            handle,
            keys: model.keys,
            last: None,
            sent_at: Instant::now(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (shared, stop) = (Arc::clone(&shared), Arc::clone(&stop));
            std::thread::spawn(move || keepalive(&shared, &stop))
        };
        Ok(Some(Self {
            descriptor: Self::descriptor_info(model),
            shared,
            stop,
            keepalive: Some(thread),
            takeover,
            positions: key_positions(model.keys),
        }))
    }
}

impl RgbDevice for MchoseKeyboard {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }
    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        Some(info.default_led_count)
    }
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let mut s = self.shared.lock().map_err(io)?;
        if s.last.as_deref() == Some(leds) {
            return Ok(());
        }
        s.last = None;
        s.sent_at = Instant::now();
        let keys = s.keys;
        send_colors(&mut s.handle, keys, leds)?;
        s.last = Some(leds.to_vec());
        Ok(())
    }
}

impl Drop for MchoseKeyboard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.keepalive.take() {
            let _ = thread.join();
        }
        let Some(takeover) = self.takeover.take() else {
            return;
        };
        let Ok(mut s) = self.shared.lock() else {
            return;
        };
        if let Err(e) = write_func_config(&mut s.handle, takeover.profile, &takeover.original) {
            eprintln!("MCHOSE: could not restore the original lighting effect: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn requests_match_captured_reports() {
        let info = request(0x03, 0, Payload::Read(56));
        assert_eq!(&info[..9], &[0, 0x55, 0x03, 0, 0x38, 0x38, 0, 0, 0]);
        let red = [0xff, 0, 0].repeat(18);
        let music = request(CMD_MUSIC_COLORS, 54, Payload::Write(&red));
        assert_eq!(&music[1..9], &[0x55, 0xdd, 0, 0x5a, 0x36, 0x36, 0, 0]);
        assert_eq!(&music[9..63], red.as_slice());
        let high = request(CMD_MUSIC_COLORS, 270, Payload::Write(&red));
        assert_eq!(&high[1..9], &[0x55, 0xdd, 0, 0x33, 0x36, 0x0e, 0x01, 0]);
    }

    /// Echoes each request like the keyboard: reads return `config`, writes update it.
    #[derive(Default)]
    struct MockKeyboard {
        sent: Vec<[u8; 65]>,
        replies: VecDeque<[u8; 64]>,
        profile: u8,
        config: Vec<u8>,
        status: u8,
    }

    impl MockKeyboard {
        fn new(effect: u8) -> Self {
            let mut config = vec![0x11; FUNC_CONFIG_LEN];
            config[EFFECT_BYTE] = effect;
            Self {
                profile: 1,
                config,
                ..Default::default()
            }
        }
    }

    impl Transport for MockKeyboard {
        fn send(&mut self, report: &[u8; 65]) -> Result<(), DeviceError> {
            self.sent.push(*report);
            let (cmd, len) = (report[2], usize::from(report[5]));
            let mut reply = [0u8; 64];
            reply[..8].copy_from_slice(&report[1..9]);
            reply[0] = REPLY;
            reply[2] = self.status;
            match cmd {
                CMD_BASE => reply[8] = self.profile,
                CMD_GET_FUNC_CONFIG => reply[8..8 + len].copy_from_slice(&self.config),
                CMD_SET_FUNC_CONFIG => self.config = report[9..9 + len].to_vec(),
                _ => reply[8..8 + len].copy_from_slice(&report[9..9 + len]),
            }
            self.replies.push_back(reply);
            Ok(())
        }
        fn receive(&mut self, buf: &mut [u8; 64], _: i32) -> Result<usize, DeviceError> {
            Ok(self.replies.pop_front().map_or(0, |r| {
                *buf = r;
                64
            }))
        }
    }

    #[test]
    fn takeover_switches_only_the_effect_and_keeps_the_original() {
        let mut kb = MockKeyboard::new(6);
        let before = kb.config.clone();
        let takeover = take_over(&mut kb).unwrap().unwrap();
        assert_eq!((takeover.profile, &takeover.original), (1, &before));
        let mut expected = before.clone();
        expected[EFFECT_BYTE] = CUSTOM_EFFECT;
        assert_eq!(kb.config, expected);
        let write = kb.sent.last().unwrap();
        assert_eq!((write[2], write[6], write[7]), (CMD_SET_FUNC_CONFIG, 64, 0));
        write_func_config(&mut kb, takeover.profile, &takeover.original).unwrap();
        assert_eq!(kb.config, before);
    }

    #[test]
    fn custom_profiles_are_left_alone() {
        let mut kb = MockKeyboard::new(CUSTOM_EFFECT);
        assert!(take_over(&mut kb).unwrap().is_none());
        assert!(kb.sent.iter().all(|r| r[2] != CMD_SET_FUNC_CONFIG));
    }

    fn colors_land_in_slots(keys: KeyMap) {
        let colors: Vec<Color> = (0..keys.len() as u8)
            .map(|i| Color {
                r: i,
                g: 100,
                b: 200,
            })
            .collect();
        let mut kb = MockKeyboard::new(0);
        send_colors(&mut kb, keys, &colors).unwrap();
        assert_eq!(kb.sent.len(), LIGHT_SLOTS * 3 / COLOR_CHUNK);
        let mut wire = Vec::new();
        for (i, report) in kb.sent.iter().enumerate() {
            let offset = u16::from_le_bytes([report[6], report[7]]) as usize;
            assert_eq!((report[2], report[5], offset), (0xdd, 54, i * 54));
            wire.extend_from_slice(&report[9..63]);
        }
        let mut lit = 0;
        for slot in wire.chunks(3).enumerate() {
            match keys.iter().position(|k| usize::from(k.1) == slot.0) {
                Some(i) => {
                    assert_eq!(slot.1, [i as u8, 100, 200], "{}", keys[i].0);
                    lit += 1;
                }
                None => assert_eq!(slot.1, [0, 0, 0], "unused slot {}", slot.0),
            }
        }
        assert_eq!(lit, keys.len());
    }

    #[test]
    fn each_key_color_lands_in_its_light_slot() {
        colors_land_in_slots(&KEYS);
    }

    #[test]
    fn key_map_has_unique_slots_and_ordered_positions() {
        let mut slots: Vec<u8> = KEYS.iter().map(|k| k.1).collect();
        slots.sort_unstable();
        slots.dedup();
        assert_eq!(slots.len(), KEYS.len());
        assert!(usize::from(*slots.last().unwrap()) < LIGHT_SLOTS);
        let p = key_positions(&KEYS);
        let by_name = |n: &str| p[KEYS.iter().position(|k| k.0 == n).unwrap()];
        assert!(p
            .iter()
            .all(|q| (-0.5..=0.5).contains(&q.x) && q.y.abs() < 0.2));
        assert!(by_name("Esc").x < by_name("Q").x && by_name("Q").x < by_name("P").x);
        assert!(by_name("Esc").y < by_name("Tab").y && by_name("Tab").y < by_name("Space").y);
    }

    #[test]
    fn mix87_uses_its_own_slots_and_tkl_positions() {
        assert_eq!(
            MODELS.iter().map(|m| m.pid).collect::<Vec<_>>(),
            vec![0x3026, 0x300D]
        );
        assert_eq!(MIX87_KEYS.len(), 88);
        let mut slots: Vec<u8> = MIX87_KEYS.iter().map(|k| k.1).collect();
        slots.sort_unstable();
        slots.dedup();
        assert_eq!(slots.len(), MIX87_KEYS.len());
        assert!(usize::from(*slots.last().unwrap()) < LIGHT_SLOTS);
        let slot = |n: &str| MIX87_KEYS.iter().find(|k| k.0 == n).unwrap().1;
        assert_eq!(
            (slot("Esc"), slot("Space"), slot("Menu"), slot("RT")),
            (0, 63, 86, 88)
        );
        colors_land_in_slots(&MIX87_KEYS);
        let p = key_positions(&MIX87_KEYS);
        let at = |n: &str| p[MIX87_KEYS.iter().position(|k| k.0 == n).unwrap()];
        assert!(at("Esc").x < at("F12").x && at("LCtrl").x < at("Right").x);
        assert!(at("RT").y < at("Esc").y && at("Esc").y < at("Space").y);
    }

    #[test]
    fn wrong_frame_sizes_and_rejected_commands_fail() {
        let mut kb = MockKeyboard::new(6);
        assert!(send_colors(&mut kb, &KEYS, &[Color { r: 0, g: 0, b: 0 }]).is_err());
        assert!(kb.sent.is_empty());
        kb.status = 1;
        assert!(matches!(
            send_colors(&mut kb, &KEYS, &[Color { r: 0, g: 0, b: 0 }; 72]),
            Err(DeviceError::TransientIo(_))
        ));
    }
}
