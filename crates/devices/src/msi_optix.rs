//! MSI Optix monitor light.
//!
//! Reports follow OpenRGB `MSIOptixController` (GPL-2.0-or-later).
//! Direct color is a 168-byte feature report. Byte `00` is `72`. The
//! control blocks at bytes `01` and `0C` carry mode `01`, color
//! `FF FF FF`, speed `00`, brightness `64`, byte `08` as `FF`, and
//! flag `80`. The 12 LED colors start at byte `5F`. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectMSIOptixControllers";

const LEDS: usize = 12;
const BRIGHTNESS: u8 = 0x64;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("MSI Optix: {err}"))
}

fn direct_packet(colors: &[Color]) -> [u8; 168] {
    let mut packet = [0u8; 168];
    packet[0] = 0x72;
    for base in [1usize, 12] {
        packet[base] = 0x01;
        packet[base + 1] = 0xFF;
        packet[base + 2] = 0xFF;
        packet[base + 3] = 0xFF;
        packet[base + 5] = BRIGHTNESS;
        packet[base + 7] = 0xFF;
        packet[base + 9] = 0x80;
    }
    for (index, color) in colors.iter().take(LEDS).enumerate() {
        let offset = 95 + index * 3;
        packet[offset] = color.r;
        packet[offset + 1] = color.g;
        packet[offset + 2] = color.b;
    }
    packet
}

pub struct MsiOptix {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl MsiOptix {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 0 || info.usage_page() != 0xFF00 || info.usage() != 0x0001 {
            return Err(io("unexpected collection"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "msi-optix".into(),
                vendor: "MSI".into(),
                model: "MSI Optix controller".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Backside".into(),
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

impl RgbDevice for MsiOptix {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&direct_packet(colors))
            .map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packet_matches_openrgb() {
        let mut colors = [Color::BLACK; LEDS];
        colors[0] = Color::new(1, 2, 3);
        colors[11] = Color::new(4, 5, 6);
        let packet = direct_packet(&colors);
        assert_eq!(packet[0], 0x72);
        assert_eq!(
            &packet[1..12],
            &[0x01, 0xFF, 0xFF, 0xFF, 0x00, 0x64, 0x00, 0xFF, 0x00, 0x80, 0x00]
        );
        assert_eq!(
            &packet[12..23],
            &[0x01, 0xFF, 0xFF, 0xFF, 0x00, 0x64, 0x00, 0xFF, 0x00, 0x80, 0x00]
        );
        assert!(packet[23..95].iter().all(|byte| *byte == 0));
        assert_eq!(&packet[95..98], &[1, 2, 3]);
        assert_eq!(&packet[128..131], &[4, 5, 6]);
        assert!(packet[131..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_catalog_row_is_the_optix() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (
                0x1462,
                0x3FA4,
                0x0000,
                0xFF00,
                0x0001,
                "MSI Optix controller"
            )
        );
    }
}
