//! Roccat Elo 7.1 headset.
//!
//! Reports follow OpenRGB `RoccatEloController` (GPL-2.0-or-later).
//! Every write is 16 bytes and starts with report id `FF`. Open sends
//! `01`, `02`, then `03` with byte `03` set to `01`, writes black, and
//! sends `01` again. Direct color is command `04` with red, green, and
//! blue at bytes `04` through `06`. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRoccatEloControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Roccat Elo 7.1: {err}"))
}

fn packet(command: u8, extra: u8, color: Option<Color>) -> [u8; 16] {
    let mut report = [0u8; 16];
    report[0] = 0xFF;
    report[1] = command;
    report[3] = extra;
    if let Some(color) = color {
        report[4] = color.r;
        report[5] = color.g;
        report[6] = color.b;
    }
    report
}

fn write(device: &HidDevice, report: &[u8; 16]) -> Result<(), DeviceError> {
    device.write(report).map_err(io)?;
    Ok(())
}

pub struct RoccatElo {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl RoccatElo {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 3 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        write(&device, &packet(0x01, 0x00, None))?;
        write(&device, &packet(0x02, 0x00, None))?;
        write(&device, &packet(0x03, 0x01, None))?;
        write(&device, &packet(0x04, 0x00, Some(Color::BLACK)))?;
        write(&device, &packet(0x01, 0x00, None))?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "roccat-elo-7-1".into(),
                vendor: "Roccat".into(),
                model: "Roccat Elo 7.1".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Headset".into(),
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

impl RgbDevice for RoccatElo {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Headset)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        write(&device, &packet(0x04, 0x00, Some(colors[0])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        assert_eq!(&packet(0x01, 0x00, None)[..2], &[0xFF, 0x01]);
        assert_eq!(packet(0x03, 0x01, None)[3], 0x01);
        let color = packet(0x04, 0x00, Some(Color::new(1, 2, 3)));
        assert_eq!(&color[..7], &[0xFF, 0x04, 0x00, 0x00, 1, 2, 3]);
    }

    #[test]
    fn the_catalog_row_is_the_elo() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1E7D);
        assert_eq!(found[0].1, 0x3A34);
        assert_eq!(found[0].2, 3);
    }
}
