//! MSI laptop keyboards and light bars that speak the SteelSeries report.
//!
//! Packet layout follows OpenRGB `MSILaptopController` (GPL-2.0-or-later).
//! The keyboard and the Raider bar send one 525-byte feature report. The GE68HX
//! bar sends 30 LEDs per report and then a commit. Nothing is stored.
//! Every catalog PID uses the same key table; the bar length follows the PID.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectMSILaptop";

const KEYS: &[u8] = &[
    0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11, 0x12, 0x13,
    0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23,
    0x24, 0x25, 0x26, 0x27, 0x29, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x33, 0x34, 0x35, 0x36, 0x37,
    0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47,
    0x49, 0x4B, 0x4C, 0x4E, 0x4F, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5A,
    0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60, 0x61, 0x62, 0x63, 0x66, 0xE0, 0xE1, 0xE2, 0xE3, 0xE4, 0xF0,
    0x28, 0x2A, 0x31, 0x64, 0xE5, 0xE6,
];

const RAIDER_BAR: &[u8] = &[0x00, 0x01, 0x02, 0x03];

const NA: u16 = 0xFFFF;
const KEY_MATRIX: &[u16] = &[
    36, NA, 50, 51, 52, 53, NA, 54, 55, 56, 57, NA, 58, 59, 60, 61, 62, 63, NA, NA, NA, NA, 89, 45,
    26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 39, 40, 97, NA, 64, 65, NA, 72, 73, 74, 75, NA, 37, 16,
    22, 4, 17, 19, 24, 20, 8, 14, 15, 41, 42, 98, NA, 66, 67, NA, 84, 85, 86, 76, NA, 49, 0, 18, 3,
    5, 6, 7, 9, 10, 11, 43, 44, 96, NA, NA, NA, NA, NA, 81, 82, 83, NA, NA, 91, 25, 23, 2, 21, 1,
    13, 12, 46, 47, 48, 100, NA, NA, NA, NA, 71, NA, 78, 79, 80, 77, NA, 90, 93, 92, NA, NA, NA,
    38, NA, NA, NA, 101, 94, 95, NA, 69, 70, 68, NA, 87, NA, 88, NA, NA,
];

#[derive(Clone, Copy)]
enum Kind {
    Keyboard,
    RaiderBar,
    Ge68Bar,
}

fn kind_of(pid: u16) -> Option<Kind> {
    match pid {
        0x1122 | 0x113A => Some(Kind::Keyboard),
        0x1161 => Some(Kind::RaiderBar),
        0x114B => Some(Kind::Ge68Bar),
        _ => None,
    }
}

fn ids(kind: Kind) -> &'static [u8] {
    match kind {
        Kind::Keyboard => KEYS,
        Kind::RaiderBar => RAIDER_BAR,
        Kind::Ge68Bar => &GE68_IDS,
    }
}

const GE68_IDS: [u8; 53] = {
    let mut ids = [0u8; 53];
    let mut index = 0;
    while index < 53 {
        ids[index] = index as u8;
        index += 1;
    }
    ids
};

fn category(kind: Kind) -> DeviceCategory {
    match kind {
        Kind::Keyboard => DeviceCategory::Keyboard,
        Kind::RaiderBar | Kind::Ge68Bar => DeviceCategory::LedStrip,
    }
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("MSI laptop: {err}"))
}

fn color_at(colors: &[Color], index: usize) -> Color {
    colors.get(index).copied().unwrap_or(Color::BLACK)
}

fn matrix_points(matrix: &[u16], width: usize, count: usize) -> Vec<Point2D> {
    let mut points = vec![Point2D { x: 0.5, y: 0.5 }; count];
    let height = (matrix.len() / width).max(1);
    for (index, &cell) in matrix.iter().enumerate() {
        if cell == NA || cell as usize >= count {
            continue;
        }
        let row = index / width;
        let col = index % width;
        points[cell as usize] = Point2D {
            x: (col as f32 + 0.5) / width as f32,
            y: (row as f32 + 0.5) / height as f32,
        };
    }
    points
}

fn direct_packet(packet_id: u8, leds: &[u8], colors: &[Color]) -> [u8; 525] {
    let mut packet = [0u8; 525];
    packet[1] = 0x0C;
    packet[3] = packet_id;
    for slot in 0..((525 - 5) / 4) {
        packet[5 + slot * 4] = 0xFF;
    }
    for (index, id) in leds.iter().enumerate() {
        let offset = 5 + index * 4;
        if offset + 3 >= packet.len() {
            break;
        }
        let color = color_at(colors, index);
        packet[offset] = *id;
        packet[offset + 1] = color.r;
        packet[offset + 2] = color.g;
        packet[offset + 3] = color.b;
    }
    packet
}

