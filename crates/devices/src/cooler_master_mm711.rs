//! Cooler Master MM711.
//!
//! Protocol facts follow OpenRGB's CMMM711Controller (GPL-2.0-or-later, detector
//! `DetectCoolerMasterMouse711`). The direct report is 65 bytes: `00 51 A8 00 00`,
//! then the scroll-wheel color at bytes 5..8 and the logo at bytes 8..11. The apply
//! packet is not sent for direct color. The mouse saves the color on its own, so an
//! unchanged frame is not written again.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCoolerMasterMouse711";

const PACKET: usize = 65;
const PID: u16 = 0x0101;

pub struct CoolerMasterMm711 {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    last: Option<Vec<Color>>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cooler Master MM711: {err}"))
}

pub(crate) fn direct_packet(wheel: Color, logo: Color) -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[1] = 0x51;
    packet[2] = 0xA8;
    packet[5] = wheel.r;
    packet[6] = wheel.g;
    packet[7] = wheel.b;
    packet[8] = logo.r;
    packet[9] = logo.g;
    packet[10] = logo.b;
    packet
}

fn write_packet(dev: &HidDevice, packet: &[u8; PACKET]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Cooler Master MM711: {err}")))?;
    let mut reply = [0u8; PACKET];
    dev.read_timeout(&mut reply, 250).ok();
    Ok(())
}

impl CoolerMasterMm711 {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        if info.product_id() != PID {
            return Err(io(format!("unexpected pid {:#06x}", info.product_id())));
        }
        let dev = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("cm-mm711-{PID:04x}"),
                vendor: "Cooler Master".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Mouse".into(),
                    default_led_count: 2,
                    max_led_count: 2,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            last: None,
        })
    }
}

impl RgbDevice for CoolerMasterMm711 {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let mut next = vec![Color::BLACK; 2];
        for (cell, color) in next.iter_mut().zip(leds) {
            *cell = *color;
        }
        if self.last.as_ref() == Some(&next) {
            return Ok(());
        }
        let dev = self.dev.get_mut().map_err(io)?;
        write_packet(dev, &direct_packet(next[0], next[1]))?;
        self.last = Some(next);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_row_maps_to_the_mm711() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, i32::from(PID));
    }

    #[test]
    fn wheel_then_logo() {
        let packet = direct_packet(Color { r: 1, g: 2, b: 3 }, Color { r: 4, g: 5, b: 6 });
        assert_eq!(&packet[..5], &[0x00, 0x51, 0xA8, 0x00, 0x00]);
        assert_eq!(&packet[5..11], &[1, 2, 3, 4, 5, 6]);
    }
}
