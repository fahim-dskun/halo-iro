//! Ajazz AK820 (`0C45:8009`) per-key lighting on the `FF13` feature-report interface.
//!
//! Wired reports are 65 bytes: report id `0x00` plus a 64-byte payload. Commands start
//! `04` and the keyboard answers each one through a feature read; `[04, cmd, _, 01]`
//! is an acknowledgement. Every write is a session: start `04 18`, the command, its
//! data packets, commit `04 02`, finish `04 F0`. Per-key mode `0x80` is selected once
//! with the lighting command `04 13`. Colors go to the `04 23` bank as 144 slots of
//! `[index, R, G, B]` ending in `AA 55`. The firmware needs 35 ms before each write
//! and 50 ms before each read, so a bank write takes about a second and the keyboard
//! starts in Static Only. Discovery runs only while experimental devices are on.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

const VID: u16 = 0x0C45;
const PID: u16 = 0x8009;
const REPORT: usize = 65;
const BANK: usize = 576;
const WRITE_DELAY: Duration = Duration::from_millis(35);
const READ_DELAY: Duration = Duration::from_millis(50);
const BUSY_RETRY: Duration = Duration::from_millis(300);
const START: u8 = 0x18;
const LIGHTING: u8 = 0x13;
const COLOR_BANK: u8 = 0x23;
const COMMIT: u8 = 0x02;
const FINISH: u8 = 0xF0;
/// Session flag for settings such as the lighting mode; color and image data use 0.
const SETTINGS: u8 = 1;

/// Name, key index, column, and row from the AK820 layout table.
const KEYS: [(&str, u8, f32, f32); 81] = [
    ("Esc", 1, 0.0, 0.0),
    ("F1", 2, 1.0, 0.0),
    ("F2", 3, 2.0, 0.0),
    ("F3", 4, 3.0, 0.0),
    ("F4", 5, 5.0, 0.0),
    ("F5", 6, 6.0, 0.0),
    ("F6", 7, 7.0, 0.0),
    ("F7", 8, 8.0, 0.0),
    ("F8", 9, 9.0, 0.0),
    ("F9", 10, 10.0, 0.0),
    ("F10", 11, 11.0, 0.0),
    ("F11", 12, 12.0, 0.0),
    ("F12", 13, 13.0, 0.0),
    ("Delete", 119, 14.0, 0.0),
    ("`", 19, 0.0, 1.0),
    ("1", 20, 1.0, 1.0),
    ("2", 21, 2.0, 1.0),
    ("3", 22, 3.0, 1.0),
    ("4", 23, 4.0, 1.0),
    ("5", 24, 5.0, 1.0),
    ("6", 25, 6.0, 1.0),
    ("7", 26, 7.0, 1.0),
    ("8", 27, 8.0, 1.0),
    ("9", 28, 9.0, 1.0),
    ("0", 29, 10.0, 1.0),
    ("-", 30, 11.0, 1.0),
    ("=", 31, 12.0, 1.0),
    ("Backspace", 103, 14.0, 1.0),
    ("Home", 117, 15.0, 1.0),
    ("Tab", 37, 0.0, 2.0),
    ("Q", 38, 1.0, 2.0),
    ("W", 39, 2.0, 2.0),
    ("E", 40, 3.0, 2.0),
    ("R", 41, 4.0, 2.0),
    ("T", 42, 5.0, 2.0),
    ("Y", 43, 6.0, 2.0),
    ("U", 44, 7.0, 2.0),
    ("I", 45, 8.0, 2.0),
    ("O", 46, 9.0, 2.0),
    ("P", 47, 10.0, 2.0),
    ("[", 48, 11.0, 2.0),
    ("]", 49, 12.0, 2.0),
    ("\\", 67, 14.0, 2.0),
    ("PgUp", 118, 15.0, 2.0),
    ("Caps", 55, 0.0, 3.0),
    ("A", 56, 2.0, 3.0),
    ("S", 57, 3.0, 3.0),
    ("D", 58, 4.0, 3.0),
    ("F", 59, 5.0, 3.0),
    ("G", 60, 6.0, 3.0),
    ("H", 61, 7.0, 3.0),
    ("J", 62, 8.0, 3.0),
    ("K", 63, 9.0, 3.0),
    ("L", 64, 10.0, 3.0),
    (";", 65, 11.0, 3.0),
    ("'", 66, 12.0, 3.0),
    ("Enter", 85, 14.0, 3.0),
    ("PgDn", 121, 15.0, 3.0),
    ("Shift", 73, 0.0, 4.0),
    ("Z", 74, 2.0, 4.0),
    ("X", 75, 3.0, 4.0),
    ("C", 76, 4.0, 4.0),
    ("V", 77, 5.0, 4.0),
    ("B", 78, 6.0, 4.0),
    ("N", 79, 7.0, 4.0),
    ("M", 80, 8.0, 4.0),
    (",", 81, 9.0, 4.0),
    (".", 82, 10.0, 4.0),
    ("/", 83, 11.0, 4.0),
    ("Shift R", 84, 14.0, 4.0),
    ("Up", 101, 16.0, 4.0),
    ("Ctrl", 91, 0.0, 5.0),
    ("Win", 92, 1.0, 5.0),
    ("Alt", 93, 3.0, 5.0),
    ("Space", 94, 6.0, 5.0),
    ("Alt R", 95, 10.0, 5.0),
    ("Fn", 96, 12.0, 5.0),
    ("Ctrl R", 98, 14.0, 5.0),
    ("Left", 99, 15.0, 5.0),
    ("Down", 100, 16.0, 5.0),
    ("Right", 102, 17.0, 5.0),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("AK820: {err}"))
}

