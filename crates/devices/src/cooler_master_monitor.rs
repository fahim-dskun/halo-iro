//! Cooler Master GM27-FQS and GM34-CWQ.
//!
//! Protocol facts follow OpenRGB's CMMonitorController (GPL-2.0-or-later, detector
//! `DetectCoolerMasterMonitor`). Each report is 65 bytes. Software mode is
//! `80 07 02 02` with byte 6 set. Direct color is seven reports. Report 0 carries
//! `07 02 02 01 80` and 58 color bytes. Reports 1..5 carry 63 color bytes. Report 6
//! uses command `86`. The color buffer is 436 bytes, which is 47 LEDs of RGB and the
//! rest zeros. The monitor saves colors on its own, so an unchanged frame is not
//! written again.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCoolerMasterMonitor";

const PACKET: usize = 65;
const LEDS: usize = 47;
const COLOR_LEN: usize = 436;
const PIDS: &[u16] = &[0x01BB, 0x01BF];

pub struct CoolerMasterMonitor {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    software: bool,
    last: Option<Vec<Color>>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cooler Master monitor: {err}"))
}

pub(crate) fn software_mode() -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[1] = 0x80;
    packet[2] = 0x07;
    packet[3] = 0x02;
    packet[4] = 0x02;
    packet[6] = 1;
    packet
}

pub(crate) fn direct_packets(colors: &[Color]) -> [[u8; PACKET]; 7] {
    let mut data = [0u8; COLOR_LEN];
    for (index, color) in colors.iter().take(LEDS).enumerate() {
        let at = index * 3;
        data[at] = color.r;
        data[at + 1] = color.g;
        data[at + 2] = color.b;
    }
    let mut packets = [[0u8; PACKET]; 7];
    let mut offset = 0;
    for (index, packet) in packets.iter_mut().enumerate() {
        packet[1] = if index < 6 { index as u8 } else { 0x86 };
        if index == 0 {
            packet[2] = 0x07;
            packet[3] = 0x02;
            packet[4] = 0x02;
            packet[5] = 0x01;
            packet[6] = 0x80;
            packet[7..].copy_from_slice(&data[offset..offset + PACKET - 7]);
            offset += PACKET - 7;
        } else {
            packet[2..].copy_from_slice(&data[offset..offset + PACKET - 2]);
            offset += PACKET - 2;
        }
    }
    packets
}

fn write_packet(dev: &HidDevice, packet: &[u8; PACKET]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Cooler Master monitor: {err}")))?;
    Ok(())
}

impl CoolerMasterMonitor {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        if !PIDS.contains(&pid) {
            return Err(io(format!("no monitor spec for {pid:#06x}")));
        }
        let dev = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("cm-monitor-{pid:04x}"),
                vendor: "Cooler Master".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Monitor".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            software: false,
            last: None,
        })
    }
}

impl RgbDevice for CoolerMasterMonitor {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let mut next = vec![Color::BLACK; LEDS];
        for (cell, color) in next.iter_mut().zip(leds) {
            *cell = *color;
        }
        if self.last.as_ref() == Some(&next) {
            return Ok(());
        }
        let dev = self.dev.get_mut().map_err(io)?;
        if !self.software {
            write_packet(dev, &software_mode())?;
            self.software = true;
        }
        for packet in direct_packets(&next) {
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
    fn every_catalog_row_maps_to_a_monitor() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 2);
        for row in rows {
            assert!(PIDS.contains(&(row.1 as u16)), "{:#06x}", row.1);
        }
    }

    #[test]
    fn direct_stream_starts_with_the_first_led() {
        assert_eq!(
            &software_mode()[..7],
            &[0x00, 0x80, 0x07, 0x02, 0x02, 0x00, 0x01]
        );
        let mut colors = vec![Color::BLACK; LEDS];
        colors[0] = Color { r: 9, g: 8, b: 7 };
        let packets = direct_packets(&colors);
        assert_eq!(
            &packets[0][1..10],
            &[0x00, 0x07, 0x02, 0x02, 0x01, 0x80, 9, 8, 7]
        );
        assert_eq!(packets[5][1], 5);
        assert_eq!(packets[6][1], 0x86);
        let used = (PACKET - 7) + 6 * (PACKET - 2);
        assert_eq!(used, COLOR_LEN);
    }
}
