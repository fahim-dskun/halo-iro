//! CRYORIG H7 Quad Lumi cooler.
//!
//! Reports follow OpenRGB `CryorigH7QuadLumiController` (GPL-2.0-or-later).
//! Opening writes a 65-byte firmware request starting `02 5C` and reads
//! until a 17-byte reply arrives, with a bounded timeout. Direct color is
//! a 65-byte write starting `02 4C`. Byte 2 is the channel plus one.
//! Mode, color index, and speed are zero. Five GRB colors sit at byte 5
//! for the logo and at byte 20 for the underglow. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCryorigH7QuadLumi";

const LEDS: usize = 5;
const CHANNELS: usize = 2;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("CRYORIG H7 Quad Lumi: {err}"))
}

fn firmware_request() -> [u8; 65] {
    let mut packet = [0u8; 65];
    packet[0] = 0x02;
    packet[1] = 0x5C;
    packet
}

fn channel_packet(channel: usize, colors: &[Color]) -> [u8; 65] {
    let mut packet = [0u8; 65];
    packet[0] = 0x02;
    packet[1] = 0x4C;
    packet[2] = (channel as u8) + 1;
    let start = 5 + channel * 15;
    for (index, color) in colors.iter().enumerate() {
        let offset = start + index * 3;
        packet[offset] = color.g;
        packet[offset + 1] = color.r;
        packet[offset + 2] = color.b;
    }
    packet
}

fn read_firmware(device: &HidDevice) {
    let mut reply = [0u8; 17];
    for _ in 0..8 {
        if device.read_timeout(&mut reply, 200).unwrap_or(0) == 17 {
            return;
        }
    }
}

pub struct CryorigH7 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl CryorigH7 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        device.write(&firmware_request()).map_err(io)?;
        read_firmware(&device);
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "cryorig-h7-quad-lumi".into(),
                vendor: "CRYORIG".into(),
                model: "CRYORIG H7 Quad Lumi".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![
                    ChannelInfo {
                        index: 0,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: "Logo".into(),
                        default_led_count: LEDS,
                        max_led_count: LEDS,
                        resizable: false,
                        requires_user_mapping: false,
                    },
                    ChannelInfo {
                        index: 1,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: "Underglow".into(),
                        default_led_count: LEDS,
                        max_led_count: LEDS,
                        resizable: false,
                        requires_user_mapping: false,
                    },
                ],
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for CryorigH7 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::AioCooler)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index >= CHANNELS {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        device.write(&channel_packet(index, colors)).map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        let colors = [Color::new(1, 2, 3); LEDS];
        let logo = channel_packet(0, &colors);
        assert_eq!(&logo[..5], &[0x02, 0x4C, 0x01, 0x00, 0x00]);
        assert_eq!(&logo[5..8], &[2, 1, 3]);
        let glow = channel_packet(1, &colors);
        assert_eq!(glow[2], 0x02);
        assert_eq!(&glow[20..23], &[2, 1, 3]);
        assert_eq!(&firmware_request()[..2], &[0x02, 0x5C]);
    }

    #[test]
    fn the_catalog_row_is_the_h7() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].7),
            (0x1E71, 0x1712, "CRYORIG H7 Quad Lumi")
        );
    }
}
