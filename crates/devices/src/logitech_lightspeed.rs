//! Logitech Lightspeed wireless mice and the Powerplay mat.
//!
//! Protocol facts follow OpenRGB's `LogitechLightspeedController` and `logitech_device`
//! (GPL-2.0-or-later, detector `DetectLogitechWireless`). These virtual devices speak
//! HID++ on usage 2, addressed as device index `0xFF`. A long report is id `0x11` and
//! 20 bytes. The wireless connection check is a short report (id `0x10`, 7 bytes) reading
//! register `0x02`; data byte 1 equal to `0x09` means the device is not connected.
//!
//! RGB is feature page `0x8070`, or `0x8071` when `0x8070` is missing. Direct color uses
//! the first zone's "on" effect index for every zone. Page `0x8070` clears the persistence
//! byte. Page `0x8071` sets that byte the way OpenRGB does, and its zone count keeps only
//! the low byte of the 16-bit field. An `0x8071` device therefore stays in Static Only and
//! an unchanged color is not written again. No separate save command is sent. OpenRGB
//! closes the handle without restoring an onboard effect, and so does this driver.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice, HidError};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectLogitechWireless";

const DEVICE_INDEX: u8 = 0xFF;
const LONG_ID: u8 = 0x11;
const SHORT_ID: u8 = 0x10;
const LONG_LEN: usize = 20;
const SHORT_LEN: usize = 7;
const READ_LEN: usize = 64;
const TIMEOUT_MS: i32 = 300;
pub(crate) const ATTEMPTS: u8 = 10;
const PAGE_NAME: u16 = 0x0005;
pub(crate) const PAGE_8070: u16 = 0x8070;
const PAGE_8071: u16 = 0x8071;
const GET_REGISTER: u8 = 0x81;
const CONNECTION_REGISTER: u8 = 0x02;
const NOT_CONNECTED: u8 = 0x09;
const CMD_GET_FEATURE: u8 = 0x01;
const CMD_NAME_LENGTH: u8 = 0x01;
const CMD_NAME: u8 = 0x11;
const CMD_TYPE: u8 = 0x21;
const CMD_COUNT: u8 = 0x00;
const CMD_ZONE: u8 = 0x10;
const CMD_EFFECT: u8 = 0x20;
const CMD_SET_8070: u8 = 0x30;
const CMD_SET_8071: u8 = 0x10;
const CMD_SW_CONTROL: u8 = 0x80;
const CMD_8071_CONTROL: u8 = 0x50;
const MODE_ON: u16 = 0x0001;
const LOCATIONS: [&str; 12] = [
    "Unknown",
    "Primary",
    "Logo",
    "Left",
    "Right",
    "Combined",
    "Group One",
    "Group Two",
    "Group Three",
    "Group Four",
    "Group Five",
    "Group Six",
];

struct Model {
    pid: u16,
    category: DeviceCategory,
}

const MODELS: &[Model] = &[
    Model {
        pid: 0x4053,
        category: DeviceCategory::Mouse,
    },
    Model {
        pid: 0x405d,
        category: DeviceCategory::Mouse,
    },
    Model {
        pid: 0x405f,
        category: DeviceCategory::DeskMat,
    },
    Model {
        pid: 0x4067,
        category: DeviceCategory::Mouse,
    },
    Model {
        pid: 0x4070,
        category: DeviceCategory::Mouse,
    },
    Model {
        pid: 0x4079,
        category: DeviceCategory::Mouse,
    },
    Model {
        pid: 0x407f,
        category: DeviceCategory::Mouse,
    },
    Model {
        pid: 0x4086,
        category: DeviceCategory::Mouse,
    },
    Model {
        pid: 0x4087,
        category: DeviceCategory::Mouse,
    },
];

pub(crate) struct Zone {
    pub(crate) wire: u8,
    pub(crate) location: u16,
}

pub(crate) struct Probe {
    pub(crate) feature: u8,
    pub(crate) page: u16,
    pub(crate) on_effect: u8,
    pub(crate) zones: Vec<Zone>,
    pub(crate) name: String,
    pub(crate) kind: u8,
}

