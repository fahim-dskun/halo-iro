//! Gigabyte Aorus Waterforce X II 360.
//!
//! Reports follow OpenRGB `GigabyteCastor3Controller` (GPL-2.0-or-later).
//! Opening asks for firmware with `DE 00` and reads one 255-byte reply
//! with a 2 second timeout. A missing reply does not block the open.
//! Static color is three 6144-byte writes starting with report id `99`.
//! The effect write is `C9 01 64 0A 02 01`, the color write is `CD` and
//! RGB, and the commit write is `B6`. OpenRGB takes the color from the
//! mode, and the port uses the channel color. The LCD is not driven.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectGigabyteCastor3Controllers";

const OUT: usize = 6144;
const IN: usize = 255;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Gigabyte Aorus Waterforce X II 360: {err}"))
}

fn packet(payload: &[u8]) -> [u8; OUT] {
    let mut packet = [0u8; OUT];
    packet[0] = 0x99;
    packet[1..1 + payload.len()].copy_from_slice(payload);
    packet
}

fn static_packets(color: Color) -> [[u8; OUT]; 3] {
    [
        packet(&[0xC9, 0x01, 0x64, 0x0A, 0x02, 0x01]),
        packet(&[0xCD, color.r, color.g, color.b]),
        packet(&[0xB6]),
    ]
}

pub struct GigabyteCastor3 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl GigabyteCastor3 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        device.write(&packet(&[0xDE, 0x00])).map_err(io)?;
        let mut response = [0u8; IN];
        let _ = device.read_timeout(&mut response, 2000);
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "gigabyte-waterforce-x-ii-360".into(),
                vendor: "Gigabyte".into(),
                model: "Gigabyte Aorus Waterforce X II 360".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "LED Ring".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for GigabyteCastor3 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::AioCooler)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        for packet in static_packets(colors[0]) {
            device.write(&packet).map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_packets_match_openrgb() {
        let packets = static_packets(Color::new(1, 2, 3));
        assert_eq!(
            &packets[0][..7],
            &[0x99, 0xC9, 0x01, 0x64, 0x0A, 0x02, 0x01]
        );
        assert_eq!(&packets[1][..5], &[0x99, 0xCD, 1, 2, 3]);
        assert_eq!(&packets[2][..2], &[0x99, 0xB6]);
        assert!(packets[0][7..].iter().all(|byte| *byte == 0));
        assert_eq!(packet(&[0xDE, 0x00])[1], 0xDE);
    }

    #[test]
    fn the_catalog_row_is_the_waterforce() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (
                0x0414,
                0x7A5E,
                0,
                0x0000,
                2,
                "Gigabyte Aorus Waterforce X II 360"
            )
        );
    }
}
