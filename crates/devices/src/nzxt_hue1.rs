//! NZXT Smart Device V1, also called Hue 1.
//!
//! Reports follow OpenRGB `NZXTHue1Controller` (GPL-2.0-or-later). Open
//! writes `01 5C`, then `01 5D`, and reads until a 21-byte reply arrives.
//! The accessory type is reply byte `0x10` shifted right by 3. Type `0` is
//! a Hue+ strip with 10 LEDs per device. Any other type is an Aer RGB fan
//! with 8 LEDs per device. The device count is reply byte `0x11`. Direct
//! color is fixed mode `00` in two 65-byte writes: `02 4B` with up to 20
//! GRB colors at byte `05`, then `03` with the remaining colors at byte
//! `01`. OpenRGB copies the second packet from the start of the color
//! buffer, so that packet repeats the first colors. The port does the same.
//! The LED count is capped at 40. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectNZXTHue1Controllers";

const MAX_LEDS: usize = 40;
const REPORT: usize = 65;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("NZXT Hue 1: {err}"))
}

fn command(report_id: u8, code: u8) -> [u8; REPORT] {
    let mut report = [0u8; REPORT];
    report[0] = report_id;
    report[1] = code;
    report
}

fn color_bytes(colors: &[Color]) -> [u8; MAX_LEDS * 3] {
    let mut data = [0u8; MAX_LEDS * 3];
    for (index, color) in colors.iter().take(MAX_LEDS).enumerate() {
        let offset = index * 3;
        data[offset] = color.g;
        data[offset + 1] = color.r;
        data[offset + 2] = color.b;
    }
    data
}

fn direct_packets(colors: &[Color]) -> [[u8; REPORT]; 2] {
    let data = color_bytes(colors);
    let count = colors.len().min(MAX_LEDS);
    let first = count.min(20);
    let mut packet1 = [0u8; REPORT];
    packet1[0] = 0x02;
    packet1[1] = 0x4B;
    packet1[2] = 0x00;
    packet1[5..5 + first * 3].copy_from_slice(&data[..first * 3]);
    let mut packet2 = [0u8; REPORT];
    packet2[0] = 0x03;
    let rest = count - first;
    packet2[1..1 + rest * 3].copy_from_slice(&data[..rest * 3]);
    [packet1, packet2]
}

fn led_count(reply: &[u8]) -> usize {
    let devices = usize::from(reply[0x11]);
    let per_device = if reply[0x10] >> 3 == 0 { 10 } else { 8 };
    (devices * per_device).min(MAX_LEDS)
}

pub struct NzxtHue1 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    leds: usize,
}

impl NzxtHue1 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        let device = info.open_device(api).map_err(io)?;
        device.write(&command(0x01, 0x5C)).map_err(io)?;
        device.write(&command(0x01, 0x5D)).map_err(io)?;
        let mut reply = [0u8; 21];
        let mut read = 0;
        for _ in 0..50 {
            read = device.read_timeout(&mut reply, 100).unwrap_or(0);
            if read == 21 {
                break;
            }
        }
        if read != 21 {
            return Err(io("accessory reply was not returned"));
        }
        let leds = led_count(&reply);
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "nzxt-smart-device-v1".into(),
                vendor: "NZXT".into(),
                model: "NZXT Smart Device V1".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Hue 1 Channel".into(),
                    default_led_count: leds,
                    max_led_count: MAX_LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            leds,
        })
    }
}

impl RgbDevice for NzxtHue1 {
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
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != self.leds {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        for packet in direct_packets(colors) {
            device.write(&packet).map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        let init = command(0x01, 0x5C);
        assert_eq!(&init[..2], &[0x01, 0x5C]);
        let start = command(0x01, 0x5D);
        assert_eq!(&start[..2], &[0x01, 0x5D]);
        let mut reply = [0u8; 21];
        reply[0x10] = 0x00;
        reply[0x11] = 2;
        assert_eq!(led_count(&reply), 20);
        reply[0x10] = 0x08;
        reply[0x11] = 3;
        assert_eq!(led_count(&reply), 24);
        reply[0x11] = 8;
        assert_eq!(led_count(&reply), 40);

        let colors = [Color::new(1, 2, 3), Color::new(4, 5, 6)];
        let packets = direct_packets(&colors);
        assert_eq!(&packets[0][..8], &[0x02, 0x4B, 0x00, 0x00, 0x00, 2, 1, 3]);
        assert_eq!(&packets[0][8..11], &[5, 4, 6]);
        assert_eq!(packets[1][0], 0x03);
        assert_eq!(packets[1][1], 0);

        let mut many = vec![Color::BLACK; 21];
        many[0] = Color::new(9, 8, 7);
        many[20] = Color::new(1, 1, 1);
        let packets = direct_packets(&many);
        assert_eq!(&packets[0][5..8], &[8, 9, 7]);
        assert_eq!(&packets[1][1..4], &[8, 9, 7]);
    }

    #[test]
    fn the_catalog_row_is_the_smart_device_v1() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 0x1E71);
        assert_eq!(found[0].1, 0x1714);
    }
}
