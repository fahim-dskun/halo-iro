//! Cooler Master ARGB Gen 2 A1, A1 V2, and A1 Mini.
//!
//! Protocol facts follow OpenRGB's CMARGBGen2A1controller (GPL-2.0-or-later, detector
//! `DetectCoolerMasterARGBGen2A1`). Command reports are 65 bytes: report id `0`, page
//! `80`, the command, then read `01` or write `02`. A reply uses operation `03`.
//! Opening the hub asks each port for its generation. Gen 2 ports become one channel
//! per discovered device. Anything else stays a Gen 1 port, 6 to 60 LEDs, defaulting
//! to the geometry byte when the hub returns one. Direct color is command `09` in
//! three reports covering 60 LEDs (`3C`), whether or not the channel is shorter. The
//! first report is `00 09`, the second `01 09`, and the last `82 09`, with 2 ms
//! between them. Realtime mode is entered with command `01` write `01`, two black
//! frames to every port, the same command again, five black frames, then a wait that
//! finishes 104 ms after the second command. The hub drops live color without
//! traffic, so the current frames repeat every 40 ms. Closing stops that thread
//! first, waits 10 ms, and sends command `01` write `00`, once more if the reply is
//! missed. Nothing is saved.
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DETECTOR: &str = "DetectCoolerMasterARGBGen2A1";

const PACKET: usize = 65;
const LOGICAL: usize = 64;
const PORTS: usize = 3;
const MAX_LEDS: usize = 60;
const MIN_GEN1: usize = 6;
const PAGE: u8 = 0x80;
const WRITE: u8 = 0x02;
const RESPONSE: u8 = 0x03;
const CMD_MODE: u8 = 0x01;
const CMD_GEOMETRY: u8 = 0x06;
const CMD_TOPOLOGY: u8 = 0x07;
const CMD_RGB: u8 = 0x09;
const CMD_GENERATION: u8 = 0x0B;
const GEN2: u8 = 0x00;
const GEN1: u8 = 0x01;
const ALL: u8 = 0xFF;
const TIMEOUT: Duration = Duration::from_millis(150);
const GAP: Duration = Duration::from_millis(2);
const PERIOD: Duration = Duration::from_millis(40);
const QUIET: Duration = Duration::from_millis(10);
const SECOND_ON: Duration = Duration::from_millis(104);
const PIDS: &[u16] = &[0x0173, 0x01C9, 0x01CB];

struct Target {
    label: String,
    outer: u8,
    sub: u8,
    leds: usize,
    resizable: bool,
    colors: Vec<Color>,
    sent: bool,
}

struct Shared {
    dev: HidDevice,
    frames: Vec<Frame>,
    live: bool,
}

#[derive(Clone)]
struct Frame {
    outer: u8,
    sub: u8,
    data: [u8; MAX_LEDS * 3],
}

pub struct CoolerMasterArgbGen2 {
    descriptor: DeviceDescriptor,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    targets: Vec<Target>,
}

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::TransientIo(format!("Cooler Master ARGB Gen 2: {err}"))
}

pub(crate) fn gen1_leds(factor: u8) -> usize {
    usize::from(factor).clamp(MIN_GEN1, MAX_LEDS)
}

pub(crate) fn subport_number(mut mask: u8) -> u8 {
    let mut number = 0;
    while mask != 0 {
        number += 1;
        mask >>= 1;
    }
    number
}

pub(crate) fn realtime_reports(outer: u8, sub: u8, colors: &[Color]) -> [[u8; PACKET]; 3] {
    let mut data = [0u8; MAX_LEDS * 3];
    for (index, color) in colors.iter().take(MAX_LEDS).enumerate() {
        let at = index * 3;
        data[at] = color.r;
        data[at + 1] = color.g;
        data[at + 2] = color.b;
    }
    let mut reports = [[0u8; PACKET]; 3];
    reports[0][1] = 0x00;
    reports[0][2] = CMD_RGB;
    reports[0][3] = outer;
    reports[0][4] = sub;
    reports[0][5] = MAX_LEDS as u8;
    reports[0][6..65].copy_from_slice(&data[..59]);
    reports[1][1] = 0x01;
    reports[1][2] = CMD_RGB;
    reports[1][3..65].copy_from_slice(&data[59..121]);
    reports[2][1] = 0x82;
    reports[2][2] = CMD_RGB;
    reports[2][3..62].copy_from_slice(&data[121..180]);
    reports
}

fn drain(dev: &HidDevice) {
    let mut raw = [0u8; PACKET];
    while dev.read_timeout(&mut raw, 1).unwrap_or(0) > 0 {}
}

