//! The HyperX USB families that are not the Origins planar reports.
//!
//! Facts are from OpenRGB (GPL-2.0-or-later). Each detector string below is the
//! OpenRGB name. Direct color only: the save commands on the Dart and the QuadCast
//! 2 S are not sent. Those two are marked as saving, so an unchanged frame is skipped.
//! Families that drop direct color without traffic repeat the last frame.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const ELITE2: &str = "DetectHyperXAlloyElite2";
pub const ORIGINS_CORE: &str = "DetectHyperXAlloyOriginsCore";
pub const ALLOY_FPS: &str = "DetectHyperXAlloyFPS";
pub const ALLOY_ELITE: &str = "DetectHyperXAlloyElite";
pub const EVE: &str = "DetectHyperXEve1800";
pub const ORIGINS2: &str = "DetectHyperXOrigins2_65";
pub const SURGE: &str = "DetectHyperXPulsefireSurgeControllers";
pub const FPS_PRO: &str = "DetectHyperXPulsefireFPSProControllers";
pub const HASTE: &str = "DetectHyperXPulsefireHasteControllers";
pub const DART: &str = "DetectHyperXPulsefireDartControllers";
pub const RAID: &str = "DetectHyperXPulsefireRaidControllers";
pub const QUADCAST: &str = "DetectHyperXMicrophoneV2Controllers";

pub fn handles(detector: &str) -> bool {
    family(detector).is_some()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Elite2,
    OriginsCore,
    AlloyFps,
    AlloyElite,
    Eve,
    Origins2,
    Surge,
    FpsPro,
    Haste,
    Dart,
    Raid,
    Quadcast,
}

fn family(detector: &str) -> Option<Family> {
    Some(match detector {
        ELITE2 => Family::Elite2,
        ORIGINS_CORE => Family::OriginsCore,
        ALLOY_FPS => Family::AlloyFps,
        ALLOY_ELITE => Family::AlloyElite,
        EVE => Family::Eve,
        ORIGINS2 => Family::Origins2,
        SURGE => Family::Surge,
        FPS_PRO => Family::FpsPro,
        HASTE => Family::Haste,
        DART => Family::Dart,
        RAID => Family::Raid,
        QUADCAST => Family::Quadcast,
        _ => return None,
    })
}

fn pids(family: Family) -> &'static [u16] {
    match family {
        Family::Elite2 => &[0x1711, 0x058F],
        Family::OriginsCore => &[0x16E6, 0x098F],
        Family::AlloyFps => &[0x16DC],
        Family::AlloyElite => &[0x16BE],
        Family::Eve => &[0x08C2],
        Family::Origins2 => &[0x0CC2],
        Family::Surge => &[0x16D3, 0x0490],
        Family::FpsPro => &[0x16D7, 0x16DE, 0x0D8F],
        Family::Haste => &[0x1727, 0x0F8F],
        Family::Dart => &[0x16E1, 0x16E2, 0x068E, 0x088E],
        Family::Raid => &[0x16E4],
        Family::Quadcast => &[0x02B5],
    }
}

fn led_count(family: Family) -> usize {
    match family {
        Family::Elite2 => 128,
        Family::OriginsCore => CORE_INDEX.len(),
        Family::AlloyFps => 106,
        Family::AlloyElite => 128,
        Family::Eve => 10,
        Family::Origins2 => 74,
        Family::Surge => 33,
        Family::FpsPro | Family::Haste => 1,
        Family::Dart | Family::Raid => 2,
        Family::Quadcast => 108,
    }
}

fn category(family: Family) -> DeviceCategory {
    match family {
        Family::Surge | Family::FpsPro | Family::Haste | Family::Dart | Family::Raid => {
            DeviceCategory::Mouse
        }
        Family::Quadcast => DeviceCategory::Headset,
        _ => DeviceCategory::Keyboard,
    }
}

fn sync_mode(family: Family) -> DeviceSyncMode {
    match family {
        Family::Dart | Family::Quadcast => DeviceSyncMode::StaticOnly,
        _ => DeviceSyncMode::FullDynamic,
    }
}

