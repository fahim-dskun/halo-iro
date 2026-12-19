//! Genesis Xenon 200 mouse.
//!
//! Reports follow OpenRGB `GenesisXenon200Controller` (GPL-2.0-or-later).
//! OpenRGB waits until five collections share usage page `FF00`, then
//! uses the collection that returns feature report `04` of 154 bytes and
//! the collection that returns feature report `08` of 9 bytes. Static
//! color reads the 154-byte profile, writes mode `18` at byte `5D`,
//! brightness `51` at byte `60`, and red, green, blue at bytes `61`
//! through `63`, then reads and writes the 9-byte command report back
//! unchanged. The mouse saves the color, so an unchanged frame is not
//! written again. The same product id is also the ZET Fury Pro on
//! interface 1. That mouse returns report `04` as 59 bytes, so a
//! collection that answers with 59 bytes and not 154 is left for the
//! Fury driver.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectGenesisXenon200";

const PROFILE: usize = 154;
const COMMAND: usize = 9;
const COLLECTIONS: usize = 5;
const STATIC_MODE: u8 = 0x18;
const STATIC_BRIGHTNESS: u8 = 0x51;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Genesis Xenon 200: {err}"))
}

fn apply_static(profile: &mut [u8; PROFILE], color: Color) {
    profile[0x5D] = STATIC_MODE;
    profile[0x60] = STATIC_BRIGHTNESS;
    profile[0x61] = color.r;
    profile[0x62] = color.g;
    profile[0x63] = color.b;
}

struct Handles {
    data: HidDevice,
    command: Option<HidDevice>,
}

impl Handles {
    fn command(&self) -> &HidDevice {
        self.command.as_ref().unwrap_or(&self.data)
    }

    fn save(&self, color: Color) -> Result<(), DeviceError> {
        let mut profile = [0u8; PROFILE];
        profile[0] = 0x04;
        self.data.get_feature_report(&mut profile).map_err(io)?;
        apply_static(&mut profile, color);
        self.data.send_feature_report(&profile).map_err(io)?;
        let mut command = [0u8; COMMAND];
        command[0] = 0x08;
        self.command()
            .get_feature_report(&mut command)
            .map_err(io)?;
        self.command().send_feature_report(&command).map_err(io)?;
        Ok(())
    }
}

pub struct GenesisXenon200 {
    descriptor: DeviceDescriptor,
    device: Mutex<Handles>,
    last: Option<Color>,
}

impl GenesisXenon200 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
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
            return Err(io("expected five lighting collections"));
        }
        let mut data_at = None;
        let mut command_at = None;
        for (index, device) in opened.iter().enumerate() {
            let mut profile = [0u8; PROFILE];
            profile[0] = 0x04;
            let profile_len = device.get_feature_report(&mut profile).unwrap_or(0);
            let mut fury = [0u8; 59];
            fury[0] = 0x04;
            let fury_len = device.get_feature_report(&mut fury).unwrap_or(0);
            if profile_len >= PROFILE || (profile_len > 0 && fury_len != 59) {
                data_at = Some(index);
            }
            let mut command = [0u8; COMMAND];
            command[0] = 0x08;
            if device.get_feature_report(&mut command).is_ok() {
                command_at = Some(index);
            }
        }
        let (Some(data_at), Some(command_at)) = (data_at, command_at) else {
            return Err(io("profile or command collection did not answer"));
        };
        let mut data = None;
        let mut command = None;
        for (index, device) in opened.into_iter().enumerate() {
            if index == data_at {
                data = Some(device);
            } else if index == command_at {
                command = Some(device);
            }
        }
        let Some(data) = data else {
            return Err(io("profile collection closed"));
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "genesis-xenon-200".into(),
                vendor: "Genesis".into(),
                model: "Genesis Xenon 200".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Mouse".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(Handles { data, command }),
            last: None,
        })
    }
}

impl RgbDevice for GenesisXenon200 {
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
        let color = colors.first().copied().unwrap_or(Color::BLACK);
        if self.last == Some(color) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        device.save(color)?;
        self.last = Some(color);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_profile_matches_openrgb() {
        let mut profile = [0u8; PROFILE];
        profile[0] = 0x04;
        profile[0x34] = 0xAB;
        apply_static(&mut profile, Color::new(1, 2, 3));
        assert_eq!(profile[0x34], 0xAB);
        assert_eq!(profile[0x5D], 0x18);
        assert_eq!(profile[0x60], 0x51);
        assert_eq!(&profile[0x61..0x64], &[1, 2, 3]);
    }

    #[test]
    fn the_catalog_row_is_the_xenon_200() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].4, found[0].5, found[0].7),
            (0x258A, 0x1007, 0xFF00, 1, "Genesis Xenon 200")
        );
    }
}
