//! Dream Cheeky Webmail Notifier.
//!
//! Reports follow OpenRGB `DreamCheekyController` (GPL-2.0-or-later).
//! Opening sends four 9-byte writes. Direct color is a 9-byte write with
//! red, green, and blue at bytes 1 through 3, then `1F 05`. Each channel
//! is shifted down by 2, and a channel of 255 becomes 64. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectDreamCheekyControllers";

const INIT: [[u8; 9]; 4] = [
    [0x00, 0x1F, 0x02, 0x00, 0x5F, 0x00, 0x00, 0x1F, 0x03],
    [0x00, 0x00, 0x02, 0x00, 0x5F, 0x00, 0x00, 0x1F, 0x04],
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F, 0x05],
    [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01],
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Dream Cheeky Webmail Notifier: {err}"))
}

fn scale(value: u8) -> u8 {
    (value >> 2) + u8::from(value == 255)
}

fn color_packet(color: Color) -> [u8; 9] {
    [
        0x00,
        scale(color.r),
        scale(color.g),
        scale(color.b),
        0x00,
        0x00,
        0x00,
        0x1F,
        0x05,
    ]
}

pub struct DreamCheeky {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl DreamCheeky {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        for packet in INIT {
            device.write(&packet).map_err(io)?;
        }
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "dream-cheeky-webmail".into(),
                vendor: "Dream Cheeky".into(),
                model: "Dream Cheeky Webmail Notifier".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "LED".into(),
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

impl RgbDevice for DreamCheeky {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        device.write(&color_packet(colors[0])).map_err(io)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packet_matches_openrgb() {
        assert_eq!(
            color_packet(Color::new(255, 4, 0)),
            [0x00, 64, 1, 0, 0x00, 0x00, 0x00, 0x1F, 0x05]
        );
        assert_eq!(INIT[0][8], 0x03);
        assert_eq!(
            INIT[3],
            [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01]
        );
    }

    #[test]
    fn the_catalog_row_is_the_webmail_notifier() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].7),
            (0x1D34, 0x0004, "Dream Cheeky Webmail Notifier")
        );
    }
}
