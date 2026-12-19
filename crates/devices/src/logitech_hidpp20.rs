//! Logitech HID++ 2.0 lighting.
//!
//! Reports follow OpenRGB `LogitechHIDPP20Controller` (GPL-2.0-or-later).
//! Windows writes use the 20-byte long report `11`. The device index is
//! `FF` on a direct node. Software id is `07`. Feature lookup is IRoot
//! function `00` with the feature page in big endian; the reply byte `00`
//! is the feature index. Lighting comes from headset host mode `0620`,
//! per-key `8081` or `8080`, or zone effects `8071`, `0600`, then `8070`.
//! Direct zone color is static effect `0001`, with `02` at parameter byte
//! `05` when the color is not black, and persist `00` at byte `12`.
//! Per-key `8081` writes four `[zone, R, G, B]` entries, then FrameEnd.
//! Per-key `8080` writes a 64-byte report `12` and commits with FlushLEDS.
//! Nothing is saved. Closing the device releases software control and
//! restores onboard mode. A receiver that does not answer as a device is
//! asked for paired slots with connection register `02`. The
//! notification-enable read leaves its register address unset in OpenRGB,
//! so that packet is not sent.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectLogitechHIDPP20";

const SW_ID: u8 = 0x07;
const DIRECT_INDEX: u8 = 0xFF;
const LONG: u8 = 0x11;
const VERY_LONG: u8 = 0x12;
const FEAT_FEATURE_SET: u16 = 0x0001;
const FEAT_RGB_EFFECTS: u16 = 0x8071;
const FEAT_CENTURION_RGB: u16 = 0x0600;
const FEAT_COLOR_LED: u16 = 0x8070;
const FEAT_PERKEY_V2: u16 = 0x8081;
const FEAT_PERKEY_V1: u16 = 0x8080;
const FEAT_HEADSET: u16 = 0x0620;
const FEAT_DISABLE_KEYS: u16 = 0x4522;
const FEAT_PROFILE: u16 = 0x8101;
const FEAT_ONBOARD: u16 = 0x8100;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Logitech HID++ 2.0: {err}"))
}

fn long_packet(index: u8, feature: u8, function: u8, data: &[u8]) -> [u8; 20] {
    let mut packet = [0u8; 20];
    packet[0] = LONG;
    packet[1] = index;
    packet[2] = feature;
    packet[3] = function | SW_ID;
    let count = data.len().min(16);
    packet[4..4 + count].copy_from_slice(&data[..count]);
    packet
}

fn very_long_packet(index: u8, feature: u8, function: u8, data: &[u8]) -> [u8; 64] {
    let mut packet = [0u8; 64];
    packet[0] = VERY_LONG;
    packet[1] = index;
    packet[2] = feature;
    packet[3] = function | SW_ID;
    let count = data.len().min(60);
    packet[4..4 + count].copy_from_slice(&data[..count]);
    packet
}

fn static_effect(cluster: u8, effect: u8, color: Color) -> [u8; 16] {
    let mut data = [0u8; 16];
    data[0] = cluster;
    data[1] = effect;
    data[2] = color.r;
    data[3] = color.g;
    data[4] = color.b;
    if color != Color::BLACK {
        data[5] = 0x02;
    }
    data
}

fn path_key(path: &str) -> String {
    let mut key = path.to_string();
    let lower = key.to_ascii_lowercase();
    let Some(pos) = lower.find("&col") else {
        return key;
    };
    let mut end = pos + 4;
    while end < key.len() && key.as_bytes()[end].is_ascii_hexdigit() {
        end += 1;
    }
    key.replace_range(pos..end, "");
    if let Some(guid) = key.rfind('#') {
        if let Some(last) = key[..guid].rfind('&') {
            key.replace_range(last..guid, "");
        }
    }
    key
}

struct Link {
    device: HidDevice,
    very_long: Option<HidDevice>,
    index: u8,
}

impl Link {
    fn flush(&self) {
        let mut buf = [0u8; 64];
        for _ in 0..20 {
            if self.device.read_timeout(&mut buf, 0).unwrap_or(0) == 0 {
                break;
            }
        }
    }

