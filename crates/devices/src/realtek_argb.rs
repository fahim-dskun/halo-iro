//! Realtek RTL9209 USB ARGB controller.
//!
//! Reports follow OpenRGB `RealtekARGBController` (GPL-2.0-or-later).
//! Each transfer sends a 31-byte feature command, then a data report whose
//! id depends on the payload length, then reads the 13-byte end report
//! `58 53 42 53`. Get commands start `56 53 42 43 78 56 34 12` and end
//! `10 E2`. Set commands start `56 53 42 43` and end `10 E3`. Open unlocks
//! writes, reads the 80-byte header and each 96-byte group, and returns
//! every group to firmware control. A device is kept only when the OpenRGB
//! support byte is set. Direct color switches that group to app control,
//! writes brightness `FF00`, and sends RGB triples. Closing the device
//! returns every group to firmware control. Flash writes and the LED-count
//! reboot are not sent. A group whose firmware count is 0 is exposed as 16
//! LEDs, resizable, and requiring user mapping.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRealtekARGBControllers";

const GROUPS: usize = 5;
const MAX_LEDS: usize = 400;
const DEFAULT_LEDS: usize = 16;
const HEADER: usize = 80;
const GET: [u8; 31] = [
    0x56, 0x53, 0x42, 0x43, 0x78, 0x56, 0x34, 0x12, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x10, 0xE2,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
const SET: [u8; 31] = [
    0x56, 0x53, 0x42, 0x43, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0xE3,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
const END: [u8; 13] = [
    0x58, 0x53, 0x42, 0x53, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("RTL9209: {err}"))
}

fn channel(data_len: usize) -> (u8, usize) {
    if data_len <= 64 {
        (0x59, 64)
    } else if data_len <= 512 {
        (0x5A, 512)
    } else if data_len <= 1200 {
        (0x5B, 1200)
    } else if data_len <= 2048 {
        (0x5C, 2048)
    } else {
        (0x57, 4096)
    }
}

fn stage(template: &[u8; 31], data_len: usize, first: Option<u8>) -> ([u8; 31], u8, usize) {
    let mut command = *template;
    if let Some(byte) = first {
        command[0x04] = byte;
    }
    let len = (data_len as u32).to_le_bytes();
    command[0x08..0x0C].copy_from_slice(&len);
    command[0x1B..0x1F].copy_from_slice(&len);
    let (id, report_len) = channel(data_len);
    (command, id, report_len)
}

fn transfer(
    dev: &HidDevice,
    command: &[u8; 31],
    data: &mut [u8],
    is_in: bool,
) -> Result<(), DeviceError> {
    let first = if is_in || data.is_empty() {
        None
    } else {
        Some(data[0])
    };
    let (staged, id, report_len) = stage(command, data.len(), first);
    dev.send_feature_report(&staged).map_err(io)?;
    let mut report = vec![0u8; report_len];
    if is_in {
        report[0] = id;
        let read = dev.get_feature_report(&mut report).map_err(io)?;
        let copy = data.len().min(read);
        data[..copy].copy_from_slice(&report[..copy]);
    } else {
        report[..data.len()].copy_from_slice(data);
        report[0] = id;
        dev.send_feature_report(&report).map_err(io)?;
    }
    let mut end = END;
    let _ = dev.get_feature_report(&mut end);
    Ok(())
}

fn read_at(
    dev: &HidDevice,
    command: &[u8; 31],
    data_len: usize,
    offset: usize,
    out: &mut [u8],
) -> Result<(), DeviceError> {
    let (staged, id, report_len) = stage(command, data_len, None);
    dev.send_feature_report(&staged).map_err(io)?;
    let mut report = vec![0u8; report_len];
    report[0] = id;
    let read = dev.get_feature_report(&mut report).map_err(io)?;
    if offset + out.len() <= read {
        out.copy_from_slice(&report[offset..offset + out.len()]);
    }
    let mut end = END;
    let _ = dev.get_feature_report(&mut end);
    Ok(())
}

fn unlock(dev: &HidDevice) -> Result<(), DeviceError> {
    let mut command = GET;
    command[0x13] = 0x92;
    command[0x17..0x1B].copy_from_slice(&0xAC00_4000u32.to_le_bytes());
    let mut data = [0u8; 96];
    transfer(dev, &command, &mut data, true)
}

fn supports_openrgb(dev: &HidDevice) -> Result<bool, DeviceError> {
    let mut command = GET;
    command[0x13] = 0xCC;
    command[0x14] = 0x04;
    command[0x15] = 0x06;
    let mut data = [0u8; 1];
    transfer(dev, &command, &mut data, true)?;
    Ok(data[0] != 0)
}

fn read_header(dev: &HidDevice) -> Result<[u8; HEADER], DeviceError> {
    let mut command = GET;
    command[0x13] = 0xCC;
    command[0x14] = 0x02;
    let mut header = [0u8; HEADER];
    transfer(dev, &command, &mut header, true)?;
    Ok(header)
}

fn write_header(dev: &HidDevice, header: &[u8; HEADER]) -> Result<(), DeviceError> {
    let mut command = SET;
    command[0x13] = 0x4C;
    command[0x14] = 0x02;
    let mut data = *header;
    transfer(dev, &command, &mut data, false)
}

fn app_control(dev: &HidDevice, group: u8, app: bool) -> Result<(), DeviceError> {
    let mut command = SET;
    command[0x13] = 0x4C;
    command[0x14] = 0x01;
    command[0x15] = u8::from(app);
    command[0x16] = group;
    let mut data = [u8::from(app)];
    transfer(dev, &command, &mut data, false)
}

fn read_custled(dev: &HidDevice) -> Result<[u8; 16], DeviceError> {
    let mut command = GET;
    command[0x13] = 0x92;
    command[0x17..0x1B].copy_from_slice(&0xAC00_4000u32.to_le_bytes());
    let mut cust = [0u8; 16];
    read_at(dev, &command, 4096, 0x800 + 70, &mut cust)?;
    Ok(cust)
}

fn led_count(header: &[u8; HEADER], group: usize) -> usize {
    let offset = 32 + group * 2;
    usize::from(u16::from_le_bytes([header[offset], header[offset + 1]]))
}

fn direct_payload(colors: &[Color]) -> Vec<u8> {
    let mut data = Vec::with_capacity(colors.len() * 3);
    for color in colors {
        data.extend_from_slice(&[color.r, color.g, color.b]);
    }
    data
}

fn send_direct(dev: &HidDevice, group: u8, colors: &[Color]) -> Result<(), DeviceError> {
    let mut command = SET;
    command[0x13] = 0x4C;
    command[0x14] = 0x03;
    command[0x15] = 0x06;
    command[0x16] = group;
    command[0x17..0x1B].copy_from_slice(&(colors.len() as u32).to_le_bytes());
    let mut data = direct_payload(colors);
    transfer(dev, &command, &mut data, false)
}

#[derive(Clone, Copy)]
struct Group {
    index: usize,
    leds: usize,
    max_leds: usize,
    resizable: bool,
}

pub struct RealtekArgb {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    groups: Vec<Group>,
    header: [u8; HEADER],
    app: [bool; GROUPS],
    bright: [bool; GROUPS],
}

impl RealtekArgb {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.usage_page() != 0xFF00 || info.usage() != 0x0001 {
            return Err(io("unexpected usage"));
        }
        let device = info.open_device(api).map_err(io)?;
        unlock(&device)?;
        if !supports_openrgb(&device)? {
            return Err(io("OpenRGB control is not supported"));
        }
        let header = read_header(&device)?;
        for group in 0..GROUPS {
            let mut command = GET;
            command[0x13] = 0xCC;
            command[0x14] = 0x02;
            let offset = (HEADER + group * 96) as u32;
            command[0x17..0x1B].copy_from_slice(&offset.to_le_bytes());
            let mut data = [0u8; 96];
            transfer(&device, &command, &mut data, true)?;
        }
        for group in 0..GROUPS as u8 {
            app_control(&device, group, false)?;
        }
        let cust = read_custled(&device)?;
        let mut groups = Vec::new();
        if cust[0] != 0 {
            let mut fixed_leds = 0usize;
            let mut fixed_groups = 0usize;
            let mut valid = 0usize;
            for group in 0..GROUPS {
                if cust[5] & (1 << group) != 0 {
                    valid += 1;
                    if cust[4] & (1 << group) != 0 {
                        fixed_groups += 1;
                        fixed_leds += led_count(&header, group);
                    }
                }
            }
            let flexible = valid.saturating_sub(fixed_groups).max(1);
            let flexible_max = MAX_LEDS.saturating_sub(fixed_leds) / flexible;
            for group in 0..GROUPS {
                if cust[5] & (1 << group) == 0 {
                    continue;
                }
                let firmware = led_count(&header, group).min(MAX_LEDS);
                let fixed = cust[4] & (1 << group) != 0;
                let (leds, max_leds, resizable) = if fixed {
                    (firmware.max(1), firmware.max(1), false)
                } else if firmware == 0 {
                    let max_leds = flexible_max.max(1);
                    (DEFAULT_LEDS.min(max_leds), max_leds, true)
                } else {
                    (firmware, flexible_max.max(firmware), true)
                };
                groups.push(Group {
                    index: group,
                    leds,
                    max_leds,
                    resizable,
                });
            }
        }
        if groups.is_empty() {
            return Err(io("no enabled ARGB group"));
        }
        let channels = groups
            .iter()
            .enumerate()
            .map(|(index, group)| ChannelInfo {
                index,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                hardware_label: format!("ARGB Strip {}", index + 1),
                default_led_count: group.leds,
                max_led_count: group.max_leds,
                resizable: group.resizable,
                requires_user_mapping: group.resizable,
            })
            .collect();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "realtek-rtl9209".into(),
                vendor: "Realtek".into(),
                model: "RTL9209".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            device: Mutex::new(device),
            groups,
            header,
            app: [false; GROUPS],
            bright: [false; GROUPS],
        })
    }
}

