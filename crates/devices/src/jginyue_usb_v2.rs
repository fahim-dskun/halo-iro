//! JGINYUE internal USB motherboard controller V2.
//!
//! Reports follow OpenRGB `JGINYUEInternalUSBV2Controller` (GPL-2.0-or-later).
//! The detector opens the controller only when the board manufacturer
//! contains `JGINYUE`. A 64-byte HID write `01 0F` asks which headers are
//! present. Byte `04` of the reply is a bitmask, and bytes `05` onward are
//! each header's maximum LED count. Header ids are `01`, `02`, `04`, `08`,
//! `10`, `20`, and `40`. Direct colors go to the matching USB serial port
//! at 115200 baud. The packet starts `10 01`, then the header id, `20`, and
//! the LED count. Colors start at byte `08`. The write length is
//! `10 + leds * 3`, plus two bytes when that length is a multiple of 64.
//! OpenRGB leaves each header at 0 LEDs until the zone is configured, and
//! refuses a mode write with a zero count. The port uses the channel length.
//! Direct mode needs the serial port, so the controller is left closed when
//! that port is missing. Nothing is saved.

use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceCategory, DeviceDescriptor, DeviceError, DeviceSyncMode,
    RgbDevice,
};
use hidapi::{DeviceInfo, HidApi, HidDevice};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

pub const DETECTOR: &str = "DetectJGINYUEInternalUSBV2Controller";

const DEFAULT_LEDS: usize = 16;
const PACKET_LIMIT: usize = 167;

fn io(err: impl std::fmt::Display) -> DeviceError {
    DeviceError::Io(format!("JGINYUE V2: {err}"))
}

fn header_name(area: u8) -> &'static str {
    match area {
        0x01 => "ARGB Strip Header 1",
        0x02 => "ARGB Strip Header 2",
        0x04 => "ARGB Fan Header 1",
        0x08 => "ARGB Fan Header 2",
        0x10 => "ARGB Fan Header 3",
        0x20 => "ARGB Fan Header 4",
        0x40 => "ARGB Fan Header 5",
        _ => "Unknown Device",
    }
}

fn direct_packet(area: u8, colors: &[Color]) -> Vec<u8> {
    let mut packet = vec![0u8; 10 + colors.len() * 3];
    packet[0] = 0x10;
    packet[1] = 0x01;
    packet[2] = area;
    packet[3] = 0x20;
    packet[4] = colors.len() as u8;
    for (index, color) in colors.iter().enumerate() {
        let slot = 8 + index * 3;
        packet[slot] = color.r;
        packet[slot + 1] = color.g;
        packet[slot + 2] = color.b;
    }
    if packet.len().is_multiple_of(64) {
        packet.extend_from_slice(&[0, 0]);
    }
    packet
}

