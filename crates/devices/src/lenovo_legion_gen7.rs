//! Lenovo Legion keyboards from generation 7 onward, including the Gen 10 machines.
//!
//! Protocol facts follow OpenRGB's LenovoGen7And8USBController (GPL-2.0-or-later, detector
//! `DetectLenovoLegionUSBControllersGen7And8`). Feature reports are 960 bytes and start
//! with report id `0x07`. A light's id is the zone id in the high byte and the zone's
//! own index in the low byte. Direct color is command `0xA1`: little-endian id, then
//! red, green, blue. Entering direct mode is command `0xD0` with byte 4 set to `1`
//! and the active profile after it. Generation 10 stores the payload length in bytes
//! 2 and 3 and repeats the direct-mode command before every frame. Older models keep
//! `C0 03` in those bytes and enter direct mode once.
//!
//! The Legion 5 Gen 10 has no direct mode. Its static colors use command `0xCB`, which
//! OpenRGB flags as automatic save, so that model stays in Static Only and an unchanged
//! frame is not written again. Closing the handle does not leave direct mode; OpenRGB
//! only closes it.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;

pub const DETECTOR: &str = "DetectLenovoLegionUSBControllersGen7And8";

const PACKET: usize = 960;
const REPORT_ID: u8 = 0x07;
const MODE_DIRECT: u8 = 0xA1;
const MODE_STATIC: u8 = 0x0B;
const SET_DIRECT: u8 = 0xD0;
const GET_PROFILE: u8 = 0xCA;
const SAVE_PROFILE: u8 = 0xCB;
const NA: u32 = u32::MAX;

const KEYBOARD: &[u8] = &[
    0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10,
    0x11, 0x12, 0x13, 0x14, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x1F, 0x20, 0x21,
    0x22, 0x38, 0x26, 0x27, 0x28, 0x29, 0x40, 0x42, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4A,
    0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x50, 0x51, 0x55, 0x6D, 0x6E, 0x58, 0x59, 0x5A, 0x71, 0x72, 0x5B,
    0x5C, 0x5D, 0x5F, 0x77, 0x79, 0x7B, 0x7C, 0x68, 0x6A, 0x82, 0x83, 0x6F, 0x70, 0x87, 0x88, 0x73,
    0x74, 0x75, 0x76, 0x8D, 0x8E, 0x90, 0x92, 0x7F, 0x80, 0x96, 0x97, 0x98, 0x9A, 0x9B, 0x9D, 0xA3,
    0xA5, 0xA7, 0x9C, 0x9F, 0xA1,
];

const KEY_MAP: &[u32] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, NA, 30, 31, 32, 33, NA, 34, 35, 36, 37, 38, 39, 40, 41, NA, 42, 43, 44, 45, 46,
    47, 48, 49, 50, NA, 51, 52, 53, 54, NA, 55, 56, NA, 57, 58, 59, 60, 61, 62, 63, 64, 65, NA, 66,
    67, NA, 68, 69, 70, 71, 72, NA, 73, 74, 75, NA, 76, 77, 78, 79, 80, 81, 82, NA, 83, NA, 84, 85,
    86, NA, 87, 88, 89, 90, 91, NA, NA, NA, NA, NA, 92, 93, NA, 94, NA, NA, 95, NA, 96, 97, NA, NA,
    NA, NA, NA, NA, NA, NA, NA, NA, NA, NA, 98, 99, NA, 100, NA, NA, NA, NA,
];

const NEON: &[u8] = &[0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE];
const VENTS7: &[u8] = &[0xE9, 0xEA, 0xEB, 0xEC, 0xED, 0xEE, 0xEF, 0xF0];
const VENTS10: &[u8] = &[
    0xE9, 0xEA, 0xEB, 0xEC, 0xED, 0xEE, 0xEF, 0xF0, 0xF1, 0xF2, 0xF3, 0xF4, 0xF5, 0xF6, 0xF7, 0xF8,
    0xF9, 0xFA,
];

