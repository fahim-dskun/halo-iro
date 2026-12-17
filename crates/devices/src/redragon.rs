//! Redragon mice on the Holtek/Sinowealth "F3 write" protocol (VID 04D9, interface 2).
//!
//! Protocol facts follow OpenRGB's RedragonMouseController (GPL-2.0-or-later). Feature report
//! 0x02, 16 bytes: writes are `[0x02, 0xF3, addr_lo, addr_hi, len, 0, 0, 0, data...]` and
//! `[0x02, 0xF1, 0x02, 0x04]` applies them. Address 0x002C selects the profile, 0x0449 holds
//! the color followed by on/speed/mode (mode 0x02 is static).
//!
//! These writes land in the mouse's settings, so the mouse starts in Static Only and repeated
//! frames of the same color are not resent.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRedragonMice";
const REPORT_ID: u8 = 0x02;
const ADDR_PROFILE: u16 = 0x002c;
const ADDR_COLOR: u16 = 0x0449;
const MODE_STATIC: u8 = 0x02;

fn io(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Redragon: {e}"))
}

pub fn write_report(address: u16, data: &[u8]) -> [u8; 16] {
    let mut r = [0u8; 16];
    let [lo, hi] = address.to_le_bytes();
    r[..5].copy_from_slice(&[REPORT_ID, 0xf3, lo, hi, data.len() as u8]);
    r[8..8 + data.len()].copy_from_slice(data);
    r
}

pub fn apply_report() -> [u8; 16] {
    let mut r = [0u8; 16];
    r[..4].copy_from_slice(&[REPORT_ID, 0xf1, 0x02, 0x04]);
    r
}

pub struct RedragonMouse {
    descriptor: DeviceDescriptor,
    handle: Mutex<HidDevice>,
    last: Option<Color>,
}

impl RedragonMouse {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let handle = info.open_device(api).map_err(io)?;
        handle
            .send_feature_report(&write_report(ADDR_PROFILE, &[0]))
            .map_err(io)?;
        handle.send_feature_report(&apply_report()).map_err(io)?;
        let pid = info.product_id();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("redragon-{pid:04x}"),
                vendor: "Redragon".into(),
                model: name.trim_start_matches("Redragon ").into(),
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
            handle: Mutex::new(handle),
            last: None,
        })
    }
}

impl RgbDevice for RedragonMouse {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn reported_led_count(&self, _info: &ChannelInfo) -> Option<usize> {
        Some(1)
    }
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let Some(&c) = leds.first() else {
            return Ok(());
        };
        if self.last == Some(c) {
            return Ok(());
        }
        let h = self.handle.get_mut().map_err(io)?;
        // Color plus on/speed/mode in one write keeps the mouse in its static mode.
        h.send_feature_report(&write_report(
            ADDR_COLOR,
            &[c.r, c.g, c.b, 0x01, 0x00, MODE_STATIC],
        ))
        .map_err(io)?;
        h.send_feature_report(&apply_report()).map_err(io)?;
        self.last = Some(c);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_match_openrgb_layout() {
        let r = write_report(ADDR_COLOR, &[1, 2, 3, 1, 0, MODE_STATIC]);
        assert_eq!(
            &r[..14],
            &[2, 0xf3, 0x49, 0x04, 6, 0, 0, 0, 1, 2, 3, 1, 0, 2]
        );
        assert_eq!(&apply_report()[..4], &[2, 0xf1, 2, 4]);
        assert_eq!(
            &write_report(ADDR_PROFILE, &[0])[..5],
            &[2, 0xf3, 0x2c, 0, 1]
        );
    }
}
