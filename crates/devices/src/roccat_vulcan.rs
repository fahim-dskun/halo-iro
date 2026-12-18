//! Roccat and Turtle Beach Vulcan keyboards, including Magma and Pyro.
//!
//! Protocol facts follow OpenRGB's RoccatVulcanKeyboardController (GPL-2.0-or-later).
//! Each board has a control interface and a separate LED interface. Direct mode is
//! report `0x11` (or `0x0D` on the original Vulcan) on the control interface, then
//! `0x0E` or `0x15` enables it. Colours are 65-byte writes on the LED interface,
//! report id 0, command `0xA1`. Protocol 2 stamps the packet number on every
//! report. Protocol 1 stamps it on the first report only. A length above 255 is
//! stored big-endian when the firmware is 1.16 or newer, except the Vulcan II Mini,
//! which always uses little-endian. The comparison is `major >= 1 && minor >= 16`,
//! so 2.05 stays little-endian. The Mini remaps the 69 key ids through a slot
//! table. The Turtle Beach Vulcan II TKL Pro sends red, green, and blue planes.
//! Direct colour is not stored, and closing the device does not restore hardware mode.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectRoccatVulcanKeyboardControllers";

const MODE_DIRECT: u8 = 0x0B;
const SPEED: u8 = 0x06;
const BRIGHTNESS: u8 = 0x45;
const REPORT: usize = 65;

const MINI_SLOTS: [u8; 69] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 18, 19, 20, 21, 23, 24, 25, 26, 27,
    28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 42, 43, 45, 46, 48, 49, 50, 51, 52, 53, 54,
    55, 56, 57, 58, 59, 60, 61, 62, 64, 65, 66, 68, 70, 71, 72, 73, 74, 75, 76,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Wire {
    Columns,
    Mini,
    Planar,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Region {
    Us,
    Uk,
    Jp,
}

#[derive(Clone, Copy)]
struct Spec {
    color_len: u16,
    mode_len: u16,
    columns: u8,
    version: u8,
    ready_len: u8,
    led_iface: i32,
    led_page: u16,
    wire: Wire,
    force_us: bool,
}

pub struct RoccatVulcanKeyboard {
    descriptor: DeviceDescriptor,
    devices: Mutex<(HidDevice, HidDevice)>,
    spec: Spec,
    keys: &'static [(u8, u8, u8)],
    big_endian: bool,
    positions: Vec<Point2D>,
    last: Option<Vec<Color>>,
}

impl RoccatVulcanKeyboard {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let spec = spec(pid).ok_or_else(|| io(format!("no Vulcan profile for {pid:04x}")))?;
        let ctrl = info.open_device(api).map_err(io)?;
        let led = open_led(api, info.vendor_id(), pid, spec.led_iface, spec.led_page)?;
        let (major, minor, layout) = read_info(&ctrl, spec.version > 1);
        let region = if spec.force_us {
            Region::Us
        } else {
            region_from(layout)
        };
        let keys = keys(pid, region);
        if keys.is_empty() {
            return Err(io(format!("no Vulcan layout for {pid:04x}")));
        }
        let big_endian = big_endian(spec.wire, major, minor);
        send_feature(&ctrl, &mode_report(spec))?;
        wait_ready(&ctrl, spec.ready_len);
        send_feature(&ctrl, &enable_report(spec.version))?;
        wait_ready(&ctrl, spec.ready_len);
        let black = vec![Color::default(); keys.len()];
        for report in color_reports(spec, &wires(keys), &black, big_endian) {
            write_report(&led, &report)?;
        }
        flush_led(&led);
        let positions = keys
            .iter()
            .map(|(_, row, col)| Point2D {
                x: f32::from(*col),
                y: f32::from(*row),
            })
            .collect();
        let vendor = if info.vendor_id() == 0x10f5 {
            "Turtle Beach"
        } else {
            "Roccat"
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("roccat-vulcan-{pid:04x}"),
                vendor: vendor.into(),
                model: name.into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: "Keyboard".into(),
                    default_led_count: keys.len(),
                    max_led_count: keys.len(),
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            devices: Mutex::new((ctrl, led)),
            spec,
            keys,
            big_endian,
            positions,
            last: Some(black),
        })
    }
}

impl RgbDevice for RoccatVulcanKeyboard {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }
    fn reported_led_count(&self, _info: &ChannelInfo) -> Option<usize> {
        Some(self.keys.len())
    }
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if channel_index != 0 {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        if self.last.as_deref() == Some(leds) {
            return Ok(());
        }
        let (_, led) = self.devices.get_mut().map_err(io)?;
        for report in color_reports(self.spec, &wires(self.keys), leds, self.big_endian) {
            write_report(led, &report)?;
        }
        flush_led(led);
        self.last = Some(leds.to_vec());
        Ok(())
    }
}

fn spec(pid: u16) -> Option<Spec> {
    Some(match pid {
        0x3124 | 0x69a0 => Spec {
            color_len: 64,
            mode_len: 26,
            columns: 5,
            version: 2,
            ready_len: 4,
            led_iface: 3,
            led_page: 0xff00,
            wire: Wire::Columns,
            force_us: true,
        },
        0x314c => Spec {
            color_len: 378,
            mode_len: 365,
            columns: 1,
            version: 2,
            ready_len: 4,
            led_iface: 3,
            led_page: 0xff00,
            wire: Wire::Columns,
            force_us: false,
        },
        0x30f7 | 0x311a => Spec {
            color_len: 384,
            mode_len: 371,
            columns: 12,
            version: 2,
            ready_len: 4,
            led_iface: 3,
            led_page: 0xff00,
            wire: Wire::Columns,
            force_us: false,
        },
        0x2f4e | 0x501b => Spec {
            color_len: 396,
            mode_len: 377,
            columns: 1,
            version: 2,
            ready_len: 3,
            led_iface: 3,
            led_page: 0xff00,
            wire: Wire::Columns,
            force_us: false,
        },
        0x2ee2 => Spec {
            color_len: 567,
            mode_len: 542,
            columns: 1,
            version: 2,
            ready_len: 3,
            led_iface: 3,
            led_page: 0xff00,
            wire: Wire::Columns,
            force_us: false,
        },
        0x2f09 => Spec {
            color_len: 345,
            mode_len: 332,
            columns: 1,
            version: 2,
            ready_len: 3,
            led_iface: 3,
            led_page: 0xff00,
            wire: Wire::Mini,
            force_us: false,
        },
        0x5001 => Spec {
            color_len: 320,
            mode_len: 284,
            columns: 1,
            version: 2,
            ready_len: 3,
            led_iface: 4,
            led_page: 0xff00,
            wire: Wire::Planar,
            force_us: false,
        },
        0x2fee | 0x307a | 0x3098 | 0x5023 => Spec {
            color_len: 436,
            mode_len: 443,
            columns: 12,
            version: 1,
            ready_len: 3,
            led_iface: 3,
            led_page: 0x0001,
            wire: Wire::Columns,
            force_us: false,
        },
        _ => return None,
    })
}

fn region_from(layout: u8) -> Region {
    match layout {
        1..=3 => Region::Uk,
        6 => Region::Jp,
        _ => Region::Us,
    }
}

fn big_endian(wire: Wire, major: u8, minor: u8) -> bool {
    wire != Wire::Mini && major >= 1 && minor >= 16
}

