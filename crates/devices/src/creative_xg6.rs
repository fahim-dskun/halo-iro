//! Creative SoundBlasterX G6 logo LED.
//!
//! Reports follow OpenRGB `CreativeSoundBlasterXG6Controller`
//! (GPL-2.0-or-later). Direct color is three 64-byte writes. The first
//! starts `5A 3A 02 06 01`. The second starts `5A 3A 06 04 00 03 01 00 01`.
//! The third starts `5A 3A 09 0A 00 03 01 01`, then brightness, blue,
//! green, and red. OpenRGB's direct brightness is `0xFF`. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCreativeSoundBlasterXG6Device";

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Creative SoundBlasterX G6: {err}"))
}

fn packets(color: Color) -> [[u8; 64]; 3] {
    let mut first = [0u8; 64];
    first[1] = 0x5A;
    first[2] = 0x3A;
    first[3] = 0x02;
    first[4] = 0x06;
    first[5] = 0x01;
    let mut second = [0u8; 64];
    second[1] = 0x5A;
    second[2] = 0x3A;
    second[3] = 0x06;
    second[4] = 0x04;
    second[6] = 0x03;
    second[7] = 0x01;
    second[9] = 0x01;
    let mut third = [0u8; 64];
    third[1] = 0x5A;
    third[2] = 0x3A;
    third[3] = 0x09;
    third[4] = 0x0A;
    third[6] = 0x03;
    third[7] = 0x01;
    third[8] = 0x01;
    third[9] = 0xFF;
    third[10] = color.b;
    third[11] = color.g;
    third[12] = color.r;
    [first, second, third]
}

pub struct CreativeXg6 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl CreativeXg6 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "creative-xg6".into(),
                vendor: "Creative".into(),
                model: "Creative SoundBlasterX G6".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Logo".into(),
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

impl RgbDevice for CreativeXg6 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Headset)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        for packet in packets(colors[0]) {
            device.write(&packet).map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        let packets = packets(Color::new(1, 2, 3));
        assert_eq!(&packets[0][1..6], &[0x5A, 0x3A, 0x02, 0x06, 0x01]);
        assert_eq!(
            &packets[1][1..10],
            &[0x5A, 0x3A, 0x06, 0x04, 0x00, 0x03, 0x01, 0x00, 0x01]
        );
        assert_eq!(
            &packets[2][1..13],
            &[0x5A, 0x3A, 0x09, 0x0A, 0x00, 0x03, 0x01, 0x01, 0xFF, 3, 2, 1]
        );
    }

    #[test]
    fn the_catalog_row_is_the_xg6() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].7),
            (0x041E, 0x3256, 4, "Creative SoundBlasterX G6")
        );
    }
}