fn command(id: u8, value: u8) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = 0x04;
    report[2] = id;
    report[9] = value;
    report
}

fn feature(payload: &[u8]) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1..1 + payload.len()].copy_from_slice(payload);
    report
}

fn user_light() -> [u8; REPORT] {
    let mut payload = [0u8; 64];
    payload[0] = 0x80;
    payload[9] = 5;
    payload[14] = 0xAA;
    payload[15] = 0x55;
    feature(&payload)
}

pub(crate) fn color_bank(colors: &[Color]) -> [u8; BANK] {
    let mut bank = [0u8; BANK];
    for (slot, entry) in bank.chunks_exact_mut(4).enumerate() {
        entry[0] = slot as u8;
    }
    for (&(_, index, _, _), color) in KEYS.iter().zip(colors) {
        let at = usize::from(index) * 4;
        bank[at + 1..at + 4].copy_from_slice(&[color.r, color.g, color.b]);
    }
    bank[BANK - 2..].copy_from_slice(&[0xAA, 0x55]);
    bank
}

fn acknowledged(reply: &[u8; REPORT], id: u8) -> bool {
    reply[1] == 0x04 && reply[2] == id && reply[4] == 0x01
}

fn exchange(device: &HidDevice, report: &[u8; REPORT]) -> Result<[u8; REPORT], DeviceError> {
    thread::sleep(WRITE_DELAY);
    device.send_feature_report(report).map_err(io)?;
    thread::sleep(READ_DELAY);
    let mut reply = [0u8; REPORT];
    device.get_feature_report(&mut reply).map_err(io)?;
    Ok(reply)
}

fn expect(device: &HidDevice, id: u8, value: u8) -> Result<(), DeviceError> {
    let reply = exchange(device, &command(id, value))?;
    if acknowledged(&reply, id) {
        Ok(())
    } else {
        Err(io(format!(
            "command {id:02X} was rejected with status {:02X}",
            reply[4]
        )))
    }
}

fn start(device: &HidDevice, flag: u8) -> Result<(), DeviceError> {
    for _ in 0..5 {
        let reply = exchange(device, &command(START, flag))?;
        let busy = reply[1..].iter().all(|b| *b == 0) || reply[4] == 0xFF;
        if acknowledged(&reply, START) || !busy {
            return Ok(());
        }
        thread::sleep(BUSY_RETRY);
    }
    Err(DeviceError::TransientIo("AK820: keyboard is busy".into()))
}

/// Run one session. Finish is sent after a failure too, or the keyboard stops responding.
fn session(device: &HidDevice, flag: u8, id: u8, data: &[u8]) -> Result<(), DeviceError> {
    let result = start(device, flag).and_then(|()| {
        expect(device, id, (data.len() / 64) as u8)?;
        for chunk in data.chunks(64) {
            exchange(device, &feature(chunk))?;
        }
        expect(device, COMMIT, 0)
    });
    let finish = expect(device, FINISH, flag);
    result.and(finish)
}

