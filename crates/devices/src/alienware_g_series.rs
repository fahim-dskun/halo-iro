//! Dell G Series and Alienware laptop LED controller.
//!
//! Reports follow OpenRGB `AlienwareController` (GPL-2.0-or-later). Each
//! command is a 34-byte feature report. Byte 0 is the report id, byte 1 is
//! `0x03`, and byte 2 is the command. Opening reads the config report
//! `0x20 0x02`. The platform id is bytes 4 and 5, and the zone count is
//! byte 6 unless the platform is in the quirk table. The firmware report is
//! `0x20 0x00`. OpenRGB has no direct mode. A color update starts a
//! non-saved animation on slot `0xFFFF`, selects each hardware zone, adds a
//! static color action with duration `2000` and tempo `0x00FA`, then
//! finishes and plays the animation. Finish and play wait one second. Other
//! commands wait 60 ms. Dim is sent once at open with brightness `0`, which
//! is OpenRGB's default. The save animation is not sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectAlienwareControllers";

const REPORT: usize = 34;
const MAX_ZONES: usize = 25;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Dell G Series LED Controller: {err}"))
}

fn blank(command: u8) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[1] = 0x03;
    report[2] = command;
    report
}

fn report_request(subcommand: u8) -> [u8; REPORT] {
    let mut report = blank(0x20);
    report[3] = subcommand;
    report
}

fn user_anim(subcommand: u16, animation: u16) -> [u8; REPORT] {
    let mut report = blank(0x21);
    report[3] = (subcommand >> 8) as u8;
    report[4] = subcommand as u8;
    report[5] = (animation >> 8) as u8;
    report[6] = animation as u8;
    report
}

fn select_zone(zone: u8) -> [u8; REPORT] {
    let mut report = blank(0x23);
    report[3] = 1;
    report[5] = 1;
    report[6] = zone;
    report
}

fn static_action(color: Color) -> [u8; REPORT] {
    let mut report = blank(0x24);
    report[4] = 0x07;
    report[5] = 0xD0;
    report[6] = 0x00;
    report[7] = 0xFA;
    report[8] = color.r;
    report[9] = color.g;
    report[10] = color.b;
    report
}

fn dim_packet(zones: &[u8]) -> [u8; REPORT] {
    let mut report = blank(0x26);
    let count = zones.len().min(MAX_ZONES) as u16;
    report[4] = (count >> 8) as u8;
    report[5] = count as u8;
    report[6..6 + count as usize].copy_from_slice(&zones[..count as usize]);
    report
}

fn quirk_zones(platform: u16) -> Option<u8> {
    match platform {
        0x0104 => Some(12),
        0x0C01 | 0x0E03 | 0x0E07 | 0x0E0A => Some(4),
        0x0A01 => Some(16),
        _ => None,
    }
}

fn zone_ids(platform: u16, count: usize) -> Vec<u8> {
    match platform {
        0x0104 => vec![
            0x00, 0x01, 0x02, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C,
        ],
        0x0C01 | 0x0E03 => vec![0x00, 0x01, 0x02, 0x03],
        0x0E07 | 0x0E0A => vec![0x10, 0x11, 0x12, 0x13],
        _ => (0..count as u8).collect(),
    }
}

#[cfg(test)]
fn zone_names(platform: u16, count: usize) -> Vec<&'static str> {
    let names: &[&str] = match platform {
        0x0104 => &[
            "Alien Head",
            "Alienware Logo",
            "Touchpad",
            "Keyboard Right",
            "Keyboard Center Right",
            "Keyboard Center Left",
            "Keyboard Left",
            "Base Left",
            "Base Right",
            "Lid Left",
            "Lid Right",
            "Macro Keys",
        ],
        0x0C01 | 0x0E03 | 0x0E07 | 0x0E0A => &["Left", "Middle", "Right", "Numpad"],
        0x0A01 => &[
            "Left",
            "Center Left",
            "Center Right",
            "Right",
            "Light Bar 1",
            "Light Bar 2",
            "Light Bar 3",
            "Light Bar 4",
            "Light Bar 5",
            "Light Bar 6",
            "Light Bar 7",
            "Light Bar 8",
            "Light Bar 9",
            "Light Bar 10",
            "Light Bar 11",
            "Light Bar 12",
        ],
        _ => &[],
    };
    if names.len() == count {
        names.to_vec()
    } else {
        vec!["Unknown"; count]
    }
}

