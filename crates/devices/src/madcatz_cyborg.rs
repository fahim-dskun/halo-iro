//! MadCatz Cyborg Gaming Light.
//!
//! Reports follow OpenRGB `MadCatzCyborgController` (GPL-2.0-or-later).
//! Open sends enable feature `A1 00` and intensity feature `A6 00 64`.
//! Color is a 9-byte feature report `A2 00` followed by red, green,
//! blue, and four zero bytes. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectMadCatzCyborgControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("MadCatz Cyborg: {err}"))
}

fn enable_packet() -> [u8; 2] {
    [0xA1, 0x00]
}

fn intensity_packet() -> [u8; 3] {
    [0xA6, 0x00, 100]
}

fn color_packet(color: Color) -> [u8; 9] {
    [
        0xA2, 0x00, color.r, color.g, color.b, 0x00, 0x00, 0x00, 0x00,
    ]
}

pub struct MadCatzCyborg {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl MadCatzCyborg {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        device.send_feature_report(&enable_packet()).map_err(io)?;
        device
            .send_feature_report(&intensity_packet())
            .map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "madcatz-cyborg".into(),
                vendor: "MadCatz".into(),
                model: "MadCatz Cyborg Gaming Light".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Cyborg".into(),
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

impl RgbDevice for MadCatzCyborg {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&color_packet(colors[0]))
            .map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        assert_eq!(enable_packet(), [0xA1, 0x00]);
        assert_eq!(intensity_packet(), [0xA6, 0x00, 100]);
        assert_eq!(
            color_packet(Color::new(1, 2, 3)),
            [0xA2, 0x00, 1, 2, 3, 0x00, 0x00, 0x00, 0x00]
        );
    }

    #[test]
    fn the_catalog_row_is_the_cyborg() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].7),
            (0x06A3, 0x0DC5, "MadCatz Cyborg Gaming Light")
        );
    }
}