fn enter_user_light(device: &HidDevice) -> Result<(), DeviceError> {
    session(device, SETTINGS, LIGHTING, &user_light()[1..])
}

fn positions() -> Vec<Point2D> {
    let (min_x, max_x) = KEYS.iter().fold((f32::MAX, f32::MIN), |(lo, hi), key| {
        (lo.min(key.2), hi.max(key.2))
    });
    let (min_y, max_y) = KEYS.iter().fold((f32::MAX, f32::MIN), |(lo, hi), key| {
        (lo.min(key.3), hi.max(key.3))
    });
    let span = (max_x - min_x).max(1.0);
    KEYS.iter()
        .map(|&(_, _, x, y)| Point2D {
            x: (x - min_x) / span - 0.5,
            y: (y - (min_y + max_y) / 2.0) / span,
        })
        .collect()
}

pub struct Ak820 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    per_key: bool,
    last: Option<Vec<Color>>,
    positions: Vec<Point2D>,
}

impl Ak820 {
    pub fn open(api: &HidApi) -> Result<Option<Self>, DeviceError> {
        let Some(info) = api.device_list().find(|info| {
            info.vendor_id() == VID
                && info.product_id() == PID
                && info.interface_number() == 3
                && info.usage_page() == 0xFF13
                && info.usage() == 1
                && info
                    .product_string()
                    .is_some_and(|name| name.to_ascii_uppercase().contains("AK820"))
        }) else {
            return Ok(None);
        };
        let device = api.open_path(info.path()).map_err(io)?;
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "ak820-8009".into(),
                vendor: "Ajazz".into(),
                model: "AK820".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    index: 0,
                    hardware_label: "Per-Key Matrix".into(),
                    default_led_count: KEYS.len(),
                    max_led_count: KEYS.len(),
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            per_key: false,
            last: None,
            positions: positions(),
        }))
    }
}

impl RgbDevice for Ak820 {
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

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() < KEYS.len() {
            return Err(io("frame is shorter than the key map"));
        }
        if self.last.as_deref() == Some(&colors[..KEYS.len()]) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        if !self.per_key {
            enter_user_light(&device)?;
            self.per_key = true;
        }
        session(&device, 0, COLOR_BANK, &color_bank(colors))?;
        drop(device);
        self.last = Some(colors[..KEYS.len()].to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_bank_places_keys_at_their_index() {
        let header = command(COLOR_BANK, 9);
        assert_eq!(&header[..10], &[0x00, 0x04, 0x23, 0, 0, 0, 0, 0, 0, 9]);
        let mut colors = vec![Color::BLACK; KEYS.len()];
        colors[0] = Color::new(0xFF, 0, 0);
        colors[1] = Color::new(0, 0xFF, 0);
        let w = KEYS.iter().position(|k| k.0 == "W").unwrap();
        colors[w] = Color::new(0, 0, 0xFF);
        let bank = color_bank(&colors);
        assert_eq!(&bank[..12], &[0, 0, 0, 0, 1, 0xFF, 0, 0, 2, 0, 0xFF, 0]);
        assert_eq!(&bank[39 * 4..40 * 4], &[39, 0, 0, 0xFF]);
        assert_eq!(&bank[121 * 4..122 * 4], &[121, 0, 0, 0]);
        assert_eq!(&bank[BANK - 2..], &[0xAA, 0x55]);
        assert_eq!(BANK / 64, 9);
        assert_eq!(KEYS.len(), 81);
        let mut indexes: Vec<u8> = KEYS.iter().map(|key| key.1).collect();
        indexes.sort_unstable();
        indexes.dedup();
        assert_eq!(indexes.len(), KEYS.len());
    }

    #[test]
    fn user_light_block_selects_per_key_mode() {
        let block = user_light();
        assert_eq!(block[1], 0x80);
        assert_eq!(block[10], 5);
        assert_eq!(&block[15..17], &[0xAA, 0x55]);
    }

    #[test]
    fn acknowledgement_needs_the_echoed_command_and_status_one() {
        let mut reply = [0u8; REPORT];
        reply[1..5].copy_from_slice(&[0x04, COMMIT, 0, 0x01]);
        assert!(acknowledged(&reply, COMMIT));
        assert!(!acknowledged(&reply, FINISH));
        reply[4] = 0xFF;
        assert!(!acknowledged(&reply, COMMIT));
    }
}
