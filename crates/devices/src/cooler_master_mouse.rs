//! Cooler Master MM530, MM720, and MM730.
//!
//! Protocol facts follow OpenRGB's CMMMController (GPL-2.0-or-later, detector
//! `DetectCoolerMasterMouse`). Output reports are 65 bytes and start with a report-id
//! byte of `0`. Opening the mouse sends `00 41 80`. Direct color is `00 51 A8 00 00`.
//! The MM530 stores the buttons at bytes 5..8, the logo at 8..11, and the wheel at
//! 11..14. The MM720 and MM730 swap the wheel onto bytes 5..8 and the buttons onto
//! 11..14, and they have no button LED, so those bytes stay black. The logo stays at
//! 8..11. Saving is a separate user action, so this path does not send it.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectCoolerMasterMouse";

const PACKET: usize = 65;

struct Model {
    pid: u16,
    /// Wheel, then buttons (MM530 only), then logo.
    leds: usize,
    /// True when the wheel occupies bytes 5..8 (MM720 / MM730).
    wheel_first: bool,
}

const MODELS: &[Model] = &[
    Model {
        pid: 0x0065,
        leds: 3,
        wheel_first: false,
    },
    Model {
        pid: 0x0141,
        leds: 2,
        wheel_first: true,
    },
    Model {
        pid: 0x0165,
        leds: 2,
        wheel_first: true,
    },
];

pub struct CoolerMasterMouse {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    wheel_first: bool,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Cooler Master mouse: {err}"))
}

fn model(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|model| model.pid == pid)
}

pub(crate) fn init_packet() -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[1] = 0x41;
    packet[2] = 0x80;
    packet
}

/// `leds` is wheel, optional buttons, then logo.
pub(crate) fn direct_packet(wheel_first: bool, leds: &[Color]) -> [u8; PACKET] {
    let mut packet = [0u8; PACKET];
    packet[1] = 0x51;
    packet[2] = 0xA8;
    let wheel = leds.first().copied().unwrap_or(Color::BLACK);
    let (buttons, logo) = if wheel_first {
        (Color::BLACK, leds.get(1).copied().unwrap_or(Color::BLACK))
    } else {
        (
            leds.get(1).copied().unwrap_or(Color::BLACK),
            leds.get(2).copied().unwrap_or(Color::BLACK),
        )
    };
    let (wheel_at, buttons_at) = if wheel_first { (5, 11) } else { (11, 5) };
    put(&mut packet, wheel_at, wheel);
    put(&mut packet, buttons_at, buttons);
    put(&mut packet, 8, logo);
    packet
}

fn put(packet: &mut [u8; PACKET], at: usize, color: Color) {
    packet[at] = color.r;
    packet[at + 1] = color.g;
    packet[at + 2] = color.b;
}

fn write_packet(dev: &HidDevice, packet: &[u8; PACKET]) -> Result<(), DeviceError> {
    dev.write(packet)
        .map_err(|err| DeviceError::TransientIo(format!("Cooler Master mouse: {err}")))?;
    let mut reply = [0u8; PACKET];
    dev.read_timeout(&mut reply, 250).ok();
    Ok(())
}

impl CoolerMasterMouse {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let spec = model(pid).ok_or_else(|| io(format!("no mouse spec for {pid:#06x}")))?;
        let dev = info.open_device(api).map_err(io)?;
        write_packet(&dev, &init_packet())?;
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("cm-mouse-{pid:04x}"),
                vendor: "Cooler Master".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Mouse".into(),
                    default_led_count: spec.leds,
                    max_led_count: spec.leds,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            dev: Mutex::new(dev),
            wheel_first: spec.wheel_first,
        })
    }
}

impl RgbDevice for CoolerMasterMouse {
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
        let dev = self.dev.get_mut().map_err(io)?;
        write_packet(dev, &direct_packet(self.wheel_first, leds))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_row_maps_to_a_model() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 3);
        for row in rows {
            assert!(model(row.1 as u16).is_some(), "{:#06x}", row.1);
        }
    }

    #[test]
    fn direct_color_follows_each_mouse_layout() {
        let red = Color { r: 9, g: 8, b: 7 };
        let green = Color { r: 1, g: 2, b: 3 };
        let blue = Color { r: 4, g: 5, b: 6 };
        let mm530 = direct_packet(false, &[red, green, blue]);
        assert_eq!(&mm530[..5], &[0x00, 0x51, 0xA8, 0x00, 0x00]);
        assert_eq!(&mm530[5..8], &[1, 2, 3]);
        assert_eq!(&mm530[8..11], &[4, 5, 6]);
        assert_eq!(&mm530[11..14], &[9, 8, 7]);
        let mm720 = direct_packet(true, &[red, blue]);
        assert_eq!(&mm720[5..8], &[9, 8, 7]);
        assert_eq!(&mm720[8..11], &[4, 5, 6]);
        assert_eq!(&mm720[11..14], &[0, 0, 0]);
        assert_eq!(&init_packet()[..3], &[0x00, 0x41, 0x80]);
    }
}
