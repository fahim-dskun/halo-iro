//! MSI Vigor GK30 keyboard.
//!
//! Reports follow OpenRGB `MSIVigorGK30Controller` (GPL-2.0-or-later).
//! The packet is an 8-byte feature report. Byte `00` is `07`, byte
//! `01` is `FF`, and custom mode `70` is byte `02`. Each of the six
//! zones is a palette index packed high nibble then low nibble from
//! byte `03`. The index is `00` red, `01` yellow, `02` green, `03`
//! cyan, `04` blue, `05` magenta, and `06` white. A channel is scaled
//! by its largest component before that lookup. Brightness `03` is
//! byte `06`. If every zone is black, the port sends off mode `00`.
//! The keyboard saves the color, so an unchanged frame is not written
//! again.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectMSIVigorGK30Controllers";

const LEDS: usize = 6;
const POSITIONS: [Point2D; LEDS] = [
    Point2D { x: 0.0, y: 0.5 },
    Point2D { x: 0.2, y: 0.5 },
    Point2D { x: 0.4, y: 0.5 },
    Point2D { x: 0.6, y: 0.5 },
    Point2D { x: 0.8, y: 0.5 },
    Point2D { x: 1.0, y: 0.5 },
];

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("MSI Vigor GK30: {err}"))
}

fn colour_index(color: Color) -> u8 {
    let largest = color.r.max(color.g).max(color.b).max(1);
    let bit = |value: u8| usize::from(value / largest);
    const INDEX: [[[u8; 2]; 2]; 2] = [[[0x00, 0x04], [0x02, 0x03]], [[0x00, 0x05], [0x01, 0x06]]];
    INDEX[bit(color.r)][bit(color.g)][bit(color.b)]
}

fn custom_packet(colors: &[Color]) -> [u8; 8] {
    let mut packet = [0u8; 8];
    packet[0] = 0x07;
    packet[1] = 0xFF;
    if colors.iter().all(|color| *color == Color::BLACK) {
        return packet;
    }
    packet[2] = 0x70;
    for (offset, color) in colors.iter().take(LEDS).enumerate() {
        let mut index = colour_index(*color);
        if offset % 2 == 0 {
            index <<= 4;
        }
        packet[3 + offset / 2] += index;
    }
    packet[6] = 0x03;
    packet
}

pub struct MsiVigorGk30 {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
    last: Option<[Color; LEDS]>,
}

impl MsiVigorGk30 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 1 {
            return Err(io("unexpected interface"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "msi-vigor-gk30".into(),
                vendor: "MSI".into(),
                model: "MSI Vigor GK30".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::StaticOnly,
                    hardware_label: "Keyboard".into(),
                    default_led_count: LEDS,
                    max_led_count: LEDS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
            last: None,
        })
    }
}

impl RgbDevice for MsiVigorGk30 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &POSITIONS
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != LEDS {
            return Err(io("unexpected LED count"));
        }
        let mut frame = [Color::BLACK; LEDS];
        frame.copy_from_slice(colors);
        if self.last == Some(frame) {
            return Ok(());
        }
        let device = self.device.lock().map_err(io)?;
        device
            .send_feature_report(&custom_packet(&frame))
            .map_err(io)?;
        thread::sleep(Duration::from_millis(10));
        self.last = Some(frame);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_packet_matches_openrgb() {
        assert_eq!(colour_index(Color::new(255, 0, 0)), 0x00);
        assert_eq!(colour_index(Color::new(255, 255, 0)), 0x01);
        assert_eq!(colour_index(Color::new(0, 255, 0)), 0x02);
        assert_eq!(colour_index(Color::new(0, 255, 255)), 0x03);
        assert_eq!(colour_index(Color::new(0, 0, 255)), 0x04);
        assert_eq!(colour_index(Color::new(255, 0, 255)), 0x05);
        assert_eq!(colour_index(Color::new(255, 255, 255)), 0x06);
        assert_eq!(colour_index(Color::BLACK), 0x00);
        let packet = custom_packet(&[
            Color::new(255, 0, 0),
            Color::new(255, 255, 0),
            Color::new(0, 255, 0),
            Color::new(0, 255, 255),
            Color::new(0, 0, 255),
            Color::new(255, 255, 255),
        ]);
        assert_eq!(packet, [0x07, 0xFF, 0x70, 0x01, 0x23, 0x46, 0x03, 0x00]);
        assert_eq!(
            custom_packet(&[Color::BLACK; LEDS]),
            [0x07, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]
        );
    }

    #[test]
    fn the_catalog_row_is_the_vigor_gk30() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].2, found[0].4, found[0].5, found[0].7),
            (
                0x0DB0,
                0x0B30,
                0x0001,
                0xFF01,
                0x0001,
                "MSI Vigor GK30 controller"
            )
        );
    }
}
