//! Cooler Master Radeon RX 6000 and RX 6900.
//!
//! Protocol facts follow OpenRGB's CMR6000Controller (GPL-2.0-or-later, detector
//! `DetectCoolerMasterGPU`). Direct mode is value `0`, speed `FF`, brightness `FF`.
//! The frame is an enable (`00 41 80`), the mode report (filled with `FF`, then the
//! header and the logo color), a colour-config report, and apply `00 51 28 00 00 E0`.
//! The RX 6900 also sends the logo as a second-colour report before the mode report.
//! Nothing is saved.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCoolerMasterGPU";

const PACKET: usize = 65;

pub struct CoolerMasterGpu {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    second_color: bool,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cooler Master GPU: {err}"))
}

pub(crate) fn direct_packets(color: Color, second_color: bool) -> Vec<[u8; PACKET]> {
    let mut packets = Vec::with_capacity(5);
    let mut enable = [0u8; PACKET];
    enable[1] = 0x41;
    enable[2] = 0x80;
    packets.push(enable);
    if second_color {
        let mut second = [0u8; PACKET];
        second[1] = 0x51;
        second[2] = 0x9C;
        second[3] = 0x01;
        second[5] = color.r;
        second[6] = color.g;
        second[7] = color.b;
        packets.push(second);
    }
    let mut mode = [0xFFu8; PACKET];
    mode[0] = 0x00;
    mode[1] = 0x51;
    mode[2] = 0x2C;
    mode[3] = 0x01;
    mode[4] = 0x00;
    mode[5] = 0x00;
    mode[6] = 0xFF;
    mode[7] = 0x00;
    mode[8] = 0xFF;
    mode[0x0A] = 0xFF;
    mode[0x0B] = color.r;
    mode[0x0C] = color.g;
    mode[0x0D] = color.b;
    mode[0x0E] = 0x00;
    mode[0x0F] = 0x00;
    mode[0x10] = 0x00;
    packets.push(mode);
    let mut config = [0u8; PACKET];
    config[1] = 0x51;
    config[2] = 0xA0;
    config[3] = 0x01;
    config[6] = 0x03;
    config[9] = 0x05;
    config[10] = 0x06;
    packets.push(config);
    let mut apply = [0u8; PACKET];
    apply[1] = 0x51;
    apply[2] = 0x28;
    apply[5] = 0xE0;
    packets.push(apply);
    packets
}

fn write_packet(dev: &HidDevice, packet: &[u8; PACKET]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Cooler Master GPU: {err}")))?;
    let mut reply = [0u8; PACKET];
    dev.read_timeout(&mut reply, 250).ok();
    Ok(())
}

impl CoolerMasterGpu {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let second_color = match pid {
            0x014D => false,
            0x015B => true,
            other => return Err(io(format!("no GPU spec for {other:#06x}"))),
        };
        let dev = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("cm-gpu-{pid:04x}"),
                vendor: "Cooler Master".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Logo".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            second_color,
        })
    }
}

impl RgbDevice for CoolerMasterGpu {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Gpu)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let color = leds.first().copied().unwrap_or(Color::BLACK);
        let dev = self.dev.get_mut().map_err(io)?;
        for packet in direct_packets(color, self.second_color) {
            write_packet(dev, &packet)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_row_maps_to_a_gpu() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 2);
        let pids: Vec<_> = rows.iter().map(|row| row.1).collect();
        assert!(pids.contains(&0x014D));
        assert!(pids.contains(&0x015B));
    }

    #[test]
    fn direct_frame_and_the_6900_second_color() {
        let color = Color { r: 1, g: 2, b: 3 };
        let rx6000 = direct_packets(color, false);
        assert_eq!(rx6000.len(), 4);
        assert_eq!(&rx6000[0][..3], &[0x00, 0x41, 0x80]);
        assert_eq!(&rx6000[1][0x0B..0x11], &[1, 2, 3, 0, 0, 0]);
        assert_eq!(rx6000[1][5], 0x00);
        assert_eq!(rx6000[1][6], 0xFF);
        assert_eq!(rx6000[1][7], 0x00);
        assert_eq!(rx6000[1][9], 0xFF);
        assert_eq!(&rx6000[2][0x0B..0x1A], &[0u8; 15]);
        assert_eq!(&rx6000[3][..6], &[0x00, 0x51, 0x28, 0x00, 0x00, 0xE0]);
        let rx6900 = direct_packets(color, true);
        assert_eq!(&rx6900[1][..8], &[0x00, 0x51, 0x9C, 0x01, 0x00, 1, 2, 3]);
    }
}