fn mode_report(spec: Spec) -> Vec<u8> {
    let len = usize::from(spec.mode_len);
    let mut buf = vec![0u8; len];
    buf[0] = if spec.version == 1 { 0x0d } else { 0x11 };
    let header = if len > 255 { 2 } else { 1 };
    if header == 1 {
        buf[1] = len as u8;
    } else {
        buf[1] = (len % 256) as u8;
        buf[2] = (len / 256) as u8;
    }
    let offset = header + 1;
    buf[offset + 1] = MODE_DIRECT;
    buf[offset + 2] = SPEED;
    if spec.version == 1 {
        buf[offset + 4] = BRIGHTNESS;
    } else {
        buf[offset + 3] = BRIGHTNESS;
    }
    if spec.wire == Wire::Mini {
        buf[offset] = 0x02;
        buf[offset + 4] = 0xfb;
    }
    if spec.wire == Wire::Planar {
        buf[offset] = 0x03;
        buf[offset + 4] = 0x0b;
        buf[offset + 5] = 0x01;
    }
    let total = buf[..len - 2]
        .iter()
        .fold(0u16, |sum, byte| sum.wrapping_add(u16::from(*byte)));
    buf[len - 2] = total as u8;
    buf[len - 1] = (total >> 8) as u8;
    buf
}

fn enable_report(version: u8) -> Vec<u8> {
    if version > 1 {
        vec![0x0e, 0x05, 0x01, 0x00, 0x00]
    } else {
        vec![0x15, 0x00, 0x01]
    }
}

fn color_reports(
    spec: Spec,
    wires: &[u8],
    colors: &[Color],
    big_endian: bool,
) -> Vec<[u8; REPORT]> {
    let packet_len = usize::from(spec.color_len);
    let mut bufs = vec![[0u8; REPORT]; packet_len.div_ceil(64)];
    if spec.version > 1 {
        for (index, buf) in bufs.iter_mut().enumerate() {
            buf[1] = 0xa1;
            buf[2] = u8::try_from(index + 1).unwrap_or(0);
        }
    } else if let Some(buf) = bufs.first_mut() {
        buf[1] = 0xa1;
        buf[2] = 0x01;
    }
    let header = if packet_len > 255 { 4 } else { 3 };
    if let Some(buf) = bufs.first_mut() {
        if header == 3 {
            buf[3] = packet_len as u8;
        } else if big_endian {
            buf[3] = (packet_len >> 8) as u8;
            buf[4] = packet_len as u8;
        } else {
            buf[3] = packet_len as u8;
            buf[4] = (packet_len >> 8) as u8;
        }
    }
    let data_len = 64 - header;
    let count = wires.len().min(colors.len());
    if spec.wire == Wire::Planar {
        let hw = wires
            .iter()
            .take(count)
            .map(|wire| usize::from(*wire))
            .max()
            .unwrap_or(0)
            + 1;
        for (wire, color) in wires.iter().zip(colors).take(count) {
            let led = usize::from(*wire);
            if led >= hw {
                continue;
            }
            put(&mut bufs, led, header, data_len, color.r);
            put(&mut bufs, led + hw, header, data_len, color.g);
            put(&mut bufs, led + 2 * hw, header, data_len, color.b);
        }
        return bufs;
    }
    let columns = usize::from(spec.columns);
    for (wire, color) in wires.iter().zip(colors).take(count) {
        let mut led = usize::from(*wire);
        if spec.wire == Wire::Mini {
            if led >= MINI_SLOTS.len() {
                continue;
            }
            led = usize::from(MINI_SLOTS[led]);
        }
        let column = led / columns;
        let row = led % columns;
        if spec.version == 1 {
            let mut offset = column * 3 * columns + row + header;
            put_v1(&mut bufs, offset, color.r);
            offset += columns;
            put_v1(&mut bufs, offset, color.g);
            offset += columns;
            put_v1(&mut bufs, offset, color.b);
        } else {
            let mut offset = column * 3 * columns + row;
            put(&mut bufs, offset, header, data_len, color.r);
            offset += columns;
            put(&mut bufs, offset, header, data_len, color.g);
            offset += columns;
            put(&mut bufs, offset, header, data_len, color.b);
        }
    }
    bufs
}

fn put(bufs: &mut [[u8; REPORT]], offset: usize, header: usize, data_len: usize, value: u8) {
    let packet = offset / data_len;
    let index = offset % data_len + header + 1;
    if packet < bufs.len() && index < REPORT {
        bufs[packet][index] = value;
    }
}

fn put_v1(bufs: &mut [[u8; REPORT]], offset: usize, value: u8) {
    let packet = offset / 64;
    let index = offset % 64 + 1;
    if packet < bufs.len() && index < REPORT {
        bufs[packet][index] = value;
    }
}

fn wires(keys: &[(u8, u8, u8)]) -> Vec<u8> {
    keys.iter().map(|key| key.0).collect()
}

fn read_info(ctrl: &HidDevice, version2: bool) -> (u8, u8, u8) {
    let len = if version2 { 9 } else { 8 };
    let mut buf = vec![0u8; len];
    buf[0] = if version2 { 0x09 } else { 0x0f };
    let first = ctrl.get_feature_report(&mut buf).unwrap_or(0);
    let _ = ctrl.get_feature_report(&mut buf);
    let layout = if first >= 7 { buf[6] } else { 0 };
    (buf[2] / 100, buf[2] % 100, layout)
}

fn wait_ready(ctrl: &HidDevice, ready_len: u8) {
    let mut buf = vec![0u8; usize::from(ready_len)];
    buf[0] = 0x04;
    for attempt in 0..100 {
        if attempt != 0 {
            thread::sleep(Duration::from_millis(25));
        }
        let _ = ctrl.get_feature_report(&mut buf);
        if buf.get(1) == Some(&1) {
            break;
        }
    }
}

fn open_led(
    api: &HidApi,
    vid: u16,
    pid: u16,
    iface: i32,
    page: u16,
) -> Result<HidDevice, DeviceError> {
    let info = api
        .device_list()
        .find(|device| {
            device.vendor_id() == vid
                && device.product_id() == pid
                && device.interface_number() == iface
                && device.usage_page() == page
        })
        .ok_or_else(|| io("LED interface was not found"))?;
    info.open_device(api).map_err(io)
}

fn send_feature(device: &HidDevice, report: &[u8]) -> Result<(), DeviceError> {
    device.send_feature_report(report).map_err(io)?;
    Ok(())
}

fn write_report(device: &HidDevice, report: &[u8; REPORT]) -> Result<(), DeviceError> {
    if device.write(report).map_err(io)? != report.len() {
        return Err(io("short write"));
    }
    Ok(())
}

fn flush_led(device: &HidDevice) {
    let mut buf = [0u8; REPORT];
    while device.read_timeout(&mut buf, 0).unwrap_or(0) > 0 {}
    let _ = device.read_timeout(&mut buf, 20);
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Roccat Vulcan: {err}"))
}

