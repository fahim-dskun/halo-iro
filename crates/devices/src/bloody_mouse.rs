//! A4Tech Bloody mice and the MP 50RS mouse pad.
//!
//! Protocol facts follow OpenRGB's BloodyMouseController (GPL-2.0-or-later, detector
//! `DetectBloodyMouseControllers`). Feature reports are 64 bytes. Opening the mouse
//! sends `07 03 06 01` and then `07 03 06 00` with byte 8 set to `1`. Direct color is
//! `07 03 06 02`. Each LED is stored at `8 + 3 * slot` as red, green, blue. The slot
//! is the layout index, not the order the LEDs are listed.
//!
//! Nothing is saved, and closing the handle does not restore another effect.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectBloodyMouseControllers";

const REPORT_LEN: usize = 64;

struct Zone {
    label: &'static str,
    slots: &'static [u8],
}

struct Model {
    pid: u16,
    category: DeviceCategory,
    zones: &'static [Zone],
}

const W60: &[Zone] = &[
    Zone {
        label: "Scroll Wheel",
        slots: &[14],
    },
    Zone {
        label: "Mid Line",
        slots: &[0, 1, 2, 9, 3, 4, 5, 6],
    },
    Zone {
        label: "Logo",
        slots: &[10],
    },
    Zone {
        label: "Rear",
        slots: &[8, 7, 13, 12, 11],
    },
];
const W90: &[Zone] = &[
    Zone {
        label: "Scroll Wheel",
        slots: &[14],
    },
    Zone {
        label: "Logo",
        slots: &[7],
    },
    Zone {
        label: "Rear",
        slots: &[13, 12, 11, 10, 9, 8, 6, 5, 4, 3, 2, 1, 0],
    },
];
const PAD: &[Zone] = &[Zone {
    label: "Mouse Pad",
    slots: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9],
}];

const MODELS: &[Model] = &[
    Model {
        pid: 0x37ea,
        category: DeviceCategory::Mouse,
        zones: W60,
    },
    Model {
        pid: 0x79ef,
        category: DeviceCategory::Mouse,
        zones: W90,
    },
    Model {
        pid: 0x3666,
        category: DeviceCategory::Mouse,
        zones: W90,
    },
    Model {
        pid: 0x39b6,
        category: DeviceCategory::Mouse,
        zones: W90,
    },
    Model {
        pid: 0xfa60,
        category: DeviceCategory::DeskMat,
        zones: PAD,
    },
];

pub struct BloodyMouse {
    descriptor: DeviceDescriptor,
    category: DeviceCategory,
    dev: Mutex<HidDevice>,
    slots: Vec<Vec<u8>>,
    cache: Vec<Vec<Color>>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Bloody: {err}"))
}

fn model(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|model| model.pid == pid)
}

pub(crate) fn init_reports() -> [[u8; REPORT_LEN]; 2] {
    let mut first = [0u8; REPORT_LEN];
    first[..4].copy_from_slice(&[0x07, 0x03, 0x06, 0x01]);
    let mut second = [0u8; REPORT_LEN];
    second[..4].copy_from_slice(&[0x07, 0x03, 0x06, 0x00]);
    second[8] = 1;
    [first, second]
}

pub(crate) fn direct_report(lights: &[(u8, Color)]) -> [u8; REPORT_LEN] {
    let mut report = [0u8; REPORT_LEN];
    report[..4].copy_from_slice(&[0x07, 0x03, 0x06, 0x02]);
    for &(slot, color) in lights {
        let at = 8 + 3 * usize::from(slot);
        if at + 2 < REPORT_LEN {
            report[at] = color.r;
            report[at + 1] = color.g;
            report[at + 2] = color.b;
        }
    }
    report
}

fn send(dev: &HidDevice, report: &[u8; REPORT_LEN]) -> Result<(), DeviceError> {
    dev.send_feature_report(report)
        .map_err(|err| DeviceError::TransientIo(format!("Bloody: {err}")))
}

impl BloodyMouse {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let spec = model(pid).ok_or_else(|| io(format!("no Bloody spec for {pid:#06x}")))?;
        let dev = info.open_device(api).map_err(io)?;
        for report in init_reports() {
            send(&dev, &report)?;
        }
        let channels = spec
            .zones
            .iter()
            .enumerate()
            .map(|(index, zone)| ChannelInfo {
                index,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                hardware_label: zone.label.into(),
                default_led_count: zone.slots.len(),
                max_led_count: zone.slots.len(),
                resizable: false,
                requires_user_mapping: false,
            })
            .collect();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("bloody-{pid:04x}"),
                vendor: "Bloody".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            category: spec.category,
            dev: Mutex::new(dev),
            slots: spec.zones.iter().map(|zone| zone.slots.to_vec()).collect(),
            cache: spec
                .zones
                .iter()
                .map(|zone| vec![Color::BLACK; zone.slots.len()])
                .collect(),
        })
    }
}

impl RgbDevice for BloodyMouse {
    fn category(&self) -> Option<DeviceCategory> {
        Some(self.category)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index >= self.cache.len() {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let mut next = self.cache.clone();
        for (cell, color) in next[channel_index].iter_mut().zip(leds) {
            *cell = *color;
        }
        let mut lights = Vec::new();
        for (slots, colors) in self.slots.iter().zip(&next) {
            for (&slot, &color) in slots.iter().zip(colors) {
                lights.push((slot, color));
            }
        }
        let dev = self.dev.get_mut().map_err(io)?;
        send(dev, &direct_report(&lights))?;
        self.cache = next;
        Ok(())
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
        assert_eq!(rows.len(), 5);
        for row in rows {
            assert!(model(row.1 as u16).is_some(), "{:#06x}", row.1);
        }
    }

    #[test]
    fn direct_color_lands_on_the_layout_slot() {
        let [first, second] = init_reports();
        assert_eq!(&first[..4], &[0x07, 0x03, 0x06, 0x01]);
        assert_eq!(&second[..9], &[0x07, 0x03, 0x06, 0x00, 0, 0, 0, 0, 1]);
        let red = Color { r: 255, g: 1, b: 2 };
        let report = direct_report(&[(14, red), (0, Color::BLACK)]);
        assert_eq!(&report[..4], &[0x07, 0x03, 0x06, 0x02]);
        assert_eq!(&report[50..53], &[255, 1, 2]);
        assert_eq!(&report[8..11], &[0, 0, 0]);
    }
}
