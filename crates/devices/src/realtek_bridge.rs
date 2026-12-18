//! Realtek USB-to-SSD bridges with an ARGB strip: RTL9201, RTL9210, RTL9220.
//!
//! Reports follow OpenRGB `RealtekBridgeController` (GPL-2.0-or-later). Each
//! transfer is a 31-byte command, a data report whose id depends on the
//! payload length, then the 13-byte end report. Direct color is RGB, one
//! triplet per LED. The LED count comes from the bridge. Closing the device
//! drops software control. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRealtekBridgeControllers";

const SET: [u8; 31] = [
    0x56, 0x53, 0x42, 0x43, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0xE3,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
const GET: [u8; 31] = [
    0x56, 0x53, 0x42, 0x43, 0x78, 0x56, 0x34, 0x12, 0x00, 0x00, 0x00, 0x00, 0x80, 0x00, 0x10, 0xE2,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
const END: [u8; 13] = [
    0x58, 0x53, 0x42, 0x53, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
];
const MAX_LEDS: usize = 20;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Realtek bridge: {err}"))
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

fn stage(template: &[u8; 31], data: &[u8], is_in: bool) -> ([u8; 31], Vec<u8>, [u8; 13]) {
    let mut command = *template;
    if !is_in && !data.is_empty() {
        command[0x04] = data[0];
    }
    let len = (data.len() as u32).to_le_bytes();
    command[0x08..0x0C].copy_from_slice(&len);
    command[0x1B..0x1F].copy_from_slice(&len);
    let (id, report_len) = channel(data.len());
    let mut report = vec![0u8; report_len];
    report[..data.len()].copy_from_slice(data);
    report[0] = id;
    (command, report, END)
}

fn transfer(
    dev: &HidDevice,
    template: &[u8; 31],
    data: &[u8],
    is_in: bool,
) -> Result<Vec<u8>, DeviceError> {
    let (command, mut report, mut end) = stage(template, data, is_in);
    dev.send_feature_report(&command).map_err(io)?;
    if is_in {
        dev.get_feature_report(&mut report).map_err(io)?;
    } else {
        dev.send_feature_report(&report).map_err(io)?;
    }
    let _ = dev.get_feature_report(&mut end);
    Ok(report[..data.len()].to_vec())
}

fn put_u32(command: &mut [u8; 31], offset: usize, value: u32) {
    command[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn app_control(dev: &HidDevice, enabled: bool) -> Result<(), DeviceError> {
    let mut command = SET;
    command[0x13] = 0x4C;
    command[0x14] = 0x01;
    command[0x15] = u8::from(enabled);
    transfer(dev, &command, &[u8::from(enabled)], false)?;
    Ok(())
}

fn read_header(dev: &HidDevice) -> Result<Vec<u8>, DeviceError> {
    let mut unlock = GET;
    unlock[0x13] = 0x92;
    put_u32(&mut unlock, 0x17, 0xAC00_4000);
    let _ = transfer(dev, &unlock, &[0u8; 96], true);

    let mut header = GET;
    header[0x13] = 0xCC;
    header[0x14] = 0x02;
    let hdr = transfer(dev, &header, &[0u8; 64], true)?;

    let mut body = GET;
    body[0x13] = 0xCC;
    body[0x14] = 0x02;
    put_u32(&mut body, 0x17, 64);
    let _ = transfer(dev, &body, &[0u8; 3220], true);
    Ok(hdr)
}

fn supports_direct(dev: &HidDevice) -> bool {
    let mut command = GET;
    command[0x13] = 0xCC;
    command[0x14] = 0x04;
    command[0x15] = 6;
    transfer(dev, &command, &[0], true)
        .map(|reply| reply.first().copied().unwrap_or(0) != 0)
        .unwrap_or(false)
}

fn direct_command(colors: &[Color]) -> [u8; 31] {
    let mut command = SET;
    command[0x13] = 0x4C;
    command[0x14] = 0x03;
    command[0x15] = 6;
    put_u32(&mut command, 0x17, colors.len() as u32);
    command
}

fn direct_bytes(colors: &[Color]) -> Vec<u8> {
    let mut data = Vec::with_capacity(colors.len() * 3);
    for color in colors {
        data.extend([color.r, color.g, color.b]);
    }
    data
}

pub struct RealtekBridge {
    descriptor: DeviceDescriptor,
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
    header: Vec<u8>,
    brightness: u8,
    brightness_sent: bool,
}

impl RealtekBridge {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Option<Self>, DeviceError> {
        let dev = info.open_device(api).map_err(io)?;
        let header = read_header(&dev).unwrap_or_default();
        let _ = app_control(&dev, true);
        if !supports_direct(&dev) || header.len() < 30 {
            let _ = app_control(&dev, false);
            return Ok(None);
        }
        let leds = i32::from_le_bytes(header[24..28].try_into().unwrap_or([0; 4]));
        if !(1..=MAX_LEDS as i32).contains(&leds) {
            let _ = app_control(&dev, false);
            return Ok(None);
        }
        let stored = u16::from_le_bytes(header[28..30].try_into().unwrap_or([0; 2]));
        let brightness = (stored >> 8) as u8;
        let brightness = if brightness == 0 { 255 } else { brightness };
        let leds = leds as usize;
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("realtek-{:04x}", info.product_id()),
                vendor: "Realtek".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: name.into(),
                    default_led_count: leds,
                    max_led_count: leds,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            positions: Vec::new(),
            device: Mutex::new(dev),
            header,
            brightness,
            brightness_sent: false,
        }))
    }
}

impl Drop for RealtekBridge {
    fn drop(&mut self) {
        if let Ok(dev) = self.device.lock() {
            let _ = app_control(&dev, false);
        }
    }
}

impl RgbDevice for RealtekBridge {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        let count = self.descriptor.channels[0].default_led_count;
        let colors: Vec<Color> = (0..count)
            .map(|led| colors.get(led).copied().unwrap_or(Color::BLACK))
            .collect();
        let dev = self.device.lock().map_err(io)?;
        app_control(&dev, true)?;
        if !self.brightness_sent {
            let mut header = self.header.clone();
            header.resize(64, 0);
            let bright = u16::from(self.brightness) << 8;
            header[28..30].copy_from_slice(&bright.to_le_bytes());
            let mut header_cmd = SET;
            header_cmd[0x13] = 0x4C;
            header_cmd[0x14] = 0x02;
            transfer(&dev, &header_cmd, &header, false)?;
            self.header = header;
            self.brightness_sent = true;
        }
        let data = direct_bytes(&colors);
        transfer(&dev, &direct_command(&colors), &data, false)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_report_matches_openrgb() {
        let colors = [Color::new(255, 0, 0), Color::new(0, 255, 0)];
        let mut command = direct_command(&colors);
        let data = direct_bytes(&colors);
        let (packet, report, end) = stage(&command, &data, false);
        command[0x04] = 255;
        let len = 6u32.to_le_bytes();
        command[0x08..0x0C].copy_from_slice(&len);
        command[0x1B..0x1F].copy_from_slice(&len);
        assert_eq!(packet, command);
        assert_eq!(&packet[0x13..0x16], &[0x4C, 0x03, 6]);
        assert_eq!(&packet[0x17..0x1B], &2u32.to_le_bytes());
        assert_eq!(report.len(), 64);
        assert_eq!(report[0], 0x59);
        assert_eq!(&report[1..6], &[0, 0, 0, 255, 0]);
        assert_eq!(&end[..4], &[0x58, 0x53, 0x42, 0x53]);
        assert_eq!(channel(96), (0x5A, 512));
        assert_eq!(channel(3220), (0x57, 4096));
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 3);
        for row in found {
            assert_eq!(row.0, 0x0BDA);
            assert!(matches!(row.1, 0x9201 | 0x9210 | 0x9220));
        }
    }
}
