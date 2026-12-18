//! Sinowealth mice sold as the Glorious Model O, Model D, and Everest GT-100.
//!
//! Reports follow OpenRGB `SinowealthController` (GPL-2.0-or-later). The
//! command collection is asked to read the profile, the data collection
//! returns it, and static mode writes that profile back with one color stored
//! as red, blue, green. The mouse saves the color, so an unchanged frame is
//! not written again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectSinowealthMouse";

const CONFIG_SIZE: usize = 167;
const CONFIG_MIN: usize = 131;
const REPORT_SIZE: usize = 520;
const READ_COMMAND: [u8; 6] = [0x05, 0x11, 0x00, 0x00, 0x00, 0x00];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Sinowealth mouse: {err}"))
}

fn apply_static(config: &mut [u8], color: Color) {
    config[0x03] = 0x7B;
    config[0x06] = 0x00;
    config[0x35] = 0x02;
    config[0x38] = 0x20;
    config[0x39] = color.r;
    config[0x3A] = color.b;
    config[0x3B] = color.g;
}

fn write_report(config: &[u8]) -> [u8; REPORT_SIZE] {
    let mut report = [0u8; REPORT_SIZE];
    let n = config.len().min(CONFIG_SIZE);
    report[..n].copy_from_slice(&config[..n]);
    report
}

struct Handles {
    cmd: HidDevice,
    data: Option<HidDevice>,
}

impl Handles {
    fn data(&self) -> &HidDevice {
        self.data.as_ref().unwrap_or(&self.cmd)
    }

    fn read_config(&self) -> Result<Vec<u8>, DeviceError> {
        self.cmd.send_feature_report(&READ_COMMAND).map_err(io)?;
        let mut report = [0u8; REPORT_SIZE];
        report[0] = 0x04;
        let n = self.data().get_feature_report(&mut report).map_err(io)?;
        if n < CONFIG_MIN {
            return Err(io("profile is too short"));
        }
        Ok(report[..n.min(CONFIG_SIZE)].to_vec())
    }

    fn write_color(&self, config: &[u8], color: Color) -> Result<Vec<u8>, DeviceError> {
        let mut next = config.to_vec();
        next.resize(CONFIG_SIZE, 0);
        apply_static(&mut next, color);
        self.data()
            .send_feature_report(&write_report(&next))
            .map_err(io)?;
        thread::sleep(Duration::from_millis(50));
        Ok(next)
    }
}

pub struct SinowealthMouse {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Mutex<Handles>,
    config: Vec<u8>,
    last: Option<Color>,
}

impl SinowealthMouse {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Option<Self>, DeviceError> {
        let mut opened = Vec::new();
        for candidate in api.device_list() {
            if candidate.vendor_id() == info.vendor_id()
                && candidate.product_id() == info.product_id()
                && candidate.usage_page() == 0xFF00
            {
                if let Ok(dev) = candidate.open_device(api) {
                    opened.push(dev);
                }
            }
        }
        if opened.is_empty() {
            opened.push(info.open_device(api).map_err(io)?);
        }
        let mut cmd_at = None;
        for (index, dev) in opened.iter().enumerate() {
            if dev.send_feature_report(&READ_COMMAND).is_ok() {
                cmd_at = Some(index);
                break;
            }
        }
        let Some(cmd_at) = cmd_at else {
            return Ok(None);
        };
        let mut data_at = None;
        for (index, dev) in opened.iter().enumerate() {
            let mut report = [0u8; REPORT_SIZE];
            report[0] = 0x04;
            if dev.get_feature_report(&mut report).is_ok() {
                data_at = Some(index);
                break;
            }
        }
        let Some(data_at) = data_at else {
            return Ok(None);
        };
        let mut cmd = None;
        let mut data = None;
        for (index, dev) in opened.into_iter().enumerate() {
            if index == cmd_at {
                cmd = Some(dev);
            } else if index == data_at {
                data = Some(dev);
            }
        }
        let Some(cmd) = cmd else {
            return Ok(None);
        };
        let handles = Handles { cmd, data };
        let config = match handles.read_config() {
            Ok(config) => config,
            Err(_) => return Ok(None),
        };
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("sinowealth-{:04x}", info.product_id()),
                vendor: "Sinowealth".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: name.into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: Vec::new(),
            device: Mutex::new(handles),
            config,
            last: None,
        }))
    }
}

impl RgbDevice for SinowealthMouse {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        let color = colors.first().copied().unwrap_or(Color::BLACK);
        if self.last == Some(color) {
            return Ok(());
        }
        let handles = self.device.lock().map_err(io)?;
        if let Ok(fresh) = handles.read_config() {
            self.config = fresh;
        }
        if self.config.len() < CONFIG_MIN {
            return Err(io("profile is too short"));
        }
        self.config = handles.write_color(&self.config, color)?;
        self.last = Some(color);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_color_is_red_blue_green() {
        let mut config = vec![0u8; CONFIG_SIZE];
        config[0] = 0x04;
        config[0x34] = 0xAB;
        apply_static(&mut config, Color::new(1, 2, 3));
        assert_eq!(config[0x03], 0x7B);
        assert_eq!(config[0x06], 0x00);
        assert_eq!(config[0x34], 0xAB);
        assert_eq!(config[0x35], 0x02);
        assert_eq!(config[0x38], 0x20);
        assert_eq!(&config[0x39..0x3C], &[1, 3, 2]);
        let report = write_report(&config);
        assert_eq!(report.len(), REPORT_SIZE);
        assert_eq!(report[0], 0x04);
        assert_eq!(&report[0x39..0x3C], &[1, 3, 2]);
        assert!(report[CONFIG_SIZE..].iter().all(|byte| *byte == 0));
        assert_eq!(READ_COMMAND, [0x05, 0x11, 0, 0, 0, 0]);
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 3);
        for row in found {
            assert_eq!(row.0, 0x258A);
            assert!(matches!(row.1, 0x0029 | 0x0033 | 0x0036));
        }
    }
}