fn transact(
    dev: &HidDevice,
    command_id: u8,
    operation: u8,
    payload: &[u8],
    expect: &[u8],
) -> Result<Vec<u8>, DeviceError> {
    let mut report = [0u8; PACKET];
    report[1] = PAGE;
    report[2] = command_id;
    report[3] = operation;
    report[4..4 + payload.len()].copy_from_slice(payload);
    drain(dev);
    dev.write(&report).map_err(io)?;
    let deadline = Instant::now() + TIMEOUT;
    while Instant::now() < deadline {
        let mut raw = [0u8; PACKET];
        let remaining = deadline.saturating_duration_since(Instant::now());
        let wait = remaining.as_millis().clamp(1, 150) as i32;
        let read = dev.read_timeout(&mut raw, wait).unwrap_or(0);
        if read == 0 {
            break;
        }
        let offset = if raw[0] == 0 && read > 1 && raw[1] == PAGE {
            1
        } else if raw[0] != PAGE {
            continue;
        } else {
            0
        };
        if read - offset < 3 {
            continue;
        }
        let mut candidate = [0u8; LOGICAL];
        let available = (read - offset).min(LOGICAL);
        candidate[..available].copy_from_slice(&raw[offset..offset + available]);
        if candidate[0] != PAGE || candidate[1] != command_id {
            continue;
        }
        if candidate[3..3 + expect.len()] != *expect {
            continue;
        }
        if candidate[2] != RESPONSE {
            return Err(io("the hub rejected the command"));
        }
        return Ok(candidate.to_vec());
    }
    Err(io("the hub did not answer"))
}

fn write_reports(dev: &HidDevice, reports: [[u8; PACKET]; 3]) -> Result<(), DeviceError> {
    for report in reports {
        dev.write(&report).map_err(io)?;
        thread::sleep(GAP);
    }
    Ok(())
}

fn black_frame(dev: &HidDevice) -> Result<(), DeviceError> {
    write_reports(dev, realtime_reports(ALL, ALL, &[]))
}

fn enter_realtime(dev: &HidDevice) -> Result<(), DeviceError> {
    transact(dev, CMD_MODE, WRITE, &[0x01], &[0x01])?;
    for _ in 0..2 {
        black_frame(dev)?;
    }
    let second = Instant::now();
    transact(dev, CMD_MODE, WRITE, &[0x01], &[0x01])?;
    for _ in 0..5 {
        black_frame(dev)?;
    }
    let left = SECOND_ON.saturating_sub(second.elapsed());
    thread::sleep(left);
    Ok(())
}

fn leave_realtime(dev: &HidDevice) {
    for _ in 0..2 {
        thread::sleep(QUIET);
        if transact(dev, CMD_MODE, WRITE, &[0x00], &[0x00]).is_ok() {
            return;
        }
    }
}

fn frames_from(targets: &[Target]) -> Vec<Frame> {
    targets
        .iter()
        .map(|target| {
            let mut data = [0u8; MAX_LEDS * 3];
            for (index, color) in target.colors.iter().take(MAX_LEDS).enumerate() {
                let at = index * 3;
                data[at] = color.r;
                data[at + 1] = color.g;
                data[at + 2] = color.b;
            }
            Frame {
                outer: target.outer,
                sub: target.sub,
                data,
            }
        })
        .collect()
}

fn worker(shared: &Mutex<Shared>, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        let start = Instant::now();
        let frames = {
            let Ok(guard) = shared.lock() else {
                return;
            };
            if guard.live {
                guard.frames.clone()
            } else {
                Vec::new()
            }
        };
        if !frames.is_empty() {
            let Ok(guard) = shared.lock() else {
                return;
            };
            for frame in &frames {
                if stop.load(Ordering::Relaxed) || !guard.live {
                    break;
                }
                let mut colors = Vec::with_capacity(MAX_LEDS);
                for chunk in frame.data.chunks(3) {
                    colors.push(Color {
                        r: chunk[0],
                        g: chunk[1],
                        b: chunk[2],
                    });
                }
                if write_reports(
                    &guard.dev,
                    realtime_reports(frame.outer, frame.sub, &colors),
                )
                .is_err()
                {
                    eprintln!("Cooler Master ARGB Gen 2: realtime write failed");
                    break;
                }
            }
        }
        while !stop.load(Ordering::Relaxed) && start.elapsed() < PERIOD {
            thread::sleep(Duration::from_millis(5));
        }
    }
}

fn read_generation(dev: &HidDevice, outer: u8) -> Option<u8> {
    let reply = transact(dev, CMD_GENERATION, 0x01, &[outer], &[outer]).ok()?;
    let generation = *reply.get(4)?;
    (generation == GEN1 || generation == GEN2).then_some(generation)
}

fn read_gen1(dev: &HidDevice, outer: u8) -> usize {
    transact(dev, CMD_GEOMETRY, 0x01, &[outer], &[outer])
        .ok()
        .and_then(|reply| reply.get(5).copied())
        .map(gen1_leds)
        .unwrap_or(MIN_GEN1)
}

fn read_gen2(dev: &HidDevice, outer: u8) -> Vec<(u8, u8)> {
    let mut previous = Vec::new();
    let mut have_previous = false;
    let mut latest = Vec::new();
    for attempt in 0..4 {
        if let Ok(reply) = transact(dev, CMD_TOPOLOGY, 0x01, &[outer], &[outer]) {
            let count = usize::from(reply.get(4).copied().unwrap_or(0)).min(5);
            let mut devices = Vec::new();
            for index in 0..count {
                let offset = 5 + index * 2;
                let Some(mask) = reply.get(offset).copied() else {
                    break;
                };
                let Some(leds) = reply.get(offset + 1).copied() else {
                    break;
                };
                if mask != 0 && leds != 0 {
                    devices.push((mask, leds));
                }
            }
            if have_previous && devices == previous {
                return devices;
            }
            previous = devices.clone();
            latest = devices;
            have_previous = true;
        }
        if attempt + 1 < 4 {
            thread::sleep(Duration::from_millis(50));
        }
    }
    latest
}