/// How long direct color survives without a repeat, and how often the thread wakes.
fn keepalive_timing(family: Family) -> Option<(Duration, Duration)> {
    match family {
        Family::Dart => None,
        Family::Raid => Some((Duration::from_secs(1), Duration::from_millis(10))),
        Family::Quadcast => Some((Duration::from_secs(1), Duration::from_millis(250))),
        _ => Some((Duration::from_millis(50), Duration::from_millis(10))),
    }
}

fn feature_report(family: Family) -> bool {
    matches!(
        family,
        Family::Elite2
            | Family::AlloyFps
            | Family::AlloyElite
            | Family::Surge
            | Family::FpsPro
            | Family::Haste
            | Family::Raid
    )
}

fn packet_gap(family: Family) -> Duration {
    match family {
        Family::AlloyElite => Duration::from_millis(5),
        Family::AlloyFps | Family::Raid => Duration::from_millis(10),
        Family::Dart => Duration::from_millis(2),
        _ => Duration::ZERO,
    }
}

struct Shared {
    dev: HidDevice,
    family: Family,
    last: Option<Vec<Color>>,
    sent: Instant,
}

pub struct Hyperx {
    descriptor: DeviceDescriptor,
    family: Family,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    positions: Vec<Point2D>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("HyperX: {err}"))
}

fn color_at(colors: &[Color], index: usize) -> Color {
    colors.get(index).copied().unwrap_or(Color::BLACK)
}

const ELITE2_SKIPS: &[usize] = &[
    23, 29, 41, 47, 70, 71, 76, 77, 87, 88, 93, 99, 100, 102, 108, 113,
];

/// Buffer offsets for the 106 keyboard LEDs shared by the Alloy FPS and Alloy Elite.
const KEY_OFFSET: &[u8] = &[
    0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17,
    0x18, 0x19, 0x1A, 0x1B, 0x1C, 0x1D, 0x1E, 0x20, 0x21, 0x22, 0x23, 0x24, 0x26, 0x27, 0x28, 0x29,
    0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x37, 0x38, 0x39, 0x3A, 0x3B,
    0x3C, 0x3E, 0x3F, 0x41, 0x44, 0x45, 0x48, 0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x4F, 0x51, 0x54,
    0x55, 0x58, 0x59, 0x5A, 0x5B, 0x5C, 0x5E, 0x5F, 0x61, 0x64, 0x65, 0x68, 0x69, 0x6A, 0x6B, 0x6C,
    0x6E, 0x6F, 0x74, 0x75, 0x78, 0x79, 0x7A, 0x7B, 0x7C, 0x7D, 0x7E, 0x7F, 0x81, 0x84, 0x85, 0x88,
    0x89, 0x8A, 0x8B, 0x8C, 0x8D, 0x8E, 0x8F, 0x91, 0x94, 0x95,
];

const EXT_RED: &[u8] = &[
    0x08, 0x48, 0x88, 0x09, 0x89, 0x0A, 0x8A, 0x0B, 0x8B, 0x0C, 0x8C, 0x0D, 0x8D, 0x0E, 0x8F, 0x8E,
    0x0F, 0x4F, 0x92, 0x13, 0x93, 0x12,
];
const EXT_GREEN: &[u8] = &[
    0x29, 0x28, 0x78, 0x19, 0x79, 0x1A, 0x7A, 0x1B, 0x7B, 0x1C, 0x7C, 0x1D, 0x7D, 0x1E, 0x6E, 0x7E,
    0x1F, 0x6F, 0x82, 0x23, 0x83, 0x22,
];
const EXT_BLUE: &[u8] = &[
    0x39, 0x38, 0x68, 0x3A, 0x69, 0x2A, 0x6A, 0x2B, 0x6B, 0x2C, 0x6C, 0x2D, 0x6D, 0x2E, 0x5E, 0x5D,
    0x2F, 0x5F, 0x72, 0x33, 0x73, 0x32,
];

/// Protocol index of each Origins Core key, ANSI order. Unused indexes stay black.
const CORE_INDEX: &[u8] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 48, 49, 50, 51, 52, 53, 54, 55, 8, 9, 10, 11, 12, 13, 14, 15, 16, 56,
    57, 58, 59, 60, 61, 62, 63, 17, 18, 19, 20, 21, 22, 23, 24, 64, 65, 66, 67, 68, 69, 70, 71, 72,
    25, 26, 27, 28, 29, 30, 31, 32, 73, 74, 75, 76, 77, 78, 33, 34, 35, 36, 37, 38, 39, 40, 79, 80,
    81, 82, 84, 85, 41, 42, 43, 45, 86, 87, 88, 89, 90, 91, 92,
];