#[derive(Clone, Copy)]
enum Layout {
    Ansi {
        logo: bool,
        vents: &'static [u8],
        gen10: bool,
    },
    Zones24,
}

struct Model {
    pid: u16,
    layout: Layout,
}

const MODELS: &[Model] = &[
    Model {
        pid: 0xc977,
        layout: Layout::Ansi {
            logo: false,
            vents: &[],
            gen10: false,
        },
    },
    Model {
        pid: 0xc978,
        layout: Layout::Ansi {
            logo: true,
            vents: VENTS7,
            gen10: false,
        },
    },
    Model {
        pid: 0xc987,
        layout: Layout::Ansi {
            logo: false,
            vents: &[],
            gen10: false,
        },
    },
    Model {
        pid: 0xc988,
        layout: Layout::Ansi {
            logo: false,
            vents: &[],
            gen10: false,
        },
    },
    Model {
        pid: 0xc997,
        layout: Layout::Ansi {
            logo: false,
            vents: &[],
            gen10: false,
        },
    },
    Model {
        pid: 0xc998,
        layout: Layout::Ansi {
            logo: false,
            vents: &[],
            gen10: false,
        },
    },
    Model {
        pid: 0xc197,
        layout: Layout::Ansi {
            logo: true,
            vents: VENTS10,
            gen10: true,
        },
    },
    Model {
        pid: 0xc195,
        layout: Layout::Zones24,
    },
];

struct Span {
    label: &'static str,
    ids: Vec<u16>,
    positions: Vec<Point2D>,
}

pub struct LenovoLegionGen7 {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    gen10: bool,
    saved: bool,
    profile: u8,
    direct_on: bool,
    ids: Vec<u16>,
    cache: Vec<Vec<Color>>,
    last: Option<Vec<Color>>,
    positions: Vec<Point2D>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Lenovo Legion: {err}"))
}

fn model(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|model| model.pid == pid)
}

fn zoned(zone: u8, leds: &[u8]) -> Vec<u16> {
    leds.iter()
        .map(|&led| (u16::from(zone) << 8) | u16::from(led))
        .collect()
}

fn keyboard_positions() -> Vec<Point2D> {
    let mut pos = vec![Point2D { x: 0.0, y: 0.0 }; KEYBOARD.len()];
    let cols = 20.0;
    for (index, &cell) in KEY_MAP.iter().enumerate() {
        if cell == NA {
            continue;
        }
        let col = (index % 20) as f32;
        let row = (index / 20) as f32;
        pos[cell as usize] = Point2D {
            x: (col + 0.5) / cols - 0.5,
            y: (row + 0.5) / cols - 7.0 / (2.0 * cols),
        };
    }
    pos
}

fn row_positions(count: usize, columns: usize) -> Vec<Point2D> {
    let span = columns as f32;
    (0..count)
        .map(|index| Point2D {
            x: ((index % columns) as f32 + 0.5) / span - 0.5,
            y: ((index / columns) as f32 + 0.5) / span
                - (count as f32 / columns as f32) / (2.0 * span),
        })
        .collect()
}

fn spans(layout: Layout) -> Vec<Span> {
    match layout {
        Layout::Zones24 => {
            let ids = (1..=24).map(|led| led as u16).collect();
            vec![Span {
                label: "Keyboard",
                ids,
                positions: row_positions(24, 6),
            }]
        }
        Layout::Ansi { logo, vents, .. } => {
            let mut spans = vec![
                Span {
                    label: "Keyboard",
                    ids: zoned(0, KEYBOARD),
                    positions: keyboard_positions(),
                },
                Span {
                    label: "Neon",
                    ids: zoned(1, NEON),
                    positions: Vec::new(),
                },
            ];
            if logo {
                spans.push(Span {
                    label: "Logo",
                    ids: zoned(5, &[0xDD]),
                    positions: Vec::new(),
                });
            }
            if !vents.is_empty() {
                spans.push(Span {
                    label: "Vents",
                    ids: zoned(3, vents),
                    positions: Vec::new(),
                });
            }
            spans
        }
    }
}

