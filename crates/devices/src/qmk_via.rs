//! QMK Raw HID lighting backends: Keychron Per-Key (`0xA8`), VialRGB (`0xFE`),
//! QMK OpenRGB (`0x01..0x09`), and standard VIA v3 single-zone fallback.
//! A leading zero is hidapi's unnumbered report ID, outside the 32/64-byte payload.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    EffectSpec, Point2D, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MATRIX: u8 = 3;
const LIGHT: u8 = 2;
const BRIGHTNESS: u8 = 1;
const MODE: u8 = 2;
const SPEED: u8 = 3;
const HUE_SAT: u8 = 4;

fn packet(get: bool, channel: u8, id: u8, data: &[u8]) -> [u8; 33] {
    let mut report = [0; 33];
    report[1..4].copy_from_slice(&[if get { 8 } else { 7 }, channel, id]);
    report[4..4 + data.len().min(29)].copy_from_slice(&data[..data.len().min(29)]);
    report
}

fn reply(buf: &[u8], key: &[u8]) -> Option<[u8; 2]> {
    let data = normalize_reply32(buf)?;
    (data[0] == 8 && &data[..3] == key).then_some([data[3], data[4]])
}

fn normalize_reply32(buf: &[u8]) -> Option<&[u8]> {
    match buf {
        [0, rest @ ..] if rest.len() == 32 => Some(rest),
        p if p.len() == 32 => Some(p),
        _ => None,
    }
}

fn via_raw(h: &HidDevice, payload: &[u8]) -> Option<[u8; 32]> {
    let mut report = [0u8; 33];
    let n = payload.len().min(32);
    report[1..1 + n].copy_from_slice(&payload[..n]);
    if h.write(&report).ok()? != report.len() {
        return None;
    }
    let mut buf = [0u8; 65];
    let len = h.read_timeout(&mut buf, 180).ok()?;
    if std::env::var_os("HALO_IRO_TRACE_QMK").is_some() {
        eprintln!(
            "[qmk-via] tx={:02x?} len={len} rx={:02x?}",
            &payload[..n],
            &buf[..len.min(16)]
        );
    }
    let slice = normalize_reply32(&buf[..len]).or_else(|| (len >= 32).then_some(&buf[..32]))?;
    let mut out = [0u8; 32];
    out.copy_from_slice(slice);
    Some(out)
}

fn query(h: &HidDevice, ch: u8, id: u8) -> Option<[u8; 2]> {
    let request = packet(true, ch, id, &[0xff, 0xff]);
    if h.write(&request).ok()? != request.len() {
        return None;
    }
    let mut buf = [0; 33];
    let n = h.read_timeout(&mut buf, 65).ok()?;
    reply(&buf[..n], &request[1..4])
}

fn probe(h: &HidDevice) -> Option<(u8, u8)> {
    // Some firmware uses the older 0x80-based rgblight value IDs.
    for (ch, base) in [(MATRIX, 0), (LIGHT, 0), (LIGHT, 0x7f)] {
        if !matches!(query(h, ch, base + MODE), Some([0..=127, _])) {
            continue;
        }
        if query(h, ch, base + BRIGHTNESS).is_some() && query(h, ch, base + HUE_SAT).is_some() {
            return Some((ch, base));
        }
    }
    None
}

