//! ZET Fury Pro mouse.
//!
//! Reports follow OpenRGB `SinowealthController1007` (GPL-2.0-or-later).
//! OpenRGB waits until five collections share usage page `FF00`, then uses
//! the collection that returns feature report `04` of 59 bytes. A color
//! write reads that profile, stores custom mode `60` plus speed `2` at byte
//! `21`, direction `00` at byte `22`, and seven red, green, blue colors at
//! bytes `23` through `43`, then writes the profile back. The mouse saves
//! the color, so an unchanged frame is not written again. The same product
//! id is also the Genesis Xenon 200. That mouse returns report `04` as 154
//! bytes, so this driver leaves it closed.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectZetFuryPro";

const PROFILE: usize = 59;
const XENON_PROFILE: usize = 154;
const COLLECTIONS: usize = 5;
const LEDS: usize = 7;
const CUSTOM_MODE: u8 = 0x60;
const SPEED: u8 = 0x02;
const DIRECTION_RIGHT: u8 = 0x00;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("ZET Fury Pro: {err}"))
}

fn apply_colors(profile: &mut [u8; PROFILE], colors: &[Color]) {
    profile[21] = CUSTOM_MODE + SPEED;
    profile[22] = DIRECTION_RIGHT;
    profile[23..44].fill(0);
    for (index, color) in colors.iter().take(LEDS).enumerate() {
        let at = 23 + index * 3;
        profile[at] = color.r;
        profile[at + 1] = color.g;
        profile[at + 2] = color.b;
    }
}

fn read_len(device: &HidDevice, size: usize) -> usize {
    let mut report = vec![0u8; size];
    report[0] = 0x04;
    device.get_feature_report(&mut report).unwrap_or(0)
}

pub struct ZetFuryPro {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<Vec<Color>>,
}

impl ZetFuryPro {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Option<Self>, DeviceError> {
        if info.interface_number() != 1 || info.usage_page() != 0xFF00 || info.usage() != 1 {
            return Ok(None);
        }
        let mut opened = Vec::new();
        for candidate in api.device_list() {
            if candidate.vendor_id() == info.vendor_id()
                && candidate.product_id() == info.product_id()
                && candidate.usage_page() == 0xFF00
            {
                if let Ok(device) = candidate.open_device(api) {
                    opened.push(device);
                }
            }
        }
        if opened.len() < COLLECTIONS {
            return Ok(None);
        }
        if opened
            .iter()
            .any(|device| read_len(device, XENON_PROFILE) >= XENON_PROFILE)
        {
            return Ok(None);
        }
        let Some(data_at) = opened
            .iter()
            .position(|device| read_len(device, PROFILE) == PROFILE)
        else {
            return Ok(None);
        };
        let device = opened.swap_remove(data_at);
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "zet-fury-pro".into(),
                vendor: "ZET".into(),
                model: "ZET Fury Pro".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Mouse".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            last: None,
        }))
    }

    fn save(&self, colors: &[Color]) -> Result<(), DeviceError> {
        let device = self.device.lock().map_err(io)?;
        let mut profile = [0u8; PROFILE];
        profile[0] = 0x04;
        let read = device.get_feature_report(&mut profile).map_err(io)?;
        if read < PROFILE {
            return Err(io("profile report was short"));
        }
        apply_colors(&mut profile, colors);
        device.send_feature_report(&profile).map_err(io)?;
        Ok(())
    }
}

impl RgbDevice for ZetFuryPro {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if self.last.as_deref() == Some(colors) {
            return Ok(());
        }
        self.save(colors)?;
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_profile_matches_openrgb() {
        let mut profile = [0u8; PROFILE];
        profile[0] = 0x04;
        profile[10] = 0xAB;
        apply_colors(
            &mut profile,
            &[
                Color::new(1, 2, 3),
                Color::new(4, 5, 6),
                Color::BLACK,
                Color::BLACK,
                Color::BLACK,
                Color::BLACK,
                Color::new(7, 8, 9),
            ],
        );
        assert_eq!(profile[10], 0xAB);
        assert_eq!(profile[21], 0x62);
        assert_eq!(profile[22], 0x00);
        assert_eq!(&profile[23..29], &[1, 2, 3, 4, 5, 6]);
        assert_eq!(&profile[41..44], &[7, 8, 9]);
    }

    #[test]
    fn the_catalog_row_is_the_fury_pro() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x258A, 0x1007, 1, 0xFF00, 1, "ZET Fury Pro")
        );
    }
}
