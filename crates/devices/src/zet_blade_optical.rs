//! ZET Blade Optical keyboard.
//!
//! Reports follow OpenRGB `ZETBladeOpticalController` (GPL-2.0-or-later).
//! Direct color is a 65-byte write with report id 4 and command `AE`.
//! The header is mode `1C`, speed 2, brightness 4, and separator `FF`.
//! Each key is four bytes: firmware id, red, green, and blue. Firmware
//! ids start at `0x80` and skip the unused slots in OpenRGB's skip list.
//! A packet holds 12 keys. The last packet ends with `FF`. Each write
//! waits 12 ms. The keyboard saves the frame, so an unchanged frame is
//! not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectZETBladeOptical";

const LEDS: usize = 104;
const BRIGHTNESS: u8 = 4;

const KEYS: [(u8, u8, u8); 104] = [
    (0, 0, 128),
    (0, 2, 130),
    (0, 3, 131),
    (0, 4, 132),
    (0, 5, 133),
    (0, 6, 134),
    (0, 7, 135),
    (0, 8, 136),
    (0, 9, 137),
    (0, 10, 138),
    (0, 11, 139),
    (0, 12, 140),
    (0, 13, 141),
    (0, 15, 142),
    (0, 16, 143),
    (0, 17, 144),
    (1, 0, 149),
    (1, 1, 150),
    (1, 2, 151),
    (1, 3, 152),
    (1, 4, 153),
    (1, 5, 154),
    (1, 6, 155),
    (1, 7, 156),
    (1, 8, 157),
    (1, 9, 158),
    (1, 10, 159),
    (1, 11, 160),
    (1, 12, 161),
    (1, 13, 162),
    (1, 15, 163),
    (1, 16, 164),
    (1, 17, 165),
    (1, 18, 166),
    (1, 19, 167),
    (1, 20, 168),
    (1, 21, 169),
    (2, 0, 170),
    (2, 2, 171),
    (2, 3, 172),
    (2, 4, 173),
    (2, 5, 174),
    (2, 6, 175),
    (2, 7, 176),
    (2, 8, 177),
    (2, 9, 178),
    (2, 10, 179),
    (2, 11, 180),
    (2, 12, 181),
    (2, 13, 182),
    (2, 14, 183),
    (2, 15, 184),
    (2, 16, 185),
    (2, 17, 186),
    (2, 18, 187),
    (2, 19, 188),
    (2, 20, 189),
    (2, 21, 190),
    (3, 0, 191),
    (3, 2, 192),
    (3, 3, 193),
    (3, 4, 194),
    (3, 5, 195),
    (3, 6, 196),
    (3, 7, 197),
    (3, 8, 198),
    (3, 9, 199),
    (3, 10, 200),
    (3, 11, 201),
    (3, 12, 202),
    (3, 13, 204),
    (3, 18, 208),
    (3, 19, 209),
    (3, 20, 210),
    (4, 0, 212),
    (4, 3, 214),
    (4, 4, 215),
    (4, 5, 216),
    (4, 6, 217),
    (4, 7, 218),
    (4, 8, 219),
    (4, 9, 220),
    (4, 10, 221),
    (4, 11, 222),
    (4, 12, 223),
    (4, 13, 225),
    (4, 16, 227),
    (4, 18, 229),
    (4, 19, 230),
    (4, 20, 231),
    (4, 21, 232),
    (5, 0, 233),
    (5, 1, 234),
    (5, 2, 235),
    (5, 7, 238),
    (5, 11, 242),
    (5, 12, 243),
    (5, 13, 245),
    (5, 14, 246),
    (5, 15, 247),
    (5, 16, 248),
    (5, 17, 249),
    (5, 18, 250),
    (5, 20, 252),
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("ZET Blade Optical: {err}"))
}

fn header() -> [u8; 65] {
    let mut packet = [0u8; 65];
    packet[0] = 0x04;
    packet[1] = 0xAE;
    packet[2] = 0x01;
    packet[5] = 0x1C;
    packet[6] = 0x02;
    packet[7] = BRIGHTNESS;
    packet[8] = 0xFF;
    packet
}

fn packets(colors: &[Color]) -> Vec<[u8; 65]> {
    let mut packets = Vec::new();
    let mut packet = header();
    let mut offset = 9;
    let mut ending = false;
    for (index, color) in colors.iter().enumerate().take(KEYS.len()) {
        packet[offset] = KEYS[index].2;
        packet[offset + 1] = color.r;
        packet[offset + 2] = color.g;
        packet[offset + 3] = color.b;
        offset += 4;
        let last = index + 1 == KEYS.len();
        if offset + 9 >= packet.len() || last {
            if last && offset + 4 < packet.len() {
                packet[offset] = 0xFF;
                ending = true;
            }
            packets.push(packet);
            packet = header();
            offset = 9;
        }
    }
    if !ending {
        packet[offset] = 0xFF;
        packets.push(packet);
    }
    packets
}

fn positions() -> Vec<Point2D> {
    KEYS.iter()
        .map(|(row, column, _)| Point2D {
            x: f32::from(*column) / 21.0,
            y: f32::from(*row) / 5.0,
        })
        .collect()
}

pub struct ZetBladeOptical {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
    last: Option<Vec<Color>>,
}

impl ZetBladeOptical {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 1 || info.usage_page() != 0xFF00 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "zet-blade-optical".into(),
                vendor: "ZET".into(),
                model: "ZET Blade Optical".into(),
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

impl RgbDevice for ZetBladeOptical {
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
        let packets = packets(colors);
        let device = self.device.lock().map_err(io)?;
        for packet in packets {
            device.write(&packet).map_err(io)?;
            thread::sleep(Duration::from_millis(12));
        }
        drop(device);
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        let mut colors = vec![Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        let packets = packets(&colors);
        assert_eq!(
            &packets[0][..13],
            &[0x04, 0xAE, 0x01, 0, 0, 0x1C, 0x02, 4, 0xFF, 0x80, 1, 2, 3]
        );
        assert_eq!(packets[0][13], 0x82);
        assert_eq!(packets.len(), 9);
        assert_eq!(packets[8][9 + 8 * 4], 0xFF);
        assert_eq!(KEYS[0].2, 0x80);
        assert_eq!(KEYS[1].2, 0x82);
        assert_eq!(KEYS[103].2, 0xFC);
        assert_eq!(positions().len(), LEDS);
    }

    #[test]
    fn the_catalog_row_is_the_blade_optical() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x2EA8);
        assert_eq!(found[0].1, 0x2125);
        assert_eq!(found[0].2, 1);
        assert_eq!(found[0].4, 0xFF00);
    }
}