    fn exchange(
        &self,
        feature: u8,
        function: u8,
        data: &[u8],
        attempts: u32,
        window_ms: i32,
    ) -> Result<(usize, [u8; 60]), DeviceError> {
        let packet = long_packet(self.index, feature, function, data);
        let mut last = io("no HID++ reply");
        for attempt in 0..attempts {
            if attempt == 1 {
                thread::sleep(Duration::from_millis(100));
            } else if attempt > 1 {
                thread::sleep(Duration::from_millis(250));
            }
            self.flush();
            self.device.write(&packet).map_err(io)?;
            let deadline_reads = 8;
            for _ in 0..deadline_reads {
                let mut reply = [0u8; 64];
                let read = self
                    .device
                    .read_timeout(&mut reply, window_ms)
                    .map_err(io)?;
                if read < 4 {
                    break;
                }
                if reply[1] != self.index {
                    continue;
                }
                if !matches!(reply[0], 0x10..=0x12) {
                    continue;
                }
                if reply[2] == 0xFF {
                    let ours = reply[3] == feature
                        && (reply[4] & 0xF0) == (function & 0xF0)
                        && (reply[4] & 0x0F) == SW_ID;
                    if ours {
                        if reply[5] == 0x08 {
                            last = io("HID++ busy");
                            break;
                        }
                        return Err(io(format!("HID++ error {:02X}", reply[5])));
                    }
                    continue;
                }
                if reply[2] == feature
                    && (reply[3] & 0xF0) == (function & 0xF0)
                    && (reply[3] & 0x0F) == SW_ID
                {
                    let mut payload = [0u8; 60];
                    let count = (read - 4).min(60);
                    payload[..count].copy_from_slice(&reply[4..4 + count]);
                    return Ok((read, payload));
                }
            }
        }
        Err(last)
    }

