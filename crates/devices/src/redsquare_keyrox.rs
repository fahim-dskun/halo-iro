//! Red Square Keyrox TKL and Keyrox TKL V2.
//!
//! Reports follow OpenRGB `RedSquareKeyroxController` (GPL-2.0-or-later).
//! Direct color is custom mode `0x0C`. Each command is a 521-byte feature
//! report with a leading report id of 0, then a 10 ms pause. The mode packet
//! is `01` at byte 4, `04` at byte 6, and the mode at byte 8. The color packet
//! is `B0 01 07` at bytes 4 through 6. Each LED is four bytes at
//! `7 + sequence[i] * 4`. Red, green, blue, and brightness occupy the next
//! four bytes. The first byte of a slot is left alone, so a previous slot's
//! brightness can remain there.
//! Brightness is `0xFF`. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectRedSquareKeyroxTKL";

const PACKET: usize = 520;
const REPORT: usize = PACKET + 1;
const WIDTH: usize = 18;
const HEIGHT: usize = 6;
const LEDS: usize = 87;
const CUSTOM: u8 = 0x0C;
const BRIGHTNESS: u8 = 0xFF;
const PAUSE: Duration = Duration::from_millis(10);

/// Matrix cells in LED order. `None` is an empty key.
const MATRIX: [Option<u8>; WIDTH * HEIGHT] = [
    Some(0),
    None,
    Some(1),
    Some(2),
    Some(3),
    Some(4),
    Some(5),
    Some(6),
    Some(7),
    Some(8),
    None,
    Some(9),
    Some(10),
    Some(11),
    Some(12),
    Some(13),
    Some(14),
    Some(15),
    Some(16),
    Some(17),
    Some(18),
    Some(19),
    Some(20),
    Some(21),
    Some(22),
    Some(23),
    Some(24),
    Some(25),
    Some(26),
    Some(27),
    Some(28),
    Some(29),
    None,
    Some(30),
    Some(31),
    Some(32),
    Some(33),
    None,
    Some(34),
    Some(35),
    Some(36),
    Some(37),
    Some(38),
    Some(39),
    Some(40),
    Some(41),
    Some(42),
    Some(43),
    Some(44),
    Some(45),
    Some(46),
    Some(47),
    Some(48),
    Some(49),
    Some(50),
    None,
    Some(51),
    Some(52),
    Some(53),
    Some(54),
    Some(55),
    Some(56),
    Some(57),
    Some(58),
    Some(59),
    Some(60),
    Some(61),
    None,
    Some(62),
    None,
    None,
    None,
    Some(63),
    None,
    Some(64),
    Some(65),
    Some(66),
    Some(67),
    Some(68),
    Some(69),
    Some(70),
    Some(71),
    Some(72),
    Some(73),
    None,
    Some(74),
    None,
    None,
    Some(75),
    None,
    Some(76),
    Some(77),
    Some(78),
    None,
    None,
    None,
    Some(79),
    None,
    None,
    None,
    Some(80),
    Some(81),
    None,
    Some(82),
    Some(83),
    Some(84),
    Some(85),
    Some(86),
];

/// Buffer slot for each LED, in the same order as the matrix scan.
const SEQUENCE: [u8; LEDS] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 70, 51, 52, 53,
    58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 50, 75, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86,
    88, 89, 94, 95, 96, 98, 100, 101, 102, 103, 104, 105, 106,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Red Square Keyrox: {err}"))
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x1511 => Some("Red Square Keyrox TKL"),
        0x2511 => Some("Red Square Keyrox TKL V2"),
        _ => None,
    }
}

fn feature(payload: &[u8; PACKET]) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1..].copy_from_slice(payload);
    report
}

fn mode_payload() -> [u8; PACKET] {
    let mut payload = [0u8; PACKET];
    payload[4] = 0x01;
    payload[6] = 0x04;
    payload[8] = CUSTOM;
    payload
}

fn color_payload(colors: &[Color]) -> [u8; PACKET] {
    let mut payload = [0u8; PACKET];
    payload[4] = 0xB0;
    payload[5] = 0x01;
    payload[6] = 0x07;
    for (index, color) in colors.iter().take(LEDS).enumerate() {
        let offset = 7 + usize::from(SEQUENCE[index]) * 4;
        payload[offset + 1] = color.r;
        payload[offset + 2] = color.g;
        payload[offset + 3] = color.b;
        payload[offset + 4] = BRIGHTNESS;
    }
    payload
}

fn positions() -> Vec<Point2D> {
    let mut out = vec![Point2D { x: 0.0, y: 0.0 }; LEDS];
    for (cell, slot) in MATRIX.iter().enumerate() {
        let Some(led) = slot else {
            continue;
        };
        let col = cell % WIDTH;
        let row = cell / WIDTH;
        out[usize::from(*led)] = Point2D {
            x: col as f32 / (WIDTH - 1) as f32,
            y: row as f32 / (HEIGHT - 1) as f32,
        };
    }
    out
}

fn send(device: &HidDevice, payload: &[u8; PACKET]) -> Result<(), DeviceError> {
    device.send_feature_report(&feature(payload)).map_err(io)?;
    thread::sleep(PAUSE);
    Ok(())
}

pub struct RedSquareKeyrox {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl RedSquareKeyrox {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let model = model_name(info.product_id()).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        send(&device, &mode_payload())?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("redsquare-keyrox-{:04x}", info.product_id()),
                vendor: "Red Square".into(),
                model: model.into(),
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

impl RgbDevice for RedSquareKeyrox {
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
        let device = self.device.lock().map_err(io)?;
        send(&device, &color_payload(colors))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_mode_and_color_slots_match_openrgb() {
        let mode = feature(&mode_payload());
        assert_eq!(mode.len(), 521);
        assert_eq!(&mode[..10], &[0, 0, 0, 0, 0, 0x01, 0, 0x04, 0, 0x0C]);

        let mut colors = vec![Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        colors[46] = Color::new(4, 5, 6);
        colors[86] = Color::new(7, 8, 9);
        let report = feature(&color_payload(&colors));
        assert_eq!(&report[5..8], &[0xB0, 0x01, 0x07]);
        // LED 0 uses slot 0. Slot 0 has no previous brightness, so the leading byte stays 0.
        assert_eq!(&report[8..13], &[0, 1, 2, 3, 0xFF]);
        // LED 46 uses slot 70. Slot 69 writes brightness into that slot's first byte.
        let slot70 = 1 + 7 + 70 * 4;
        assert_eq!(&report[slot70..slot70 + 5], &[0xFF, 4, 5, 6, 0xFF]);
        // LED 86 uses slot 106. Slot 105 writes brightness into that slot's first byte.
        let slot106 = 1 + 7 + 106 * 4;
        assert_eq!(&report[slot106..slot106 + 5], &[0xFF, 7, 8, 9, 0xFF]);
    }

    #[test]
    fn every_catalog_row_maps_and_positions_cover_each_led() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in found {
            assert_eq!(row.0, 0x1A2C);
            assert_eq!(row.2, 3);
            assert_eq!(row.4, 0xFF00);
            assert_eq!(row.5, 2);
            assert_eq!(model_name(row.1 as u16), Some(row.7));
        }
        let placed = positions();
        assert_eq!(placed.len(), LEDS);
        assert_eq!(SEQUENCE.len(), LEDS);
        assert_eq!(MATRIX.iter().filter(|cell| cell.is_some()).count(), LEDS);
        assert_eq!(placed[0], Point2D { x: 0.0, y: 0.0 });
        assert_eq!(placed[86], Point2D { x: 1.0, y: 1.0 });
    }
}
