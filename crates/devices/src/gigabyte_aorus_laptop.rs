//! Gigabyte Aorus 15, 16, and 17 laptop keyboard and backlight.
//!
//! Reports follow OpenRGB `GigabyteAorusLaptopController` (GPL-2.0-or-later).
//! The keyboard's per-key path is the custom report: one mode packet, two setup
//! reports, then eight 64-byte color writes. The backlight has one LED and an
//! indexed static color. Both store the color, so an unchanged frame is not
//! written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const KEYBOARD: &str = "DetectGigabyteAorusLaptopKeyboardControllers";
pub const BACKLIGHT: &str = "DetectGigabyteAorusLaptopBacklightControllers";

const BRIGHTNESS: u8 = 0x19;
const NA: u16 = 0xFFFF;

/// Wire slot for each key, in the same order as the matrix.
const WIRE: &[u8] = &[
    11, 17, 23, 29, 35, 41, 47, 53, 59, 65, 71, 77, 83, 89, 95, 101, 107, 113, 119, 10, 16, 22, 28,
    34, 40, 46, 52, 58, 64, 70, 76, 82, 94, 100, 106, 112, 118, 9, 15, 21, 27, 33, 39, 45, 51, 57,
    63, 69, 75, 81, 87, 99, 105, 111, 116, 8, 14, 20, 26, 32, 38, 44, 50, 56, 62, 68, 74, 92, 98,
    104, 110, 7, 19, 25, 31, 37, 43, 49, 55, 61, 67, 73, 85, 91, 97, 103, 109, 114, 6, 12, 18, 24,
    42, 60, 66, 72, 84, 90, 96, 102, 108,
];

const MATRIX: &[u16] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, NA, 32, 33, 34, 35, 36, 37, NA, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47,
    48, 49, 50, 51, 52, 53, 54, 55, NA, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, NA, 67, 68, 69,
    70, NA, 71, NA, 72, 73, 74, 75, 76, 77, 78, 79, 80, 81, NA, 82, 83, 84, 85, 86, 87, 88, 89, 90,
    91, NA, NA, NA, 92, NA, NA, 93, 94, 95, 96, 97, 98, 99, 100, NA,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Keyboard,
    Backlight,
}

pub fn handles(detector: &str) -> bool {
    matches!(detector, KEYBOARD | BACKLIGHT)
}

fn kind_of(detector: &str) -> Option<Kind> {
    match detector {
        KEYBOARD => Some(Kind::Keyboard),
        BACKLIGHT => Some(Kind::Backlight),
        _ => None,
    }
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Aorus laptop: {err}"))
}

fn color_at(colors: &[Color], index: usize) -> Color {
    colors.get(index).copied().unwrap_or(Color::BLACK)
}

fn checksum(packet: &[u8]) -> u8 {
    let mut sum = 0xFFu8;
    for byte in &packet[1..8] {
        sum = sum.wrapping_sub(*byte);
    }
    sum
}

fn colour_index(color: Color) -> u8 {
    let largest = color.r.max(color.g).max(color.b).max(1) as u16;
    let channel = |value: u8| u8::from((value as u16) / largest > 0);
    const TABLE: [[[u8; 2]; 2]; 2] = [[[0x01, 0x04], [0x02, 0x04]], [[0x01, 0x06], [0x05, 0x07]]];
    TABLE[channel(color.r) as usize][channel(color.g) as usize][channel(color.b) as usize]
}

fn mode_packet(mode: u8, speed: u8, brightness: u8, indexed: u8, direction: u8) -> [u8; 9] {
    let mut packet = [0u8; 9];
    packet[1] = 0x08;
    packet[3] = mode;
    packet[4] = speed;
    packet[5] = brightness;
    packet[6] = indexed;
    packet[7] = direction;
    packet[8] = checksum(&packet);
    packet
}

fn custom_setup(brightness: u8) -> [[u8; 9]; 3] {
    let mode = mode_packet(0x33, 0x01, brightness, 0x05, 0x01);
    let start = [0x00, 0x92, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x6D];
    let second = [0x00, 0x12, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0xE5];
    [mode, start, second]
}

fn custom_colors(colors: &[Color]) -> [[u8; 65]; 8] {
    let mut data = [0u8; 512];
    for (index, wire) in WIRE.iter().enumerate() {
        let color = color_at(colors, index);
        let at = *wire as usize * 4;
        data[at + 1] = color.r;
        data[at + 2] = color.g;
        data[at + 3] = color.b;
    }
    let mut packets = [[0u8; 65]; 8];
    for (index, packet) in packets.iter_mut().enumerate() {
        packet[1..].copy_from_slice(&data[index * 64..(index + 1) * 64]);
    }
    packets
}

fn backlight_packet(color: Color) -> [u8; 9] {
    let brightness = if color == Color::BLACK { 0 } else { BRIGHTNESS };
    mode_packet(0x01, 0, brightness, colour_index(color), 1)
}