fn probe_keychron_per_key(h: &HidDevice) -> Option<(usize, Vec<Point2D>)> {
    let features = via_raw(h, &[0xa2])
        .filter(|r| r[0] == 0xa2)
        .map(|r| {
            if r[1] == 0 {
                u16::from_le_bytes([r[2], r[3]])
            } else {
                u16::from_le_bytes([r[1], r[2]])
            }
        })
        .unwrap_or(0);
    let rgb_proto_ver = via_raw(h, &[0xa8, 0x01])
        .filter(|r| r[0] == 0xa8 && r[1] == 0x01)
        .map(|r| u16::from_be_bytes([r[2], r[3]]))
        .unwrap_or(0);
    // OpenRGB QMKKeychronController: some Keychron boards leave bit 7 unset even when
    // the 0xA8 RGB sub-protocol responds cleanly.
    if (features & (1 << 7)) == 0 && rgb_proto_ver == 0 {
        return None;
    }
    let count_resp = via_raw(h, &[0xa8, 0x05])?;
    if count_resp[0] != 0xa8 || count_resp[1] != 0x05 {
        return None;
    }
    let count = u16::from_be_bytes([count_resp[2], count_resp[3]]) as usize;
    if !(1..=200).contains(&count) {
        return None;
    }
    let positions = query_keychron_positions(h, count);
    Some((count, positions))
}

fn query_keychron_positions(h: &HidDevice, count: usize) -> Vec<Point2D> {
    let mut coords: Vec<Option<(usize, usize)>> = vec![None; count];
    let mut max_row = 0usize;
    let mut max_col = 0usize;
    let mut found_any = false;
    for row in 0..12u8 {
        let Some(resp) = via_raw(h, &[0xa8, 0x06, row, 0xff, 0xff, 0xff]) else {
            continue;
        };
        if resp[0] != 0xa8 || resp[1] != 0x06 {
            continue;
        }
        // Payload format mirrors OpenRGB CmdGetLEDIndexByRow: byte 2+ contains LED index per col (0xFF = empty).
        for (col, &idx) in resp[2..].iter().enumerate() {
            let idx = usize::from(idx);
            if idx != 0xff && idx < count && coords[idx].is_none() {
                coords[idx] = Some((usize::from(row), col));
                max_row = max_row.max(usize::from(row));
                max_col = max_col.max(col);
                found_any = true;
            }
        }
    }
    if !found_any {
        return Vec::new();
    }
    let cols = (count as f32 * 2.4).sqrt().ceil().max(1.0) as usize;
    coords
        .into_iter()
        .enumerate()
        .map(|(i, pos)| {
            let (r, c) = pos.unwrap_or((i / cols, i % cols));
            Point2D {
                x: if max_col == 0 {
                    0.0
                } else {
                    c as f32 / max_col as f32 - 0.5
                },
                y: if max_row == 0 {
                    0.0
                } else {
                    r as f32 / max_row as f32 - 0.5
                },
            }
        })
        .collect()
}

fn probe_vialrgb(h: &HidDevice) -> Option<usize> {
    let info = via_raw(h, &[0xfe, 0x40])?;
    let proto = u16::from_le_bytes([info[0], info[1]]);
    if proto == 0 || proto == 0xffff {
        return None;
    }
    let cnt = via_raw(h, &[0xfe, 0x43])?;
    let count = u16::from_le_bytes([cnt[0], cnt[1]]) as usize;
    (1..=256).contains(&count).then_some(count)
}

fn probe_qmk_openrgb(h: &HidDevice) -> Option<usize> {
    let mut pkt = [0u8; 65];
    pkt[1] = 1; // QMK_OPENRGB_GET_PROTOCOL_VERSION
    if h.write(&pkt).ok()? != pkt.len() {
        return None;
    }
    let mut resp = [0u8; 65];
    let n = h.read_timeout(&mut resp, 60).ok()?;
    let data = if n == 65 && resp[0] == 0 {
        &resp[1..]
    } else if n >= 64 {
        &resp[..64]
    } else {
        return None;
    };
    if data[0] != 1 || data[1] == 0 {
        return None;
    }
    pkt.fill(0);
    pkt[1] = 3; // QMK_OPENRGB_GET_DEVICE_INFO
    if h.write(&pkt).ok()? != pkt.len() {
        return None;
    }
    let n = h.read_timeout(&mut resp, 60).ok()?;
    let data = if n == 65 && resp[0] == 0 {
        &resp[1..]
    } else if n >= 64 {
        &resp[..64]
    } else {
        return None;
    };
    let count = usize::from(data[1]);
    (data[0] == 3 && (1..=250).contains(&count)).then_some(count)
}