fn discover(dev: &HidDevice) -> Vec<Target> {
    let mut targets = Vec::new();
    for port in 0..PORTS {
        let outer = 1u8 << port;
        match read_generation(dev, outer) {
            Some(GEN2) => {
                for (mask, leds) in read_gen2(dev, outer) {
                    let leds = usize::from(leds).min(MAX_LEDS);
                    targets.push(Target {
                        label: format!("Port {}, Gen2 Subport {}", port + 1, subport_number(mask)),
                        outer,
                        sub: mask,
                        leds,
                        resizable: false,
                        colors: vec![Color::BLACK; leds],
                        sent: false,
                    });
                }
            }
            generation => {
                let leds = if generation == Some(GEN1) {
                    read_gen1(dev, outer)
                } else {
                    MIN_GEN1
                };
                targets.push(Target {
                    label: format!("Port {} (Gen1)", port + 1),
                    outer,
                    sub: 0,
                    leds,
                    resizable: true,
                    colors: vec![Color::BLACK; leds],
                    sent: false,
                });
            }
        }
    }
    targets
}

impl CoolerMasterArgbGen2 {
    pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, name: &str) -> Result<Self, DeviceError> {
        let pid = info.product_id();
        if !PIDS.contains(&pid) {
            return Err(io(format!("no Gen 2 spec for {pid:#06x}")));
        }
        let dev = info.open_device(api).map_err(io)?;
        let targets = discover(&dev);
        let channels = targets
            .iter()
            .enumerate()
            .map(|(index, target)| ChannelInfo {
                index,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                hardware_label: target.label.clone(),
                default_led_count: target.leds,
                max_led_count: if target.resizable {
                    MAX_LEDS
                } else {
                    target.leds
                },
                resizable: target.resizable,
                requires_user_mapping: false,
            })
            .collect();
        let shared = Arc::new(Mutex::new(Shared {
            dev,
            frames: Vec::new(),
            live: false,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (shared, stop) = (Arc::clone(&shared), Arc::clone(&stop));
            thread::spawn(move || worker(&shared, &stop))
        };
        Ok(Self {
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: DeviceSyncMode::FullDynamic,
                id: format!("cm-argb-gen2-{pid:04x}"),
                vendor: "Cooler Master".into(),
                model: name.to_string(),
                bus: DeviceBus::UsbHid,
                requires_pawnio: false,
                fully_supported: false,
                channels,
            },
            shared,
            stop,
            worker: Some(worker),
            targets,
        })
    }
}

impl RgbDevice for CoolerMasterArgbGen2 {
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::LedStrip)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        Some(info.default_led_count)
    }

    fn write_channel(&mut self, channel_index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        let Some(target) = self.targets.get_mut(channel_index) else {
            return Err(DeviceError::InvalidChannel(channel_index));
        };
        let count = if target.resizable {
            leds.len().clamp(MIN_GEN1, MAX_LEDS)
        } else {
            target.leds
        };
        let mut next = vec![Color::BLACK; count];
        for (cell, color) in next.iter_mut().zip(leds) {
            *cell = *color;
        }
        if target.sent && target.colors == next {
            return Ok(());
        }
        target.sent = true;
        target.colors = next;
        let frames = frames_from(&self.targets);
        let mut shared = self.shared.lock().map_err(io)?;
        if !shared.live {
            enter_realtime(&shared.dev)?;
            shared.live = true;
        }
        shared.frames = frames;
        Ok(())
    }
}

impl Drop for CoolerMasterArgbGen2 {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        if let Ok(mut shared) = self.shared.lock() {
            shared.live = false;
            leave_realtime(&shared.dev);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_catalog_row_maps_to_a_hub() {
        let rows: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(rows.len(), 3);
        for row in rows {
            assert!(PIDS.contains(&(row.1 as u16)), "{:#06x}", row.1);
        }
    }

    #[test]
    fn realtime_frame_is_three_reports() {
        assert_eq!(gen1_leds(0), 6);
        assert_eq!(gen1_leds(20), 20);
        assert_eq!(gen1_leds(80), 60);
        assert_eq!(subport_number(0x04), 3);
        let reports = realtime_reports(0x01, 0x02, &[Color { r: 9, g: 8, b: 7 }]);
        assert_eq!(&reports[0][1..9], &[0x00, 0x09, 0x01, 0x02, 0x3C, 9, 8, 7]);
        assert_eq!(&reports[1][1..3], &[0x01, 0x09]);
        assert_eq!(&reports[2][1..3], &[0x82, 0x09]);
        assert_eq!(59 + 62 + 59, MAX_LEDS * 3);
    }
}
