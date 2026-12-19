//! ViewSonic XG270QG and XG271QG monitors.
//!
//! Reports follow OpenRGB `VS_XG270QG_Controller` (GPL-2.0-or-later). There
//! is no direct mode. Static color is a 32-byte feature report that starts
//! with `02`. The downward LEDs are mode `01` and red, green, blue, then
//! `00 0A 00`. The rear LEDs use the same layout in the next seven bytes.
//! The monitor saves the color, so an unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectViewSonicQG";

const LEDS: usize = 2;
const STATIC: u8 = 0x01;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("ViewSonic monitor: {err}"))
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x5020 => Some("ViewSonic Monitor XG270QG"),
        0xA004 => Some("ViewSonic Monitor XG271QG"),
        _ => None,
    }
}

fn static_report(base: Color, rear: Color) -> [u8; 32] {
    let mut report = [0u8; 32];
    report[0] = 0x02;
    report[1] = STATIC;
    report[2] = base.r;
    report[3] = base.g;
    report[4] = base.b;
    report[6] = 0x0A;
    report[8] = STATIC;
    report[9] = rear.r;
    report[10] = rear.g;
    report[11] = rear.b;
    report[13] = 0x0A;
    report[15] = 0x01;
    report
}

pub struct ViewSonicQg {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<[Color; LEDS]>,
}

impl ViewSonicQg {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let model = model_name(info.product_id()).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("viewsonic-qg-{:04x}", info.product_id()),
                vendor: "ViewSonic".into(),
                model: model.into(),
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

impl RgbDevice for ViewSonicQg {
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
        self.device
            .lock()
            .map_err(io)?
            .send_feature_report(&static_report(frame[0], frame[1]))
            .map_err(io)?;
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
        assert_eq!(report.len(), 32);
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in &found {
            assert_eq!(model_name(row.1 as u16), Some(row.7));
        }
        let qg = found.iter().find(|row| row.1 == 0x5020).unwrap();
        assert_eq!((qg.0, qg.2, qg.4, qg.5), (0x0416, 0, 0xFF00, 1));
        let qg271 = found.iter().find(|row| row.1 == 0xA004).unwrap();
        assert_eq!((qg271.0, qg271.2, qg271.4), (0x0543, 0, 0x0001));
    }
}
