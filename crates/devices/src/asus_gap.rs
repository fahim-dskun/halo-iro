//! ASUS USB devices that are not the Aura keyboard, mouse, monitor, or GPU drivers.
//!
//! Packet layouts follow OpenRGB (GPL-2.0-or-later). Devices that store the color
//! (`@save :white_check_mark:` or `@save :robot:`) skip an unchanged frame and never
//! receive a separate save command. The Aura Terminal and the Strix LC III stay on
//! the motherboard Aura path in `boards`.
//!
//! The SCAR 15 and SCAR 17 use OpenRGB's 15-inch and 17-inch Aura Core value tables.
//! The default layout is ANSI: the pound key and the ISO backslash are omitted, and
//! the ANSI backslash stays. Lid and light-bar zones that OpenRGB adds from the
//! mainboard name are not included.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub const HEADSET: &str = "DetectAsusAuraUSBHeadsetStand";
pub const MOUSEMAT: &str = "DetectAsusAuraUSBMousemats";
pub const RYUO: &str = "DetectAsusAuraUSBRyuoAIO";
pub const SPATHA: &str = "DetectAsusAuraUSBSpatha";
pub const EVOLVE: &str = "DetectAsusAuraUSBStrixEvolve";
pub const ALLY: &str = "DetectAsusROGAlly";
pub const STRIX_LC: &str = "DetectAsusAuraUSBROGStrixLC";
pub const AURA_CORE: &str = "DetectAsusAuraCoreControllers";
pub const LAPTOP: &str = "DetectAsusAuraCoreLaptopControllers";
pub const CERBERUS: &str = "DetectAsusCerberusMech";
pub const SAGARIS: &str = "DetectAsusSagarisKeyboard";
pub const CLAW: &str = "DetectAsusStrixClaw";

/// OpenRGB `aura_core_laptop_15_16_values` after the ANSI edits.
const SCAR15: &[u16] = &[
    21, 23, 24, 25, 26, 28, 29, 30, 31, 33, 34, 35, 36, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52,
    53, 54, 55, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 84, 85, 86, 87, 88, 89, 90,
    91, 92, 93, 94, 95, 98, 105, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 119, 126, 128,
    129, 131, 135, 136, 137,
];
const SCAR15_ROWS: &[usize] = &[13, 14, 14, 13, 12, 7];

/// OpenRGB `aura_core_laptop_17_values` after the ANSI edits. Null slots are already gone.
const SCAR17: &[u16] = &[
    21, 23, 24, 25, 26, 28, 29, 30, 31, 33, 34, 35, 36, 39, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51,
    52, 53, 54, 56, 59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, 80, 81,
    82, 83, 84, 85, 86, 87, 88, 89, 90, 91, 92, 93, 94, 95, 98, 101, 102, 103, 105, 107, 108, 109,
    110, 111, 112, 113, 114, 115, 116, 119, 139, 122, 123, 124, 125, 126, 128, 129, 131, 135, 136,
    137, 159, 160, 161, 144, 145,
];
const SCAR17_ROWS: &[usize] = &[14, 18, 18, 16, 17, 12];

/// Key ids from `RGBController_AsusCerberusKeyboard.cpp`, in LED order.
const CERBERUS_KEYS: &[u8] = &[
    0x0B, 0x0E, 0x09, 0x11, 0x79, 0x06, 0x0F, 0x13, 0x7C, 0x16, 0x17, 0x08, 0x0A, 0x0C, 0x4B, 0x1E,
    0x1F, 0x10, 0x12, 0x14, 0x19, 0x27, 0x18, 0x1A, 0x1C, 0x1B, 0x26, 0x20, 0x22, 0x24, 0x2E, 0x21,
    0x23, 0x25, 0x5B, 0x07, 0x2F, 0x29, 0x2B, 0x2D, 0x33, 0x37, 0x28, 0x2A, 0x2C, 0x39, 0x3F, 0x30,
    0x32, 0x34, 0x3E, 0x47, 0x38, 0x3A, 0x3C, 0x4D, 0x56, 0x46, 0x40, 0x42, 0x45, 0x7D, 0x57, 0x36,
    0x41, 0x43, 0x3D, 0x53, 0x51, 0x31, 0x44, 0x7A, 0x55, 0x54, 0x04, 0x4F, 0x66, 0x5E, 0x75, 0x48,
    0x76, 0x77, 0x73, 0x5D, 0x00, 0x6E, 0x6F, 0x65, 0x5C, 0x58, 0x59, 0x5A, 0x63, 0x64, 0x60, 0x61,
    0x62, 0x6C, 0x68, 0x69, 0x6A, 0x6B, 0x6D, 0x70, 0x72,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Headset,
    Mousemat,
    Ryuo,
    Spatha,
    Evolve,
    Ally,
    StrixLc,
    CoreKeyboard,
    CoreGa15,
    Laptop,
    Cerberus,
    Sagaris,
    Claw,
}