fn send(device: &HidDevice, report: &[u8; REPORT]) -> Result<[u8; REPORT], DeviceError> {
    device.send_feature_report(report).map_err(io)?;
    let wait = if report[2] == 0x21 && (report[4] == 0x02 || report[4] == 0x03) {
        1000
    } else {
        60
    };
    thread::sleep(Duration::from_millis(wait));
    let mut reply = [0u8; REPORT];
    device.get_feature_report(&mut reply).map_err(io)?;
    Ok(reply)
}

fn positions(count: usize) -> Vec<Point2D> {
    (0..count)
        .map(|index| Point2D {
            x: if count <= 1 {
                0.5
            } else {
                index as f32 / (count - 1) as f32
            },
            y: 0.5,
        })
        .collect()
}

pub struct AlienwareGSeries {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    zone_ids: Vec<u8>,
    positions: Vec<Point2D>,
    last: Option<Vec<Color>>,
}

impl AlienwareGSeries {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        let config = send(&device, &report_request(0x02))?;
        let platform = u16::from(config[4]) << 8 | u16::from(config[5]);
        let count = usize::from(quirk_zones(platform).unwrap_or(config[6]));
        if count == 0 {
            return Err(io("controller reported no zones"));
        }
        let _firmware = send(&device, &report_request(0x00))?;
        let ids = zone_ids(platform, count);
        let ids = if ids.len() == count {
            ids
        } else {
            (0..count as u8).collect()
        };
        for chunk in ids.chunks(MAX_ZONES) {
            let _ = send(&device, &dim_packet(chunk))?;
        }
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("alienware-g-{:04x}", info.product_id()),
                vendor: "Alienware".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Keyboard".into(),
                    default_led_count: count,
                    max_led_count: count,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            zone_ids: ids,
            positions: positions(count),
            last: None,
        })
    }
}

impl RgbDevice for AlienwareGSeries {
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
        if colors.len() != self.zone_ids.len() {
            return Err(io("unexpected LED count"));
        }
        if self.last.as_deref() == Some(colors) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        let started = send(&device, &user_anim(0x0001, 0xFFFF))?;
        if started[1] == 0 {
            return Err(io("controller did not start the animation"));
        }
        for (zone, color) in self.zone_ids.iter().zip(colors) {
            let _ = send(&device, &select_zone(*zone))?;
            let _ = send(&device, &static_action(*color))?;
        }
        let finished = send(&device, &user_anim(0x0003, 0xFFFF))?;
        if finished[1] == 0 || finished[5] != 0 {
            return Err(io("controller did not play the animation"));
        }
        drop(device);
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_animation_packets_match_openrgb() {
        assert_eq!(&report_request(0x02)[..4], &[0x00, 0x03, 0x20, 0x02]);
        assert_eq!(
            &user_anim(0x0001, 0xFFFF)[..9],
            &[0x00, 0x03, 0x21, 0x00, 0x01, 0xFF, 0xFF, 0x00, 0x00]
        );
        assert_eq!(
            &select_zone(0x10)[..7],
            &[0x00, 0x03, 0x23, 0x01, 0x00, 0x01, 0x10]
        );
        let action = static_action(Color::new(1, 2, 3));
        assert_eq!(
            &action[..11],
            &[0x00, 0x03, 0x24, 0x00, 0x07, 0xD0, 0x00, 0xFA, 1, 2, 3]
        );
        let dim = dim_packet(&[0x10, 0x11, 0x12, 0x13]);
        assert_eq!(
            &dim[..10],
            &[0x00, 0x03, 0x26, 0x00, 0x00, 0x04, 0x10, 0x11, 0x12, 0x13]
        );
        assert_eq!(quirk_zones(0x0E07), Some(4));
        assert_eq!(zone_ids(0x0E07, 4), vec![0x10, 0x11, 0x12, 0x13]);
        assert_eq!(zone_ids(0x0104, 12)[3], 0x04);
        assert_eq!(zone_names(0x0A01, 16).len(), 16);
        assert_eq!(positions(4).len(), 4);
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        assert!(found
            .iter()
            .all(|row| row.0 == 0x187C && row.7 == "Dell G Series LED Controller"));
        assert_eq!(
            found.iter().map(|row| row.1).collect::<Vec<_>>(),
            vec![0x0550, 0x0551]
        );
    }
}
