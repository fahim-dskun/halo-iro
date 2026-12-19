//! Read-gated USB motherboard lighting backends.
//! Protocol notes and attribution in docs/HARDWARE_PLAYBOOK.md.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceDescriptor, DeviceError, DeviceSyncMode, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::collections::HashSet;
use std::sync::Mutex;

const GIGABYTE_VID: u16 = 0x048d;
const GIGABYTE_GC_VID: u16 = 0x0414;
const ASUS_VID: u16 = 0x0b05;
const MSI_VID: u16 = 0x1462;
const MSI_COMMON_VID: u16 = 0x0db0;
const ASROCK_VID: u16 = 0x26ce;
const ASROCK_POLYCHROME_PID: u16 = 0x01a2;
const ASROCK_DESKMINI_PID: u16 = 0x01a6;

/// The Aura Terminal is the addressable `0xEC 0x40` path already opened here.
const AURA_TERMINAL: &str = "DetectAsusAuraUSBTerminal";
/// The Strix LC III is an Aura mainboard controller and needs the same `SetGen1` setup.
const AURA_LIQUID: &str = "DetectAsusAuraUSBLiquidCoolers";

const ASROCK_ZONE_NAMES: [&str; 8] = [
    "RGB LED 1",
    "RGB LED 2",
    "ARGB 1",
    "ARGB 2",
    "PCH",
    "IO Cover",
    "PCB",
    "ARGB 3 / Audio",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoardFamily {
    GigabyteLegacy,
    AsusAura,
    MsiMysticLight,
    AsrockPolychrome,
}

enum Protocol {
    GigabyteLegacy,
    AsusAura {
        aura_layout: Option<(u8, u8)>,
        direct: [bool; 4],
        previous: [usize; 4],
    },
    MsiMysticLight {
        report_len: usize,
        zone_offsets: Vec<usize>,
        packet: Vec<u8>,
    },
    Msi761([(&'static str, u8, u8, usize); 6], Option<[u8; 6]>),
    AsrockPolychrome {
        zones: Vec<AsrockZone>,
        frames: Vec<Vec<Color>>,
    },
}

#[derive(Debug, Clone, Copy)]
struct AsrockZone {
    zone_type: u8,
    rgswap: bool,
}

struct Board {
    handle: Mutex<HidDevice>,
    descriptor: DeviceDescriptor,
    protocol: Protocol,
}

fn io(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(e.to_string())
}

fn classify_parts(
    vid: u16,
    pid: u16,
    usage_page: u16,
    usage: u16,
    product: Option<&str>,
) -> Option<BoardFamily> {
    crate::registry::motherboard(vid, pid)?;
    match (vid, pid) {
        (GIGABYTE_VID, 0x5702 | 0x8297 | 0x8950) | (GIGABYTE_GC_VID, 0xa100)
            if usage_page == 0xff89 && usage == 0xcc =>
        {
            Some(BoardFamily::GigabyteLegacy)
        }
        (ASUS_VID, 0x19af) if (usage_page, usage) == (0xff72, 0xa1) => Some(BoardFamily::AsusAura),
        (
            ASUS_VID,
            0x1867 | 0x1872 | 0x1889 | 0x18a3 | 0x18a5 | 0x18f3 | 0x1939 | 0x1a52 | 0x1aa6 | 0x1b29
            | 0x1bed,
        ) if usage_page >= 0xff00 => Some(BoardFamily::AsusAura),
        (MSI_VID | MSI_COMMON_VID, _)
            if usage_page >= 0xff00
                || (usage_page == 0x0001
                    && (usage == 0
                        || product.is_some_and(|s| s.to_ascii_lowercase().contains("mystic")))) =>
        {
            Some(BoardFamily::MsiMysticLight)
        }
        (ASROCK_VID, ASROCK_POLYCHROME_PID | ASROCK_DESKMINI_PID)
            if usage_page >= 0xff00 || (usage_page == 0x0001 && usage == 0x0000) =>
        {
            Some(BoardFamily::AsrockPolychrome)
        }
        _ => None,
    }
}

fn classify_info(d: &DeviceInfo) -> Option<BoardFamily> {
    classify_parts(
        d.vendor_id(),
        d.product_id(),
        d.usage_page(),
        d.usage(),
        d.product_string(),
    )
}

fn legacy_identity(pid: u16, p: &[u8]) -> bool {
    let prefix: &[u8] = match pid {
        0x5702 => b"IT5702-GIGABYTE",
        0x8297 | 0x8950 | 0xa100 => b"IT8297-GIGABYTE",
        _ => return false,
    };
    p.len() == 64
        && (p[0] == 0xcc || p[0] == 0)
        && p[1] == 1
        && (p[12..].starts_with(prefix)
            || (pid == 0x5702 && p[12..].starts_with(b"IT8297-GIGABYTE")))
}

fn legacy_color(channel: usize, c: Color) -> [u8; 64] {
    let mut p = [0; 64];
    p[..3].copy_from_slice(&[0xcc, 0x20 + channel as u8, 1 << channel]);
    p[11..17].copy_from_slice(&[1, 90, 0, c.b, c.g, c.r]);
    p
}

fn output(h: &HidDevice, p: &[u8]) -> Result<(), DeviceError> {
    if h.write(p).map_err(io)? != p.len() {
        return Err(io("Short HID report"));
    }
    Ok(())
}

fn aura_query(h: &HidDevice, op: u8) -> Result<[u8; 65], DeviceError> {
    let mut p = [0; 65];
    p[..2].copy_from_slice(&[0xec, op]);
    output(h, &p)?;
    for _ in 0..4 {
        let mut r = [0; 65];
        let n = h.read_timeout(&mut r, 40).map_err(io)?;
        // Report ID EC is part of the 65 bytes on Windows. Some transports prefix zero.
        if n == 65 && r[0] == 0 && r[1] == 0xec {
            r.copy_within(1..65, 0);
        }
        if n >= 64 && r[..2] == [0xec, op & 0x7f] {
            return Ok(r);
        }
    }
    Err(io("Unrecognized Aura reply"))
}

fn aura_lengths(config: &[u8; 65]) -> Option<Vec<usize>> {
    let table = &config[4..64];
    if config[..2] != [0xec, 0x30] || !(1..=4).contains(&table[2]) {
        return None;
    }
    (0..table[2] as usize)
        .map(|i| {
            let count = table[6 + i * 6] as usize;
            match count {
                0 | 255 => Some(30),
                1..=254 => Some(count),
                _ => None,
            }
        })
        .collect()
}

fn argb_gamma(c: Color) -> Color {
    let curve = |v: u8| -> u8 {
        if v == 0 || v == 255 {
            return v;
        }
        ((f32::from(v) / 255.0).powf(1.55) * 255.0)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color::new(curve(c.r), curve(c.g), curve(c.b))
}

fn aura_packet(channel: usize, offset: usize, colors: &[Color], last: bool) -> [u8; 65] {
    let mut p = [0; 65];
    p[..5].copy_from_slice(&[
        0xec,
        0x40,
        channel as u8 | if last { 0x80 } else { 0 },
        offset as u8,
        colors.len() as u8,
    ]);
    for (rgb, c) in p[5..].as_chunks_mut::<3>().0.iter_mut().zip(colors) {
        *rgb = [c.r, c.g, c.b];
    }
    p
}

/// Common PID `0x0076` covers both 185-byte boards and 800-series headers.
/// A successful 185/162/112-byte `0x52` report stays on the legacy controller.
fn msi_modern_headers(vid: u16, pid: u16, report: Option<(usize, u8)>) -> bool {
    vid == MSI_COMMON_VID
        && pid == 0x0076
        && report.is_none_or(|(n, id)| msi_layout(n, &[id]).is_none())
}

fn msi_layout(report_len: usize, buf: &[u8]) -> Option<(usize, Vec<(&'static str, usize)>)> {
    if buf.first().copied() != Some(0x52) {
        return None;
    }
    let normalized = match report_len {
        112 | 113 => 112,
        162 | 163 => 162,
        185 | 186 => 185,
        _ => return None,
    };
    let zones = match normalized {
        185 => vec![
            ("JRGB 1", 1),
            ("JRAINBOW 1", 31),
            ("JRAINBOW 2", 42),
            ("Onboard LED", 74),
            ("JRGB 2", 174),
        ],
        162 => vec![
            ("JRGB 1", 1),
            ("JRAINBOW 1", 11),
            ("Onboard LED", 41),
            ("JRGB 2", 151),
        ],
        112 => vec![("JRGB 1", 1), ("JRAINBOW 1", 11), ("Onboard LED", 41)],
        _ => return None,
    };
    Some((normalized, zones))
}

fn msi_write_zone(packet: &mut [u8], offset: usize, color: Color) {
    if offset + 10 > packet.len() {
        return;
    }
    let z = &mut packet[offset..offset + 10];
    z[0] = 0x01; // MSI_MODE_STATIC
    z[1] = color.r;
    z[2] = color.g;
    z[3] = color.b;
    z[4] = 0x28; // 100% brightness (10 << 2), low speed
    z[5..8].fill(0);
    z[8] |= 0x80; // MSI_COLOR_FLAG_USE_CUSTOM_COLOR
    z[9] = 0x00;
    if let Some(save) = packet.last_mut() {
        *save = 0x00; // Volatile only: never persist to MCU flash on live updates.
    }
}

fn asrock_read_header(h: &HidDevice, cfg: u8) -> Result<[u8; 64], DeviceError> {
    let mut req = [0u8; 65];
    req[1] = 0x14; // POLYCHROME_USB_READ_HEADER
    req[3] = cfg;
    output(h, &req)?;
    let mut resp = [0u8; 64];
    let n = h.read_timeout(&mut resp, 80).map_err(io)?;
    if n < 12 {
        return Err(io("Short Polychrome header reply"));
    }
    Ok(resp)
}

fn parse_asrock_zones(
    led_counts: &[u8],
    rgswap_byte: u8,
    header1_mask: u8,
) -> Option<Vec<(String, usize, AsrockZone)>> {
    if led_counts.len() < 8 || header1_mask == 0 {
        return None;
    }
    let mut zones = Vec::new();
    for (idx, &count) in led_counts[..8].iter().enumerate() {
        if count == 0x1e || ((header1_mask >> idx) & 1) == 0 {
            continue;
        }
        let n = usize::from(count);
        if !(1..=100).contains(&n) {
            return None;
        }
        zones.push((
            ASROCK_ZONE_NAMES[idx].to_string(),
            n,
            AsrockZone {
                zone_type: idx as u8,
                rgswap: ((rgswap_byte >> idx) & 1) != 0,
            },
        ));
    }
    (!zones.is_empty()).then_some(zones)
}

/// Polychrome USB packs physical pixels contiguously, then pads to the
/// advertised capacity of all zones plus eight pixels. Never rewrite RGSwap.
fn asrock_direct(zones: &[AsrockZone], frames: &[Vec<Color>]) -> Vec<[u8; 65]> {
    let mut data = Vec::new();
    let mut capacity = 8;
    for (zone, frame) in zones.iter().zip(frames) {
        capacity += if matches!(zone.zone_type, 2 | 3 | 7) {
            100
        } else {
            frame.len()
        };
        for c in frame {
            data.extend(if zone.rgswap {
                [c.r, c.g, c.b]
            } else {
                [c.g, c.r, c.b]
            });
        }
    }
    data.resize(capacity * 3, 0);
    let mut reports = Vec::new();
    let mut remaining = data.as_slice();
    while !remaining.is_empty() {
        let mut p = [0; 65];
        p[1] = 0x10;
        p[3] = 0xff;
        p[64] = 0x65;
        let start = if reports.is_empty() {
            p[4] = 0xe3;
            p[7] = 0xff;
            9
        } else {
            p[4] = 0xe4;
            5
        };
        let n = remaining.len().min(if start == 9 { 54 } else { 57 });
        p[start..start + n].copy_from_slice(&remaining[..n]);
        reports.push(p);
        remaining = &remaining[n..];
    }
    reports
}

fn asrock_zone_packet(zone: AsrockZone, c: Color) -> [u8; 65] {
    let mut p = [0u8; 65];
    p[1] = 0x10; // POLYCHROME_USB_SET_ZONE
    p[3] = zone.zone_type;
    p[4] = 0x01; // POLYCHROME_USB_MODE_STATIC
    if zone.rgswap {
        p[5] = c.r;
        p[6] = c.g;
    } else {
        p[5] = c.g;
        p[6] = c.r;
    }
    p[7] = c.b;
    p[8] = 0xe0; // default speed
    p[9] = 0xff; // full brightness
    p[10] = 0x00;
    p
}

fn probe(api: &HidApi, d: &DeviceInfo, family: BoardFamily) -> Result<Board, DeviceError> {
    let h = d.open_device(api).map_err(io)?;
    let v = h.get_device_info().map_err(io)?;
    if classify_info(&v) != Some(family)
        || v.path() != d.path()
        || v.product_id() != d.product_id()
        || v.vendor_id() != d.vendor_id()
    {
        return Err(io("USB identity changed"));
    }
    let pid = d.product_id();
    let mut mode = match family {
        BoardFamily::MsiMysticLight | BoardFamily::AsrockPolychrome => DeviceSyncMode::StaticOnly,
        BoardFamily::GigabyteLegacy | BoardFamily::AsusAura => DeviceSyncMode::FullDynamic,
    };

    let (vendor, model, channels, protocol) = match family {
        BoardFamily::AsusAura => {
            let fw = aura_query(&h, 0x82)?;
            let name = std::str::from_utf8(&fw[2..18])
                .map_err(io)?
                .trim_end_matches('\0');
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_graphic() || b == b' ') {
                return Err(io("Unknown Aura firmware"));
            }
            let table = aura_query(&h, 0xb0)?;
            let lengths = aura_lengths(&table).ok_or_else(|| io("Unknown Aura header topology"))?;
            let fixed = table[4 + 0x1b];
            // Only recognized mainboard controllers with a representable effect-color mask.
            let aura_layout = (matches!(pid, 0x18f3 | 0x1939 | 0x19af | 0x1aa6 | 0x1bed | 0x1b29)
                && fixed as usize + lengths.len() <= 16)
                .then_some((
                    u8::from(fixed > 0 && !name.starts_with("AULA3-AR32")),
                    fixed,
                ));
            let _ = match pid {
                0x1889 => AURA_TERMINAL,
                0x1b29 => AURA_LIQUID,
                _ => "",
            };
            let channels = lengths
                .into_iter()
                .enumerate()
                .map(|(index, n)| ChannelInfo {
                    index,
                    default_sync_mode: mode,
                    hardware_label: format!("ARGB {}", index + 1),
                    default_led_count: n,
                    max_led_count: n.max(120),
                    resizable: true,
                    requires_user_mapping: true,
                })
                .collect();
            (
                "ASUS",
                format!("Aura {name}"),
                channels,
                Protocol::AsusAura {
                    aura_layout,
                    direct: [false; 4],
                    previous: [0; 4],
                },
            )
        }
        BoardFamily::GigabyteLegacy => {
            let mut p = [0; 64];
            p[..2].copy_from_slice(&[0xcc, 0x60]);
            h.send_feature_report(&p).map_err(io)?;
            let mut reply = [0; 64];
            reply[0] = 0xcc;
            let n = h.get_feature_report(&mut reply).map_err(io)?;
            if !legacy_identity(pid, &reply[..n]) {
                return Err(io("Unknown Gigabyte firmware"));
            }
            let mut channels: Vec<ChannelInfo> = (0..8)
                .map(|index| ChannelInfo {
                    index,
                    default_sync_mode: mode,
                    hardware_label: format!("LED{}", index + 1),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: true,
                })
                .collect();
            // IT8297/IT5702 also expose addressable ARGB headers at commands 0x58/0x59 on channels 8 & 9.
            if matches!(pid, 0x5702 | 0x8297 | 0x8950 | 0xa100) && reply[8] > 0 {
                for strip in 0..2 {
                    channels.push(ChannelInfo {
                        index: 8 + strip,
                        default_sync_mode: mode,
                        hardware_label: format!("ARGB {}", strip + 1),
                        default_led_count: 12,
                        max_led_count: 120,
                        resizable: true,
                        requires_user_mapping: true,
                    });
                }
            }
            (
                "Gigabyte",
                format!("IT{pid:04X}"),
                channels,
                Protocol::GigabyteLegacy,
            )
        }
        BoardFamily::MsiMysticLight => {
            let mut buf = [0u8; 186];
            buf[0] = 0x52;
            // PID 0x0076 is shared by 185-byte boards and newer 800-series boards.
            // OpenRGB chooses the controller from the 0x52 report length.
            let legacy = h.get_feature_report(&mut buf);
            let modern = msi_modern_headers(
                d.vendor_id(),
                pid,
                legacy.as_ref().ok().map(|n| (*n, buf[0])),
            );
            match legacy {
                Ok(n) if msi_layout(n, &buf[..n.min(buf.len())]).is_some() => {
                    let (report_len, zones) = msi_layout(n, &buf[..n])
                        .ok_or_else(|| io("Unsupported MSI Mystic Light report layout"))?;
                    let mut zone_offsets = Vec::with_capacity(zones.len());
                    let mut channels = Vec::with_capacity(zones.len());
                    for (index, (label, offset)) in zones.into_iter().enumerate() {
                        zone_offsets.push(offset);
                        channels.push(ChannelInfo {
                            index,
                            default_sync_mode: mode,
                            hardware_label: label.into(),
                            default_led_count: 1,
                            max_led_count: 1,
                            resizable: false,
                            requires_user_mapping: true,
                        });
                    }
                    (
                        "MSI",
                        "Mystic Light Motherboard".to_string(),
                        channels,
                        Protocol::MsiMysticLight {
                            report_len,
                            zone_offsets,
                            packet: buf[..report_len].to_vec(),
                        },
                    )
                }
                _ => {
                    let mut setup = [0u8; 761];
                    setup[0] = if modern { 0x51 } else { 0x52 };
                    let size = if modern { 500 } else { 761 };
                    let n = h.get_feature_report(&mut setup[..size]).map_err(io)?;
                    if (modern && (n < 1 || setup[0] != 0x51)) || (!modern && n < 761) {
                        return Err(io("Unsupported MSI Mystic Light report layout"));
                    }
                    if modern {
                        mode = DeviceSyncMode::FullDynamic;
                    }
                    let zone_defs: [(&str, u8, u8, usize); 6] = [
                        ("JARGB 1", 0x04, 0, 12),
                        ("JARGB 2", 0x04, 1, 12),
                        ("JARGB 3", 0x04, 2, 12),
                        ("JAF", 0x08, 0, 12),
                        ("JPIPE 1", 0x06, 0, 8),
                        ("JRGB 1", 0x02, 0, 1),
                    ];
                    let channels = zone_defs
                        .iter()
                        .enumerate()
                        .map(|(index, (label, _, _, count))| ChannelInfo {
                            index,
                            default_sync_mode: mode,
                            hardware_label: (*label).into(),
                            default_led_count: *count,
                            max_led_count: if *label == "JRGB 1" { 1 } else { 240 },
                            resizable: *label != "JRGB 1",
                            requires_user_mapping: true,
                        })
                        .collect();
                    (
                        "MSI",
                        "Mystic Light 761 Motherboard".to_string(),
                        channels,
                        Protocol::Msi761(zone_defs, modern.then_some([0; 6])),
                    )
                }
            }
        }
        BoardFamily::AsrockPolychrome => {
            let counts = asrock_read_header(&h, 0x02)?;
            let rgswap = asrock_read_header(&h, 0x03)?[4];
            let header1 = asrock_read_header(&h, 0x01)?[4];
            let parsed = parse_asrock_zones(&counts[4..12], rgswap, header1)
                .ok_or_else(|| io("Unknown ASRock Polychrome header topology"))?;
            let mut zones = Vec::with_capacity(parsed.len());
            let mut channels = Vec::with_capacity(parsed.len());
            for (index, (label, count, zone)) in parsed.into_iter().enumerate() {
                zones.push(zone);
                channels.push(ChannelInfo {
                    index,
                    default_sync_mode: mode,
                    hardware_label: label,
                    default_led_count: count,
                    max_led_count: count,
                    resizable: false,
                    requires_user_mapping: true,
                });
            }
            let frames = channels
                .iter()
                .map(|ch| vec![Color::BLACK; ch.default_led_count])
                .collect();
            (
                "ASRock",
                "Polychrome USB Motherboard".to_string(),
                channels,
                Protocol::AsrockPolychrome { frames, zones },
            )
        }
    };

    Ok(Board {
        handle: Mutex::new(h),
        protocol,
        descriptor: DeviceDescriptor {
            is_webhid_peripheral: false,
            default_sync_mode: mode,
            id: format!("board-{:04x}-{pid:04x}", d.vendor_id()),
            vendor: vendor.into(),
            model,
            bus: DeviceBus::UsbHid,
            requires_pawnio: false,
            fully_supported: true,
            channels,
        },
    })
}

impl RgbDevice for Board {
    fn handoff_channel(
        &mut self,
        ch: usize,
        s: &halo_core_types::Handoff,
    ) -> Result<(), DeviceError> {
        use halo_core_types::EffectSpec;
        if ch >= self.descriptor.channels.len() {
            return Err(DeviceError::InvalidChannel(ch));
        }
        let breath = match s.effect {
            EffectSpec::BreathingHalo { .. } => true,
            EffectSpec::SpectrumWave { .. } | EffectSpec::RainbowCycle { .. } => false,
            _ => return Ok(()),
        };
        let h = self.handle.get_mut().map_err(io)?;
        match &mut self.protocol {
            Protocol::GigabyteLegacy => {
                if let Some(p) = crate::gigabyte_ite::onboard_report(ch as u8, s) {
                    h.send_feature_report(&p).map_err(io)?;
                    let mut apply = [0; 64];
                    apply[..3].copy_from_slice(&[0xcc, 0x28, p[2]]);
                    h.send_feature_report(&apply).map_err(io)?;
                }
            }
            Protocol::AsusAura {
                aura_layout: Some((first, fixed)),
                ..
            } => {
                let mut mode = [0; 65];
                mode[..6].copy_from_slice(&[
                    0xec,
                    0x35,
                    *first + ch as u8,
                    0,
                    0,
                    if breath { 2 } else { 5 },
                ]);
                output(h, &mode)?;
                let index = usize::from(*fixed) + ch;
                let mut color = [0; 65];
                color[..2].copy_from_slice(&[0xec, 0x36]);
                color[2..4].copy_from_slice(&(1u16 << index).to_be_bytes());
                let c = s.primary.scale(s.brightness);
                color[5 + index * 3..8 + index * 3].copy_from_slice(&[c.r, c.g, c.b]);
                output(h, &color)?;
            }
            Protocol::AsusAura {
                aura_layout: None, ..
            } => (),
            Protocol::MsiMysticLight {
                zone_offsets,
                packet,
                ..
            } => {
                let offset = zone_offsets[ch];
                msi_write_zone(packet, offset, s.primary);
                packet[offset] = if breath { 2 } else { 9 };
                let speed = if s.speed < 0.75 {
                    0
                } else if s.speed > 1.5 {
                    2
                } else {
                    1
                };
                packet[offset + 4] = ((s.brightness * 10.).round() as u8) << 2 | speed;
                if !breath {
                    packet[offset + 8] &= !0x80
                }
                h.send_feature_report(packet).map_err(io)?;
            }
            Protocol::AsrockPolychrome { zones, .. } => {
                let mut p = asrock_zone_packet(zones[ch], s.primary.scale(s.brightness));
                p[4] = if breath { 2 } else { 0x0e };
                p[8] = (255. - 31. * s.speed).clamp(0., 255.) as u8;
                output(h, &p)?;
                let _ = h.read_timeout(&mut [0; 64], 40);
            }
            Protocol::Msi761(..) => {}
        }
        Ok(())
    }
    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        // Aura reports its channel lengths via 0xB0. Fixed zones report their topology.
        (!info.resizable || matches!(self.protocol, Protocol::AsusAura { .. }))
            .then_some(info.default_led_count)
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn write_channel(&mut self, ch: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let info = self
            .descriptor
            .channels
            .get(ch)
            .ok_or(DeviceError::InvalidChannel(ch))?;
        if colors.is_empty() || colors.len() > info.max_led_count {
            return Err(io("Invalid board LED count"));
        }
        let h = self.handle.get_mut().map_err(io)?;
        match &mut self.protocol {
            Protocol::GigabyteLegacy => {
                if ch >= 8 {
                    // Addressable ARGB headers (`0x58` for ARGB1, `0x59` for ARGB2).
                    let cmd = if ch == 8 { 0x58u8 } else { 0x59u8 };
                    for (idx, chunk) in colors.chunks(19).enumerate() {
                        let mut p = [0u8; 64];
                        p[0] = 0xcc;
                        p[1] = cmd;
                        p[2..4].copy_from_slice(&((idx * 57) as u16).to_le_bytes());
                        p[4] = (chunk.len() * 3) as u8;
                        for (slot, c) in p[5..].as_chunks_mut::<3>().0.iter_mut().zip(chunk) {
                            slot.copy_from_slice(&[c.g, c.r, c.b]);
                        }
                        h.send_feature_report(&p).map_err(io)?;
                    }
                    let mut commit = [0; 64];
                    commit[..3].copy_from_slice(&[0xcc, 0x28, 0xff]);
                    h.send_feature_report(&commit).map_err(io)
                } else {
                    h.send_feature_report(&legacy_color(ch, colors[0]))
                        .map_err(io)?;
                    let mut commit = [0; 64];
                    commit[..3].copy_from_slice(&[0xcc, 0x28, 0xff]);
                    h.send_feature_report(&commit).map_err(io)
                }
            }
            Protocol::AsusAura {
                direct,
                previous,
                aura_layout,
            } => {
                if !direct[ch] {
                    if aura_layout.is_some() && !direct.iter().any(|v| *v) {
                        // Volatile mainboard selection of direct ARGB control, once per handle.
                        let mut select = [0; 65];
                        select[..5].copy_from_slice(&[0xec, 0x52, 0x53, 0, 1]);
                        output(h, &select)?;
                    }
                    let first = aura_layout.map_or(1, |t| t.0);
                    let mut mode = [0; 65];
                    mode[..6].copy_from_slice(&[0xec, 0x35, ch as u8 + first, 0, 0, 0xff]);
                    output(h, &mode)?;
                    direct[ch] = true;
                }
                let mut frame = vec![Color::BLACK; colors.len().max(previous[ch])];
                for (dst, &src) in frame.iter_mut().zip(colors.iter()) {
                    *dst = argb_gamma(src);
                }
                for (i, chunk) in frame.chunks(20).enumerate() {
                    output(
                        h,
                        &aura_packet(ch, i * 20, chunk, i * 20 + chunk.len() == frame.len()),
                    )?;
                }
                previous[ch] = colors.len();
                Ok(())
            }
            Protocol::MsiMysticLight {
                report_len,
                zone_offsets,
                packet,
            } => {
                let offset = *zone_offsets
                    .get(ch)
                    .ok_or(DeviceError::InvalidChannel(ch))?;
                msi_write_zone(packet, offset, colors[0]);
                h.send_feature_report(&packet[..*report_len]).map_err(io)
            }
            Protocol::Msi761(defs, sizes) => {
                let (_, hdr0, hdr1, _) = *defs.get(ch).ok_or(DeviceError::InvalidChannel(ch))?;
                let count = colors.len().min(240);
                if let Some(previous) = sizes {
                    if previous[ch] != count as u8 {
                        let mut next = *previous;
                        next[ch] = count as u8;
                        h.send_feature_report(&msi_setup(next)).map_err(io)?;
                        *previous = next;
                    }
                }
                h.send_feature_report(&msi_frame(hdr0, hdr1, colors))
                    .map_err(io)
            }
            Protocol::AsrockPolychrome { zones, frames } => {
                if colors.len() != frames[ch].len() {
                    return Err(io("Unexpected Polychrome frame length"));
                }
                frames[ch].copy_from_slice(colors);
                if frames.iter().any(|f| f.windows(2).any(|w| w[0] != w[1])) {
                    // Direct packets always carry the complete, read-qualified layout.
                    for packet in asrock_direct(zones, frames) {
                        output(h, &packet)?;
                        let _ = h.read_timeout(&mut [0; 64], 40);
                    }
                    return Ok(());
                }
                let zone = *zones.get(ch).ok_or(DeviceError::InvalidChannel(ch))?;
                output(h, &asrock_zone_packet(zone, colors[0]))?;
                let mut ack = [0u8; 64];
                let _ = h.read_timeout(&mut ack, 40);
                Ok(())
            }
        }
    }
}

pub fn discover(
    api: &HidApi,
    yielded: &impl Fn(u16, u16) -> bool,
    claimed: &mut Vec<String>,
    devices: &mut Vec<Box<dyn RgbDevice>>,
) {
    let mut seen_pairs: HashSet<(u16, u16)> = HashSet::new();
    let mut candidates: Vec<_> = api
        .device_list()
        .filter_map(|d| classify_info(d).map(|f| (d, f)))
        .collect();

    // Composite boards can expose multiple vendor collections under the same PID.
    candidates.sort_by_key(|(d, _)| (d.usage_page(), d.usage()) != (0xff72, 0x00a1));
    for (d, family) in candidates {
        let vid = d.vendor_id();
        let pid = d.product_id();
        if yielded(vid, pid)
            || claimed.contains(&format!("{vid:04x}:{pid:04x}"))
            || seen_pairs.contains(&(vid, pid))
        {
            continue;
        }
        match probe(api, d, family) {
            Ok(board) => {
                seen_pairs.insert((vid, pid));
                claimed.push(format!("{vid:04x}:{pid:04x}"));
                devices.push(Box::new(board));
            }
            Err(e) => eprintln!("Skipping {vid:04x}:{pid:04x}: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendor_matching_guards_usage_pages_and_excludes_peripherals() {
        assert_eq!(
            classify_parts(0x048d, 0x5702, 0xff89, 0xcc, None),
            Some(BoardFamily::GigabyteLegacy)
        );
        assert_eq!(classify_parts(0x048d, 0x8297, 0xff89, 0x10, None), None);
        for pid in [0x18f3, 0x1939, 0x1a52, 0x1aa6, 0x1bed] {
            assert_eq!(
                classify_parts(0x0b05, pid, 0xff72, 0xa1, Some("AURA LED Controller")),
                Some(BoardFamily::AsusAura)
            );
            assert_eq!(
                classify_parts(0x0b05, pid, 0x0001, 0x06, Some("AURA LED Controller")),
                None
            );
        }
        assert_eq!(
            classify_parts(0x0b05, 0x19af, 0xff72, 0x00a1, None),
            Some(BoardFamily::AsusAura)
        );
        assert_eq!(
            classify_parts(0x1462, 0x7d75, 0xff00, 0x01, Some("MYSTIC LIGHT")),
            Some(BoardFamily::MsiMysticLight)
        );
        assert_eq!(
            classify_parts(0x0db0, 0x0076, 0x0001, 0x00, Some("MSI Mystic Light")),
            Some(BoardFamily::MsiMysticLight)
        );
        // Gaming mouse under MSI VID with generic HID usage must not match.
        assert_eq!(
            classify_parts(0x1462, 0x9999, 0x0001, 0x02, Some("Clutch GM41")),
            None
        );
        assert_eq!(
            classify_parts(0x26ce, 0x01a2, 0xff00, 0x01, None),
            Some(BoardFamily::AsrockPolychrome)
        );
        assert_eq!(classify_parts(0x26ce, 0x01a2, 0x0001, 0x06, None), None);
        assert_eq!(AURA_TERMINAL, "DetectAsusAuraUSBTerminal");
        assert_eq!(AURA_LIQUID, "DetectAsusAuraUSBLiquidCoolers");
        assert_eq!(
            classify_parts(0x0b05, 0x1889, 0xff72, 0xa1, None),
            Some(BoardFamily::AsusAura)
        );
        assert_eq!(
            classify_parts(0x0b05, 0x1b29, 0xff72, 0xa1, None),
            Some(BoardFamily::AsusAura)
        );
    }

    #[test]
    fn legacy_probes_reject_cross_model_and_short_replies() {
        for pid in [0x5702, 0x8297] {
            let mut p = [0; 64];
            p[0] = 0xcc;
            p[1] = 1;
            p[12..27].copy_from_slice(format!("IT{pid:04X}-GIGABYTE").as_bytes());
            assert!(legacy_identity(pid, &p));
            assert!(!legacy_identity(0x5711, &p));
            if pid == 0x8297 {
                p[0] = 0;
                assert!(legacy_identity(0x5702, &p));
            }
            assert!(!legacy_identity(pid, &p[..32]));
            p[12] = 0;
            assert!(!legacy_identity(pid, &p));
        }
        let p = legacy_color(6, Color::new(1, 2, 3));
        assert_eq!(&p[..3], &[0xcc, 0x26, 0x40]);
        assert_eq!(&p[14..17], &[3, 2, 1]);
    }

    #[test]
    fn gen2_aura_uses_header_count_even_when_passive_lengths_are_zero() {
        assert_eq!(
            classify_parts(0xb05, 0x1bed, 0xff72, 0xa1, None),
            Some(BoardFamily::AsusAura)
        );
        assert_eq!(classify_parts(0xb05, 0x19af, 0xff72, 2, Some("Aura")), None);
        let mut cfg = [0; 65];
        cfg[..2].copy_from_slice(&[0xec, 0x30]);
        cfg[6] = 2;
        cfg[10] = 12;
        assert_eq!(aura_lengths(&cfg), Some(vec![12, 30]));
        cfg[16] = 42;
        assert_eq!(aura_lengths(&cfg), Some(vec![12, 42]));
        assert_eq!(
            &aura_packet(1, 20, &[Color::WHITE; 2], true)[..5],
            &[0xec, 0x40, 0x81, 20, 2]
        );
        assert_eq!(aura_packet(1, 0, &[Color::WHITE; 20], false)[2], 1);
    }

    #[test]
    fn polychrome_direct_keeps_zone_order_and_chunk_boundaries() {
        let zones = [
            AsrockZone {
                zone_type: 2,
                rgswap: false,
            },
            AsrockZone {
                zone_type: 4,
                rgswap: true,
            },
        ];
        let frames = [vec![Color::new(1, 2, 3); 18], vec![Color::new(4, 5, 6)]];
        let p = asrock_direct(&zones, &frames);
        assert_eq!(&p[0][9..12], &[2, 1, 3]);
        assert_eq!(&p[0][60..63], &[2, 1, 3]);
        assert_eq!(&p[1][5..8], &[4, 5, 6]);
        assert_eq!(p[0][4], 0xe3);
        assert!(p[1..]
            .iter()
            .all(|b| b[4] == 0xe4 && b[1] == 0x10 && b[64] == 0x65));
    }

    #[test]
    fn msi_and_asrock_probes_reject_invalid_reports_and_keep_writes_volatile() {
        let mut bad_msi = [0u8; 185];
        assert!(msi_layout(185, &bad_msi).is_none());
        bad_msi[0] = 0x52;
        assert!(msi_layout(64, &bad_msi[..64]).is_none());
        let (len, zones) = msi_layout(185, &bad_msi).unwrap();
        assert_eq!(len, 185);
        assert_eq!(zones.len(), 5);

        let mut pkt = vec![0u8; 185];
        pkt[0] = 0x52;
        pkt[184] = 0x01; // even if readback had save flag set, write must clear it
        msi_write_zone(&mut pkt, 1, Color::new(11, 22, 33));
        assert_eq!(&pkt[1..6], &[0x01, 11, 22, 33, 0x28]);
        assert_eq!(pkt[9], 0x80);
        assert_eq!(pkt[184], 0x00);

        assert!(parse_asrock_zones(&[0x1e; 8], 0, 0).is_none());
        assert!(parse_asrock_zones(&[120, 0x1e, 0, 0, 0, 0, 0, 0], 0, 0x01).is_none());
        let parsed =
            parse_asrock_zones(&[0x1e, 0x1e, 24, 0x1e, 8, 0x1e, 0x1e, 0x1e], 0x10, 0x14).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, "ARGB 1");
        assert!(!parsed[0].2.rgswap);
        assert_eq!(parsed[1].0, "PCH");
        assert!(parsed[1].2.rgswap);
        let p = asrock_zone_packet(parsed[0].2, Color::new(10, 20, 30));
        assert_eq!(&p[1..10], &[0x10, 0, 2, 1, 20, 10, 30, 0xe0, 0xff]);
    }
}
// Report 0x50 only changes when a zone size changes. Byte 289 stays zero.
fn msi_setup(sizes: [u8; 6]) -> [u8; 290] {
    let mut data = [0; 290];
    data[0] = 0x50;
    for (i, row) in data[1..289].as_chunks_mut::<16>().0.iter_mut().enumerate() {
        row[0] = 9;
        row[14] = 0x94;
        row[15] = 30;
        let zone = match i {
            0..=4 => i,
            9 => 5,
            _ => continue,
        };
        row[13] = 3;
        row[14] = if i < 4 { 0x15 } else { 0x95 };
        row[15] = if sizes[zone] > 0 {
            sizes[zone]
        } else if i < 4 {
            120
        } else {
            30
        };
    }
    data
}
fn msi_frame(group: u8, index: u8, colors: &[Color]) -> [u8; 761] {
    let mut data = [0; 761];
    let count = colors.len().min(240);
    data[..7].copy_from_slice(&[0x51, 9, group, index, 0, 0, count as u8]);
    for (dst, c) in data[7..]
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(&colors[..count])
    {
        dst.copy_from_slice(&[c.r, c.g, c.b]);
    }
    data
}
#[test]
fn common_pid_185_byte_board_is_not_treated_as_800_series() {
    assert!(!msi_modern_headers(0x0db0, 0x0076, Some((185, 0x52))));
    assert!(!msi_modern_headers(0x0db0, 0x0076, Some((186, 0x52))));
    assert!(msi_modern_headers(0x0db0, 0x0076, None));
    assert!(msi_modern_headers(0x0db0, 0x0076, Some((761, 0x52))));
    assert!(!msi_modern_headers(0x1462, 0x7e16, Some((185, 0x52))));
}

#[test]
fn msi_0076_volatile_frames() {
    let setup = msi_setup([12, 34, 56, 12, 8, 1]);
    assert_eq!(
        [setup[0], setup[16], setup[32], setup[48], setup[289]],
        [80, 12, 34, 56, 0]
    );
    let frame = msi_frame(4, 0, &[Color { r: 1, g: 2, b: 3 }; 241]);
    assert_eq!(&frame[..10], &[81, 9, 4, 0, 0, 0, 240, 1, 2, 3]);
    assert_eq!(frame.len(), 761);
}
