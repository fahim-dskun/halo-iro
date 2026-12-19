//! Roccat Burst Pro Air mouse.
//!
//! Reports follow OpenRGB `RoccatBurstProAirController` (GPL-2.0-or-later).
//! Every write is a 30-byte feature report with report id `06`. Direct mode
//! is `01 4C 06 06`, mode `01`, speed, brightness, and `0F`. Color is
//! `01 4C 06 14`, then five bytes per LED: LED number, `FF`, red, green,
//! and blue. OpenRGB LED updates send only the colors. The port selects
//! Direct mode with brightness `FF` before the first color write so the
//! lights show. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRoccatBurstProAirControllers";

const LEDS: usize = 4;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Roccat Burst Pro Air: {err}"))
}

fn mode_packet() -> [u8; 30] {
    let mut report = [0u8; 30];
    report[0] = 0x06;
    report[1] = 0x01;
    report[2] = 0x4C;
    report[3] = 0x06;
    report[4] = 0x06;
    report[5] = 0x01;
    report[6] = 0x00;
    report[7] = 0xFF;
    report[8] = 0x0F;
    report
}

fn color_packet(colors: &[Color]) -> [u8; 30] {
    let mut report = [0u8; 30];
    report[0] = 0x06;
    report[1] = 0x01;
    report[2] = 0x4C;
    report[3] = 0x06;
    report[4] = 0x14;
    for (index, color) in colors.iter().enumerate() {
        let offset = 5 + index * 5;
        report[offset] = (index + 1) as u8;
        report[offset + 1] = 0xFF;
        report[offset + 2] = color.r;
        report[offset + 3] = color.g;
        report[offset + 4] = color.b;
    }
    report
}

pub struct RoccatBurstProAir {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    direct: bool,
}

impl RoccatBurstProAir {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 0 || info.usage_page() != 0x0001 || info.usage() != 0x0002 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "roccat-burst-pro-air".into(),
                vendor: "Roccat".into(),
                model: "Roccat Burst Pro Air".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Mouse".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            direct: false,
        })
    }
}

impl RgbDevice for RoccatBurstProAir {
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
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let need_mode = !self.direct;
        {
            let device = self.device.lock().map_err(io)?;
            if need_mode {
                device.send_feature_report(&mode_packet()).map_err(io)?;
            }
            device
                .send_feature_report(&color_packet(colors))
                .map_err(io)?;
        }
        self.direct = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        let mode = mode_packet();
        assert_eq!(
            &mode[..9],
            &[0x06, 0x01, 0x4C, 0x06, 0x06, 0x01, 0x00, 0xFF, 0x0F]
        );
        let colors = [
            Color::new(1, 2, 3),
            Color::new(4, 5, 6),
            Color::BLACK,
            Color::BLACK,
        ];
        let packet = color_packet(&colors);
        assert_eq!(&packet[..5], &[0x06, 0x01, 0x4C, 0x06, 0x14]);
        assert_eq!(&packet[5..10], &[1, 0xFF, 1, 2, 3]);
        assert_eq!(&packet[10..15], &[2, 0xFF, 4, 5, 6]);
    }

    #[test]
    fn the_catalog_row_is_the_burst_pro_air() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1E7D);
        assert_eq!(found[0].1, 0x2CA6);
        assert_eq!(found[0].2, 0);
    }
}
