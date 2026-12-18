//! GaiZhongGai keyboards, keypads, dial, light board and RGB hubs.
//!
//! Protocol facts follow OpenRGB's `GaiZhongGaiKeyboardController` (GPL-2.0-or-later).
//! Reports are 65 bytes with report id 0. The command is byte 1. Colors are GRB.
//! A 68-key board uses commands 0x10..=0x13 (63, 63, 63, then 15 bytes). A 42-key board
//! uses 0x10 and 0x11. The numpads and the dial send one 0x10 report. OpenRGB's color
//! buffer keeps a prefix (68 LEDs for the pads, 85 for the dial) that is never transmitted,
//! so each channel here is only the LEDs that go on the wire, in that same order. The light
//! board and the hubs stream 60-byte slices whose command byte is the slice index, and they
//! send one extra empty slice when the byte count is an exact multiple of 60. Direct color
//! is not stored. Drop writes command 0xFF, which restores the device's own effect.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectGaiZhongGaiKeyboardControllers";

const NA: u32 = u32::MAX;
const REPORT: usize = 65;
const SLICE: usize = 60;

const MAP_68: [[u32; 17]; 5] = [
    [
        52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, NA, 66, 67,
    ],
    [
        36, NA, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51,
    ],
    [
        23, NA, 24, 25, 26, 27, 28, 29, 30, 31, 32, 33, 34, NA, 35, NA, NA,
    ],
    [
        10, NA, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, NA, 21, NA, 22, NA,
    ],
    [0, 1, 2, NA, NA, NA, 3, NA, NA, NA, 4, 5, 6, NA, 7, 8, 9],
];
const MAP_42: [[u32; 12]; 4] = [
    [41, 40, 39, 38, 37, 36, 35, 34, 33, 32, 31, 30],
    [29, 28, 27, 26, 25, 24, 23, 22, 21, 20, NA, 19],
    [18, NA, 17, 16, 15, 14, 13, 12, 11, 10, 9, 8],
    [7, 6, 5, NA, 4, NA, NA, 3, NA, 2, 1, 0],
];
const MAP_DIAL: [[u32; 2]; 2] = [[88, 85], [87, 86]];
const MAP_17: [[u32; 4]; 5] = [
    [84, 83, 82, 81],
    [80, 79, 78, 77],
    [76, 75, 74, NA],
    [73, 72, 71, 68],
    [70, NA, 69, NA],
];
const MAP_20: [[u32; 4]; 6] = [
    [86, 87, 85, NA],
    [84, 83, 82, 81],
    [80, 79, 78, 77],
    [76, 75, 74, NA],
    [73, 72, 71, 68],
    [70, NA, 69, NA],
];
const MAP_TOUCH: [[u32; 5]; 5] = [
    [84, 83, 82, 81, NA],
    [80, 79, 78, 77, 85],
    [76, 75, 74, NA, 86],
    [73, 72, 71, 68, 87],
    [70, NA, 69, NA, NA],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// `packets` reports. Every report but the last copies 63 GRB bytes. The last copies `tail`.
    Keys { packets: u8, tail: usize },
    /// One 0x10 report of `payload` bytes. The dial's payload is longer than its four LEDs.
    Single { payload: usize },
    /// 60-byte stream. Hubs are resizable. The light board's count comes from its shape table.
    Stream {
        channels: usize,
        max_each: usize,
        green: bool,
        light_board: bool,
    },
}

struct Model {
    leds: usize,
    /// OpenRGB matrix values are absolute color-buffer indexes.
    base: usize,
    kind: Kind,
    category: DeviceCategory,
    label: &'static str,
}

