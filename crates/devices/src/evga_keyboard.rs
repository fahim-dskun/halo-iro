//! EVGA Z15 and Z20 keyboards.
//!
//! Reports follow OpenRGB `EVGAKeyboardController` (GPL-2.0-or-later). Opening
//! the keyboard disables the lighting sleep timer. Direct mode is one 792-byte
//! feature report `06 EA 02 01`. Each LED is brightness, red, green, blue at
//! `8 + packet_map[led] * 4`. Byte 7 is the negated sum of the bytes from
//! offset 8. The save report is never sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectEVGAKeyboardControllers";

const DIRECT_SIZE: usize = 792;
const SLEEP_SIZE: usize = 136;
const Z15_LEDS: usize = 108;
const Z20_LEDS: usize = 132;
const NA: u32 = 0xFFFF_FFFF;

const PACKET_MAP: [u8; Z20_LEDS] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31,
    32, 33, 34, 35, 36, 37, 38, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60,
    66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 77, 78, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93,
    94, 96, 103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 39, 40, 41, 42, 64, 101, 98, 99,
    100, 79, 80, 81, 61, 62, 63, 114, 115, 18, 19, 20, 118, 176, 177, 178, 179, 180, 181, 182, 183,
    184, 160, 161, 162, 163, 164, 165, 166, 167, 168, 0, 21, 43, 65, 82, 102,
];

const MATRIX: [[u32; 21]; 6] = [
    [
        0, NA, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 104, 105, 106, 107,
    ],
    [
        16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 87, 88, 89, 90,
    ],
    [
        33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 99, 100, 101, 91,
    ],
    [
        50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, NA, NA, NA, NA, 96, 97, 98, NA,
    ],
    [
        63, NA, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, NA, NA, 75, NA, 93, 94, 95, 92,
    ],
    [
        76, 77, 78, NA, NA, NA, 79, NA, NA, NA, 80, 81, 82, 83, 84, 85, 86, 102, NA, 103, NA,
    ],
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("EVGA keyboard: {err}"))
}

fn is_z20(pid: u16) -> bool {
    matches!(pid, 0x260A | 0x2610)
}

fn led_count(pid: u16) -> Option<usize> {
    match pid {
        0x2608 | 0x260E => Some(Z15_LEDS),
        0x260A | 0x2610 => Some(Z20_LEDS),
        _ => None,
    }
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x2608 | 0x260E => Some("EVGA Z15 Keyboard"),
        0x260A | 0x2610 => Some("EVGA Z20 Keyboard"),
        _ => None,
    }
}

fn checksum(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |sum, byte| sum.wrapping_sub(*byte))
}

fn sleep_packets() -> ([u8; SLEEP_SIZE], [u8; SLEEP_SIZE]) {
    let mut first = [0u8; SLEEP_SIZE];
    first[..9].copy_from_slice(&[0x07, 0xEA, 0x02, 0x1B, 0x00, 0x00, 0x00, 0xFE, 0x02]);
    let mut second = [0u8; SLEEP_SIZE];
    second[..4].copy_from_slice(&[0x07, 0xEA, 0x02, 0x03]);
    second[7] = checksum(&second[8..]);
    (first, second)
}

fn direct_packet(colors: &[Color]) -> [u8; DIRECT_SIZE] {
    let mut buffer = [0u8; DIRECT_SIZE];
    buffer[..4].copy_from_slice(&[0x06, 0xEA, 0x02, 0x01]);
    for (index, color) in colors.iter().enumerate() {
        let Some(&slot) = PACKET_MAP.get(index) else {
            break;
        };
        let offset = 8 + usize::from(slot) * 4;
        if offset + 3 < buffer.len() {
            buffer[offset] = 0xFF;
            buffer[offset + 1] = color.r;
            buffer[offset + 2] = color.g;
            buffer[offset + 3] = color.b;
        }
    }
    buffer[7] = checksum(&buffer[8..]);
    buffer
}

fn positions(pid: u16) -> Vec<Point2D> {
    let count = led_count(pid).unwrap_or(0);
    let mut points = vec![Point2D { x: 0.0, y: 0.0 }; count];
    for (row, cells) in MATRIX.iter().enumerate() {
        for (col, led) in cells.iter().enumerate() {
            if *led != NA && (*led as usize) < points.len() {
                points[*led as usize] = Point2D {
                    x: col as f32 / 20.0,
                    y: row as f32 / 5.0,
                };
            }
        }
    }
    if is_z20(pid) {
        for led in 0..9 {
            points[108 + led] = Point2D {
                x: 1.0,
                y: led as f32 / 8.0,
            };
            points[117 + led] = Point2D {
                x: 0.0,
                y: led as f32 / 8.0,
            };
        }
        for led in 0..6 {
            points[126 + led] = Point2D {
                x: led as f32 / 5.0,
                y: 1.0,
            };
        }
    }
    points
}

pub struct EvgaKeyboard {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl EvgaKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let count = led_count(pid).ok_or_else(|| io("unknown product"))?;
        let model = model_name(pid).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        let (first, second) = sleep_packets();
        device.send_feature_report(&first).map_err(io)?;
        device.send_feature_report(&second).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("evga-keyboard-{pid:04x}"),
                vendor: "EVGA".into(),
                model: model.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: model.into(),
                    default_led_count: count,
                    max_led_count: count,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            positions: positions(pid),
        })
    }
}

impl RgbDevice for EvgaKeyboard {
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
        if colors.len() != self.descriptor.channels[0].max_led_count {
            return Err(io("unexpected LED count"));
        }
        let packet = direct_packet(colors);
        self.device
            .lock()
            .map_err(io)?
            .send_feature_report(&packet)
            .map_err(io)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packet_places_escape_and_checksums_the_payload() {
        let mut colors = vec![Color::BLACK; Z15_LEDS];
        colors[0] = Color::new(1, 2, 3);
        let packet = direct_packet(&colors);
        assert_eq!(&packet[..4], &[0x06, 0xEA, 0x02, 0x01]);
        let escape = 8 + usize::from(PACKET_MAP[0]) * 4;
        assert_eq!(&packet[escape..escape + 4], &[0xFF, 1, 2, 3]);
        assert_eq!(packet[7], checksum(&packet[8..]));
        assert_eq!(packet.len(), 792);
        let (first, second) = sleep_packets();
        assert_eq!(
            &first[..9],
            &[0x07, 0xEA, 0x02, 0x1B, 0x00, 0x00, 0x00, 0xFE, 0x02]
        );
        assert_eq!(&second[..4], &[0x07, 0xEA, 0x02, 0x03]);
        assert_eq!(second[7], checksum(&second[8..]));
    }

    #[test]
    fn every_catalog_row_maps_and_positions_cover_each_led() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 4);
        for row in found {
            let pid = row.1 as u16;
            assert_eq!(row.0, 0x3842);
            assert_eq!(row.2, 1);
            assert_eq!(row.4, 0x0008);
            assert_eq!(row.5, 0x004B);
            assert_eq!(model_name(pid), Some(row.7));
            assert_eq!(positions(pid).len(), led_count(pid).unwrap());
        }
        assert_eq!(PACKET_MAP.len(), Z20_LEDS);
    }
}