fn hsv(c: Color) -> [u8; 3] {
    let [r, g, b] = [c.r, c.g, c.b].map(f32::from);
    let v = r.max(g).max(b);
    let d = v - r.min(g).min(b);
    if d == 0. {
        return [0, 0, v as u8];
    }
    let h = if v == r {
        (g - b) / d
    } else if v == g {
        2. + (b - r) / d
    } else {
        4. + (r - g) / d
    };
    [
        (h.rem_euclid(6.) * 255. / 6.).round() as u8,
        (255. * d / v).round() as u8,
        v as u8,
    ]
}

enum QmkProtocol {
    Via {
        ch: u8,
        base: u8,
        previous: Option<[u8; 3]>,
    },
    KeychronPerKey {
        ch: u8,
        base: u8,
        initialized: bool,
    },
    VialRgb {
        initialized: bool,
    },
    OpenRgb {
        initialized: bool,
    },
}

struct Via {
    handle: Mutex<HidDevice>,
    descriptor: DeviceDescriptor,
    proto: QmkProtocol,
    positions: Vec<Point2D>,
    /// From a plugin file: the keyboard's LED index for each canvas LED.
    order: Option<Vec<usize>>,
    next: Instant,
}

/// Apply a `qmk_via` plugin file: name, layout and LED order.
fn apply_plugin(
    p: &crate::plugin_loader::DevicePluginManifest,
    led_count: usize,
    positions: &mut Vec<Point2D>,
) -> Option<Vec<usize>> {
    if led_count < 2 {
        return None;
    }
    let layout = p.normalized_positions();
    let order: Vec<usize> = p.wire_slots().iter().map(|&w| usize::from(w)).collect();
    if layout.len() != led_count
        || order.len() != led_count
        || order.iter().any(|&w| w >= led_count)
    {
        eprintln!(
            "QMK plugin {}: the keyboard reports {led_count} LEDs, the file describes {}",
            p.name,
            layout.len()
        );
        return None;
    }
    *positions = layout;
    Some(order)
}

impl Via {
    fn set(&mut self, ch: u8, id: u8, data: &[u8]) -> Result<(), DeviceError> {
        let report = packet(false, ch, id, data);
        let h = self
            .handle
            .get_mut()
            .map_err(|e| DeviceError::Io(e.to_string()))?;
        if h.write(&report)
            .map_err(|e| DeviceError::Io(e.to_string()))?
            != report.len()
        {
            return Err(DeviceError::Io("Short VIA transfer".into()));
        }
        // Drain queued echoes without waiting for the next animation frame.
        let _ = h.read_timeout(&mut [0; 33], 0);
        Ok(())
    }

    fn write_33(&mut self, payload: &[u8]) -> Result<(), DeviceError> {
        let mut report = [0u8; 33];
        let n = payload.len().min(32);
        report[1..1 + n].copy_from_slice(&payload[..n]);
        let h = self
            .handle
            .get_mut()
            .map_err(|e| DeviceError::Io(e.to_string()))?;
        if h.write(&report)
            .map_err(|e| DeviceError::Io(e.to_string()))?
            != report.len()
        {
            return Err(DeviceError::Io("Short QMK transfer".into()));
        }
        let _ = h.read_timeout(&mut [0; 33], 5);
        Ok(())
    }
}