fn model(pid: u16) -> Option<Model> {
    Some(match pid {
        0x4700 => Model {
            leds: 68,
            base: 0,
            kind: Kind::Keys {
                packets: 4,
                tail: 15,
            },
            category: DeviceCategory::Keyboard,
            label: "Keyboard",
        },
        0x4701 => Model {
            leds: 42,
            base: 0,
            kind: Kind::Keys {
                packets: 2,
                tail: 63,
            },
            category: DeviceCategory::Keyboard,
            label: "Keyboard",
        },
        0x4770 | 0x4772 => Model {
            leds: 20,
            base: 68,
            kind: Kind::Single { payload: 60 },
            category: DeviceCategory::Keyboard,
            label: "Keypad",
        },
        0x4771 => Model {
            leds: 17,
            base: 68,
            kind: Kind::Single { payload: 51 },
            category: DeviceCategory::Keyboard,
            label: "Keypad",
        },
        0x4720 => Model {
            leds: 4,
            base: 85,
            kind: Kind::Single { payload: 63 },
            category: DeviceCategory::Other,
            label: "Dial",
        },
        0x4710 => Model {
            leds: 0,
            base: 0,
            kind: Kind::Stream {
                channels: 1,
                max_each: 640,
                green: false,
                light_board: true,
            },
            category: DeviceCategory::LedStrip,
            label: "Light Board",
        },
        0x4711 => Model {
            leds: 0,
            base: 0,
            kind: Kind::Stream {
                channels: 4,
                max_each: 637,
                green: true,
                light_board: false,
            },
            category: DeviceCategory::LedStrip,
            label: "RGB HUB",
        },
        0x4712 => Model {
            leds: 0,
            base: 0,
            kind: Kind::Stream {
                channels: 8,
                max_each: 633,
                green: false,
                light_board: false,
            },
            category: DeviceCategory::LedStrip,
            label: "RGB HUB",
        },
        _ => return None,
    })
}

fn io(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(e.to_string())
}

fn grb(colors: &[Color]) -> Vec<u8> {
    colors.iter().flat_map(|c| [c.g, c.r, c.b]).collect()
}

fn report(cmd: u8, payload: &[u8]) -> [u8; REPORT] {
    let mut out = [0u8; REPORT];
    out[1] = cmd;
    let n = payload.len().min(REPORT - 2);
    out[2..2 + n].copy_from_slice(&payload[..n]);
    out
}

/// Color reports for one fixed device. `bytes` is GRB in wire order.
fn color_reports(kind: Kind, bytes: &[u8]) -> Vec<[u8; REPORT]> {
    match kind {
        Kind::Keys { packets, tail } => {
            let mut out = Vec::with_capacity(packets as usize);
            for i in 0..packets {
                let start = i as usize * 63;
                let len = if i + 1 == packets { tail } else { 63 };
                let end = (start + len).min(bytes.len());
                let slice = if start < bytes.len() {
                    &bytes[start..end]
                } else {
                    &[]
                };
                out.push(report(0x10 + i, slice));
            }
            out
        }
        Kind::Single { payload } => {
            let mut body = vec![0u8; payload];
            let n = bytes.len().min(payload);
            body[..n].copy_from_slice(&bytes[..n]);
            vec![report(0x10, &body)]
        }
        Kind::Stream { .. } => stream_reports(bytes),
    }
}

/// 60-byte slices. The command is the slice index. An exact multiple of 60 still emits the
/// following empty slice, because OpenRGB stops only once `index > len / 60`.
fn stream_reports(bytes: &[u8]) -> Vec<[u8; REPORT]> {
    let mut out = Vec::new();
    for i in 0..32 {
        if i > bytes.len() / SLICE {
            break;
        }
        let start = i * SLICE;
        let end = (start + SLICE).min(bytes.len());
        let slice = if start < bytes.len() {
            &bytes[start..end]
        } else {
            &[]
        };
        out.push(report(i as u8, slice));
    }
    out
}

/// Big-endian channel lengths at byte 3, command 0x86.
fn length_report(lengths: &[u16; 8]) -> [u8; REPORT] {
    let mut out = [0u8; REPORT];
    out[1] = 0x86;
    for (i, len) in lengths.iter().enumerate() {
        let b = len.to_be_bytes();
        out[3 + i * 2] = b[0];
        out[4 + i * 2] = b[1];
    }
    out
}

fn restore_report() -> [u8; REPORT] {
    report(0xFF, &[])
}

fn positions<const C: usize, const R: usize>(
    map: &[[u32; C]; R],
    leds: usize,
    base: u32,
) -> Vec<Point2D> {
    let mut pos = vec![Point2D { x: 0.0, y: 0.0 }; leds];
    let span = C as f32;
    let mid = R as f32 / (2.0 * span);
    for (row, line) in map.iter().enumerate() {
        for (col, &idx) in line.iter().enumerate() {
            if idx == NA || idx < base {
                continue;
            }
            let at = (idx - base) as usize;
            if at >= leds {
                continue;
            }
            pos[at] = Point2D {
                x: (col as f32 + 0.5) / span - 0.5,
                y: (row as f32 + 0.5) / span - mid,
            };
        }
    }
    pos
}

