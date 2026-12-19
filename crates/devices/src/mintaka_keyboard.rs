//! VSG Mintaka keyboard.
//!
//! Reports follow OpenRGB `MintakaKeyboardController` (GPL-2.0-or-later).
//! Every packet is a 65-byte feature report with report id `00`. Custom
//! lighting turns customization on with `04 18`, starts an effect write
//! with `04 13` and packet count `12` at byte `08`, then sends five
//! 64-byte pages of four effect slots, three empty pages, nine color
//! pages, and one active-mode page. Each effect slot is 16 bytes and ends
//! with `AA 55`. Color slots are `80 RR GG BB` at the Mintaka sequence
//! index. The last page is the Off slot with brightness `0F`, because
//! OpenRGB treats custom and off as the same selection while custom is
//! active. The keyboard saves the frame, so an unchanged frame is not
//! written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectMintakaKeyboardControllers";

const SEQUENCE: [u8; 62] = [
    19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 103, 37, 38, 39, 40, 41, 42, 43, 44, 45,
    46, 47, 48, 49, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 108, 85, 73, 109, 74, 75, 76,
    77, 78, 79, 80, 81, 82, 83, 84, 91, 92, 93, 94, 95, 96, 97, 98,
];
const ROW_LENS: [usize; 5] = [14, 13, 14, 13, 8];
const EFFECTS: [(u8, bool); 20] = [
    (0x01, true),
    (0x02, true),
    (0x03, true),
    (0x04, true),
    (0x05, true),
    (0x06, false),
    (0x07, true),
    (0x08, false),
    (0x09, true),
    (0x0A, true),
    (0x0B, true),
    (0x0C, true),
    (0x0D, true),
    (0x0E, true),
    (0x0F, true),
    (0x10, true),
    (0x11, true),
    (0x12, true),
    (0x13, true),
    (0x80, false),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("VSG Mintaka: {err}"))
}

fn positions() -> Vec<Point2D> {
    let mut points = Vec::with_capacity(SEQUENCE.len());
    for (row, len) in ROW_LENS.iter().enumerate() {
        for col in 0..*len {
            points.push(Point2D {
                x: col as f32 / 13.0,
                y: row as f32 / 4.0,
            });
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
            let (value, has_brightness) = EFFECTS[page_index * 4 + slot];
            let offset = 1 + slot * 16;
            page[offset] = value;
            page[offset + 9] = if value == 0x80 || has_brightness {
                0x0F
            } else {
                0
            };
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

pub struct MintakaKeyboard {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
    last: Option<Vec<Color>>,
}

impl MintakaKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 0 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        let positions = positions();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "vsg-mintaka".into(),
                vendor: "VSG".into(),
                model: "VSG Mintaka".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Keyboard".into(),
                    default_led_count: SEQUENCE.len(),
                    max_led_count: SEQUENCE.len(),
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            positions,
            last: None,
        })
    }
}

impl RgbDevice for MintakaKeyboard {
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
        if colors.len() != SEQUENCE.len() {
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
        assert_eq!(positions().len(), SEQUENCE.len());
        let start = {
            let mut report = command(0x13);
            report[1 + 8] = 0x12;
            report
        };
        assert_eq!(&start[..3], &[0x00, 0x04, 0x13]);
        assert_eq!(start[9], 0x12);
        let pages = effect_pages();
        assert_eq!(pages[0][1], 0x01);
        assert_eq!(pages[0][10], 0x0F);
        assert_eq!(&pages[0][15..17], &[0xAA, 0x55]);
        assert_eq!(pages[4][1 + 3 * 16], 0x80);
        assert_eq!(pages[4][1 + 3 * 16 + 9], 0x0F);
        let active = active_page();
        assert_eq!(active[1], 0x80);
        assert_eq!(active[10], 0x0F);
        let mut colors = vec![Color::BLACK; SEQUENCE.len()];
        colors[0] = Color::new(1, 2, 3);
        let color = color_pages(&colors);
        let bank_offset = usize::from(SEQUENCE[0]) * 4;
        let page = bank_offset / 64;
        let offset = 1 + bank_offset % 64;
        assert_eq!(&color[page][offset..offset + 4], &[0x80, 1, 2, 3]);
        assert_eq!(command(0x18)[2], 0x18);
        assert_eq!(command(0xF0)[2], 0xF0);
    }

    #[test]
    fn the_catalog_row_is_the_mintaka() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x05AC, 0x0256, 0x0000, 0x0001, 0x0006, "VSG Mintaka")
        );
    }
}