fn manufacturer_is_jginyue() -> bool {
    #[cfg(windows)]
    {
        let output = std::process::Command::new(r"C:\Windows\System32\reg.exe")
            .args([
                "query",
                r"HKLM\HARDWARE\DESCRIPTION\System\BIOS",
                "/v",
                "BaseBoardManufacturer",
            ])
            .output();
        output
            .ok()
            .filter(|out| out.status.success())
            .map(|out| {
                String::from_utf8_lossy(&out.stdout)
                    .to_ascii_uppercase()
                    .contains("JGINYUE")
            })
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn serial_ports() -> Vec<String> {
    #[cfg(windows)]
    {
        let output = std::process::Command::new(r"C:\Windows\System32\reg.exe")
            .args([
                "query",
                r"HKLM\SYSTEM\CurrentControlSet\Enum\USB\VID_1A86&PID_E30B",
                "/s",
                "/v",
                "PortName",
            ])
            .output();
        let Ok(output) = output else {
            return Vec::new();
        };
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let name = line.split_whitespace().last()?;
                name.starts_with("COM").then(|| name.to_string())
            })
            .collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
struct SerialPort {
    handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
unsafe impl Send for SerialPort {}

#[cfg(windows)]
impl SerialPort {
    fn open(name: &str) -> Result<Self, DeviceError> {
        use windows_sys::Win32::Devices::Communication::{
            GetCommState, SetCommState, SetCommTimeouts, SetupComm, COMMTIMEOUTS, DCB, NOPARITY,
            ONESTOPBIT,
        };
        use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING,
        };

        let path: Vec<u16> = format!(r"\\.\{name}")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io(format!("could not open {name}")));
        }
        let port = Self { handle };
        unsafe {
            SetupComm(port.handle, 1, 128);
            let mut dcb = std::mem::zeroed::<DCB>();
            dcb.DCBlength = std::mem::size_of::<DCB>() as u32;
            if GetCommState(port.handle, &mut dcb) == 0 {
                return Err(io("could not read the serial settings"));
            }
            dcb.BaudRate = 115200;
            dcb.ByteSize = 8;
            dcb.Parity = NOPARITY;
            dcb.StopBits = ONESTOPBIT;
            // Match OpenRGB: no CTS/DSR/XON flow control, DTR and RTS off,
            // and do not abort the port on a serial error.
            dcb._bitfield &= !((1 << 2)
                | (1 << 3)
                | (0b11 << 4)
                | (1 << 8)
                | (1 << 9)
                | (0b11 << 12)
                | (1 << 14));
            dcb._bitfield |= 1;
            if SetCommState(port.handle, &dcb) == 0 {
                return Err(io("could not set 115200 baud"));
            }
            let timeouts = COMMTIMEOUTS {
                ReadIntervalTimeout: 50,
                ReadTotalTimeoutMultiplier: 10,
                ReadTotalTimeoutConstant: 50,
                WriteTotalTimeoutMultiplier: 10,
                WriteTotalTimeoutConstant: 50,
            };
            SetCommTimeouts(port.handle, &timeouts);
        }
        Ok(port)
    }

    fn write(&self, packet: &[u8]) -> Result<(), DeviceError> {
        use windows_sys::Win32::Storage::FileSystem::WriteFile;
        let mut written = 0u32;
        let ok = unsafe {
            WriteFile(
                self.handle,
                packet.as_ptr(),
                packet.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || written as usize != packet.len() {
            return Err(io("serial write was short"));
        }
        Ok(())
    }
}

#[cfg(windows)]
impl Drop for SerialPort {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

struct Zone {
    area: u8,
    max_leds: usize,
}

pub struct JginyueUsbV2 {
    descriptor: DeviceDescriptor,
    zones: Vec<Zone>,
    #[cfg(windows)]
    serial: Mutex<SerialPort>,
}

impl JginyueUsbV2 {
    pub fn open(api: &HidApi, info: &DeviceInfo) -> Result<Option<Self>, DeviceError> {
        if !manufacturer_is_jginyue() {
            return Ok(None);
        }
        let device = info.open_device(api).map_err(io)?;
        let zones = read_zones(&device)?;
        if zones.is_empty() {
            return Err(io("the controller reported no headers"));
        }
        let ports = serial_ports();
        let Some(port) = ports.first() else {
            return Ok(None);
        };
        #[cfg(not(windows))]
        {
            let _ = port;
            return Ok(None);
        }
        #[cfg(windows)]
        {
            let serial = SerialPort::open(port)?;
            Ok(Some(Self {
                descriptor: DeviceDescriptor {
                    is_webhid_peripheral: false,
                    default_sync_mode: DeviceSyncMode::FullDynamic,
                    id: "jginyue-internal-usb-v2".into(),
                    vendor: "JGINYUE".into(),
                    model: "JGINYUE Internal USB ControllerV2".into(),
                    bus: DeviceBus::UsbHid,
                    requires_pawnio: false,
                    fully_supported: false,
                    channels: zones
                        .iter()
                        .enumerate()
                        .map(|(index, zone)| ChannelInfo {
                            index,
                            default_sync_mode: DeviceSyncMode::FullDynamic,
                            hardware_label: header_name(zone.area).into(),
                            default_led_count: DEFAULT_LEDS.min(zone.max_leds).max(1),
                            max_led_count: zone.max_leds,
                            resizable: true,
                            requires_user_mapping: true,
                        })
                        .collect(),
                },
                zones,
                serial: Mutex::new(serial),
            }))
        }
    }
}

fn read_zones(device: &HidDevice) -> Result<Vec<Zone>, DeviceError> {
    let mut request = [0u8; 64];
    request[0] = 0x01;
    request[1] = 0x0F;
    device.write(&request).map_err(io)?;
    thread::sleep(Duration::from_millis(20));
    let mut reply = [0u8; 64];
    let read = device.read_timeout(&mut reply, 1000).map_err(io)?;
    if read == 0 || reply[1] != 0x0F {
        return Err(io("header query did not answer"));
    }
    let mut zones = Vec::new();
    for bit in 0..8 {
        if reply[4] & (1 << bit) == 0 {
            continue;
        }
        let max_leds = usize::from(reply[5 + bit]).min(PACKET_LIMIT);
        if max_leds == 0 {
            continue;
        }
        let area = 1u8 << bit;
        let mut setting = [0u8; 64];
        setting[0] = 0x01;
        setting[1] = 0x11;
        setting[2] = area;
        device.write(&setting).map_err(io)?;
        thread::sleep(Duration::from_millis(20));
        let mut config = [0u8; 64];
        let _ = device.read_timeout(&mut config, 1000);
        zones.push(Zone { area, max_leds });
    }
    Ok(zones)
}

impl RgbDevice for JginyueUsbV2 {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn category(&self) -> Option<DeviceCategory> {
        Some(DeviceCategory::Motherboard)
    }

    fn write_channel(&mut self, index: usize, colors: &[Color]) -> Result<(), DeviceError> {
        let zone = self
            .zones
            .get(index)
            .ok_or(DeviceError::InvalidChannel(index))?;
        if colors.is_empty() || colors.len() > zone.max_leds {
            return Err(io("unexpected LED count"));
        }
        #[cfg(windows)]
        {
            let serial = self.serial.lock().map_err(io)?;
            serial.write(&direct_packet(zone.area, colors))?;
        }
        #[cfg(not(windows))]
        {
            let _ = colors;
            return Err(io("direct mode needs the Windows serial port"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_packets_match_openrgb() {
        let packet = direct_packet(0x04, &[Color::new(1, 2, 3)]);
        assert_eq!(
            &packet[..11],
            &[0x10, 0x01, 0x04, 0x20, 1, 0, 0, 0, 1, 2, 3]
        );
        assert_eq!(packet.len(), 13);
        let wide = direct_packet(0x01, &[Color::BLACK; 18]);
        assert_eq!(wide.len(), 66);
        assert_eq!(header_name(0x01), "ARGB Strip Header 1");
        assert_eq!(header_name(0x40), "ARGB Fan Header 5");
    }

    #[test]
    fn every_catalog_row_is_the_v2_controller() {
        let found: Vec<_> = crate::generated_ids::HID
            .iter()
            .filter(|row| row.6 == DETECTOR)
            .collect();
        assert_eq!(found.len(), 2);
        for row in &found {
            assert_eq!(
                (row.0, row.1, row.7),
                (0x1A86, 0xE30B, "JGINYUE Internal USB ControllerV2")
            );
        }
    }
}
