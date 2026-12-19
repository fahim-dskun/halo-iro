//! Nvidia ESA lighting on the Dell XPS 730x.
//!
//! Reports follow OpenRGB `NvidiaESAController` (GPL-2.0-or-later). Each
//! zone is a 4-byte write. Byte `00` is `0x42` plus the zone index. The
//! next three bytes are red, green, and blue, each scaled to `0` through
//! `0x0F` and inverted, because a higher value dims that channel. The five
//! zones are Front Drive Bays, Front USB, Rear, Internal, and Front Audio.
//! The case saves the color, so an unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectNvidiaESAControllers";

const ZONES: [&str; 5] = [
    "Front Drive Bays",
    "Front USB",
    "Rear",
    "Internal",
    "Front Audio",
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Nvidia ESA: {err}"))
}

fn invert(value: u8) -> u8 {
    (0x0F as f32 - 0x0F as f32 * f32::from(value) / 255.0) as u8
}

fn zone_packet(zone: usize, color: Color) -> [u8; 4] {
    [
        0x42 + zone as u8,
        invert(color.r),
        invert(color.g),
        invert(color.b),
    ]
}

pub struct NvidiaEsa {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: [Option<Color>; 5],
}

impl NvidiaEsa {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "nvidia-esa-xps-730x".into(),
                vendor: "NVIDIA".into(),
                model: "Nvidia ESA - Dell XPS 730x".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: ZONES
                    .iter()
                    .enumerate()
                    .map(|(index, label)| ChannelInfo {
                        index,
                        default_sync_mode: DeviceSyncMode::StaticOnly,
                        hardware_label: (*label).into(),
                        default_led_count: 1,
                        max_led_count: 1,
                        resizable: false,
                        requires_user_mapping: false,
                    })
                    .collect(),
            },
            device: Mutex::new(device),
            last: [None; 5],
        })
    }
}

impl RgbDevice for NvidiaEsa {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index >= ZONES.len() {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        if self.last[index] == Some(colors[0]) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        device.write(&zone_packet(index, colors[0])).map_err(io)?;
        self.last[index] = Some(colors[0]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_packets_match_openrgb() {
        assert_eq!(invert(0), 0x0F);
        assert_eq!(invert(255), 0x00);
        assert_eq!(
            zone_packet(0, Color::new(0, 255, 0)),
            [0x42, 0x0F, 0x00, 0x0F]
        );
        assert_eq!(zone_packet(4, Color::BLACK), [0x46, 0x0F, 0x0F, 0x0F]);
    }

    #[test]
    fn the_catalog_row_is_the_xps_730x() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x0955);
        assert_eq!(found[0].1, 0x000A);
    }
}