pub struct LogitechLightspeed {
    descriptor: DeviceDescriptor,
    category: DeviceCategory,
    dev: Mutex<HidDevice>,
    device_index: u8,
    feature: u8,
    page_8070: bool,
    on_effect: u8,
    wires: Vec<u8>,
    last: Vec<Option<Color>>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Logitech Lightspeed: {err}"))
}

fn model(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.pid == pid)
}

pub(crate) fn long_report_at(index: u8, feature: u8, command: u8, data: &[u8]) -> [u8; LONG_LEN] {
    let mut report = [0u8; LONG_LEN];
    report[0] = LONG_ID;
    report[1] = index;
    report[2] = feature;
    report[3] = command;
    let n = data.len().min(LONG_LEN - 4);
    report[4..4 + n].copy_from_slice(&data[..n]);
    report
}

pub(crate) fn connection_report_at(index: u8) -> [u8; SHORT_LEN] {
    [SHORT_ID, index, GET_REGISTER, CONNECTION_REGISTER, 0, 0, 0]
}

pub(crate) fn direct_report_at(index: u8, feature: u8, on: bool) -> [u8; LONG_LEN] {
    let bit = u8::from(on);
    long_report_at(index, feature, CMD_SW_CONTROL, &[bit, bit])
}

pub(crate) fn control_8071_report_at(index: u8, feature: u8) -> [u8; LONG_LEN] {
    long_report_at(index, feature, CMD_8071_CONTROL, &[1, 3, 5])
}

pub(crate) fn color_report_at(
    index: u8,
    feature: u8,
    page_8070: bool,
    zone: u8,
    effect: u8,
    color: Color,
) -> [u8; LONG_LEN] {
    let mut data = [0u8; 16];
    data[0] = zone;
    data[1] = effect;
    data[2] = color.r;
    data[3] = color.g;
    data[4] = color.b;
    if !page_8070 {
        data[12] = 0x01;
    }
    let command = if page_8070 {
        CMD_SET_8070
    } else {
        CMD_SET_8071
    };
    long_report_at(index, feature, command, &data)
}

/// OpenRGB assigns the 16-bit 0x8071 count to a `uint8_t`, so only the low byte is kept.
pub(crate) fn zone_count_8071(data: &[u8]) -> u8 {
    data.get(2).copied().unwrap_or(0)
}

/// An 0x8070 zone reply is ignored when its index is 0x10 or its location high byte is 0x02.
pub(crate) fn zone_8070(data: &[u8]) -> Option<(u8, u16, u8)> {
    if data.len() < 4 || data[0] == 0x10 || data[1] == 0x02 {
        return None;
    }
    let location = u16::from_be_bytes([data[1], data[2]]);
    Some((data[0], location, data[3]))
}

pub(crate) fn effect_mode(data: &[u8]) -> u16 {
    if data.len() < 4 {
        return 0;
    }
    u16::from_be_bytes([data[2], data[3]])
}

pub(crate) fn on_effect(modes: &[u16]) -> Option<u8> {
    modes
        .iter()
        .position(|&mode| mode == MODE_ON)
        .and_then(|i| u8::try_from(i).ok())
}

fn location_label(location: u16, index: usize) -> String {
    LOCATIONS
        .get(usize::from(location))
        .map(|name| (*name).to_string())
        .unwrap_or_else(|| format!("Zone {index}"))
}

fn name_ok(name: &str) -> bool {
    matches!(name.chars().next(), Some(first) if (32..122).contains(&(first as u32)) && name.len() > 3)
}

fn append_name_chunk(name: &mut String, payload: &[u8], name_length: usize) {
    for byte in payload.iter().copied().take_while(|&byte| byte != 0) {
        if name.len() >= name_length {
            break;
        }
        name.push(byte as char);
    }
}

fn write_exact(dev: &HidDevice, report: &[u8]) -> Result<(), DeviceError> {
    match dev.write(report) {
        Ok(n) if n == report.len() => Ok(()),
        Ok(n) => Err(DeviceError::TransientIo(format!(
            "Logitech Lightspeed: short write {n}"
        ))),
        Err(err) => Err(DeviceError::TransientIo(format!(
            "Logitech Lightspeed: {err}"
        ))),
    }
}

