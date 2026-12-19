//! Alienware AW3226Q monitor.
//!
//! Reports follow OpenRGB `AlienwareAW3226QController` (GPL-2.0-or-later).
//! Each command is a 193-byte write with report id 0. The header is `40 C6`
//! at bytes 1 and 2, `0A` at byte 7, `6E` at byte 9, and `82` at byte 11.
//! The color command starts at byte `0x41`: `51 87 D0 04`, LED mask, red,
//! green, blue, brightness `0x64`, then a checksum. The checksum starts at
//! `0x6E` and is XORed with the nine command bytes. The logo mask is `0x01`
//! and the power button mask is `0x08`. Matching colors are sent once with
//! both masks. Each write is followed by a 200 ms pause. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectAlienwareAW3226QControllers";

const LEDS: usize = 2;
const LOGO: u8 = 0x01;
const POWER: u8 = 0x08;
const PAUSE: Duration = Duration::from_millis(200);

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Alienware AW3226Q: {err}"))
}

fn checksum(command: &[u8]) -> u8 {
    command.iter().fold(0x6E, |sum, byte| sum ^ byte)
}

fn color_report(mask: u8, color: Color) -> [u8; 193] {
    let mut report = [0u8; 193];
    report[1] = 0x40;
    report[2] = 0xC6;
    report[7] = 0x0A;
    report[9] = 0x6E;
    report[11] = 0x82;
    let command = [
        0x51, 0x87, 0xD0, 0x04, mask, color.r, color.g, color.b, 0x64,
    ];
    report[0x41..0x4A].copy_from_slice(&command);
    report[0x4A] = checksum(&command);
    report
}

fn send(device: &HidDevice, mask: u8, color: Color) -> Result<(), DeviceError> {
    device.write(&color_report(mask, color)).map_err(io)?;
    thread::sleep(PAUSE);
    Ok(())
}

pub struct AlienwareAw3226q {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl AlienwareAw3226q {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "alienware-aw3226q".into(),
                vendor: "Alienware".into(),
                model: "Alienware AW3226Q".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Monitor".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for AlienwareAw3226q {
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
        let device = self.device.lock().map_err(io)?;
        if colors[0] == colors[1] {
            send(&device, LOGO | POWER, colors[0])
        } else {
            send(&device, LOGO, colors[0])?;
            send(&device, POWER, colors[1])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_report_matches_openrgb() {
        let report = color_report(LOGO | POWER, Color::new(1, 2, 3));
        assert_eq!(report.len(), 193);
        assert_eq!(&report[..3], &[0x00, 0x40, 0xC6]);
        assert_eq!(report[7], 0x0A);
        assert_eq!(report[9], 0x6E);
        assert_eq!(report[11], 0x82);
        assert_eq!(
            &report[0x41..0x4B],
            &[
                0x51,
                0x87,
                0xD0,
                0x04,
                0x09,
                1,
                2,
                3,
                0x64,
                checksum(&[0x51, 0x87, 0xD0, 0x04, 0x09, 1, 2, 3, 0x64])
            ]
        );
        assert_eq!(color_report(LOGO, Color::BLACK)[0x45], LOGO);
        assert_eq!(color_report(POWER, Color::BLACK)[0x45], POWER);
    }

    #[test]
    fn the_catalog_row_is_the_aw3226q() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].4, found[0].5, found[0].7),
            (0x187C, 0x1020, 0xFFDA, 0x00DA, "Alienware AW3226Q")
        );
    }
}
