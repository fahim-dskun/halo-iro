//! Lenovo Legion K500 keyboard.
//!
//! Reports follow OpenRGB `LenovoK500Controller` (GPL-2.0-or-later).
//! A 9-byte feature report `00 14 00 5A` starts the update. The mode
//! packet is 65 bytes: report id `00`, magic `01`, mode, brightness,
//! and speed. Custom mode is `06`. Brightness defaults to `02` and
//! speed to `03`. The palette starts at byte `11`. Custom mode stores
//! one RGB color there and a 104-key bitmask at byte `31`. OpenRGB
//! paints every non-black key with the first changed non-black color,
//! because the keyboard has one custom color. The keyboard saves the
//! frame, so an unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectLenovoLegionK500Controllers";

const LEDS: usize = 104;
const NA: u8 = 0xFF;
const MATRIX: [[u8; 23]; 6] = [
    [
        0, NA, 1, 2, 3, 4, NA, 5, 6, 7, 8, NA, 9, 10, 11, 12, NA, 13, 14, 15, NA, NA, NA,
    ],
    [
        16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, NA, 30, 31, 32, NA, 33, 34, 35, 36,
    ],
    [
        37, NA, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, NA, 54, 55, 56, 57,
    ],
    [
        58, NA, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, NA, NA, NA, NA, NA, 71, 72, 73, NA,
    ],
    [
        74, NA, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, NA, NA, NA, 86, NA, NA, 87, 88, 89, 90,
    ],
    [
        91, 92, 93, NA, NA, NA, 94, NA, NA, NA, NA, 95, 96, 97, 98, 99, 100, 101, NA, 102, NA, 103,
        NA,
    ],
];
const KEYS: [(u8, u8); LEDS] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (0, 4),
    (0, 5),
    (0, 6),
    (0, 7),
    (1, 0),
    (1, 1),
    (1, 2),
    (1, 3),
    (1, 4),
    (1, 5),
    (1, 6),
    (1, 7),
    (2, 0),
    (2, 1),
    (2, 2),
    (2, 3),
    (2, 4),
    (2, 5),
    (2, 6),
    (2, 7),
    (3, 0),
    (3, 1),
    (3, 2),
    (3, 3),
    (3, 4),
    (3, 5),
    (3, 6),
    (3, 7),
    (7, 6),
    (12, 0),
    (12, 5),
    (13, 1),
    (14, 0),
    (4, 0),
    (4, 1),
    (4, 2),
    (4, 3),
    (4, 4),
    (4, 5),
    (4, 6),
    (4, 7),
    (5, 0),
    (5, 1),
    (5, 2),
    (5, 3),
    (5, 4),
    (5, 5),
    (5, 6),
    (5, 7),
    (7, 7),
    (12, 1),
    (12, 6),
    (13, 2),
    (14, 1),
    (6, 0),
    (6, 1),
    (6, 2),
    (6, 3),
    (6, 4),
    (6, 5),
    (6, 6),
    (6, 7),
    (7, 0),
    (7, 1),
    (7, 2),
    (7, 3),
    (7, 4),
    (12, 2),
    (12, 7),
    (13, 3),
    (8, 0),
    (8, 1),
    (8, 2),
    (8, 3),
    (8, 4),
    (8, 5),
    (8, 6),
    (8, 7),
    (9, 0),
    (9, 1),
    (9, 2),
    (9, 3),
    (9, 6),
    (12, 3),
    (13, 0),
    (13, 4),
    (14, 3),
    (10, 0),
    (10, 1),
    (10, 2),
    (10, 5),
    (11, 0),
    (11, 1),
    (11, 2),
    (11, 3),
    (11, 6),
    (11, 7),
    (9, 7),
    (12, 4),
    (13, 5),
];
const PALETTE: [u8; 32] = [
    0xff, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0x00, 0x00, 0xff, 0x00, 0x00, 0x00, 0x00, 0xff, 0x00,
    0xff, 0x00, 0xff, 0x00, 0xff, 0x00, 0xff, 0xff, 0x00, 0x00, 0x00, 0xff, 0xff, 0x00, 0x00, 0x00,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Lenovo Legion K500: {err}"))
}

fn positions() -> Vec<Point2D> {
    let mut points = vec![Point2D { x: 0.0, y: 0.0 }; LEDS];
    for (row, cells) in MATRIX.iter().enumerate() {
        for (col, key) in cells.iter().enumerate() {
            if *key != NA {
                points[*key as usize] = Point2D {
                    x: col as f32 / 22.0,
                    y: row as f32 / 5.0,
                };
            }
        }
    }
    points
}

fn custom_packet(colors: &[Color]) -> [u8; 65] {
    let mut packet = [0u8; 65];
    packet[1] = 0x01;
    packet[2] = 0x06;
    packet[3] = 0x02;
    packet[4] = 0x03;
    packet[0x11..0x11 + PALETTE.len()].copy_from_slice(&PALETTE);
    let chosen = colors
        .iter()
        .copied()
        .find(|color| *color != Color::BLACK)
        .unwrap_or(Color::BLACK);
    for (index, color) in colors.iter().enumerate().take(LEDS) {
        if *color != Color::BLACK {
            let (byte, bit) = KEYS[index];
            packet[0x31 + usize::from(byte)] |= 1 << bit;
        }
    }
    packet[0x11] = chosen.r;
    packet[0x12] = chosen.g;
    packet[0x13] = chosen.b;
    packet
}

pub struct LenovoK500 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
    last: Option<Vec<Color>>,
}

impl LenovoK500 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "lenovo-legion-k500".into(),
                vendor: "Lenovo".into(),
                model: "Lenovo Legion K500".into(),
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
            device: Mutex::new(device),
            positions: positions(),
            last: None,
        })
    }
}

impl RgbDevice for LenovoK500 {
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
        let mut start = [0u8; 9];
        start[1] = 0x14;
        start[3] = 0x5A;
        device.send_feature_report(&start).map_err(io)?;
        device.write(&custom_packet(colors)).map_err(io)?;
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_packet_matches_openrgb() {
        assert_eq!(KEYS.len(), LEDS);
        assert_eq!(positions().len(), LEDS);
        let mut colors = vec![Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        colors[1] = Color::new(9, 9, 9);
        let packet = custom_packet(&colors);
        assert_eq!(&packet[..5], &[0x00, 0x01, 0x06, 0x02, 0x03]);
        assert_eq!(&packet[0x11..0x14], &[1, 2, 3]);
        assert_eq!(packet[0x31] & 0b11, 0b11);
        assert_eq!(packet[0x31 + 2], 0);
    }

    #[test]
    fn the_catalog_row_is_the_k500() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].7),
            (0x17EF, 0x60D5, 3, "Lenovo Legion K500")
        );
    }
}