    fn feature(&self, page: u16, attempts: u32, window_ms: i32) -> Result<u8, DeviceError> {
        let (_, data) = self.exchange(0x00, 0x00, &page.to_be_bytes(), attempts, window_ms)?;
        Ok(data[0])
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Headset,
    PerKeyV2,
    PerKeyV1,
    Zones,
}

struct Caps {
    kind: Kind,
    feature: u8,
    set_effect: u8,
    sw_control: u8,
    simple_sw: bool,
    power: bool,
    zones: Vec<u8>,
    zone_effects: Vec<u8>,
    keys_8080: Vec<(u16, u8)>,
    disable_keys: u8,
    profile: u8,
    onboard: u8,
    claim_8070_perkey: bool,
}

fn discover(link: &Link, attempts: u32, window_ms: i32) -> Result<Caps, DeviceError> {
    if link.feature(FEAT_FEATURE_SET, attempts, window_ms)? == 0 {
        return Err(io("FeatureSet is missing"));
    }
    let headset = link.feature(FEAT_HEADSET, attempts, window_ms).unwrap_or(0);
    if headset != 0 {
        let prior = link
            .exchange(headset, 0x70, &[], attempts, window_ms)
            .map(|(_, data)| data[0])
            .unwrap_or(0);
        if prior != 0x01 {
            let _ = link.exchange(headset, 0x80, &[0x01], attempts, window_ms);
        }
        let zones = match link.exchange(headset, 0x10, &[], attempts, window_ms) {
            Ok((_, data)) if data[0] > 0 && data[0] <= 15 => data[1..1 + data[0] as usize].to_vec(),
            _ => vec![0x00, 0x01],
        };
        if prior != 0x01 {
            let _ = link.exchange(headset, 0x80, &[prior], attempts, window_ms);
        }
        return Ok(Caps {
            kind: Kind::Headset,
            feature: headset,
            set_effect: 0,
            sw_control: 0,
            simple_sw: false,
            power: false,
            zones,
            zone_effects: Vec::new(),
            keys_8080: Vec::new(),
            disable_keys: 0,
            profile: 0,
            onboard: 0,
            claim_8070_perkey: false,
        });
    }

    let perkey_v2 = link
        .feature(FEAT_PERKEY_V2, attempts, window_ms)
        .unwrap_or(0);
    let perkey_v1 = link
        .feature(FEAT_PERKEY_V1, attempts, window_ms)
        .unwrap_or(0);
    let mut rgb = link
        .feature(FEAT_RGB_EFFECTS, attempts, window_ms)
        .unwrap_or(0);
    let mut page = FEAT_RGB_EFFECTS;
    if rgb == 0 {
        rgb = link
            .feature(FEAT_CENTURION_RGB, attempts, window_ms)
            .unwrap_or(0);
        page = FEAT_CENTURION_RGB;
    }
    if rgb == 0 {
        rgb = link
            .feature(FEAT_COLOR_LED, attempts, window_ms)
            .unwrap_or(0);
        page = FEAT_COLOR_LED;
    }
    let simple = page == FEAT_COLOR_LED;
    let disable_keys = link
        .feature(FEAT_DISABLE_KEYS, attempts, window_ms)
        .unwrap_or(0);
    let profile = link.feature(FEAT_PROFILE, attempts, window_ms).unwrap_or(0);
    let onboard = link.feature(FEAT_ONBOARD, attempts, window_ms).unwrap_or(0);

    if perkey_v2 != 0 {
        let mut zones = Vec::new();
        for page_idx in 0..3u8 {
            let Ok((_, data)) = link.exchange(
                perkey_v2,
                0x00,
                &[0x00, page_idx, 0x00],
                attempts,
                window_ms,
            ) else {
                continue;
            };
            let start = if page_idx == 0 { 1 } else { 0 };
            for bit in start..112 {
                if data[2 + bit / 8] & (1 << (bit % 8)) != 0 {
                    let zone = u16::from(page_idx) * 112 + bit as u16;
                    if zone > 0 && zone <= 255 {
                        zones.push(zone as u8);
                    }
                }
            }
        }
        if !zones.is_empty() {
            return Ok(Caps {
                kind: Kind::PerKeyV2,
                feature: perkey_v2,
                set_effect: if simple { 0x30 } else { 0x10 },
                sw_control: if simple { 0x80 } else { 0x50 },
                simple_sw: simple,
                power: !simple && rgb != 0,
                zones,
                zone_effects: Vec::new(),
                keys_8080: Vec::new(),
                disable_keys,
                profile,
                onboard,
                claim_8070_perkey: false,
            });
        }
    }

    if perkey_v1 != 0 {
        let keys = discover_8080(link, perkey_v1, attempts, window_ms)?;
        if !keys.is_empty() {
            return Ok(Caps {
                kind: Kind::PerKeyV1,
                feature: perkey_v1,
                set_effect: 0x30,
                sw_control: 0x80,
                simple_sw: true,
                power: false,
                zones: Vec::new(),
                zone_effects: Vec::new(),
                keys_8080: keys,
                disable_keys,
                profile,
                onboard,
                claim_8070_perkey: simple,
            });
        }
    }

    if rgb == 0 {
        return Err(io("no HID++ lighting feature"));
    }
    let info_query: &[u8] = if page == FEAT_RGB_EFFECTS {
        &[0xFF, 0xFF, 0x00]
    } else {
        &[]
    };
    let (_, info) = link.exchange(rgb, 0x00, info_query, attempts, window_ms)?;
    let clusters = if page == FEAT_RGB_EFFECTS {
        info[2]
    } else {
        info[0]
    };
    if clusters == 0 || clusters > 16 {
        return Err(io("no RGB zones"));
    }
    let mut zone_effects = Vec::new();
    for cluster in 0..clusters {
        let query = if page == FEAT_RGB_EFFECTS {
            [cluster, 0xFF]
        } else {
            [cluster, 0x00]
        };
        let cluster_fn = if page == FEAT_RGB_EFFECTS { 0x00 } else { 0x10 };
        let Ok((_, cluster_info)) = link.exchange(rgb, cluster_fn, &query, attempts, window_ms)
        else {
            zone_effects.push(0);
            continue;
        };
        let effect_count = if page == FEAT_RGB_EFFECTS {
            cluster_info[4]
        } else {
            cluster_info[3]
        };
        let effect_fn = if page == FEAT_RGB_EFFECTS { 0x00 } else { 0x20 };
        let mut static_index = 0u8;
        for effect in 0..effect_count {
            let Ok((_, effect_info)) = link.exchange(
                rgb,
                effect_fn,
                &[cluster, effect, 0x00, 0x00],
                attempts,
                window_ms,
            ) else {
                continue;
            };
            let effect_id = u16::from(effect_info[2]) << 8 | u16::from(effect_info[3]);
            if effect_id == 0x0001 {
                static_index = effect;
                break;
            }
        }
        zone_effects.push(static_index);
    }
    Ok(Caps {
        kind: Kind::Zones,
        feature: rgb,
        set_effect: if simple { 0x30 } else { 0x10 },
        sw_control: if simple { 0x80 } else { 0x50 },
        simple_sw: simple,
        power: !simple,
        zones: (0..clusters).collect(),
        zone_effects,
        keys_8080: Vec::new(),
        disable_keys,
        profile,
        onboard,
        claim_8070_perkey: false,
    })
}

fn discover_8080(
    link: &Link,
    feature: u8,
    attempts: u32,
    window_ms: i32,
) -> Result<Vec<(u16, u8)>, DeviceError> {
    let (_, info) = link.exchange(feature, 0x00, &[], attempts, window_ms)?;
    let type_flags = u16::from(info[0]) << 8 | u16::from(info[1]);
    let max_keys = u16::from(info[5]) << 8 | u16::from(info[6]);
    let mut keys = Vec::new();
    for key_type in [0x0001u16, 0x0002, 0x0004, 0x0008, 0x0010, 0x0040] {
        if type_flags & key_type == 0 {
            continue;
        }
        let query = key_type.to_be_bytes();
        let counted = link.exchange(feature, 0x10, &query, attempts, window_ms);
        let (expected, fn1_ok) = match counted {
            Ok((_, data)) => (u16::from(data[0]) << 8 | u16::from(data[1]), true),
            Err(_) => (0, false),
        };
        if fn1_ok && expected == 0 {
            continue;
        }
        let pages = if expected > 0 {
            expected.div_ceil(14) as usize
        } else {
            ((max_keys as usize) / 14 + 4).max(16)
        };
        let mut start = 0u16;
        let mut found_any = false;
        for _ in 0..pages {
            let mut request = [0u8; 5];
            request[..2].copy_from_slice(&key_type.to_be_bytes());
            request[2..4].copy_from_slice(&start.to_be_bytes());
            let Ok((read, data)) = link.exchange(feature, 0x20, &request, attempts, window_ms)
            else {
                break;
            };
            if read <= 8 {
                break;
            }
            let payload = (read - 4).min(60);
            let entries = payload.saturating_sub(4) / 4;
            let mut found = 0;
            for entry in 0..entries {
                let key_id = data[4 + entry * 4];
                if key_id == 0 {
                    continue;
                }
                keys.push((key_type, key_id));
                found += 1;
                found_any = true;
            }
            if found == 0 {
                break;
            }
            start = start.saturating_add(14);
        }
        if !found_any {
            continue;
        }
    }
    Ok(keys)
}

fn positions(count: usize) -> Vec<Point2D> {
    let width = count.max(1) as f32;
    (0..count)
        .map(|index| Point2D {
            x: if count <= 1 {
                0.5
            } else {
                index as f32 / (width - 1.0)
            },
            y: 0.5,
        })
        .collect()
}

pub struct LogitechHidpp20 {
    descriptor: DeviceDescriptor,
    link: Mutex<Link>,
    caps: Caps,
    colors: Vec<Color>,
    positions: Vec<Point2D>,
    claimed: bool,
    category: DeviceCategory,
}

impl LogitechHidpp20 {
    fn led_count(caps: &Caps) -> usize {
        match caps.kind {
            Kind::PerKeyV1 => caps.keys_8080.len(),
            _ => caps.zones.len(),
        }
    }

