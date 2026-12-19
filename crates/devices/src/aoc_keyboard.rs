//! AOC GK500 keyboard.
//!
//! Reports follow OpenRGB `AOCKeyboardController` (GPL-2.0-or-later). Direct
//! color is custom mode. A mode change starts with the 64-byte write `09 21`,
//! then a 117-byte feature report `14 01` whose mode byte is `09`. The color,
//! random flag, direction, speed, and brightness sit at `7 + 9 * mode`. The
//! checksum starts at `0x4A9E` and adds the first 115 bytes. The sequence ends
//! with the write `09 22`. Each color frame uses the same start and end writes
//! around a 361-byte feature report `20`. Red, green, and blue are three
//! planes of 120 bytes. OpenRGB places each key at the layout value from
//! `aoc_keyboard_offset_values`. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectAOCKeyboardControllers";

const LEDS: usize = 104;
const SLOTS: usize = 120;
const CUSTOM: u8 = 0x09;
const BRIGHTNESS: u8 = 0x03;
const PAUSE: Duration = Duration::from_millis(5);
const MODE_END: Duration = Duration::from_millis(10);

/// Row, column, and OpenRGB layout value for each LED, in LED order.
const KEYS: [(u8, u8, u8); LEDS] = [
    (0, 0, 90),
    (0, 2, 92),
    (0, 3, 77),
    (0, 4, 63),
    (0, 5, 79),
    (0, 6, 94),
    (0, 7, 81),
    (0, 8, 96),
    (0, 9, 82),
    (0, 10, 83),
    (0, 11, 98),
    (0, 12, 40),
    (0, 13, 55),
    (0, 14, 85),
    (0, 15, 100),
    (0, 16, 104),
    (1, 0, 75),
    (1, 1, 76),
    (1, 2, 91),
    (1, 3, 62),
    (1, 4, 48),
    (1, 5, 64),
    (1, 6, 50),
    (1, 7, 65),
    (1, 8, 66),
    (1, 9, 67),
    (1, 10, 97),
    (1, 11, 68),
    (1, 12, 84),
    (1, 13, 70),
    (1, 14, 59),
    (1, 15, 74),
    (1, 16, 89),
    (1, 17, 58),
    (1, 18, 73),
    (1, 19, 88),
    (1, 20, 103),
    (2, 0, 60),
    (2, 1, 61),
    (2, 2, 47),
    (2, 3, 78),
    (2, 4, 33),
    (2, 5, 49),
    (2, 6, 35),
    (2, 7, 80),
    (2, 8, 51),
    (2, 9, 52),
    (2, 10, 53),
    (2, 11, 69),
    (2, 12, 99),
    (2, 13, 25),
    (2, 14, 44),
    (2, 15, 29),
    (2, 16, 14),
    (2, 17, 43),
    (2, 18, 28),
    (2, 19, 13),
    (2, 20, 102),
    (3, 0, 45),
    (3, 1, 46),
    (3, 2, 32),
    (3, 3, 93),
    (3, 4, 18),
    (3, 5, 34),
    (3, 6, 20),
    (3, 7, 95),
    (3, 8, 36),
    (3, 9, 37),
    (3, 10, 38),
    (3, 11, 54),
    (3, 13, 10),
    (3, 17, 57),
    (3, 18, 72),
    (3, 19, 87),
    (4, 0, 30),
    (4, 2, 31),
    (4, 3, 17),
    (4, 4, 2),
    (4, 5, 3),
    (4, 6, 19),
    (4, 7, 5),
    (4, 8, 6),
    (4, 9, 21),
    (4, 10, 22),
    (4, 11, 23),
    (4, 13, 39),
    (4, 15, 11),
    (4, 17, 42),
    (4, 18, 27),
    (4, 19, 12),
    (4, 20, 101),
    (5, 0, 15),
    (5, 1, 0),
    (5, 2, 1),
    (5, 6, 4),
    (5, 10, 7),
    (5, 11, 8),
    (5, 12, 24),
    (5, 13, 9),
    (5, 14, 26),
    (5, 15, 41),
    (5, 16, 56),
    (5, 18, 71),
    (5, 19, 86),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("AOC keyboard: {err}"))
}