fn bar_packets(leds: &[u8], colors: &[Color]) -> Vec<[u8; 525]> {
    let mut packets = Vec::new();
    let mut sent = 0;
    while sent < leds.len() {
        let count = (leds.len() - sent).min(30);
        let mut packet = [0u8; 525];
        packet[1] = 0x0E;
        packet[3] = count as u8;
        for index in 0..count {
            let offset = 5 + index * 12;
            let color = color_at(colors, sent + index);
            packet[offset] = color.r;
            packet[offset + 1] = color.g;
            packet[offset + 2] = color.b;
            packet[offset + 9] = 0x01;
            packet[offset + 11] = leds[sent + index];
        }
        packets.push(packet);
        sent += count;
    }
    packets
}

fn bar_commit() -> [u8; 65] {
    let mut packet = [0u8; 65];
    packet[1] = 0x0D;
    packet[3] = 0x02;
    packet
}

pub struct MsiLaptop {
    descriptor: DeviceDescriptor,
    kind: Kind,
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
}

impl MsiLaptop {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let kind = kind_of(info.product_id()).ok_or_else(|| io("unknown MSI laptop"))?;
        let dev = info.open_device(api).map_err(io)?;
        let leds = ids(kind);
        let positions = match kind {
            Kind::Keyboard => matrix_points(KEY_MATRIX, 23, leds.len()),
            _ => Vec::new(),
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("msi-laptop-{:04x}", info.product_id()),
                vendor: "MSI".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: name.into(),
                    default_led_count: leds.len(),
                    max_led_count: leds.len(),
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            kind,
            positions,
            device: Mutex::new(dev),
        })
    }

    fn transmit(&self, colors: &[Color]) -> Result<(), DeviceError> {
        let dev = self.device.lock().map_err(io)?;
        let leds = ids(self.kind);
        match self.kind {
            Kind::Keyboard => {
                dev.send_feature_report(&direct_packet(0x66, leds, colors))
                    .map_err(io)?;
            }
            Kind::RaiderBar => {
                dev.send_feature_report(&direct_packet(0x06, leds, colors))
                    .map_err(io)?;
            }
            Kind::Ge68Bar => {
                for packet in bar_packets(leds, colors) {
                    dev.send_feature_report(&packet).map_err(io)?;
                }
                dev.write(&bar_commit()).map_err(io)?;
            }
        }
        Ok(())
    }
}

impl RgbDevice for MsiLaptop {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(category(self.kind))
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        self.transmit(colors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red() -> Color {
        Color::new(255, 0, 0)
    }

    #[test]
    fn packets_match_openrgb() {
        let keyboard = direct_packet(0x66, KEYS, &[red(); KEYS.len()]);
        assert_eq!(&keyboard[..4], &[0x00, 0x0C, 0x00, 0x66]);
        assert_eq!(&keyboard[5..9], &[0x04, 255, 0, 0]);
        assert_eq!(keyboard[5 + KEYS.len() * 4], 0xFF);

        let bar = direct_packet(0x06, RAIDER_BAR, &[red(); 4]);
        assert_eq!(bar[3], 0x06);
        assert_eq!(&bar[5..9], &[0x00, 255, 0, 0]);
        assert_eq!(&bar[17..21], &[0x03, 255, 0, 0]);

        let chunks = bar_packets(&GE68_IDS, &[red(); 53]);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0][3], 30);
        assert_eq!(&chunks[0][5..8], &[255, 0, 0]);
        assert_eq!(chunks[0][14], 0x01);
        assert_eq!(chunks[0][16], 0x00);
        assert_eq!(chunks[1][3], 23);
        assert_eq!(chunks[1][16], 30);
        assert_eq!(&bar_commit()[..5], &[0x00, 0x0D, 0x00, 0x02, 0x00]);
    }

    #[test]
    fn keyboard_matrix_covers_real_keys() {
        assert_eq!(KEYS.len(), 102);
        assert_eq!(KEY_MATRIX.len(), 6 * 23);
        for &cell in KEY_MATRIX {
            if cell != NA {
                assert!((cell as usize) < KEYS.len(), "{cell}");
            }
        }
        assert_eq!(matrix_points(KEY_MATRIX, 23, KEYS.len()).len(), KEYS.len());
        assert_eq!(GE68_IDS.len(), 53);
        assert_eq!(GE68_IDS[52], 0x34);
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 4);
        for row in found {
            assert!(kind_of(row.1 as u16).is_some(), "{:#06x}", row.1);
        }
    }
}
