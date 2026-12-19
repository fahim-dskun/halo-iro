//! Ionico keyboard and front light bar.
//!
//! Reports follow OpenRGB `IonicoController` (GPL-2.0-or-later). Direct mode is
//! a 9-byte feature report `00 08 02` plus mode, speed, brightness, and `0x08`.
//! The keyboard uses mode 1 and four zones. Each zone is feature report
//! `00 14 00`, zone number from 1, then red, green, blue. The light bar uses
//! mode `0x33` and 22 LEDs. Per-LED color starts with feature report `00 12`,
//! then a 65-byte write of red, blue, green triples from byte 1, then feature
//! report `00 12 00 01`. The 65-byte write holds 21 full triples and the red
//! byte of LED 22. Save-to-BIOS is never sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectIonicoControllers";

const FEATURE_SIZE: usize = 9;
const BAR_REPORT_SIZE: usize = 65;
const KEYBOARD_PID: u16 = 0xCE00;
const BAR_PID: u16 = 0x6005;
const KEYBOARD_LEDS: usize = 4;
const BAR_LEDS: usize = 22;
const BRIGHTNESS: u8 = 50;
const MODE_DIRECT: u8 = 1;
const MODE_BAR_DIRECT: u8 = 0x33;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Ionico: {err}"))
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        BAR_PID => Some("Ionico Light Bar"),
        KEYBOARD_PID => Some("Ionico Keyboard"),
        _ => None,
    }
}

fn led_count(pid: u16) -> Option<usize> {
    match pid {
        BAR_PID => Some(BAR_LEDS),
        KEYBOARD_PID => Some(KEYBOARD_LEDS),
        _ => None,
    }
}

fn mode_report(pid: u16) -> [u8; FEATURE_SIZE] {
    let mut report = [0u8; FEATURE_SIZE];
    report[1] = 0x08;
    report[2] = 0x02;
    report[3] = if pid == BAR_PID {
        MODE_BAR_DIRECT
    } else {
        MODE_DIRECT
    };
    report[5] = BRIGHTNESS;
    report[6] = 0x08;
    report
}

fn keyboard_color_report(zone: usize, color: Color) -> [u8; FEATURE_SIZE] {
    let mut report = [0u8; FEATURE_SIZE];
    report[1] = 0x14;
    report[3] = (zone + 1) as u8;
    report[4] = color.r;
    report[5] = color.g;
    report[6] = color.b;
    report
}

fn bar_begin_report() -> [u8; FEATURE_SIZE] {
    let mut report = [0u8; FEATURE_SIZE];
    report[1] = 0x12;
    report
}

fn bar_end_report() -> [u8; FEATURE_SIZE] {
    let mut report = [0u8; FEATURE_SIZE];
    report[1] = 0x12;
    report[3] = 0x01;
    report
}

fn bar_color_report(colors: &[Color]) -> [u8; BAR_REPORT_SIZE] {
    let mut report = [0u8; BAR_REPORT_SIZE];
    for (index, color) in colors.iter().enumerate() {
        let red = 1 + 3 * index;
        let blue = 2 + 3 * index;
        let green = 3 + 3 * index;
        if red < report.len() {
            report[red] = color.r;
        }
        if blue < report.len() {
            report[blue] = color.b;
        }
        if green < report.len() {
            report[green] = color.g;
        }
    }
    report
}

fn keyboard_positions() -> Vec<Point2D> {
    (0..KEYBOARD_LEDS)
        .map(|index| Point2D {
            x: index as f32 / (KEYBOARD_LEDS - 1) as f32,
            y: 0.5,
        })
        .collect()
}

pub struct Ionico {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    pid: u16,
    positions: Vec<Point2D>,
}

impl Ionico {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let count = led_count(pid).ok_or_else(|| io("unknown product"))?;
        let model = model_name(pid).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        device.send_feature_report(&mode_report(pid)).map_err(io)?;
        let keyboard = pid == KEYBOARD_PID;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("ionico-{pid:04x}"),
                vendor: "PCSpecialist".into(),
                model: model.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: model.into(),
                    default_led_count: count,
                    max_led_count: count,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            pid,
            positions: if keyboard {
                keyboard_positions()
            } else {
                Vec::new()
            },
        })
    }
}

impl RgbDevice for Ionico {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(if self.pid == KEYBOARD_PID {
            DeviceCategory::Keyboard
        } else {
            DeviceCategory::LedStrip
        })
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        let count = led_count(self.pid).unwrap_or(0);
        if colors.len() != count {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&mode_report(self.pid))
            .map_err(io)?;
        if self.pid == KEYBOARD_PID {
            for (zone, color) in colors.iter().enumerate() {
                device
                    .send_feature_report(&keyboard_color_report(zone, *color))
                    .map_err(io)?;
            }
        } else {
            device
                .send_feature_report(&bar_begin_report())
                .map_err(io)?;
            device.write(&bar_color_report(colors)).map_err(io)?;
            device.send_feature_report(&bar_end_report()).map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_reports_match_openrgb() {
        assert_eq!(
            mode_report(KEYBOARD_PID),
            [0x00, 0x08, 0x02, 0x01, 0x00, 50, 0x08, 0x00, 0x00]
        );
        assert_eq!(
            mode_report(BAR_PID),
            [0x00, 0x08, 0x02, 0x33, 0x00, 50, 0x08, 0x00, 0x00]
        );
        assert_eq!(
            keyboard_color_report(0, Color::new(1, 2, 3)),
            [0x00, 0x14, 0x00, 0x01, 1, 2, 3, 0x00, 0x00]
        );
        assert_eq!(
            keyboard_color_report(3, Color::new(4, 5, 6)),
            [0x00, 0x14, 0x00, 0x04, 4, 5, 6, 0x00, 0x00]
        );
        assert_eq!(bar_begin_report()[1], 0x12);
        assert_eq!(&bar_end_report()[1..4], &[0x12, 0x00, 0x01]);
        let mut colors = vec![Color::BLACK; BAR_LEDS];
        colors[0] = Color::new(1, 2, 3);
        colors[21] = Color::new(9, 8, 7);
        let report = bar_color_report(&colors);
        assert_eq!(&report[1..4], &[1, 3, 2]);
        assert_eq!(report[64], 9);
        assert_eq!(report.len(), 65);
        assert_eq!(keyboard_positions().len(), KEYBOARD_LEDS);
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in found {
            assert_eq!(row.0, 0x048D);
            assert_eq!(model_name(row.1 as u16), Some(row.7));
            assert!(led_count(row.1 as u16).is_some());
        }
        assert_eq!(found_usage(BAR_PID), Some((0xFF03, 0x0001)));
        assert_eq!(found_usage(KEYBOARD_PID), Some((0xFF12, 0x0001)));
    }

    fn found_usage(pid: u16) -> Option<(i32, i32)> {
        crate::generated_ids::HID
            .iter()
            .find(|row| row.6 == DETECTOR && row.1 == i32::from(pid))
            .map(|row| (row.4, row.5))
    }
}
