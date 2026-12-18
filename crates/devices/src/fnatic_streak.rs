//! Fnatic Streak, miniStreak, and Streak65.
//!
//! Reports follow OpenRGB `FnaticStreakController` (GPL-2.0-or-later). The full
//! and mini boards send per-key RGB behind a `0x0F 0x03` prefix. The Streak65
//! sends one 64-byte report that carries the first LED. A keepalive report every
//! half second holds direct mode. Nothing is written with the save command.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    Point2D, RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const DETECTOR: &str = "DetectFnaticStreakKeyboard";

#[derive(Clone, Copy)]
enum Kind {
    Full,
    Mini,
    Streak65,
}

fn kind_of(pid: u16) -> Option<Kind> {
    match pid {
        0x0101 => Some(Kind::Full),
        0x0102 => Some(Kind::Mini),
        0x0105 => Some(Kind::Streak65),
        _ => None,
    }
}

fn led_count(kind: Kind) -> usize {
    match kind {
        Kind::Mini => 106,
        Kind::Full | Kind::Streak65 => 124,
    }
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("Fnatic Streak: {err}"))
}

fn color_at(colors: &[Color], index: usize) -> Color {
    colors.get(index).copied().unwrap_or(Color::BLACK)
}

fn request(prefix: &[u8], data: &[u8]) -> Vec<[u8; 65]> {
    let total = prefix.len() + data.len();
    let cmd = prefix.first().copied().unwrap_or(0);
    let mut packets = Vec::new();
    let mut offset = 0;
    while offset < total {
        let mut packet = [0u8; 65];
        packet[1] = cmd;
        packet[2] = total as u8;
        packet[3] = (total >> 8) as u8;
        packet[4] = (total >> 16) as u8;
        packet[5] = offset as u8;
        packet[6] = (offset >> 8) as u8;
        packet[7] = (offset >> 16) as u8;
        let mut cursor = offset;
        while cursor < offset + 57 && cursor < total {
            let byte = if cursor < prefix.len() {
                prefix[cursor]
            } else {
                data[cursor - prefix.len()]
            };
            packet[cursor - offset + 8] = byte;
            cursor += 1;
        }
        packets.push(packet);
        offset += 57;
    }
    packets
}

fn color_bytes(count: usize, colors: &[Color]) -> Vec<u8> {
    let mut data = vec![0u8; count * 3];
    for index in 0..count {
        let color = color_at(colors, index);
        data[index * 3] = color.r;
        data[index * 3 + 1] = color.g;
        data[index * 3 + 2] = color.b;
    }
    data
}

fn direct_packets(kind: Kind, colors: &[Color]) -> Vec<Vec<u8>> {
    match kind {
        Kind::Streak65 => {
            let color = color_at(colors, 0);
            let mut packet = vec![0u8; 64];
            packet[0] = 0x0F;
            packet[1] = 0x15;
            packet[7] = 0x0F;
            packet[8] = 0x03;
            packet[9..25].fill(0xFF);
            packet[25] = color.r;
            packet[26] = color.g;
            packet[27] = color.b;
            vec![packet]
        }
        Kind::Full | Kind::Mini => request(&[0x0F, 0x03], &color_bytes(led_count(kind), colors))
            .into_iter()
            .map(|packet| packet.to_vec())
            .collect(),
    }
}

fn keepalive_packet() -> [u8; 65] {
    request(&[0x07], &[])[0]
}

fn write_all(dev: &HidDevice, packets: &[Vec<u8>]) -> Result<(), DeviceError> {
    for packet in packets {
        dev.write(packet).map_err(io)?;
    }
    Ok(())
}

pub struct FnaticStreak {
    descriptor: DeviceDescriptor,
    kind: Kind,
    positions: Vec<Point2D>,
    stop: Arc<AtomicBool>,
    device: Arc<Mutex<HidDevice>>,
    last: Arc<Mutex<Instant>>,
    keepalive: Option<JoinHandle<()>>,
}

impl FnaticStreak {
    pub fn open(api: &HidApi, info: &DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let kind = kind_of(info.product_id()).ok_or_else(|| io("unknown Fnatic Streak"))?;
        let dev = info.open_device(api).map_err(io)?;
        let leds = led_count(kind);
        let device = Arc::new(Mutex::new(dev));
        let stop = Arc::new(AtomicBool::new(false));
        let last = Arc::new(Mutex::new(Instant::now()));
        let thread_stop = Arc::clone(&stop);
        let thread_device = Arc::clone(&device);
        let thread_last = Arc::clone(&last);
        let keepalive = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                let due = thread_last
                    .lock()
                    .map(|stamp| stamp.elapsed() > Duration::from_millis(500))
                    .unwrap_or(false);
                if due {
                    if let Ok(dev) = thread_device.lock() {
                        let _ = dev.write(&keepalive_packet());
                    }
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("fnatic-{:04x}", info.product_id()),
                vendor: "Fnatic".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    hardware_label: name.into(),
                    default_led_count: leds,
                    max_led_count: leds,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            kind,
            positions: Vec::new(),
            stop,
            device,
            last,
            keepalive: Some(keepalive),
        })
    }
}

impl Drop for FnaticStreak {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.keepalive.take() {
            let _ = thread.join();
        }
    }
}

impl RgbDevice for FnaticStreak {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Keyboard)
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        if index != 0 {
            return Err(DeviceError::InvalidChannel(index));
        }
        let dev = self.device.lock().map_err(io)?;
        write_all(&dev, &direct_packets(self.kind, colors))?;
        if let Ok(mut stamp) = self.last.lock() {
            *stamp = Instant::now();
        }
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
        let full = direct_packets(Kind::Full, &[red(); 124]);
        assert_eq!(full[0][1], 0x0F);
        assert_eq!(full[0][2], ((2 + 124 * 3) & 0xFF) as u8);
        assert_eq!(full[0][3], 1);
        assert_eq!(&full[0][8..13], &[0x0F, 0x03, 255, 0, 0]);
        assert_eq!(full.len(), 7);
        let mini = direct_packets(Kind::Mini, &[red(); 106]);
        assert_eq!(mini.len(), 6);
        let small = direct_packets(Kind::Streak65, &[red(), Color::new(0, 255, 0)]);
        assert_eq!(small.len(), 1);
        assert_eq!(small[0].len(), 64);
        assert_eq!(&small[0][..2], &[0x0F, 0x15]);
        assert_eq!(&small[0][7..9], &[0x0F, 0x03]);
        assert!(small[0][9..25].iter().all(|byte| *byte == 0xFF));
        assert_eq!(&small[0][25..28], &[255, 0, 0]);
        let keep = keepalive_packet();
        assert_eq!(&keep[1..9], &[0x07, 1, 0, 0, 0, 0, 0, 0x07]);
        assert_ne!(keep[1], 0x05);
    }

    #[test]
    fn every_catalog_row_maps() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 3);
        for row in found {
            assert!(kind_of(row.1 as u16).is_some(), "{:#06x}", row.1);
        }
        assert_eq!(led_count(Kind::Mini), 106);
        assert_eq!(led_count(Kind::Full), 124);
    }
}