pub fn handles(detector: &str) -> bool {
    kind_of(detector).is_some()
}

fn kind_of(detector: &str) -> Option<Kind> {
    Some(match detector {
        HEADSET => Kind::Headset,
        MOUSEMAT => Kind::Mousemat,
        RYUO => Kind::Ryuo,
        SPATHA => Kind::Spatha,
        EVOLVE => Kind::Evolve,
        ALLY => Kind::Ally,
        STRIX_LC => Kind::StrixLc,
        AURA_CORE => Kind::CoreKeyboard,
        LAPTOP => Kind::Laptop,
        CERBERUS => Kind::Cerberus,
        SAGARIS => Kind::Sagaris,
        CLAW => Kind::Claw,
        _ => return None,
    })
}

fn category(kind: Kind) -> DeviceCategory {
    match kind {
        Kind::Headset | Kind::Ally | Kind::CoreGa15 => DeviceCategory::Other,
        Kind::Mousemat => DeviceCategory::DeskMat,
        Kind::Ryuo | Kind::StrixLc => DeviceCategory::AioCooler,
        Kind::Spatha | Kind::Evolve | Kind::Claw => DeviceCategory::Mouse,
        Kind::CoreKeyboard | Kind::Laptop | Kind::Cerberus | Kind::Sagaris => {
            DeviceCategory::Keyboard
        }
    }
}

fn sync_mode(kind: Kind) -> DeviceSyncMode {
    match kind {
        Kind::StrixLc | Kind::CoreKeyboard | Kind::CoreGa15 | Kind::Laptop => {
            DeviceSyncMode::FullDynamic
        }
        _ => DeviceSyncMode::StaticOnly,
    }
}

fn led_count(kind: Kind, name: &str, indexes: &[u16]) -> usize {
    match kind {
        Kind::Headset => 18,
        Kind::Mousemat => 15,
        Kind::Ryuo => {
            if name.contains("Ryujin") {
                5
            } else {
                12
            }
        }
        Kind::Spatha => 3,
        Kind::Evolve | Kind::Sagaris => 1,
        Kind::Ally | Kind::StrixLc | Kind::CoreKeyboard => 4,
        Kind::CoreGa15 => 20,
        Kind::Laptop => indexes.len(),
        Kind::Cerberus => CERBERUS_KEYS.len(),
        Kind::Claw => 2,
    }
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("ASUS: {err}"))
}

fn color_at(colors: &[Color], index: usize) -> Color {
    colors.get(index).copied().unwrap_or(Color::BLACK)
}

fn lit(color: Color) -> bool {
    color != Color::BLACK
}

fn rows_to_points(rows: &[usize]) -> Vec<Point2D> {
    let height = rows.len().max(1) as f32;
    let mut points = Vec::new();
    for (row, &count) in rows.iter().enumerate() {
        let y = (row as f32 + 0.5) / height;
        for col in 0..count {
            points.push(Point2D {
                x: (col as f32 + 0.5) / count as f32,
                y,
            });
        }
    }
    points
}