/// Matrix cell to LED index for the QuadCast 2 S, row-major, 12 by 9.
const QUAD_MAP: &[u8] = &[
    26, 27, 44, 45, 62, 63, 80, 81, 98, 99, 8, 9, 25, 28, 43, 46, 61, 64, 79, 82, 97, 100, 7, 10,
    24, 29, 42, 47, 60, 65, 78, 83, 96, 101, 6, 11, 23, 30, 41, 48, 59, 66, 77, 84, 95, 102, 5, 12,
    22, 31, 40, 49, 58, 67, 76, 85, 94, 103, 4, 13, 21, 32, 39, 50, 57, 68, 75, 86, 93, 104, 3, 14,
    20, 33, 38, 51, 56, 69, 74, 87, 92, 105, 2, 15, 19, 34, 37, 52, 55, 70, 73, 88, 91, 106, 1, 16,
    18, 35, 36, 53, 54, 71, 72, 89, 90, 107, 0, 17,
];

fn quadcast_positions() -> Vec<Point2D> {
    let mut positions = vec![Point2D { x: 0.0, y: 0.0 }; 108];
    for (cell, &led) in QUAD_MAP.iter().enumerate() {
        positions[led as usize] = Point2D {
            x: (cell % 12) as f32 / 11.0,
            y: (cell / 12) as f32 / 8.0,
        };
    }
    positions
}

fn elite2_reports(colors: &[Color]) -> Vec<Vec<u8>> {
    let mut init = vec![0u8; 65];
    init[1] = 0x04;
    init[2] = 0xF2;
    let mut reports = vec![init];
    let mut buf = [0u8; 65];
    let mut buf_idx = 1usize;
    let mut color_idx = 0usize;
    let mut skipped = 0usize;
    let mut skip_at = 0usize;
    let mut packets = 0usize;
    while color_idx < colors.len() {
        buf[buf_idx] = 0x81;
        if ELITE2_SKIPS[skip_at] == color_idx + skipped {
            skip_at += 1;
            if skip_at >= ELITE2_SKIPS.len() {
                skip_at = 0;
            }
            skipped += 1;
        } else {
            let color = colors[color_idx];
            buf[buf_idx + 1] = color.r;
            buf[buf_idx + 2] = color.g;
            buf[buf_idx + 3] = color.b;
            color_idx += 1;
        }
        buf_idx += 4;
        if buf_idx >= buf.len() || color_idx == colors.len() {
            reports.push(buf.to_vec());
            buf = [0u8; 65];
            buf_idx = 1;
            packets += 1;
        }
    }
    while packets < 9 {
        reports.push(buf.to_vec());
        packets += 1;
    }
    reports
}

fn channel_report(channel: u8, values: &[u8]) -> Vec<u8> {
    let mut buf = vec![0u8; 264];
    buf[0] = 0x07;
    buf[1] = 0x16;
    buf[2] = channel;
    buf[3] = 0xA0;
    for (index, &offset) in KEY_OFFSET.iter().enumerate() {
        buf[offset as usize] = values.get(index).copied().unwrap_or(0);
    }
    buf
}

fn fps_reports(colors: &[Color]) -> Vec<Vec<u8>> {
    let mut red = [0u8; 106];
    let mut green = [0u8; 106];
    let mut blue = [0u8; 106];
    for index in 0..106 {
        let color = color_at(colors, index);
        red[index] = color.r;
        green[index] = color.g;
        blue[index] = color.b;
    }
    vec![
        channel_report(0x01, &red),
        channel_report(0x02, &green),
        channel_report(0x03, &blue),
    ]
}