const KEYS_120_UK: &[(u8, u8, u8)] = &[
    (0x00, 0, 0),
    (0x01, 1, 0),
    (0x02, 2, 0),
    (0x03, 3, 0),
    (0x04, 4, 0),
    (0x05, 5, 0),
    (0x06, 1, 1),
    (0x09, 4, 1),
    (0x0a, 5, 1),
    (0x0b, 0, 2),
    (0x0c, 1, 2),
    (0x07, 2, 2),
    (0x08, 3, 2),
    (0x0f, 4, 2),
    (0x10, 5, 2),
    (0x11, 0, 3),
    (0x12, 1, 3),
    (0x0d, 2, 3),
    (0x0e, 3, 3),
    (0x15, 4, 3),
    (0x17, 0, 4),
    (0x18, 1, 4),
    (0x13, 2, 4),
    (0x14, 3, 4),
    (0x1b, 4, 4),
    (0x1c, 0, 5),
    (0x1d, 1, 5),
    (0x19, 2, 5),
    (0x1a, 3, 5),
    (0x20, 4, 5),
    (0x21, 1, 6),
    (0x1e, 2, 6),
    (0x1f, 3, 6),
    (0x24, 4, 6),
    (0x25, 5, 6),
    (0x30, 0, 7),
    (0x31, 1, 7),
    (0x22, 2, 7),
    (0x23, 3, 7),
    (0x34, 4, 7),
    (0x35, 0, 8),
    (0x36, 1, 8),
    (0x32, 2, 8),
    (0x33, 3, 8),
    (0x39, 4, 8),
    (0x3b, 0, 9),
    (0x3c, 1, 9),
    (0x37, 2, 9),
    (0x38, 3, 9),
    (0x3f, 4, 9),
    (0x41, 0, 10),
    (0x42, 1, 10),
    (0x3d, 2, 10),
    (0x3e, 3, 10),
    (0x45, 4, 10),
    (0x46, 5, 10),
    (0x4e, 0, 11),
    (0x48, 1, 11),
    (0x43, 2, 11),
    (0x44, 3, 11),
    (0x4b, 4, 11),
    (0x4c, 5, 11),
    (0x54, 0, 12),
    (0x4f, 1, 12),
    (0x49, 2, 12),
    (0x4a, 3, 12),
    (0x53, 5, 12),
    (0x55, 0, 13),
    (0x57, 1, 13),
    (0x50, 2, 13),
    (0x60, 3, 13),
    (0x52, 4, 13),
    (0x56, 0, 14),
    (0x58, 3, 14),
    (0x59, 5, 14),
    (0x63, 0, 16),
    (0x64, 1, 16),
    (0x65, 2, 16),
    (0x66, 5, 16),
    (0x67, 0, 17),
    (0x68, 1, 17),
    (0x69, 2, 17),
    (0x6a, 4, 17),
    (0x6b, 5, 17),
    (0x6c, 0, 18),
    (0x6d, 1, 18),
    (0x6e, 2, 18),
    (0x6f, 5, 18),
    (0x71, 1, 20),
    (0x72, 2, 20),
    (0x73, 3, 20),
    (0x74, 4, 20),
    (0x75, 5, 20),
    (0x77, 1, 21),
    (0x78, 2, 21),
    (0x79, 3, 21),
    (0x7a, 4, 21),
    (0x7c, 1, 22),
    (0x7d, 2, 22),
    (0x7e, 3, 22),
    (0x7f, 4, 22),
    (0x80, 5, 22),
    (0x81, 1, 23),
    (0x82, 2, 23),
    (0x83, 4, 23),
];
const KEYS_120_US: &[(u8, u8, u8)] = &[
    (0x00, 0, 0),
    (0x01, 1, 0),
    (0x02, 2, 0),
    (0x03, 3, 0),
    (0x04, 4, 0),
    (0x05, 5, 0),
    (0x06, 1, 1),
    (0x0a, 5, 1),
    (0x0b, 0, 2),
    (0x0c, 1, 2),
    (0x07, 2, 2),
    (0x08, 3, 2),
    (0x0f, 4, 2),
    (0x10, 5, 2),
    (0x11, 0, 3),
    (0x12, 1, 3),
    (0x0d, 2, 3),
    (0x0e, 3, 3),
    (0x15, 4, 3),
    (0x17, 0, 4),
    (0x18, 1, 4),
    (0x13, 2, 4),
    (0x14, 3, 4),
    (0x1b, 4, 4),
    (0x1c, 0, 5),
    (0x1d, 1, 5),
    (0x19, 2, 5),
    (0x1a, 3, 5),
    (0x20, 4, 5),
    (0x21, 1, 6),
    (0x1e, 2, 6),
    (0x1f, 3, 6),
    (0x24, 4, 6),
    (0x25, 5, 6),
    (0x30, 0, 7),
    (0x31, 1, 7),
    (0x22, 2, 7),
    (0x23, 3, 7),
    (0x34, 4, 7),
    (0x35, 0, 8),
    (0x36, 1, 8),
    (0x32, 2, 8),
    (0x33, 3, 8),
    (0x39, 4, 8),
    (0x3b, 0, 9),
    (0x3c, 1, 9),
    (0x37, 2, 9),
    (0x38, 3, 9),
    (0x3f, 4, 9),
    (0x41, 0, 10),
    (0x42, 1, 10),
    (0x3d, 2, 10),
    (0x3e, 3, 10),
    (0x45, 4, 10),
    (0x46, 5, 10),
    (0x4e, 0, 11),
    (0x48, 1, 11),
    (0x43, 2, 11),
    (0x44, 3, 11),
    (0x4b, 4, 11),
    (0x4c, 5, 11),
    (0x54, 0, 12),
    (0x4f, 1, 12),
    (0x49, 2, 12),
    (0x4a, 3, 12),
    (0x53, 5, 12),
    (0x55, 0, 13),
    (0x57, 1, 13),
    (0x50, 2, 13),
    (0x52, 4, 13),
    (0x56, 0, 14),
    (0x51, 2, 14),
    (0x58, 3, 14),
    (0x59, 5, 14),
    (0x63, 0, 16),
    (0x64, 1, 16),
    (0x65, 2, 16),
    (0x66, 5, 16),
    (0x67, 0, 17),
    (0x68, 1, 17),
    (0x69, 2, 17),
    (0x6a, 4, 17),
    (0x6b, 5, 17),
    (0x6c, 0, 18),
    (0x6d, 1, 18),
    (0x6e, 2, 18),
    (0x6f, 5, 18),
    (0x71, 1, 20),
    (0x72, 2, 20),
    (0x73, 3, 20),
    (0x74, 4, 20),
    (0x75, 5, 20),
    (0x77, 1, 21),
    (0x78, 2, 21),
    (0x79, 3, 21),
    (0x7a, 4, 21),
    (0x7c, 1, 22),
    (0x7d, 2, 22),
    (0x7e, 3, 22),
    (0x7f, 4, 22),
    (0x80, 5, 22),
    (0x81, 1, 23),
    (0x82, 2, 23),
    (0x83, 4, 23),
];
const KEYS_PYRO_UK: &[(u8, u8, u8)] = &[
    (0x02, 0, 0),
    (0x03, 1, 0),
    (0x04, 2, 0),
    (0x05, 3, 0),
    (0x00, 4, 0),
    (0x01, 5, 0),
    (0x08, 1, 1),
    (0x06, 4, 1),
    (0x07, 5, 1),
    (0x0d, 0, 2),
    (0x0e, 1, 2),
    (0x09, 2, 2),
    (0x0a, 3, 2),
    (0x0b, 4, 2),
    (0x0c, 5, 2),
    (0x14, 0, 3),
    (0x15, 1, 3),
    (0x0f, 2, 3),
    (0x10, 3, 3),
    (0x11, 4, 3),
    (0x19, 0, 4),
    (0x1a, 1, 4),
    (0x16, 2, 4),
    (0x17, 3, 4),
    (0x18, 4, 4),
    (0x1e, 0, 5),
    (0x1f, 1, 5),
    (0x1b, 2, 5),
    (0x1c, 3, 5),
    (0x1d, 4, 5),
    (0x24, 1, 6),
    (0x20, 2, 6),
    (0x21, 3, 6),
    (0x22, 4, 6),
    (0x23, 5, 6),
    (0x28, 0, 7),
    (0x29, 1, 7),
    (0x25, 2, 7),
    (0x26, 3, 7),
    (0x27, 4, 7),
    (0x2f, 0, 8),
    (0x30, 1, 8),
    (0x2a, 2, 8),
    (0x2b, 3, 8),
    (0x2c, 4, 8),
    (0x35, 0, 9),
    (0x36, 1, 9),
    (0x31, 2, 9),
    (0x32, 3, 9),
    (0x33, 4, 9),
    (0x3b, 0, 10),
    (0x3c, 1, 10),
    (0x37, 2, 10),
    (0x38, 3, 10),
    (0x39, 4, 10),
    (0x3a, 5, 10),
    (0x41, 0, 11),
    (0x42, 1, 11),
    (0x3d, 2, 11),
    (0x3e, 3, 11),
    (0x3f, 4, 11),
    (0x40, 5, 11),
    (0x47, 0, 12),
    (0x48, 1, 12),
    (0x43, 2, 12),
    (0x44, 3, 12),
    (0x46, 5, 12),
    (0x4d, 0, 13),
    (0x50, 1, 13),
    (0x49, 2, 13),
    (0x4a, 3, 13),
    (0x4b, 4, 13),
    (0x4f, 0, 14),
    (0x52, 3, 14),
    (0x4c, 5, 14),
    (0x53, 0, 16),
    (0x54, 1, 16),
    (0x55, 2, 16),
    (0x56, 5, 16),
    (0x57, 0, 17),
    (0x58, 1, 17),
    (0x59, 2, 17),
    (0x5a, 4, 17),
    (0x5b, 5, 17),
    (0x5c, 0, 18),
    (0x5d, 1, 18),
    (0x5e, 2, 18),
    (0x5f, 5, 18),
    (0x61, 1, 20),
    (0x62, 2, 20),
    (0x63, 3, 20),
    (0x64, 4, 20),
    (0x65, 5, 20),
    (0x67, 1, 21),
    (0x68, 2, 21),
    (0x69, 3, 21),
    (0x6a, 4, 21),
    (0x6c, 1, 22),
    (0x6d, 2, 22),
    (0x6e, 3, 22),
    (0x6f, 4, 22),
    (0x70, 5, 22),
    (0x72, 1, 23),
    (0x73, 2, 23),
    (0x75, 4, 23),
];
const KEYS_PYRO_US: &[(u8, u8, u8)] = &[
    (0x02, 0, 0),
    (0x03, 1, 0),
    (0x04, 2, 0),
    (0x05, 3, 0),
    (0x00, 4, 0),
    (0x01, 5, 0),
    (0x08, 1, 1),
    (0x07, 5, 1),
    (0x0d, 0, 2),
    (0x0e, 1, 2),
    (0x09, 2, 2),
    (0x0a, 3, 2),
    (0x0b, 4, 2),
    (0x0c, 5, 2),
    (0x14, 0, 3),
    (0x15, 1, 3),
    (0x0f, 2, 3),
    (0x10, 3, 3),
    (0x11, 4, 3),
    (0x19, 0, 4),
    (0x1a, 1, 4),
    (0x16, 2, 4),
    (0x17, 3, 4),
    (0x18, 4, 4),
    (0x1e, 0, 5),
    (0x1f, 1, 5),
    (0x1b, 2, 5),
    (0x1c, 3, 5),
    (0x1d, 4, 5),
    (0x24, 1, 6),
    (0x20, 2, 6),
    (0x21, 3, 6),
    (0x22, 4, 6),
    (0x23, 5, 6),
    (0x28, 0, 7),
    (0x29, 1, 7),
    (0x25, 2, 7),
    (0x26, 3, 7),
    (0x27, 4, 7),
    (0x2f, 0, 8),
    (0x30, 1, 8),
    (0x2a, 2, 8),
    (0x2b, 3, 8),
    (0x2c, 4, 8),
    (0x35, 0, 9),
    (0x36, 1, 9),
    (0x31, 2, 9),
    (0x32, 3, 9),
    (0x33, 4, 9),
    (0x3b, 0, 10),
    (0x3c, 1, 10),
    (0x37, 2, 10),
    (0x38, 3, 10),
    (0x39, 4, 10),
    (0x3a, 5, 10),
    (0x41, 0, 11),
    (0x42, 1, 11),
    (0x3d, 2, 11),
    (0x3e, 3, 11),
    (0x3f, 4, 11),
    (0x40, 5, 11),
    (0x47, 0, 12),
    (0x48, 1, 12),
    (0x43, 2, 12),
    (0x44, 3, 12),
    (0x46, 5, 12),
    (0x4d, 0, 13),
    (0x50, 1, 13),
    (0x49, 2, 13),
    (0x4b, 4, 13),
    (0x4f, 0, 14),
    (0x51, 2, 14),
    (0x52, 3, 14),
    (0x4c, 5, 14),
    (0x53, 0, 16),
    (0x54, 1, 16),
    (0x55, 2, 16),
    (0x56, 5, 16),
    (0x57, 0, 17),
    (0x58, 1, 17),
    (0x59, 2, 17),
    (0x5a, 4, 17),
    (0x5b, 5, 17),
    (0x5c, 0, 18),
    (0x5d, 1, 18),
    (0x5e, 2, 18),
    (0x5f, 5, 18),
    (0x61, 1, 20),
    (0x62, 2, 20),
    (0x63, 3, 20),
    (0x64, 4, 20),
    (0x65, 5, 20),
    (0x67, 1, 21),
    (0x68, 2, 21),
    (0x69, 3, 21),
    (0x6a, 4, 21),
    (0x6c, 1, 22),
    (0x6d, 2, 22),
    (0x6e, 3, 22),
    (0x6f, 4, 22),
    (0x70, 5, 22),
    (0x72, 1, 23),
    (0x73, 2, 23),
    (0x75, 4, 23),
];
const KEYS_II_UK: &[(u8, u8, u8)] = &[
    (0x02, 0, 0),
    (0x03, 1, 0),
    (0x04, 2, 0),
    (0x05, 3, 0),
    (0x00, 4, 0),
    (0x01, 5, 0),
    (0x08, 1, 1),
    (0x06, 4, 1),
    (0x07, 5, 1),
    (0x0d, 0, 2),
    (0x0e, 1, 2),
    (0x09, 2, 2),
    (0x0a, 3, 2),
    (0x0b, 4, 2),
    (0x0c, 5, 2),
    (0x14, 0, 3),
    (0x15, 1, 3),
    (0x0f, 2, 3),
    (0x10, 3, 3),
    (0x11, 4, 3),
    (0x19, 0, 4),
    (0x1a, 1, 4),
    (0x16, 2, 4),
    (0x17, 3, 4),
    (0x18, 4, 4),
    (0x1e, 0, 5),
    (0x1f, 1, 5),
    (0x1b, 2, 5),
    (0x1c, 3, 5),
    (0x1d, 4, 5),
    (0x24, 1, 6),
    (0x20, 2, 6),
    (0x21, 3, 6),
    (0x22, 4, 6),
    (0x23, 5, 6),
    (0x28, 0, 7),
    (0x29, 1, 7),
    (0x25, 2, 7),
    (0x26, 3, 7),
    (0x27, 4, 7),
    (0x2f, 0, 8),
    (0x30, 1, 8),
    (0x2a, 2, 8),
    (0x2b, 3, 8),
    (0x2c, 4, 8),
    (0x35, 0, 9),
    (0x36, 1, 9),
    (0x31, 2, 9),
    (0x32, 3, 9),
    (0x33, 4, 9),
    (0x3b, 0, 10),
    (0x3c, 1, 10),
    (0x37, 2, 10),
    (0x38, 3, 10),
    (0x39, 4, 10),
    (0x3a, 5, 10),
    (0x41, 0, 11),
    (0x42, 1, 11),
    (0x3d, 2, 11),
    (0x3e, 3, 11),
    (0x3f, 4, 11),
    (0x40, 5, 11),
    (0x47, 0, 12),
    (0x48, 1, 12),
    (0x43, 2, 12),
    (0x44, 3, 12),
    (0x46, 5, 12),
    (0x4d, 0, 13),
    (0x50, 1, 13),
    (0x49, 2, 13),
    (0x4a, 3, 13),
    (0x4b, 4, 13),
    (0x4f, 0, 14),
    (0x52, 3, 14),
    (0x4c, 5, 14),
    (0x53, 0, 16),
    (0x54, 1, 16),
    (0x55, 2, 16),
    (0x56, 5, 16),
    (0x57, 0, 17),
    (0x58, 1, 17),
    (0x59, 2, 17),
    (0x5a, 4, 17),
    (0x5b, 5, 17),
    (0x5c, 0, 18),
    (0x5d, 1, 18),
    (0x5e, 2, 18),
    (0x5f, 5, 18),
    (0x61, 1, 20),
    (0x62, 2, 20),
    (0x63, 3, 20),
    (0x64, 4, 20),
    (0x65, 5, 20),
    (0x67, 1, 21),
    (0x68, 2, 21),
    (0x69, 3, 21),
    (0x6a, 4, 21),
    (0x6c, 1, 22),
    (0x6d, 2, 22),
    (0x6e, 3, 22),
    (0x6f, 4, 22),
    (0x70, 5, 22),
    (0x72, 1, 23),
    (0x73, 2, 23),
    (0x75, 4, 23),
    (0x76, 0, 20),
    (0x78, 0, 21),
    (0x79, 0, 22),
];
const KEYS_MAX_US: &[(u8, u8, u8)] = &[
    (0x02, 0, 0),
    (0x03, 1, 0),
    (0x04, 2, 0),
    (0x05, 3, 0),
    (0x00, 4, 0),
    (0x01, 5, 0),
    (0x08, 1, 1),
    (0x06, 6, 0),
    (0x07, 5, 1),
    (0x0d, 0, 2),
    (0x0e, 1, 2),
    (0x09, 2, 2),
    (0x0a, 3, 2),
    (0x0b, 4, 2),
    (0x0c, 5, 2),
    (0x14, 0, 3),
    (0x15, 1, 3),
    (0x0f, 2, 3),
    (0x10, 3, 3),
    (0x11, 4, 3),
    (0x19, 0, 4),
    (0x1a, 1, 4),
    (0x16, 2, 4),
    (0x17, 3, 4),
    (0x18, 4, 4),
    (0x1f, 0, 5),
    (0x1e, 1, 5),
    (0x1b, 2, 5),
    (0x1c, 3, 5),
    (0x21, 4, 5),
    (0x24, 1, 6),
    (0x20, 2, 6),
    (0x1d, 3, 6),
    (0x22, 4, 6),
    (0x28, 5, 6),
    (0x23, 0, 7),
    (0x29, 1, 7),
    (0x25, 2, 7),
    (0x26, 3, 7),
    (0x27, 4, 7),
    (0x2f, 0, 8),
    (0x30, 1, 8),
    (0x3d, 2, 8),
    (0x2b, 3, 8),
    (0x2c, 4, 8),
    (0x35, 0, 9),
    (0x36, 1, 9),
    (0x31, 2, 9),
    (0x32, 3, 9),
    (0x33, 4, 9),
    (0x3b, 0, 10),
    (0x3c, 1, 10),
    (0x37, 2, 10),
    (0x38, 3, 10),
    (0x39, 4, 10),
    (0x3a, 5, 10),
    (0x41, 0, 11),
    (0x42, 1, 11),
    (0x2a, 2, 11),
    (0x3e, 3, 11),
    (0x3f, 4, 11),
    (0x40, 5, 11),
    (0x47, 0, 12),
    (0x48, 1, 12),
    (0x43, 2, 12),
    (0x44, 3, 12),
    (0x46, 5, 12),
    (0x4d, 0, 13),
    (0x50, 1, 13),
    (0x49, 2, 13),
    (0x51, 2, 14),
    (0x4b, 4, 12),
    (0x4f, 0, 14),
    (0x52, 3, 13),
    (0x4c, 5, 13),
    (0x53, 0, 16),
    (0x54, 1, 16),
    (0x55, 2, 16),
    (0x56, 5, 16),
    (0x57, 0, 17),
    (0x58, 1, 17),
    (0x59, 2, 17),
    (0x5a, 4, 17),
    (0x5b, 5, 17),
    (0x5c, 0, 18),
    (0x5d, 1, 18),
    (0x5e, 2, 18),
    (0x5f, 5, 18),
    (0x60, 1, 20),
    (0x61, 2, 20),
    (0x62, 3, 20),
    (0x6c, 4, 20),
    (0x64, 5, 20),
    (0x65, 1, 21),
    (0x66, 2, 21),
    (0x67, 3, 21),
    (0x68, 4, 21),
    (0x69, 1, 22),
    (0x6a, 2, 22),
    (0x6b, 3, 22),
    (0x63, 4, 22),
    (0x6d, 5, 22),
    (0x6e, 1, 23),
    (0x6f, 2, 23),
    (0x71, 4, 23),
    (0x72, 0, 20),
    (0x73, 0, 21),
    (0x74, 0, 22),
    (0x89, 6, 1),
    (0x7b, 6, 2),
    (0x81, 6, 3),
    (0x87, 6, 4),
    (0x8d, 6, 5),
    (0x76, 6, 6),
    (0x7c, 6, 7),
    (0x82, 6, 8),
    (0x88, 6, 9),
    (0x8e, 6, 10),
    (0x7a, 6, 11),
    (0x80, 6, 12),
    (0x86, 6, 13),
    (0x8c, 6, 14),
    (0x92, 6, 15),
    (0x75, 6, 16),
    (0x7e, 6, 17),
    (0x84, 6, 18),
    (0x8b, 6, 19),
    (0x78, 6, 20),
    (0x90, 6, 21),
    (0x8a, 6, 22),
    (0x7d, 6, 23),
    (0x83, 6, 24),
    (0x96, 6, 25),
    (0xad, 6, 26),
    (0xa7, 6, 27),
    (0xa1, 6, 28),
    (0x9b, 6, 29),
    (0x95, 6, 30),
    (0xac, 6, 31),
    (0xa6, 6, 32),
    (0xa0, 6, 33),
    (0x9a, 6, 34),
    (0x94, 6, 35),
    (0xab, 6, 36),
    (0xa5, 6, 37),
    (0x9f, 6, 38),
    (0x99, 6, 39),
    (0x93, 6, 40),
];
const KEYS_MAX_JP: &[(u8, u8, u8)] = &[
    (0x02, 0, 0),
    (0x03, 1, 0),
    (0x04, 2, 0),
    (0x05, 3, 0),
    (0x00, 4, 0),
    (0x01, 5, 0),
    (0x08, 1, 1),
    (0x0d, 0, 2),
    (0x0e, 1, 2),
    (0x09, 2, 2),
    (0x0a, 3, 2),
    (0x0b, 4, 2),
    (0x07, 5, 2),
    (0x14, 0, 3),
    (0x15, 1, 3),
    (0x0f, 2, 3),
    (0x10, 3, 3),
    (0x11, 4, 3),
    (0x0c, 5, 3),
    (0x19, 0, 4),
    (0x1a, 1, 4),
    (0x16, 2, 4),
    (0x17, 3, 4),
    (0x18, 4, 4),
    (0x12, 5, 4),
    (0x1f, 0, 5),
    (0x1e, 1, 5),
    (0x1b, 2, 5),
    (0x1c, 3, 5),
    (0x21, 4, 5),
    (0x24, 1, 6),
    (0x20, 2, 6),
    (0x1d, 3, 6),
    (0x22, 4, 6),
    (0x28, 5, 6),
    (0x23, 0, 7),
    (0x29, 1, 7),
    (0x25, 2, 7),
    (0x26, 3, 7),
    (0x27, 4, 7),
    (0x2f, 0, 8),
    (0x30, 1, 8),
    (0x3d, 2, 8),
    (0x2b, 3, 8),
    (0x2c, 4, 8),
    (0x35, 0, 9),
    (0x36, 1, 9),
    (0x31, 2, 9),
    (0x32, 3, 9),
    (0x33, 4, 9),
    (0x2d, 5, 9),
    (0x3b, 0, 10),
    (0x3c, 1, 10),
    (0x37, 2, 10),
    (0x38, 3, 10),
    (0x39, 4, 10),
    (0x34, 5, 10),
    (0x41, 0, 11),
    (0x42, 1, 11),
    (0x2a, 2, 11),
    (0x3e, 3, 11),
    (0x3f, 4, 11),
    (0x40, 5, 11),
    (0x47, 0, 12),
    (0x48, 1, 12),
    (0x43, 2, 12),
    (0x44, 3, 12),
    (0x45, 4, 12),
    (0x46, 5, 12),
    (0x4d, 0, 13),
    (0x4e, 1, 13),
    (0x49, 2, 13),
    (0x4a, 3, 13),
    (0x4f, 0, 14),
    (0x50, 1, 14),
    (0x52, 2, 14),
    (0x4b, 4, 14),
    (0x4c, 5, 14),
    (0x53, 0, 16),
    (0x54, 1, 16),
    (0x55, 2, 16),
    (0x56, 5, 16),
    (0x57, 0, 17),
    (0x58, 1, 17),
    (0x59, 2, 17),
    (0x5a, 4, 17),
    (0x5b, 5, 17),
    (0x5c, 0, 18),
    (0x5d, 1, 18),
    (0x5e, 2, 18),
    (0x5f, 5, 18),
    (0x60, 1, 20),
    (0x61, 2, 20),
    (0x62, 3, 20),
    (0x6c, 4, 20),
    (0x64, 5, 20),
    (0x65, 1, 21),
    (0x66, 2, 21),
    (0x67, 3, 21),
    (0x68, 4, 21),
    (0x69, 1, 22),
    (0x6a, 2, 22),
    (0x6b, 3, 22),
    (0x63, 4, 22),
    (0x6d, 5, 22),
    (0x6e, 1, 23),
    (0x6f, 2, 23),
    (0x71, 4, 23),
    (0x72, 0, 20),
    (0x73, 0, 21),
    (0x74, 0, 22),
    (0x89, 6, 0),
    (0x7b, 6, 1),
    (0x81, 6, 2),
    (0x87, 6, 3),
    (0x8d, 6, 4),
    (0x76, 6, 5),
    (0x7c, 6, 6),
    (0x82, 6, 7),
    (0x88, 6, 8),
    (0x8e, 6, 9),
    (0x7a, 6, 10),
    (0x80, 6, 11),
    (0x86, 6, 12),
    (0x8c, 6, 13),
    (0x92, 6, 14),
    (0x75, 6, 15),
    (0x7e, 6, 16),
    (0x84, 6, 17),
    (0x8b, 6, 18),
    (0x78, 6, 19),
    (0x90, 6, 20),
    (0x8a, 6, 21),
    (0x7d, 6, 22),
    (0x83, 6, 23),
    (0x96, 6, 24),
    (0xad, 6, 25),
    (0xa7, 6, 26),
    (0xa1, 6, 27),
    (0x9b, 6, 28),
    (0x95, 6, 29),
    (0xac, 6, 30),
    (0xa6, 6, 31),
    (0xa0, 6, 32),
    (0x9a, 6, 33),
    (0x94, 6, 34),
    (0xab, 6, 35),
    (0xa5, 6, 36),
    (0x9f, 6, 37),
    (0x99, 6, 38),
    (0x93, 6, 39),
];
const KEYS_TKL_UK: &[(u8, u8, u8)] = &[
    (0x02, 0, 0),
    (0x03, 1, 0),
    (0x04, 2, 0),
    (0x05, 3, 0),
    (0x00, 4, 0),
    (0x01, 5, 0),
    (0x08, 1, 1),
    (0x06, 4, 1),
    (0x07, 5, 1),
    (0x0d, 0, 2),
    (0x0e, 1, 2),
    (0x09, 2, 2),
    (0x0a, 3, 2),
    (0x0b, 4, 2),
    (0x0c, 5, 2),
    (0x14, 0, 3),
    (0x15, 1, 3),
    (0x0f, 2, 3),
    (0x10, 3, 3),
    (0x11, 4, 3),
    (0x19, 0, 4),
    (0x1a, 1, 4),
    (0x16, 2, 4),
    (0x17, 3, 4),
    (0x18, 4, 4),
    (0x1e, 0, 5),
    (0x1f, 1, 5),
    (0x1b, 2, 5),
    (0x1c, 3, 5),
    (0x1d, 4, 5),
    (0x24, 1, 6),
    (0x20, 2, 6),
    (0x21, 3, 6),
    (0x22, 4, 6),
    (0x23, 5, 6),
    (0x28, 0, 7),
    (0x29, 1, 7),
    (0x25, 2, 7),
    (0x26, 3, 7),
    (0x27, 4, 7),
    (0x2f, 0, 8),
    (0x30, 1, 8),
    (0x2a, 2, 8),
    (0x2b, 3, 8),
    (0x2c, 4, 8),
    (0x35, 0, 9),
    (0x36, 1, 9),
    (0x31, 2, 9),
    (0x32, 3, 9),
    (0x33, 4, 9),
    (0x3b, 0, 10),
    (0x3c, 1, 10),
    (0x37, 2, 10),
    (0x38, 3, 10),
    (0x39, 4, 10),
    (0x3a, 5, 10),
    (0x41, 0, 11),
    (0x42, 1, 11),
    (0x3d, 2, 11),
    (0x3e, 3, 11),
    (0x3f, 4, 11),
    (0x40, 5, 11),
    (0x47, 0, 12),
    (0x48, 1, 12),
    (0x43, 2, 12),
    (0x44, 3, 12),
    (0x46, 5, 12),
    (0x4d, 0, 13),
    (0x50, 1, 13),
    (0x49, 2, 13),
    (0x4a, 3, 13),
    (0x4b, 4, 13),
    (0x4f, 0, 14),
    (0x52, 3, 14),
    (0x4c, 5, 14),
    (0x5c, 0, 16),
    (0x54, 1, 16),
    (0x55, 2, 16),
    (0x56, 5, 16),
    (0x58, 1, 17),
    (0x59, 2, 17),
    (0x5a, 4, 17),
    (0x5b, 5, 17),
    (0x5d, 1, 18),
    (0x5e, 2, 18),
    (0x5f, 5, 18),
];
const KEYS_TKL_US: &[(u8, u8, u8)] = &[
    (0x02, 0, 0),
    (0x03, 1, 0),
    (0x04, 2, 0),
    (0x05, 3, 0),
    (0x00, 4, 0),
    (0x01, 5, 0),
    (0x08, 1, 1),
    (0x07, 5, 1),
    (0x0d, 0, 2),
    (0x0e, 1, 2),
    (0x09, 2, 2),
    (0x0a, 3, 2),
    (0x0b, 4, 2),
    (0x0c, 5, 2),
    (0x14, 0, 3),
    (0x15, 1, 3),
    (0x0f, 2, 3),
    (0x10, 3, 3),
    (0x11, 4, 3),
    (0x19, 0, 4),
    (0x1a, 1, 4),
    (0x16, 2, 4),
    (0x17, 3, 4),
    (0x18, 4, 4),
    (0x1e, 0, 5),
    (0x1f, 1, 5),
    (0x1b, 2, 5),
    (0x1c, 3, 5),
    (0x1d, 4, 5),
    (0x24, 1, 6),
    (0x20, 2, 6),
    (0x21, 3, 6),
    (0x22, 4, 6),
    (0x23, 5, 6),
    (0x28, 0, 7),
    (0x29, 1, 7),
    (0x25, 2, 7),
    (0x26, 3, 7),
    (0x27, 4, 7),
    (0x2f, 0, 8),
    (0x30, 1, 8),
    (0x2a, 2, 8),
    (0x2b, 3, 8),
    (0x2c, 4, 8),
    (0x35, 0, 9),
    (0x36, 1, 9),
    (0x31, 2, 9),
    (0x32, 3, 9),
    (0x33, 4, 9),
    (0x3b, 0, 10),
    (0x3c, 1, 10),
    (0x37, 2, 10),
    (0x38, 3, 10),
    (0x39, 4, 10),
    (0x3a, 5, 10),
    (0x41, 0, 11),
    (0x42, 1, 11),
    (0x3d, 2, 11),
    (0x3e, 3, 11),
    (0x3f, 4, 11),
    (0x40, 5, 11),
    (0x47, 0, 12),
    (0x48, 1, 12),
    (0x43, 2, 12),
    (0x44, 3, 12),
    (0x46, 5, 12),
    (0x4d, 0, 13),
    (0x50, 1, 13),
    (0x49, 2, 13),
    (0x4b, 4, 13),
    (0x4f, 0, 14),
    (0x51, 2, 14),
    (0x52, 3, 14),
    (0x4c, 5, 14),
    (0x5c, 0, 16),
    (0x54, 1, 16),
    (0x55, 2, 16),
    (0x56, 5, 16),
    (0x58, 1, 17),
    (0x59, 2, 17),
    (0x5a, 4, 17),
    (0x5b, 5, 17),
    (0x5d, 1, 18),
    (0x5e, 2, 18),
    (0x5f, 5, 18),
];
const KEYS_TB_UK: &[(u8, u8, u8)] = &[
    (0x00, 0, 0),
    (0x01, 0, 2),
    (0x02, 0, 3),
    (0x03, 0, 4),
    (0x04, 0, 5),
    (0x05, 0, 7),
    (0x06, 0, 8),
    (0x07, 0, 9),
    (0x08, 0, 10),
    (0x09, 0, 11),
    (0x0a, 0, 12),
    (0x0b, 0, 13),
    (0x0c, 0, 14),
    (0x0d, 1, 0),
    (0x0e, 1, 1),
    (0x0f, 1, 2),
    (0x10, 1, 3),
    (0x11, 1, 4),
    (0x12, 1, 5),
    (0x13, 1, 6),
    (0x14, 1, 7),
    (0x15, 1, 8),
    (0x16, 1, 9),
    (0x17, 1, 10),
    (0x18, 1, 11),
    (0x19, 1, 12),
    (0x1b, 1, 13),
    (0x1c, 2, 0),
    (0x1d, 2, 2),
    (0x1e, 2, 3),
    (0x1f, 2, 4),
    (0x20, 2, 5),
    (0x21, 2, 6),
    (0x22, 2, 7),
    (0x23, 2, 8),
    (0x24, 2, 9),
    (0x25, 2, 10),
    (0x26, 2, 11),
    (0x27, 2, 12),
    (0x28, 2, 13),
    (0x2a, 3, 0),
    (0x2b, 3, 2),
    (0x2c, 3, 3),
    (0x2d, 3, 4),
    (0x2e, 3, 5),
    (0x2f, 3, 6),
    (0x30, 3, 7),
    (0x31, 3, 8),
    (0x32, 3, 9),
    (0x33, 3, 10),
    (0x34, 3, 11),
    (0x35, 3, 12),
    (0x36, 3, 13),
    (0x37, 3, 14),
    (0x38, 4, 0),
    (0x39, 4, 1),
    (0x3a, 4, 2),
    (0x3b, 4, 3),
    (0x3c, 4, 4),
    (0x3d, 4, 5),
    (0x3e, 4, 6),
    (0x3f, 4, 7),
    (0x40, 4, 8),
    (0x41, 4, 9),
    (0x42, 4, 10),
    (0x43, 4, 11),
    (0x45, 4, 13),
    (0x46, 5, 0),
    (0x47, 5, 1),
    (0x48, 5, 2),
    (0x4a, 5, 6),
    (0x4d, 5, 11),
    (0x4e, 5, 12),
    (0x4f, 5, 13),
    (0x50, 5, 14),
    (0x51, 4, 17),
    (0x52, 5, 16),
    (0x53, 5, 17),
    (0x54, 5, 18),
    (0x5a, 1, 16),
    (0x59, 1, 17),
    (0x58, 1, 18),
    (0x55, 2, 16),
    (0x56, 2, 17),
    (0x57, 2, 18),
];
const KEYS_MINI_UK: &[(u8, u8, u8)] = &[
    (0x00, 0, 0),
    (0x01, 1, 0),
    (0x02, 2, 0),
    (0x03, 3, 0),
    (0x04, 4, 0),
    (0x05, 3, 1),
    (0x06, 0, 1),
    (0x07, 1, 1),
    (0x08, 2, 1),
    (0x09, 3, 2),
    (0x0a, 4, 1),
    (0x0b, 4, 2),
    (0x0c, 0, 2),
    (0x0d, 0, 3),
    (0x0e, 1, 2),
    (0x0f, 2, 2),
    (0x10, 3, 3),
    (0x11, 0, 4),
    (0x12, 1, 3),
    (0x13, 1, 4),
    (0x14, 2, 3),
    (0x15, 3, 4),
    (0x16, 0, 5),
    (0x17, 1, 5),
    (0x18, 2, 4),
    (0x19, 2, 5),
    (0x1a, 3, 5),
    (0x1b, 3, 6),
    (0x1c, 0, 6),
    (0x1d, 0, 7),
    (0x1e, 1, 6),
    (0x1f, 2, 6),
    (0x20, 3, 7),
    (0x21, 4, 5),
    (0x22, 0, 8),
    (0x23, 1, 8),
    (0x24, 1, 7),
    (0x25, 2, 7),
    (0x26, 3, 8),
    (0x27, 0, 9),
    (0x28, 1, 9),
    (0x29, 2, 8),
    (0x2a, 3, 9),
    (0x2b, 0, 10),
    (0x2c, 1, 10),
    (0x2d, 2, 9),
    (0x2e, 2, 10),
    (0x2f, 3, 10),
    (0x30, 4, 9),
    (0x31, 0, 11),
    (0x32, 1, 11),
    (0x33, 2, 11),
    (0x34, 3, 11),
    (0x35, 4, 10),
    (0x36, 4, 11),
    (0x37, 0, 12),
    (0x38, 1, 12),
    (0x39, 2, 12),
    (0x3a, 3, 12),
    (0x3b, 4, 12),
    (0x3c, 0, 13),
    (0x3d, 1, 13),
    (0x3e, 3, 13),
    (0x3f, 4, 13),
    (0x40, 0, 14),
    (0x41, 1, 14),
    (0x42, 2, 14),
    (0x43, 3, 14),
    (0x44, 4, 14),
];
const KEYS_MINI_US: &[(u8, u8, u8)] = &[
    (0x00, 0, 0),
    (0x01, 1, 0),
    (0x02, 2, 0),
    (0x03, 3, 0),
    (0x04, 4, 0),
    (0x05, 3, 1),
    (0x06, 0, 1),
    (0x07, 1, 1),
    (0x08, 2, 1),
    (0x09, 3, 2),
    (0x0a, 4, 1),
    (0x0b, 4, 2),
    (0x0c, 0, 2),
    (0x0d, 0, 3),
    (0x0e, 1, 2),
    (0x0f, 2, 2),
    (0x10, 3, 3),
    (0x11, 0, 4),
    (0x12, 1, 3),
    (0x13, 1, 4),
    (0x14, 2, 3),
    (0x15, 3, 4),
    (0x16, 0, 5),
    (0x17, 1, 5),
    (0x18, 2, 4),
    (0x19, 2, 5),
    (0x1a, 3, 5),
    (0x1b, 3, 6),
    (0x1c, 0, 6),
    (0x1d, 0, 7),
    (0x1e, 1, 6),
    (0x1f, 2, 6),
    (0x20, 3, 7),
    (0x21, 4, 5),
    (0x22, 0, 8),
    (0x23, 1, 8),
    (0x24, 1, 7),
    (0x25, 2, 7),
    (0x26, 3, 8),
    (0x27, 0, 9),
    (0x28, 1, 9),
    (0x29, 2, 8),
    (0x2a, 3, 9),
    (0x2b, 0, 10),
    (0x2c, 1, 10),
    (0x2d, 2, 9),
    (0x2e, 2, 10),
    (0x2f, 3, 10),
    (0x30, 4, 9),
    (0x31, 0, 11),
    (0x32, 1, 11),
    (0x33, 2, 11),
    (0x34, 3, 11),
    (0x35, 4, 10),
    (0x36, 4, 11),
    (0x37, 0, 12),
    (0x38, 1, 12),
    (0x39, 2, 12),
    (0x3a, 3, 12),
    (0x3b, 4, 12),
    (0x3c, 0, 13),
    (0x3d, 1, 13),
    (0x3e, 3, 13),
    (0x3f, 4, 13),
    (0x40, 0, 14),
    (0x41, 1, 14),
    (0x42, 2, 14),
    (0x43, 3, 14),
    (0x44, 4, 14),
];
const KEYS_MAGMA: &[(u8, u8, u8)] = &[
    (0x00, 0, 0),
    (0x01, 0, 1),
    (0x02, 0, 2),
    (0x03, 0, 3),
    (0x04, 0, 4),
];