fn stride(header: [u8; 5], colors: &[Color]) -> [u8; 65] {
    let mut packet = [0u8; 65];
    packet[..5].copy_from_slice(&header);
    for (index, color) in colors.iter().enumerate() {
        let at = 5 + index * 4;
        packet[at] = 0;
        packet[at + 1] = color.r;
        packet[at + 2] = color.g;
        packet[at + 3] = color.b;
    }
    packet
}

fn headset_packets(colors: &[Color]) -> [[u8; 65]; 2] {
    let first: Vec<Color> = (0..15).map(|index| color_at(colors, index)).collect();
    let second: Vec<Color> = (0..3).map(|index| color_at(colors, 15 + index)).collect();
    [
        stride([0x00, 0xC0, 0x81, 0x00, 0x00], &first),
        stride([0x00, 0xC0, 0x81, 0x01, 0x00], &second),
    ]
}

fn mousemat_packet(colors: &[Color]) -> [u8; 65] {
    let leds: Vec<Color> = (0..15).map(|index| color_at(colors, index)).collect();
    stride([0xEE, 0xC0, 0x81, 0x00, 0x00], &leds)
}

fn ryuo_packet(count: usize, colors: &[Color]) -> [u8; 65] {
    let mut packet = [0u8; 65];
    packet[..5].copy_from_slice(&[0xEC, 0x40, 0x80, 0x00, count as u8]);
    for index in 0..count {
        let color = color_at(colors, index);
        let at = 5 + index * 3;
        packet[at] = color.r;
        packet[at + 1] = color.g;
        packet[at + 2] = color.b;
    }
    packet
}

fn strix_lc_packet(colors: &[Color]) -> [u8; 65] {
    let mut packet = [0u8; 65];
    packet[..5].copy_from_slice(&[0xEC, 0x40, 0x00, 0xFF, 4]);
    for index in 0..4 {
        let color = color_at(colors, index);
        let at = 5 + index * 3;
        packet[at] = color.r;
        packet[at + 1] = color.g;
        packet[at + 2] = color.b;
    }
    packet[17..20].copy_from_slice(&[0x77, 0x10, 0xF3]);
    packet
}

fn spatha_packet(colors: &[Color]) -> [u8; 33] {
    let mut packet = [0u8; 33];
    packet[..4].copy_from_slice(&[0x10, 0x00, 0xF0, 0x00]);
    for index in 0..3 {
        let color = color_at(colors, index);
        let at = 4 + index * 3;
        packet[at] = color.r;
        packet[at + 1] = color.g;
        packet[at + 2] = color.b;
    }
    packet
}

fn evolve_packets(color: Color) -> [[u8; 9]; 3] {
    let mut packets = [[0u8; 9]; 3];
    for (index, (key, value)) in [(0x1Cu8, color.r), (0x1D, color.g), (0x1E, color.b)]
        .into_iter()
        .enumerate()
    {
        packets[index][0] = 0x0C;
        packets[index][1] = 0xC4;
        packets[index][2] = 0x0F;
        packets[index][4] = key;
        packets[index][5] = value;
    }
    packets
}

fn ally_init() -> [[u8; 64]; 2] {
    let mut wake = [0u8; 64];
    wake[0] = 0x5D;
    wake[1] = 0xB9;
    let mut name = [0u8; 64];
    name[0] = 0x5D;
    name[1] = 0x41;
    name[2..16].copy_from_slice(b"ASUS Tech.Inc.");
    [wake, name]
}

fn ally_brightness() -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[..5].copy_from_slice(&[0x5A, 0xBA, 0xC5, 0xC4, 3]);
    packet
}

fn ally_colors(colors: &[Color]) -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[..4].copy_from_slice(&[0x5A, 0xD1, 0x08, 0x0C]);
    for index in 0..4 {
        let color = color_at(colors, index);
        let at = 4 + index * 3;
        packet[at] = color.r;
        packet[at + 1] = color.g;
        packet[at + 2] = color.b;
    }
    packet
}

