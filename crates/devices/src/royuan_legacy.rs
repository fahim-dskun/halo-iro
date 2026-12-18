//! Epomaker TH80 Pro and Attack Shark K86.
//!
//! Reports follow OpenRGB `EpomakerController` on the Royuan legacy profile
//! (GPL-2.0-or-later). One feature report sets always-on mode, brightness 4,
//! and a single RGB color. The checksum is the next power of two minus the
//! sum, minus one. The keyboard stores the color, so an unchanged frame is
//! not written again. USB ID 3151:4015 is left alone when the product name
//! says Akko, because that board is a different controller.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRoyuanLegacyKeyboardControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Royuan keyboard: {err}"))
}

fn checksum(bytes: &[u8]) -> u8 {
    let sum: u32 = bytes.iter().map(|byte| u32::from(*byte)).sum();
    let mut next = 1u32;
    while next < sum {
        next <<= 1;
    }
    next.wrapping_sub(sum).wrapping_sub(1) as u8
}

fn color_packet(color: Color) -> [u8; 65] {
    let mut packet = [0u8; 65];
    packet[1] = 0x07;
    packet[2] = 0x01;
    packet[3] = 0x04;
    packet[4] = 0x04;
    packet[5] = 0x07;
    packet[6] = color.r;
    packet[7] = color.g;
    packet[8] = color.b;
    packet[9] = checksum(&packet[1..9]);
    packet
}

pub const K86: &str = "DetectRoyuanK86KeyboardControllers";
pub struct RoyuanLegacy {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
    last: Option<Color>,
}

impl RoyuanLegacy {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Option<Self>, DeviceError> {
        if info.product_id() == 0x4015
            && info
                .product_string()
                .is_some_and(|product| product.contains("Akko"))
        {
            return Ok(None);
        }
        let dev = info.open_device(api).map_err(io)?;
        let vendor = if info.product_id() == 0x4015 {
            "Attack Shark"
        } else {
            "Epomaker"
        };
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("royuan-{:04x}", info.product_id()),
                vendor: vendor.into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: name.into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: Vec::new(),
            device: Mutex::new(dev),
            last: None,
        }))
    }
}

impl RgbDevice for RoyuanLegacy {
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
        let color = colors.first().copied().unwrap_or(Color::BLACK);
        if self.last == Some(color) {
            return Ok(());
        }
        let dev = self.device.lock().map_err(io)?;
        dev.send_feature_report(&color_packet(color)).map_err(io)?;
        self.last = Some(color);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_matches_openrgb() {
        let packet = color_packet(Color::new(255, 0, 0));
        assert_eq!(&packet[1..9], &[0x07, 0x01, 0x04, 0x04, 0x07, 255, 0, 0]);
        assert_eq!(packet[9], 0xE9);
        let exact = color_packet(Color::new(233, 0, 0));
        assert_eq!(exact[9], 0xFF);
        assert_eq!(packet.len(), 65);
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| matches!(row.6, DETECTOR | K86))
            .collect();
        assert_eq!(found.len(), 3);
        for row in found {
            assert!(matches!(row.1, 0x4010 | 0x4011 | 0x4015));
            assert_eq!(row.2, 2);
        }
    }
}