fn layout(pid: u16, leds: usize, base: usize) -> Vec<Point2D> {
    let base = base as u32;
    match pid {
        0x4700 => positions(&MAP_68, leds, base),
        0x4701 => positions(&MAP_42, leds, base),
        0x4770 => positions(&MAP_TOUCH, leds, base),
        0x4771 => positions(&MAP_17, leds, base),
        0x4772 => positions(&MAP_20, leds, base),
        0x4720 => positions(&MAP_DIAL, leds, base),
        _ => Vec::new(),
    }
}

/// OpenRGB's light-board walker. Returns the LED count and a position per LED.
fn light_board(flash: &[u8; 128]) -> (usize, Vec<Point2D>) {
    let mut map = [NA; 1024];
    let mut led_len = 0u16;
    let mut offset = 0u8;
    let angle = ((21i32 - i32::from(flash[121])) % 12) as f32 * std::f32::consts::PI / 6.0;
    walk(
        flash,
        &mut offset,
        &mut map,
        &mut led_len,
        Cursor {
            x: 0.0,
            y: 0.0,
            distance: 0.0,
            angle,
        },
    );
    let count = usize::from(led_len);
    let width = usize::from(flash[124]);
    let height = usize::from(flash[125]);
    let mut pos = vec![Point2D { x: 0.0, y: 0.0 }; count];
    if width > 0 && height > 0 {
        let span = width as f32;
        for y in 0..height {
            for x in 0..width {
                let at = y.saturating_mul(width).saturating_add(x);
                if at >= map.len() {
                    continue;
                }
                let idx = map[at];
                if idx == NA || idx as usize >= count {
                    continue;
                }
                pos[idx as usize] = Point2D {
                    x: (x as f32 + 0.5) / span - 0.5,
                    y: (y as f32 + 0.5) / span - (height as f32) / (2.0 * span),
                };
            }
        }
    }
    (count, pos)
}

struct Cursor {
    x: f32,
    y: f32,
    distance: f32,
    angle: f32,
}

fn walk(
    flash: &[u8; 128],
    offset: &mut u8,
    map: &mut [u32; 1024],
    led_len: &mut u16,
    cursor: Cursor,
) {
    if *offset >= 120 {
        return;
    }
    let temp = flash[usize::from(*offset)];
    let (range, led_distance, board_distance, step) = shape(temp);
    let pi = std::f32::consts::PI;
    let new_x = cursor.x + cursor.angle.cos() * (cursor.distance + board_distance);
    let new_y = cursor.y + cursor.angle.sin() * (cursor.distance + board_distance);
    let mut new_angle = if cursor.angle > pi {
        cursor.angle - pi
    } else {
        cursor.angle + pi
    };
    let scale = f32::from(flash[120]) * 0.01;
    let x_off = i16::from(flash[122] as i8);
    let y_off = i16::from(flash[123] as i8);
    let width = usize::from(flash[124]);
    for i in 1..range {
        new_angle -= step;
        if i & 1 == 1 {
            let x_u8 = ((new_x + new_angle.cos() * led_distance) * scale + 0.5) as i16 - x_off;
            let y_u8 =
                (((new_y + new_angle.sin() * led_distance) * scale + 0.5) / -1.0) as i16 - y_off;
            let xu = x_u8 as u8 as usize;
            let yu = y_u8 as u8 as usize;
            if width > 0 {
                let at = yu.saturating_mul(width).saturating_add(xu);
                if at < map.len() {
                    map[at] = u32::from(*led_len);
                }
            }
            *led_len = led_len.saturating_add(1);
        } else if i >= 2 && temp & (1 << (i / 2 - 1)) != 0 {
            *offset = offset.saturating_add(1);
            walk(
                flash,
                offset,
                map,
                led_len,
                Cursor {
                    x: new_x,
                    y: new_y,
                    distance: board_distance,
                    angle: new_angle,
                },
            );
        }
    }
}