fn core_zone(zone: u8, color: Color) -> [[u8; 17]; 3] {
    let mut update = [0u8; 17];
    update[0] = 0x5D;
    update[1] = 0xB3;
    update[2] = zone;
    update[4] = color.r;
    update[5] = color.g;
    update[6] = color.b;
    update[7] = 0xFF;
    let mut set = [0u8; 17];
    set[0] = 0x5D;
    set[1] = 0xB5;
    let mut apply = [0u8; 17];
    apply[0] = 0x5D;
    apply[1] = 0xB4;
    [update, set, apply]
}

fn ga15_id() -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = 0x5E;
    let text = b"ASUS Tech.Inc.\0";
    packet[1..1 + text.len()].copy_from_slice(text);
    packet
}

fn ga15_query() -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[..6].copy_from_slice(&[0x5E, 0x05, 0x20, 0x31, 0x00, 0x10]);
    packet
}

fn ga15_init() -> [[u8; 64]; 3] {
    let mut first = [0u8; 64];
    first[0] = 0x5E;
    first[1] = 0xBC;
    first[2] = 0xD0;
    let mut second = first;
    second[3] = 0x01;
    second[4] = 0x02;
    second[7] = 16;
    let mut third = second;
    third[6] = 1;
    third[7] = 4;
    [first, second, third]
}

fn ga15_direct(colors: &[Color]) -> [[u8; 64]; 2] {
    let mut packets = [[0u8; 64]; 2];
    for (packet_index, count) in [16usize, 4].into_iter().enumerate() {
        let packet = &mut packets[packet_index];
        packet[0] = 0x5E;
        packet[1] = 0xBC;
        packet[2] = 0xD0;
        packet[3] = 0x01;
        packet[4] = 0x02;
        packet[6] = packet_index as u8;
        packet[7] = count as u8;
        for led in 0..count {
            let color = color_at(colors, packet_index * 16 + led);
            let at = 9 + led * 3;
            packet[at] = color.r;
            packet[at + 1] = color.g;
            packet[at + 2] = color.b;
        }
    }
    packets
}

/// Default power flags: every zone on, with OpenRGB's inverted bits.
fn laptop_power() -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[..6].copy_from_slice(&[0x5D, 0xBD, 0x01, 0x0F, 0x06, 0x03]);
    packet
}

fn laptop_prepare() -> [[u8; 64]; 2] {
    let mut brightness = [0u8; 64];
    brightness[..5].copy_from_slice(&[0x5D, 0xBA, 0xC5, 0xC4, 3]);
    let mut direct = [0u8; 64];
    direct[0] = 0x5D;
    direct[1] = 0xBC;
    [brightness, direct]
}

fn laptop_packets(indexes: &[u16], colors: &[Color]) -> Vec<[u8; 64]> {
    let mut map = vec![Color::BLACK; 167];
    for (led, &wire) in indexes.iter().enumerate() {
        let slot = wire as usize;
        if slot >= map.len() {
            map.resize(slot + 1, Color::BLACK);
        }
        map[slot] = color_at(colors, led);
    }
    let mut packets = Vec::new();
    let mut offset = 0usize;
    while offset < 167 {
        let count = (167 - offset).min(16);
        let mut packet = [0u8; 64];
        packet[0] = 0x5D;
        packet[1] = 0xBC;
        packet[3] = 0x01;
        packet[4] = 0x01;
        packet[5] = 0x01;
        packet[6] = offset as u8;
        packet[7] = count as u8;
        for led in 0..count {
            let color = map[offset + led];
            let at = 9 + led * 3;
            packet[at] = color.r;
            packet[at + 1] = color.g;
            packet[at + 2] = color.b;
        }
        packets.push(packet);
        offset += count;
    }
    let mut tail = [0u8; 64];
    tail[0] = 0x5D;
    tail[1] = 0xBC;
    tail[3] = 0x01;
    tail[4] = 0x04;
    if map.len() > 167 {
        let extra = map.len() - 167;
        for (led, color) in map[167..].iter().enumerate().take(extra) {
            let at = 9 + led * 3;
            tail[at] = color.r;
            tail[at + 1] = color.g;
            tail[at + 2] = color.b;
        }
    }
    packets.push(tail);
    packets
}

