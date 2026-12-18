//! Razer Kraken V3 headsets, including the Kitty V2 editions on this detector.
//!
//! Protocol facts follow OpenRGB's RazerKrakenV3Controller (GPL-2.0-or-later, detector
//! `DetectRazerKrakenV3Controllers`). Reports are 15 bytes and start with report id
//! `0x40`. Direct mode is `01 00 0F 08`, brightness is `02` with `0xFF` in the third
//! argument, and the color command is `03` with RGB starting at the second argument.
//! The LED count is the device column count: one LED on the V3 models, four on both
//! Kitty editions. Nothing is saved.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRazerKrakenV3Controllers";

const REPORT: usize = 15;

struct Model {
    channels: &'static [(&'static str, u8)],
}

pub struct RazerKrakenV3 {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    counts: Vec<usize>,
    cache: Vec<Vec<Color>>,
    armed: bool,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Razer Kraken V3: {err}"))
}

fn model(pid: u16) -> Option<Model> {
    Some(match pid {
        0x0533 | 0x0537 | 0x0549 => Model {
            channels: &[("Headset", 1)],
        },
        0x0554 => Model {
            channels: &[
                ("Left Cat Ear", 1),
                ("Right Cat Ear", 1),
                ("Left Logo", 1),
                ("Right Logo", 1),
            ],
        },
        0x0560 => Model {
            channels: &[("Headset Left", 1), ("Headset Right", 1), ("Cat ears", 2)],
        },
        _ => return None,
    })
}

pub(crate) fn direct_mode() -> [u8; REPORT] {
    let mut packet = [0u8; REPORT];
    packet[0] = 0x40;
    packet[1] = 0x01;
    packet[3] = 0x0F;
    packet[4] = 0x08;
    packet
}

pub(crate) fn brightness() -> [u8; REPORT] {
    let mut packet = [0u8; REPORT];
    packet[0] = 0x40;
    packet[1] = 0x02;
    packet[4] = 0xFF;
    packet
}

pub(crate) fn color_packet(leds: &[Color]) -> [u8; REPORT] {
    let mut packet = [0u8; REPORT];
    packet[0] = 0x40;
    packet[1] = 0x03;
    for (index, color) in leds.iter().enumerate() {
        let offset = 3 + index * 3;
        packet[offset] = color.r;
        packet[offset + 1] = color.g;
        packet[offset + 2] = color.b;
    }
    packet
}

fn write_report(dev: &HidDevice, packet: &[u8; REPORT]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Razer Kraken V3: {err}")))?;
    Ok(())
}

impl RazerKrakenV3 {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let Some(model) = model(info.product_id()) else {
            return Err(io(format!("unexpected pid {:#06x}", info.product_id())));
        };
        let dev = info.open_device(api).map_err(io)?;
        let channels = model
            .channels
            .iter()
            .enumerate()
            .map(|(index, (label, count))| ChannelInfo {
                index,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                hardware_label: (*label).into(),
                default_led_count: *count as usize,
                max_led_count: *count as usize,
                resizable: false,
                requires_user_mapping: false,
            })
            .collect();
        let counts: Vec<_> = model
            .channels
            .iter()
            .map(|(_, count)| *count as usize)
            .collect();
        let cache = counts
            .iter()
            .map(|count| vec![Color::BLACK; *count])
            .collect();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("razer-kraken-v3-{:04x}", info.product_id()),
                vendor: "Razer".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            dev: Mutex::new(dev),
            counts,
            cache,
            armed: false,
        })
    }
}

impl RgbDevice for RazerKrakenV3 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Headset)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let Some(expected) = self.counts.get(index) else {
            return Err(DeviceError::InvalidChannel(index));
        };
        if colors.len() != *expected {
            return Err(DeviceError::InvalidChannel(index));
        }
        self.cache[index] = colors.to_vec();
        let flat: Vec<Color> = self.cache.iter().flatten().copied().collect();
        let dev = self.dev.lock().map_err(|_| io("device lock poisoned"))?;
        if !self.armed {
            write_report(&dev, &direct_mode())?;
            write_report(&dev, &brightness())?;
            self.armed = true;
        }
        write_report(&dev, &color_packet(&flat))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_mode_brightness_and_one_led() {
        assert_eq!(&direct_mode()[..5], &[0x40, 0x01, 0x00, 0x0F, 0x08]);
        assert_eq!(&brightness()[..5], &[0x40, 0x02, 0x00, 0x00, 0xFF]);
        let packet = color_packet(&[Color { r: 9, g: 8, b: 7 }]);
        assert_eq!(&packet[..6], &[0x40, 0x03, 0x00, 9, 8, 7]);
        assert_eq!(packet.len(), 15);
    }

    #[test]
    fn kitty_packs_four_leds_from_the_second_argument() {
        let packet = color_packet(&[
            Color { r: 1, g: 0, b: 0 },
            Color { r: 0, g: 2, b: 0 },
            Color { r: 0, g: 0, b: 3 },
            Color { r: 4, g: 5, b: 6 },
        ]);
        assert_eq!(&packet[3..15], &[1, 0, 0, 0, 2, 0, 0, 0, 3, 4, 5, 6]);
        assert_eq!(model(0x0554).unwrap().channels.len(), 4);
        assert_eq!(model(0x0560).unwrap().channels[2].1, 2);
    }

    #[test]
    fn every_catalog_row_maps() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 5);
        for row in rows {
            let model = model(row.1 as u16).unwrap_or_else(|| panic!("{:#06x}", row.1));
            let leds: u8 = model.channels.iter().map(|(_, count)| *count).sum();
            assert!(leds == 1 || leds == 4, "{:#06x}", row.1);
        }
    }
}