impl RgbDevice for Via {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }
    fn try_write_channel(&mut self, i: usize, leds: &[Color]) -> Result<bool, DeviceError> {
        if Instant::now() < self.next {
            return Ok(false);
        }
        let interval = match &self.proto {
            QmkProtocol::Via { .. } => Duration::from_millis(45),
            _ => Duration::from_millis(20),
        };
        self.next = Instant::now() + interval;
        self.write_channel(i, leds)?;
        Ok(true)
    }
    fn write_channel(&mut self, i: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if i != 0 || leds.is_empty() {
            return Err(DeviceError::InvalidChannel(i));
        }
        let reordered;
        let leds = if let Some(order) = &self.order {
            let mut out = vec![Color::BLACK; leds.len()];
            for (&slot, &c) in order.iter().zip(leds) {
                if let Some(cell) = out.get_mut(slot) {
                    *cell = c;
                }
            }
            reordered = out;
            &reordered[..]
        } else {
            leds
        };
        match &mut self.proto {
            QmkProtocol::Via { ch, base, previous } => {
                if leds.len() != 1 {
                    return Err(DeviceError::InvalidChannel(i));
                }
                let (ch, base) = (*ch, *base);
                let value = hsv(leds[0]);
                let prev = previous.take();
                *previous = Some(value);
                if prev.is_none() {
                    self.set(ch, base + MODE, &[1])?;
                }
                if prev.is_none_or(|old| old[..2] != value[..2]) {
                    self.set(ch, base + HUE_SAT, &value[..2])?;
                }
                if prev.is_none_or(|old| old[2] != value[2]) {
                    self.set(ch, base + BRIGHTNESS, &value[2..])?;
                }
                Ok(())
            }
            QmkProtocol::KeychronPerKey { initialized, .. } => {
                if !*initialized {
                    *initialized = true;
                    // OpenRGB SetMode(0xFFFF): select Keychron per-key matrix mode (23) + solid per-key type (0).
                    let _ = self.set(MATRIX, MODE, &[23]);
                    self.write_33(&[0xa8, 0x08, 0x00])?;
                }
                for (chunk_idx, chunk) in leds.chunks(9).enumerate() {
                    let mut payload = [0u8; 32];
                    payload[0] = 0xa8;
                    payload[1] = 0x0a;
                    payload[2] = (chunk_idx * 9) as u8;
                    payload[3] = chunk.len() as u8;
                    for (j, &c) in chunk.iter().enumerate() {
                        let [h, s, v] = hsv(c);
                        let off = 4 + j * 3;
                        payload[off] = h;
                        payload[off + 1] = s;
                        payload[off + 2] = v;
                    }
                    self.write_33(&payload)?;
                }
                Ok(())
            }
            QmkProtocol::VialRgb { initialized } => {
                if !*initialized {
                    *initialized = true;
                    self.write_33(&[0x07, 0x41, 0x01, 0x00, 0x80, 0x00, 0xff, 0xff])?;
                }
                for (chunk_idx, chunk) in leds.chunks(9).enumerate() {
                    let start = (chunk_idx * 9) as u16;
                    let mut payload = [0u8; 32];
                    payload[0] = 0x07;
                    payload[1] = 0x42;
                    payload[2..4].copy_from_slice(&start.to_le_bytes());
                    payload[4] = chunk.len() as u8;
                    for (j, &c) in chunk.iter().enumerate() {
                        let [h, s, v] = hsv(c);
                        let off = 5 + j * 3;
                        payload[off] = h;
                        payload[off + 1] = s;
                        payload[off + 2] = v;
                    }
                    self.write_33(&payload)?;
                }
                Ok(())
            }
            QmkProtocol::OpenRgb { initialized } => {
                let h = self
                    .handle
                    .get_mut()
                    .map_err(|e| DeviceError::Io(e.to_string()))?;
                if !*initialized {
                    *initialized = true;
                    let mut mode = [0u8; 65];
                    mode[1..7].copy_from_slice(&[7, 0, 0, 255, 1, 128]);
                    let _ = h.write(&mode);
                }
                for (chunk_idx, chunk) in leds.chunks(20).enumerate() {
                    let mut pkt = [0u8; 65];
                    pkt[1] = 9; // QMK_OPENRGB_DIRECT_MODE_SET_LEDS
                    pkt[2] = (chunk_idx * 20) as u8;
                    pkt[3] = chunk.len() as u8;
                    for (j, c) in chunk.iter().enumerate() {
                        let off = 4 + j * 3;
                        pkt[off..off + 3].copy_from_slice(&[c.r, c.g, c.b]);
                    }
                    h.write(&pkt).map_err(|e| DeviceError::Io(e.to_string()))?;
                    let _ = h.read_timeout(&mut [0u8; 65], 5);
                }
                Ok(())
            }
        }
    }

    fn handoff_on_quit(
        &mut self,
        e: &EffectSpec,
        primary: Color,
        _: Color,
        level: f32,
        speed: f32,
    ) -> Result<(), DeviceError> {
        let (ch, base) = match &self.proto {
            QmkProtocol::Via { ch, base, .. } | QmkProtocol::KeychronPerKey { ch, base, .. } => {
                (*ch, *base)
            }
            _ => return Ok(()),
        };
        // Stock VIA effect order. A custom keymap may omit or reorder animations.
        let mode = match (ch, e) {
            (MATRIX, EffectSpec::BreathingHalo { .. }) => 2,
            (MATRIX, EffectSpec::RainbowCycle { .. } | EffectSpec::SpectrumWave { .. }) => 6,
            (LIGHT, EffectSpec::BreathingHalo { .. }) => 2,
            (LIGHT, EffectSpec::RainbowCycle { .. }) => 6,
            (LIGHT, EffectSpec::SpectrumWave { .. }) => 9,
            _ => return Ok(()),
        };
        let value = hsv(primary.scale(level));
        self.set(ch, base + HUE_SAT, &value[..2])?;
        self.set(ch, base + BRIGHTNESS, &value[2..])?;
        self.set(ch, base + SPEED, &[(speed * 100.).clamp(1., 255.) as u8])?;
        self.set(ch, base + MODE, &[mode])
    }
}