fn elite_reports(colors: &[Color]) -> Vec<Vec<u8>> {
    let mut reports = fps_reports(colors);
    let mut data = [0u8; 0x94];
    for index in 0..22 {
        let color = color_at(colors, 106 + index);
        data[EXT_RED[index] as usize] = color.r;
        data[EXT_GREEN[index] as usize] = color.g;
        data[EXT_BLUE[index] as usize] = color.b;
    }
    let mut buf = vec![0u8; 264];
    buf[0] = 0x07;
    buf[1] = 0x16;
    buf[2] = 0x04;
    buf[3] = 0xA0;
    buf[0x08..0x94].copy_from_slice(&data[0x08..0x94]);
    reports.push(buf);
    reports
}

fn core_packets(colors: &[Color]) -> Vec<Vec<u8>> {
    let mut buf = [0u8; 380];
    for (index, &led) in CORE_INDEX.iter().enumerate() {
        let color = color_at(colors, index);
        let led = usize::from(led);
        let pos = (led / 12) * 48 + ((led / 6) & 1) * 8 + led % 6;
        buf[pos] = color.g;
        buf[pos + 16] = color.r;
        buf[pos + 32] = color.b;
    }
    let mut packets = Vec::new();
    let mut sent = 0usize;
    let mut seq = 0u8;
    while sent < buf.len() {
        let payload = (buf.len() - sent).min(60);
        let mut packet = vec![0u8; payload + 5];
        packet[1] = 0xA2;
        packet[2] = seq;
        packet[4] = payload as u8;
        packet[5..].copy_from_slice(&buf[sent..sent + payload]);
        packets.push(packet);
        sent += payload;
        seq += 1;
    }
    packets
}

fn sequenced_color(seq: u8, colors: &[Color]) -> Vec<u8> {
    let mut buf = vec![0u8; 65];
    buf[0] = 0x44;
    buf[1] = 0x02;
    buf[2] = seq;
    let count = colors.len().min(20);
    for (index, color) in colors.iter().take(count).enumerate() {
        let at = 4 + index * 3;
        buf[at] = color.r;
        buf[at + 1] = color.g;
        buf[at + 2] = color.b;
    }
    buf
}

fn direct_init() -> Vec<u8> {
    let mut buf = vec![0u8; 65];
    buf[0] = 0x44;
    buf[1] = 0x01;
    buf[2] = 0x04;
    buf
}

fn eve_packets(colors: &[Color]) -> Vec<Vec<u8>> {
    let body: Vec<Color> = if colors.is_empty() {
        vec![Color::BLACK]
    } else {
        colors.to_vec()
    };
    vec![direct_init(), sequenced_color(0, &body)]
}

fn origins2_packets(colors: &[Color]) -> Vec<Vec<u8>> {
    let mut packets = vec![direct_init()];
    let mut sent = 0usize;
    for seq in 0..4u8 {
        let count = if colors.len().saturating_sub(sent) > 20 {
            20
        } else if sent < colors.len() {
            colors.len() - sent
        } else {
            1
        };
        let slice_end = (sent + count).min(colors.len());
        let body = if sent < colors.len() {
            colors[sent..slice_end].to_vec()
        } else {
            vec![Color::BLACK]
        };
        packets.push(sequenced_color(seq, &body));
        if sent < colors.len() {
            sent += count.min(colors.len() - sent);
        }
    }
    packets
}

fn surge_report(colors: &[Color]) -> Vec<u8> {
    let mut buf = vec![0u8; 264];
    buf[0] = 0x07;
    buf[1] = 0x14;
    buf[3] = 0xA0;
    for index in 0..32 {
        let color = color_at(colors, index);
        buf[0x08 + index] = color.r;
        buf[0x28 + index] = color.g;
        buf[0x48 + index] = color.b;
    }
    let logo = color_at(colors, 32);
    buf[0x6C] = logo.r;
    buf[0x6D] = logo.g;
    buf[0x6E] = logo.b;
    buf
}

fn fps_pro_report(color: Color) -> Vec<u8> {
    let mut buf = vec![0u8; 264];
    buf[0] = 0x07;
    buf[1] = 0x0A;
    buf[2] = color.r;
    buf[3] = color.g;
    buf[4] = color.b;
    buf[8] = 0xA0;
    buf
}