fn matrix_points() -> Vec<Point2D> {
    let width = 19;
    let height = 6;
    let mut points = vec![Point2D { x: 0.5, y: 0.5 }; WIRE.len()];
    for (index, &cell) in MATRIX.iter().enumerate() {
        if cell == NA || cell as usize >= points.len() {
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

pub struct AorusLaptop {
    descriptor: DeviceDescriptor,
    kind: Kind,
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
    last: Option<Vec<Color>>,
}

impl AorusLaptop {
    pub fn open(
        api: &HidApi,
        info: &DeviceInfo,
        detector: &str,
        name: &str,
    ) -> Result<Self, DeviceError> {
        let kind = kind_of(detector).ok_or_else(|| io("unknown Aorus laptop"))?;
        let dev = info.open_device(api).map_err(io)?;
        let leds = if kind == Kind::Keyboard {
            WIRE.len()
        } else {
            1
        };
        let positions = if kind == Kind::Keyboard {
            matrix_points()
        } else {
            Vec::new()
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("aorus-laptop-{:04x}", info.product_id()),
                vendor: "Gigabyte".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: name.into(),
                    default_led_count: leds,
                    max_led_count: leds,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            kind,
            positions,
            device: Mutex::new(dev),
            last: None,
        })
    }

    fn transmit(&self, colors: &[Color]) -> Result<(), DeviceError> {
        let dev = self.device.lock().map_err(io)?;
        match self.kind {
            Kind::Keyboard => {
                let setup = custom_setup(BRIGHTNESS);
                dev.send_feature_report(&setup[0]).map_err(io)?;
                dev.send_feature_report(&setup[1]).map_err(io)?;
                let mut echo = [0u8; 9];
                echo[1] = 0x08;
                let _ = dev.get_feature_report(&mut echo);
                dev.send_feature_report(&setup[2]).map_err(io)?;
                for packet in custom_colors(colors) {
                    dev.write(&packet).map_err(io)?;
                }
            }
            Kind::Backlight => {
                dev.send_feature_report(&backlight_packet(color_at(colors, 0)))
                    .map_err(io)?;
            }
        }
        Ok(())
    }
}

impl RgbDevice for AorusLaptop {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(match self.kind {
            Kind::Keyboard => DeviceCategory::Keyboard,
            Kind::Backlight => DeviceCategory::LedStrip,
        })
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if self.last.as_deref() == Some(colors) {
            return Ok(());
        }
        self.transmit(colors)?;
        self.last = Some(colors.to_vec());
        Ok(())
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
        let setup = custom_setup(BRIGHTNESS);
        assert_eq!(
            &setup[0][1..8],
            &[0x08, 0x00, 0x33, 0x01, BRIGHTNESS, 0x05, 0x01]
        );
        assert_eq!(setup[0][8], checksum(&setup[0]));
        assert_eq!(setup[1], [0x00, 0x92, 0, 0, 0, 0, 0, 0, 0x6D]);
        assert_eq!(setup[2], [0x00, 0x12, 0, 0, 0x08, 0, 0, 0, 0xE5]);
        let colors = custom_colors(&[red()]);
        let slot = WIRE[0] as usize * 4;
        let packet = slot / 64;
        let at = slot % 64;
        assert_eq!(colors[packet][1 + at + 1], 255);
        assert_eq!(colour_index(red()), 0x01);
        assert_eq!(colour_index(Color::new(0, 255, 0)), 0x02);
        assert_eq!(colour_index(Color::WHITE), 0x07);
        let mut direct = [0u8; 9];
        direct[1] = 0x08;
        direct[2] = 0x01;
        direct[5] = 0xFF;
        direct[6] = 0x32;
        direct[8] = checksum(&direct);
        assert_eq!(direct[8], 0xC5);
        let bar = backlight_packet(red());
        assert_eq!(
            &bar[1..8],
            &[0x08, 0x00, 0x01, 0x00, BRIGHTNESS, 0x01, 0x01]
        );
        assert_eq!(backlight_packet(Color::BLACK)[5], 0);
    }

    #[test]
    fn keyboard_table_matches_the_matrix() {
        assert_eq!(WIRE.len(), 101);
        assert_eq!(MATRIX.len(), 19 * 6);
        let placed = MATRIX.iter().filter(|cell| **cell != NA).count();
        assert_eq!(placed, WIRE.len());
        assert_eq!(matrix_points().len(), WIRE.len());
    }

    #[test]
    fn every_catalog_row_maps() {
        for (detector, rows) in [(KEYBOARD, 3), (BACKLIGHT, 3)] {
            let found = crate::generated_ids::HID
                .iter()
                .filter(|row| row.6 == detector)
                .count();
            assert_eq!(found, rows, "{detector}");
        }
    }
}
