//! Thermaltake Poseidon Z RGB keyboard.
//!
//! Reports follow OpenRGB `ThermaltakePoseidonZRGBController` (GPL-2.0-or-later).
//! Direct color is two 264-byte feature reports. Both start `07 0E 01`. The
//! first report uses channel `01` and stores red at the key slot and green
//! 128 bytes later. The second report uses channel `02` and stores blue at
//! the key slot. The two reports are 5 ms apart. OpenRGB LED updates send
//! these reports when Direct is the active mode, which is the first mode.
//! Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectPoseidonZRGBControllers";

const LEDS: usize = 104;
const REPORT: usize = 264;
const ROWS: usize = 6;
const COLS: usize = 23;

const KEYS: [u8; LEDS] = [
    0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x15, 0x16, 0x17, 0x18,
    0x19, 0x1A, 0x1B, 0x1D, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x26, 0x27, 0x28, 0x29, 0x2A,
    0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B,
    0x3C, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4E,
    0x4F, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A, 0x5B, 0x5C, 0x5D, 0x5E,
    0x5F, 0x60, 0x61, 0x62, 0x63, 0x64, 0x66, 0x67, 0x68, 0x69, 0x6A, 0x6C, 0x6D, 0x6F, 0x70, 0x72,
    0x73, 0x75, 0x76, 0x77, 0x78, 0x7C, 0x80, 0x81,
];

const MATRIX: [[i16; COLS]; ROWS] = [
    [
        0, -1, 8, 15, 22, 29, -1, 37, 44, 51, 58, -1, 65, 73, 81, 88, 94, 100, 102, -1, -1, -1, -1,
    ],
    [
        1, 9, 16, 23, 30, 38, 45, 52, 59, 66, 74, -1, 82, 89, 103, -1, 7, 21, 36, 50, 64, 80, 93,
    ],
    [
        2, -1, 10, 17, 24, 31, -1, 39, 46, 53, 60, 67, 75, 83, 90, 95, 14, 28, 43, 57, 72, 87, 86,
    ],
    [
        3, -1, 11, 18, 25, 32, -1, 40, 47, 54, 61, 68, 76, 84, 96, -1, -1, -1, -1, 35, 99, 63, -1,
    ],
    [
        4, -1, 26, 33, 41, 48, -1, 55, -1, 62, 69, 77, 85, 91, 101, -1, -1, 27, -1, 42, 49, 71, 98,
    ],
    [
        5, 12, 19, -1, -1, -1, -1, 34, -1, -1, -1, -1, 70, 78, 92, 97, 6, 13, 20, 56, -1, 79, -1,
    ],
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Poseidon Z RGB: {err}"))
}

fn direct_reports(colors: &[Color]) -> ([u8; REPORT], [u8; REPORT]) {
    let mut red_green = [0u8; REPORT];
    let mut blue = [0u8; REPORT];
    red_green[0] = 0x07;
    red_green[1] = 0x0E;
    red_green[2] = 0x01;
    red_green[3] = 0x01;
    blue[0] = 0x07;
    blue[1] = 0x0E;
    blue[2] = 0x01;
    blue[3] = 0x02;
    for (index, color) in colors.iter().enumerate().take(LEDS) {
        let slot = usize::from(KEYS[index]);
        red_green[slot] = color.r;
        red_green[slot + 128] = color.g;
        blue[slot] = color.b;
    }
    (red_green, blue)
}

fn positions() -> Vec<Point2D> {
    let mut out = vec![Point2D { x: 0.0, y: 0.0 }; LEDS];
    for (row, cells) in MATRIX.iter().enumerate() {
        for (col, led) in cells.iter().enumerate() {
            if *led >= 0 {
                out[*led as usize] = Point2D {
                    x: col as f32 / (COLS - 1) as f32,
                    y: row as f32 / (ROWS - 1) as f32,
                };
            }
        }
    }
    out
}

pub struct PoseidonZ {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl PoseidonZ {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 1 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "thermaltake-poseidon-z-rgb".into(),
                vendor: "Thermaltake".into(),
                model: "Thermaltake Poseidon Z RGB".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Keyboard".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            positions: positions(),
        })
    }
}

impl RgbDevice for PoseidonZ {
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
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let (red_green, blue) = direct_reports(colors);
        let device = self.device.lock().map_err(io)?;
        device.send_feature_report(&red_green).map_err(io)?;
        thread::sleep(Duration::from_millis(5));
        device.send_feature_report(&blue).map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_reports_match_openrgb() {
        let mut colors = vec![Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        let (red_green, blue) = direct_reports(&colors);
        assert_eq!(&red_green[..4], &[0x07, 0x0E, 0x01, 0x01]);
        assert_eq!(&blue[..4], &[0x07, 0x0E, 0x01, 0x02]);
        let slot = usize::from(KEYS[0]);
        assert_eq!(red_green[slot], 1);
        assert_eq!(red_green[slot + 128], 2);
        assert_eq!(blue[slot], 3);
        assert_eq!(positions().len(), LEDS);
        let mut seen = [false; LEDS];
        for row in MATRIX {
            for led in row {
                if led >= 0 {
                    assert!(!seen[led as usize]);
                    seen[led as usize] = true;
                }
            }
        }
        assert!(seen.iter().all(|found| *found));
    }

    #[test]
    fn the_catalog_row_is_the_poseidon() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x264A);
        assert_eq!(found[0].1, 0x3006);
        assert_eq!(found[0].2, 1);
    }
}
