//! Keychron K3 V2 optical keyboard.
//!
//! Reports follow OpenRGB `KeychronKeyboardController` (GPL-2.0-or-later).
//! Every packet is a 65-byte feature report with report id `00`. Custom
//! lighting turns customization on with `04 18`, starts an effect write
//! with `04 13` and packet count `12` at byte `08`, then sends five
//! 64-byte pages of four effect slots, three empty pages, nine color
//! pages, and one active-mode page. Each effect slot is 16 bytes and ends
//! with `AA 55`. Color slots are `80 RR GG BB` at the K3 sequence index.
//! The last page is the Off slot with brightness `0F`, because OpenRGB
//! treats custom and off as the same selection while custom is active.
//! The keyboard saves the frame, so an unchanged frame is not written again.
//! This keyboard shares USB id `05AC:024F` with the Valkyrie VK99 on other
//! interfaces. Discovery keeps those interfaces apart.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectKeychronKeyboardControllers";

const NA: u8 = 0xFF;
const WIDTH: usize = 16;
const HEIGHT: usize = 6;
const MATRIX: [[u8; WIDTH]; HEIGHT] = [
    [0, 6, 9, 15, 20, 25, 30, 36, 41, 46, 51, 57, 63, 69, 73, 78],
    [1, 7, 10, 16, 21, 26, 31, 37, 42, 47, 52, 58, 64, 70, NA, 79],
    [
        2, NA, 11, 17, 22, 27, 32, 38, 43, 48, 53, 59, 65, 71, 74, 80,
    ],
    [
        3, NA, 12, 18, 23, 28, 33, 39, 44, 49, 54, 60, 66, NA, 75, 81,
    ],
    [
        4, NA, 13, 19, 24, 29, 34, 40, 45, 50, 55, 61, 67, NA, 76, 82,
    ],
    [5, 8, 14, NA, NA, NA, 35, NA, NA, NA, 56, 62, 68, 72, 77, 83],
];
const SEQUENCE: [u8; 84] = [
    143, 18, 34, 50, 66, 81, 2, 19, 82, 3, 20, 35, 51, 67, 83, 4, 21, 36, 52, 68, 5, 22, 37, 53,
    69, 6, 23, 38, 54, 70, 7, 24, 39, 55, 71, 84, 8, 25, 40, 56, 72, 9, 26, 41, 57, 73, 10, 27, 42,
    58, 74, 11, 28, 43, 59, 75, 85, 12, 29, 44, 60, 76, 86, 13, 30, 45, 61, 77, 87, 14, 31, 46, 88,
    15, 47, 63, 78, 89, 16, 32, 48, 64, 79, 90,
];
const EFFECTS: [(u8, bool, bool); 20] = [
    (0x01, true, false),
    (0x02, true, true),
    (0x03, true, true),
    (0x04, true, true),
    (0x05, true, true),
    (0x06, false, true),
    (0x07, true, true),
    (0x08, false, true),
    (0x09, true, true),
    (0x0A, true, true),
    (0x0B, true, true),
    (0x0C, true, true),
    (0x0D, true, true),
    (0x0E, true, true),
    (0x0F, true, true),
    (0x10, true, true),
    (0x11, true, true),
    (0x12, true, true),
    (0x13, true, true),
    (0x80, false, false),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Keychron keyboard: {err}"))
}

fn led_keys() -> Vec<u8> {
    let mut keys = Vec::new();
    for col in 0..WIDTH {
        for row in MATRIX {
            if row[col] != NA {
                keys.push(row[col]);
            }
        }
    }
    keys
}

fn positions() -> Vec<Point2D> {
    let mut points = Vec::new();
    for col in 0..WIDTH {
        for (row_index, row) in MATRIX.iter().enumerate() {
            if row[col] != NA {
                points.push(Point2D {
                    x: col as f32 / (WIDTH - 1) as f32,
                    y: row_index as f32 / (HEIGHT - 1) as f32,
                });
            }
        }
    }
    points
}

fn feature(payload: &[u8; 64]) -> [u8; 65] {
    let mut report = [0u8; 65];
    report[1..].copy_from_slice(payload);
    report
}

fn command(code: u8) -> [u8; 65] {
    let mut payload = [0u8; 64];
    payload[0] = 0x04;
    payload[1] = code;
    feature(&payload)
}