fn read_report(dev: &HidDevice) -> Result<([u8; READ_LEN], usize), HidError> {
    let mut buf = [0u8; READ_LEN];
    let n = dev.read_timeout(&mut buf, TIMEOUT_MS)?;
    Ok((buf, n))
}

fn transact(dev: &HidDevice, report: &[u8]) -> Result<([u8; READ_LEN], usize), DeviceError> {
    write_exact(dev, report)?;
    read_report(dev).map_err(|err| DeviceError::TransientIo(format!("Logitech Lightspeed: {err}")))
}

fn payload(buf: &[u8]) -> &[u8] {
    buf.get(4..).unwrap_or(&[])
}

pub(crate) fn connected_at(dev: &HidDevice, index: u8) -> bool {
    if dev.write(&connection_report_at(index)).is_err() {
        return false;
    }
    let (buf, _) = read_report(dev).unwrap_or(([0u8; READ_LEN], 0));
    payload(&buf).get(1).copied().unwrap_or(0) != NOT_CONNECTED
}

pub(crate) fn flush(dev: &HidDevice) {
    let mut buf = [0u8; READ_LEN];
    while dev.read_timeout(&mut buf, TIMEOUT_MS).ok().unwrap_or(0) > 0 {}
}

fn feature_index_at(dev: &HidDevice, device: u8, page: u16) -> Result<u8, DeviceError> {
    let [hi, lo] = page.to_be_bytes();
    let (buf, _) = transact(dev, &long_report_at(device, 0, CMD_GET_FEATURE, &[hi, lo]))?;
    Ok(payload(&buf).first().copied().unwrap_or(0))
}

fn read_identity_at(dev: &HidDevice, device: u8) -> Result<(String, u8), DeviceError> {
    let feature = feature_index_at(dev, device, PAGE_NAME)?;
    if feature == 0 {
        return Ok((String::new(), 0));
    }
    let (length_buf, _) = transact(dev, &long_report_at(device, feature, CMD_NAME_LENGTH, &[]))?;
    let name_length = usize::from(payload(&length_buf).first().copied().unwrap_or(0));
    let mut name = String::new();
    let mut chunks = 0;
    while name.len() < name_length && chunks < 16 {
        let before = name.len();
        let (buf, _) = transact(
            dev,
            &long_report_at(
                device,
                feature,
                CMD_NAME,
                &[u8::try_from(before).unwrap_or(u8::MAX)],
            ),
        )?;
        append_name_chunk(&mut name, payload(&buf), name_length);
        if name.len() == before {
            break;
        }
        chunks += 1;
    }
    let (type_buf, _) = transact(dev, &long_report_at(device, feature, CMD_TYPE, &[]))?;
    let kind = payload(&type_buf).first().copied().unwrap_or(0);
    Ok((name, kind))
}

fn read_zones_at(
    dev: &HidDevice,
    device: u8,
    feature: u8,
    page: u16,
) -> Result<Vec<(Zone, Vec<u16>)>, DeviceError> {
    let mut zones = Vec::new();
    if page == PAGE_8070 {
        let (mut count_buf, mut n) =
            transact(dev, &long_report_at(device, feature, CMD_COUNT, &[]))?;
        let mut reads = 0;
        while n == 20
            && count_buf.get(2) != Some(&feature)
            && count_buf.get(3) != Some(&CMD_COUNT)
            && reads < 8
        {
            (count_buf, n) = read_report(dev).map_err(io)?;
            reads += 1;
        }
        let count = payload(&count_buf).first().copied().unwrap_or(0);
        for index in 0..count {
            let (buf, n) = transact(dev, &long_report_at(device, feature, CMD_ZONE, &[index]))?;
            let header_ok =
                n == 20 && buf.get(2) == Some(&feature) && buf.get(3) == Some(&CMD_ZONE);
            let Some((wire, location, fx_count)) = zone_8070(payload(&buf)).filter(|_| header_ok)
            else {
                continue;
            };
            let mut modes = Vec::new();
            for effect in 0..fx_count {
                let (fx, _) = transact(
                    dev,
                    &long_report_at(device, feature, CMD_EFFECT, &[wire, effect]),
                )?;
                modes.push(effect_mode(payload(&fx)));
            }
            zones.push((Zone { wire, location }, modes));
        }
    } else {
        let (count_buf, _) = transact(
            dev,
            &long_report_at(device, feature, CMD_COUNT, &[0xFF, 0xFF]),
        )?;
        let count = zone_count_8071(payload(&count_buf));
        for index in 0..count {
            let (buf, _) = transact(
                dev,
                &long_report_at(device, feature, CMD_ZONE, &[index, 0xFF]),
            )?;
            let data = payload(&buf);
            let location = u16::from_be_bytes([
                data.get(2).copied().unwrap_or(0),
                data.get(3).copied().unwrap_or(0),
            ]);
            let fx_count = data.get(4).copied().unwrap_or(0);
            let mut modes = Vec::new();
            for effect in 0..fx_count {
                let (fx, _) = transact(
                    dev,
                    &long_report_at(device, feature, CMD_COUNT, &[index, effect]),
                )?;
                modes.push(effect_mode(payload(&fx)));
            }
            zones.push((
                Zone {
                    wire: index,
                    location,
                },
                modes,
            ));
        }
        let _ = transact(dev, &control_8071_report_at(device, feature));
    }
    Ok(zones)
}

