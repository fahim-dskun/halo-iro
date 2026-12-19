//! Motospeed V70 mouse.
//!
//! Reports follow OpenRGB `HoltekA1E8Controller` (GPL-2.0-or-later).
//! Commands are 9-byte feature reports starting at `00`. The checksum
//! is `FF` minus the sum of the seven bytes after the report id. The
//! mouse answers with a feature report whose second byte is the command.
//! A profile is 128 bytes, read as two 64-byte input reports and written
//! as two 65-byte output reports. Static color fills all eight palette
//! entries at offset `18` of profile 0, and writes effect `01`,
//! brightness `FF`, and speed `00` into the active profile. Profiles
//! also hold DPI and button bytes, so a profile is written back only
//! when those lighting bytes changed. The mouse stores the profile, so
//! an unchanged frame is not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectHoltekA1E8Controllers";

const PROFILE: usize = 128;
const PALETTE: usize = 0x18;
const EFFECT: usize = 0x47;
const BRIGHTNESS: usize = 0x48;
const SPEED: usize = 0x49;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Motospeed V70: {err}"))
}

fn command(command: u8, arg1: u8, arg2: u8) -> [u8; 9] {
    let mut packet = [0u8; 9];
    packet[1] = command;
    packet[2] = arg1;
    packet[3] = arg2;
    let sum: u8 = packet[1..8].iter().copied().fold(0u8, u8::wrapping_add);
    packet[8] = 0xFF - sum;
    packet
}

fn apply_palette(profile: &mut [u8; PROFILE], color: Color) {
    for index in 0..8 {
        let slot = PALETTE + index * 3;
        profile[slot] = color.r;
        profile[slot + 1] = color.g;
        profile[slot + 2] = color.b;
    }
}

fn apply_static(profile: &mut [u8; PROFILE]) {
    profile[EFFECT] = 0x01;
    profile[BRIGHTNESS] = 0xFF;
    profile[SPEED] = 0x00;
}

struct Link {
    device: HidDevice,
}

impl Link {
    fn send(&self, command_id: u8, arg1: u8, arg2: u8) -> Result<u8, DeviceError> {
        self.device
            .send_feature_report(&command(command_id, arg1, arg2))
            .map_err(io)?;
        thread::sleep(Duration::from_millis(20));
        let mut reply = [0u8; 9];
        self.device.get_feature_report(&mut reply).map_err(io)?;
        if reply[1] != command_id {
            return Err(io("command reply did not match"));
        }
        Ok(reply[2])
    }

    fn read_profile(&self, profile: u8) -> Result<[u8; PROFILE], DeviceError> {
        let mut stale = [0u8; 64];
        for _ in 0..8 {
            if self.device.read_timeout(&mut stale, 0).unwrap_or(0) == 0 {
                break;
            }
        }
        self.send(0x8C, profile, 0)?;
        let mut data = [0u8; PROFILE];
        for offset in [0, 64] {
            let mut packet = [0u8; 64];
            let read = self.device.read_timeout(&mut packet, 500).map_err(io)?;
            if read != 64 {
                return Err(io("profile read was short"));
            }
            data[offset..offset + 64].copy_from_slice(&packet);
        }
        Ok(data)
    }

    fn write_profile(&self, profile: u8, data: &[u8; PROFILE]) -> Result<(), DeviceError> {
        self.send(0x0C, profile, PROFILE as u8)?;
        for offset in [0, 64] {
            let mut packet = [0u8; 65];
            packet[1..].copy_from_slice(&data[offset..offset + 64]);
            self.device.write(&packet).map_err(io)?;
            thread::sleep(Duration::from_millis(20));
        }
        Ok(())
    }

    fn set_static(&self, color: Color) -> Result<(), DeviceError> {
        let current_profile = self.send(0x82, 0, 0).unwrap_or(0);
        let current = self.read_profile(0)?;
        let mut updated = current;
        apply_palette(&mut updated, color);
        if current_profile == 0 {
            apply_static(&mut updated);
        }
        if current != updated {
            self.write_profile(0, &updated)?;
        }
        if current_profile == 0 {
            return Ok(());
        }
        let current = self.read_profile(current_profile)?;
        let mut updated = current;
        apply_static(&mut updated);
        if current != updated {
            self.write_profile(current_profile, &updated)?;
        }
        Ok(())
    }
}

pub struct MotospeedV70 {
    descriptor: DeviceDescriptor,
    device: Mutex<Link>,
    last: Option<Color>,
}

impl MotospeedV70 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "motospeed-v70".into(),
                vendor: "Motospeed".into(),
                model: "Motospeed V70".into(),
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
            device: Mutex::new(Link { device }),
            last: None,
        })
    }
}

impl RgbDevice for MotospeedV70 {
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
        if colors.len() != 1 {
            return Err(io("unexpected LED count"));
        }
        if self.last == Some(colors[0]) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        device.set_static(colors[0])?;
        self.last = Some(colors[0]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_and_palette_match_openrgb() {
        let packet = command(0x8C, 0, 0);
        assert_eq!(&packet[..4], &[0x00, 0x8C, 0x00, 0x00]);
        let sum: u8 = packet[1..8].iter().copied().fold(0u8, u8::wrapping_add);
        assert_eq!(packet[8], 0xFF - sum);
        let mut profile = [0u8; PROFILE];
        profile[0x10] = 0xAB;
        apply_palette(&mut profile, Color::new(1, 2, 3));
        apply_static(&mut profile);
        assert_eq!(profile[0x10], 0xAB);
        assert_eq!(&profile[PALETTE..PALETTE + 3], &[1, 2, 3]);
        assert_eq!(&profile[PALETTE + 21..PALETTE + 24], &[1, 2, 3]);
        assert_eq!(profile[EFFECT], 0x01);
        assert_eq!(profile[BRIGHTNESS], 0xFF);
        assert_eq!(profile[SPEED], 0x00);
    }

    #[test]
    fn the_catalog_row_is_the_v70() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x04D9, 0xA1E8, 2, 0xFF00, 0xFF00, "Motospeed V70")
        );
    }
}