pub(crate) fn direct_on_report(profile: u8, gen10: bool) -> [u8; PACKET] {
    let mut report = [0u8; PACKET];
    report[0] = REPORT_ID;
    report[1] = SET_DIRECT;
    report[2] = 0xC0;
    report[3] = 0x03;
    report[4] = 0x01;
    report[5] = profile;
    if gen10 {
        report[2] = 2;
        report[3] = 0;
    }
    report
}

pub(crate) fn direct_report(gen10: bool, ids: &[u16], colors: &[Color]) -> [u8; PACKET] {
    let mut report = [0u8; PACKET];
    report[0] = REPORT_ID;
    report[1] = MODE_DIRECT;
    if !gen10 {
        report[2] = 0xC0;
        report[3] = 0x03;
    }
    let mut at = 4;
    let mut count = 0u16;
    for (id, color) in ids.iter().zip(colors) {
        if at + 5 > PACKET {
            break;
        }
        let [lo, hi] = id.to_le_bytes();
        report[at] = lo;
        report[at + 1] = hi;
        report[at + 2] = color.r;
        report[at + 3] = color.g;
        report[at + 4] = color.b;
        at += 5;
        count += 1;
    }
    if gen10 {
        let length = (count * 5).to_le_bytes();
        report[2] = length[0];
        report[3] = length[1];
    }
    report
}

pub(crate) fn static_report(profile: u8, ids: &[u16], colors: &[Color]) -> [u8; PACKET] {
    let mut report = [0u8; PACKET];
    report[0] = REPORT_ID;
    report[1] = SAVE_PROFILE;
    report[3] = 0x03;
    report[4] = profile;
    report[5] = 0x01;
    report[6] = 0x01;
    let mut at = 7;
    for (index, (id, color)) in ids.iter().zip(colors).enumerate() {
        if at + 21 > PACKET {
            break;
        }
        let [lo, hi] = id.to_le_bytes();
        let group = (index + 1) as u8;
        report[at..at + 21].copy_from_slice(&[
            group,
            0x06,
            0x01,
            MODE_STATIC,
            0x02,
            0x00,
            0x03,
            0x00,
            0x04,
            0x00,
            0x05,
            0x02,
            0x06,
            0x00,
            1,
            color.r,
            color.g,
            color.b,
            1,
            lo,
            hi,
        ]);
        at += 21;
    }
    let length = (at as u16).saturating_sub(4).to_le_bytes();
    report[2] = length[0];
    report[3] = length[1];
    report
}

fn send(dev: &HidDevice, report: &[u8; PACKET]) -> Result<(), DeviceError> {
    dev.send_feature_report(report)
        .map_err(|err| DeviceError::TransientIo(format!("Lenovo Legion: {err}")))
}

fn read_profile(dev: &HidDevice) -> u8 {
    let mut query = [0u8; PACKET];
    query[0] = REPORT_ID;
    query[1] = GET_PROFILE;
    query[2] = 0xC0;
    query[3] = 0x03;
    if send(dev, &query).is_err() {
        return 1;
    }
    let mut reply = [0u8; PACKET];
    reply[0] = REPORT_ID;
    match dev.get_feature_report(&mut reply) {
        Ok(n) if n > 4 => reply[4],
        _ => 1,
    }
}

