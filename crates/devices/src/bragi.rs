//! Corsair HS80 RGB Wireless, over the USB cable or the wireless receiver.
//!
//! Control uses 64-byte Bragi reports on interface 3, usage page 0xff42.
//! The cable (`1b1c:0a69`) is addressed as target 0x08. The receiver
//! (`1b1c:0a6b`) reaches the paired headset as target 0x09. Lighting needs
//! software render mode, then a planar RGB write for the two ear-cup zones.
//! Closing the device returns render mode to the headset firmware.
//! Firmware 5.8.48 acknowledges colors while the microphone is muted and
//! shows them after the arm comes down, so the last frame is resent.
//! Opening the lighting handle a second time returns status 3. That means
//! the handle is already open, so the driver keeps it and only resends color.

use halo_core_types::*;
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const REPORT: usize = 64;
const CABLE_PID: u16 = 0x0a69;
const RECEIVER_PID: u16 = 0x0a6b;
const HEADSET_PIDS: [u16; 2] = [0x0a69, 0x0a71];
const RESEND: Duration = Duration::from_secs(2);

pub fn candidate(interface: i32, page: u16) -> bool {
    interface == 3 && page == 0xff42
}

fn control(info: &DeviceInfo) -> bool {
    info.vendor_id() == 0x1b1c
        && matches!(info.product_id(), CABLE_PID | RECEIVER_PID)
        && candidate(info.interface_number(), info.usage_page())
        && info.usage() == 1
}

fn known_headset(pid: u16) -> bool {
    HEADSET_PIDS.contains(&pid)
}

fn report(target: u8, command: &[u8]) -> [u8; REPORT] {
    let mut packet = [0u8; REPORT];
    packet[0] = 0x02;
    packet[1] = target;
    let n = command.len().min(REPORT - 2);
    packet[2..2 + n].copy_from_slice(&command[..n]);
    packet
}

fn reply_for(reply: &[u8], n: usize, target: u8, command: u8) -> bool {
    n >= 4 && reply[0] == 0x01 && reply[1] == target.saturating_sub(8) && reply[2] == command
}

#[cfg(test)]
fn reply_matches(reply: &[u8], n: usize, target: u8, command: u8) -> bool {
    reply_for(reply, n, target, command) && reply[3] == 0
}

fn handle_ready(status: u8) -> bool {
    // 0 opens the handle. 3 means this handle is already open.
    status == 0 || status == 0x03
}

fn drain(dev: &HidDevice) {
    let mut reply = [0u8; REPORT];
    while matches!(dev.read_timeout(&mut reply, 0), Ok(n) if n > 0) {}
}

fn exchange(dev: &HidDevice, target: u8, command: &[u8], wait: Duration) -> Option<[u8; REPORT]> {
    if command.is_empty() {
        return None;
    }
    drain(dev);
    if dev.write(&report(target, command)).ok()? != REPORT {
        return None;
    }
    let deadline = Instant::now() + wait;
    let mut reply = [0u8; REPORT];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        let n = dev
            .read_timeout(&mut reply, left.as_millis().min(i32::MAX as u128) as i32)
            .ok()?;
        if n == 0 {
            return None;
        }
        if reply[0] == 0x03 || !reply_for(&reply, n, target, command[0]) {
            continue;
        }
        return Some(reply);
    }
}

fn product_id(dev: &HidDevice, target: u8, wait: Duration) -> Option<u16> {
    let reply = exchange(dev, target, &[0x02, 0x12], wait)?;
    (reply[3] == 0).then_some(u16::from_le_bytes([reply[4], reply[5]]))
}

fn color_command(color: Color) -> [u8; 15] {
    // Logo and status share the ear-cup color. The microphone LED stays off.
    [
        0x06, 0x00, 0x09, 0x00, 0x00, 0x00, color.r, color.r, 0, color.g, color.g, 0, color.b,
        color.b, 0,
    ]
}

struct Shared {
    device: HidDevice,
    target: u8,
    color: Color,
    active: bool,
}

fn enter_software(shared: &mut Shared) -> Result<(), DeviceError> {
    let timeout = || DeviceError::TransientIo("HS80 did not respond".into());
    let mode = exchange(
        &shared.device,
        shared.target,
        &[0x01, 0x03, 0x00, 0x02],
        Duration::from_millis(400),
    )
    .ok_or_else(timeout)?;
    if mode[3] != 0 {
        return Err(timeout());
    }
    let opened = exchange(
        &shared.device,
        shared.target,
        &[0x0d, 0x00, 0x01],
        Duration::from_millis(400),
    )
    .ok_or_else(timeout)?;
    if !handle_ready(opened[3]) {
        let _ = exchange(
            &shared.device,
            shared.target,
            &[0x01, 0x03, 0x00, 0x01],
            Duration::from_millis(400),
        );
        return Err(timeout());
    }
    shared.active = true;
    Ok(())
}

fn send_color(shared: &mut Shared) -> Result<(), DeviceError> {
    let reply = exchange(
        &shared.device,
        shared.target,
        &color_command(shared.color),
        Duration::from_millis(400),
    )
    .ok_or_else(|| DeviceError::TransientIo("HS80 did not respond".into()))?;
    if reply[3] == 0 {
        Ok(())
    } else {
        Err(DeviceError::TransientIo("HS80 did not respond".into()))
    }
}

fn keepalive(shared: &Mutex<Shared>, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(RESEND);
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(mut state) = shared.lock() else {
            return;
        };
        if state.active && send_color(&mut state).is_err() {
            state.active = false;
            if enter_software(&mut state).is_ok() {
                let _ = send_color(&mut state);
            }
        }
    }
}

