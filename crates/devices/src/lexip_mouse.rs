//! Lexip Np93 ALPHA mouse.
//!
//! Reports follow OpenRGB `LexipMouseController` (GPL-2.0-or-later).
//! The color packet is a 64-byte interrupt write with a leading zero.
//! Bytes `01` and `02` are `24 01`, the color is at bytes `03` through
//! `05`, and bytes `07` and `08` are `64 80`. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectLexipMouseControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Lexip mouse: {err}"))
}

fn direct_packet(color: Color) -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0x01] = 0x24;
    packet[0x02] = 0x01;
    packet[0x03] = color.r;
    packet[0x04] = color.g;
    packet[0x05] = color.b;
    packet[0x07] = 0x64;
    packet[0x08] = 0x80;
    packet
}

pub struct LexipMouse {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl LexipMouse {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "lexip-np93-alpha".into(),
                vendor: "Lexip".into(),
                model: "Np93 ALPHA - Gaming Mouse".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Mouse".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for LexipMouse {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        device.write(&direct_packet(colors[0])).map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packet_matches_openrgb() {
        let packet = direct_packet(Color::new(1, 2, 3));
        assert_eq!(&packet[..9], &[0x00, 0x24, 0x01, 1, 2, 3, 0x00, 0x64, 0x80]);
        assert!(packet[9..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_catalog_row_is_the_np93() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (
                0x04D8,
                0xFD0A,
                0x0000,
                0x0001,
                0x0002,
                "Np93 ALPHA - Gaming Mouse"
            )
        );
    }
}
