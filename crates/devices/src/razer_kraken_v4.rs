//! Razer Kraken V4 and Kitty V3 Pro, wired and wireless.
//!
//! Protocol facts follow OpenRGB's RazerKrakenV4Controller (GPL-2.0-or-later, detector
//! `DetectRazerKrakenV4Controllers`). The color report is 64 bytes: report id `0x02`,
//! transaction id `0x60`, command class `0x0F`, command id `0x03`. The payload length is
//! `5 + 3 * columns`. Arguments 2 through 4 are `0, 0, columns - 1`, then RGB. Wireless
//! models set the wireless flag to `0x80`. The checksum byte stays zero on send. The V4
//! has 9 LEDs. The Kitty V3 Pro adds one ear LED, so its column count is 10. Nothing is
//! saved.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectRazerKrakenV4Controllers";

const REPORT: usize = 64;

struct Model {
    wireless: bool,
    channels: &'static [(&'static str, u8)],
}

pub struct RazerKrakenV4 {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    wireless: bool,
    counts: Vec<usize>,
    cache: Vec<Vec<Color>>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Razer Kraken V4: {err}"))
}

fn model(pid: u16) -> Option<Model> {
    Some(match pid {
        0x056B => Model {
            wireless: false,
            channels: &[("Headset", 9)],
        },
        0x056C => Model {
            wireless: true,
            channels: &[("Headset", 9)],
        },
        0x0587 => Model {
            wireless: false,
            channels: &[("Headset", 9), ("Ears", 1)],
        },
        0x0588 => Model {
            wireless: true,
            channels: &[("Headset", 9), ("Ears", 1)],
        },
        _ => return None,
    })
}

pub(crate) fn direct(wireless: bool, leds: &[Color]) -> [u8; REPORT] {
    let mut packet = [0u8; REPORT];
    packet[0] = 0x02;
    packet[2] = 0x60;
    packet[6] = (5 + leds.len() * 3) as u8;
    packet[7] = 0x0F;
    packet[8] = 0x03;
    if wireless {
        packet[9] = 0x80;
    }
    packet[14] = leds.len().saturating_sub(1) as u8;
    for (index, color) in leds.iter().enumerate() {
        let offset = 15 + index * 3;
        packet[offset] = color.r;
        packet[offset + 1] = color.g;
        packet[offset + 2] = color.b;
    }
    packet
}

fn write_report(dev: &HidDevice, packet: &[u8; REPORT]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Razer Kraken V4: {err}")))?;
    Ok(())
}

impl RazerKrakenV4 {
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
                id: format!("razer-kraken-v4-{:04x}", info.product_id()),
                vendor: "Razer".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            dev: Mutex::new(dev),
            wireless: model.wireless,
            counts,
            cache,
        })
    }
}

impl RgbDevice for RazerKrakenV4 {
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
        write_report(&dev, &direct(self.wireless, &flat))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wired_v4_lays_out_nine_leds_and_leaves_the_checksum_clear() {
        let leds = vec![Color { r: 1, g: 2, b: 3 }; 9];
        let packet = direct(false, &leds);
        assert_eq!(packet.len(), 64);
        assert_eq!(packet[0], 0x02);
        assert_eq!(packet[2], 0x60);
        assert_eq!(packet[6], 5 + 27);
        assert_eq!(&packet[7..10], &[0x0F, 0x03, 0x00]);
        assert_eq!(packet[14], 8);
        assert_eq!(&packet[15..18], &[1, 2, 3]);
        assert_eq!(packet[62], 0);
    }

    #[test]
    fn wireless_kitty_sets_the_flag_and_the_tenth_led() {
        let mut leds = vec![Color::BLACK; 10];
        leds[9] = Color { r: 7, g: 8, b: 9 };
        let packet = direct(true, &leds);
        assert_eq!(packet[9], 0x80);
        assert_eq!(packet[6], 5 + 30);
        assert_eq!(packet[14], 9);
        assert_eq!(&packet[15 + 27..15 + 30], &[7, 8, 9]);
        assert!(model(0x0588).unwrap().wireless);
        assert!(!model(0x0587).unwrap().wireless);
    }

    #[test]
    fn every_catalog_row_maps() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 4);
        for row in rows {
            assert!(model(row.1 as u16).is_some(), "{:#06x}", row.1);
        }
    }
}
