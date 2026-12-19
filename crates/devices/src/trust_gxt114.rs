//! Trust GXT 114 mouse.
//!
//! Reports follow OpenRGB `TrustGXT114Controller` (GPL-2.0-or-later). Open
//! reads feature report `04` and stays closed if the mouse does not answer.
//! The mouse has no direct mode. A color write sends the static report:
//! 154 bytes, report id `04`, mode `0x28`, brightness `0xA2`, and the color
//! at bytes 103 through 105. The constant bytes match OpenRGB. The mouse
//! saves the mode, so an unchanged frame is not written again. OpenRGB LED
//! updates send the mode color; the port sends the channel color so the
//! write shows.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectTrustGXT114Controllers";

const REPORT: usize = 154;

const MARK_FF: [usize; 21] = [
    101, 108, 109, 113, 114, 115, 117, 118, 119, 124, 127, 128, 131, 134, 135, 138, 139, 141, 142,
    143, 144,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Trust GXT 114: {err}"))
}

fn static_report(color: Color) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[0] = 0x04;
    report[8] = 0x4C;
    report[71] = 0x11;
    report[72] = 0xB0;
    report[74] = 0x89;
    report[75] = 0x0E;
    report[76] = 0x9D;
    report[77] = 0xA7;
    report[78] = 0xB7;
    report[79..=89].fill(0x80);
    report[93] = 0x28;
    report[96] = 0xA2;
    report[103] = color.r;
    report[104] = color.g;
    report[105] = color.b;
    for index in MARK_FF {
        report[index] = 0xFF;
    }
    report[148] = 0x58;
    report[149] = 0x30;
    report[150] = 0x31;
    report[151] = 0x30;
    report[152] = 0x31;
    report[153] = 0x30;
    report
}

pub struct TrustGxt114 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<Color>,
}

impl TrustGxt114 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 1 || info.usage_page() != 0xFF00 || info.usage() != 0x01 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        let mut probe = [0u8; REPORT];
        probe[0] = 0x04;
        let read = device.get_feature_report(&mut probe).map_err(io)?;
        if read == 0 {
            return Err(io("feature report did not answer"));
        }
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "trust-gxt-114".into(),
                vendor: "Trust".into(),
                model: "Trust GXT 114".into(),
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

impl RgbDevice for TrustGxt114 {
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
        assert_eq!(report[0], 0x04);
        assert_eq!(report[8], 0x4C);
        assert_eq!(&report[71..73], &[0x11, 0xB0]);
        assert_eq!(&report[74..80], &[0x89, 0x0E, 0x9D, 0xA7, 0xB7, 0x80]);
        assert_eq!(report[89], 0x80);
        assert_eq!(report[90], 0x00);
        assert_eq!(report[93], 0x28);
        assert_eq!(report[96], 0xA2);
        assert_eq!(&report[103..106], &[1, 2, 3]);
        assert_eq!(report[101], 0xFF);
        assert_eq!(&report[148..154], &[0x58, 0x30, 0x31, 0x30, 0x31, 0x30]);
    }

    #[test]
    fn the_catalog_row_is_the_gxt_114() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x145F);
        assert_eq!(found[0].1, 0x026D);
        assert_eq!(found[0].2, 1);
        assert_eq!(found[0].4, 0xFF00);
    }
}
