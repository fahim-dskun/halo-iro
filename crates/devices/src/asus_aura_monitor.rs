//! ASUS Aura monitor backlights.
//!
//! Protocol facts follow OpenRGB's AuraMonitorController (GPL-2.0-or-later, detector
//! `DetectAsusAuraUSBMonitor`). Each update is a series of 8-byte feature reports
//! starting `03 02 A1 80`. A color is three reports: the address, then one channel.
//! The channels are red, blue, green. The XG279Q starts at address 0. Every other
//! model starts at address 16. The PG32UQ, XG32VC and XG32VQ send addresses `0x20`
//! and `0x30` before the colors. Every model finishes with address `0xA0`, value `1`.
//!
//! Nothing is saved, and closing the handle does not restore another effect.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectAsusAuraUSBMonitor";

const REPORT_LEN: usize = 8;
const LEDS: usize = 3;
const XG279Q: u16 = 0x1919;
const PREAMBLE: &[u16] = &[0x186e, 0x1968, 0x19b9];
const PIDS: &[u16] = &[0x186e, 0x1919, 0x1933, 0x1968, 0x198c, 0x19b9, 0x19bb];

pub struct AsusAuraMonitor {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    pid: u16,
    positions: [Point2D; LEDS],
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("ASUS Aura monitor: {err}"))
}

fn known(pid: u16) -> bool {
    PIDS.contains(&pid)
}

fn report(address: u8, value: u8) -> [u8; REPORT_LEN] {
    [0x03, 0x02, 0xA1, 0x80, address, value, 0, 0]
}

pub(crate) fn color_reports(pid: u16, colors: &[Color]) -> Vec<[u8; REPORT_LEN]> {
    let mut reports = Vec::new();
    if PREAMBLE.contains(&pid) {
        reports.push(report(0x20, 0));
        reports.push(report(0x30, 0));
    }
    let offset = if pid == XG279Q { 0 } else { 16 };
    for (index, color) in colors.iter().take(LEDS).enumerate() {
        let base = offset + (index as u8) * 3;
        reports.push(report(base, color.r));
        reports.push(report(base + 1, color.b));
        reports.push(report(base + 2, color.g));
    }
    reports.push(report(0xA0, 0x01));
    reports
}

fn positions() -> [Point2D; LEDS] {
    std::array::from_fn(|index| Point2D {
        x: (index as f32 + 0.5) / LEDS as f32 - 0.5,
        y: 0.0,
    })
}

impl AsusAuraMonitor {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        if !known(pid) {
            return Err(io(format!("no Aura monitor spec for {pid:#06x}")));
        }
        let dev = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("asus-aura-monitor-{pid:04x}"),
                vendor: "ASUS".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Backlight".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            pid,
            positions: positions(),
        })
    }
}

impl RgbDevice for AsusAuraMonitor {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        (!info.resizable).then_some(LEDS)
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let dev = self.dev.get_mut().map_err(io)?;
        for report in color_reports(self.pid, leds) {
            dev.send_feature_report(&report)
                .map_err(|err| DeviceError::TransientIo(format!("ASUS Aura monitor: {err}")))?;
        }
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
        assert_eq!(rows.len(), 7);
        for row in rows {
            assert!(known(row.1 as u16), "{:#06x}", row.1);
        }
    }

    #[test]
    fn colors_are_red_blue_green_with_the_model_offset() {
        let colors = [Color { r: 255, g: 1, b: 2 }, Color::BLACK, Color::BLACK];
        let xg279q = color_reports(XG279Q, &colors);
        assert_eq!(xg279q.len(), 10);
        assert_eq!(xg279q[0], [0x03, 0x02, 0xA1, 0x80, 0, 255, 0, 0]);
        assert_eq!(xg279q[1][4], 1);
        assert_eq!(xg279q[1][5], 2);
        assert_eq!(xg279q[2][4], 2);
        assert_eq!(xg279q[2][5], 1);
        assert_eq!(xg279q[9], [0x03, 0x02, 0xA1, 0x80, 0xA0, 0x01, 0, 0]);

        let shifted = color_reports(0x198c, &colors);
        assert_eq!(shifted[0][4], 16);
        assert_eq!(shifted[0][5], 255);

        let wide = color_reports(0x19b9, &colors);
        assert_eq!(wide.len(), 12);
        assert_eq!(wide[0][4], 0x20);
        assert_eq!(wide[1][4], 0x30);
        assert_eq!(wide[2][4], 16);
    }
}
