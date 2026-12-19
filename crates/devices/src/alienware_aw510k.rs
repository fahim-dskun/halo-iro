//! Alienware AW510K keyboard.
//!
//! Reports follow OpenRGB `AlienwareAW510KController` (GPL-2.0-or-later).
//! The wire format matches the AW410K: commit on open, then initialize,
//! feature `05 01 51 00`, commit, and feature `0E` with the LED count.
//! Each color write holds four keys. 106 LEDs pad with two zero keys, which
//! fills the last packet. OpenRGB sends only keys whose color changed. The
//! port sends every key, because each frame starts with initialize. Nothing
//! is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectAlienwareAW510KControllers";

const LEDS: usize = 106;
const WIDTH: usize = 24;
const HEIGHT: usize = 7;

const IDS: [u8; LEDS] = [
    0xB0, 0x98, 0x90, 0x88, 0x80, 0x70, 0x68, 0x60, 0x58, 0x50, 0x48, 0x40, 0x38, 0x30, 0x28, 0x20,
    0x18, 0xB1, 0xA1, 0x99, 0x91, 0x89, 0x81, 0x79, 0x71, 0x69, 0x61, 0x59, 0x51, 0x49, 0x39, 0x31,
    0x29, 0x21, 0x19, 0x11, 0x09, 0x01, 0xB2, 0xA2, 0x9A, 0x92, 0x8A, 0x82, 0x7A, 0x72, 0x6A, 0x62,
    0x5A, 0x52, 0x4A, 0x42, 0x32, 0x2A, 0x22, 0x1A, 0x12, 0x0A, 0xB3, 0xA3, 0x9B, 0x93, 0x8B, 0x83,
    0x7B, 0x73, 0x6B, 0x63, 0x5B, 0x53, 0x43, 0x1B, 0x13, 0x0B, 0x03, 0xB4, 0xA4, 0x9C, 0x94, 0x8C,
    0x84, 0x7C, 0x74, 0x6C, 0x64, 0x5C, 0x4C, 0x2C, 0x1C, 0x14, 0x0C, 0xB5, 0xAD, 0xA5, 0x85, 0x65,
    0x5D, 0x55, 0x4D, 0x35, 0x2D, 0x25, 0x1D, 0x0D, 0x05, 0x07,
];

const NA: u16 = 0xFFFF;
const MATRIX: [u16; WIDTH * HEIGHT] = [
    0, NA, 1, 2, 3, 4, NA, 5, 6, 7, 8, 9, 10, 11, 12, NA, 13, 14, 15, NA, 16, NA, NA, NA, 17, 18,
    19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, NA, NA, 31, 32, 33, NA, 34, 35, 36, 37, 38, NA,
    39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, NA, 52, 53, 54, NA, 55, 56, 57, 74, 58, NA,
    59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, NA, 70, NA, NA, NA, NA, NA, 71, 72, 73, NA, 75, NA,
    NA, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, 86, NA, NA, NA, 87, NA, NA, 88, 89, 90, 104, 91,
    NA, 92, 93, NA, 94, NA, NA, NA, NA, NA, 95, 96, 97, 98, NA, 99, 100, 101, NA, 102, NA, 103, NA,
    NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 105, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, NA,
    NA,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Alienware AW510K: {err}"))
}

fn commit() -> [u8; 65] {
    let mut report = [0u8; 65];
    report[1] = 0x05;
    report[2] = 0x01;
    report[10] = 0x10;
    report[11] = 0x0A;
    report[12] = 0x01;
    report[13] = 0x02;
    report[14] = 0x01;
    report
}

fn initialize() -> [u8; 65] {
    let mut report = [0u8; 65];
    report[1] = 0x0E;
    report[2] = 0x01;
    report[4] = 0x01;
    report[5] = 0xAD;
    report[6] = 0x80;
    report[7] = 0x10;
    report[8] = 0xA5;
    report[10] = 0x0A;
    report[18] = 0x01;
    report
}

fn feature(a: u8, b: u8, c: u8, d: u8) -> [u8; 65] {
    let mut report = [0u8; 65];
    report[1] = a;
    report[2] = b;
    report[3] = c;
    report[4] = d;
    report
}

fn key_packet(index: u8, keys: &[(u8, Color)]) -> [u8; 65] {
    let mut report = [0u8; 65];
    report[1] = 0x0E;
    report[2] = 0x01;
    report[4] = index;
    for (slot, (id, color)) in keys.iter().enumerate() {
        let at = 5 + slot * 15;
        report[at] = *id;
        report[at + 1] = 0x81;
        report[at + 3] = 0xA5;
        report[at + 5] = 0x0A;
        report[at + 6] = color.r;
        report[at + 7] = color.g;
        report[at + 8] = color.b;
        report[at + 13] = 0x01;
    }
    report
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

fn write_pause(device: &HidDevice, report: &[u8; 65], ms: u64) -> Result<(), DeviceError> {
    device.write(report).map_err(io)?;
    thread::sleep(Duration::from_millis(ms));
    Ok(())
}

fn feature_pause(device: &HidDevice, report: &[u8; 65]) -> Result<(), DeviceError> {
    device.send_feature_report(report).map_err(io)?;
    thread::sleep(Duration::from_millis(10));
    Ok(())
}

pub struct AlienwareAw510k {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl AlienwareAw510k {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        write_pause(&device, &commit(), 20)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "alienware-aw510k".into(),
                vendor: "Alienware".into(),
                model: "Alienware AW510K".into(),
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

impl RgbDevice for AlienwareAw510k {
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
        write_pause(&device, &initialize(), 2)?;
        feature_pause(&device, &feature(0x05, 0x01, 0x51, 0x00))?;
        write_pause(&device, &commit(), 20)?;
        feature_pause(&device, &feature(0x0E, LEDS as u8, 0x00, 0x01))?;
        let mut keys: Vec<(u8, Color)> = IDS.iter().copied().zip(colors.iter().copied()).collect();
        while !keys.len().is_multiple_of(4) {
            keys.push((0, Color::BLACK));
        }
        for (packet, chunk) in keys.chunks(4).enumerate() {
            device
                .write(&key_packet((packet + 1) as u8, chunk))
                .map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        assert_eq!(&commit()[10..15], &[0x10, 0x0A, 0x01, 0x02, 0x01]);
        assert_eq!(
            &initialize()[1..9],
            &[0x0E, 0x01, 0x00, 0x01, 0xAD, 0x80, 0x10, 0xA5]
        );
        assert_eq!(&feature(0x0E, 106, 0, 1)[1..5], &[0x0E, 106, 0x00, 0x01]);
        let packet = key_packet(1, &[(0x07, Color::new(1, 2, 3))]);
        assert_eq!(packet[5], 0x07);
        assert_eq!(&packet[11..14], &[1, 2, 3]);
        assert_eq!(IDS.len(), LEDS);
        assert_eq!(IDS[105], 0x07);
        assert_eq!(positions().len(), LEDS);
        assert_eq!(MATRIX.iter().filter(|led| **led != NA).count(), LEDS);
    }

    #[test]
    fn the_catalog_row_is_the_aw510k() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x04F2, 0x1830, 2, 0xFF00, 0x0001, "Alienware AW510K")
        );
    }
}