fn cerberus_mode() -> [[u8; 8]; 7] {
    [
        [0x07, 0x0E, 1, 0, 0, 0, 0, 0],
        [0x07, 0x0E, 1, 1, 0, 0, 0, 0],
        [0x07, 0x0E, 1, 2, 0, 0, 0, 0],
        [0x07, 0x0E, 1, 3, 0, 0, 0, 0],
        [0x07, 0x0A, 1, 7, 1, 0, 0, 0],
        [0x07, 0x0B, 1, 7, 0, 0, 0, 0],
        [0x07, 0x0C, 1, 4, 0, 0, 0, 0],
    ]
}

fn cerberus_key(id: u8, color: Color) -> [u8; 8] {
    [0x07, 0x0D, 1, id, color.r, color.g, color.b, 0]
}

fn sagaris_packets(color: Color) -> [[u8; 65]; 2] {
    let mut color_packet = [0u8; 65];
    color_packet[..8].copy_from_slice(&[
        0x06,
        0x0B,
        0x04,
        0x00,
        0,
        color.r / 16,
        color.g / 16,
        color.b / 16,
    ]);
    let mut mode = [0u8; 65];
    mode[..7].copy_from_slice(&[0x06, 0x0B, 0x01, 1, 3, 2, 0]);
    [color_packet, mode]
}

fn claw_packets(colors: &[Color]) -> [[u8; 9]; 2] {
    let mut scroll = [0u8; 9];
    scroll[..4].copy_from_slice(&[0x07, 0x07, 0x01, u8::from(lit(color_at(colors, 0)))]);
    let mut logo = [0u8; 9];
    logo[..5].copy_from_slice(&[
        0x07,
        0x0A,
        0x01,
        0x00,
        if lit(color_at(colors, 1)) { 255 } else { 0 },
    ]);
    [scroll, logo]
}

fn scar_collection(api: &HidApi, info: &DeviceInfo) -> bool {
    api.device_list().any(|other| {
        other.vendor_id() == info.vendor_id()
            && other.product_id() == info.product_id()
            && other.usage_page() == 0xFF31
            && other.usage() == 0x79
    })
}

fn feature_answers(dev: &HidDevice, id: u8) -> Result<bool, DeviceError> {
    let mut buf = [0u8; 64];
    buf[0] = id;
    match dev.get_feature_report(&mut buf) {
        Ok(n) => Ok(n > 0),
        Err(_) => Ok(false),
    }
}

fn probe_core(dev: &HidDevice) -> Result<Option<Kind>, DeviceError> {
    if feature_answers(dev, 0x5D)? {
        return Ok(Some(Kind::CoreKeyboard));
    }
    let mut buf = [0u8; 64];
    buf[0] = 0x5D;
    if dev.get_feature_report(&mut buf).is_ok() {
        return Ok(None);
    }
    if feature_answers(dev, 0x5E)? {
        return Ok(Some(Kind::CoreGa15));
    }
    Ok(None)
}

fn feature(dev: &HidDevice, packet: &[u8]) -> Result<(), DeviceError> {
    dev.send_feature_report(packet).map_err(io)
}

fn output(dev: &HidDevice, packet: &[u8]) -> Result<(), DeviceError> {
    dev.write(packet).map_err(io)?;
    Ok(())
}

pub struct AsusGap {
    descriptor: DeviceDescriptor,
    kind: Kind,
    indexes: &'static [u16],
    positions: Vec<Point2D>,
    device: Mutex<HidDevice>,
    armed: bool,
    last: Option<Vec<Color>>,
}

