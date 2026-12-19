//! Luxafor Flag.
//!
//! Reports follow OpenRGB `LuxaforController` (GPL-2.0-or-later).
//! Direct color is a 9-byte write. Byte `00` is report id `00`, byte
//! `01` is mode `01`, and byte `02` is the LED index. The Flag LEDs
//! are indices `01` through `03` and the rear LEDs are `04` through
//! `06`. The color is at bytes `03` through `05`. Byte `06` is `100`.
//! Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectLuxaforControllers";

const FLAG_LEDS: usize = 3;
const REAR_LEDS: usize = 3;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Luxafor Flag: {err}"))
}

fn direct_packet(led: u8, color: Color) -> [u8; 9] {
    let mut packet = [0u8; 9];
    packet[1] = 0x01;
    packet[2] = led;
    packet[3] = color.r;
    packet[4] = color.g;
    packet[5] = color.b;
    packet[6] = 100;
    packet
}

pub struct Luxafor {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl Luxafor {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "luxafor-flag".into(),
                vendor: "Luxafor".into(),
                model: "Luxafor Flag".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![
                    ChannelInfo {
                        index: 0,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: "Flag".into(),
                        default_led_count: FLAG_LEDS,
                        max_led_count: FLAG_LEDS,
                        resizable: false,
                        requires_user_mapping: false,
                    },
                    ChannelInfo {
                        index: 1,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: "Rear".into(),
                        default_led_count: REAR_LEDS,
                        max_led_count: REAR_LEDS,
                        resizable: false,
                        requires_user_mapping: false,
                    },
                ],
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for Luxafor {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let (count, first) = match index {
            0 => (FLAG_LEDS, 1u8),
            1 => (REAR_LEDS, 4u8),
            _ => return Err(DeviceError::InvalidChannel(index)),
        };
        if colors.len() != count {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        for (offset, color) in colors.iter().enumerate() {
            device
                .write(&direct_packet(first + offset as u8, *color))
                .map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packet_matches_openrgb() {
        let packet = direct_packet(1, Color::new(1, 2, 3));
        assert_eq!(packet, [0x00, 0x01, 0x01, 1, 2, 3, 100, 0x00, 0x00]);
        let rear = direct_packet(6, Color::new(4, 5, 6));
        assert_eq!(&rear[..6], &[0x00, 0x01, 0x06, 4, 5, 6]);
    }

    #[test]
    fn the_catalog_row_is_the_luxafor_flag() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].7),
            (0x04D8, 0xF372, "Luxafor Flag")
        );
    }
}