fn probe(dev: &HidDevice) -> Result<Probe, DeviceError> {
    probe_at(dev, DEVICE_INDEX, true)
}

pub(crate) fn probe_at(
    dev: &HidDevice,
    device: u8,
    check_connection: bool,
) -> Result<Probe, DeviceError> {
    if check_connection && !connected_at(dev, device) {
        return Err(io("not connected"));
    }
    flush(dev);
    let (name, kind) = read_identity_at(dev, device)?;
    if !name_ok(&name) || kind > 8 {
        return Err(io("device did not identify as a Lightspeed peripheral"));
    }
    let mut page = PAGE_8070;
    let mut feature = feature_index_at(dev, device, PAGE_8070)?;
    if feature == 0 {
        page = PAGE_8071;
        feature = feature_index_at(dev, device, PAGE_8071)?;
    }
    if feature == 0 {
        return Err(io("no RGB feature page"));
    }
    let found = read_zones_at(dev, device, feature, page)?;
    let on_effect = found
        .iter()
        .find(|(zone, _)| zone.wire == 0)
        .and_then(|(_, modes)| on_effect(modes))
        .ok_or_else(|| io("no direct effect"))?;
    let _ = transact(dev, &direct_report_at(device, feature, true));
    Ok(Probe {
        feature,
        page,
        on_effect,
        zones: found.into_iter().map(|(zone, _)| zone).collect(),
        name,
        kind,
    })
}

impl LogitechLightspeed {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        let spec = model(pid).ok_or_else(|| io(format!("no Lightspeed spec for {pid:#06x}")))?;
        let dev = info.open_device(api).map_err(io)?;
        let mut last_err = io("device did not answer");
        let mut ready = None;
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(50));
            }
            match probe(&dev) {
                Ok(found) => {
                    ready = Some(found);
                    break;
                }
                Err(err) => last_err = err,
            }
        }
        let ready = ready.ok_or(last_err)?;
        let sync = if ready.page == PAGE_8070 {
            DeviceSyncMode::FullDynamic
        } else {
            DeviceSyncMode::StaticOnly
        };
        let channels = ready
            .zones
            .iter()
            .enumerate()
            .map(|(index, zone)| ChannelInfo {
                index,
                default_sync_mode: sync,
                hardware_label: location_label(zone.location, index),
                default_led_count: 1,
                max_led_count: 1,
                resizable: false,
                requires_user_mapping: false,
            })
            .collect();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: sync,
                id: format!("logitech-lightspeed-{pid:04x}"),
                vendor: "Logitech".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            category: spec.category,
            dev: Mutex::new(dev),
            device_index: DEVICE_INDEX,
            feature: ready.feature,
            page_8070: ready.page == PAGE_8070,
            on_effect: ready.on_effect,
            wires: ready.zones.iter().map(|zone| zone.wire).collect(),
            last: vec![None; ready.zones.len()],
        })
    }

    pub(crate) fn from_probe(
        dev: HidDevice,
        ready: Probe,
        device_index: u8,
        pid: u16,
        model: String,
        category: DeviceCategory,
    ) -> Self {
        let sync = if ready.page == PAGE_8070 {
            DeviceSyncMode::FullDynamic
        } else {
            DeviceSyncMode::StaticOnly
        };
        let channels = ready
            .zones
            .iter()
            .enumerate()
            .map(|(index, zone)| ChannelInfo {
                index,
                default_sync_mode: sync,
                hardware_label: location_label(zone.location, index),
                default_led_count: 1,
                max_led_count: 1,
                resizable: false,
                requires_user_mapping: false,
            })
            .collect();
        Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: sync,
                id: format!("logitech-lightspeed-receiver-{pid:04x}-{device_index:02x}"),
                vendor: "Logitech".into(),
                model,
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            category,
            dev: Mutex::new(dev),
            device_index,
            feature: ready.feature,
            page_8070: ready.page == PAGE_8070,
            on_effect: ready.on_effect,
            wires: ready.zones.iter().map(|zone| zone.wire).collect(),
            last: vec![None; ready.zones.len()],
        }
    }
}

