//! EVGA X12 gaming mouse.
//!
//! Reports follow OpenRGB `EVGAX12Controller` (GPL-2.0-or-later). Each
//! command is a 40-byte feature report starting `07 EA`. Direct color
//! writes static brightness and RGB for the side, wheel, and logo slots,
//! then reads the report back and retries up to three times. The port
//! then sets those three slots to static mode so the colors show. The
//! right-head firmware slot has no emitter and is left clear. Nothing is
//! saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectEVGAX12";

const LEDS: usize = 3;
const SLOTS: [usize; LEDS] = [0, 2, 3];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("EVGA X12: {err}"))
}

fn static_report(colors: &[Color]) -> [u8; 40] {
    let mut packet = [0u8; 40];
    packet[0] = 0x07;
    packet[1] = 0xEA;
    packet[2] = 0x02;
    packet[3] = 0x02;
    packet[20..24].fill(0x01);
    for (index, slot) in SLOTS.iter().enumerate() {
        let offset = 4 + slot * 4;
        packet[offset] = 0xFF;
        packet[offset + 1] = colors[index].r;
        packet[offset + 2] = colors[index].g;
        packet[offset + 3] = colors[index].b;
    }
    packet
}

fn mode_report() -> [u8; 40] {
    let mut packet = [0u8; 40];
    packet[0] = 0x07;
    packet[1] = 0xEA;
    packet[2] = 0x02;
    packet[3] = 0x01;
    for slot in SLOTS {
        packet[4 + slot] = 0x01;
    }
    packet
}

fn get_report(device: &HidDevice, command: u8) -> Result<[u8; 40], DeviceError> {
    let mut request = [0u8; 40];
    request[0] = 0x07;
    request[1] = 0xEA;
    request[2] = 0x01;
    request[3] = command;
    device.send_feature_report(&request).map_err(io)?;
    for _ in 0..5 {
        thread::sleep(Duration::from_millis(5));
        let mut reply = [0u8; 40];
        reply[0] = 0x07;
        let read = device.get_feature_report(&mut reply).map_err(io)?;
        if read == 40 && reply[1] == 0xEA && reply[3] == command {
            return Ok(reply);
        }
    }
    Err(io("feature report reply missing"))
}

fn set_static(device: &HidDevice, colors: &[Color]) -> Result<(), DeviceError> {
    let packet = static_report(colors);
    for _ in 0..3 {
        device.send_feature_report(&packet).map_err(io)?;
        thread::sleep(Duration::from_millis(5));
        if let Ok(reply) = get_report(device, 0x02) {
            let matches = (0..4).all(|slot| {
                let offset = 4 + slot * 4;
                packet[offset..offset + 4] == reply[offset..offset + 4]
            });
            if matches {
                return Ok(());
            }
        }
    }
    Err(io("static lighting did not stick"))
}

pub struct EvgaX12 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl EvgaX12 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "evga-x12".into(),
                vendor: "EVGA".into(),
                model: "EVGA X12 Gaming Mouse".into(),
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
        })
    }
}

impl RgbDevice for EvgaX12 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        set_static(&device, colors)?;
        thread::sleep(Duration::from_millis(5));
        device.send_feature_report(&mode_report()).map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_report_matches_openrgb() {
        let colors = [
            Color::new(1, 2, 3),
            Color::new(4, 5, 6),
            Color::new(7, 8, 9),
        ];
        let packet = static_report(&colors);
        assert_eq!(&packet[..4], &[0x07, 0xEA, 0x02, 0x02]);
        assert_eq!(&packet[4..8], &[0xFF, 1, 2, 3]);
        assert_eq!(&packet[8..12], &[0, 0, 0, 0]);
        assert_eq!(&packet[12..16], &[0xFF, 4, 5, 6]);
        assert_eq!(&packet[16..20], &[0xFF, 7, 8, 9]);
        assert_eq!(&packet[20..24], &[1, 1, 1, 1]);
        let mode = mode_report();
        assert_eq!(
            &mode[..8],
            &[0x07, 0xEA, 0x02, 0x01, 0x01, 0x00, 0x01, 0x01]
        );
    }

    #[test]
    fn the_catalog_row_is_the_x12() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x3842, 0x2422, 1, 0x0008, 0x004B, "EVGA X12 Gaming Mouse")
        );
    }
}
