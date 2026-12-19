//! CLEVO laptop lightbar.
//!
//! Reports follow OpenRGB `ClevoLightbarController` (GPL-2.0-or-later).
//! Each command is an 8-byte feature report. Direct color is
//! `14 00 01` followed by red, green, and blue. The mode report is
//! `08 22`, mode `01`, inverted speed, brightness, and `01`. OpenRGB's
//! direct defaults are brightness 100 and speed 5, which the controller
//! sends as speed 6. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectClevoLightbarControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("CLEVO Lightbar: {err}"))
}

fn color_report(color: Color) -> [u8; 8] {
    [0x14, 0x00, 0x01, color.r, color.g, color.b, 0, 0]
}

fn direct_mode() -> [u8; 8] {
    [0x08, 0x22, 0x01, 0x06, 100, 0x01, 0, 0]
}

pub struct ClevoLightbar {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl ClevoLightbar {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "clevo-lightbar".into(),
                vendor: "CLEVO Computers".into(),
                model: "CLEVO Lightbar".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Lightbar".into(),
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

impl RgbDevice for ClevoLightbar {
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
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&color_report(colors[0]))
            .map_err(io)?;
        device.send_feature_report(&direct_mode()).map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_reports_match_openrgb() {
        assert_eq!(
            color_report(Color::new(1, 2, 3)),
            [0x14, 0x00, 0x01, 1, 2, 3, 0, 0]
        );
        assert_eq!(direct_mode(), [0x08, 0x22, 0x01, 0x06, 100, 0x01, 0, 0]);
    }

    #[test]
    fn the_catalog_row_is_the_lightbar() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].4, found[0].5, found[0].7),
            (0x048D, 0x7001, 0xFF03, 0x0002, "CLEVO Lightbar")
        );
    }
}
