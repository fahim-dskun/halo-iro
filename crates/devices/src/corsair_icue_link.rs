//! Corsair iCUE Link System Hub (1B1C:0C3F).
//!
//! Protocol facts follow OpenRGB's CorsairICueLinkController (GPL-2.0-or-later). Commands are
//! 512-byte reports behind report ID 0: `[0x00, 0x00, 0x01, command, data...]`, each answered by
//! one 512-byte reply. The hub lists its attached devices on endpoint 0x36. Colors are one RGB
//! buffer for all devices in chain order, written to endpoint 0x22 in slices of 508 bytes.
//!
//! The hub is in software mode while the driver is open and goes back to hardware mode when it
//! closes. It leaves software lighting without traffic, so frames repeat after 5 s.
use crate::frame_sender::{FrameSender, FrameSink};
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceDescriptor, DeviceError, DeviceSyncMode, RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::time::Duration;

pub const DETECTOR: &str = "DetectCorsairICueLinkControllers";

const WRITE_LEN: usize = 513;
const READ_LEN: usize = 512;
const MAX_DATA: usize = 508;
const KEEPALIVE: Duration = Duration::from_secs(5);
const REPLY_TIMEOUT_MS: i32 = 1000;

const CMD_OPEN: &[u8] = &[0x0d, 0x01];
const CMD_OPEN_COLOR: &[u8] = &[0x0d, 0x00];
const CMD_CLOSE: &[u8] = &[0x05, 0x01, 0x01];
const CMD_READ: &[u8] = &[0x08, 0x01];
const CMD_WRITE_COLOR: &[u8] = &[0x06, 0x00];
const CMD_WRITE_COLOR_NEXT: &[u8] = &[0x07, 0x00];
const CMD_SOFTWARE_MODE: &[u8] = &[0x01, 0x03, 0x00, 0x02];
const CMD_HARDWARE_MODE: &[u8] = &[0x01, 0x03, 0x00, 0x01];
const ENDPOINT_DEVICES: u8 = 0x36;
const ENDPOINT_COLOR: u8 = 0x22;
/// Reply byte 4 when it holds the device list.
const DEVICE_LIST_TYPE: u8 = 0x21;

const TYPE_PUMP_LCD: u8 = 0x06;

/// (type, model, name, LEDs) from OpenRGB's table, without the parts that have no LEDs and the
/// XD5 Elite LCD, which the hub reports a second time.
const KNOWN: &[(u8, u8, &str, usize)] = &[
    (0x05, 0x02, "5000T RGB", 160),
    (0x05, 0x01, "9000D RGB AIRFLOW", 22),
    (TYPE_PUMP_LCD, 0x00, "Cooler Pump LCD", 24),
    (0x11, 0x00, "TITAN 240", 20),
    (0x11, 0x04, "TITAN 240", 20),
    (0x11, 0x01, "TITAN 280", 20),
    (0x11, 0x02, "TITAN 360", 20),
    (0x11, 0x05, "TITAN 360", 20),
    (0x11, 0x03, "TITAN 420", 20),
    (0x07, 0x00, "H100i RGB", 20),
    (0x07, 0x04, "H100i RGB", 20),
    (0x07, 0x01, "H115i RGB", 20),
    (0x07, 0x02, "H150i RGB", 20),
    (0x07, 0x05, "H150i RGB", 20),
    (0x07, 0x03, "H170i RGB", 20),
    (0x02, 0x00, "LX RGB", 18),
    (0x01, 0x00, "QX RGB", 34),
    (0x0f, 0x00, "RX RGB", 8),
    (0x03, 0x00, "RX RGB MAX", 8),
    (0x09, 0x00, "XC7 ELITE", 24),
    (0x0c, 0x00, "XD5 ELITE", 22),
    (0x19, 0x00, "XD6 ELITE", 22),
    (0x0d, 0x00, "XG7 RGB", 16),
];

type Attached = &'static (u8, u8, &'static str, usize);

fn io(e: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("iCUE Link: {e}"))
}

fn command(cmd: &[u8], data: &[u8]) -> [u8; WRITE_LEN] {
    let mut r = [0u8; WRITE_LEN];
    r[2] = 0x01;
    r[3..3 + cmd.len()].copy_from_slice(cmd);
    let at = 3 + cmd.len();
    r[at..at + data.len()].copy_from_slice(data);
    r
}

