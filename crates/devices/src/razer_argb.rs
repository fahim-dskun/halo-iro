//! Razer Chroma Addressable RGB Controller.
//!
//! Protocol facts follow OpenRGB's RazerController addressable path (GPL-2.0-or-later,
//! detector `DetectRazerARGBControllers`). Interface 0 carries the 91-byte Chroma feature
//! report that sets the six channel lengths (class `0x0F`, command `0x08`, transaction
//! `0x3F`, checksum over bytes 3 through 88). Interface 1 carries one 321-byte feature
//! report per channel: report id `0x04` for the first five and `0x84` for the sixth,
//! both channel bytes set to the row, last index `79`, then 80 RGB triples. A shorter
//! channel is padded with black. The controller saves the frame, so an unchanged frame
//! is not written again.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectRazerARGBControllers";

const CHANNELS: usize = 6;
const MAX_LEDS: usize = 80;
const FRAME: usize = 321;

pub struct RazerArgb {
    descriptor: DeviceDescriptor,
    command: Mutex<HidDevice>,
    color: Mutex<HidDevice>,
    lengths: [u8; CHANNELS],
    frames: [[Color; MAX_LEDS]; CHANNELS],
    sent: bool,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Razer addressable: {err}"))
}

pub(crate) fn size_report(sizes: [u8; CHANNELS]) -> [u8; 91] {
    let mut packet = [0u8; 91];
    packet[2] = 0x3F;
    packet[6] = 0x0D;
    packet[7] = 0x0F;
    packet[8] = 0x08;
    packet[9] = 0x06;
    for (index, size) in sizes.iter().enumerate() {
        packet[10 + index * 2] = if *size == 0 { index as u8 + 1 } else { 0x19 };
        packet[11 + index * 2] = *size;
    }
    packet[89] = packet[3..89].iter().fold(0, |crc, byte| crc ^ byte);
    packet
}

pub(crate) fn color_frame(row: u8, colors: &[Color; MAX_LEDS]) -> [u8; FRAME] {
    let mut packet = [0u8; FRAME];
    packet[1] = if row < 5 { 0x04 } else { 0x84 };
    packet[2] = row;
    packet[3] = row;
    packet[5] = (MAX_LEDS - 1) as u8;
    for (index, color) in colors.iter().enumerate() {
        let offset = 6 + index * 3;
        packet[offset] = color.r;
        packet[offset + 1] = color.g;
        packet[offset + 2] = color.b;
    }
    packet
}

impl RazerArgb {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        if info.product_id() != 0x0F1F {
            return Err(io(format!("unexpected pid {:#06x}", info.product_id())));
        }
        let command = info.open_device(api).map_err(io)?;
        let color_info = api.device_list().find(|device| {
            device.vendor_id() == info.vendor_id()
                && device.product_id() == info.product_id()
                && device.interface_number() == 1
        });
        let Some(color_info) = color_info else {
            return Err(io("missing the color interface"));
        };
        let color = color_info.open_device(api).map_err(io)?;
        let channels = (0..CHANNELS)
            .map(|index| ChannelInfo {
                index,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                hardware_label: format!("Channel {}", index + 1),
                default_led_count: 0,
                max_led_count: MAX_LEDS,
                resizable: true,
                requires_user_mapping: false,
            })
            .collect();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::StaticOnly,
                id: "razer-argb-0f1f".into(),
                vendor: "Razer".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            command: Mutex::new(command),
            color: Mutex::new(color),
            lengths: [0; CHANNELS],
            frames: [[Color::BLACK; MAX_LEDS]; CHANNELS],
            sent: false,
        })
    }

    fn push(&mut self) -> Result<(), DeviceError> {
        let command = self
            .command
            .lock()
            .map_err(|_| io("device lock poisoned"))?;
        command
            .send_feature_report(&size_report(self.lengths))
            .map_err(|err| DeviceError::TransientIo(format!("Razer addressable: {err}")))?;
        drop(command);
        let color = self.color.lock().map_err(|_| io("device lock poisoned"))?;
        for (row, frame) in self.frames.iter().enumerate() {
            color
                .send_feature_report(&color_frame(row as u8, frame))
                .map_err(|err| DeviceError::TransientIo(format!("Razer addressable: {err}")))?;
            thread::sleep(Duration::from_millis(1));
        }
        self.sent = true;
        Ok(())
    }
}

impl RgbDevice for RazerArgb {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
    }

    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        Some(self.lengths[info.index] as usize)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index >= CHANNELS || colors.len() > MAX_LEDS {
            return Err(DeviceError::InvalidChannel(index));
        }
        let mut frame = [Color::BLACK; MAX_LEDS];
        frame[..colors.len()].copy_from_slice(colors);
        let length = colors.len() as u8;
        if self.sent && self.lengths[index] == length && self.frames[index] == frame {
            return Ok(());
        }
        self.lengths[index] = length;
        self.frames[index] = frame;
        self.push()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_report_marks_empty_channels_and_checksums() {
        let packet = size_report([0, 12, 0, 0, 0, 80]);
        assert_eq!(packet[2], 0x3F);
        assert_eq!(&packet[6..10], &[0x0D, 0x0F, 0x08, 0x06]);
        assert_eq!(&packet[10..14], &[0x01, 0x00, 0x19, 12]);
        assert_eq!(&packet[20..22], &[0x19, 80]);
        assert_eq!(
            packet[89],
            packet[3..89].iter().fold(0, |crc, byte| crc ^ byte)
        );
    }

    #[test]
    fn channel_six_uses_report_84_and_pads_to_eighty() {
        let mut colors = [Color::BLACK; MAX_LEDS];
        colors[0] = Color { r: 4, g: 5, b: 6 };
        let first = color_frame(0, &colors);
        assert_eq!(first.len(), 321);
        assert_eq!(&first[..6], &[0x00, 0x04, 0x00, 0x00, 0x00, 79]);
        assert_eq!(&first[6..9], &[4, 5, 6]);
        let sixth = color_frame(5, &colors);
        assert_eq!(sixth[1], 0x84);
        assert_eq!(sixth[2], 5);
        assert_eq!(sixth[3], 5);
    }

    #[test]
    fn the_catalog_row_is_the_addressable_controller() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, 0x0F1F);
    }
}