    fn from_link(link: Link, caps: Caps, model: String, id: String) -> Self {
        let leds = Self::led_count(&caps);
        let category = match caps.kind {
            Kind::Headset => DeviceCategory::Headset,
            Kind::PerKeyV1 | Kind::PerKeyV2 => DeviceCategory::Keyboard,
            Kind::Zones => DeviceCategory::Other,
        };
        let label = match caps.kind {
            Kind::Headset => "Headset",
            Kind::PerKeyV1 | Kind::PerKeyV2 => "Keyboard",
            Kind::Zones => "Zones",
        };
        Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id,
                vendor: "Logitech".into(),
                model,
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: label.into(),
                    default_led_count: leds,
                    max_led_count: leds,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            link: Mutex::new(link),
            caps,
            colors: vec![Color::BLACK; leds],
            positions: positions(leds),
            claimed: false,
            category,
        }
    }

    fn claim(&mut self) -> Result<(), DeviceError> {
        if self.claimed {
            return Ok(());
        }
        let link = self.link.lock().map_err(io)?;
        match self.caps.kind {
            Kind::Headset => {
                link.exchange(self.caps.feature, 0x80, &[0x01], 2, 300)?;
            }
            Kind::PerKeyV1 if self.caps.claim_8070_perkey => {}
            Kind::Zones if self.caps.simple_sw => {
                let rgb = self.caps.feature;
                link.exchange(rgb, self.caps.sw_control, &[0x01, 0x01], 2, 300)?;
            }
            _ => {
                let rgb = if matches!(self.caps.kind, Kind::PerKeyV2 | Kind::PerKeyV1) {
                    // Per-key claim still needs the RGB effects index when present.
                    link.feature(FEAT_RGB_EFFECTS, 2, 300)
                        .ok()
                        .filter(|index| *index != 0)
                        .or_else(|| link.feature(FEAT_COLOR_LED, 2, 300).ok())
                        .unwrap_or(0)
                } else {
                    self.caps.feature
                };
                if rgb == 0 {
                    return Err(io("RGB effects feature is missing"));
                }
                if self.caps.simple_sw {
                    link.exchange(rgb, 0x80, &[0x01, 0x01], 2, 300)?;
                } else {
                    link.exchange(rgb, 0x50, &[0x01, 0x03, 0x06], 2, 300)?;
                    if self.caps.disable_keys != 0 {
                        let _ = link.exchange(self.caps.disable_keys, 0x30, &[], 2, 200);
                        let _ = link.exchange(self.caps.disable_keys, 0x10, &[], 2, 200);
                    }
                    let _ = link.exchange(rgb, 0x80, &[0x01, 0x01], 2, 300);
                    if self.caps.power {
                        let mut power = [0u8; 16];
                        power[0] = 0x01;
                        power[4] = 60;
                        power[5] = 0x01;
                        power[6] = 0x2C;
                        let _ = link.exchange(rgb, 0x70, &power, 2, 300);
                    }
                    if self.caps.profile != 0 {
                        let _ = link.exchange(self.caps.profile, 0x60, &[0x05], 2, 300);
                    } else if self.caps.onboard != 0 {
                        let _ = link.exchange(self.caps.onboard, 0x10, &[0x02], 2, 300);
                    }
                }
            }
        }
        self.claimed = true;
        Ok(())
    }