/// Devices with LEDs from a device-list reply: a count at byte 6, then per position an 8-byte
/// header (type, model and serial length at 2, 3 and 7) followed by the serial.
fn parse_devices(reply: &[u8]) -> Vec<Attached> {
    let count = reply.get(6).copied().unwrap_or(0);
    let mut rest = reply.get(7..).unwrap_or_default();
    let mut found = Vec::new();
    for _ in 0..count {
        let Some(header) = rest.get(..8) else { break };
        if header[7] != 0 {
            match KNOWN.iter().find(|d| (d.0, d.1) == (header[2], header[3])) {
                Some(device) => found.push(device),
                None => eprintln!(
                    "iCUE Link: no LEDs known for type {:#04x} model {:#04x}",
                    header[2], header[3]
                ),
            }
        }
        rest = rest.get(8 + usize::from(header[7])..).unwrap_or_default();
    }
    found
}

/// Color-buffer order: chain order, except that a pump LCD follows its cooler.
fn led_order(found: &[Attached]) -> Vec<Attached> {
    let mut out = Vec::new();
    for &device in found.iter().filter(|d| d.0 != TYPE_PUMP_LCD) {
        out.push(device);
        if matches!(device.0, 0x07 | 0x11) {
            out.extend(found.iter().filter(|d| d.0 == TYPE_PUMP_LCD));
        }
    }
    out
}

/// The commands that show one frame. Channels nobody has written yet stay dark.
fn frame_commands(sizes: &[usize], channels: &[Vec<Color>]) -> Vec<[u8; WRITE_LEN]> {
    let rgb_len = sizes.iter().sum::<usize>() * 3;
    let mut buf = Vec::with_capacity(rgb_len + 6);
    buf.extend_from_slice(&((rgb_len + 2) as u16).to_le_bytes());
    buf.extend_from_slice(&[0, 0, 0x12, 0x00]);
    for (&size, leds) in sizes.iter().zip(channels) {
        let padded = leds.iter().copied().chain(std::iter::repeat(Color::BLACK));
        buf.extend(padded.take(size).flat_map(|c| [c.r, c.g, c.b]));
    }
    let mut out = vec![
        command(CMD_CLOSE, &[ENDPOINT_COLOR]),
        command(CMD_OPEN_COLOR, &[ENDPOINT_COLOR]),
    ];
    for (i, chunk) in buf.chunks(MAX_DATA).enumerate() {
        let cmd = if i == 0 {
            CMD_WRITE_COLOR
        } else {
            CMD_WRITE_COLOR_NEXT
        };
        out.push(command(cmd, chunk));
    }
    out.push(command(CMD_CLOSE, &[ENDPOINT_COLOR]));
    out
}

/// The lock Corsair's own software and fan-control apps hold while they talk to Corsair hubs.
#[cfg(windows)]
fn corsair_lock() -> Result<halo_bus_pawnio::BusGuard, DeviceError> {
    halo_bus_pawnio::BusGuard::acquire_shared(r"Global\CorsairLinkReadWriteGuardMutex", 1000)
        .map_err(|e| DeviceError::BusBusy(e.to_string()))
}
#[cfg(not(windows))]
fn corsair_lock() -> Result<(), DeviceError> {
    Ok(())
}

fn exchange(h: &HidDevice, report: &[u8; WRITE_LEN]) -> Result<[u8; READ_LEN], DeviceError> {
    h.write(report).map_err(io)?;
    let mut reply = [0u8; READ_LEN];
    match h.read_timeout(&mut reply, REPLY_TIMEOUT_MS).map_err(io)? {
        0 => Err(DeviceError::TransientIo("iCUE Link: no reply".into())),
        _ => Ok(reply),
    }
}

fn read_devices(h: &HidDevice) -> Result<Vec<Attached>, DeviceError> {
    let _lock = corsair_lock()?;
    exchange(h, &command(CMD_SOFTWARE_MODE, &[]))?;
    exchange(h, &command(CMD_CLOSE, &[ENDPOINT_DEVICES]))?;
    exchange(h, &command(CMD_OPEN, &[ENDPOINT_DEVICES]))?;
    let mut reply = exchange(h, &command(CMD_READ, &[]))?;
    for _ in 0..5 {
        if reply[4] == DEVICE_LIST_TYPE {
            break;
        }
        h.read_timeout(&mut reply, REPLY_TIMEOUT_MS).map_err(io)?;
    }
    exchange(h, &command(CMD_CLOSE, &[ENDPOINT_DEVICES]))?;
    if reply[4] != DEVICE_LIST_TYPE {
        return Err(io("the hub did not list its devices"));
    }
    Ok(parse_devices(&reply))
}

fn hardware_mode(h: &HidDevice) {
    let _lock = corsair_lock();
    if let Err(e) = exchange(h, &command(CMD_HARDWARE_MODE, &[])) {
        eprintln!("iCUE Link: could not return to hardware mode: {e}");
    }
}

struct Sink {
    handle: HidDevice,
    sizes: Vec<usize>,
}