type KeyMap = &'static [(u8, u8, u8)];

fn tables(pid: u16) -> (KeyMap, KeyMap, KeyMap) {
    match pid {
        0x307a | 0x3098 => (KEYS_120_US, KEYS_120_UK, &[]),
        0x2fee | 0x311a | 0x5023 => (KEYS_TKL_US, KEYS_TKL_UK, &[]),
        0x30f7 | 0x314c => (KEYS_PYRO_US, KEYS_PYRO_UK, &[]),
        0x2f4e | 0x501b => (&[], KEYS_II_UK, &[]),
        0x2ee2 => (KEYS_MAX_US, &[], KEYS_MAX_JP),
        0x2f09 => (KEYS_MINI_US, KEYS_MINI_UK, &[]),
        0x5001 => (&[], KEYS_TB_UK, &[]),
        0x3124 | 0x69a0 => (KEYS_MAGMA, &[], &[]),
        _ => (&[], &[], &[]),
    }
}

fn keys(pid: u16, region: Region) -> KeyMap {
    let (us, uk, jp) = tables(pid);
    let chosen = match region {
        Region::Us => us,
        Region::Uk => uk,
        Region::Jp => jp,
    };
    if !chosen.is_empty() {
        chosen
    } else if !us.is_empty() {
        us
    } else {
        uk
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = Color { r: 255, g: 0, b: 0 };

    #[test]
    fn every_catalog_row_maps_to_a_board() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 14);
        for row in rows {
            let pid = row.1 as u16;
            let profile = spec(pid).unwrap_or_else(|| panic!("{}", row.7));
            assert!(!keys(pid, Region::Us).is_empty(), "{}", row.7);
            assert!(!keys(pid, Region::Uk).is_empty(), "{}", row.7);
            assert!(profile.color_len > 0);
        }
        assert_eq!(keys(0x3098, Region::Us).len(), 104);
        assert_eq!(keys(0x3098, Region::Uk).len(), 105);
        assert_eq!(keys(0x3098, Region::Jp).len(), 104);
        assert_eq!(keys(0x3124, Region::Us).len(), 5);
        assert_eq!(keys(0x2f4e, Region::Us).len(), 108);
        assert_eq!(keys(0x2ee2, Region::Us).len(), 148);
        assert_eq!(keys(0x2ee2, Region::Jp).len(), 151);
        assert_eq!(keys(0x2f09, Region::Us).len(), 69);
        assert_eq!(keys(0x5001, Region::Uk).len(), 85);
    }

    #[test]
    fn magma_direct_frame_matches_openrgb() {
        let profile = spec(0x3124).unwrap();
        let mode = mode_report(profile);
        assert_eq!(mode.len(), 26);
        assert_eq!(&mode[..8], &[0x11, 26, 0x00, 0x0b, SPEED, BRIGHTNESS, 0, 0]);
        let sum = mode[..24]
            .iter()
            .fold(0u16, |total, byte| total.wrapping_add(u16::from(*byte)));
        assert_eq!(&mode[24..], &[sum as u8, (sum >> 8) as u8]);
        assert_eq!(enable_report(2), vec![0x0e, 0x05, 0x01, 0x00, 0x00]);

        let keys = keys(0x3124, Region::Us);
        let mut colors = vec![Color::default(); keys.len()];
        colors[0] = RED;
        colors[4] = Color { r: 0, g: 0, b: 9 };
        let reports = color_reports(profile, &wires(keys), &colors, false);
        assert_eq!(reports.len(), 1);
        assert_eq!(&reports[0][1..4], &[0xa1, 0x01, 64]);
        assert_eq!(reports[0][4], 255);
        assert_eq!(reports[0][9], 0);
        assert_eq!(reports[0][14], 0);
        assert_eq!(reports[0][8], 0);
        assert_eq!(reports[0][13], 0);
        assert_eq!(reports[0][18], 9);
        assert_eq!(
            keys.iter().map(|key| (key.2, key.1)).collect::<Vec<_>>(),
            vec![(0, 0), (1, 0), (2, 0), (3, 0), (4, 0)]
        );
    }

    #[test]
    fn original_vulcan_length_follows_the_firmware_quirk() {
        let profile = spec(0x3098).unwrap();
        assert!(!big_endian(Wire::Columns, 1, 3));
        assert!(big_endian(Wire::Columns, 1, 16));
        assert!(!big_endian(Wire::Columns, 2, 5));
        assert!(!big_endian(Wire::Mini, 1, 16));

        let keys = keys(0x3098, Region::Us);
        let mut colors = vec![Color::default(); keys.len()];
        colors[0] = RED;
        let little = color_reports(profile, &wires(keys), &colors, false);
        let big = color_reports(profile, &wires(keys), &colors, true);
        assert_eq!(little.len(), 7);
        assert_eq!(&little[0][1..5], &[0xa1, 0x01, 0xb4, 0x01]);
        assert_eq!(&big[0][1..5], &[0xa1, 0x01, 0x01, 0xb4]);
        assert_eq!(little[0][5], 255);
        assert_eq!(little[0][17], 0);
        assert_eq!(little[0][29], 0);
        assert_eq!(&little[1][1..3], &[0, 0]);
        assert_eq!(enable_report(1), vec![0x15, 0x00, 0x01]);

        let mode = mode_report(profile);
        assert_eq!(mode.len(), 443);
        assert_eq!(
            &mode[..9],
            &[
                0x0d,
                0xbb,
                0x01,
                0x00,
                MODE_DIRECT,
                SPEED,
                0x00,
                BRIGHTNESS,
                0x00
            ]
        );
    }

    #[test]
    fn mini_remaps_slots_and_tkl_pro_uses_planes() {
        let mini = spec(0x2f09).unwrap();
        let mini_keys = keys(0x2f09, Region::Us);
        assert!(mini_keys.iter().all(|key| key.0 < 69));
        let slot = mini_keys.iter().position(|key| key.0 == 17).unwrap();
        let mut colors = vec![Color::default(); mini_keys.len()];
        colors[slot] = Color { r: 1, g: 2, b: 3 };
        let reports = color_reports(mini, &wires(mini_keys), &colors, false);
        assert_eq!(&reports[0][3..5], &[0x59, 0x01]);
        assert_eq!(reports[0][59], 1);
        assert_eq!(reports[0][60], 2);
        assert_eq!(reports[0][61], 3);
        let mode = mode_report(mini);
        assert_eq!(
            &mode[..9],
            &[
                0x11,
                0x4c,
                0x01,
                0x02,
                MODE_DIRECT,
                SPEED,
                BRIGHTNESS,
                0xfb,
                0
            ]
        );

        let planar = spec(0x5001).unwrap();
        let board = keys(0x5001, Region::Uk);
        let hw = board.iter().map(|key| usize::from(key.0)).max().unwrap() + 1;
        let mut colors = vec![Color::default(); board.len()];
        colors[0] = Color { r: 4, g: 5, b: 6 };
        let reports = color_reports(planar, &wires(board), &colors, false);
        assert_eq!(reports.len(), 5);
        assert_eq!(board[0].0, 0);
        assert_eq!(reports[0][5], 4);
        assert_eq!(reports[hw / 60][hw % 60 + 5], 5);
        assert_eq!(reports[(2 * hw) / 60][(2 * hw) % 60 + 5], 6);
        let mode = mode_report(planar);
        assert_eq!(
            &mode[..9],
            &[
                0x11,
                (284 % 256) as u8,
                1,
                0x03,
                MODE_DIRECT,
                SPEED,
                BRIGHTNESS,
                0x0b,
                0x01
            ]
        );
        assert!(keys(0x2ee2, Region::Us).iter().any(|key| key.1 == 6));
    }
}