pub struct Headset {
    desc: DeviceDescriptor,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    keepalive: Option<JoinHandle<()>>,
    pair: (u16, u16),
}

impl Headset {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Option<Self> {
        if !control(info) {
            return None;
        }
        let device = info.open_device(api).ok()?;
        let (target, wait, model) = if info.product_id() == CABLE_PID {
            (0x08, Duration::from_millis(400), "HS80 RGB Wireless")
        } else {
            (0x09, Duration::from_millis(800), "HS80 RGB Wireless")
        };
        let pid = product_id(&device, target, wait)?;
        if !known_headset(pid) {
            return None;
        }
        let default_sync_mode = DeviceSyncMode::StaticOnly;
        let shared = Arc::new(Mutex::new(Shared {
            device,
            target,
            color: Color::BLACK,
            active: false,
        }));
        Some(Self {
            desc: DeviceDescriptor {
                id: "corsair-hs80-wireless".into(),
                vendor: "Corsair".into(),
                model: model.into(),
                default_sync_mode,
                is_webhid_peripheral: false,
                requires_pawnio: false,
                bus: DeviceBus::UsbHid,
                fully_supported: false,
                channels: vec![ChannelInfo {
                    index: 0,
                    default_sync_mode,
                    hardware_label: "Ear cups".into(),
                    default_led_count: 1,
                    max_led_count: 1,
                    resizable: false,
                    requires_user_mapping: false,
                }],
            },
            shared,
            stop: Arc::new(AtomicBool::new(false)),
            keepalive: None,
            pair: (info.vendor_id(), info.product_id()),
        })
    }
}

pub fn discover(
    api: &HidApi,
    yielded: &impl Fn(u16, u16) -> bool,
    claimed: &mut Vec<String>,
    devices: &mut Vec<Box<dyn RgbDevice>>,
) {
    let taken = |pid: u16| {
        yielded(0x1b1c, pid)
            || claimed
                .iter()
                .any(|pair| pair == &format!("1b1c:{pid:04x}"))
    };
    if taken(CABLE_PID) || taken(RECEIVER_PID) {
        return;
    }
    let mut order = [CABLE_PID, RECEIVER_PID];
    if !api
        .device_list()
        .any(|info| control(info) && info.product_id() == CABLE_PID)
    {
        order = [RECEIVER_PID, CABLE_PID];
    }
    for pid in order {
        let Some(info) = api
            .device_list()
            .find(|info| control(info) && info.product_id() == pid)
        else {
            continue;
        };
        if let Some(headset) = Headset::open(api, info) {
            claimed.push(format!("1b1c:{CABLE_PID:04x}"));
            claimed.push(format!("1b1c:{RECEIVER_PID:04x}"));
            devices.push(Box::new(headset));
            return;
        }
    }
}

impl RgbDevice for Headset {
    fn usb_pair(&self) -> Option<(u16, u16)> {
        Some(self.pair)
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.desc
    }
    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Headset)
    }
    fn write_channel(&mut self, ch: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if ch != 0 || leds.is_empty() {
            return Err(DeviceError::InvalidChannel(ch));
        }
        let mut state = self
            .shared
            .lock()
            .map_err(|e| DeviceError::Io(e.to_string()))?;
        state.color = leds[0];
        if !state.active {
            enter_software(&mut state)?;
            if self.keepalive.is_none() {
                let shared = Arc::clone(&self.shared);
                let stop = Arc::clone(&self.stop);
                self.keepalive = Some(thread::spawn(move || keepalive(&shared, &stop)));
            }
        }
        if send_color(&mut state).is_err() {
            state.active = false;
            enter_software(&mut state)?;
            send_color(&mut state)?;
        }
        Ok(())
    }
}

impl Drop for Headset {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.keepalive.take() {
            let _ = thread.join();
        }
        if let Ok(mut state) = self.shared.lock() {
            if state.active {
                let _ = exchange(
                    &state.device,
                    state.target,
                    &[0x01, 0x03, 0x00, 0x01],
                    Duration::from_millis(400),
                );
                state.active = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cable_and_receiver_use_the_control_collection() {
        assert!(candidate(3, 0xff42));
        assert!(!candidate(3, 0xff58) && !candidate(4, 0xff42) && !candidate(3, 1));
    }

    #[test]
    fn reports_start_with_the_output_id_and_replies_use_the_channel() {
        let packet = report(0x08, &[0x02, 0x12]);
        assert_eq!(&packet[..4], &[0x02, 0x08, 0x02, 0x12]);
        assert_eq!(packet.len(), 64);
        let cable = [0x01, 0x00, 0x02, 0x00, 0x69, 0x0a];
        assert!(reply_matches(&cable, cable.len(), 0x08, 0x02));
        assert!(!reply_matches(&cable, cable.len(), 0x09, 0x02));
        let wireless = [0x01, 0x01, 0x02, 0x00, 0x69, 0x0a];
        assert!(reply_matches(&wireless, wireless.len(), 0x09, 0x02));
        let already_open = [0x01, 0x00, 0x0d, 0x03];
        assert!(reply_for(&already_open, already_open.len(), 0x08, 0x0d));
        assert!(!reply_matches(
            &already_open,
            already_open.len(),
            0x08,
            0x0d
        ));
        assert!(handle_ready(0) && handle_ready(0x03) && !handle_ready(0x06));
        assert!(known_headset(0x0a69) && known_headset(0x0a71));
        assert!(!known_headset(0x0a6b));
    }

    #[test]
    fn ear_cups_share_one_planar_color() {
        assert_eq!(
            color_command(Color::new(2, 3, 4)),
            [0x06, 0x00, 0x09, 0x00, 0x00, 0x00, 2, 2, 0, 3, 3, 0, 4, 4, 0]
        );
    }
}
