//! Cooler Master RGB controller (four ports).
//!
//! Protocol facts follow OpenRGB's CMRGBController (GPL-2.0-or-later, detector
//! `DetectCoolerMasterRGB`). Reports are 65 bytes and start with `0` because Windows
//! needs a report-id byte. There is no direct mode. The color path is the Multiple
//! mode sequence: flow `80`, custom-color start, four RGB colors, mode `04`, custom
//! start again, the full config (speed `0`, brightness `FF`, first port as the mode
//! color), apply `50 55`, then flow `00`. The controller saves that sequence on its
//! own, so an unchanged frame is not written again.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCoolerMasterRGB";

const PACKET: usize = 65;
const PID: u16 = 0x004F;

pub struct CoolerMasterRgb {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    last: Option<Vec<Color>>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cooler Master RGB: {err}"))
}

fn blank() -> [u8; PACKET] {
    [0u8; PACKET]
}

pub(crate) fn multiple_packets(colors: &[Color]) -> [[u8; PACKET]; 8] {
    let port = |index: usize| colors.get(index).copied().unwrap_or(Color::BLACK);
    let mut flow_on = blank();
    flow_on[1] = 0x41;
    flow_on[2] = 0x80;
    let mut start = blank();
    start[1] = 0x51;
    start[2] = 0x30;
    let mut leds = blank();
    leds[1] = 0x51;
    leds[2] = 0xA8;
    for (index, color) in (0..4).map(|index| (index, port(index))) {
        let at = 5 + index * 3;
        leds[at] = color.r;
        leds[at + 1] = color.g;
        leds[at + 2] = color.b;
    }
    let mut mode = blank();
    mode[1] = 0x51;
    mode[2] = 0x28;
    mode[5] = 0x04;
    let mut config = blank();
    config[1] = 0x51;
    config[2] = 0x2C;
    config[5] = 0x04;
    config[8] = 0xFF;
    config[9] = 0xFF;
    config[10] = 0xFF;
    let first = port(0);
    config[11] = first.r;
    config[12] = first.g;
    config[13] = first.b;
    for byte in &mut config[17..] {
        *byte = 0xFF;
    }
    let mut apply = blank();
    apply[1] = 0x50;
    apply[2] = 0x55;
    let mut flow_off = blank();
    flow_off[1] = 0x41;
    [flow_on, start, leds, mode, start, config, apply, flow_off]
}

fn write_packet(dev: &HidDevice, packet: &[u8; PACKET]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Cooler Master RGB: {err}")))?;
    let mut reply = [0u8; PACKET];
    dev.read_timeout(&mut reply, 250).ok();
    Ok(())
}

impl CoolerMasterRgb {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        if info.product_id() != PID {
            return Err(io(format!("unexpected pid {:#06x}", info.product_id())));
        }
        let dev = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("cm-rgb-{PID:04x}"),
                vendor: "Cooler Master".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Controller".into(),
                    default_led_count: 4,
                    max_led_count: 4,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            last: None,
        })
    }
}

impl RgbDevice for CoolerMasterRgb {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let mut next = vec![Color::BLACK; 4];
        for (cell, color) in next.iter_mut().zip(leds) {
            *cell = *color;
        }
        if self.last.as_ref() == Some(&next) {
            return Ok(());
        }
        let dev = self.dev.get_mut().map_err(io)?;
        for packet in multiple_packets(&next) {
            write_packet(dev, &packet)?;
        }
        self.last = Some(next);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_row_maps_to_the_rgb_controller() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, i32::from(PID));
    }

    #[test]
    fn multiple_mode_sequence() {
        let packets = multiple_packets(&[
            Color { r: 1, g: 2, b: 3 },
            Color { r: 4, g: 5, b: 6 },
            Color { r: 7, g: 8, b: 9 },
            Color {
                r: 10,
                g: 11,
                b: 12,
            },
        ]);
        assert_eq!(&packets[0][..3], &[0x00, 0x41, 0x80]);
        assert_eq!(&packets[1][..3], &[0x00, 0x51, 0x30]);
        assert_eq!(&packets[2][..3], &[0x00, 0x51, 0xA8]);
        assert_eq!(&packets[2][5..17], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(&packets[3][..6], &[0x00, 0x51, 0x28, 0x00, 0x00, 0x04]);
        assert_eq!(
            &packets[5][..14],
            &[0x00, 0x51, 0x2C, 0x00, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xFF, 0xFF, 1, 2, 3]
        );
        assert!(packets[5][17..].iter().all(|byte| *byte == 0xFF));
        assert_eq!(&packets[6][..3], &[0x00, 0x50, 0x55]);
        assert_eq!(&packets[7][..3], &[0x00, 0x41, 0x00]);
    }
}
