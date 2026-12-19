//! Lenovo Legion K510 Mini Pro keyboard.
//!
//! Reports follow OpenRGB `LenovoK510Controller` (GPL-2.0-or-later).
//! The keyboard has one color for the whole board. A 64-byte write
//! starts with report id `04`, then `06 38` at bytes `03` and `04`.
//! Static mode is `06` at byte `09`, brightness `02` at byte `0A`,
//! and the RGB color at bytes `0E` through `10`. Byte `0D` stays `00`
//! so the color is the one in the packet. OpenRGB LED updates do
//! nothing and apply color only from a mode update. The port sends
//! that static packet on a channel write so the keys light. The
//! keyboard saves the frame, so an unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectLenovoLegionK510Controllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Lenovo Legion K510: {err}"))
}

fn static_packet(color: Color) -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = 0x04;
    packet[3] = 0x06;
    packet[4] = 0x38;
    packet[9] = 0x06;
    packet[0x0A] = 0x02;
    packet[0x0E] = color.r;
    packet[0x0F] = color.g;
    packet[0x10] = color.b;
    packet
}

pub struct LenovoK510 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    positions: [Point2D; 1],
    last: Option<Color>,
}

impl LenovoK510 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "lenovo-legion-k510".into(),
                vendor: "Lenovo".into(),
                model: "Lenovo Legion K510 Mini Pro".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Keyboard".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            positions: [Point2D { x: 0.5, y: 0.5 }],
            last: None,
        })
    }
}

impl RgbDevice for LenovoK510 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        if self.last == Some(colors[0]) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        device.write(&static_packet(colors[0])).map_err(io)?;
        self.last = Some(colors[0]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_packet_matches_openrgb() {
        let packet = static_packet(Color::new(1, 2, 3));
        assert_eq!(packet[0], 0x04);
        assert_eq!(&packet[3..5], &[0x06, 0x38]);
        assert_eq!(packet[9], 0x06);
        assert_eq!(packet[0x0A], 0x02);
        assert_eq!(packet[0x0D], 0x00);
        assert_eq!(&packet[0x0E..0x11], &[1, 2, 3]);
    }

    #[test]
    fn the_catalog_row_is_the_k510() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (
                0x17EF,
                0x619A,
                1,
                0xFF1C,
                0x0092,
                "Lenovo Legion K510 Mini Pro"
            )
        );
    }
}