impl RgbDevice for RealtekArgb {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &[]
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let group = *self
            .groups
            .get(index)
            .ok_or(DeviceError::InvalidChannel(index))?;
        if colors.is_empty() || colors.len() > group.max_leds {
            return Err(io("unexpected LED count"));
        }
        let need_app = !self.app[group.index];
        let need_bright = !self.bright[group.index];
        let mut header = self.header;
        if need_bright {
            let offset = 42 + group.index * 2;
            header[offset..offset + 2].copy_from_slice(&0xFF00u16.to_le_bytes());
        }
        {
            let device = self.device.lock().map_err(io)?;
            if need_app {
                app_control(&device, group.index as u8, true)?;
            }
            if need_bright {
                write_header(&device, &header)?;
            }
            send_direct(&device, group.index as u8, colors)?;
        }
        self.app[group.index] = true;
        if need_bright {
            self.header = header;
            self.bright[group.index] = true;
        }
        Ok(())
    }
}

impl Drop for RealtekArgb {
    fn drop(&mut self) {
        if let Ok(device) = self.device.lock() {
            for group in 0..GROUPS as u8 {
                let _ = app_control(&device, group, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfers_match_openrgb() {
        let (command, id, len) = stage(&SET, 3, Some(1));
        assert_eq!(&command[..4], &[0x56, 0x53, 0x42, 0x43]);
        assert_eq!(command[0x04], 1);
        assert_eq!(&command[0x08..0x0C], &3u32.to_le_bytes());
        assert_eq!(&command[0x0E..0x10], &[0x10, 0xE3]);
        assert_eq!(id, 0x59);
        assert_eq!(len, 64);
        let payload = direct_payload(&[Color::new(1, 2, 3)]);
        assert_eq!(payload, vec![1, 2, 3]);
        assert_eq!(channel(1200), (0x5B, 1200));
        assert_eq!(channel(1201), (0x5C, 2048));
    }

    #[test]
    fn the_catalog_row_is_the_rtl9209() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x0BDA);
        assert_eq!(found[0].1, 0x9209);
    }
}