impl LenovoLegionGen7 {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let spec = model(pid).ok_or_else(|| io(format!("no Legion spec for {pid:#06x}")))?;
        let dev = info.open_device(api).map_err(io)?;
        let built = spans(spec.layout);
        let saved = matches!(spec.layout, Layout::Zones24);
        let gen10 = match spec.layout {
            Layout::Zones24 => true,
            Layout::Ansi { gen10, .. } => gen10,
        };
        let profile = read_profile(&dev);
        if !saved {
            send(&dev, &direct_on_report(profile, gen10))?;
        }
        let sync = if saved {
            DeviceSyncMode::StaticOnly
        } else {
            DeviceSyncMode::FullDynamic
        };
        let positions = built
            .first()
            .map(|span| span.positions.clone())
            .unwrap_or_default();
        let ids = built
            .iter()
            .flat_map(|span| span.ids.iter().copied())
            .collect();
        let cache = built
            .iter()
            .map(|span| vec![Color::BLACK; span.ids.len()])
            .collect();
        let channels = built
            .iter()
            .enumerate()
            .map(|(index, span)| ChannelInfo {
                index,
                default_sync_mode: sync,
                hardware_label: span.label.into(),
                default_led_count: span.ids.len(),
                max_led_count: span.ids.len(),
                resizable: false,
                requires_user_mapping: false,
            })
            .collect();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: sync,
                id: format!("lenovo-legion-{pid:04x}"),
                vendor: "Lenovo".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            dev: Mutex::new(dev),
            gen10,
            saved,
            profile,
            direct_on: !saved,
            ids,
            cache,
            last: None,
            positions,
        })
    }
}

impl RgbDevice for LenovoLegionGen7 {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index >= self.cache.len() {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        let mut next = self.cache.clone();
        for (cell, color) in next[channel_index].iter_mut().zip(leds) {
            *cell = *color;
        }
        let colors: Vec<Color> = next.iter().flatten().copied().collect();
        if self.saved && self.last.as_ref() == Some(&colors) {
            self.cache = next;
            return Ok(());
        }
        let dev = self.dev.get_mut().map_err(io)?;
        if self.saved {
            send(dev, &static_report(self.profile, &self.ids, &colors))?;
        } else {
            if self.gen10 || !self.direct_on {
                send(dev, &direct_on_report(self.profile, self.gen10))?;
                self.direct_on = true;
            }
            send(dev, &direct_report(self.gen10, &self.ids, &colors))?;
        }
        self.cache = next;
        self.last = Some(colors);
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
        assert_eq!(rows.len(), 8);
        for row in rows {
            assert!(model(row.1 as u16).is_some(), "{:#06x}", row.1);
        }
        assert_eq!(KEYBOARD.len(), 101);
        assert_eq!(KEY_MAP.len(), 140);
    }

    #[test]
    fn direct_and_static_reports_follow_openrgb() {
        let red = Color { r: 255, g: 0, b: 0 };
        let older = direct_report(false, &[0x0001], &[red]);
        assert_eq!(
            &older[..9],
            &[0x07, 0xA1, 0xC0, 0x03, 0x01, 0x00, 255, 0, 0]
        );
        let gen10 = direct_report(true, &[0x0001, 0x01F5], &[red, Color::BLACK]);
        assert_eq!(&gen10[..4], &[0x07, 0xA1, 10, 0]);
        assert_eq!(&gen10[4..9], &[0x01, 0x00, 255, 0, 0]);
        assert_eq!(&gen10[9..14], &[0xF5, 0x01, 0, 0, 0]);
        let on = direct_on_report(0x03, true);
        assert_eq!(&on[..6], &[0x07, 0xD0, 2, 0, 1, 0x03]);
        let legacy = direct_on_report(0x01, false);
        assert_eq!(&legacy[..6], &[0x07, 0xD0, 0xC0, 0x03, 1, 0x01]);
        let saved = static_report(0x01, &[0x0001], &[red]);
        assert_eq!(saved[0], 0x07);
        assert_eq!(saved[1], 0xCB);
        assert_eq!(saved[4], 0x01);
        assert_eq!(saved[7], 1);
        assert_eq!(saved[10], MODE_STATIC);
        assert_eq!(&saved[22..25], &[255, 0, 0]);
        assert_eq!(&saved[26..28], &[0x01, 0x00]);
        let built = spans(Layout::Ansi {
            logo: true,
            vents: VENTS7,
            gen10: false,
        });
        assert_eq!(built.len(), 4);
        assert_eq!(built[1].ids[0], 0x01F5);
        assert_eq!(built[2].ids[0], 0x05DD);
        assert_eq!(built[3].ids[0], 0x03E9);
        let keys = keyboard_positions();
        assert!(keys[0].x < keys[12].x);
    }
}
