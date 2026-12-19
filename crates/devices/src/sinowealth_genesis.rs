//! Genesis Thor 300 keyboard.
//!
//! Reports follow OpenRGB `SinowealthKeyboard90Controller` (GPL-2.0-or-later).
//! The keyboard has no direct mode. A color write selects custom mode
//! `0x13` at half brightness, then sends one 8-byte feature report per
//! key: `0A 0C 01`, firmware key index, red, green, blue. The frame ends
//! with the commit report for key `0x89`. Mode select is two reports:
//! `0A 03 01`, then `0A 0A` mode, brightness, speed `0x02`, and rainbow
//! `0x07`. The keyboard saves the frame, so an unchanged frame is not
//! written again. OpenRGB starts in Off; the port selects custom on a
//! channel write so the keys show.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectSinowealthGenesisKeyboard";

const LEDS: usize = 104;

const KEYS: [u8; LEDS] = [
    0x01, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0F, 0x10, 0x11, 0x12,
    0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x26, 0x27, 0x28,
    0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39,
    0x3A, 0x3B, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x46, 0x47, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D,
    0x4E, 0x4F, 0x50, 0x51, 0x52, 0x54, 0x58, 0x59, 0x5A, 0x44, 0x5D, 0x5F, 0x60, 0x61, 0x62, 0x63,
    0x64, 0x65, 0x66, 0x67, 0x68, 0x6B, 0x6D, 0x6F, 0x70, 0x71, 0x74, 0x75, 0x76, 0x79, 0x7C, 0x7D,
    0x7E, 0x80, 0x83, 0x84, 0x85, 0x86, 0x88, 0x72,
];

const MATRIX: [[i16; 23]; 6] = [
    [
        0, -1, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, -1, 13, 14, 15, -1, -1, -1, -1, -1,
    ],
    [
        16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, -1, 30, 31, 32, -1, 33, 34, 35, 36,
    ],
    [
        37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, -1, -1, 50, 51, 52, -1, 53, 54, 55, -1,
    ],
    [
        56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, -1, -1, -1, -1, -1, 70, 71, 72, 73,
    ],
    [
        74, -1, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, -1, 85, -1, -1, 86, -1, -1, 87, 88, 89, -1,
    ],
    [
        90, 91, 92, -1, -1, -1, 93, -1, -1, -1, 94, 95, 96, 97, -1, 98, 99, 100, -1, 101, -1, 102,
        103,
    ],
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Genesis Thor 300: {err}"))
}

fn feature(cmd: u8, args: [u8; 5]) -> [u8; 8] {
    [0x0A, cmd, args[0], args[1], args[2], args[3], args[4], 0x00]
}

fn mode_reports() -> [[u8; 8]; 2] {
    [
        feature(0x03, [0x01, 0x00, 0x00, 0x00, 0x00]),
        feature(0x0A, [0x13, 0x02, 0x02, 0x07, 0x00]),
    ]
}

fn key_report(key: u8, color: Color) -> [u8; 8] {
    feature(0x0C, [0x01, key, color.r, color.g, color.b])
}

fn commit_report() -> [u8; 8] {
    key_report(0x89, Color::BLACK)
}

fn positions() -> Vec<Point2D> {
    let mut points = vec![Point2D { x: 0.0, y: 0.0 }; LEDS];
    for (row, cells) in MATRIX.iter().enumerate() {
        for (column, cell) in cells.iter().enumerate() {
            if *cell >= 0 {
                points[*cell as usize] = Point2D {
                    x: column as f32 / 22.0,
                    y: row as f32 / 5.0,
                };
            }
        }
    }
    points
}

pub struct SinowealthGenesis {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
    last: Option<Vec<Color>>,
}

impl SinowealthGenesis {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 1 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "genesis-thor-300".into(),
                vendor: "Genesis".into(),
                model: "Genesis Thor 300".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Keyboard".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: positions(),
            device: Mutex::new(device),
            last: None,
        })
    }
}

impl RgbDevice for SinowealthGenesis {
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
        if self.last.as_deref() == Some(colors) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        for report in mode_reports() {
            device.send_feature_report(&report).map_err(io)?;
        }
        for (key, color) in KEYS.iter().zip(colors) {
            device
                .send_feature_report(&key_report(*key, *color))
                .map_err(io)?;
        }
        device.send_feature_report(&commit_report()).map_err(io)?;
        drop(device);
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_reports_match_openrgb() {
        let modes = mode_reports();
        assert_eq!(modes[0], [0x0A, 0x03, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(modes[1], [0x0A, 0x0A, 0x13, 0x02, 0x02, 0x07, 0x00, 0x00]);
        assert_eq!(
            key_report(0x01, Color::new(1, 2, 3)),
            [0x0A, 0x0C, 0x01, 0x01, 1, 2, 3, 0x00]
        );
        assert_eq!(
            commit_report(),
            [0x0A, 0x0C, 0x01, 0x89, 0x00, 0x00, 0x00, 0x00]
        );
        assert_eq!(KEYS.len(), LEDS);
        assert_eq!(positions().len(), LEDS);
        let mut seen = [false; LEDS];
        for row in MATRIX {
            for cell in row {
                if cell >= 0 {
                    seen[cell as usize] = true;
                }
            }
        }
        assert!(seen.iter().all(|present| *present));
    }

    #[test]
    fn the_catalog_row_is_the_thor_300() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x258A);
        assert_eq!(found[0].1, 0x0090);
        assert_eq!(found[0].2, 1);
    }
}
