//! Volatile static effects for verified HID collections and feature pages.
use halo_core_types::{ChannelInfo, Color, DeviceBus, DeviceDescriptor, DeviceError, RgbDevice};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

fn error(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(e.to_string())
}
fn output(h: &HidDevice, p: &[u8]) -> Result<(), DeviceError> {
    if h.write(p).map_err(error)? != p.len() {
        return Err(error("Short HID output"));
    }
    Ok(())
}
fn chroma(class: u8, command: u8, args: &[u8]) -> [u8; 91] {
    let mut p = [0; 91];
    p[2] = 0xff;
    p[6] = args.len() as u8;
    p[7] = class;
    p[8] = command;
    p[9..9 + args.len()].copy_from_slice(args);
    p[89] = p[3..89].iter().fold(0, |v, x| v ^ x);
    p
}
fn razer_exchange(h: &HidDevice, p: &[u8; 91]) -> Result<[u8; 91], DeviceError> {
    h.send_feature_report(p).map_err(error)?;
    std::thread::sleep(std::time::Duration::from_millis(2));
    let mut r = [0; 91];
    let n = h.get_feature_report(&mut r).map_err(error)?;
    if n != 91
        || r[1] != 2
        || r[2] != p[2]
        || r[6..9] != p[6..9]
        || r[89] != r[3..89].iter().fold(0, |v, x| v ^ x)
    {
        return Err(error("Unexpected Chroma response"));
    }
    Ok(r)
}
fn hidpp(h: &HidDevice, feat: u8, func: u8, data: &[u8]) -> Result<[u8; 16], DeviceError> {
    let mut p = [0; 20];
    p[..4].copy_from_slice(&[0x11, 0xff, feat, func | 9]);
    p[4..4 + data.len()].copy_from_slice(data);
    output(h, &p)?;
    let mut r = [0; 64];
    for _ in 0..4 {
        let n = h.read_timeout(&mut r, 80).map_err(error)?;
        if n == 0 {
            break;
        }
        if n == 20 && r[..4] == p[..4] {
            return Ok(r[4..20].try_into().unwrap());
        }
    }
    Err(error("Missing matching HID++ response"))
}
fn logitech(h: &HidDevice) -> Result<Protocol, DeviceError> {
    probe_hidpp(|feat, func, data| hidpp(h, feat, func, data))
}
fn probe_hidpp(
    mut query: impl FnMut(u8, u8, &[u8]) -> Result<[u8; 16], DeviceError>,
) -> Result<Protocol, DeviceError> {
    for page in [0x8071u16, 0x8070] {
        let modern = page == 0x8071;
        let feat = query(0, 0, &page.to_be_bytes())?[0];
        if feat == 0 {
            continue;
        }
        let caps = query(feat, 0, if modern { &[255, 255, 0] } else { &[] })?;
        let count = caps[if modern { 2 } else { 0 }];
        if !(1..=16).contains(&count) {
            continue;
        }
        let mut zones = Vec::new();
        for z in 0..count {
            let info = query(feat, if modern { 0 } else { 0x10 }, &[z, 255, 0])?;
            if info[0] != z {
                return Err(error("Unexpected HID++ zone index"));
            }
            for e in 0..info[if modern { 4 } else { 3 }].min(32) {
                let id = query(feat, if modern { 0 } else { 0x20 }, &[z, e, 0])?;
                if id[..4] == [z, e, 0, 1] {
                    zones.push((z, e));
                    break;
                }
            }
        }
        if !zones.is_empty() {
            return Ok(Protocol::Logitech {
                feat,
                func: if modern { 0x10 } else { 0x30 },
                zones,
            });
        }
    }
    Err(error("No verified HID++ fixed-color zone"))
}
fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
enum Protocol {
    Razer,
    RazerMatrix {
        rows: usize,
        cols: usize,
    },
    RazerArgb {
        channels: usize,
    },
    SteelSeries,
    SteelSeriesZone {
        report: [u8; 65],
    },
    WootingV3 {
        led_count: usize,
    },
    Logitech {
        feat: u8,
        func: u8,
        zones: Vec<(u8, u8)>,
    },
    SonyDualSense {
        bluetooth: bool,
    },
    SonyDs4 {
        bluetooth: bool,
    },
}
struct Device {
    handle: Mutex<HidDevice>,
    protocol: Protocol,
    descriptor: DeviceDescriptor,
}
fn candidate(vid: u16, pid: u16, iface: i32, page: u16, usage: u16) -> bool {
    if crate::filtered_reason(vid, pid).is_some() {
        return false;
    }
    if (vid, pid) == (0x1532, 0x0f1f) {
        return iface >= 0 && (page >= 0xff00 || page == 1);
    }
    if vid == 0x054c && matches!(pid, 0x0ce6 | 0x0df2 | 0x05c4 | 0x09cc | 0x0ba0) {
        return page == 1 && (usage == 5 || usage == 4);
    }
    if let Some(binding) = crate::registry::hid_binding(vid, pid, iface, page, usage) {
        if matches!(
            (vid, binding.6),
            (0x1532, "DetectRazerControllers")
                | (0x046d, "DetectLogitechWired")
                | (0x31e3 | 0x03eb, "DetectWootingControllers")
        ) || matches!(
            (vid, binding.6),
            (0x1038, name) if name.starts_with("DetectSteelSeries")
        ) {
            return true;
        }
    }
    if crate::registry::peripheral(vid, pid).is_none() {
        return false;
    }
    match (vid, pid) {
        (0x1532, 0x0203 | 0x0209 | 0x0046) => iface >= 0 && page == 1 && usage == 0,
        (0x1038, 0x184c) => iface == 3 && page >= 0xff00,
        (0x046d, 0xc336 | 0xc332 | 0xc08b) => matches!(page, 0xff00 | 0xff43) && usage == 2,
        _ => false,
    }
}
fn open(api: &HidApi, d: &DeviceInfo) -> Result<Device, DeviceError> {
    let h = d.open_device(api).map_err(error)?;
    let i = h.get_device_info().map_err(error)?;
    if i.path() != d.path()
        || !candidate(
            i.vendor_id(),
            i.product_id(),
            i.interface_number(),
            i.usage_page(),
            i.usage(),
        )
    {
        return Err(error("HID collection changed"));
    }
    let (protocol, channels_override) = match i.vendor_id() {
        0x1532 => {
            let r = razer_exchange(&h, &chroma(0, 0x81, &[0, 0]))?;
            if r[9] == 0 || r[9] == 255 {
                return Err(error("Invalid Chroma firmware"));
            }
            if i.product_id() == 0x0f1f {
                let channels: Vec<ChannelInfo> = (0..6)
                    .map(|idx| ChannelInfo {
                        default_sync_mode: halo_core_types::DeviceSyncMode::FullDynamic,
                        index: idx,
                        hardware_label: format!("ARGB Port {}", idx + 1),
                        default_led_count: 15,
                        max_led_count: 80,
                        requires_user_mapping: true,
                        resizable: true,
                    })
                    .collect();
                (Protocol::RazerArgb { channels: 6 }, Some(channels))
            } else if razer_exchange(&h, &chroma(0x0f, 0x82, &[0, 0])).is_ok() {
                let mut chs = vec![ChannelInfo {
                    default_sync_mode: halo_core_types::DeviceSyncMode::StaticOnly,
                    index: 0,
                    hardware_label: i.product_string().unwrap_or("Razer Matrix").to_string(),
                    default_led_count: 24,
                    max_led_count: 132,
                    requires_user_mapping: false,
                    resizable: false,
                }];
                (
                    Protocol::RazerMatrix { rows: 6, cols: 22 },
                    Some(std::mem::take(&mut chs)),
                )
            } else {
                (Protocol::Razer, None)
            }
        }
        0x1038 => {
            if i.product_id() == 0x184c {
                output(&h, &[0, 0x10, 0])?;
                let mut r = [0; 64];
                if h.read_timeout(&mut r, 120).map_err(error)? != 2
                    || matches!(&r[..2], [0, 0] | [255, 255])
                {
                    return Err(error("Invalid Rival 3 firmware"));
                }
                (Protocol::SteelSeries, None)
            } else {
                // SteelSeries Apex / Aerox / QCK 0x21 direct frame support
                (Protocol::SteelSeriesZone { report: [0u8; 65] }, None)
            }
        }
        0x31e3 | 0x03eb => (Protocol::WootingV3 { led_count: 120 }, None),
        0x054c => {
            let bluetooth = d.interface_number() == -1;
            if matches!(i.product_id(), 0x0ce6 | 0x0df2) {
                (Protocol::SonyDualSense { bluetooth }, None)
            } else {
                (Protocol::SonyDs4 { bluetooth }, None)
            }
        }
        _ => {
            let p = logitech(&h)?;
            (p, None)
        }
    };
    let count = match &protocol {
        Protocol::Razer
        | Protocol::SteelSeriesZone { .. }
        | Protocol::SonyDualSense { .. }
        | Protocol::SonyDs4 { .. } => 1,
        Protocol::RazerMatrix { .. } => 24,
        Protocol::RazerArgb { .. } => 15,
        Protocol::SteelSeries => 4,
        Protocol::WootingV3 { led_count } => *led_count,
        Protocol::Logitech { zones, .. } => zones.len(),
    };
    let name = d.product_string().unwrap_or("RGB peripheral").to_string();
    let default_mode = match &protocol {
        Protocol::RazerArgb { .. } | Protocol::RazerMatrix { .. } | Protocol::WootingV3 { .. } => {
            halo_core_types::DeviceSyncMode::FullDynamic
        }
        _ => halo_core_types::DeviceSyncMode::StaticOnly,
    };
    let channels = channels_override.unwrap_or_else(|| {
        vec![ChannelInfo {
            default_sync_mode: default_mode,
            index: 0,
            hardware_label: name.clone(),
            default_led_count: count,
            max_led_count: count,
            requires_user_mapping: false,
            resizable: false,
        }]
    });
    let peripheral = !matches!(&protocol, Protocol::RazerArgb { .. });
    Ok(Device {
        handle: Mutex::new(h),
        protocol,
        descriptor: DeviceDescriptor {
            is_webhid_peripheral: peripheral,
            default_sync_mode: default_mode,
            id: format!("hid-{}", d.path().to_string_lossy()),
            vendor: d.manufacturer_string().unwrap_or("HID").into(),
            model: name,
            bus: DeviceBus::UsbHid,
            requires_pawnio: false,
            fully_supported: true,
            channels,
        },
    })
}
fn rival(zone: u8, c: Color) -> [u8; 8] {
    [0, 5, 0, zone, c.r, c.g, c.b, 100]
}
impl RgbDevice for Device {
    fn category(&self) -> Option<halo_core_types::DeviceCategory> {
        use halo_core_types::DeviceCategory as Category;
        if matches!(&self.protocol, Protocol::RazerArgb { .. }) {
            return Some(Category::LedStrip);
        }
        if matches!(&self.protocol, Protocol::WootingV3 { .. }) {
            return Some(Category::Keyboard);
        }
        let name = self.descriptor.model.to_ascii_lowercase();
        if [
            "keyboard",
            "huntsman",
            "blackwidow",
            "cynosa",
            "deathstalker",
            "ornata",
            "apex",
        ]
        .iter()
        .any(|term| name.contains(term))
        {
            return Some(Category::Keyboard);
        }
        if ["headset", "kraken", "arctis", "headphone"]
            .iter()
            .any(|term| name.contains(term))
        {
            return Some(Category::Headset);
        }
        if ["mousepad", "mouse pad", "qck", "firefly", "goliathus"]
            .iter()
            .any(|term| name.contains(term))
        {
            return Some(Category::DeskMat);
        }
        if matches!(
            &self.protocol,
            Protocol::SonyDualSense { .. } | Protocol::SonyDs4 { .. }
        ) {
            return Some(Category::Other);
        }
        None
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn write_channel(&mut self, i: usize, leds: &[Color]) -> Result<(), DeviceError> {
        let info = self
            .descriptor
            .channels
            .get(i)
            .ok_or(DeviceError::InvalidChannel(i))?;
        if leds.is_empty() || leds.len() > info.max_led_count {
            return Err(error("Unexpected peripheral frame length"));
        }
        let h = self.handle.get_mut().map_err(error)?;
        match &mut self.protocol {
            Protocol::Razer => {
                let c = leds[0];
                razer_exchange(h, &chroma(3, 0x0a, &[6, c.r, c.g, c.b]))?;
            }
            Protocol::RazerMatrix { rows, cols } => {
                let step = (*cols).min(22);
                for r in 0..*rows {
                    let mut args = vec![0x00, 0x00, r as u8, 0, (step - 1) as u8];
                    for c_idx in 0..step {
                        let c = leds[(r * step + c_idx) % leds.len()];
                        args.extend_from_slice(&[c.r, c.g, c.b]);
                    }
                    razer_exchange(h, &chroma(0x0f, 0x03, &args))?;
                }
                razer_exchange(h, &chroma(0x0f, 0x02, &[0x00, 0x00, 0x08, 0x00, 0x01]))?;
            }
            Protocol::RazerArgb { channels } => {
                if i >= *channels {
                    return Err(DeviceError::InvalidChannel(i));
                }
                let n = leds.len().min(20);
                let mut args = vec![0x00, 0x00, i as u8, 0, (n - 1) as u8];
                for &c in leds.iter().take(n) {
                    args.extend_from_slice(&[c.r, c.g, c.b]);
                }
                razer_exchange(h, &chroma(0x0f, 0x03, &args))?;
                razer_exchange(h, &chroma(0x0f, 0x02, &[0x00, 0x00, 0x08, 0x00, 0x01]))?;
            }
            Protocol::SteelSeries => {
                for (i, &c) in leds.iter().enumerate() {
                    output(h, &rival(1 + i as u8, c))?;
                }
            }
            Protocol::SteelSeriesZone { report, .. } => {
                let c = leds[0];
                report.fill(0);
                report[1..6].copy_from_slice(&[0x21, 0xff, c.r, c.g, c.b]);
                h.send_feature_report(report).map_err(error)?;
            }
            Protocol::WootingV3 { .. } => {
                let mut pkt = vec![0u8; 2046];
                pkt[0..4].copy_from_slice(&[4, 0xd1, 0xda, 0x0b]);
                for (idx, c) in leds.iter().take(120).enumerate() {
                    let c16: u16 = (u16::from(c.r & 0xf8) << 8)
                        | (u16::from(c.g & 0xfc) << 3)
                        | (u16::from(c.b & 0xf8) >> 3);
                    let off = 4 + idx * 2;
                    pkt[off..off + 2].copy_from_slice(&c16.to_le_bytes());
                }
                output(h, &pkt)?;
            }
            Protocol::Logitech { feat, func, zones } => {
                for ((z, e), c) in zones.iter().zip(leds) {
                    hidpp(
                        h,
                        *feat,
                        *func,
                        &[
                            *z,
                            *e,
                            c.r,
                            c.g,
                            c.b,
                            if *c == Color::BLACK { 0 } else { 2 },
                        ],
                    )?;
                }
            }
            Protocol::SonyDualSense { bluetooth } => {
                let c = leds[0];
                if *bluetooth {
                    let mut buf = [0u8; 79];
                    buf[0] = 0xa2;
                    buf[1] = 0x31;
                    buf[2] = 0x02;
                    buf[3] = 0x0f;
                    buf[4] = 0x55;
                    buf[41] = 0xff;
                    buf[44] = 0x02;
                    buf[45] = 0x02;
                    buf[46] = 0x20;
                    buf[47..50].copy_from_slice(&[c.r, c.g, c.b]);
                    let crc = crc32_ieee(&buf[..75]);
                    buf[75..79].copy_from_slice(&crc.to_le_bytes());
                    output(h, &buf[1..])?;
                } else {
                    let mut buf = [0u8; 48];
                    buf[0] = 0x02;
                    buf[1] = 0x0f;
                    buf[2] = 0x55;
                    buf[39] = 0xff;
                    buf[43] = 0x02;
                    buf[44] = 0x20;
                    buf[45..48].copy_from_slice(&[c.r, c.g, c.b]);
                    output(h, &buf)?;
                }
            }
            Protocol::SonyDs4 { bluetooth } => {
                let c = leds[0];
                if *bluetooth {
                    let mut buf = [0u8; 79];
                    buf[0..5].copy_from_slice(&[0xa2, 0x11, 0xc0, 0x00, 0x07]);
                    buf[9..12].copy_from_slice(&[c.r, c.g, c.b]);
                    let crc = crc32_ieee(&buf[..75]);
                    buf[75..79].copy_from_slice(&crc.to_le_bytes());
                    output(h, &buf[1..])?;
                } else {
                    let buf = [
                        0x05, 0x07, 0x00, 0x00, 0x00, 0x00, c.r, c.g, c.b, 0x00, 0x00,
                    ];
                    output(h, &buf)?;
                }
            }
        }
        Ok(())
    }
}
pub fn discover(api: &HidApi, yielded: &impl Fn(u16, u16) -> bool) -> Vec<Box<dyn RgbDevice>> {
    api.device_list()
        .filter(|d| !yielded(d.vendor_id(), d.product_id()))
        .filter(|i| {
            candidate(
                i.vendor_id(),
                i.product_id(),
                i.interface_number(),
                i.usage_page(),
                i.usage(),
            )
        })
        .filter_map(|i| match open(api, i) {
            Ok(d) => Some(Box::new(d) as Box<dyn RgbDevice>),
            Err(e) => {
                eprintln!(
                    "HID peripheral {:04x}:{:04x} interface {}: {e}",
                    i.vendor_id(),
                    i.product_id(),
                    i.interface_number()
                );
                None
            }
        })
        .collect()
}
pub fn test(vendor: u16) -> Result<(), DeviceError> {
    let api = HidApi::new().map_err(error)?;
    if vendor == 0x1532 {
        for i in api.device_list().filter(|d| {
            d.vendor_id() == vendor
                && d.product_id() == 0xbf
                && d.interface_number() == 1
                && d.usage_page() == 1
                && d.usage() == 0
        }) {
            let h = i.open_device(&api).map_err(error)?;
            let d = h.get_device_info().map_err(error)?;
            if d.path() == i.path()
                && d.vendor_id() == vendor
                && d.product_id() == 0xbf
                && h.get_product_string().map_err(error)?.as_deref() == Some("DeathAdder V4 Pro")
            {
                println!("1532:00BF DeathAdder V4 Pro verified. Mouse DPI and dongle notification indicators only.");
                return Ok(());
            }
        }
    }
    if let Some(i) = api.device_list().find(|i| {
        i.vendor_id() == vendor
            && candidate(
                vendor,
                i.product_id(),
                i.interface_number(),
                i.usage_page(),
                i.usage(),
            )
    }) {
        let mut d = open(&api, i)?;
        let n = d.descriptor.channels[0].default_led_count;
        d.write_channel(
            0,
            &vec![
                Color {
                    r: 210,
                    g: 190,
                    b: 245
                };
                n
            ],
        )?;
        std::thread::sleep(std::time::Duration::from_secs(3));
        return Ok(());
    }
    Err(error("No verified peripheral found"))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovers_hidpp_static_by_effect_id_on_both_pages() {
        for modern in [true, false] {
            let protocol = probe_hidpp(|feat, func, args| {
                let mut out = [0; 16];
                if feat == 0 {
                    if args == [0x80, if modern { 0x71 } else { 0x70 }] {
                        out[0] = 12
                    }
                } else if args.is_empty() || args == [255, 255, 0] {
                    out[if modern { 2 } else { 0 }] = 1
                } else if args == [0, 255, 0] {
                    assert_eq!(func, if modern { 0 } else { 0x10 });
                    out[if modern { 4 } else { 3 }] = 2
                } else if args == [0, 1, 0] {
                    assert_eq!(func, if modern { 0 } else { 0x20 });
                    out[..4].copy_from_slice(&[0, 1, 0, 1]);
                }
                Ok(out)
            })
            .unwrap();
            let Protocol::Logitech { feat, func, zones } = protocol else {
                panic!("Expected HID++")
            };
            assert_eq!(feat, 12);
            assert_eq!(func, if modern { 0x10 } else { 0x30 });
            assert_eq!(zones, [(0, 1)]);
        }
        assert!(probe_hidpp(|_, _, _| Ok([0; 16])).is_err());
    }
    #[test]
    fn chroma_firmware_and_static() {
        let p = chroma(0, 0x81, &[0, 0]);
        assert_eq!(&p[6..9], &[2, 0, 0x81]);
        assert_eq!(p[89], 0x83);
        let p = chroma(3, 10, &[6, 1, 2, 3]);
        assert_eq!(&p[6..13], &[4, 3, 10, 6, 1, 2, 3]);
        assert_eq!(p.len(), 91);
    }
    #[test]
    fn rival_frame_and_collection_filter() {
        assert_eq!(
            rival(2, Color { r: 1, g: 2, b: 3 }),
            [0, 5, 0, 2, 1, 2, 3, 100]
        );
        assert!(candidate(0x046d, 0xc083, 1, 0xff00, 2));
        assert!(!candidate(0x046d, 0xc083, 2, 0xff00, 2));
        assert!(candidate(0x1532, 0x0203, 2, 1, 2));
        assert!(!candidate(0x1532, 0xbf, 1, 1, 0));
        assert!(!candidate(0x046d, 0xffff, 1, 0xff00, 2));
        assert!(!candidate(0x1038, 0x184c, 0, 1, 2));
        assert!(candidate(0x054c, 0x0ce6, 0, 1, 5));
        assert_eq!(crc32_ieee(b"123456789"), 0xcbf4_3926);
    }
}
