//! Cooler Master GD160 ARGB gaming desk.
//!
//! Protocol facts follow OpenRGB's CMGD160Controller (GPL-2.0-or-later, detector
//! `DetectCoolerMasterGD160`). Each side is 96 LEDs packed into a 436-byte buffer.
//! Opening the desk sends the three reset reports, which leave hardware mode on.
//! Direct color turns software mode on for both sides (`80 07 02`, side in byte 4,
//! byte 6 set) and then sends seven reports per side. The first report of a side is
//! command `07`, side, mode `01`, brightness `FF`. The desk saves colors on its own,
//! so an unchanged frame is not written again.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCoolerMasterGD160";

const PACKET: usize = 65;
const LEDS: usize = 96;
const SIDE_LEN: usize = 436;
const PID: u16 = 0x01A9;

pub struct CoolerMasterGd160 {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    software: bool,
    sides: [Vec<Color>; 2],
    last: Option<[Vec<Color>; 2]>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cooler Master GD160: {err}"))
}

pub(crate) fn reset_packets() -> [[u8; PACKET]; 3] {
    let mut first = [0u8; PACKET];
    first[1] = 0x80;
    first[2] = 0x11;
    let mut second = [0u8; PACKET];
    second[1] = 0x80;
    second[2] = 0x0B;
    second[3] = 0x01;
    second[4] = 0x02;
    let mut third = [0u8; PACKET];
    third[1] = 0x80;
    third[2] = 0x18;
    third[3] = 0x01;
    third[4] = 0x02;
    [first, second, third]
}

pub(crate) fn software_mode() -> [[u8; PACKET]; 2] {
    let mut packets = [[0u8; PACKET]; 2];
    for (index, packet) in packets.iter_mut().enumerate() {
        packet[1] = 0x80;
        packet[2] = 0x07;
        packet[3] = 0x02;
        packet[4] = (index + 1) as u8;
        packet[6] = 1;
    }
    packets
}

pub(crate) fn direct_packets(front: &[Color], back: &[Color]) -> [[u8; PACKET]; 14] {
    let mut packets = [[0u8; PACKET]; 14];
    for (side, colors) in [front, back].into_iter().enumerate() {
        let mut data = [0u8; SIDE_LEN];
        for (index, color) in colors.iter().take(LEDS).enumerate() {
            let at = index * 3;
            data[at] = color.r;
            data[at + 1] = color.g;
            data[at + 2] = color.b;
        }
        let mut offset = 0;
        for packet_index in 0..7 {
            let packet = &mut packets[side * 7 + packet_index];
            packet[1] = if packet_index < 6 {
                packet_index as u8
            } else {
                0x86
            };
            if packet_index == 0 {
                packet[2] = 0x07;
                packet[3] = 0x02;
                packet[4] = (side + 1) as u8;
                packet[5] = 0x01;
                packet[6] = 0xFF;
                packet[7..].copy_from_slice(&data[offset..offset + PACKET - 7]);
                offset += PACKET - 7;
            } else {
                packet[2..].copy_from_slice(&data[offset..offset + PACKET - 2]);
                offset += PACKET - 2;
            }
        }
    }
    packets
}

fn write_packet(dev: &HidDevice, packet: &[u8; PACKET]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Cooler Master GD160: {err}")))?;
    Ok(())
}

fn channel(index: usize, label: &str) -> ChannelInfo {
    ChannelInfo {
        index,
        default_sync_mode: DeviceSyncMode::StaticOnly,
        hardware_label: label.into(),
        default_led_count: LEDS,
        max_led_count: LEDS,
        resizable: false,
        requires_user_mapping: false,
    }
}

impl CoolerMasterGd160 {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        if info.product_id() != PID {
            return Err(io(format!("unexpected pid {:#06x}", info.product_id())));
        }
        let dev = info.open_device(api).map_err(io)?;
        for packet in reset_packets() {
            write_packet(&dev, &packet)?;
        }
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("cm-gd160-{PID:04x}"),
                vendor: "Cooler Master".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![channel(0, "Front Desk"), channel(1, "Back Desk")],
            },
            dev: Mutex::new(dev),
            software: false,
            sides: [vec![Color::BLACK; LEDS], vec![Color::BLACK; LEDS]],
            last: None,
        })
    }
}

impl RgbDevice for CoolerMasterGd160 {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index > 1 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let mut next = self.sides.clone();
        for (cell, color) in next[channel_index].iter_mut().zip(leds) {
            *cell = *color;
        }
        if self.last.as_ref() == Some(&next) {
            return Ok(());
        }
        let dev = self.dev.get_mut().map_err(io)?;
        if !self.software {
            for packet in software_mode() {
                write_packet(dev, &packet)?;
            }
            self.software = true;
        }
        for packet in direct_packets(&next[0], &next[1]) {
            write_packet(dev, &packet)?;
        }
        self.sides = next.clone();
        self.last = Some(next);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_row_maps_to_the_desk() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, i32::from(PID));
    }

    #[test]
    fn each_side_starts_its_own_stream() {
        let reset = reset_packets();
        assert_eq!(&reset[0][1..3], &[0x80, 0x11]);
        assert_eq!(&reset[1][1..5], &[0x80, 0x0B, 0x01, 0x02]);
        assert_eq!(&reset[2][1..5], &[0x80, 0x18, 0x01, 0x02]);
        let software = software_mode();
        assert_eq!(software[0][4], 1);
        assert_eq!(software[1][4], 2);
        let mut front = vec![Color::BLACK; LEDS];
        front[0] = Color { r: 9, g: 8, b: 7 };
        let packets = direct_packets(&front, &[Color::BLACK; LEDS]);
        assert_eq!(
            &packets[0][1..10],
            &[0x00, 0x07, 0x02, 0x01, 0x01, 0xFF, 9, 8, 7]
        );
        assert_eq!(packets[7][4], 2);
        assert_eq!(&packets[7][7..10], &[0, 0, 0]);
    }
}
