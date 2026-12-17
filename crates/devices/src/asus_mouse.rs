//! ASUS ROG and TUF mice with Aura lighting (VID 0B05).
//!
//! Protocol facts follow OpenRGB's AsusAuraMouseController (GPL-2.0-or-later), 64-byte
//! reports. Newer mice take direct colors `[0x51, 0x29, count, 0, offset, RGB x5]`, mapped
//! from zones to LED slots. Older mice set each zone with the static mode
//! `[0x51, 0x28, zone, 0, mode, brightness, R, G, B, dir, random, speed]`, which is not saved
//! unless the save command is sent, and halo-iro never sends it.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectAsusAuraUSBMice";
/// The pink Gladius II Origin carries a second color set in its zone report.
const GLADIUS_II_ORIGIN_PNK: u16 = 0x18cd;

pub struct Model {
    brightness: u8,
    static_mode: u8,
    direct: bool,
    leds: usize,
    zones: &'static [u8],
    map: &'static [&'static [u8]],
}

/// Per-PID facts generated from OpenRGB's AsusAuraMouseDevices table.
#[rustfmt::skip]
static MODELS: &[(u16, Model)] = &[
    (0x18dd, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1], map: &[&[], &[]] }),
    (0x1845, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x1877, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x18b1, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x18cd, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[1, 2], map: &[&[], &[]] }),
    (0x189e, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1], map: &[&[], &[]] }),
    (0x18a0, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1], map: &[&[], &[]] }),
    (0x197b, Model { brightness: 100, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x1c8d, Model { brightness: 100, static_mode: 0, direct: false, leds: 0, zones: &[0, 1], map: &[&[], &[]] }),
    (0x197d, Model { brightness: 100, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x197f, Model { brightness: 100, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x1981, Model { brightness: 100, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x1a70, Model { brightness: 100, static_mode: 0, direct: true, leds: 1, zones: &[0], map: &[&[0]] }),
    (0x1a72, Model { brightness: 100, static_mode: 0, direct: true, leds: 1, zones: &[0], map: &[&[0]] }),
    (0x18e5, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x18e3, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x1958, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1], map: &[&[], &[]] }),
    (0x1a18, Model { brightness: 100, static_mode: 0, direct: true, leds: 9, zones: &[0, 1, 2], map: &[&[7], &[8], &[0, 1, 2, 3, 4, 5, 6]] }),
    (0x1a1a, Model { brightness: 100, static_mode: 0, direct: true, leds: 9, zones: &[0, 1, 2], map: &[&[7], &[8], &[0, 1, 2, 3, 4, 5, 6]] }),
    (0x1977, Model { brightness: 100, static_mode: 0, direct: true, leds: 5, zones: &[0, 1, 2], map: &[&[0], &[1], &[2, 3, 4]] }),
    (0x1979, Model { brightness: 100, static_mode: 0, direct: true, leds: 5, zones: &[0, 1, 2], map: &[&[0], &[1], &[2, 3, 4]] }),
    (0x1846, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x1906, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x1908, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x1847, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0], map: &[&[]] }),
    (0x18e1, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x189e, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x1956, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x19d2, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1, 2], map: &[&[], &[], &[]] }),
    (0x1947, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1], map: &[&[], &[]] }),
    (0x1949, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1], map: &[&[], &[]] }),
    (0x1a88, Model { brightness: 100, static_mode: 0, direct: true, leds: 2, zones: &[0, 1], map: &[&[0], &[1]] }),
    (0x195e, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1], map: &[&[], &[]] }),
    (0x1960, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1], map: &[&[], &[]] }),
    (0x1962, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1], map: &[&[], &[]] }),
    (0x1a66, Model { brightness: 100, static_mode: 0, direct: true, leds: 1, zones: &[0], map: &[&[0]] }),
    (0x1a68, Model { brightness: 100, static_mode: 0, direct: true, leds: 1, zones: &[0], map: &[&[0]] }),
    (0x1910, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0], map: &[&[]] }),
    (0x1a9b, Model { brightness: 100, static_mode: 0, direct: false, leds: 0, zones: &[0], map: &[&[]] }),
    (0x1898, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0], map: &[&[]] }),
    (0xffff, Model { brightness: 100, static_mode: 0, direct: false, leds: 0, zones: &[4], map: &[&[]] }),
    (0x195c, Model { brightness: 4, static_mode: 0, direct: false, leds: 0, zones: &[0, 1], map: &[&[], &[]] }),
];

pub fn model(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|(p, _)| *p == pid).map(|(_, m)| m)
}

fn zone_name(zone: u8) -> &'static str {
    match zone {
        0 => "Logo",
        1 => "Scroll Wheel",
        2 => "Underglow",
        3 => "All",
        _ => "Dock",
    }
}

