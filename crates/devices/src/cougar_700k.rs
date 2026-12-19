//! Cougar 700K EVO keyboard.
//!
//! Reports follow OpenRGB `CougarKeyboardController` (GPL-2.0-or-later).
//! Direct color is a sequence of 65-byte writes. Each packet starts
//! `00 14 2C 0B 00 FF 64 00` and carries up to 14 keys at byte 9, four
//! bytes each: the OpenRGB key id, then red, green, and blue. Byte 8 is
//! `01` on the first packet, `02` after that, and `03` on the last
//! packet. OpenRGB leaves the unused tail of the last packet as the
//! previous packet left it, and the port does the same. Packets are
//! 1 ms apart. The save command is not sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectCougar700kEvo";

const LEDS: usize = 113;
const WIDTH: usize = 23;
const HEIGHT: usize = 6;
const NA: u16 = 0xFFFF;
const PER_PACKET: usize = 14;

const KEYS: [u8; LEDS] = [
    0, 9, 18, 27, 36, 45, 54, 63, 72, 81, 90, 99, 108, 117, 126, 15, 135, 140, 141, 142, 1, 10, 19,
    28, 37, 46, 55, 64, 73, 82, 91, 100, 109, 127, 128, 24, 33, 42, 51, 60, 69, 2, 11, 20, 29, 38,
    47, 56, 65, 74, 83, 92, 101, 110, 119, 129, 78, 87, 96, 105, 16, 25, 3, 12, 21, 30, 39, 48, 57,
    66, 75, 84, 93, 102, 120, 34, 43, 52, 4, 22, 31, 40, 49, 58, 67, 76, 85, 94, 103, 121, 130, 70,
    79, 88, 106, 5, 14, 23, 50, 86, 95, 104, 113, 122, 131, 132, 133, 97, 147, 148, 149, 150, 151,
];

const MATRIX: [u16; WIDTH * HEIGHT] = [
    NA, 0, NA, 1, 2, 3, 4, 5, 6, 7, 8, NA, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 108, 20, 21,
    22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, NA, 34, 35, 36, 37, 38, 39, 40, 109, 41, NA,
    42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 110, 62, NA,
    63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, NA, 74, NA, NA, NA, 75, 76, 77, NA, 111, 78, NA,
    79, 80, 81, 82, 83, 84, 85, 86, 87, 88, NA, 89, NA, NA, 90, NA, 91, 92, 93, 94, 112, 95, 96,
    97, NA, NA, NA, 98, NA, NA, NA, 99, 100, NA, 101, 102, 103, 104, 105, 106, NA, 107, NA,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cougar 700K EVO: {err}"))
}

fn direct_packets(colors: &[Color]) -> Vec<[u8; 65]> {
    let mut buffer = [0u8; 65];
    buffer[1] = 0x14;
    buffer[2] = 0x2C;
    buffer[3] = 0x0B;
    buffer[5] = 0xFF;
    buffer[6] = 0x64;
    buffer[8] = 0x01;
    let mut packets = Vec::new();
    let mut sent = 0usize;
    while sent < LEDS {
        let mut count = PER_PACKET;
        if sent + count > LEDS {
            count = LEDS - sent;
            buffer[8] = 0x03;
        }
        for index in 0..count {
            let led = sent + index;
            let offset = 9 + index * 4;
            buffer[offset] = KEYS[led];
            buffer[offset + 1] = colors[led].r;
            buffer[offset + 2] = colors[led].g;
            buffer[offset + 3] = colors[led].b;
        }
        packets.push(buffer);
        buffer[8] = 0x02;
        sent += count;
    }
    packets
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

pub struct Cougar700k {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl Cougar700k {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "cougar-700k-evo".into(),
                vendor: "Cougar".into(),
                model: "Cougar 700K EVO Gaming Keyboard".into(),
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

impl RgbDevice for Cougar700k {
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
        for packet in direct_packets(colors) {
            device.write(&packet).map_err(io)?;
            thread::sleep(Duration::from_millis(1));
        }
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
        colors[112] = Color::new(4, 5, 6);
        let packets = direct_packets(&colors);
        assert_eq!(packets.len(), 9);
        assert_eq!(
            &packets[0][1..9],
            &[0x14, 0x2C, 0x0B, 0x00, 0xFF, 0x64, 0x00, 0x01]
        );
        assert_eq!(&packets[0][9..13], &[0, 1, 2, 3]);
        assert_eq!(packets[1][8], 0x02);
        assert_eq!(packets[8][8], 0x03);
        assert_eq!(&packets[8][9..13], &[151, 4, 5, 6]);
        assert_eq!(packets[8][13], KEYS[99]);
        assert_eq!(positions().len(), LEDS);
        assert_eq!(MATRIX.iter().filter(|led| **led != NA).count(), LEDS);
    }

    #[test]
    fn the_catalog_row_is_the_700k_evo() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (
                0x060B,
                0x7010,
                3,
                0xFF00,
                1,
                "Cougar 700K EVO Gaming Keyboard"
            )
        );
    }
}