impl AsusGap {
    pub fn open(
        api: &HidApi,
        info: &DeviceInfo,
        detector: &str,
        name: &str,
    ) -> Result<Option<Self>, DeviceError> {
        let Some(kind) = kind_of(detector) else {
            return Ok(None);
        };
        if kind == Kind::CoreKeyboard && scar_collection(api, info) {
            return Ok(None);
        }
        let dev = info.open_device(api).map_err(io)?;
        let kind = if detector == AURA_CORE {
            match probe_core(&dev)? {
                Some(resolved) => resolved,
                None => return Ok(None),
            }
        } else {
            kind
        };
        let (indexes, positions) = match kind {
            Kind::Laptop => match info.product_id() {
                0x19B6 => (SCAR15, rows_to_points(SCAR15_ROWS)),
                0x1866 => (SCAR17, rows_to_points(SCAR17_ROWS)),
                _ => return Ok(None),
            },
            Kind::Sagaris => (&[][..], vec![Point2D { x: 0.5, y: 0.5 }]),
            _ => (&[][..], Vec::new()),
        };
        if kind == Kind::Ally {
            for packet in ally_init() {
                feature(&dev, &packet)?;
            }
        }
        if kind == Kind::CoreGa15 {
            feature(&dev, &ga15_id())?;
            let mut echo = [0u8; 64];
            echo[0] = 0x5E;
            let _ = dev.get_feature_report(&mut echo);
            feature(&dev, &ga15_query())?;
            echo[0] = 0x5E;
            let _ = dev.get_feature_report(&mut echo);
        }
        let leds = led_count(kind, name, indexes);
        let sync = sync_mode(kind);
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: sync,
                id: format!("asus-gap-{:04x}", info.product_id()),
                vendor: "ASUS".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: sync,
                    hardware_label: name.into(),
                    default_led_count: leds,
                    max_led_count: leds,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            kind,
            indexes,
            positions,
            device: Mutex::new(dev),
            armed: false,
            last: None,
        }))
    }

    fn transmit(&mut self, colors: &[Color]) -> Result<(), DeviceError> {
        let dev = self.device.lock().map_err(io)?;
        match self.kind {
            Kind::Headset => {
                for packet in headset_packets(colors) {
                    output(&dev, &packet)?;
                }
            }
            Kind::Mousemat => output(&dev, &mousemat_packet(colors))?,
            Kind::Ryuo => {
                let count = self.descriptor.channels[0].default_led_count;
                output(&dev, &ryuo_packet(count, colors))?;
            }
            Kind::Spatha => feature(&dev, &spatha_packet(colors))?,
            Kind::Evolve => {
                for packet in evolve_packets(color_at(colors, 0)) {
                    feature(&dev, &packet)?;
                    let mut echo = [0u8; 9];
                    echo[0] = 0x0C;
                    let _ = dev.get_feature_report(&mut echo);
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
            Kind::Ally => {
                if !self.armed {
                    feature(&dev, &ally_brightness())?;
                    self.armed = true;
                }
                feature(&dev, &ally_colors(colors))?;
            }
            Kind::StrixLc => output(&dev, &strix_lc_packet(colors))?,
            Kind::CoreKeyboard => {
                for zone in 0..4u8 {
                    for packet in core_zone(zone, color_at(colors, zone as usize)) {
                        feature(&dev, &packet)?;
                    }
                }
            }
            Kind::CoreGa15 => {
                if !self.armed {
                    for packet in ga15_init() {
                        feature(&dev, &packet)?;
                    }
                    self.armed = true;
                }
                for packet in ga15_direct(colors) {
                    feature(&dev, &packet)?;
                }
            }
            Kind::Laptop => {
                if !self.armed {
                    feature(&dev, &laptop_power())?;
                    for packet in laptop_prepare() {
                        feature(&dev, &packet)?;
                    }
                    self.armed = true;
                }
                for packet in laptop_packets(self.indexes, colors) {
                    feature(&dev, &packet)?;
                }
            }
            Kind::Cerberus => {
                if !self.armed {
                    for packet in cerberus_mode() {
                        feature(&dev, &packet)?;
                    }
                    self.armed = true;
                }
                for (index, id) in CERBERUS_KEYS.iter().enumerate() {
                    feature(&dev, &cerberus_key(*id, color_at(colors, index)))?;
                }
                feature(&dev, &cerberus_key(255, Color::BLACK))?;
            }
            Kind::Sagaris => {
                for packet in sagaris_packets(color_at(colors, 0)) {
                    output(&dev, &packet)?;
                }
                let mut echo = [0u8; 65];
                let _ = dev.read_timeout(&mut echo, 20);
            }
            Kind::Claw => {
                for packet in claw_packets(colors) {
                    feature(&dev, &packet)?;
                }
            }
        }
        Ok(())
    }
}

impl RgbDevice for AsusGap {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(category(self.kind))
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if sync_mode(self.kind) == DeviceSyncMode::StaticOnly
            && self.last.as_deref() == Some(colors)
        {
            return Ok(());
        }
        self.transmit(colors)?;
        self.last = Some(colors.to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red() -> Color {
        Color::new(255, 0, 0)
    }

    #[test]
    fn packets_match_openrgb() {
        let stand = headset_packets(&[red(); 18]);
        assert_eq!(&stand[0][..5], &[0x00, 0xC0, 0x81, 0x00, 0x00]);
        assert_eq!(&stand[0][5..9], &[0x00, 255, 0, 0]);
        assert_eq!(&stand[1][..5], &[0x00, 0xC0, 0x81, 0x01, 0x00]);
        assert_eq!(&stand[1][13..17], &[0x00, 255, 0, 0]);
        assert_ne!(stand[0][1], 0x50);

        let mat = mousemat_packet(&[Color::new(16, 32, 48); 15]);
        assert_eq!(&mat[..5], &[0xEE, 0xC0, 0x81, 0x00, 0x00]);
        assert_eq!(&mat[5..9], &[0x00, 16, 32, 48]);
        assert_eq!(&mat[61..65], &[0x00, 16, 32, 48]);
        assert_ne!(mat[1], 0x50);

        let ryujin = ryuo_packet(5, &[red(); 5]);
        assert_eq!(&ryujin[..8], &[0xEC, 0x40, 0x80, 0x00, 5, 255, 0, 0]);
        let ryuo = ryuo_packet(12, &[red(); 12]);
        assert_eq!(ryuo[4], 12);

        let cooler = strix_lc_packet(&[red(); 4]);
        assert_eq!(&cooler[..8], &[0xEC, 0x40, 0x00, 0xFF, 4, 255, 0, 0]);
        assert_eq!(&cooler[17..20], &[0x77, 0x10, 0xF3]);

        let spatha = spatha_packet(&[red(), Color::new(0, 255, 0), Color::new(0, 0, 255)]);
        assert_eq!(
            &spatha[..13],
            &[0x10, 0x00, 0xF0, 0x00, 255, 0, 0, 0, 255, 0, 0, 0, 255]
        );

        let evolve = evolve_packets(Color::new(1, 2, 3));
        assert_eq!(&evolve[0][..6], &[0x0C, 0xC4, 0x0F, 0x00, 0x1C, 1]);
        assert_eq!(evolve[1][4], 0x1D);
        assert_eq!(evolve[1][5], 2);
        assert_eq!(evolve[2][4], 0x1E);
        assert_eq!(evolve[2][5], 3);

        let ally = ally_colors(&[red(); 4]);
        assert_eq!(&ally[..8], &[0x5A, 0xD1, 0x08, 0x0C, 255, 0, 0, 255]);
        assert_ne!(ally[1], 0xB4);
        assert_eq!(&ally_init()[0][..2], &[0x5D, 0xB9]);
        assert_eq!(&ally_init()[1][1..6], &[0x41, b'A', b'S', b'U', b'S']);
        assert_eq!(ally_brightness()[4], 3);

        let zone = core_zone(2, red());
        assert_eq!(&zone[0][..8], &[0x5D, 0xB3, 2, 0, 255, 0, 0, 0xFF]);
        assert_eq!(&zone[1][..2], &[0x5D, 0xB5]);
        assert_eq!(&zone[2][..2], &[0x5D, 0xB4]);
        let strip = ga15_direct(&[red(); 20]);
        assert_eq!(strip[0][7], 16);
        assert_eq!(&strip[0][9..12], &[255, 0, 0]);
        assert_eq!(strip[1][6], 1);
        assert_eq!(strip[1][7], 4);
        assert_eq!(&ga15_init()[0][..3], &[0x5E, 0xBC, 0xD0]);
        assert_eq!(ga15_init()[2][7], 4);
        assert_eq!(&ga15_query()[1..6], &[0x05, 0x20, 0x31, 0x00, 0x10]);

        let keys = laptop_packets(SCAR15, &[red(); SCAR15.len()]);
        assert_eq!(keys.len(), 12);
        assert_eq!(keys[0][6], 0);
        assert_eq!(keys[0][7], 16);
        assert_eq!(&keys[1][24..27], &[255, 0, 0]);
        assert_eq!(
            &keys[11][..8],
            &[0x5D, 0xBC, 0x00, 0x01, 0x04, 0x00, 0x00, 0x00]
        );
        assert_eq!(&laptop_power()[..6], &[0x5D, 0xBD, 0x01, 0x0F, 0x06, 0x03]);
        assert_eq!(laptop_prepare()[0][4], 3);
        assert_eq!(&laptop_prepare()[1][..2], &[0x5D, 0xBC]);

        let mode = cerberus_mode();
        assert_eq!(mode[0], [0x07, 0x0E, 1, 0, 0, 0, 0, 0]);
        assert_eq!(mode[4][3], 7);
        assert_eq!(mode[6][3], 4);
        assert_eq!(
            cerberus_key(0x0B, red()),
            [0x07, 0x0D, 1, 0x0B, 255, 0, 0, 0]
        );
        assert_eq!(cerberus_key(255, Color::BLACK)[3], 255);

        let sagaris = sagaris_packets(Color::new(255, 16, 0));
        assert_eq!(&sagaris[0][..8], &[0x06, 0x0B, 0x04, 0x00, 0, 15, 1, 0]);
        assert_eq!(&sagaris[1][..7], &[0x06, 0x0B, 0x01, 1, 3, 2, 0]);

        let claw = claw_packets(&[red(), Color::BLACK]);
        assert_eq!(&claw[0][..4], &[0x07, 0x07, 0x01, 1]);
        assert_eq!(&claw[1][..5], &[0x07, 0x0A, 0x01, 0x00, 0]);
        assert_eq!(claw_packets(&[Color::BLACK, red()])[1][4], 255);
    }

    #[test]
    fn keyboard_tables_cover_every_led() {
        assert_eq!(SCAR15_ROWS.iter().sum::<usize>(), SCAR15.len());
        assert_eq!(SCAR17_ROWS.iter().sum::<usize>(), SCAR17.len());
        assert_eq!(SCAR15.len(), 73);
        assert_eq!(SCAR17.len(), 95);
        assert!(!SCAR15.contains(&96) && !SCAR15.contains(&106));
        assert!(SCAR15.contains(&76));
        assert_eq!(CERBERUS_KEYS.len(), 105);
        assert_eq!(CERBERUS_KEYS[0], 0x0B);
        assert_eq!(rows_to_points(SCAR15_ROWS).len(), SCAR15.len());
        assert_eq!(led_count(Kind::Ryuo, "ASUS ROG Ryujin AIO", &[]), 5);
        assert_eq!(led_count(Kind::Ryuo, "ASUS ROG Ryuo AIO", &[]), 12);
    }

    #[test]
    fn every_catalog_row_maps() {
        let expected = [
            (HEADSET, 3),
            (MOUSEMAT, 2),
            (RYUO, 2),
            (SPATHA, 2),
            (EVOLVE, 1),
            (ALLY, 2),
            (STRIX_LC, 1),
            (AURA_CORE, 3),
            (LAPTOP, 2),
            (CERBERUS, 1),
            (SAGARIS, 1),
            (CLAW, 1),
        ];
        for (detector, rows) in expected {
            let found = crate::generated_ids::HID
                .iter()
                .filter(|row| row.6 == detector)
                .count();
            assert_eq!(found, rows, "{detector}");
            assert!(handles(detector));
        }
    }
}
