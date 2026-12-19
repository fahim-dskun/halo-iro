//! Patriot Viper V550 mouse.
//!
//! Reports follow OpenRGB `PatriotViperMouseController` (GPL-2.0-or-later).
//! Open sends one 64-byte feature report that starts `01 00 12 12` and ends
//! with `EE`. Each LED is its own 64-byte feature report `01 13`, with the
//! LED index at byte `02`, `FF` at byte `03`, and red, green, blue at bytes
//! `04` through `06`. Byte `63` is the XOR of the first 63 bytes, then plus
//! one when that XOR is even and minus one when it is odd. The seven LEDs
//! are left, right, and the mouse wheel. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectPatriotViperMouseControllers";

const INIT: [u8; 64] = [
    0x01, 0x00, 0x12, 0x12, 0x00, 0x00, 0x00, 0x00, 0x70, 0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF,
    0xFF, 0xFF, 0xFF, 0xFF, 0x50, 0xDE, 0x8D, 0x77, 0x09, 0xDF, 0x8D, 0x77, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x30, 0x58, 0x7C, 0x77, 0x78, 0x81, 0x43, 0x00, 0x30, 0x58, 0x7C, 0x77,
    0x8C, 0x5D, 0x9B, 0x77, 0x00, 0x00, 0x3D, 0x00, 0x98, 0xF5, 0x19, 0x08, 0x00, 0x00, 0x00, 0xEE,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Patriot Viper V550: {err}"))
}

fn checksum(report: &[u8; 64]) -> u8 {
    let mut xor_value = 0u8;
    for byte in &report[..63] {
        xor_value ^= *byte;
    }
    if xor_value.is_multiple_of(2) {
        xor_value.wrapping_add(1)
    } else {
        xor_value.wrapping_sub(1)
    }
}

fn led_packet(index: u8, color: Color) -> [u8; 64] {
    let mut report = [0u8; 64];
    report[0] = 0x01;
    report[1] = 0x13;
    report[2] = index;
    report[3] = 0xFF;
    report[4] = color.r;
    report[5] = color.g;
    report[6] = color.b;
    report[63] = checksum(&report);
    report
}

fn channel(index: usize, label: &str, leds: usize) -> ChannelInfo {
    ChannelInfo {
        index,
        default_sync_mode: DeviceSyncMode::FullDynamic,
        hardware_label: label.into(),
        default_led_count: leds,
        max_led_count: leds,
        resizable: false,
        requires_user_mapping: false,
    }
}

pub struct PatriotViper {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    frame: [Color; 7],
}

impl PatriotViper {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 2 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        device.send_feature_report(&INIT).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "patriot-viper-v550".into(),
                vendor: "Patriot".into(),
                model: "Patriot Viper V550".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![
                    channel(0, "Left", 3),
                    channel(1, "Right", 3),
                    channel(2, "Mousewheel", 1),
                ],
            },
            device: Mutex::new(device),
            frame: [Color::BLACK; 7],
        })
    }
}

impl RgbDevice for PatriotViper {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let start = match index {
            0 => 0,
            1 => 3,
            2 => 6,
            _ => return Err(DeviceError::InvalidChannel(index)),
        };
        let expected = if index == 2 { 1 } else { 3 };
        if colors.len() != expected {
            return Err(io("unexpected LED count"));
        }
        self.frame[start..start + expected].copy_from_slice(colors);
        let device = self.device.lock().map_err(io)?;
        for (led, color) in self.frame.iter().enumerate() {
            device
                .send_feature_report(&led_packet(led as u8, *color))
                .map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        assert_eq!(INIT[0], 0x01);
        assert_eq!(INIT[63], 0xEE);
        let packet = led_packet(0, Color::new(1, 2, 3));
        assert_eq!(&packet[..7], &[0x01, 0x13, 0x00, 0xFF, 1, 2, 3]);
        assert_eq!(packet[63], checksum(&packet));
        let mut probe = packet;
        probe[63] = 0;
        let mut xor_value = 0u8;
        for byte in &probe[..63] {
            xor_value ^= *byte;
        }
        let expected = if xor_value.is_multiple_of(2) {
            xor_value + 1
        } else {
            xor_value - 1
        };
        assert_eq!(packet[63], expected);
    }

    #[test]
    fn the_catalog_row_is_the_v550() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x0C45);
        assert_eq!(found[0].1, 0x7E18);
        assert_eq!(found[0].2, 2);
    }
}
