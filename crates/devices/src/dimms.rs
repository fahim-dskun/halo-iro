//! Volatile DIMM streaming, using only dedicated lighting addresses.
use halo_bus_pawnio::{BusGuard, Controller, PawnIoError};
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceDescriptor, DeviceError, DeviceSyncMode, RgbDevice,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
type Result<T> = std::result::Result<T, PawnIoError>;
struct Transaction<'a> {
    bus: &'a Controller,
    guard: BusGuard,
    addr: u8,
}
impl Transaction<'_> {
    fn get(&self, r: u8) -> Result<u8> {
        self.bus
            .dimm_read(&self.guard, self.addr, r, false)
            .map(|v| v as u8)
    }
    fn high(&self, r: u8) -> Result<u8> {
        self.bus
            .dimm_read(&self.guard, self.addr, r, true)
            .map(|v| (v >> 8) as u8)
    }
    fn set(&self, r: u8, x: u8) -> Result<()> {
        self.bus
            .dimm_write(&self.guard, self.addr, r, x.into(), false)
    }
    fn word(&self, r: u8, x: u16) -> Result<()> {
        self.bus.dimm_write(&self.guard, self.addr, r, x, true)
    }
    fn crucial(&self, r: u16, x: u8) -> Result<()> {
        self.word(0, r.swap_bytes())?;
        self.set(1, x)
    }
    fn fury(&self, send: impl FnOnce() -> Result<()>) -> Result<()> {
        self.set(8, 0x53)?;
        std::thread::sleep(Duration::from_millis(10));
        let result = send();
        let end = self.set(8, 0x44);
        result.and(end)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Vengeance,
    Corsair(usize, bool),
    Ballistix,
    Fury(usize),
    GigabyteFusion2(usize),
    HyperX(u8),
    PatriotViper(usize),
    AsrockPolychromeSmbus(usize),
}
impl Kind {
    fn count(self) -> usize {
        match self {
            Self::Vengeance => 1,
            Self::Corsair(n, _)
            | Self::Fury(n)
            | Self::GigabyteFusion2(n)
            | Self::PatriotViper(n)
            | Self::AsrockPolychromeSmbus(n) => n,
            Self::HyperX(mask) => (mask.count_ones() as usize).max(1) * 5,
            Self::Ballistix => 8,
        }
    }
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Vengeance | Self::Corsair(_, false) => ("Corsair", "Vengeance RGB"),
            Self::Corsair(_, true) => ("Corsair", "Dominator RGB"),
            Self::Ballistix => ("Crucial", "Ballistix RGB"),
            Self::Fury(12) => ("Kingston", "Fury DDR5"),
            Self::Fury(_) => ("Kingston", "Fury DDR4"),
            Self::GigabyteFusion2(_) => ("Gigabyte", "AORUS RGB Fusion 2 DRAM"),
            Self::HyperX(_) => ("HyperX", "Predator / Fury RGB"),
            Self::PatriotViper(_) => ("Patriot", "Viper RGB"),
            Self::AsrockPolychromeSmbus(_) => ("ASRock", "Polychrome SMBus"),
        }
    }
}
fn crc(data: &[u8]) -> u8 {
    data.iter().fold(0, |state, x| {
        (0..8).fold(
            state ^ x,
            |v, _| if v & 128 == 0 { v << 1 } else { (v << 1) ^ 7 },
        )
    })
}
/// LED count, RGB per LED, then the CRC of everything before it.
fn corsair_packet(n: usize, reverse: bool, colors: &[Color]) -> Vec<u8> {
    let mut buf = vec![n as u8];
    for i in 0..n {
        let c = colors[if reverse { n - 1 - i } else { i }];
        buf.extend([c.r, c.g, c.b])
    }
    buf.push(crc(&buf));
    buf
}
fn corsair_info(data: &[u8; 32], check: u8) -> Option<Kind> {
    if data[..2] != [0x1c, 0x1b] || crc(data) != check || data[28] < 4 {
        return None;
    }
    match u16::from_le_bytes([data[2], data[3]]) {
        0x200 | 0x201 | 0x600 | 0x601 | 0x800 | 0x801 | 0x810 | 0x811 => {
            Some(Kind::Corsair(12, true))
        }
        0x400 | 0x401 | 0xb00 | 0xb01 => Some(Kind::Corsair(6, false)),
        0x100 | 0x101 | 0x300 | 0x301 | 0x700 | 0x701 | 0x900 | 0x901 | 0x910 | 0x911 | 0xa00
        | 0xa01 | 0xa10 | 0xa11 => Some(Kind::Corsair(10, false)),
        _ => None,
    }
}
fn identify(t: &Transaction) -> Result<Option<Kind>> {
    if t.addr == 0x27 && (0x50..=0x53).any(|s| t.bus.is_ddr4_slot_populated(&t.guard, s)) {
        if t.bus.dimm_probe_byte(&t.guard, 0x27).is_ok() {
            let mut mask = 0u8;
            for idx in 0..4u8 {
                if t.bus.is_ddr4_slot_populated(&t.guard, 0x50 + idx) {
                    mask |= 1 << idx;
                }
            }
            if mask != 0 {
                return Ok(Some(Kind::HyperX(mask)));
            }
        }
        return Ok(None);
    }
    if t.addr == 0x77 && (0x50..=0x53).any(|s| t.bus.is_ddr4_slot_populated(&t.guard, s)) {
        if t.bus.dimm_probe_byte(&t.guard, 0x77).is_ok() {
            return Ok(Some(Kind::PatriotViper(5)));
        }
        return Ok(None);
    }
    if t.addr == 0x6a && crate::ene_ram::mainboard_manufacturer().contains("asrock") {
        if let Ok(ver) = t.bus.asrock_read_block(&t.guard, 0x6a, 0x00) {
            if ver.len() == 2 && matches!(ver[0], 1..=3) {
                let zones = t
                    .bus
                    .asrock_read_block(&t.guard, 0x6a, 0x33)
                    .map(|cfg| cfg.iter().take(6).map(|&v| v as usize).sum::<usize>())
                    .unwrap_or(5)
                    .clamp(1, 32);
                return Ok(Some(Kind::AsrockPolychromeSmbus(zones)));
            }
        }
        return Ok(None);
    }
    if matches!(t.addr,0x39..=0x3c|0x20..=0x23) {
        for i in 0..16 {
            if t.get(0xa0 + i)? != i {
                return Ok(None);
            }
        }
        for start in [0x1025u16, 0x1030] {
            let mut vendor = [0; 6];
            for (i, byte) in vendor.iter_mut().enumerate() {
                t.word(0, (start + i as u16).swap_bytes())?;
                *byte = t.get(0x81)?;
            }
            if &vendor == b"Micron" {
                return Ok(Some(Kind::Ballistix));
            }
        }
        return Ok(None);
    }
    if t.addr < 0x60 {
        if matches!(t.get(0x43), Ok(0x1a..=0x1c)) && matches!(t.get(0x44), Ok(1 | 3 | 4)) {
            t.set(0x61, 0)?;
            t.set(0x21, 0)?;
            let mut data = [0; 32];
            for x in &mut data {
                *x = t.get(0x40)?
            }
            return Ok(corsair_info(&data, t.get(0x42)?));
        }
        if (0xa0..=0xaf).all(|r| matches!(t.get(r), Ok(0xba))) {
            return Ok(Some(Kind::Vengeance));
        }
    }
    if t.addr < 0x58 {
        return Ok(None);
    }
    // 58-5F are shared with other controllers. Require a read-only signature first.
    let fury_ok = (0..4usize).all(|i| matches!(t.high(1 + i as u8), Ok(v) if v == b"FURY"[i]));
    if fury_ok {
        return Ok(match (t.addr, t.high(6)?) {
            (0x58..=0x5f, 0x21 | 0x23) => Some(Kind::Fury(10)),
            (0x60..=0x67, 0x10..=0x13 | 0x15) => Some(Kind::Fury(12)),
            _ => None,
        });
    }
    if t.addr == 0x67 {
        t.set(0xe1, 0x01)?;
        if t.bus.dimm_read(&t.guard, 0x67, 0xed, true)? == 0x3282
            && t.bus.dimm_read(&t.guard, 0x67, 0xeb, true)? == 0x0800
        {
            return Ok(Some(Kind::GigabyteFusion2(5)));
        }
    }
    Ok(None)
}
fn stream(t: &Transaction, kind: Kind, colors: &[Color], initialize: bool) -> Result<()> {
    match kind {
        Kind::Vengeance => {
            let c = colors[0];
            for (r, v) in [(0xa4, 0), (0xb0, c.r), (0xb1, c.g), (0xb2, c.b), (0xa6, 0)] {
                t.set(r, v)?
            }
        }
        Kind::Ballistix => {
            if initialize {
                for (r, v) in [(0x820f, 0xcf), (0x82ee, 0), (0x82ef, 16), (0x82f0, 0x84)] {
                    t.crucial(r, v)?
                }
            }
            for (i, c) in colors.iter().enumerate() {
                for (base, v) in [(0x8300, c.r), (0x8340, c.g), (0x8380, c.b)] {
                    t.crucial(base + i as u16, v)?
                }
            }
        }
        Kind::Corsair(n, reverse) => {
            let buf = corsair_packet(n, reverse, colors);
            // Same order as OpenRGB: block writes first. The word scheme below is
            // only for buses that cannot do block writes.
            let (first, rest) = buf.split_at(buf.len().min(32));
            if t.bus
                .corsair_write_block(&t.guard, t.addr, 0x31, first)
                .is_ok()
            {
                if !rest.is_empty() {
                    t.bus.corsair_write_block(&t.guard, t.addr, 0x32, rest)?;
                }
                return Ok(());
            }
            // Word transport packs the middle byte in the low nibbles of two commands.
            for (idx, chunk) in buf.chunks(5).enumerate() {
                let mut p = [0; 5];
                p[..chunk.len()].copy_from_slice(chunk);
                t.word(
                    if idx == 0 { 0x90 } else { 0xa0 } | (p[2] & 15),
                    u16::from_le_bytes([p[0], p[1]]),
                )?;
                if chunk.len() > 2 {
                    t.word(0xa0 | (p[2] >> 4), u16::from_le_bytes([p[3], p[4]]))?
                }
            }
        }
        Kind::Fury(_) => t.fury(|| {
            if initialize {
                t.set(9, 0x10)?;
                t.set(0x20, 100)?
            }
            for (i, c) in colors.iter().enumerate() {
                let r = 0x50 + 3 * i as u8;
                t.set(r, c.r)?;
                t.set(r + 2, c.b)?;
                t.set(r + 1, c.g)?;
            }
            Ok(())
        })?,
        Kind::GigabyteFusion2(_) => {
            for (led, c) in colors.iter().enumerate() {
                let mut pkt = [0u8; 32];
                pkt[0] = 1u8 << (led.min(5));
                pkt[9] = 0x02; // pulse hack for per-LED direct
                pkt[10] = 100;
                pkt[12] = c.b;
                pkt[13] = c.g;
                pkt[14] = c.r;
                pkt[16] = 1;
                pkt[22] = 2;
                pkt[29] = 1;
                pkt[30] = 1;
                let len = if initialize || led == 0 { 32 } else { 15 };
                t.bus
                    .dimm_write_fusion2_block(&t.guard, t.addr, 0x20, &pkt[..len])?;
                t.set(0x28, 0x0f)?;
            }
        }
        Kind::HyperX(mask) => {
            t.set(0xe1, 0x01)?;
            if initialize {
                t.set(0xe5, 0x21)?;
            }
            let slot_bases = [0x11u8, 0x71, 0x41, 0xa1];
            let mut offset = 0usize;
            for (slot_idx, base) in slot_bases.iter().enumerate() {
                if (mask & (1 << slot_idx)) == 0 {
                    continue;
                }
                for led in 0..5usize {
                    let c = colors[offset.min(colors.len().saturating_sub(1))];
                    offset += 1;
                    let r = base + (led as u8) * 3;
                    t.set(r, c.r)?;
                    t.set(r + 1, c.g)?;
                    t.set(r + 2, c.b)?;
                    t.set(base + 0x10 + (led as u8) * 3, 0x64)?;
                }
            }
            t.set(0xe1, 0x02)?;
            t.set(0xe1, 0x03)?;
        }
        Kind::PatriotViper(_) => {
            t.bus
                .viper_write(&t.guard, t.addr, 0xff, 0xff, 0xff, 0xff)?;
            t.bus
                .viper_write(&t.guard, t.addr, 0x01, 0x04, 0x00, 0x00)?;
            if initialize {
                t.bus
                    .viper_write(&t.guard, t.addr, 0x03, 0x07, 0x00, 0x00)?;
            }
            for (led, c) in colors.iter().take(5).enumerate() {
                t.bus
                    .viper_write(&t.guard, t.addr, 0x30 + led as u8, c.r, c.b, c.g)?;
            }
            t.bus
                .viper_write(&t.guard, t.addr, 0x35, 0x01, 0x00, 0x00)?;
        }
        Kind::AsrockPolychromeSmbus(_) => {
            if initialize {
                t.bus.asrock_write_block(&t.guard, t.addr, 0x30, &[0x11])?;
                std::thread::sleep(Duration::from_millis(1));
            }
            for (led, c) in colors.iter().enumerate() {
                t.bus
                    .asrock_write_block(&t.guard, t.addr, 0x31, &[led as u8])?;
                std::thread::sleep(Duration::from_millis(1));
                t.bus
                    .asrock_write_block(&t.guard, t.addr, 0x34, &[c.r, c.g, c.b])?;
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
    Ok(())
}
struct Dimm {
    desc: DeviceDescriptor,
    bus: Arc<Controller>,
    addr: u8,
    kind: Kind,
    next: Instant,
    init: bool,
}
impl RgbDevice for Dimm {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.desc
    }
    fn try_write_channel(
        &mut self,
        i: usize,
        leds: &[Color],
    ) -> std::result::Result<bool, DeviceError> {
        if Instant::now() < self.next {
            return Ok(false);
        }
        self.next = Instant::now() + Duration::from_millis(75);
        self.write_channel(i, leds).map(|()| true)
    }
    fn write_channel(&mut self, i: usize, leds: &[Color]) -> std::result::Result<(), DeviceError> {
        if i != 0 || leds.len() != self.kind.count() {
            return Err(DeviceError::InvalidChannel(i));
        }
        let result = BusGuard::acquire().and_then(|guard| {
            stream(
                &Transaction {
                    bus: &self.bus,
                    addr: self.addr,
                    guard,
                },
                self.kind,
                leds,
                self.init,
            )
        });
        self.init = result.is_err();
        result.map_err(|e| DeviceError::TransientIo(e.to_string()))
    }
}
pub fn discover(bus: &Arc<Controller>, log: &mut Vec<String>) -> Vec<Box<dyn RgbDevice>> {
    let mut out: Vec<Box<dyn RgbDevice>> = vec![];
    for addr in (0x18..=0x23)
        .chain([0x27u8, 0x6a, 0x77])
        .chain(0x39..=0x3c)
        .chain(0x58..=0x67)
    {
        let Ok(guard) = BusGuard::acquire() else {
            log.push("SMBus mutex unavailable".into());
            break;
        };
        let Ok(Some(kind)) = identify(&Transaction { bus, guard, addr }) else {
            continue;
        };
        let n = kind.count();
        let (vendor, model) = kind.label();
        let mode = DeviceSyncMode::FullDynamic;
        let desc = DeviceDescriptor {
            id: format!("dimm-{addr:02X}"),
            vendor: vendor.into(),
            model: model.into(),
            requires_pawnio: true,
            fully_supported: true,
            bus: DeviceBus::SmbusPawnIo,
            default_sync_mode: mode,
            is_webhid_peripheral: false,
            channels: vec![ChannelInfo {
                index: 0,
                hardware_label: format!("{vendor} {model}"),
                default_led_count: n,
                max_led_count: n,
                resizable: false,
                requires_user_mapping: false,
                default_sync_mode: mode,
            }],
        };
        out.push(Box::new(Dimm {
            desc,
            bus: bus.clone(),
            addr,
            kind,
            next: Instant::now(),
            init: true,
        }));
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn corsair_packet_sizes_match_the_block_registers() {
        let colors: Vec<Color> = (0..12).map(|i| Color::new(i, 100, 200)).collect();
        let vengeance = corsair_packet(10, false, &colors);
        assert_eq!(vengeance.len(), 32);
        assert_eq!(vengeance[..4], [10, 0, 100, 200]);
        assert_eq!(vengeance[31], crc(&vengeance[..31]));
        let dominator = corsair_packet(12, true, &colors);
        assert_eq!(dominator.len(), 38);
        assert_eq!(dominator[..4], [12, 11, 100, 200]);
    }
    #[test]
    fn corsair_identity_requires_live_protocol_and_crc() {
        assert_eq!(crc(b"123456789"), 0xf4);
        let mut b = [0; 32];
        b[..4].copy_from_slice(&[0x1c, 0x1b, 1, 8]);
        b[28] = 4;
        let sum = crc(&b);
        assert_eq!(corsair_info(&b, sum), Some(Kind::Corsair(12, true)));
        b[2] ^= 1;
        assert_eq!(corsair_info(&b, sum), None);
        b[28] = 3;
        assert_eq!(corsair_info(&b, crc(&b)), None);
    }
}