fn effect_pages() -> [[u8; 65]; 5] {
    let mut pages = [[0u8; 65]; 5];
    for (page_index, page) in pages.iter_mut().enumerate() {
        for slot in 0..4 {
            let (value, has_color, has_speed) = EFFECTS[page_index * 4 + slot];
            let offset = 1 + slot * 16;
            page[offset] = value;
            if has_color {
                page[offset + 1] = 0;
            }
            page[offset + 8] = 0;
            page[offset + 9] = if value == 0x80 { 0 } else { 0x0F };
            let _ = has_speed;
            page[offset + 10] = 0;
            page[offset + 14] = 0xAA;
            page[offset + 15] = 0x55;
        }
    }
    pages
}

fn active_page() -> [u8; 65] {
    let page = effect_pages()[4];
    let mut active = [0u8; 65];
    active[1..17].copy_from_slice(&page[1 + 3 * 16..1 + 4 * 16]);
    active[1 + 9] = 0x0F;
    active
}

fn color_pages(colors: &[Color]) -> [[u8; 65]; 9] {
    let mut bank = [0u8; 576];
    for slot in (0..576).step_by(4) {
        bank[slot] = 0x80;
    }
    for (index, color) in colors.iter().enumerate() {
        let offset = usize::from(SEQUENCE[index]) * 4;
        bank[offset + 1] = color.r;
        bank[offset + 2] = color.g;
        bank[offset + 3] = color.b;
    }
    let mut pages = [[0u8; 65]; 9];
    for (index, page) in pages.iter_mut().enumerate() {
        page[1..].copy_from_slice(&bank[index * 64..(index + 1) * 64]);
    }
    pages
}

fn send(device: &HidDevice, report: &[u8; 65]) -> Result<(), DeviceError> {
    device.send_feature_report(report).map_err(io)?;
    thread::sleep(Duration::from_millis(10));
    Ok(())
}

fn read_back(device: &HidDevice) -> Result<(), DeviceError> {
    let mut reply = [0u8; 65];
    device.get_feature_report(&mut reply).map_err(io)?;
    thread::sleep(Duration::from_millis(10));
    Ok(())
}

pub struct KeychronKeyboard {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    leds: usize,
    positions: Vec<Point2D>,
    last: Option<Vec<Color>>,
}

impl KeychronKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 0 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        let leds = led_keys().len();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "keychron-k3-v2".into(),
                vendor: "Keychron".into(),
                model: "Keychron Gaming Keyboard 1".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Keyboard".into(),
                    default_led_count: leds,
                    max_led_count: leds,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            leds,
            positions: positions(),
            last: None,
        })
    }
}

impl RgbDevice for KeychronKeyboard {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != self.leds {
            return Err(io("unexpected LED count"));
        }
        if self.last.as_deref() == Some(colors) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        send(&device, &command(0x18))?;
        read_back(&device)?;
        let mut start = command(0x13);
        start[1 + 8] = 0x12;
        send(&device, &start)?;
        read_back(&device)?;
        for page in effect_pages() {
            send(&device, &page)?;
        }
        for _ in 0..3 {
            send(&device, &[0u8; 65])?;
        }
        for page in color_pages(colors) {
            send(&device, &page)?;
        }
        send(&device, &active_page())?;
        send(&device, &command(0x02))?;
        read_back(&device)?;
        send(&device, &command(0xF0))?;
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_pages_match_openrgb() {
        let keys = led_keys();
        assert_eq!(keys.len(), 84);
        assert_eq!(SEQUENCE.len(), keys.len());
        assert_eq!(positions().len(), keys.len());
        let start = {
            let mut report = command(0x13);
            report[9] = 0x12;
            report
        };
        assert_eq!(&start[..3], &[0x00, 0x04, 0x13]);
        assert_eq!(start[9], 0x12);
        let pages = effect_pages();
        assert_eq!(
            &pages[0][1..17],
            &[0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0x0F, 0, 0, 0, 0, 0xAA, 0x55]
        );
        let active = active_page();
        assert_eq!(active[1], 0x80);
        assert_eq!(active[10], 0x0F);
        assert_eq!(&active[15..17], &[0xAA, 0x55]);
        let mut colors = vec![Color::BLACK; 84];
        colors[0] = Color::new(1, 2, 3);
        let pages = color_pages(&colors);
        let offset = usize::from(SEQUENCE[0]) * 4;
        let page = offset / 64;
        let slot = offset % 64;
        assert_eq!(&pages[page][1 + slot..1 + slot + 4], &[0x80, 1, 2, 3]);
    }

    #[test]
    fn the_catalog_row_is_the_k3() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (
                0x05AC,
                0x024F,
                0,
                0x0001,
                0x0006,
                "Keychron Gaming Keyboard 1"
            )
        );
    }
}