/// `(steps, led distance cm, board distance cm, angle step)`.
fn shape(temp: u8) -> (u8, f32, f32, f32) {
    let pi = std::f32::consts::PI;
    match temp >> 5 {
        0x07 => (0, 0.0, 0.0, 0.0),
        0x01 => (12, 3.0, 4.33, pi / 6.0),
        0x00 if temp >> 3 == 0x01 => (8, 3.54, 5.0, pi / 4.0),
        0x00 if temp >> 2 == 1 => (6, 2.8, 2.9, pi / 3.0),
        _ => (0, 0.0, 0.0, 0.0),
    }
}

fn write_report(dev: &HidDevice, report: &[u8; REPORT]) -> Result<(), DeviceError> {
    match dev.write(report) {
        Ok(n) if n >= 64 => Ok(()),
        Ok(n) => Err(DeviceError::TransientIo(format!(
            "short GaiZhongGai report ({n})"
        ))),
        Err(e) => Err(DeviceError::TransientIo(e.to_string())),
    }
}

fn read_report(dev: &HidDevice, min: usize) -> Result<[u8; REPORT], DeviceError> {
    let mut buf = [0u8; REPORT];
    match dev.read_timeout(&mut buf, 250) {
        Ok(n) if n >= min => Ok(buf),
        Ok(n) => Err(io(format!("short GaiZhongGai reply ({n})"))),
        Err(e) => Err(DeviceError::TransientIo(e.to_string())),
    }
}

fn lengths_from(buf: &[u8]) -> [u16; 8] {
    let mut lengths = [0u16; 8];
    for (i, len) in lengths.iter_mut().enumerate() {
        *len = u16::from_be_bytes([buf[2 + i * 2], buf[3 + i * 2]]);
    }
    lengths
}

fn read_lengths(dev: &HidDevice) -> Result<[u16; 8], DeviceError> {
    write_report(dev, &report(0x87, &[]))?;
    Ok(lengths_from(&read_report(dev, 18)?))
}

fn read_flash(dev: &HidDevice) -> Result<[u8; 128], DeviceError> {
    let mut flash = [0u8; 128];
    for (off, len) in [(0u8, 60u8), (60, 60), (120, 8)] {
        let mut req = [0u8; REPORT];
        req[1] = 0x85;
        req[2] = off;
        req[3] = len;
        write_report(dev, &req)?;
        let n = usize::from(len);
        let reply = read_report(dev, 3 + n)?;
        let start = usize::from(off);
        flash[start..start + n].copy_from_slice(&reply[3..3 + n]);
    }
    Ok(flash)
}

pub struct GaiZhongGai {
    descriptor: DeviceDescriptor,
    dev: Mutex<HidDevice>,
    kind: Kind,
    category: DeviceCategory,
    /// Hub channel lengths last written or read. Empty for fixed boards.
    lengths: Mutex<Vec<usize>>,
    cache: Mutex<Vec<Option<Vec<Color>>>>,
    positions: Vec<Point2D>,
    max_each: usize,
    green: bool,
}