impl RgbDevice for LogitechLightspeed {
    fn category(&self) -> Option<DeviceCategory> {
        Some(self.category)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        (!info.resizable).then_some(1)
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        let Some(&color) = leds.first() else {
            return Ok(());
        };
        if channel_index >= self.wires.len() {
            return Err(DeviceError::InvalidChannel(channel_index));
        }
        if !self.page_8070 && self.last[channel_index] == Some(color) {
            return Ok(());
        }
        let report = color_report_at(
            self.device_index,
            self.feature,
            self.page_8070,
            self.wires[channel_index],
            self.on_effect,
            color,
        );
        let dev = self.dev.get_mut().map_err(io)?;
        write_exact(dev, &report)?;
        self.last[channel_index] = Some(color);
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
        assert_eq!(rows.len(), 9);
        for row in rows {
            assert!(model(row.1 as u16).is_some(), "{:#06x}", row.1);
        }
    }

    #[test]
    fn packets_match_the_lightspeed_layout() {
        assert_eq!(
            connection_report_at(DEVICE_INDEX),
            [0x10, 0xFF, 0x81, 0x02, 0, 0, 0]
        );
        let direct = direct_report_at(DEVICE_INDEX, 0x0B, true);
        assert_eq!(&direct[..6], &[0x11, 0xFF, 0x0B, 0x80, 1, 1]);
        assert!(direct[6..].iter().all(|&b| b == 0));
        let red = Color { r: 255, g: 0, b: 0 };
        let zone = color_report_at(DEVICE_INDEX, 0x0B, true, 2, 3, red);
        assert_eq!(&zone[..9], &[0x11, 0xFF, 0x0B, 0x30, 2, 3, 255, 0, 0]);
        assert_eq!(zone[4 + 12], 0);
        let saved = color_report_at(DEVICE_INDEX, 0x0C, false, 0, 1, red);
        assert_eq!(saved[3], CMD_SET_8071);
        assert_eq!(saved[4 + 12], 0x01);
        let control = control_8071_report_at(DEVICE_INDEX, 0x0C);
        assert_eq!(&control[..7], &[0x11, 0xFF, 0x0C, 0x50, 1, 3, 5]);
    }

    #[test]
    fn zone_replies_keep_openrgb_quirks() {
        assert!(zone_8070(&[0x10, 0x00, 0x02, 0x01]).is_none());
        assert!(zone_8070(&[0x01, 0x02, 0x00, 0x01]).is_none());
        assert_eq!(zone_8070(&[0x01, 0x00, 0x02, 0x03]), Some((1, 0x0002, 3)));
        assert_eq!(zone_count_8071(&[0x00, 0x01, 0x04]), 4);
        assert_eq!(effect_mode(&[0, 0, 0x00, 0x01]), MODE_ON);
        assert_eq!(on_effect(&[0x0000, 0x0003, MODE_ON]), Some(2));
        assert_eq!(location_label(2, 0), "Logo");
        assert_eq!(location_label(40, 1), "Zone 1");
        let mut name = String::new();
        append_name_chunk(&mut name, b"G903\0rest", 16);
        assert_eq!(name, "G903");
        assert!(name_ok(&name));
        assert!(!name_ok("ab"));
    }
}