pub fn discover(
    api: &HidApi,
    yielded: &impl Fn(u16, u16) -> bool,
    claimed: &mut Vec<String>,
    plugins: &[crate::plugin_loader::DevicePluginManifest],
    out: &mut Vec<Box<dyn RgbDevice>>,
) {
    let dedicated = claimed.clone();
    for dev in api
        .device_list()
        .filter(|d| d.usage_page() == 0xff60 && d.usage() == 0x61)
    {
        let (vid, pid) = (dev.vendor_id(), dev.product_id());
        let pair = format!("{vid:04x}:{pid:04x}");
        if yielded(vid, pid) || dedicated.contains(&pair) || (vid, pid) == (0x352d, 0x2383) {
            continue;
        }
        let Ok(h) = dev.open_device(api) else {
            continue;
        };

        let (proto, led_count, mut positions) = if vid == 0x3434 {
            let via_info = probe(&h);
            if let Some((count, positions)) = probe_keychron_per_key(&h) {
                let (ch, base) = via_info.unwrap_or((MATRIX, 0));
                (
                    QmkProtocol::KeychronPerKey {
                        ch,
                        base,
                        initialized: false,
                    },
                    count,
                    positions,
                )
            } else if let Some((ch, base)) = via_info {
                (
                    QmkProtocol::Via {
                        ch,
                        base,
                        previous: None,
                    },
                    1,
                    Vec::new(),
                )
            } else {
                continue;
            }
        } else if let Some(count) = probe_vialrgb(&h) {
            (
                QmkProtocol::VialRgb { initialized: false },
                count,
                Vec::new(),
            )
        } else if let Some((ch, base)) = probe(&h) {
            (
                QmkProtocol::Via {
                    ch,
                    base,
                    previous: None,
                },
                1,
                Vec::new(),
            )
        } else if let Some(count) = probe_qmk_openrgb(&h) {
            (
                QmkProtocol::OpenRgb { initialized: false },
                count,
                Vec::new(),
            )
        } else {
            continue;
        };

        let path = dev
            .serial_number()
            .filter(|s| !s.is_empty())
            .map(str::as_bytes)
            .unwrap_or(dev.path().to_bytes());
        let suffix = path.iter().fold(2166136261u32, |v, b| {
            (v ^ u32::from(*b)).wrapping_mul(16777619)
        });
        let plugin = plugins
            .iter()
            .find(|p| p.matches_usb(&crate::plugin_loader::PluginProtocol::QmkVia, vid, pid));
        let order = plugin.and_then(|p| apply_plugin(p, led_count, &mut positions));
        let mode = match &proto {
            _ if plugin.is_some_and(|p| p.sync_mode.is_some()) => plugin
                .and_then(|p| p.sync_mode)
                .unwrap_or(DeviceSyncMode::FullDynamic),
            QmkProtocol::Via { .. } if vid == 0x3434 => DeviceSyncMode::FullDynamic,
            QmkProtocol::Via { .. } => DeviceSyncMode::StaticOnly,
            QmkProtocol::KeychronPerKey { .. }
            | QmkProtocol::VialRgb { .. }
            | QmkProtocol::OpenRgb { .. } => DeviceSyncMode::FullDynamic,
        };
        let descriptor = DeviceDescriptor {
            id: format!("qmk-via-{vid:04x}-{pid:04x}-{suffix:08x}"),
            vendor: plugin
                .map(|p| p.vendor.clone())
                .filter(|v| v != "Custom")
                .unwrap_or_else(|| dev.manufacturer_string().unwrap_or("QMK").into()),
            model: plugin
                .map(|p| p.name.as_str())
                .or(dev.product_string())
                .unwrap_or(if (vid, pid) == (0x3434, 0xe20) {
                    "Keychron K2 HE"
                } else {
                    "VIA Keyboard"
                })
                .into(),
            bus: DeviceBus::UsbHid,
            requires_pawnio: false,
            fully_supported: true,
            is_webhid_peripheral: false,
            default_sync_mode: mode,
            channels: vec![ChannelInfo {
                index: 0,
                default_sync_mode: mode,
                hardware_label: if led_count > 1 {
                    "Keyboard Per-Key Matrix".into()
                } else {
                    "Keyboard Lighting".into()
                },
                default_led_count: led_count,
                max_led_count: led_count,
                resizable: false,
                requires_user_mapping: false,
            }],
        };
        claimed.push(pair);
        out.push(Box::new(Via {
            handle: Mutex::new(h),
            descriptor,
            proto,
            positions,
            order,
            next: Instant::now(),
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn via_reports_are_volatile_and_exactly_32_bytes_plus_id() {
        assert_eq!(packet(false, 3, 2, &[1]).len(), 33);
        assert_eq!(packet(true, 2, 1, &[0xff, 0xff])[1..4], [8, 2, 1]);
        assert_eq!(
            reply(&[0, 8, 2, 1, 99, 0].repeat(6)[..33], &[8, 2, 1]),
            Some([99, 0])
        );
        assert_eq!(hsv(Color::WHITE), [0, 0, 255]);
    }

    #[test]
    fn plugin_layout_applies_only_when_the_led_count_matches() {
        let p: crate::plugin_loader::DevicePluginManifest = serde_json::from_str(
            r#"{"name":"Board","protocol":"qmk_via","vid":"0xfeed","pid":"0x0001","led_positions":[[0,0],[1,0],[2,0]],"wire_indices":[2,0,1]}"#,
        )
        .unwrap();
        let mut positions = Vec::new();
        assert_eq!(apply_plugin(&p, 3, &mut positions), Some(vec![2, 0, 1]));
        assert_eq!(positions.len(), 3);
        let mut untouched = Vec::new();
        assert_eq!(apply_plugin(&p, 4, &mut untouched), None);
        assert!(untouched.is_empty());
    }
}