fn io(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("ASUS mouse: {e}"))
}

/// Direct reports for one color per zone.
pub fn direct_reports(m: &Model, zone_colors: &[Color]) -> Vec<[u8; 65]> {
    let mut slots = vec![Color { r: 0, g: 0, b: 0 }; m.leds];
    for (zone, &c) in zone_colors.iter().enumerate() {
        for &slot in m.map.get(zone).copied().unwrap_or(&[]) {
            if let Some(s) = slots.get_mut(usize::from(slot)) {
                *s = c;
            }
        }
    }
    slots
        .chunks(5)
        .enumerate()
        .map(|(i, chunk)| {
            let mut r = [0u8; 65];
            r[1..6].copy_from_slice(&[0x51, 0x29, chunk.len() as u8, 0, (i * 5) as u8]);
            for (j, c) in chunk.iter().enumerate() {
                r[6 + j * 3..9 + j * 3].copy_from_slice(&[c.r, c.g, c.b]);
            }
            r
        })
        .collect()
}

pub fn zone_report(pid: u16, m: &Model, zone: u8, c: Color) -> [u8; 65] {
    let mut r = [0u8; 65];
    r[1..7].copy_from_slice(&[0x51, 0x28, zone, 0, m.static_mode, m.brightness]);
    if pid == GLADIUS_II_ORIGIN_PNK {
        r[8..11].copy_from_slice(&[c.r, c.g, c.b]);
    } else {
        r[7..10].copy_from_slice(&[c.r, c.g, c.b]);
    }
    r
}

pub struct AsusAuraMouse {
    descriptor: DeviceDescriptor,
    handle: Mutex<HidDevice>,
    pid: u16,
    model: &'static Model,
    last: Option<Vec<Color>>,
}

impl AsusAuraMouse {
    pub fn open(
        api: &HidApi,
        info: &hidapi::DeviceInfo,
        name: &str,
    ) -> Result<Option<Self>, DeviceError> {
        let pid = info.product_id();
        let Some(model) = model(pid) else {
            return Ok(None);
        };
        let handle = info.open_device(api).map_err(io)?;
        let zones = model.zones.len();
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("asus-mouse-{pid:04x}"),
                vendor: "ASUS".into(),
                model: name.trim_start_matches("ASUS ").into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: model
                        .zones
                        .iter()
                        .map(|&z| zone_name(z))
                        .collect::<Vec<_>>()
                        .join(" / "),
                    default_led_count: zones,
                    max_led_count: zones,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            handle: Mutex::new(handle),
            pid,
            model,
            last: None,
        }))
    }
}

impl RgbDevice for AsusAuraMouse {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Mouse)
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn reported_led_count(&self, _info: &ChannelInfo) -> Option<usize> {
        Some(self.model.zones.len())
    }
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        if self.last.as_deref() == Some(leds) {
            return Ok(());
        }
        let h = self.handle.get_mut().map_err(io)?;
        if self.model.direct {
            for r in direct_reports(self.model, leds) {
                h.write(&r).map_err(io)?;
            }
        } else {
            for (i, &zone) in self.model.zones.iter().enumerate() {
                let Some(&c) = leds.get(i) else { break };
                // Drop stale replies, then wait briefly for this one.
                while h.read_timeout(&mut [0u8; 65], 0).unwrap_or(0) > 0 {}
                h.write(&zone_report(self.pid, self.model, zone, c))
                    .map_err(io)?;
                let _ = h.read_timeout(&mut [0u8; 65], 10);
            }
        }
        self.last = Some(leds.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const RED: Color = Color { r: 255, g: 0, b: 0 };

    #[test]
    fn every_catalog_mouse_has_a_model() {
        let missing: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|r| r.6 == DETECTOR)
            .filter(|r| model(r.1 as u16).is_none())
            .map(|r| r.7)
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
    }

    #[test]
    fn direct_reports_map_zones_to_slots() {
        let (_, m) = MODELS.iter().find(|(_, m)| m.direct && m.leds > 1).unwrap();
        let r = direct_reports(m, &vec![RED; m.zones.len()]);
        assert_eq!(r.len(), m.leds.div_ceil(5));
        assert_eq!(&r[0][1..4], &[0x51, 0x29, m.leds.min(5) as u8]);
    }

    #[test]
    fn zone_report_layout() {
        let m = model(0x18dd).unwrap();
        assert_eq!(
            &zone_report(0x18dd, m, 1, RED)[1..10],
            &[0x51, 0x28, 1, 0, 0, 4, 255, 0, 0]
        );
        assert_eq!(zone_report(GLADIUS_II_ORIGIN_PNK, m, 0, RED)[8], 255);
    }
}