fn haste_reports(color: Color) -> Vec<Vec<u8>> {
    let mut setup = vec![0u8; 65];
    setup[1] = 0x04;
    setup[2] = 0xF2;
    setup[8] = 0x02;
    let mut color_pkt = vec![0u8; 65];
    color_pkt[1] = 0x81;
    color_pkt[2] = color.r;
    color_pkt[3] = color.g;
    color_pkt[4] = color.b;
    color_pkt[8] = 0x02;
    vec![setup, color_pkt]
}

fn dart_packet(color: Color, led: u8) -> Vec<u8> {
    let mut buf = vec![0u8; 65];
    buf[1] = 0xD2;
    buf[2] = led;
    buf[4] = 0x08;
    buf[5] = color.r;
    buf[6] = color.g;
    buf[7] = color.b;
    buf[8] = color.r;
    buf[9] = color.g;
    buf[10] = color.b;
    buf[11] = 0x64;
    buf
}

fn raid_report(colors: &[Color]) -> Vec<u8> {
    let mut buf = vec![0u8; 264];
    buf[0] = 0x07;
    buf[1] = 0x0A;
    for index in 0..2 {
        let color = color_at(colors, index);
        buf[2 + index * 3] = color.r;
        buf[3 + index * 3] = color.g;
        buf[4 + index * 3] = color.b;
    }
    buf[8] = 0xA0;
    buf
}

fn quadcast_packets(colors: &[Color]) -> Vec<Vec<u8>> {
    let mut header = vec![0u8; 64];
    header[0] = 0x44;
    header[1] = 0x01;
    header[2] = 0x06;
    let mut packets = vec![header];
    let mut sent = 0usize;
    for packet in 0..6u8 {
        let mut buf = vec![0u8; 64];
        buf[0] = 0x44;
        buf[1] = 0x02;
        buf[2] = packet;
        let mut slot = 0usize;
        while slot < 20 && sent < 108 {
            let color = color_at(colors, sent);
            buf[4 + 3 * slot] = color.r;
            buf[5 + 3 * slot] = color.g;
            buf[6 + 3 * slot] = color.b;
            slot += 1;
            sent += 1;
        }
        packets.push(buf);
    }
    packets
}

fn packets_for(family: Family, colors: &[Color]) -> Vec<Vec<u8>> {
    match family {
        Family::Elite2 => elite2_reports(colors),
        Family::AlloyFps => fps_reports(colors),
        Family::AlloyElite => elite_reports(colors),
        Family::OriginsCore => core_packets(colors),
        Family::Eve => eve_packets(colors),
        Family::Origins2 => origins2_packets(colors),
        Family::Surge => vec![surge_report(colors)],
        Family::FpsPro => vec![fps_pro_report(color_at(colors, 0))],
        Family::Haste => haste_reports(color_at(colors, 0)),
        Family::Dart => vec![
            dart_packet(color_at(colors, 0), 0x10),
            dart_packet(color_at(colors, 1), 0x00),
        ],
        Family::Raid => vec![raid_report(colors)],
        Family::Quadcast => quadcast_packets(colors),
    }
}

fn write_packet(dev: &mut HidDevice, family: Family, packet: &[u8]) -> Result<(), DeviceError> {
    if feature_report(family) {
        dev.send_feature_report(packet).map_err(io)?;
    } else {
        dev.write(packet).map_err(io)?;
    }
    if family == Family::Quadcast {
        let mut echo = [0u8; 64];
        let _ = dev.read_timeout(&mut echo, 50);
    }
    Ok(())
}

fn transmit(state: &mut Shared, colors: &[Color]) -> Result<(), DeviceError> {
    let packets = packets_for(state.family, colors);
    let gap = packet_gap(state.family);
    if state.family == Family::Quadcast {
        let mut discard = [0u8; 64];
        for _ in 0..8 {
            if state.dev.read_timeout(&mut discard, 0).unwrap_or(0) == 0 {
                break;
            }
        }
    }
    for packet in &packets {
        write_packet(&mut state.dev, state.family, packet)?;
        if gap > Duration::ZERO {
            std::thread::sleep(gap);
        }
    }
    state.last = Some(colors.to_vec());
    state.sent = Instant::now();
    Ok(())
}

