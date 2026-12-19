//! Holtek USB Gaming Mouse.
//!
//! Reports follow OpenRGB `HoltekA070Controller` (GPL-2.0-or-later).
//! Color is an 8-byte feature report `07 0A 00` followed by red, green,
//! and blue. The save byte stays `00`. The mode report is not sent on a
//! color update. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectHoltekA070Controllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Holtek USB Gaming Mouse: {err}"))
}

fn color_report(color: Color) -> [u8; 8] {
    [0x07, 0x0A, 0x00, color.r, color.g, color.b, 0x00, 0x00]
}

pub struct HoltekA070 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl HoltekA070 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "holtek-a070".into(),
                vendor: "Holtek".into(),
                model: "Holtek USB Gaming Mouse".into(),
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

impl RgbDevice for HoltekA070 {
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
        device
            .send_feature_report(&color_report(colors[0]))
            .map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_report_matches_openrgb() {
        assert_eq!(
            color_report(Color::new(1, 2, 3)),
            [0x07, 0x0A, 0x00, 1, 2, 3, 0x00, 0x00]
        );
    }

    #[test]
    fn the_catalog_row_is_the_holtek_mouse() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x04D9, 0xA070, 1, 0xFF00, 2, "Holtek USB Gaming Mouse")
        );
    }
}
