//! Areson mice sold as Redragon and ZET GAMING.
//!
//! Protocol facts follow OpenRGB's AresonController (GPL-2.0-or-later, detector
//! `DetectAresonControllers`). One feature report, id `0x08`, 17 bytes. Static mode is
//! `0x02`. Bytes 7..9 are red, green, blue. Full brightness is `0xFF` and static speed is
//! `0`. The checksum at byte 12 is `0x55` minus the mode, color, speed and brightness,
//! wrapping as an unsigned byte. Byte 16 is `0x4A`.
//!
//! There is no direct mode. Every OpenRGB mode is flagged automatic-save, so the mouse
//! stays in Static Only and an unchanged color is not written again. Closing the handle
//! does not restore another effect.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectAresonControllers";

const REPORT_LEN: usize = 17;
const REPORT_ID: u8 = 0x08;
const MODE_STATIC: u8 = 0x02;
const BRIGHTNESS_MAX: u8 = 0xFF;
const PACKET_END: u8 = 0x4A;

const PIDS: &[u16] = &[
    0xfa07, 0xfa08, 0xfa3f, 0xfa40, 0xfa48, 0xfa49, 0xfa7b, 0xfa7c,
];

pub struct AresonMouse {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    last: Option<Color>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Areson: {err}"))
}

fn known(pid: u16) -> bool {
    PIDS.contains(&pid)
}

pub(crate) fn static_report(color: Color) -> [u8; REPORT_LEN] {
    let mut report = [0u8; REPORT_LEN];
    report[0] = REPORT_ID;
    report[1] = 0x07;
    report[4] = 0xA0;
    report[5] = 0x07;
    report[6] = MODE_STATIC;
    report[7] = color.r;
    report[8] = color.g;
    report[9] = color.b;
    report[11] = BRIGHTNESS_MAX;
    report[12] = 0x55u8
        .wrapping_sub(MODE_STATIC)
        .wrapping_sub(color.r)
        .wrapping_sub(color.g)
        .wrapping_sub(color.b)
        .wrapping_sub(BRIGHTNESS_MAX);
    report[16] = PACKET_END;
    report
}

impl AresonMouse {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        if !known(pid) {
            return Err(io(format!("no Areson spec for {pid:#06x}")));
        }
        let dev = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("areson-{pid:04x}"),
                vendor: "Areson".into(),
                model: name.to_string(),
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
            dev: Mutex::new(dev),
            last: None,
        })
    }
}

impl RgbDevice for AresonMouse {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        (!info.resizable).then_some(1)
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let Some(&color) = leds.first() else {
            return Ok(());
        };
        if self.last == Some(color) {
            return Ok(());
        }
        let dev = self.dev.get_mut().map_err(io)?;
        let report = static_report(color);
        dev.send_feature_report(&report)
            .map_err(|err| DeviceError::TransientIo(format!("Areson: {err}")))?;
        self.last = Some(color);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_row_maps_to_a_model() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 8);
        for row in rows {
            assert!(known(row.1 as u16), "{:#06x}", row.1);
        }
    }

    #[test]
    fn static_report_matches_openrgb() {
        let report = static_report(Color { r: 255, g: 0, b: 0 });
        assert_eq!(
            report,
            [0x08, 0x07, 0, 0, 0xA0, 0x07, 0x02, 255, 0, 0, 0, 0xFF, 0x55, 0, 0, 0, 0x4A]
        );
        let green = static_report(Color { r: 0, g: 16, b: 0 });
        let sum = 0x55u8
            .wrapping_sub(0x02)
            .wrapping_sub(0)
            .wrapping_sub(16)
            .wrapping_sub(0)
            .wrapping_sub(0xFF);
        assert_eq!(green[12], sum);
    }
}
