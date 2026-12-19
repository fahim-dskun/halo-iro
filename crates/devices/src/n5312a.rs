//! N5312A USB optical mouse.
//!
//! Reports follow OpenRGB `N5312AController` (GPL-2.0-or-later). Every
//! packet is an 8-byte feature report with report id `07`. Open sends init
//! `A0`. A color write is `0B 01 RR GG BB`. Direct mode is `0A 02`, with
//! bytes `03` through `05` set to `01`, speed `00`, and brightness `64`.
//! OpenRGB LED updates send only the color. The port also selects direct
//! mode on the first color write so the light shows. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectN5312AControllers";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("N5312A: {err}"))
}

fn init_packet() -> [u8; 8] {
    let mut report = [0u8; 8];
    report[0] = 0x07;
    report[1] = 0xA0;
    report
}

fn color_packet(color: Color) -> [u8; 8] {
    let mut report = [0u8; 8];
    report[0] = 0x07;
    report[1] = 0x0B;
    report[2] = 0x01;
    report[3] = color.r;
    report[4] = color.g;
    report[5] = color.b;
    report
}

fn mode_packet() -> [u8; 8] {
    let mut report = [0u8; 8];
    report[0] = 0x07;
    report[1] = 0x0A;
    report[2] = 0x02;
    report[3] = 0x01;
    report[4] = 0x01;
    report[5] = 0x01;
    report[6] = 0x00;
    report[7] = 0x64;
    report
}

pub struct N5312A {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    direct: bool,
}

impl N5312A {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 1 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        device.send_feature_report(&init_packet()).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "n5312a-mouse".into(),
                vendor: "Unknown".into(),
                model: "N5312A USB Optical Mouse".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Mouse".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            direct: false,
        })
    }
}

impl RgbDevice for N5312A {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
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
        let select = !self.direct;
        let device = self.device.lock().map_err(io)?;
        if select {
            device
                .send_feature_report(&color_packet(colors[0]))
                .map_err(io)?;
            device.send_feature_report(&mode_packet()).map_err(io)?;
        }
        device
            .send_feature_report(&color_packet(colors[0]))
            .map_err(io)?;
        drop(device);
        self.direct = true;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        assert_eq!(init_packet(), [0x07, 0xA0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(
            color_packet(Color::new(1, 2, 3)),
            [0x07, 0x0B, 0x01, 1, 2, 3, 0, 0]
        );
        assert_eq!(
            mode_packet(),
            [0x07, 0x0A, 0x02, 0x01, 0x01, 0x01, 0x00, 0x64]
        );
    }

    #[test]
    fn the_catalog_row_is_the_n5312a() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x4E53);
        assert_eq!(found[0].1, 0x5406);
        assert_eq!(found[0].2, 1);
    }
}