impl GaiZhongGai {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let spec = model(pid).ok_or_else(|| io(format!("no GaiZhongGai spec for {pid:#06x}")))?;
        let dev = api.open_path(info.path()).map_err(io)?;
        let (channels, positions, lengths) = match spec.kind {
            Kind::Stream {
                max_each,
                light_board: true,
                ..
            } => {
                let flash = read_flash(&dev)?;
                let (count, pos) = light_board(&flash);
                if count == 0 {
                    return Err(io("GaiZhongGai light board reported no LEDs"));
                }
                let count = count.min(max_each);
                (
                    vec![channel(0, "Light Board", count, count, false)],
                    pos,
                    vec![count],
                )
            }
            Kind::Stream {
                channels, max_each, ..
            } => {
                let raw = read_lengths(&dev)?;
                let lengths: Vec<usize> = (0..channels)
                    .map(|i| usize::from(raw[i]).min(max_each))
                    .collect();
                let chans = lengths
                    .iter()
                    .enumerate()
                    .map(|(i, &n)| channel(i, &format!("RGB HUB CH{}", i + 1), n, max_each, true))
                    .collect();
                (chans, Vec::new(), lengths)
            }
            _ => (
                vec![channel(0, spec.label, spec.leds, spec.leds, false)],
                layout(pid, spec.leds, spec.base),
                Vec::new(),
            ),
        };
        let cache = vec![None; channels.len()];
        let (max_each, green) = match spec.kind {
            Kind::Stream {
                max_each, green, ..
            } => (max_each, green),
            _ => (spec.leds, false),
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("gaizhonggai-{pid:04x}"),
                vendor: "GaiZhongGai".into(),
                model: name.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            dev: Mutex::new(dev),
            kind: spec.kind,
            category: spec.category,
            lengths: Mutex::new(lengths),
            cache: Mutex::new(cache),
            positions,
            max_each,
            green,
        })
    }

    fn send_fixed(&self, dev: &HidDevice, colors: &[Color]) -> Result<(), DeviceError> {
        let reports = color_reports(self.kind, &grb(colors));
        for (i, report) in reports.iter().enumerate() {
            if i > 0 && matches!(self.kind, Kind::Keys { .. }) {
                thread::sleep(Duration::from_millis(2));
            }
            write_report(dev, report)?;
        }
        Ok(())
    }

    fn set_length(&self, dev: &HidDevice, index: usize, len: usize) -> Result<(), DeviceError> {
        let mut lengths = self.lengths.lock().map_err(io)?;
        if lengths.get(index).copied() == Some(len) {
            return Ok(());
        }
        let mut raw = [0u16; 8];
        for (i, n) in lengths.iter().enumerate() {
            raw[i] = *n as u16;
        }
        if self.green && index == 3 && len == 637 {
            write_report(dev, &report(0x88, &[]))?;
            let measured = lengths_from(&read_report(dev, 18)?);
            for (i, n) in lengths.iter_mut().enumerate() {
                *n = usize::from(measured[i]).min(self.max_each);
            }
            return Ok(());
        }
        raw[index] = len as u16;
        write_report(dev, &length_report(&raw))?;
        thread::sleep(Duration::from_millis(50));
        let measured = read_lengths(dev)?;
        for (i, n) in lengths.iter_mut().enumerate() {
            *n = usize::from(measured[i]).min(self.max_each);
        }
        lengths[index] = len;
        Ok(())
    }
}

fn channel(index: usize, label: &str, count: usize, max: usize, resizable: bool) -> ChannelInfo {
    ChannelInfo {
        default_sync_mode: DeviceSyncMode::FullDynamic,
        index,
        hardware_label: label.into(),
        default_led_count: count,
        max_led_count: max.max(count),
        resizable,
        requires_user_mapping: false,
    }
}

impl RgbDevice for GaiZhongGai {
    fn category(&self) -> Option<DeviceCategory> {
        Some(self.category)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        if info.resizable {
            self.lengths
                .lock()
                .ok()
                .and_then(|l| l.get(info.index).copied())
                .filter(|n| *n > 0)
        } else {
            Some(info.default_led_count)
        }
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        let info = self
            .descriptor
            .channels
            .get(channel_index)
            .ok_or(DeviceError::InvalidChannel(channel_index))?;
        if leds.len() > info.max_led_count
            || (!info.resizable && leds.len() != info.default_led_count)
        {
            return Err(io(format!(
                "GaiZhongGai channel {channel_index} needs {} LEDs, received {}",
                if info.resizable {
                    info.max_led_count
                } else {
                    info.default_led_count
                },
                leds.len()
            )));
        }
        let mut cache = self.cache.lock().map_err(io)?;
        if cache.get(channel_index).and_then(Option::as_deref) == Some(leds) {
            return Ok(());
        }
        let dev = self.dev.lock().map_err(io)?;
        match self.kind {
            Kind::Stream { .. } => {
                self.set_length(&dev, channel_index, leds.len())?;
                cache[channel_index] = Some(leds.to_vec());
                let lengths = self.lengths.lock().map_err(io)?;
                let frame: Vec<Color> = cache
                    .iter()
                    .enumerate()
                    .flat_map(|(i, slot)| match slot {
                        Some(colors) => colors.clone(),
                        None => vec![Color::default(); lengths.get(i).copied().unwrap_or(0)],
                    })
                    .collect();
                drop(lengths);
                let bytes = grb(&frame);
                for report in stream_reports(&bytes) {
                    write_report(&dev, &report)?;
                }
            }
            _ => {
                self.send_fixed(&dev, leds)?;
                cache[channel_index] = Some(leds.to_vec());
            }
        }
        Ok(())
    }
}

