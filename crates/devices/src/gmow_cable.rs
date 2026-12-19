//! Glorious Model O / O- Wireless and Model D / D- Wireless, cable and dongle.
//!
//! Reports follow OpenRGB `SinowealthGMOWController` (GPL-2.0-or-later). Cable
//! and dongle share the color packets and differ only in the firmware query,
//! which this driver does not send. There is no direct mode. Static color is
//! three 65-byte feature reports: mode `0x04` with the RGB triple, then wired
//! brightness, then wireless brightness. A black color is sent as red 1,
//! matching OpenRGB. Each report is preceded by a 50 ms pause. The mouse
//! stores the color, so an unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectGMOW_Cable";
pub const DETECTOR_DONGLE: &str = "DetectGMOW_Dongle";

const PACKET_SIZE: usize = 65;
const MODE_STATIC: u8 = 0x04;
const BRIGHTNESS: u8 = 0xFF;
const PAUSE: Duration = Duration::from_millis(50);

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Glorious wireless mouse: {err}"))
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x2011 | 0x2022 => Some("Glorious Model O / O- Wireless"),
        0x2012 | 0x2023 => Some("Glorious Model D / D- Wireless"),
        _ => None,
    }
}

fn is_dongle(pid: u16) -> bool {
    matches!(pid, 0x2022 | 0x2023)
}

fn visible(color: Color) -> Color {
    if color.r == 0 && color.g == 0 && color.b == 0 {
        Color::new(1, 0, 0)
    } else {
        color
    }
}

fn static_reports(color: Color) -> [[u8; PACKET_SIZE]; 3] {
    let color = visible(color);
    let mut mode = [0u8; PACKET_SIZE];
    mode[0x03] = 0x02;
    mode[0x04] = 0x05;
    mode[0x05] = 0x02;
    mode[0x07] = 0x01;
    mode[0x08] = 0xFF;
    mode[0x09] = MODE_STATIC;
    mode[0x0B] = 0x09;
    mode[0x0C] = color.r;
    mode[0x0D] = color.g;
    mode[0x0E] = color.b;

    let mut wired = [0u8; PACKET_SIZE];
    wired[0x03] = 0x02;
    wired[0x04] = 0x02;
    wired[0x05] = 0x02;
    wired[0x06] = 0x02;
    wired[0x07] = 0x01;
    wired[0x08] = BRIGHTNESS;

    let mut wireless = wired;
    wireless[0x07] = 0x00;
    [mode, wired, wireless]
}

pub struct GmowCable {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<Color>,
}

impl GmowCable {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let model = model_name(info.product_id()).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!(
                    "gmow-{}-{:04x}",
                    if is_dongle(info.product_id()) {
                        "dongle"
                    } else {
                        "cable"
                    },
                    info.product_id()
                ),
                vendor: "Glorious".into(),
                model: model.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: model.into(),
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

impl RgbDevice for GmowCable {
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
        let color = colors.first().copied().unwrap_or(Color::BLACK);
        if self.last == Some(color) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        for report in static_reports(color) {
            thread::sleep(PAUSE);
            device.send_feature_report(&report).map_err(io)?;
        }
        self.last = Some(color);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_reports_match_openrgb() {
        let reports = static_reports(Color::new(0x11, 0x22, 0x33));
        assert_eq!(reports[0][0x03], 0x02);
        assert_eq!(reports[0][0x04], 0x05);
        assert_eq!(reports[0][0x05], 0x02);
        assert_eq!(reports[0][0x07], 0x01);
        assert_eq!(reports[0][0x08], 0xFF);
        assert_eq!(reports[0][0x09], 0x04);
        assert_eq!(reports[0][0x0B], 0x09);
        assert_eq!(&reports[0][0x0C..0x0F], &[0x11, 0x22, 0x33]);
        assert_eq!(
            &reports[1][0x03..0x09],
            &[0x02, 0x02, 0x02, 0x02, 0x01, 0xFF]
        );
        assert_eq!(reports[2][0x07], 0x00);
        assert_eq!(reports[2][0x08], 0xFF);
        let black = static_reports(Color::BLACK);
        assert_eq!(&black[0][0x0C..0x0F], &[0x01, 0x00, 0x00]);
        assert_eq!(reports[0].len(), 65);
    }

    #[test]
    fn every_catalog_row_maps() {
        let cable: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(cable.len(), 2);
        for row in cable {
            assert_eq!(row.0, 0x258A);
            assert_eq!(row.4, 0xFFFF);
            assert_eq!(row.5, 0x0000);
            assert!(!is_dongle(row.1 as u16));
            assert_eq!(model_name(row.1 as u16), Some(row.7));
        }
        let dongle: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR_DONGLE)
            .collect();
        assert_eq!(dongle.len(), 2);
        for row in &dongle {
            assert_eq!(row.0, 0x258A);
            assert_eq!(row.4, 0xFFFF);
            assert!(is_dongle(row.1 as u16));
            assert_eq!(model_name(row.1 as u16), Some(row.7));
        }
        assert_eq!(
            dongle.iter().find(|row| row.1 == 0x2022).map(|row| row.5),
            Some(0x0001)
        );
        assert_eq!(
            dongle.iter().find(|row| row.1 == 0x2023).map(|row| row.5),
            Some(0x0000)
        );
    }
}
