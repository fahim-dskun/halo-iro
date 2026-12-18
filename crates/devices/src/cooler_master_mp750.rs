//! Cooler Master MP750 mouse pads.
//!
//! Protocol facts follow OpenRGB's CMMP750Controller (GPL-2.0-or-later, detector
//! `DetectCoolerMasterMousemats`). There is no direct mode. Static color is a 65-byte
//! report whose mode row is `01 04`, then red, green, and blue, with speed `FF` at
//! byte 6 (the slowest table entry, which is what an unset speed index selects). The
//! pad saves the color on its own, so an unchanged frame is not written again.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCoolerMasterMousemats";

const PACKET: usize = 65;
const PIDS: &[u16] = &[0x0105, 0x0107, 0x0109];

pub struct CoolerMasterMp750 {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    last: Option<Color>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cooler Master MP750: {err}"))
}

pub(crate) fn static_packet(color: Color) -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[1] = 0x01;
    packet[2] = 0x04;
    packet[3] = color.r;
    packet[4] = color.g;
    packet[5] = color.b;
    packet[6] = 0xFF;
    packet
}

fn write_packet(dev: &HidDevice, packet: &[u8; PACKET]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Cooler Master MP750: {err}")))?;
    Ok(())
}

impl CoolerMasterMp750 {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        if !PIDS.contains(&pid) {
            return Err(io(format!("no MP750 spec for {pid:#06x}")));
        }
        let dev = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("cm-mp750-{pid:04x}"),
                vendor: "Cooler Master".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Mouse Pad".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            last: None,
        })
    }
}

impl RgbDevice for CoolerMasterMp750 {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::DeskMat)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let color = leds.first().copied().unwrap_or(Color::BLACK);
        if self.last == Some(color) {
            return Ok(());
        }
        let dev = self.dev.get_mut().map_err(io)?;
        write_packet(dev, &static_packet(color))?;
        self.last = Some(color);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_row_maps_to_an_mp750() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 3);
        for row in rows {
            assert!(PIDS.contains(&(row.1 as u16)), "{:#06x}", row.1);
        }
    }

    #[test]
    fn static_color_overwrites_the_mode_row() {
        let packet = static_packet(Color { r: 1, g: 2, b: 3 });
        assert_eq!(&packet[..7], &[0x00, 0x01, 0x04, 1, 2, 3, 0xFF]);
    }
}
