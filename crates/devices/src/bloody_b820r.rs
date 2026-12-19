//! A4Tech Bloody B820R keyboard.
//!
//! Reports follow OpenRGB `BloodyB820RController` (GPL-2.0-or-later).
//! Feature reports are 64 bytes and start `07 03 06`. Opening sends mode
//! `01`, then mode `00` with `01` at byte 8. Closing sends the same pair
//! with `00` at byte 8. Direct color is six reports. Red uses modes `07`
//! and `08`, green `09` and `0A`, and blue `0B` and `0C`. Color bytes start
//! at byte 6. The first report of each color holds 58 keys and the second
//! holds the remaining 46. The layout is the 104-key ANSI matrix. Nothing
//! is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectBloodyB820R";

const LEDS: usize = 104;
const WIDTH: usize = 21;
const HEIGHT: usize = 6;
const FIRST: usize = 58;
const NA: u16 = 0xFFFF;

const MATRIX: [u16; WIDTH * HEIGHT] = [
    0, NA, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, NA, NA, NA, NA, 13, 14, 15, 16, 17, 18, 19, 20,
    21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44,
    45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68,
    69, 70, NA, NA, NA, NA, 71, 72, 73, NA, 74, NA, 75, 76, 77, 78, 79, 80, 81, 82, 83, 84, 85, NA,
    NA, 86, NA, 87, 88, 89, 90, 91, 92, 93, 94, NA, NA, NA, NA, NA, NA, 95, 96, 97, 98, 99, 100,
    101, 102, NA, 103, NA,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Bloody B820R: {err}"))
}

fn control(mode: u8, data: Option<u8>) -> [u8; 64] {
    let mut report = [0u8; 64];
    report[0] = 0x07;
    report[1] = 0x03;
    report[2] = 0x06;
    report[3] = mode;
    if let Some(data) = data {
        report[8] = data;
    }
    report
}

fn color_reports(colors: &[Color]) -> [[u8; 64]; 6] {
    let modes = [0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C];
    let mut reports = [[0u8; 64]; 6];
    for (index, report) in reports.iter_mut().enumerate() {
        report[0] = 0x07;
        report[1] = 0x03;
        report[2] = 0x06;
        report[3] = modes[index];
    }
    for (index, color) in colors.iter().enumerate() {
        let half = usize::from(index >= FIRST);
        let slot = 6 + index % FIRST;
        let channels = [color.r, color.g, color.b];
        for (channel, value) in channels.iter().enumerate() {
            reports[half + channel * 2][slot] = *value;
        }
    }
    reports
}

fn positions() -> Vec<Point2D> {
    let mut out = vec![Point2D { x: 0.0, y: 0.0 }; LEDS];
    for (cell, led) in MATRIX.iter().enumerate() {
        if *led == NA {
            continue;
        }
        out[usize::from(*led)] = Point2D {
            x: (cell % WIDTH) as f32 / (WIDTH - 1) as f32,
            y: (cell / WIDTH) as f32 / (HEIGHT - 1) as f32,
        };
    }
    out
}

fn take_control(device: &HidDevice, gain: bool) -> Result<(), DeviceError> {
    device
        .send_feature_report(&control(0x01, None))
        .map_err(io)?;
    device
        .send_feature_report(&control(0x00, Some(u8::from(gain))))
        .map_err(io)?;
    Ok(())
}

pub struct BloodyB820R {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: Vec<Point2D>,
}

impl BloodyB820R {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        take_control(&device, true)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "bloody-b820r".into(),
                vendor: "A4Tech".into(),
                model: "Bloody B820R".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Keyboard".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            positions: positions(),
        })
    }
}

impl Drop for BloodyB820R {
    fn drop(&mut self) {
        if let Ok(device) = self.device.lock() {
            let _ = take_control(&device, false);
        }
    }
}

impl RgbDevice for BloodyB820R {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        for report in color_reports(colors) {
            device.send_feature_report(&report).map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_reports_split_red_green_and_blue() {
        assert_eq!(&control(0x01, None)[..4], &[0x07, 0x03, 0x06, 0x01]);
        assert_eq!(control(0x00, Some(0x01))[8], 0x01);
        let mut colors = [Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        colors[58] = Color::new(4, 5, 6);
        let reports = color_reports(&colors);
        assert_eq!(&reports[0][..7], &[0x07, 0x03, 0x06, 0x07, 0x00, 0x00, 1]);
        assert_eq!(reports[1][6], 4);
        assert_eq!(reports[2][6], 2);
        assert_eq!(reports[3][6], 5);
        assert_eq!(reports[4][6], 3);
        assert_eq!(reports[5][6], 6);
        assert_eq!(positions().len(), LEDS);
        assert_eq!(MATRIX.iter().filter(|led| **led != NA).count(), LEDS);
    }

    #[test]
    fn the_catalog_row_is_the_b820r() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x09DA, 0xFA10, 2, 0xFF52, 0x0210, "Bloody B820R")
        );
    }
}
