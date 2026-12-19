//! EK Loop Connect LED controller.
//!
//! Reports follow OpenRGB `EKController` (GPL-2.0-or-later). There is no
//! direct mode. Static color is a 63-byte write that starts with the
//! OpenRGB static template, then red, green, and blue at bytes 16
//! through 18. Byte 10 is `10`, byte 47 is `FF`, and byte 48 is `00`.
//! The controller saves the color, so an unchanged frame is not written
//! again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectEKControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("EK Loop Connect: {err}"))
}

fn static_packet(color: Color) -> [u8; 63] {
    let mut packet = [0u8; 63];
    packet[..16].copy_from_slice(&[
        0x10, 0x12, 0x29, 0xAA, 0x01, 0x10, 0xA2, 0x60, 0x00, 0x10, 0x20, 0x01, 0x01, 0x00, 0xFF,
        0x64,
    ]);
    packet[14] = 0x00;
    packet[16] = color.r;
    packet[17] = color.g;
    packet[18] = color.b;
    packet[10] = 0x10;
    packet[47] = 0xFF;
    packet[48] = 0x00;
    packet
}

pub struct EkLoop {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<Color>,
}

impl EkLoop {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 0 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "ek-loop-connect".into(),
                vendor: "EK".into(),
                model: "EK Loop Connect".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "LED".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            last: None,
        })
    }
}

impl RgbDevice for EkLoop {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        if self.last == Some(colors[0]) {
            return Ok(());
        }
        self.device
            .lock()
            .map_err(io)?
            .write(&static_packet(colors[0]))
            .map_err(io)?;
        self.last = Some(colors[0]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_packet_matches_openrgb() {
        let packet = static_packet(Color::new(1, 2, 3));
        assert_eq!(
            &packet[..19],
            &[
                0x10, 0x12, 0x29, 0xAA, 0x01, 0x10, 0xA2, 0x60, 0x00, 0x10, 0x10, 0x01, 0x01, 0x00,
                0x00, 0x64, 1, 2, 3
            ]
        );
        assert_eq!(packet[47], 0xFF);
        assert_eq!(packet[48], 0x00);
    }

    #[test]
    fn the_catalog_row_is_the_loop_connect() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x0483, 0x5750, 0, 0xFFA0, 1, "EK Loop Connect")
        );
    }
}