fn keepalive(shared: &Mutex<Shared>, stop: &AtomicBool, quiet: Duration, poll: Duration) {
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(poll);
        let Ok(mut state) = shared.lock() else {
            return;
        };
        let Some(frame) = state.last.clone() else {
            continue;
        };
        if state.sent.elapsed() < quiet {
            continue;
        }
        if let Err(err) = transmit(&mut state, &frame) {
            eprintln!("HyperX keepalive: {err}");
        }
    }
}

fn prepare(dev: &mut HidDevice, family: Family) -> Result<(), DeviceError> {
    match family {
        Family::OriginsCore => {
            let mut packet = [0u8; 65];
            packet[1] = 0xA7;
            packet[4] = 0x01;
            packet[5] = 255;
            dev.write(&packet).map_err(io)?;
        }
        Family::Eve => {
            let mut packet = [0u8; 65];
            packet[0] = 0x40;
            packet[1] = 0x01;
            packet[4] = 0xFF;
            dev.write(&packet).map_err(io)?;
        }
        _ => {}
    }
    Ok(())
}

impl Hyperx {
    pub fn open(
        api: &HidApi,
        info: &hidapi::DeviceInfo,
        detector: &str,
        name: &str,
    ) -> Result<Option<Self>, DeviceError> {
        let Some(family) = family(detector) else {
            return Ok(None);
        };
        let pid = info.product_id();
        if !pids(family).contains(&pid) {
            return Err(io(format!("unexpected pid {pid:#06x}")));
        }
        // Windows Haste lighting is the vendor interface. The other interfaces are the mouse.
        if family == Family::Haste && info.interface_number() != 3 {
            return Ok(None);
        }
        let mut dev = info.open_device(api).map_err(io)?;
        prepare(&mut dev, family)?;
        let leds = led_count(family);
        let sync = sync_mode(family);
        let positions = if family == Family::Quadcast {
            quadcast_positions()
        } else {
            Vec::new()
        };
        let shared = Arc::new(Mutex::new(Shared {
            dev,
            family,
            last: None,
            sent: Instant::now(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = keepalive_timing(family).map(|(quiet, poll)| {
            let (shared, stop) = (Arc::clone(&shared), Arc::clone(&stop));
            std::thread::spawn(move || keepalive(&shared, &stop, quiet, poll))
        });
        Ok(Some(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: sync,
                id: format!("hyperx-{:04x}", pid),
                vendor: "HyperX".into(),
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
            family,
            shared,
            stop,
            worker,
            positions,
        }))
    }
}

impl RgbDevice for Hyperx {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(category(self.family))
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        let mut state = self.shared.lock().map_err(io)?;
        if sync_mode(self.family) == DeviceSyncMode::StaticOnly
            && state.last.as_deref() == Some(colors)
        {
            return Ok(());
        }
        transmit(&mut state, colors)
    }
}

impl Drop for Hyperx {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red() -> Color {
        Color::new(255, 0, 0)
    }

    #[test]
    fn elite2_skips_and_pads_to_nine() {
        let reports = elite2_reports(&[red(); 128]);
        assert_eq!(reports.len(), 10);
        assert_eq!(reports[0][9], 0);
        assert_eq!(&reports[2][1 + 7 * 4..5 + 7 * 4], &[0x81, 0, 0, 0]);
        let short = elite2_reports(&[red()]);
        assert_eq!(short.len(), 10);
        assert_eq!(&short[1][1..5], &[0x81, 255, 0, 0]);
        assert_eq!(short[2][1], 0);
    }

    #[test]
    fn fps_and_elite_place_channels() {
        assert_eq!(KEY_OFFSET.len(), 106);
        let fps = fps_reports(&[Color::new(1, 2, 3)]);
        assert_eq!(fps[0][0x08], 1);
        assert_eq!(fps[1][0x08], 2);
        assert_eq!(fps[2][0x08], 3);
        assert_eq!(fps[0][1], 0x16);
        let mut colors = vec![Color::BLACK; 128];
        colors[106] = red();
        let elite = elite_reports(&colors);
        assert_eq!(elite[3][2], 0x04);
        assert_eq!(elite[3][0x08], 255);
        assert_eq!(elite[3][0x29], 0);
        assert_eq!(elite[3][0x39], 0);
    }

    #[test]
    fn origins_core_packs_green_red_blue() {
        assert_eq!(CORE_INDEX.len(), 89);
        let packets = core_packets(&[Color::new(9, 8, 7)]);
        assert_eq!(packets.len(), 7);
        assert_eq!(packets[0][1], 0xA2);
        assert_eq!(packets[0][4], 60);
        assert_eq!(packets[0][5], 8);
        assert_eq!(packets[0][21], 9);
        assert_eq!(packets[0][37], 7);
        assert_eq!(packets[6].len(), 25);
    }

    #[test]
    fn eve_and_origins2_use_the_44_reports() {
        let eve = eve_packets(&[Color::new(1, 2, 3); 10]);
        assert_eq!(&eve[0][..4], &[0x44, 0x01, 0x04, 0x00]);
        assert_eq!(&eve[1][4..7], &[1, 2, 3]);
        assert_eq!(eve[1][4 + 10 * 3], 0);
        let origins = origins2_packets(&[red(); 74]);
        assert_eq!(origins.len(), 5);
        assert_eq!(origins[4][2], 3);
        assert_eq!(origins[4][4 + 13 * 3], 255);
        assert_eq!(origins[4][4 + 14 * 3], 0);
    }

    #[test]
    fn mice_and_microphone_match_openrgb() {
        let surge = surge_report(&[Color::new(1, 2, 3); 33]);
        assert_eq!(surge[1], 0x14);
        assert_eq!(surge[0x08], 1);
        assert_eq!(surge[0x28], 2);
        assert_eq!(surge[0x48], 3);
        assert_eq!(&surge[0x6C..0x6F], &[1, 2, 3]);
        let pro = fps_pro_report(red());
        assert_eq!(&pro[..5], &[0x07, 0x0A, 255, 0, 0]);
        assert_eq!(pro[8], 0xA0);
        let haste = haste_reports(red());
        assert_eq!(&haste[0][1..3], &[0x04, 0xF2]);
        assert_eq!(haste[0][8], 0x02);
        assert_eq!(&haste[1][1..5], &[0x81, 255, 0, 0]);
        let dart = packets_for(Family::Dart, &[red(), Color::new(0, 255, 0)]);
        assert_eq!(dart[0][1], 0xD2);
        assert_eq!(dart[0][2], 0x10);
        assert_eq!(&dart[0][5..11], &[255, 0, 0, 255, 0, 0]);
        assert_eq!(dart[0][11], 0x64);
        assert_eq!(dart[1][2], 0x00);
        assert_eq!(&dart[1][5..8], &[0, 255, 0]);
        let raid = raid_report(&[red(), Color::new(0, 0, 4)]);
        assert_eq!(&raid[..9], &[0x07, 0x0A, 255, 0, 0, 0, 0, 4, 0xA0]);
        let mic = quadcast_packets(&[red(); 108]);
        assert_eq!(&mic[0][..3], &[0x44, 0x01, 0x06]);
        assert_eq!(mic.len(), 7);
        assert_eq!(&mic[1][4..7], &[255, 0, 0]);
        assert_eq!(mic[6][2], 5);
        assert_eq!(&mic[6][4 + 7 * 3..7 + 7 * 3], &[255, 0, 0]);
        assert_eq!(mic[6][4 + 8 * 3], 0);
        assert_eq!(QUAD_MAP.len(), 108);
        assert_eq!(quadcast_positions().len(), 108);
    }

    #[test]
    fn every_catalog_row_maps() {
        let expected = [
            (ELITE2, 4),
            (ORIGINS_CORE, 2),
            (ALLOY_FPS, 1),
            (ALLOY_ELITE, 1),
            (EVE, 1),
            (ORIGINS2, 1),
            (SURGE, 2),
            (FPS_PRO, 3),
            (HASTE, 4),
            (DART, 4),
            (RAID, 1),
            (QUADCAST, 1),
        ];
        for (detector, rows) in expected {
            let found: Vec<_> = crate::generated_ids::HID
                .iter()
                .filter(|row| row.6 == detector)
                .collect();
            assert_eq!(found.len(), rows, "{detector}");
            let kind = family(detector).unwrap();
            for row in found {
                assert!(pids(kind).contains(&(row.1 as u16)), "{:#06x}", row.1);
            }
        }
    }
}
