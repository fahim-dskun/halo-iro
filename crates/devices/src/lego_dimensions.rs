//! Lego Dimensions Toypad Base.
//!
//! Reports follow OpenRGB `LegoDimensionsToypadBaseController`
//! (GPL-2.0-or-later). Packets are 32 bytes. Byte `01` is report id
//! `55`. Activation sends length `0F`, command `B0`, and the string
//! `(c) LEGO 2014`, with checksum `F7`. A direct color is length `06`,
//! command `C0`, constant `02`, zone `01` through `03`, then RGB. The
//! checksum is the sum of the bytes from the report id through blue.
//! Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectLegoDimensionsToypadBaseControllers";

const ZONES: [&str; 3] = ["Center", "Left", "Right"];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Lego Dimensions: {err}"))
}

fn activate() -> [u8; 32] {
    let mut packet = [0u8; 32];
    packet[1] = 0x55;
    packet[2] = 0x0F;
    packet[3] = 0xB0;
    packet[4] = 0x01;
    packet[5..18].copy_from_slice(b"(c) LEGO 2014");
    packet[18] = 0xF7;
    packet
}

fn direct(zone: u8, color: Color) -> [u8; 32] {
    let mut packet = [0u8; 32];
    packet[1] = 0x55;
    packet[2] = 0x06;
    packet[3] = 0xC0;
    packet[4] = 0x02;
    packet[5] = zone;
    packet[6] = color.r;
    packet[7] = color.g;
    packet[8] = color.b;
    packet[9] = packet[1..9].iter().copied().fold(0u8, u8::wrapping_add);
    packet
}

pub struct LegoDimensions {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl LegoDimensions {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        device.write(&activate()).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "lego-dimensions-toypad".into(),
                vendor: "Lego".into(),
                model: "Lego Dimensions Toypad Base".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: ZONES
                    .iter()
                    .enumerate()
                    .map(|(index, label)| ChannelInfo {
                        index,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: (*label).into(),
                        default_led_count: 1,
                        max_led_count: 1,
                        resizable: false,
                        requires_user_mapping: false,
                    })
                    .collect(),
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for LegoDimensions {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index >= ZONES.len() {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        device
            .write(&direct((index as u8) + 1, colors[0]))
            .map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activate_and_direct_packets_match_openrgb() {
        let packet = activate();
        assert_eq!(&packet[1..5], &[0x55, 0x0F, 0xB0, 0x01]);
        assert_eq!(&packet[5..18], b"(c) LEGO 2014");
        assert_eq!(packet[18], 0xF7);
        let color = direct(2, Color::new(1, 2, 3));
        assert_eq!(&color[1..9], &[0x55, 0x06, 0xC0, 0x02, 0x02, 1, 2, 3]);
        let sum = color[1..9].iter().copied().fold(0u8, u8::wrapping_add);
        assert_eq!(color[9], sum);
    }

    #[test]
    fn the_catalog_row_is_the_toypad() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].7),
            (0x0E6F, 0x0241, "Lego Dimensions Toypad Base")
        );
    }
}
