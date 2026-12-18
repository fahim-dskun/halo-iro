//! Newer ASUS ROG monitors and the Aura monitor light bar.
//!
//! Protocol facts follow OpenRGB's AsusMonitorController (GPL-2.0-or-later, detector
//! `DetectAsusMonitorControllers`). Reports are 65 bytes and start with `0xEC`.
//! Opening the monitor writes `EC B0` and reads the LED count from byte 32.
//! OpenRGB waits on that read with no timeout; this driver waits 300 ms and
//! gives up if the monitor does not answer. Init is `EC 35`, with byte 5 set to
//! `0xFF` and byte 8 set to `1`. Direct color is `EC 40 84`, the LED count at
//! byte 4, then red, green, blue from byte 5.
//!
//! Nothing is saved, and closing the handle does not restore another effect.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectAsusMonitorControllers";

const REPORT_LEN: usize = 65;
const TIMEOUT_MS: i32 = 300;
const MAX_LEDS: usize = (REPORT_LEN - 5) / 3;
const PIDS: &[u16] = &[0x1ac8, 0x1b2b, 0x1ba3, 0x1bb4, 0x1bc9, 0x1bca, 0x1c9b];

pub struct AsusMonitor {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    leds: usize,
    positions: Vec<Point2D>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("ASUS monitor: {err}"))
}

fn known(pid: u16) -> bool {
    PIDS.contains(&pid)
}

pub(crate) fn count_query() -> [u8; REPORT_LEN] {
    let mut report = [0u8; REPORT_LEN];
    report[0] = 0xEC;
    report[1] = 0xB0;
    report
}

pub(crate) fn init_report() -> [u8; REPORT_LEN] {
    let mut report = [0u8; REPORT_LEN];
    report[0] = 0xEC;
    report[1] = 0x35;
    report[5] = 0xFF;
    report[8] = 0x01;
    report
}

pub(crate) fn direct_report(colors: &[Color]) -> [u8; REPORT_LEN] {
    let mut report = [0u8; REPORT_LEN];
    report[0] = 0xEC;
    report[1] = 0x40;
    report[2] = 0x84;
    let count = colors.len().min(MAX_LEDS);
    report[4] = count as u8;
    for (index, color) in colors.iter().take(count).enumerate() {
        let at = 5 + index * 3;
        report[at] = color.r;
        report[at + 1] = color.g;
        report[at + 2] = color.b;
    }
    report
}

fn write_report(dev: &HidDevice, report: &[u8; REPORT_LEN]) -> Result<(), DeviceError> {
    match dev.write(report) {
        Ok(n) if n == REPORT_LEN => Ok(()),
        Ok(n) => Err(DeviceError::TransientIo(format!(
            "ASUS monitor: short write {n}"
        ))),
        Err(err) => Err(DeviceError::TransientIo(format!("ASUS monitor: {err}"))),
    }
}

fn read_led_count(dev: &HidDevice) -> Result<usize, DeviceError> {
    write_report(dev, &count_query())?;
    let mut buf = [0u8; REPORT_LEN];
    let n = dev
        .read_timeout(&mut buf, TIMEOUT_MS)
        .map_err(|err| DeviceError::TransientIo(format!("ASUS monitor: {err}")))?;
    if n < 33 || buf[32] == 0 {
        return Err(io("monitor did not report any LEDs"));
    }
    Ok(usize::from(buf[32]).min(MAX_LEDS))
}

fn positions(count: usize) -> Vec<Point2D> {
    let span = count as f32;
    (0..count)
        .map(|index| Point2D {
            x: (index as f32 + 0.5) / span - 0.5,
            y: 0.0,
        })
        .collect()
}

impl AsusMonitor {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        if !known(pid) {
            return Err(io(format!("no ASUS monitor spec for {pid:#06x}")));
        }
        let dev = info.open_device(api).map_err(io)?;
        let leds = read_led_count(&dev)?;
        write_report(&dev, &init_report())?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("asus-monitor-{pid:04x}"),
                vendor: "ASUS".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Monitor".into(),
                    default_led_count: leds,
                    max_led_count: leds,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            leds,
            positions: positions(leds),
        })
    }
}

impl RgbDevice for AsusMonitor {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let mut colors = vec![Color::BLACK; self.leds];
        for (slot, color) in colors.iter_mut().zip(leds) {
            *slot = *color;
        }
        let dev = self.dev.get_mut().map_err(io)?;
        write_report(dev, &direct_report(&colors))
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
    fn reports_match_openrgb() {
        let query = count_query();
        assert_eq!(&query[..2], &[0xEC, 0xB0]);
        assert!(query[2..].iter().all(|&byte| byte == 0));
        let init = init_report();
        assert_eq!(init[0], 0xEC);
        assert_eq!(init[1], 0x35);
        assert_eq!(init[5], 0xFF);
        assert_eq!(init[8], 0x01);
        let frame = direct_report(&[Color { r: 255, g: 0, b: 0 }, Color { r: 0, g: 0, b: 255 }]);
        assert_eq!(&frame[..5], &[0xEC, 0x40, 0x84, 0, 2]);
        assert_eq!(&frame[5..11], &[255, 0, 0, 0, 0, 255]);
        assert!(frame[11..].iter().all(|&byte| byte == 0));
        assert_eq!(positions(3).len(), 3);
    }
}