    fn paint(&self) -> Result<(), DeviceError> {
        let link = self.link.lock().map_err(io)?;
        match self.caps.kind {
            Kind::Headset => {
                let mut groups: Vec<(Color, Vec<u8>)> = Vec::new();
                for (index, zone) in self.caps.zones.iter().enumerate() {
                    let color = self.colors.get(index).copied().unwrap_or(Color::BLACK);
                    if let Some((_, ids)) = groups.iter_mut().find(|(seen, _)| *seen == color) {
                        ids.push(*zone);
                    } else {
                        groups.push((color, vec![*zone]));
                    }
                }
                for (color, ids) in groups {
                    let mut payload = vec![color.r, color.g, color.b, ids.len() as u8];
                    payload.extend(ids.iter().copied());
                    link.exchange(self.caps.feature, 0x50, &payload, 2, 300)?;
                }
                link.exchange(self.caps.feature, 0x60, &[0x01, 0x00, 0x00, 0x00], 2, 300)?;
            }
            Kind::PerKeyV2 => {
                for chunk in self.caps.zones.chunks(4) {
                    let mut payload = [0u8; 16];
                    for (slot, zone) in chunk.iter().enumerate() {
                        let color = self
                            .colors
                            .get(
                                self.caps
                                    .zones
                                    .iter()
                                    .position(|id| id == zone)
                                    .unwrap_or(0),
                            )
                            .copied()
                            .unwrap_or(Color::BLACK);
                        payload[slot * 4] = *zone;
                        payload[slot * 4 + 1] = color.r;
                        payload[slot * 4 + 2] = color.g;
                        payload[slot * 4 + 3] = color.b;
                    }
                    link.exchange(self.caps.feature, 0x10, &payload[..chunk.len() * 4], 2, 300)?;
                }
                link.exchange(self.caps.feature, 0x70, &[0u8; 16], 2, 300)?;
            }
            Kind::PerKeyV1 => {
                let writer = link.very_long.as_ref().unwrap_or(&link.device);
                let mut offset = 0;
                while offset < self.caps.keys_8080.len() {
                    let key_type = self.caps.keys_8080[offset].0;
                    let mut end = offset;
                    while end < self.caps.keys_8080.len()
                        && self.caps.keys_8080[end].0 == key_type
                        && end - offset < 14
                    {
                        end += 1;
                    }
                    let count = end - offset;
                    let mut payload = vec![0u8; 4 + count * 4];
                    payload[..2].copy_from_slice(&key_type.to_be_bytes());
                    payload[2..4].copy_from_slice(&(count as u16).to_be_bytes());
                    for (slot, (_, key_id)) in self.caps.keys_8080[offset..end].iter().enumerate() {
                        let color = self.colors[offset + slot];
                        let at = 4 + slot * 4;
                        payload[at] = *key_id;
                        payload[at + 1] = color.r;
                        payload[at + 2] = color.g;
                        payload[at + 3] = color.b;
                    }
                    writer
                        .write(&very_long_packet(
                            link.index,
                            self.caps.feature,
                            0x30,
                            &payload,
                        ))
                        .map_err(io)?;
                    offset = end;
                }
                link.exchange(self.caps.feature, 0x50, &[], 2, 300)?;
            }
            Kind::Zones => {
                for (cluster, color) in self.colors.iter().enumerate() {
                    let effect = self.caps.zone_effects.get(cluster).copied().unwrap_or(0);
                    link.exchange(
                        self.caps.feature,
                        self.caps.set_effect,
                        &static_effect(cluster as u8, effect, *color),
                        2,
                        300,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn release(&mut self) {
        let Ok(link) = self.link.lock() else {
            return;
        };
        if matches!(self.caps.kind, Kind::Headset) {
            let _ = link.exchange(self.caps.feature, 0x80, &[0x00], 1, 200);
            return;
        }
        let rgb = if matches!(self.caps.kind, Kind::Zones) {
            self.caps.feature
        } else {
            link.feature(FEAT_RGB_EFFECTS, 1, 200)
                .ok()
                .filter(|index| *index != 0)
                .or_else(|| link.feature(FEAT_COLOR_LED, 1, 200).ok())
                .unwrap_or(0)
        };
        if rgb != 0 {
            if self.caps.simple_sw {
                let _ = link.exchange(rgb, 0x80, &[0x00, 0x00], 1, 200);
            } else {
                let _ = link.exchange(rgb, 0x50, &[0x01, 0x00, 0x00], 1, 200);
            }
        }
        if self.caps.profile != 0 {
            let _ = link.exchange(self.caps.profile, 0x60, &[0x03], 1, 200);
        } else if self.caps.onboard != 0 {
            let _ = link.exchange(self.caps.onboard, 0x10, &[0x01], 1, 200);
        }
    }
}

impl Drop for LogitechHidpp20 {
    fn drop(&mut self) {
        self.release();
    }
}

impl RgbDevice for LogitechHidpp20 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(self.category)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        if colors.len() != self.colors.len() {
            return Err(io("unexpected LED count"));
        }
        self.colors.copy_from_slice(colors);
        self.claim()?;
        self.paint()
    }
}

fn open_very_long(api: &HidApi, info: &DeviceInfo) -> Option<HidDevice> {
    if info.usage_page() != 0xFF43 {
        return None;
    }
    let key = path_key(&info.path().to_string_lossy());
    for candidate in api.device_list() {
        if candidate.vendor_id() == info.vendor_id()
            && candidate.product_id() == info.product_id()
            && candidate.usage_page() == 0xFF43
            && candidate.usage() == 0x0604
            && path_key(&candidate.path().to_string_lossy()) == key
        {
            return candidate.open_device(api).ok();
        }
    }
    None
}

fn sibling_usage(api: &HidApi, info: &DeviceInfo, usage: u16) -> Result<HidDevice, DeviceError> {
    let key = path_key(&info.path().to_string_lossy());
    for candidate in api.device_list() {
        if candidate.vendor_id() == info.vendor_id()
            && candidate.product_id() == info.product_id()
            && candidate.usage_page() == 0xFF00
            && candidate.usage() == usage
            && path_key(&candidate.path().to_string_lossy()) == key
        {
            return candidate.open_device(api).map_err(io);
        }
    }
    Err(io(format!("usage {usage} is missing")))
}

fn paired_slots(short: &HidDevice) -> Result<Vec<(u16, u8)>, DeviceError> {
    short
        .write(&[0x10, 0xFF, 0x81, 0x02, 0x00, 0x00, 0x00])
        .map_err(io)?;
    let mut response = [0u8; 64];
    let _ = short.read_timeout(&mut response, 300);
    let count = response.get(5).copied().unwrap_or(0);
    if count == 0 {
        return Ok(Vec::new());
    }
    short
        .write(&[0x10, 0xFF, 0x80, 0x02, 0x02, 0x00, 0x00])
        .map_err(io)?;
    let mut slots = Vec::new();
    for _ in 0..=count {
        let mut devices = [0u8; 64];
        let read = short.read_timeout(&mut devices, 300).unwrap_or(0);
        if read < 7 || devices[1] == 0xFF {
            continue;
        }
        if devices[4] & 0x40 != 0 {
            continue;
        }
        let pid = u16::from(devices[6]) << 8 | u16::from(devices[5]);
        slots.push((pid, devices[1]));
    }
    Ok(slots)
}

fn legacy_wireless(pid: u16) -> bool {
    crate::generated_ids::HID.iter().any(|row| {
        row.0 == 0x046D
            && row.1 == i32::from(pid)
            && row.6 != DETECTOR
            && row.6.starts_with("DetectLogitech")
    })
}

pub fn open_all(
    api: &HidApi,
    info: &DeviceInfo,
    name: &str,
) -> Result<Vec<LogitechHidpp20>, DeviceError> {
    if info.vendor_id() != 0x046D {
        return Err(io("not a Logitech device"));
    }
    #[cfg(target_os = "linux")]
    if info.product_id() & 0xFF00 == 0x4000 {
        return Err(io("DJ virtual node"));
    }
    let device = info.open_device(api).map_err(io)?;
    let very_long = open_very_long(api, info);
    let direct = Link {
        device,
        very_long,
        index: DIRECT_INDEX,
    };
    if direct.feature(FEAT_FEATURE_SET, 2, 200).unwrap_or(0) != 0 {
        let caps = discover(&direct, 2, 300)?;
        return Ok(vec![LogitechHidpp20::from_link(
            direct,
            caps,
            name.into(),
            format!("logitech-hidpp20-{:04x}", info.product_id()),
        )]);
    }
    if info.usage_page() != 0xFF00 {
        return Err(io("not a HID++ device"));
    }
    let short = sibling_usage(api, info, 1)?;
    let slots = paired_slots(&short)?;
    let mut devices = Vec::new();
    for (pid, slot) in slots {
        if legacy_wireless(pid) {
            continue;
        }
        let handle = info.open_device(api).map_err(io)?;
        let link = Link {
            device: handle,
            very_long: None,
            index: slot,
        };
        let Ok(caps) = discover(&link, 4, 300) else {
            continue;
        };
        devices.push(LogitechHidpp20::from_link(
            link,
            caps,
            format!("{name} slot {slot}"),
            format!("logitech-hidpp20-{:04x}-{slot}", info.product_id()),
        ));
    }
    if devices.is_empty() {
        return Err(io("no paired HID++ lighting device"));
    }
    Ok(devices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_match_openrgb() {
        let lookup = long_packet(0xFF, 0x00, 0x00, &FEAT_FEATURE_SET.to_be_bytes());
        assert_eq!(&lookup[..6], &[0x11, 0xFF, 0x00, 0x07, 0x00, 0x01]);
        let effect = static_effect(0, 1, Color::new(1, 2, 3));
        assert_eq!(&effect[..6], &[0x00, 0x01, 1, 2, 3, 0x02]);
        assert_eq!(effect[12], 0x00);
        let black = static_effect(2, 0, Color::BLACK);
        assert_eq!(black[5], 0x00);
        let very = very_long_packet(0xFF, 0x05, 0x30, &[0x00, 0x01, 0x00, 0x01, 0x04, 9, 8, 7]);
        assert_eq!(
            &very[..8],
            &[0x12, 0xFF, 0x05, 0x37, 0x00, 0x01, 0x00, 0x01]
        );
        assert_eq!(&very[8..12], &[0x04, 9, 8, 7]);
    }

    #[test]
    fn the_catalog_rows_are_hidpp20() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 6);
        assert!(found
            .iter()
            .all(|row| row.0 == 0x046D && row.1 == -1 && row.7 == "Logitech HID++ 2.0"));
    }
}
