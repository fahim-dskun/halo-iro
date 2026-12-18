//! Lenovo Legion and IdeaPad keyboards with four lighting zones.
//!
//! Protocol facts follow OpenRGB's Lenovo4ZoneUSBController (GPL-2.0-or-later, detector
//! `DetectLenovo4ZoneUSBControllers`). One feature report, 33 bytes, report id `0xCC`.
//! The header is `CC 16`. Direct mode is effect `1` (static). OpenRGB's mode switch
//! leaves speed at `1` and writes brightness `0`, then the four zones follow as red,
//! green, blue. Byte 17 is zero, then the two wave-direction bytes, which stay zero
//! in direct mode. The rest of the report is zero.
//!
//! Nothing is saved, and closing the handle does not restore another effect.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectLenovo4ZoneUSBControllers";

const REPORT_LEN: usize = 33;
const ZONES: usize = 4;
const PIDS: &[u16] = &[0xc955, 0xc963, 0xc965, 0xc973, 0xc975, 0xc984, 0xc985];

pub struct Lenovo4Zone {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    positions: [Point2D; ZONES],
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Lenovo 4-zone: {err}"))
}

fn known(pid: u16) -> bool {
    PIDS.contains(&pid)
}

pub(crate) fn direct_report(colors: &[Color]) -> [u8; REPORT_LEN] {
    let mut report = [0u8; REPORT_LEN];
    report[0] = 0xCC;
    report[1] = 0x16;
    report[2] = 1;
    report[3] = 1;
    for (index, color) in colors.iter().take(ZONES).enumerate() {
        let at = 5 + index * 3;
        report[at] = color.r;
        report[at + 1] = color.g;
        report[at + 2] = color.b;
    }
    report
}

fn positions() -> [Point2D; ZONES] {
    std::array::from_fn(|index| Point2D {
        x: (index as f32 + 0.5) / ZONES as f32 - 0.5,
        y: 0.0,
    })
}

impl Lenovo4Zone {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        if !known(pid) {
            return Err(io(format!("no Lenovo 4-zone spec for {pid:#06x}")));
        }
        let dev = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("lenovo-4zone-{pid:04x}"),
                vendor: "Lenovo".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Keyboard".into(),
                    default_led_count: ZONES,
                    max_led_count: ZONES,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            positions: positions(),
        })
    }
}

impl RgbDevice for Lenovo4Zone {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        (!info.resizable).then_some(ZONES)
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let dev = self.dev.get_mut().map_err(io)?;
        let report = direct_report(leds);
        dev.send_feature_report(&report)
            .map_err(|err| DeviceError::TransientIo(format!("Lenovo 4-zone: {err}")))?;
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
    fn direct_report_is_static_with_four_zones() {
        let colors = [
            Color { r: 255, g: 0, b: 0 },
            Color { r: 0, g: 255, b: 0 },
            Color { r: 0, g: 0, b: 255 },
            Color { r: 1, g: 2, b: 3 },
        ];
        let report = direct_report(&colors);
        assert_eq!(report.len(), 33);
        assert_eq!(&report[..5], &[0xCC, 0x16, 1, 1, 0]);
        assert_eq!(&report[5..17], &[255, 0, 0, 0, 255, 0, 0, 0, 255, 1, 2, 3]);
        assert!(report[17..].iter().all(|&byte| byte == 0));
        let laid_out = positions();
        assert!(laid_out[0].x < laid_out[3].x);
        assert!(laid_out.iter().all(|point| point.y == 0.0));
    }
}