impl FrameSink for Sink {
    fn send(&mut self, channels: &[Vec<Color>]) -> Result<(), DeviceError> {
        let _lock = corsair_lock()?;
        for report in frame_commands(&self.sizes, channels) {
            exchange(&self.handle, &report)?;
        }
        Ok(())
    }
    fn close(&mut self) {
        hardware_mode(&self.handle);
    }
}

pub struct CorsairIcueLink {
    descriptor: DeviceDescriptor,
    sender: FrameSender,
}

impl CorsairIcueLink {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo) -> Result<Self, DeviceError> {
        let handle = info.open_device(api).map_err(io)?;
        let attached = match read_devices(&handle) {
            Ok(found) => led_order(&found),
            Err(e) => {
                hardware_mode(&handle);
                return Err(e);
            }
        };
        if attached.is_empty() {
            hardware_mode(&handle);
            return Err(io("no attached devices with known LEDs"));
        }
        let sizes: Vec<usize> = attached.iter().map(|d| d.3).collect();
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: "hub-1b1c-0c3f".into(),
                vendor: "Corsair".into(),
                model: "iCUE LINK System Hub".into(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: attached
                    .iter()
                    .enumerate()
                    .map(|(index, d)| ChannelInfo {
                        index,
                        default_sync_mode: DeviceSyncMode::FullDynamic,
                        hardware_label: format!("{} ({})", d.2, index + 1),
                        default_led_count: d.3,
                        max_led_count: d.3,
                        resizable: false,
                        requires_user_mapping: false,
                    })
                    .collect(),
            },
            sender: FrameSender::new(sizes.len(), Some(KEEPALIVE), Sink { handle, sizes }),
        })
    }
}

impl RgbDevice for CorsairIcueLink {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        Some(info.default_led_count)
    }
    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        self.sender.set(channel_index, leds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device_list(entries: &[(u8, u8, &str)]) -> Vec<u8> {
        let mut r = vec![0u8; 7];
        r[4] = DEVICE_LIST_TYPE;
        r[6] = entries.len() as u8;
        for (kind, model, serial) in entries {
            r.extend([0, 0, *kind, *model, 0, 0, 0, serial.len() as u8]);
            r.extend(serial.bytes());
        }
        r.resize(READ_LEN, 0);
        r
    }

    #[test]
    fn device_list_skips_empty_and_unlit_positions() {
        let reply = device_list(&[
            (0x01, 0, "QX-SERIAL"),
            (0, 0, ""),
            (0x13, 0, "RX-WITHOUT-LEDS"),
            (0x0f, 0, "RX"),
        ]);
        let names: Vec<_> = parse_devices(&reply).iter().map(|d| d.2).collect();
        assert_eq!(names, ["QX RGB", "RX RGB"]);
    }

    #[test]
    fn truncated_device_lists_do_not_panic() {
        let reply = device_list(&[(0x01, 0, "ABCDEFGH"), (0x01, 0, "ABCDEFGH")]);
        for n in 0..40 {
            parse_devices(&reply[..n]);
        }
        let mut wild = vec![0xffu8; READ_LEN];
        wild[4] = DEVICE_LIST_TYPE;
        parse_devices(&wild);
    }

    #[test]
    fn pump_lcd_follows_its_cooler() {
        let reply = device_list(&[(0x06, 0, "L"), (0x01, 0, "Q"), (0x11, 2, "T")]);
        let order: Vec<_> = led_order(&parse_devices(&reply))
            .iter()
            .map(|d| d.2)
            .collect();
        assert_eq!(order, ["QX RGB", "TITAN 360", "Cooler Pump LCD"]);
    }

    #[test]
    fn frames_use_link_packets_and_split_at_508_bytes() {
        let red = Color { r: 255, g: 0, b: 0 };
        // 204 LEDs: 612 color bytes + 6 header bytes = 508 + 110.
        let f = frame_commands(&[34, 160, 10], &[vec![], vec![red; 160], vec![]]);
        assert_eq!(f.len(), 5);
        assert_eq!(&f[0][..7], &[0, 0, 1, 0x05, 1, 1, 0x22]);
        assert_eq!(&f[1][..6], &[0, 0, 1, 0x0d, 0, 0x22]);
        let len = (204u16 * 3 + 2).to_le_bytes();
        assert_eq!(
            &f[2][..11],
            &[0, 0, 1, 0x06, 0, len[0], len[1], 0, 0, 0x12, 0]
        );
        // The unwritten first channel stays dark; the second starts red.
        assert!(f[2][11..11 + 34 * 3].iter().all(|b| *b == 0));
        assert_eq!(&f[2][11 + 34 * 3..][..3], &[255, 0, 0]);
        assert_eq!(&f[3][..5], &[0, 0, 1, 0x07, 0]);
        assert!(f[3][5 + 110..].iter().all(|b| *b == 0));
        assert_eq!(f[4], f[0]);
    }
}
