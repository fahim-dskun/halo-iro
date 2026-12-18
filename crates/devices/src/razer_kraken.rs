//! Original Razer Kraken headsets.
//!
//! Protocol facts follow OpenRGB's RazerKrakenController (GPL-2.0-or-later, detector
//! `DetectRazerKrakenControllers`). Each command is a 37-byte output report: report id
//! `0x04`, destination `0x40`, a length, a 16-bit address, then the payload. The effect
//! byte is `0x01` (static on). The 7.1 Chroma, 7.1 V2, and Ultimate also send one RGB
//! triple to `0x1189` and use effect address `0x172D`. The original 7.1 only sends the
//! effect byte to `0x1008`. The headset saves the color, so an unchanged frame is not
//! written again.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRazerKrakenControllers";

const REPORT: usize = 37;
const COLOR_ADDRESS: u16 = 0x1189;

struct Model {
    mode_address: u16,
    sends_color: bool,
}

pub struct RazerKraken {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    mode_address: u16,
    sends_color: bool,
    last: Option<Color>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Razer Kraken: {err}"))
}

fn model(pid: u16) -> Option<Model> {
    Some(match pid {
        0x0501 | 0x0506 => Model {
            mode_address: 0x1008,
            sends_color: false,
        },
        0x0504 | 0x0510 | 0x0527 => Model {
            mode_address: 0x172D,
            sends_color: true,
        },
        _ => return None,
    })
}

pub(crate) fn command(length: u8, address: u16, payload: &[u8]) -> [u8; REPORT] {
    let mut packet = [0u8; REPORT];
    packet[0] = 0x04;
    packet[1] = 0x40;
    packet[2] = length;
    packet[3] = (address >> 8) as u8;
    packet[4] = address as u8;
    packet[5..5 + payload.len()].copy_from_slice(payload);
    packet
}

fn write_report(dev: &HidDevice, packet: &[u8; REPORT]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Razer Kraken: {err}")))?;
    Ok(())
}

impl RazerKraken {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let Some(model) = model(info.product_id()) else {
            return Err(io(format!("unexpected pid {:#06x}", info.product_id())));
        };
        let dev = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("razer-kraken-{:04x}", info.product_id()),
                vendor: "Razer".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Headset".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            mode_address: model.mode_address,
            sends_color: model.sends_color,
            last: None,
        })
    }
}

impl RgbDevice for RazerKraken {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Headset)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 || colors.len() != 1 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if self.last == Some(colors[0]) {
            return Ok(());
        }
        let dev = self.dev.lock().map_err(|_| io("device lock poisoned"))?;
        if self.sends_color {
            let color = colors[0];
            write_report(
                &dev,
                &command(3, COLOR_ADDRESS, &[color.r, color.g, color.b]),
            )?;
        }
        write_report(&dev, &command(1, self.mode_address, &[0x01]))?;
        self.last = Some(colors[0]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chroma_sends_color_then_the_v2_effect() {
        let color = command(3, 0x1189, &[1, 2, 3]);
        assert_eq!(&color[..8], &[0x04, 0x40, 0x03, 0x11, 0x89, 1, 2, 3]);
        let effect = command(1, 0x172D, &[0x01]);
        assert_eq!(&effect[..6], &[0x04, 0x40, 0x01, 0x17, 0x2D, 0x01]);
        assert!(model(0x0504).unwrap().sends_color);
        assert!(model(0x0510).unwrap().sends_color);
        assert!(model(0x0527).unwrap().sends_color);
    }

    #[test]
    fn original_kraken_only_sets_the_effect() {
        let original = model(0x0501).unwrap();
        assert!(!original.sends_color);
        assert_eq!(original.mode_address, 0x1008);
        assert_eq!(model(0x0506).unwrap().mode_address, 0x1008);
        let effect = command(1, original.mode_address, &[0x01]);
        assert_eq!(&effect[..6], &[0x04, 0x40, 0x01, 0x10, 0x08, 0x01]);
    }

    #[test]
    fn every_catalog_row_maps() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 5);
        for row in rows {
            assert!(model(row.1 as u16).is_some(), "{:#06x}", row.1);
        }
    }
}