impl Drop for GaiZhongGai {
    fn drop(&mut self) {
        if let Ok(dev) = self.dev.lock() {
            let _ = write_report(&dev, &restore_report());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red() -> Color {
        Color { r: 255, g: 0, b: 0 }
    }

    #[test]
    fn every_catalog_row_maps_to_a_model() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|r| r.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 9);
        for row in rows {
            assert!(model(row.1 as u16).is_some(), "{:#06x}", row.1);
        }
    }

    #[test]
    fn keyboard_packets_are_grb_and_split_like_openrgb() {
        let kind = model(0x4700).unwrap().kind;
        let mut colors = vec![Color::default(); 68];
        colors[0] = red();
        colors[67] = Color { r: 0, g: 0, b: 4 };
        let reports = color_reports(kind, &grb(&colors));
        assert_eq!(reports.len(), 4);
        assert_eq!(reports[0][1], 0x10);
        assert_eq!(&reports[0][2..5], &[0, 255, 0]);
        assert_eq!(reports[1][1], 0x11);
        assert_eq!(reports[2][1], 0x12);
        assert_eq!(reports[3][1], 0x13);
        assert_eq!(&reports[3][14..17], &[0, 0, 4]);
        assert!(reports[3][17..].iter().all(|&b| b == 0));
        let forty_two = color_reports(model(0x4701).unwrap().kind, &grb(&colors[..42]));
        assert_eq!(forty_two.len(), 2);
        assert_eq!((forty_two[0][1], forty_two[1][1]), (0x10, 0x11));
    }

    #[test]
    fn pads_and_dial_send_only_the_transmitted_leds() {
        let pad = color_reports(model(0x4771).unwrap().kind, &grb(&[red(); 17]));
        assert_eq!(pad.len(), 1);
        assert_eq!(pad[0][1], 0x10);
        assert_eq!(&pad[0][2..5], &[0, 255, 0]);
        assert_eq!(&pad[0][2 + 51..], &[0u8; 12]);
        let dial = color_reports(model(0x4720).unwrap().kind, &grb(&[red(); 4]));
        assert_eq!(dial[0][1], 0x10);
        assert_eq!(&dial[0][2..14], [0, 255, 0].repeat(4).as_slice());
        assert!(dial[0][14..].iter().all(|&b| b == 0));
    }

    #[test]
    fn stream_keeps_the_extra_slice_on_an_exact_multiple() {
        let exact = stream_reports(&[1u8; 60]);
        assert_eq!(exact.len(), 2);
        assert_eq!(exact[0][1], 0);
        assert_eq!(&exact[0][2..62], &[1u8; 60]);
        assert_eq!(exact[1][1], 1);
        assert!(exact[1][2..].iter().all(|&b| b == 0));
        let short = stream_reports(&[7u8; 6]);
        assert_eq!(short.len(), 1);
        assert_eq!(&short[0][2..8], &[7u8; 6]);
    }

    #[test]
    fn length_report_is_big_endian_after_the_command() {
        let mut lengths = [0u16; 8];
        lengths[0] = 0x0102;
        lengths[3] = 637;
        let report = length_report(&lengths);
        assert_eq!(&report[..5], &[0, 0x86, 0, 0x01, 0x02]);
        assert_eq!(&report[9..11], &[0x02, 0x7D]);
        assert_eq!(restore_report()[1], 0xFF);
    }

    #[test]
    fn light_board_hexagon_counts_six_leds() {
        let mut flash = [0u8; 128];
        flash[0] = 0x20;
        flash[120] = 100;
        flash[121] = 21;
        flash[124] = 32;
        flash[125] = 32;
        let (count, pos) = light_board(&flash);
        assert_eq!(count, 6);
        assert_eq!(pos.len(), 6);
        assert!(pos.iter().any(|p| p.x != 0.0 || p.y != 0.0));
    }

    #[test]
    fn key_positions_follow_the_matrix() {
        let pos = layout(0x4700, 68, 0);
        assert!(pos[52].y < pos[0].y);
        assert!(pos[52].x < pos[67].x);
        assert_eq!(layout(0x4771, 17, 68).len(), 17);
        assert_eq!(layout(0x4720, 4, 85).len(), 4);
    }
}
