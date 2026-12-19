//! Trust GXT 180 mouse.
//!
//! Reports follow OpenRGB `TrustGXT180Controller` (GPL-2.0-or-later). The
//! mouse has no direct mode. A color write sends the static report: 64
//! bytes starting `03 06 BB AA 2A`, `0A` at byte 6, the color at bytes 8
//! through 10, mode `01` at byte 11, and brightness `05` at byte 13. The
//! mouse saves the mode, so an unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectTrustGXT180Controllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Trust GXT 180: {err}"))
}

fn static_report(color: Color) -> [u8; 64] {
    let mut report = [0u8; 64];
    report[0] = 0x03;
    report[1] = 0x06;
    report[2] = 0xBB;
    report[3] = 0xAA;
    report[4] = 0x2A;
    report[6] = 0x0A;
    report[8] = color.r;
    report[9] = color.g;
    report[10] = color.b;
    report[11] = 0x01;
    report[13] = 0x05;
    report
}

pub struct TrustGxt180 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<Color>,
}

impl TrustGxt180 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 1 || info.usage_page() != 0xFFA0 || info.usage() != 0x01 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "trust-gxt-180".into(),
                vendor: "Trust".into(),
                model: "Trust GXT 180".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Mouse".into(),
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

impl RgbDevice for TrustGxt180 {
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
        if self.last == Some(colors[0]) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&static_report(colors[0]))
            .map_err(io)?;
        drop(device);
        self.last = Some(colors[0]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_report_matches_openrgb() {
        let report = static_report(Color::new(1, 2, 3));
        assert_eq!(
            &report[..15],
            &[0x03, 0x06, 0xBB, 0xAA, 0x2A, 0x00, 0x0A, 0x00, 1, 2, 3, 0x01, 0x00, 0x05, 0x00]
        );
    }

    #[test]
    fn the_catalog_row_is_the_gxt_180() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x145F);
        assert_eq!(found[0].1, 0x0248);
        assert_eq!(found[0].2, 1);
        assert_eq!(found[0].4, 0xFFA0);
    }
}
