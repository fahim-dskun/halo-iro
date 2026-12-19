//! XPG Summoner gaming keyboard.
//!
//! Reports follow OpenRGB `XPGSummonerController` (GPL-2.0-or-later). Open
//! writes a 265-byte initialize report `07 EA 00 00`. Direct color is a
//! 504-byte frame of 126 slots, each brightness `0x64` then red, green,
//! and blue, at the firmware index from OpenRGB's matrix map. The frame
//! is split into two 265-byte writes `07 A3 08 00 <packet> 00`. Each
//! write is followed by a 2 ms pause. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectXPGSummonerControllers";

const LEDS: usize = 104;
const SLOTS: usize = 126;
const BRIGHTNESS: u8 = 0x64;

const KEYS: [(u8, u8, u8); LEDS] = [
    (0, 0, 11),
    (0, 2, 22),
    (0, 3, 30),
    (0, 4, 25),
    (0, 5, 27),
    (0, 6, 7),
    (0, 7, 51),
    (0, 8, 57),
    (0, 9, 62),
    (0, 10, 86),
    (0, 11, 87),
    (0, 12, 83),
    (0, 13, 85),
    (0, 14, 79),
    (0, 15, 72),
    (0, 16, 0),
    (1, 0, 14),
    (1, 1, 15),
    (1, 2, 23),
    (1, 3, 31),
    (1, 4, 39),
    (1, 5, 38),
    (1, 6, 46),
    (1, 7, 47),
    (1, 8, 55),
    (1, 9, 63),
    (1, 10, 71),
    (1, 11, 70),
    (1, 12, 54),
    (1, 13, 81),
    (1, 14, 102),
    (1, 15, 118),
    (1, 16, 110),
    (1, 17, 92),
    (1, 18, 100),
    (1, 19, 108),
    (1, 20, 109),
    (2, 0, 9),
    (2, 1, 8),
    (2, 2, 16),
    (2, 3, 24),
    (2, 4, 32),
    (2, 5, 33),
    (2, 6, 41),
    (2, 7, 40),
    (2, 8, 48),
    (2, 9, 56),
    (2, 10, 64),
    (2, 11, 65),
    (2, 12, 49),
    (2, 13, 82),
    (2, 14, 94),
    (2, 15, 119),
    (2, 16, 111),
    (2, 17, 88),
    (2, 18, 96),
    (2, 19, 104),
    (2, 20, 112),
    (3, 0, 17),
    (3, 1, 10),
    (3, 2, 18),
    (3, 3, 26),
    (3, 4, 34),
    (3, 5, 35),
    (3, 6, 43),
    (3, 7, 42),
    (3, 8, 50),
    (3, 9, 58),
    (3, 10, 66),
    (3, 11, 67),
    (3, 13, 84),
    (3, 17, 89),
    (3, 18, 97),
    (3, 19, 105),
    (4, 0, 121),
    (4, 2, 12),
    (4, 3, 20),
    (4, 4, 28),
    (4, 5, 36),
    (4, 6, 37),
    (4, 7, 45),
    (4, 8, 44),
    (4, 9, 52),
    (4, 10, 60),
    (4, 11, 69),
    (4, 12, 122),
    (4, 15, 115),
    (4, 17, 90),
    (4, 18, 98),
    (4, 19, 106),
    (4, 20, 114),
    (5, 0, 6),
    (5, 1, 124),
    (5, 2, 75),
    (5, 6, 91),
    (5, 10, 77),
    (5, 11, 125),
    (5, 12, 61),
    (5, 13, 4),
    (5, 14, 117),
    (5, 15, 93),
    (5, 16, 101),
    (5, 17, 99),
    (5, 19, 107),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("XPG Summoner: {err}"))
}

fn initialize() -> [u8; 265] {
    let mut packet = [0u8; 265];
    packet[0] = 0x07;
    packet[1] = 0xEA;
    packet
}

fn frame(colors: &[Color]) -> [u8; SLOTS * 4] {
    let mut frame = [0u8; SLOTS * 4];
    for (index, color) in colors.iter().enumerate().take(KEYS.len()) {
        let slot = KEYS[index].2 as usize * 4;
        frame[slot] = BRIGHTNESS;
        frame[slot + 1] = color.r;
        frame[slot + 2] = color.g;
        frame[slot + 3] = color.b;
    }
    frame
}

fn color_packet(packet_id: u8, data: &[u8]) -> [u8; 265] {
    let mut packet = [0u8; 265];
    packet[0] = 0x07;
    packet[1] = 0xA3;
    packet[2] = 0x08;
    packet[4] = packet_id;
    let copy = data.len().min(256);
    packet[6..6 + copy].copy_from_slice(&data[..copy]);
    packet
}

fn positions() -> Vec<Point2D> {
    KEYS.iter()
        .map(|(row, column, _)| Point2D {
            x: f32::from(*column) / 20.0,
            y: f32::from(*row) / 5.0,
        })
        .collect()
}

pub struct XpgSummoner {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
}

impl XpgSummoner {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 2 || info.usage_page() != 0xFF01 || info.usage() != 1 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        device.write(&initialize()).map_err(io)?;
        thread::sleep(Duration::from_millis(2));
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "xpg-summoner".into(),
                vendor: "XPG".into(),
                model: "XPG Summoner Gaming Keyboard".into(),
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
            positions: positions(),
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for XpgSummoner {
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
        let frame = frame(colors);
        let device = self.device.lock().map_err(io)?;
        for packet_id in 0..2u8 {
            let offset = packet_id as usize * 256;
            let remaining = frame.len() - offset;
            let size = remaining.min(256);
            device
                .write(&color_packet(packet_id, &frame[offset..offset + size]))
                .map_err(io)?;
            thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        let init = initialize();
        assert_eq!(&init[..4], &[0x07, 0xEA, 0x00, 0x00]);
        assert_eq!(init.len(), 265);
        let mut colors = vec![Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        let frame = frame(&colors);
        let slot = 11 * 4;
        assert_eq!(&frame[slot..slot + 4], &[0x64, 1, 2, 3]);
        let first = color_packet(0, &frame[..256]);
        assert_eq!(&first[..6], &[0x07, 0xA3, 0x08, 0x00, 0x00, 0x00]);
        assert_eq!(&first[6 + slot..6 + slot + 4], &[0x64, 1, 2, 3]);
        let second = color_packet(1, &frame[256..]);
        assert_eq!(second[4], 1);
        assert_eq!(frame.len() - 256, 248);
        assert_eq!(KEYS.len(), 104);
        assert_eq!(positions().len(), LEDS);
    }

    #[test]
    fn the_catalog_row_is_the_summoner() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x125F);
        assert_eq!(found[0].1, 0x9418);
        assert_eq!(found[0].2, 2);
        assert_eq!(found[0].4, 0xFF01);
        assert_eq!(found[0].5, 1);
    }
}
