//! Roccat Kova and Kova White.
//!
//! Reports follow OpenRGB `RoccatKovaController` (GPL-2.0-or-later). There is
//! no direct mode. Open sends feature report `04 00 80`, then reads the
//! firmware report. A color write reads the 28-byte profile report `06`,
//! keeps the rest of the profile, and writes it back. Custom-color bits
//! `0x30` and lights-on bits `0x03` are set in byte 14. The stripe color is
//! red, green, blue at bytes 19 through 21. The wheel color is at bytes 23
//! through 25. Mode byte 16 is static `0x01`, color flow is off, and speed is
//! 0. The checksum is the 16-bit sum of the first 26 bytes, stored little
//! endian. The mouse saves the profile, so an unchanged frame is not written
//! again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRoccatKovaControllers";

const LEDS: usize = 2;
const PROFILE_LEN: usize = 28;
const PROFILE_ID: u8 = 0x06;
const INIT: [u8; 3] = [0x04, 0x00, 0x80];
const FLAGS: usize = 14;
const COLOR_FLOW: usize = 15;
const MODE: usize = 16;
const SPEED: usize = 17;
const PIPE: usize = 18;
const WHEEL: usize = 22;
const CHECKSUM: usize = 26;
const CUSTOM_COLORS: u8 = 0b0011_0000;
const LIGHTS_ON: u8 = 0b0000_0011;
const MODE_STATIC: u8 = 0x01;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Roccat Kova: {err}"))
}

fn model_name(pid: u16) -> Option<&'static str> {
    match pid {
        0x2CEE => Some("Roccat Kova"),
        0x2CEF => Some("Roccat Kova White"),
        _ => None,
    }
}

fn checksum(buf: &[u8]) -> u16 {
    buf.iter().map(|byte| u16::from(*byte)).sum()
}

fn apply_static(profile: &mut [u8; PROFILE_LEN], wheel: Color, stripe: Color) {
    profile[0] = PROFILE_ID;
    profile[1] = PROFILE_LEN as u8;
    profile[FLAGS] |= CUSTOM_COLORS | LIGHTS_ON;
    profile[WHEEL] = 0;
    profile[WHEEL + 1] = wheel.r;
    profile[WHEEL + 2] = wheel.g;
    profile[WHEEL + 3] = wheel.b;
    profile[PIPE] = 0;
    profile[PIPE + 1] = stripe.r;
    profile[PIPE + 2] = stripe.g;
    profile[PIPE + 3] = stripe.b;
    profile[COLOR_FLOW] = 0;
    profile[MODE] = MODE_STATIC;
    profile[SPEED] = 0;
    let sum = checksum(&profile[..CHECKSUM]);
    profile[CHECKSUM] = (sum & 0xFF) as u8;
    profile[CHECKSUM + 1] = (sum >> 8) as u8;
}

pub struct RoccatKova {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<[Color; LEDS]>,
}

impl RoccatKova {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let model = model_name(info.product_id()).unwrap_or(name);
        let device = info.open_device(api).map_err(io)?;
        device.send_feature_report(&INIT).map_err(io)?;
        let mut version = [0u8; 8];
        version[0] = 0x09;
        let _ = device.get_feature_report(&mut version);
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("roccat-kova-{:04x}", info.product_id()),
                vendor: "Roccat".into(),
                model: model.into(),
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
        })
    }
}

impl RgbDevice for RoccatKova {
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
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let frame = [colors[0], colors[1]];
        if self.last == Some(frame) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        let mut profile = [0u8; PROFILE_LEN];
        profile[0] = PROFILE_ID;
        let read = device.get_feature_report(&mut profile).map_err(io)?;
        if read < PROFILE_LEN {
            return Err(io("profile report was short"));
        }
        apply_static(&mut profile, frame[0], frame[1]);
        device.send_feature_report(&profile).map_err(io)?;
        drop(device);
        self.last = Some(frame);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_profile_keeps_dpi_and_checksums_the_first_26_bytes() {
        let mut profile = [0u8; PROFILE_LEN];
        profile[0] = PROFILE_ID;
        profile[7] = 0x22;
        profile[13] = 0x03;
        apply_static(&mut profile, Color::new(1, 2, 3), Color::new(4, 5, 6));
        assert_eq!(profile[0], 0x06);
        assert_eq!(profile[1], 28);
        assert_eq!(profile[7], 0x22);
        assert_eq!(profile[13], 0x03);
        assert_eq!(profile[FLAGS], CUSTOM_COLORS | LIGHTS_ON);
        assert_eq!(&profile[PIPE..PIPE + 4], &[0, 4, 5, 6]);
        assert_eq!(&profile[WHEEL..WHEEL + 4], &[0, 1, 2, 3]);
        assert_eq!(profile[MODE], MODE_STATIC);
        assert_eq!(profile[COLOR_FLOW], 0);
        assert_eq!(profile[SPEED], 0);
        let sum = checksum(&profile[..CHECKSUM]);
        assert_eq!(profile[CHECKSUM], (sum & 0xFF) as u8);
        assert_eq!(profile[CHECKSUM + 1], (sum >> 8) as u8);
        assert_eq!(INIT, [0x04, 0x00, 0x80]);
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in &found {
            assert_eq!(row.0, 0x1E7D);
            assert_eq!((row.2, row.4, row.5), (0, 0x0B, 0));
            assert_eq!(model_name(row.1 as u16), Some(row.7));
        }
    }
}
