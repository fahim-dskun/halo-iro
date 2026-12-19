//! Tecknet M008 mouse.
//!
//! Reports follow OpenRGB `TecknetController` (GPL-2.0-or-later). Direct
//! color is a 16-byte feature report starting `02 04`. The mouse expects
//! inverted colors, so each channel is sent as 255 minus the requested
//! value. Brightness is high `03` and speed is `00`. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectTecknetControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Tecknet M008: {err}"))
}

fn direct_report(color: Color) -> [u8; 16] {
    let mut report = [0u8; 16];
    report[0] = 0x02;
    report[1] = 0x04;
    report[2] = 255 - color.r;
    report[3] = 255 - color.g;
    report[4] = 255 - color.b;
    report[5] = 0x03;
    report
}

pub struct Tecknet {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl Tecknet {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.usage_page() != 0xFFA0 || info.usage() != 0x01 {
            return Err(io("unexpected usage"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "tecknet-m008".into(),
                vendor: "Tecknet".into(),
                model: "Tecknet M008".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Logo".into(),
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

impl RgbDevice for Tecknet {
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
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&direct_report(colors[0]))
            .map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_report_inverts_the_color() {
        let report = direct_report(Color::new(1, 2, 3));
        assert_eq!(&report[..7], &[0x02, 0x04, 254, 253, 252, 0x03, 0x00]);
        assert!(report[7..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_catalog_row_is_the_m008() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x04D9);
        assert_eq!(found[0].1, 0xFC05);
        assert_eq!(found[0].4, 0xFFA0);
        assert_eq!(found[0].5, 0x01);
    }
}
