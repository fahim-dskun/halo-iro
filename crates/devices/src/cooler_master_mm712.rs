//! Cooler Master MM712.
//!
//! Protocol facts follow OpenRGB's CMMM712Controller (GPL-2.0-or-later, detector
//! `DetectCoolerMasterMouse712`). Reports are 65 bytes. Direct mode is turned on with
//! `00 5A 81 02`, then each color is `00 5A 81 03` plus red, green, and blue for the
//! single logo LED. The mouse saves the color on its own, so an unchanged frame is
//! not written again.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCoolerMasterMouse712";

const PACKET: usize = 65;
const PID: u16 = 0x0169;

pub struct CoolerMasterMm712 {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    direct: bool,
    last: Option<Color>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cooler Master MM712: {err}"))
}

pub(crate) fn direct_enable() -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[1] = 0x5A;
    packet[2] = 0x81;
    packet[3] = 0x02;
    packet
}

pub(crate) fn direct_packet(color: Color) -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[1] = 0x5A;
    packet[2] = 0x81;
    packet[3] = 0x03;
    packet[4] = color.r;
    packet[5] = color.g;
    packet[6] = color.b;
    packet
}

fn write_packet(dev: &HidDevice, packet: &[u8; PACKET]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Cooler Master MM712: {err}")))?;
    Ok(())
}

impl CoolerMasterMm712 {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        if info.product_id() != PID {
            return Err(io(format!("unexpected pid {:#06x}", info.product_id())));
        }
        let dev = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: format!("cm-mm712-{PID:04x}"),
                vendor: "Cooler Master".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Logo".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            direct: false,
            last: None,
        })
    }
}

impl RgbDevice for CoolerMasterMm712 {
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
        let color = leds.first().copied().unwrap_or(Color::BLACK);
        if self.last == Some(color) {
            return Ok(());
        }
        let dev = self.dev.get_mut().map_err(io)?;
        if !self.direct {
            write_packet(dev, &direct_enable())?;
            self.direct = true;
        }
        write_packet(dev, &direct_packet(color))?;
        self.last = Some(color);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_row_maps_to_the_mm712() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, i32::from(PID));
    }

    #[test]
    fn direct_mode_then_logo_color() {
        assert_eq!(&direct_enable()[..4], &[0x00, 0x5A, 0x81, 0x02]);
        let packet = direct_packet(Color { r: 9, g: 8, b: 7 });
        assert_eq!(&packet[..7], &[0x00, 0x5A, 0x81, 0x03, 9, 8, 7]);
    }
}
