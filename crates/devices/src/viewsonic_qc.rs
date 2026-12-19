//! ViewSonic XG270QC monitor.
//!
//! Reports follow OpenRGB `VS_XG270QC_Controller` (GPL-2.0-or-later). There
//! is no direct mode. Static color is a 167-byte feature report that starts
//! with `02`. The downward LEDs are mode `01` and red, green, blue, then
//! `00 0A 00`. The rear LEDs use the same layout in the next seven bytes,
//! and byte 15 is `01`. The monitor saves the color, so an unchanged frame
//! is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectViewSonicQC";

const LEDS: usize = 2;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("ViewSonic XG270QC: {err}"))
}

fn static_report(base: Color, rear: Color) -> [u8; 167] {
    let mut report = [0u8; 167];
    report[0] = 0x02;
    report[1] = 0x01;
    report[2] = base.r;
    report[3] = base.g;
    report[4] = base.b;
    report[6] = 0x0A;
    report[8] = 0x01;
    report[9] = rear.r;
    report[10] = rear.g;
    report[11] = rear.b;
    report[13] = 0x0A;
    report[15] = 0x01;
    report
}

pub struct ViewSonicQc {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<[Color; LEDS]>,
}

impl ViewSonicQc {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 0 || info.usage_page() != 0x0001 || info.usage() != 0x00 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "viewsonic-xg270qc".into(),
                vendor: "ViewSonic".into(),
                model: "ViewSonic Monitor XG270QC".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Monitor".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            last: None,
        })
    }
}

impl RgbDevice for ViewSonicQc {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let frame = [colors[0], colors[1]];
        if self.last == Some(frame) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&static_report(frame[0], frame[1]))
            .map_err(io)?;
        drop(device);
        self.last = Some(frame);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_report_matches_openrgb() {
        let report = static_report(Color::new(1, 2, 3), Color::new(4, 5, 6));
        assert_eq!(
            &report[..16],
            &[0x02, 0x01, 1, 2, 3, 0x00, 0x0A, 0x00, 0x01, 4, 5, 6, 0x00, 0x0A, 0x00, 0x01]
        );
        assert!(report[16..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_catalog_row_is_the_xg270qc() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x0543);
        assert_eq!(found[0].1, 0xA002);
        assert_eq!(found[0].2, 0);
    }
}
