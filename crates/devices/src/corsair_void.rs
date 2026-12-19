//! Corsair Void Pro Wireless and Void Pro USB headsets.
//!
//! Reports follow OpenRGB `CorsairVoidController` (GPL-2.0-or-later). Lighting
//! moves to the host with report `C8 01` and returns to the firmware with
//! `C8 00`. Each earcup color is six register writes in one `CB` report. Host
//! control is requested again every second while colors are sent, because a
//! headset that is switched off and on returns to firmware lighting. Nothing
//! is saved. Closing the device gives lighting back to the firmware so the
//! mic mute LED works again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const DETECTOR: &str = "DetectCorsairVoidControllers";

const LIGHTING_REPORT: u8 = 0xC8;
const LIGHTING_FIRMWARE: u8 = 0x00;
const LIGHTING_HOST: u8 = 0x01;
const REGISTER_REPORT: u8 = 0xCB;
const REGISTER_COUNT: u8 = 0x06;
const REFRESH: Duration = Duration::from_millis(1000);

const LEFT_GREEN: u8 = 0x16;
const LEFT_BLUE: u8 = 0x17;
const RIGHT_GREEN: u8 = 0x18;
const RIGHT_BLUE: u8 = 0x19;
const LEFT_RED: u8 = 0x1C;
const RIGHT_RED: u8 = 0x1D;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Corsair Void: {err}"))
}

fn lighting_report(owner: u8) -> [u8; 3] {
    [LIGHTING_REPORT, owner, 0]
}

fn color_report(left: Color, right: Color) -> [u8; 20] {
    let mut report = [0u8; 20];
    report[0] = REGISTER_REPORT;
    report[1] = REGISTER_COUNT;
    report[2] = LEFT_RED;
    report[3] = left.r;
    report[4] = LEFT_GREEN;
    report[5] = left.g;
    report[6] = LEFT_BLUE;
    report[7] = left.b;
    report[8] = RIGHT_RED;
    report[9] = right.r;
    report[10] = RIGHT_GREEN;
    report[11] = right.g;
    report[12] = RIGHT_BLUE;
    report[13] = right.b;
    report
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x0A14 | 0x0A1A => Some("Corsair Void Pro Wireless"),
        0x0A17 | 0x0A1D => Some("Corsair Void Pro USB"),
        _ => None,
    }
}

pub struct CorsairVoid {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    colors: [Color; 2],
    host_control: bool,
    last_host_request: Option<Instant>,
}

impl CorsairVoid {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let model = model_name(info.product_id()).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        let channel = |index: usize, label: &str| ChannelInfo {
            index,
            default_sync_mode: DeviceSyncMode::FullDynamic,
            hardware_label: label.into(),
            default_led_count: 1,
            max_led_count: 1,
            resizable: false,
            requires_user_mapping: false,
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("corsair-void-{:04x}", info.product_id()),
                vendor: "Corsair".into(),
                model: model.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![channel(0, "Left Earcup"), channel(1, "Right Earcup")],
            },
            device: Mutex::new(device),
            colors: [Color::BLACK; 2],
            host_control: false,
            last_host_request: None,
        })
    }

    fn write_report(device: &HidDevice, report: &[u8]) -> Result<(), DeviceError> {
        device.write(report).map_err(io)?;
        Ok(())
    }

    fn host_request_due(&self) -> bool {
        !self.host_control
            || self
                .last_host_request
                .is_none_or(|at| at.elapsed() >= REFRESH)
    }
}

impl RgbDevice for CorsairVoid {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Headset)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index > 1 {
            return Err(DeviceError::InvalidChannel(index));
        }
        self.colors[index] = colors.first().copied().unwrap_or(Color::BLACK);
        let report = color_report(self.colors[0], self.colors[1]);
        let due = self.host_request_due();
        if due {
            let device = self.device.lock().map_err(io)?;
            Self::write_report(&device, &lighting_report(LIGHTING_HOST))?;
            drop(device);
            self.host_control = true;
            self.last_host_request = Some(Instant::now());
        }
        let device = self.device.lock().map_err(io)?;
        Self::write_report(&device, &report)
    }
}

impl Drop for CorsairVoid {
    fn drop(&mut self) {
        if !self.host_control {
            return;
        }
        if let Ok(device) = self.device.lock() {
            let _ = Self::write_report(&device, &lighting_report(LIGHTING_FIRMWARE));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earcup_colors_match_the_openrgb_register_report() {
        assert_eq!(lighting_report(LIGHTING_HOST), [0xC8, 0x01, 0x00]);
        assert_eq!(lighting_report(LIGHTING_FIRMWARE), [0xC8, 0x00, 0x00]);
        let report = color_report(Color::new(1, 2, 3), Color::new(4, 5, 6));
        assert_eq!(
            report,
            [0xCB, 0x06, 0x1C, 1, 0x16, 2, 0x17, 3, 0x1D, 4, 0x18, 5, 0x19, 6, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 4);
        for row in &found {
            assert_eq!(row.0, 0x1B1C);
            assert_eq!(row.4, 0xFFC5);
            assert_eq!(row.5, 0x0001);
            assert_eq!(model_name(row.1 as u16), Some(row.7));
        }
        assert_eq!(model_name(0x0A14), Some("Corsair Void Pro Wireless"));
        assert_eq!(model_name(0x0A17), Some("Corsair Void Pro USB"));
    }
}
