//! Cooler Master Small ARGB controller.
//!
//! Protocol facts follow OpenRGB's CMSmallARGBController (GPL-2.0-or-later, detector
//! `DetectCoolerMasterSmallARGB`). Reports are 65 bytes. The LED count is sent as
//! `80 0D 02`, zone `1`, then `0F - count` when that stays positive and `1` otherwise,
//! with the count at byte 6. Direct color starts `00 10 02`, zone `FF`, the count at
//! byte 5, then RGB bytes. A full report bumps the packet counter. The last report
//! adds `80` to that counter. The controller saves the color on its own, so an
//! unchanged frame is not written again. The strip is resized to the length that is
//! written, from 1 to 48.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCoolerMasterSmallARGB";

const PACKET: usize = 65;
const MAX_LEDS: usize = 48;
const PID: u16 = 0x1000;

pub struct CoolerMasterSmallArgb {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    counted: Option<usize>,
    last: Option<Vec<Color>>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cooler Master Small ARGB: {err}"))
}

pub(crate) fn led_count_packet(count: u8) -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[1] = 0x80;
    packet[2] = 0x0D;
    packet[3] = 0x02;
    packet[4] = 1;
    let count = i32::from(count);
    packet[5] = if 0x0F - count > 0 {
        (0x0F - count) as u8
    } else {
        0x01
    };
    packet[6] = count as u8;
    packet
}

pub(crate) fn direct_packets(colors: &[Color]) -> Vec<[u8; PACKET]> {
    let bytes: Vec<u8> = colors
        .iter()
        .flat_map(|color| [color.r, color.g, color.b])
        .collect();
    let mut packets = Vec::new();
    let mut packet = [0u8; PACKET];
    packet[2] = 0x10;
    packet[3] = 0x02;
    packet[4] = 0xFF;
    packet[5] = colors.len() as u8;
    let mut index = 6;
    let mut cursor = 0;
    let mut packet_count = 0u8;
    while cursor < bytes.len() {
        packet[1] = packet_count;
        while index < PACKET && cursor < bytes.len() {
            packet[index] = bytes[cursor];
            index += 1;
            cursor += 1;
        }
        if cursor == bytes.len() {
            packet[1] = packet[1].wrapping_add(0x80);
        }
        packets.push(packet);
        packet = [0u8; PACKET];
        index = 2;
        packet_count = packet_count.wrapping_add(1);
    }
    packets
}

fn write_packet(dev: &HidDevice, packet: &[u8; PACKET]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Cooler Master Small ARGB: {err}")))?;
    Ok(())
}

impl CoolerMasterSmallArgb {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        if info.product_id() != PID {
            return Err(io(format!("unexpected pid {:#06x}", info.product_id())));
        }
        let dev = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("cm-small-argb-{PID:04x}"),
                vendor: "Cooler Master".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "ARGB".into(),
                    default_led_count: 4,
                    max_led_count: MAX_LEDS,
                    resizable: true,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            counted: None,
            last: None,
        })
    }
}

impl RgbDevice for CoolerMasterSmallArgb {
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
        if leds.is_empty() || leds.len() > MAX_LEDS {
            return Err(DeviceError::Io(format!(
                "Cooler Master Small ARGB accepts 1 to {MAX_LEDS} LEDs"
            )));
        }
        if self.last.as_deref() == Some(leds) {
            return Ok(());
        }
        let dev = self.dev.get_mut().map_err(io)?;
        if self.counted != Some(leds.len()) {
            write_packet(dev, &led_count_packet(leds.len() as u8))?;
            self.counted = Some(leds.len());
        }
        for packet in direct_packets(leds) {
            write_packet(dev, &packet)?;
        }
        self.last = Some(leds.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_row_maps_to_the_controller() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, i32::from(PID));
    }

    #[test]
    fn count_and_a_split_direct_stream() {
        assert_eq!(
            &led_count_packet(4)[..7],
            &[0x00, 0x80, 0x0D, 0x02, 0x01, 11, 4]
        );
        assert_eq!(led_count_packet(20)[5], 0x01);
        let colors = vec![Color { r: 1, g: 2, b: 3 }; 21];
        let packets = direct_packets(&colors);
        assert_eq!(packets.len(), 2);
        assert_eq!(&packets[0][1..7], &[0x00, 0x10, 0x02, 0xFF, 21, 1]);
        assert_eq!(packets[1][1], 0x81);
        assert_eq!(&packets[1][2..6], &[3, 1, 2, 3]);
    }
}
