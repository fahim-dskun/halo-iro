//! HS80 wireless receiver. Query the paired product before entering software mode.
use halo_core_types::*;
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;

pub fn candidate(interface: i32, page: u16) -> bool {
    matches!(interface, 3 | 4) && page >= 0xff00
}
pub struct Headset {
    device: Mutex<HidDevice>,
    desc: DeviceDescriptor,
    active: bool,
}
fn exchange(dev: &HidDevice, command: &[u8]) -> Option<[u8; 64]> {
    let mut packet = [0; 65];
    packet[1] = 2;
    packet[2] = 9;
    packet[3..3 + command.len()].copy_from_slice(command);
    if dev.write(&packet).ok()? != 65 {
        return None;
    }
    let mut reply = [0; 64];
    let n = dev.read_timeout(&mut reply, 150).ok()?;
    (n >= 6 && reply[1] == 9 && reply[2] == command[0] && reply[3] == 0).then_some(reply)
}
fn color(c: Color) -> [u8; 15] {
    // Two ear cups, then the mic indicator, in planar RGB order.
    [6, 0, 9, 0, 0, 0, c.r, c.r, 0, c.g, c.g, 0, c.b, c.b, 0]
}
impl Headset {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Option<Self> {
        if (info.vendor_id(), info.product_id()) != (0x1b1c, 0x0a6b)
            || !candidate(info.interface_number(), info.usage_page())
        {
            return None;
        }
        let dev = info.open_device(api).ok()?;
        let reply = exchange(&dev, &[2, 0x12])?;
        if u16::from_le_bytes([reply[4], reply[5]]) != 2673 {
            return None;
        }
        let default_sync_mode = DeviceSyncMode::StaticOnly;
        Some(Self {
            device: Mutex::new(dev),
            active: false,
            desc: DeviceDescriptor {
                id: "corsair-hs80-wireless".into(),
                vendor: "Corsair".into(),
                model: "HS80 RGB Wireless".into(),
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
        })
    }
}
impl RgbDevice for Headset {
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
        let dev = self
            .device
            .get_mut()
            .map_err(|e| DeviceError::Io(e.to_string()))?;
        let timeout = || DeviceError::TransientIo("Headset did not respond".into());
        if !self.active {
            exchange(dev, &[1, 3, 0, 2]).ok_or_else(timeout)?;
            if exchange(dev, &[13, 0, 1]).is_none() {
                let _ = exchange(dev, &[1, 3, 0, 1]);
                return Err(timeout());
            }
            self.active = true;
        }
        exchange(dev, &color(leds[0])).ok_or_else(timeout)?;
        Ok(())
    }
}
impl Drop for Headset {
    fn drop(&mut self) {
        if self.active {
            if let Ok(dev) = self.device.get_mut() {
                let _ = exchange(dev, &[1, 3, 0, 1]);
            }
        }
    }
}
#[test]
fn vendor_interfaces_only() {
    assert!(candidate(3, 0xff42) && candidate(4, 0xff00));
    assert!(!candidate(3, 1) && !candidate(1, 0xff42));
    assert_eq!(
        &color(Color::new(2, 3, 4))[6..],
        &[2, 2, 0, 3, 3, 0, 4, 4, 0]
    );
}
