//! NZXT Kraken X2 and Kraken M2 coolers.
//!
//! Reports follow OpenRGB `NZXTKrakenController` (GPL-2.0-or-later). Direct
//! color is fixed mode on the sync channel. The 64-byte report starts
//! `02 4C`, then channel, mode, and speed. Nine RGB triples follow at byte 5.
//! The logo is the first triple and is sent green, red, blue. The eight ring
//! LEDs stay red, green, blue. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectNZXTKrakenControllers";

const REPORT_SIZE: usize = 64;
const CHANNEL_SYNC: u8 = 0x00;
const MODE_FIXED: u8 = 0x00;
const SPEED_NORMAL: u8 = 0x02;
const RING_LEDS: usize = 8;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("NZXT Kraken: {err}"))
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x170E => Some("NZXT Kraken X2"),
        0x1715 => Some("NZXT Kraken M2"),
        _ => None,
    }
}

fn sync_report(logo: Color, ring: &[Color]) -> [u8; REPORT_SIZE] {
    let mut report = [0u8; REPORT_SIZE];
    report[0] = 0x02;
    report[1] = 0x4C;
    report[2] = CHANNEL_SYNC;
    report[3] = MODE_FIXED;
    report[4] = SPEED_NORMAL;
    report[5] = logo.g;
    report[6] = logo.r;
    report[7] = logo.b;
    for (index, color) in ring.iter().take(RING_LEDS).enumerate() {
        let offset = 8 + index * 3;
        report[offset] = color.r;
        report[offset + 1] = color.g;
        report[offset + 2] = color.b;
    }
    report
}

pub struct NzxtKraken {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    logo: Color,
    ring: [Color; RING_LEDS],
}

impl NzxtKraken {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let model = model_name(info.product_id()).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        let mut status = [0u8; REPORT_SIZE];
        let _ = device.read_timeout(&mut status, 300);
        let channel = |index: usize, label: &str, count: usize| ChannelInfo {
            index,
            default_sync_mode: DeviceSyncMode::FullDynamic,
            hardware_label: label.into(),
            default_led_count: count,
            max_led_count: count,
            resizable: false,
            requires_user_mapping: false,
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("nzxt-kraken-{:04x}", info.product_id()),
                vendor: "NZXT".into(),
                model: model.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![channel(0, "Logo", 1), channel(1, "Ring", RING_LEDS)],
            },
            device: Mutex::new(device),
            logo: Color::BLACK,
            ring: [Color::BLACK; RING_LEDS],
        })
    }
}

impl RgbDevice for NzxtKraken {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::AioCooler)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        match index {
            0 => self.logo = colors.first().copied().unwrap_or(Color::BLACK),
            1 => {
                if colors.len() != RING_LEDS {
                    return Err(io("unexpected LED count"));
                }
                self.ring.copy_from_slice(colors);
            }
            _ => return Err(DeviceError::InvalidChannel(index)),
        }
        let report = sync_report(self.logo, &self.ring);
        self.device.lock().map_err(io)?.write(&report).map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_report_swaps_the_logo_and_keeps_the_ring() {
        let mut ring = [Color::BLACK; RING_LEDS];
        ring[0] = Color::new(4, 5, 6);
        ring[7] = Color::new(7, 8, 9);
        let report = sync_report(Color::new(1, 2, 3), &ring);
        assert_eq!(&report[..5], &[0x02, 0x4C, 0x00, 0x00, 0x02]);
        assert_eq!(&report[5..8], &[2, 1, 3]);
        assert_eq!(&report[8..11], &[4, 5, 6]);
        assert_eq!(&report[29..32], &[7, 8, 9]);
        assert_eq!(report.len(), 64);
        assert!(report[32..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in found {
            assert_eq!(row.0, 0x1E71);
            assert_eq!(model_name(row.1 as u16), Some(row.7));
        }
    }
}
