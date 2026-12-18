//! Instant Microelectronics gaming mice.
//!
//! Protocol facts follow OpenRGB's InstantMouseController (GPL-2.0-or-later, detector
//! `DetectInstantMouseControllers`). Reports are 8-byte feature reports with id `0x07`.
//! Direct mode is `07 13 FF A0 0B 08 00 00`: mode `0x0A`, six lights, brightness `0x07`
//! stored inverted in the high nibble. Each color is sent six times, once per DPI slot.
//! A channel is a 4-bit value, `0xF` minus the 8-bit channel divided by 16, and green
//! sits in the low nibble of the slot byte. Nothing is saved.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectInstantMouseControllers";

const PACKET: usize = 8;
const PIDS: &[u16] = &[0x1030, 0x1040, 0x1440, 0x1540];

pub struct InstantMouse {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    direct: bool,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Instant mouse: {err}"))
}

fn nibble(channel: u8) -> u8 {
    0x0F - channel / 16
}

pub(crate) fn direct_mode() -> [u8; PACKET] {
    [0x07, 0x13, 0xFF, 0xA0, 0x0B, 0x08, 0x00, 0x00]
}

pub(crate) fn color_reports(color: Color) -> [[u8; PACKET]; 6] {
    let red = nibble(color.r);
    let green = nibble(color.g);
    let blue = nibble(color.b);
    let mut reports = [[0u8; PACKET]; 6];
    for (index, slot) in [0u8, 2, 4, 6, 8, 0x0A].into_iter().enumerate() {
        reports[index][0] = 0x07;
        reports[index][1] = 0x14;
        reports[index][2] = (slot << 4) | green;
        reports[index][3] = (red << 4) | blue;
    }
    reports
}

fn send(dev: &HidDevice, packet: &[u8; PACKET]) -> Result<(), DeviceError> {
    dev.send_feature_report(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Instant mouse: {err}")))
}

impl InstantMouse {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        if !PIDS.contains(&pid) {
            return Err(io(format!("unexpected pid {pid:#06x}")));
        }
        let dev = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("instant-mouse-{pid:04x}"),
                vendor: "Instant Microelectronics".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Mouse".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            direct: false,
        })
    }
}

impl RgbDevice for InstantMouse {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 || colors.len() != 1 {
            return Err(DeviceError::InvalidChannel(index));
        }
        let dev = self.dev.get_mut().map_err(io)?;
        if !self.direct {
            send(dev, &direct_mode())?;
            self.direct = true;
        }
        for report in color_reports(colors[0]) {
            send(dev, &report)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_mode_and_inverted_nibbles() {
        assert_eq!(
            direct_mode(),
            [0x07, 0x13, 0xFF, 0xA0, 0x0B, 0x08, 0x00, 0x00]
        );
        let white = color_reports(Color {
            r: 255,
            g: 255,
            b: 255,
        });
        assert_eq!(&white[0][..4], &[0x07, 0x14, 0x00, 0x00]);
        assert_eq!(white[5][2], 0xA0);
        let red = color_reports(Color { r: 255, g: 0, b: 0 });
        assert_eq!(&red[0][2..4], &[0x0F, 0x0F]);
        assert_eq!(red[3][2], 0x6F);
    }

    #[test]
    fn every_catalog_row_maps() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 4);
        for row in rows {
            assert!(PIDS.contains(&(row.1 as u16)), "{:#06x}", row.1);
        }
    }
}
