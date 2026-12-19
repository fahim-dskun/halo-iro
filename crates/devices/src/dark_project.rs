//! Dark Project KD3B V2 keyboard.
//!
//! Reports follow OpenRGB `DarkProjectKeyboardController` (GPL-2.0-or-later).
//! Direct color is two 256-byte writes. The first starts `08 07 00 00 00`
//! and places red at byte 5 and green at byte 107, using the OpenRGB key
//! offset. The second starts `08 07 00 01 00` and places blue at byte 5.
//! The keyboard has 87 keys. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectDarkProjectKeyboardControllers";

const LEDS: usize = 87;
const WIDTH: usize = 18;
const HEIGHT: usize = 6;
const NA: u16 = 0xFFFF;

const KEYS: [u8; LEDS] = [
    5, 11, 17, 23, 29, 35, 41, 47, 53, 59, 65, 71, 77, 83, 89, 95, 0, 6, 12, 18, 24, 30, 36, 42,
    48, 54, 60, 66, 72, 78, 84, 90, 96, 1, 7, 13, 19, 25, 31, 37, 43, 49, 55, 61, 67, 73, 79, 85,
    91, 97, 2, 8, 14, 20, 26, 32, 38, 44, 50, 56, 62, 68, 80, 3, 15, 21, 27, 33, 39, 45, 51, 57,
    63, 69, 81, 93, 4, 10, 16, 34, 52, 58, 64, 76, 88, 94, 100,
];

const MATRIX: [u16; WIDTH * HEIGHT] = [
    0, NA, 1, 2, 3, 4, 5, 6, 7, 8, NA, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
    24, 25, 26, 27, 28, 29, NA, 30, 31, 32, 33, NA, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45,
    46, 47, 48, 49, 50, NA, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, NA, 62, NA, NA, NA, 63, NA,
    64, 65, 66, 67, 68, 69, 70, 71, 72, 73, NA, 74, NA, NA, 75, NA, 76, 77, 78, NA, NA, NA, 79, NA,
    NA, NA, 80, 81, NA, 82, 83, 84, 85, 86,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Dark Project KD3B V2: {err}"))
}

fn packets(colors: &[Color]) -> ([u8; 256], [u8; 256]) {
    let mut red_green = [0u8; 256];
    red_green[..5].copy_from_slice(&[0x08, 0x07, 0x00, 0x00, 0x00]);
    let mut blue = [0u8; 256];
    blue[..5].copy_from_slice(&[0x08, 0x07, 0x00, 0x01, 0x00]);
    for (index, color) in colors.iter().enumerate() {
        let offset = usize::from(KEYS[index]);
        red_green[5 + offset] = color.r;
        red_green[107 + offset] = color.g;
        blue[5 + offset] = color.b;
    }
    (red_green, blue)
}

fn positions() -> Vec<Point2D> {
    let mut out = vec![Point2D { x: 0.0, y: 0.0 }; LEDS];
    for (cell, led) in MATRIX.iter().enumerate() {
        if *led == NA {
            continue;
        }
        out[usize::from(*led)] = Point2D {
            x: (cell % WIDTH) as f32 / (WIDTH - 1) as f32,
            y: (cell / WIDTH) as f32 / (HEIGHT - 1) as f32,
        };
    }
    out
}

pub struct DarkProject {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl DarkProject {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "dark-project-kd3b-v2".into(),
                vendor: "Dark Project".into(),
                model: "Dark Project KD3B V2".into(),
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

impl RgbDevice for DarkProject {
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
        let (red_green, blue) = packets(colors);
        let device = self.device.lock().map_err(io)?;
        device.write(&red_green).map_err(io)?;
        device.write(&blue).map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        let mut colors = [Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        colors[16] = Color::new(4, 5, 6);
        let (red_green, blue) = packets(&colors);
        assert_eq!(&red_green[..5], &[0x08, 0x07, 0x00, 0x00, 0x00]);
        assert_eq!(red_green[5 + 5], 1);
        assert_eq!(red_green[107 + 5], 2);
        assert_eq!(blue[5 + 5], 3);
        assert_eq!(&blue[..5], &[0x08, 0x07, 0x00, 0x01, 0x00]);
        assert_eq!(KEYS[16], 0);
        assert_eq!(red_green[5], 4);
        assert_eq!(positions().len(), LEDS);
        assert_eq!(MATRIX.iter().filter(|led| **led != NA).count(), LEDS);
    }

    #[test]
    fn the_catalog_row_is_the_kd3b() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x195D, 0x2061, 2, 0xFFC2, 0x0004, "Dark Project KD3B V2")
        );
    }
}
