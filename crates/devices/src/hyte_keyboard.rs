//! HYTE Keeb TKL.
//!
//! Reports follow OpenRGB `HYTEKeyboardController` (GPL-2.0-or-later).
//! Each zone starts with a 9-byte feature report `00 04 F0` for the
//! keyboard and `00 04 F1` for the underglow. Color then goes out as
//! 65-byte writes with a leading `00` and red, green, blue packed
//! across the payload. The keyboard stream is six pages and reads 128
//! slots. OpenRGB fills a 127-slot buffer from each key's layout value
//! and leaves unused slots uninitialized. The port zeros unused slots
//! and the unread 128th slot. The underglow stream is three pages and
//! reads one slot past the 63 LEDs. The port sends that extra slot as
//! zero. Key order follows OpenRGB's layout manager, including the
//! media-key and space-bar inserts. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectHYTEKeyboard";

const KEYS: usize = 98;
const UNDERGLOW: usize = 63;
const KEY_SLOTS: usize = 128;
const GLOW_SLOTS: usize = 64;

const KEY_VALUES: [u8; KEYS] = [
    78, 79, 98, 100, 77, 0, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53,
    54, 55, 56, 57, 58, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 84, 85, 86, 87, 88,
    89, 90, 91, 92, 93, 94, 95, 97, 99, 105, 106, 109, 110, 107, 112, 113, 111, 115, 116, 117, 118,
    119, 120, 121,
];

const KEY_POS: [(u8, u8); KEYS] = [
    (0, 1),
    (0, 2),
    (0, 3),
    (0, 4),
    (0, 0),
    (1, 0),
    (1, 2),
    (1, 3),
    (1, 4),
    (1, 5),
    (1, 6),
    (1, 7),
    (1, 8),
    (1, 9),
    (1, 10),
    (1, 11),
    (1, 12),
    (1, 13),
    (1, 14),
    (1, 15),
    (1, 16),
    (2, 0),
    (2, 1),
    (2, 2),
    (2, 3),
    (2, 4),
    (2, 5),
    (2, 6),
    (2, 7),
    (2, 8),
    (2, 9),
    (2, 10),
    (2, 11),
    (2, 12),
    (2, 13),
    (2, 14),
    (2, 15),
    (2, 16),
    (3, 0),
    (3, 1),
    (3, 2),
    (3, 3),
    (3, 4),
    (3, 5),
    (3, 6),
    (3, 7),
    (3, 8),
    (3, 9),
    (3, 10),
    (3, 11),
    (3, 12),
    (3, 13),
    (3, 14),
    (3, 15),
    (3, 16),
    (4, 0),
    (4, 1),
    (4, 2),
    (4, 3),
    (4, 4),
    (4, 5),
    (4, 6),
    (4, 7),
    (4, 8),
    (4, 9),
    (4, 10),
    (4, 11),
    (4, 12),
    (4, 13),
    (5, 0),
    (5, 1),
    (5, 2),
    (5, 3),
    (5, 4),
    (5, 5),
    (5, 6),
    (5, 7),
    (5, 8),
    (5, 9),
    (5, 10),
    (5, 11),
    (5, 13),
    (5, 15),
    (6, 0),
    (6, 1),
    (6, 4),
    (6, 5),
    (6, 2),
    (6, 7),
    (6, 8),
    (6, 6),
    (6, 10),
    (6, 11),
    (6, 12),
    (6, 13),
    (6, 14),
    (6, 15),
    (6, 16),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("HYTE Keeb TKL: {err}"))
}

fn feature(command: u8) -> [u8; 9] {
    [0x00, 0x04, command, 0, 0, 0, 0, 0, 0]
}

fn pages(colors: &[Color], slots: usize, page_count: usize) -> Vec<[u8; 65]> {
    let mut bytes = vec![0u8; slots * 3];
    for (slot, color) in colors.iter().take(slots).enumerate() {
        bytes[slot * 3] = color.r;
        bytes[slot * 3 + 1] = color.g;
        bytes[slot * 3 + 2] = color.b;
    }
    (0..page_count)
        .map(|page| {
            let mut packet = [0u8; 65];
            packet[1..].copy_from_slice(&bytes[page * 64..page * 64 + 64]);
            packet
        })
        .collect()
}

fn keyboard_slots(colors: &[Color]) -> [Color; KEY_SLOTS] {
    let mut slots = [Color::BLACK; KEY_SLOTS];
    for (index, color) in colors.iter().enumerate() {
        slots[usize::from(KEY_VALUES[index])] = *color;
    }
    slots
}

fn positions() -> Vec<Point2D> {
    KEY_POS
        .iter()
        .map(|(row, col)| Point2D {
            x: f32::from(*col) / 16.0,
            y: f32::from(*row) / 6.0,
        })
        .collect()
}

pub struct HyteKeyboard {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl HyteKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "hyte-keeb-tkl".into(),
                vendor: "HYTE".into(),
                model: "HYTE Keeb TKL".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![
                    ChannelInfo {
                        index: 0,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: "Keyboard".into(),
                        default_led_count: KEYS,
                        max_led_count: KEYS,
                        resizable: false,
                        requires_user_mapping: false,
                    },
                    ChannelInfo {
                        index: 1,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: "Underglow".into(),
                        default_led_count: UNDERGLOW,
                        max_led_count: UNDERGLOW,
                        resizable: false,
                        requires_user_mapping: false,
                    },
                ],
            },
            device: Mutex::new(device),
            positions: positions(),
        })
    }
}

impl RgbDevice for HyteKeyboard {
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
        let expected = match index {
            0 => KEYS,
            1 => UNDERGLOW,
            _ => return Err(DeviceError::InvalidChannel(index)),
        };
        if colors.len() != expected {
            return Err(io("unexpected LED count"));
        }
        let (command, slots, pages_n) = if index == 0 {
            (0xF0, keyboard_slots(colors).to_vec(), 6)
        } else {
            let mut glow = colors.to_vec();
            glow.resize(GLOW_SLOTS, Color::BLACK);
            (0xF1, glow, 3)
        };
        let device = self.device.lock().map_err(io)?;
        device.send_feature_report(&feature(command)).map_err(io)?;
        for packet in pages(&slots, slots.len(), pages_n) {
            device.write(&packet).map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streams_match_openrgb_pages() {
        let mut keys = vec![Color::BLACK; KEYS];
        keys[5] = Color::new(1, 2, 3);
        let slots = keyboard_slots(&keys);
        assert_eq!(slots[0], Color::new(1, 2, 3));
        let packets = pages(&slots, KEY_SLOTS, 6);
        assert_eq!(packets.len(), 6);
        assert_eq!(&packets[0][..4], &[0x00, 1, 2, 3]);
        assert_eq!(feature(0xF0), [0x00, 0x04, 0xF0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(feature(0xF1)[2], 0xF1);
        let glow = pages(&[Color::new(4, 5, 6)], GLOW_SLOTS, 3);
        assert_eq!(glow.len(), 3);
        assert_eq!(&glow[0][1..4], &[4, 5, 6]);
        assert_eq!(positions().len(), KEYS);
        assert_eq!(KEY_VALUES.len(), KEYS);
    }

    #[test]
    fn the_catalog_row_is_the_keeb_tkl() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].4, found[0].5, found[0].7),
            (0x3402, 0x0300, 0xFF11, 0xF0, "HYTE Keeb TKL")
        );
    }
}
