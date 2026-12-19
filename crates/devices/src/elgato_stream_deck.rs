//! Elgato Stream Deck MK.2.
//!
//! Reports follow OpenRGB `ElgatoStreamDeckController` (GPL-2.0-or-later).
//! Each of the 15 buttons is a 72 by 72 solid JPEG at quality 95, sent in
//! one 1024-byte write. The write starts `02 07`, then the button index,
//! `01`, and the JPEG length as a little-endian 16-bit value. OpenRGB
//! copies at most 1016 JPEG bytes and does not send a second packet.
//! The JPEG bytes differ from OpenRGB's encoder, but the button image is
//! the same solid color. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use jpeg_encoder::{ColorType, Encoder};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectElgatoStreamDeckControllers";

const BUTTONS: usize = 15;
const PACKET: usize = 1024;
const HEADER: usize = 8;
const SIDE: u16 = 72;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Elgato Stream Deck MK.2: {err}"))
}

fn button_jpeg(color: Color) -> Result<Vec<u8>, DeviceError> {
    let mut pixels = vec![0u8; usize::from(SIDE) * usize::from(SIDE) * 3];
    for pixel in pixels.as_chunks_mut::<3>().0 {
        pixel[0] = color.r;
        pixel[1] = color.g;
        pixel[2] = color.b;
    }
    let mut jpeg = Vec::new();
    Encoder::new(&mut jpeg, 95)
        .encode(&pixels, SIDE, SIDE, ColorType::Rgb)
        .map_err(io)?;
    Ok(jpeg)
}

fn button_packet(index: u8, jpeg: &[u8]) -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[0] = 0x02;
    packet[1] = 0x07;
    packet[2] = index;
    packet[3] = 0x01;
    packet[4] = jpeg.len() as u8;
    packet[5] = (jpeg.len() >> 8) as u8;
    let count = jpeg.len().min(PACKET - HEADER);
    packet[HEADER..HEADER + count].copy_from_slice(&jpeg[..count]);
    packet
}

pub struct ElgatoStreamDeck {
    descriptor: DeviceDescriptor,
    device: Mutex<HidDevice>,
}

impl ElgatoStreamDeck {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Self, DeviceError> {
        if info.interface_number() != 0 {
            return Err(io("lighting is on interface 0"));
        }
        let device = info.open_device(api).map_err(io)?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "elgato-stream-deck-mk2".into(),
                vendor: "Elgato".into(),
                model: "Elgato Stream Deck MK.2".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Button Matrix".into(),
                    default_led_count: BUTTONS,
                    max_led_count: BUTTONS,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            device: Mutex::new(device),
        })
    }
}

impl RgbDevice for ElgatoStreamDeck {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Other)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != BUTTONS {
            return Err(io("unexpected LED count"));
        }
        let device = self.device.lock().map_err(io)?;
        for (button, color) in colors.iter().enumerate() {
            let jpeg = button_jpeg(*color)?;
            device
                .write(&button_packet(button as u8, &jpeg))
                .map_err(io)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_packet_matches_openrgb_header() {
        let jpeg = button_jpeg(Color::new(1, 2, 3)).expect("jpeg");
        assert!(jpeg.starts_with(&[0xFF, 0xD8]));
        assert!(jpeg.ends_with(&[0xFF, 0xD9]));
        assert!(jpeg.len() <= PACKET - HEADER);
        let packet = button_packet(4, &jpeg);
        assert_eq!(&packet[..4], &[0x02, 0x07, 0x04, 0x01]);
        assert_eq!(packet[4], jpeg.len() as u8);
        assert_eq!(packet[5], (jpeg.len() >> 8) as u8);
        assert_eq!(&packet[HEADER..HEADER + jpeg.len()], jpeg.as_slice());
        assert!(packet[HEADER + jpeg.len()..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_catalog_row_is_the_stream_deck() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 1);
        assert_eq!(
            (found[0].0, found[0].1, found[0].7),
            (0x0FD9, 0x0080, "Elgato Stream Deck MK.2")
        );
    }
}
