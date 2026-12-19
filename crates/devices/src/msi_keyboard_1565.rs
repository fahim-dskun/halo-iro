//! MSI Mystic Light MS-1565 keyboard.
//!
//! Reports follow OpenRGB `MSIKeyboard1565Controller` (GPL-2.0-or-later).
//! Each zone starts with a 64-byte feature report `02 01` and the zone
//! mask. Zone 1 is `01`, zone 2 is `02`, zone 3 is `04`, and zone 4 is
//! `08`. The mode report is also 64 bytes. Byte `00` is `02`, byte `01`
//! is `02`, steady mode is `01` at byte `02`, and the cycle duration is
//! little-endian at bytes `03` and `04`. Static uses speed `0`, so the
//! duration is `1200`. Bytes `07` and `08` are `0F 01`. The first
//! keyframe starts at byte `0A` with time `00` and the color, and the
//! second keyframe repeats that color at time `100`. OpenRGB leaves the
//! zone list empty and LED updates send the mode color. The port sends
//! steady mode with the channel color. The keyboard saves the color, so
//! an unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectMSIKeyboardController";

const ZONES: usize = 4;
const ZONE_MASKS: [u8; ZONES] = [0x01, 0x02, 0x04, 0x08];
const POSITIONS: [Point2D; 1] = [Point2D { x: 0.5, y: 0.5 }];
const STEADY_DURATION: u16 = 1200;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("MSI MS-1565: {err}"))
}

fn zone_select(mask: u8) -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = 0x02;
    packet[1] = 0x01;
    packet[2] = mask;
    packet
}

fn steady_report(color: Color) -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = 0x02;
    packet[1] = 0x02;
    packet[2] = 0x01;
    packet[3] = (STEADY_DURATION & 0xFF) as u8;
    packet[4] = (STEADY_DURATION >> 8) as u8;
    packet[7] = 0x0F;
    packet[8] = 0x01;
    packet[10] = 0x00;
    packet[11] = color.r;
    packet[12] = color.g;
    packet[13] = color.b;
    packet[14] = 100;
    packet[15] = color.r;
    packet[16] = color.g;
    packet[17] = color.b;
    packet
}

pub struct MsiKeyboard1565 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: [Option<Color>; ZONES],
}

impl MsiKeyboard1565 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "msi-ms-1565".into(),
                vendor: "MSI".into(),
                model: "MSI Keyboard MS_1565".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: (0..ZONES)
                    .map(|index| ChannelInfo {
                        index,
                        default_sync_mode: DeviceSyncMode::StaticOnly,
                        hardware_label: format!("Zone {}", index + 1),
                        default_led_count: 1,
                        max_led_count: 1,
                        resizable: false,
                        requires_user_mapping: false,
                    })
                    .collect(),
            },
            device: Mutex::new(device),
            last: [None; ZONES],
        })
    }
}

impl RgbDevice for MsiKeyboard1565 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &POSITIONS
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let Some(&mask) = ZONE_MASKS.get(index) else {
            return Err(DeviceError::InvalidChannel(index));
        };
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        if self.last[index] == Some(colors[0]) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        device.send_feature_report(&zone_select(mask)).map_err(io)?;
        device
            .send_feature_report(&steady_report(colors[0]))
            .map_err(io)?;
        self.last[index] = Some(colors[0]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steady_packets_match_openrgb() {
        assert_eq!(&zone_select(0x01)[..3], &[0x02, 0x01, 0x01]);
        assert_eq!(&zone_select(0x08)[..3], &[0x02, 0x01, 0x08]);
        assert!(zone_select(0x04)[3..].iter().all(|byte| *byte == 0));
        let packet = steady_report(Color::new(1, 2, 3));
        assert_eq!(
            &packet[..18],
            &[
                0x02, 0x02, 0x01, 0xB0, 0x04, 0x00, 0x00, 0x0F, 0x01, 0x00, 0x00, 1, 2, 3, 100, 1,
                2, 3
            ]
        );
        assert!(packet[18..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_catalog_row_is_the_ms_1565() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].4, found[0].5, found[0].7),
            (0x1462, 0x1601, 0x00FF, 0x0001, "MSI Keyboard MS_1565")
        );
    }
}
