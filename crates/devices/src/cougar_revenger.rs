//! Cougar Revenger ST mouse.
//!
//! Reports follow OpenRGB `CougarRevengerSTController` (GPL-2.0-or-later).
//! Each command is a 9-byte feature report. Opening sets direct mode on
//! the bottom, wheel, and logo zones. Direct color then writes red,
//! green, and blue to the zone color addresses and brightness `0xFF` to
//! the zone brightness address. Reports start `C4 0F`. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCougarRevengerSTControllers";

const LEDS: usize = 3;
const MODE_ADDR: [u8; LEDS] = [0x77, 0x55, 0xE6];
const MODE_BYTE: [u8; LEDS] = [0x01, 0x00, 0x00];
const RGB_ADDR: [u8; LEDS] = [0x79, 0x57, 0xE8];
const BRIGHT_ADDR: [u8; LEDS] = [0x78, 0x56, 0xE7];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cougar Revenger ST: {err}"))
}

fn report() -> [u8; 9] {
    let mut buf = [0u8; 9];
    buf[1] = 0xC4;
    buf[2] = 0x0F;
    buf
}

fn activate(zone: usize) -> [u8; 9] {
    let mut buf = report();
    buf[4] = MODE_ADDR[zone];
    buf[5] = MODE_BYTE[zone];
    buf[6] = 0x01;
    buf
}

fn direct_reports(zone: usize, color: Color) -> [[u8; 9]; 4] {
    let mut buf = report();
    buf[5] = MODE_BYTE[zone];
    let mut out = [[0u8; 9]; 4];
    buf[4] = RGB_ADDR[zone];
    buf[6] = color.r;
    out[0] = buf;
    buf[4] = RGB_ADDR[zone] + 1;
    buf[6] = color.g;
    out[1] = buf;
    buf[4] = RGB_ADDR[zone] + 2;
    buf[6] = color.b;
    out[2] = buf;
    buf[4] = BRIGHT_ADDR[zone];
    buf[6] = 0xFF;
    out[3] = buf;
    out
}

pub struct CougarRevenger {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl CougarRevenger {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        for zone in 0..LEDS {
            device.send_feature_report(&activate(zone)).map_err(io)?;
        }
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "cougar-revenger-st".into(),
                vendor: "Cougar".into(),
                model: "Cougar Revenger ST".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Mouse".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for CougarRevenger {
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
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        for (zone, color) in colors.iter().enumerate() {
            for packet in direct_reports(zone, *color) {
                device.send_feature_report(&packet).map_err(io)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_reports_match_openrgb() {
        assert_eq!(activate(0), [0, 0xC4, 0x0F, 0, 0x77, 0x01, 0x01, 0, 0]);
        assert_eq!(activate(2), [0, 0xC4, 0x0F, 0, 0xE6, 0x00, 0x01, 0, 0]);
        let reports = direct_reports(0, Color::new(1, 2, 3));
        assert_eq!(reports[0], [0, 0xC4, 0x0F, 0, 0x79, 0x01, 1, 0, 0]);
        assert_eq!(reports[1], [0, 0xC4, 0x0F, 0, 0x7A, 0x01, 2, 0, 0]);
        assert_eq!(reports[2], [0, 0xC4, 0x0F, 0, 0x7B, 0x01, 3, 0, 0]);
        assert_eq!(reports[3], [0, 0xC4, 0x0F, 0, 0x78, 0x01, 0xFF, 0, 0]);
        let logo = direct_reports(2, Color::new(4, 5, 6));
        assert_eq!(logo[0][4], 0xE8);
        assert_eq!(logo[3][4], 0xE7);
        assert_eq!(logo[0][5], 0);
    }

    #[test]
    fn the_catalog_row_is_the_revenger_st() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (0x12CF, 0x0412, 0, 0x0001, 0x0002, "Cougar Revenger ST")
        );
    }
}