fn command(code: u8) -> [u8; 65] {
    let mut report = [0u8; 65];
    report[1] = 0x09;
    report[2] = code;
    report
}

fn mode_report(color: Color) -> [u8; 117] {
    let mut report = [0u8; 117];
    report[0] = 0x14;
    report[1] = 0x01;
    report[6] = CUSTOM;
    let at = 7 + 9 * usize::from(CUSTOM);
    report[at] = color.r;
    report[at + 1] = color.g;
    report[at + 2] = color.b;
    report[at + 5] = 0;
    report[at + 6] = BRIGHTNESS;
    let mut checksum = 0x4A9Eu16;
    for byte in &report[..115] {
        checksum = checksum.wrapping_add(u16::from(*byte));
    }
    report[115] = checksum as u8;
    report[116] = (checksum >> 8) as u8;
    report
}

fn custom_report(colors: &[Color]) -> [u8; 361] {
    let mut report = [0u8; 361];
    report[0] = 0x20;
    for (color, key) in colors.iter().zip(KEYS.iter()) {
        let slot = usize::from(key.2);
        report[1 + slot] = color.r;
        report[1 + SLOTS + slot] = color.g;
        report[1 + SLOTS * 2 + slot] = color.b;
    }
    report
}

fn positions() -> Vec<Point2D> {
    KEYS.iter()
        .map(|(row, col, _)| Point2D {
            x: f32::from(*col) / 20.0,
            y: f32::from(*row) / 5.0,
        })
        .collect()
}

fn write_command(device: &HidDevice, code: u8) -> Result<(), DeviceError> {
    device.write(&command(code)).map_err(io)?;
    Ok(())
}

pub struct AocKeyboard {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
    custom: bool,
}

impl AocKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("aoc-gk500-{:04x}", info.product_id()),
                vendor: "AOC".into(),
                model: "AOC GK500".into(),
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
            custom: false,
        })
    }
}

impl RgbDevice for AocKeyboard {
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
        if !self.custom {
            write_command(&device, 0x21)?;
            thread::sleep(PAUSE);
            device
                .send_feature_report(&mode_report(colors[0]))
                .map_err(io)?;
            thread::sleep(PAUSE);
            write_command(&device, 0x22)?;
            thread::sleep(MODE_END);
            self.custom = true;
        }
        write_command(&device, 0x21)?;
        thread::sleep(PAUSE);
        device
            .send_feature_report(&custom_report(colors))
            .map_err(io)?;
        thread::sleep(PAUSE);
        write_command(&device, 0x22)?;
        thread::sleep(PAUSE);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_and_mode_reports_match_openrgb() {
        let mut colors = vec![Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        let windows = KEYS.iter().position(|key| key.2 == 0).unwrap();
        colors[windows] = Color::new(4, 5, 6);
        let custom = custom_report(&colors);
        assert_eq!(custom[0], 0x20);
        assert_eq!(custom[1 + 90], 1);
        assert_eq!(custom[1 + 120 + 90], 2);
        assert_eq!(custom[1 + 240 + 90], 3);
        assert_eq!(custom[1], 4);
        assert_eq!(custom[1 + 120], 5);
        assert_eq!(custom[1 + 240], 6);
        assert_eq!(custom.len(), 361);

        let mode = mode_report(Color::new(1, 2, 3));
        let at = 7 + 9 * 9;
        assert_eq!(&mode[..7], &[0x14, 0x01, 0, 0, 0, 0, 0x09]);
        assert_eq!(&mode[at..at + 7], &[1, 2, 3, 0, 0, 0, 0x03]);
        let mut checksum = 0x4A9Eu16;
        for byte in &mode[..115] {
            checksum = checksum.wrapping_add(u16::from(*byte));
        }
        assert_eq!(mode[115], checksum as u8);
        assert_eq!(mode[116], (checksum >> 8) as u8);
        assert_eq!(&command(0x21)[..3], &[0x00, 0x09, 0x21]);
        assert_eq!(positions().len(), LEDS);
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in &found {
            assert_eq!(
                (row.0, row.4, row.5, row.7),
                (0x3938, 0xFF19, 0xFF19, "AOC GK500")
            );
        }
        assert!(found.iter().any(|row| row.1 == 0x1178));
        assert!(found.iter().any(|row| row.1 == 0x1229));
    }
}
