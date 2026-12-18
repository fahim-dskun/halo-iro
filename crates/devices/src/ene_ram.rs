//! ENE lighting has its own address; SPD5118 MR11 is never selected or changed.
use halo_bus_pawnio::PawnIoError;
use halo_core_types::{ChannelInfo, Color, DeviceBus, DeviceDescriptor, DeviceError, RgbDevice};
use std::sync::Arc;

trait EneBus: Send + Sync {
    type Guard;
    fn lock(&self) -> Result<Self::Guard, PawnIoError>;
    fn read(&self, g: &Self::Guard, addr: u8, cmd: u8) -> Result<u8, PawnIoError>;
    fn select(&self, g: &Self::Guard, addr: u8, reg: u16) -> Result<(), PawnIoError>;
    fn data(&self, g: &Self::Guard, addr: u8, value: u8) -> Result<(), PawnIoError>;
}
#[cfg(windows)]
impl EneBus for halo_bus_pawnio::Controller {
    type Guard = halo_bus_pawnio::BusGuard;
    fn lock(&self) -> Result<Self::Guard, PawnIoError> {
        Self::Guard::acquire()
    }
    fn read(&self, g: &Self::Guard, a: u8, c: u8) -> Result<u8, PawnIoError> {
        self.read_ene(g, a, c)
    }
    fn select(&self, g: &Self::Guard, a: u8, r: u16) -> Result<(), PawnIoError> {
        self.select_ene(g, a, r)
    }
    fn data(&self, g: &Self::Guard, a: u8, v: u8) -> Result<(), PawnIoError> {
        self.write_ene(g, a, v)
    }
}

struct EneRamDriver<B> {
    bus: Arc<B>,
    addr: u8,
    base: u16,
    direct: bool,
    next: Option<std::time::Instant>,
    descriptor: DeviceDescriptor,
}
impl<B: EneBus> EneRamDriver<B> {
    fn probe(bus: Arc<B>, addr: u8) -> Result<Option<Self>, PawnIoError> {
        // Never remap the potentially shared power-on address 0x77.
        if !(0x70..=0x76).contains(&addr) {
            return Ok(None);
        }
        Self::probe_verified(bus, addr, false)
    }

    fn probe_motherboard(bus: Arc<B>, addr: u8) -> Result<Option<Self>, PawnIoError> {
        if !matches!(addr, 0x40 | 0x4e | 0x4f) {
            return Ok(None);
        }
        Self::probe_verified(bus, addr, true)
    }

    fn probe_verified(bus: Arc<B>, addr: u8, is_mobo: bool) -> Result<Option<Self>, PawnIoError> {
        let g = bus.lock()?;
        for n in 0..16 {
            match bus.read(&g, addr, 0xa0 + n) {
                Ok(v) if v == n => (),
                Err(_) if n == 0 => return Ok(None),
                Err(e) => return Err(e),
                _ => return Ok(None),
            }
        }
        let register = |r| {
            bus.select(&g, addr, r)?;
            bus.read(&g, addr, 0x81)
        };
        let mut micron = [0; 6];
        for (i, b) in micron.iter_mut().enumerate() {
            *b = register(0x1030 + i as u16)?;
        }
        if &micron == b"Micron" {
            return Ok(None);
        }
        let mut name = [0; 16];
        for (i, b) in name.iter_mut().enumerate() {
            *b = register(0x1000 + i as u16)?;
        }
        let name =
            std::str::from_utf8(name.split(|&b| b == 0).next().unwrap_or_default()).unwrap_or("");
        let Some((base, limit)) = crate::registry::ene_layout(name) else {
            return Ok(None);
        };
        let count_reg = if name.starts_with("AUMA0-E6K5-0107")
            || name.starts_with("AUMA0-E6K5-11")
            || name == "AUMA0-E6K5-0008"
        {
            0x1c03
        } else {
            0x1c02
        };
        let count = register(count_reg)? as usize;
        if !(1..=limit).contains(&count) {
            return Ok(None);
        }
        drop(g);
        let id = if is_mobo {
            format!("ene-board-{addr:02x}")
        } else {
            format!("ene-ram-{addr:02x}")
        };
        let label = if is_mobo {
            format!("Aura SMBus Header 0x{addr:02X}")
        } else {
            format!("DIMM light bar 0x{addr:02X}")
        };
        Ok(Some(Self {
            bus,
            addr,
            base,
            direct: false,
            next: None,
            descriptor: DeviceDescriptor {
                is_webhid_peripheral: false,
                default_sync_mode: halo_core_types::DeviceSyncMode::FullDynamic,
                id,
                vendor: if is_mobo { "ASUS" } else { "ENE" }.into(),
                model: name.into(),
                bus: DeviceBus::SmbusPawnIo,
                requires_pawnio: true,
                fully_supported: true,
                channels: vec![ChannelInfo {
                    default_sync_mode: halo_core_types::DeviceSyncMode::FullDynamic,
                    index: 0,
                    hardware_label: label,
                    default_led_count: count,
                    max_led_count: count,
                    resizable: false,
                    requires_user_mapping: is_mobo,
                }],
            },
        }))
    }
    fn send(&mut self, leds: &[Color]) -> Result<(), PawnIoError> {
        let g = self.bus.lock()?;
        let write = |reg, v| {
            self.bus.select(&g, self.addr, reg)?;
            self.bus.data(&g, self.addr, v)
        };
        if !self.direct {
            write(0x8020, 1)?;
            write(0x80a0, 1)?;
            self.direct = true;
        }
        for (i, c) in leds.iter().enumerate() {
            for (offset, v) in [c.r, c.b, c.g].into_iter().enumerate() {
                write(self.base + (i * 3 + offset) as u16, v)?;
            }
        }
        Ok(())
    }
}
impl<B: EneBus> RgbDevice for EneRamDriver<B> {
    fn try_write_channel(&mut self, ch: usize, leds: &[Color]) -> Result<bool, DeviceError> {
        let now = std::time::Instant::now();
        if self.next.is_some_and(|deadline| now < deadline) {
            return Ok(false);
        }
        self.next = Some(now + std::time::Duration::from_millis(32));
        self.write_channel(ch, leds)?;
        Ok(true)
    }
    fn handoff_on_quit(
        &mut self,
        effect: &halo_core_types::EffectSpec,
        primary: Color,
        _secondary: Color,
        brightness: f32,
        speed: f32,
    ) -> Result<(), DeviceError> {
        use halo_core_types::EffectSpec;
        let (mode, direction) = match effect {
            EffectSpec::BreathingHalo { .. } => (2, 0),
            EffectSpec::RainbowCycle { .. } => (4, 0),
            EffectSpec::SpectrumWave { reverse, .. } => (5, u8::from(*reverse)),
            _ => return Ok(()),
        };
        if brightness <= 0. {
            return Ok(());
        }
        let bank = match self.base {
            0x8000 => 0x8010,
            0x8100 => 0x8160,
            _ => return Ok(()),
        };
        let rate = (4. - 2. * speed).round().clamp(0., 4.) as u8;
        let switch = || -> Result<(), PawnIoError> {
            let guard = self.bus.lock()?;
            let write = |reg, v| {
                self.bus.select(&guard, self.addr, reg)?;
                self.bus.data(&guard, self.addr, v)
            };
            if mode == 2 {
                let c = primary.scale(brightness);
                for i in 0..self.descriptor.channels[0].default_led_count {
                    for (j, v) in [c.r, c.b, c.g].into_iter().enumerate() {
                        write(bank + (i * 3 + j) as u16, v)?;
                    }
                }
            }
            // Program while direct is still active. Only 0x01 applies the volatile bank.
            for (reg, v) in [
                (0x8021, mode),
                (0x8022, rate),
                (0x8023, direction),
                (0x8020, 0),
                (0x80a0, 1),
            ] {
                write(reg, v)?
            }
            Ok(())
        };
        switch().map_err(|err| DeviceError::Io(err.to_string()))?;
        self.direct = false;
        Ok(())
    }
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }
    fn write_channel(&mut self, ch: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if ch != 0 {
            return Err(DeviceError::InvalidChannel(ch));
        }
        if leds.len() != self.descriptor.channels[0].default_led_count {
            return Err(DeviceError::Io("Unexpected DIMM frame length".into()));
        }
        self.send(leds).map_err(|e| DeviceError::Io(e.to_string()))
    }
}
pub fn open(opted_in: bool) -> Result<Vec<Box<dyn RgbDevice>>, PawnIoError> {
    discover(opted_in, &mut vec![])
}
pub fn discover(
    opted_in: bool,
    log: &mut Vec<String>,
) -> Result<Vec<Box<dyn RgbDevice>>, PawnIoError> {
    discover_configured(opted_in, log, true)
}
#[cfg(windows)]
pub(crate) fn mainboard_manufacturer() -> String {
    std::process::Command::new(r"C:\Windows\System32\reg.exe")
        .args([
            "query",
            r"HKLM\HARDWARE\DESCRIPTION\System\BIOS",
            "/v",
            "BaseBoardManufacturer",
        ])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).to_ascii_lowercase())
        .unwrap_or_default()
}

#[cfg(windows)]
fn is_asus_mainboard() -> bool {
    let text = mainboard_manufacturer();
    text.contains("asustek") || text.contains("asus")
}

#[cfg(windows)]
pub fn discover_configured(
    opted_in: bool,
    diagnostics: &mut Vec<String>,
    experimental: bool,
) -> Result<Vec<Box<dyn RgbDevice>>, PawnIoError> {
    let buses = halo_bus_pawnio::Controller::open_all(opted_in)?;
    let mut devices: Vec<Box<dyn RgbDevice>> = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    let asus_board = is_asus_mainboard();
    for raw_bus in buses {
        diagnostics.push(format!("SMBus adapter: {}", raw_bus.label));
        let bus = Arc::new(raw_bus);
        for addr in 0x70..=0x76 {
            match EneRamDriver::probe(bus.clone(), addr) {
                Ok(Some(d)) => {
                    diagnostics.push(format!("ENE {addr:#x}: active"));
                    if seen_ids.insert(d.descriptor().id.clone()) {
                        devices.push(Box::new(d));
                    }
                }
                Err(e) => diagnostics.push(format!("ENE {addr:#x}: {e}")),
                _ => diagnostics.push(format!("ENE {addr:#x}: no match")),
            }
        }
        if asus_board && experimental {
            for addr in [0x40u8, 0x4e, 0x4f] {
                match EneRamDriver::probe_motherboard(bus.clone(), addr) {
                    Ok(Some(d)) => {
                        if seen_ids.insert(d.descriptor().id.clone()) {
                            devices.push(Box::new(d));
                        }
                    }
                    Err(e) => diagnostics.push(format!("ASUS ENE {addr:#x}: {e}")),
                    _ => (),
                }
            }
        }
        if experimental {
            for d in crate::dimms::discover(&bus, diagnostics) {
                if seen_ids.insert(d.descriptor().id.clone()) {
                    devices.push(d);
                }
            }
        }
    }
    diagnostics.extend(
        devices
            .iter()
            .map(|d| format!("{} {}", d.descriptor().id, d.descriptor().model)),
    );

    Ok(devices)
}
#[cfg(not(windows))]
pub fn discover_configured(
    _: bool,
    _: &mut Vec<String>,
    _: bool,
) -> Result<Vec<Box<dyn RgbDevice>>, PawnIoError> {
    Err(PawnIoError::NotInstalled)
}

pub fn test_lavender() -> Result<(), Box<dyn std::error::Error>> {
    let config = halo_core_types::ConfigStore::from_appdata()?.load()?;
    let mut sticks = open(config.pawnio_opt_in)?;
    if sticks.is_empty() {
        return Err("No individually addressed ENE DIMM passed the ID and firmware checks".into());
    }
    for stick in &mut sticks {
        let d = stick.descriptor();
        println!("{}: {}", d.id, d.model);
        let n = d.channels[0].default_led_count;
        stick.write_channel(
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
    }
    std::thread::sleep(std::time::Duration::from_secs(3));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    #[derive(Default)]
    struct Bus {
        reg: Mutex<u16>,
        writes: Mutex<Vec<(u16, u8)>>,
        bad: bool,
        held: Mutex<bool>,
        mr11: u8,
    }
    struct Mock(Arc<Bus>);
    struct Lease(Arc<Bus>);
    impl Drop for Lease {
        fn drop(&mut self) {
            *self.0.held.lock().unwrap() = false
        }
    }
    impl EneBus for Mock {
        type Guard = Lease;
        fn lock(&self) -> Result<Lease, PawnIoError> {
            let mut b = self.0.held.lock().unwrap();
            assert!(!*b);
            *b = true;
            Ok(Lease(self.0.clone()))
        }
        fn read(&self, _: &Lease, addr: u8, cmd: u8) -> Result<u8, PawnIoError> {
            assert_eq!(addr, 0x71);
            assert!(*self.0.held.lock().unwrap());
            if cmd >= 0xa0 {
                return Ok(if self.0.bad { 255 } else { cmd - 0xa0 });
            }
            let r = *self.0.reg.lock().unwrap();
            Ok(match r {
                0x1000..=0x100e => b"AUDA0-E6K5-0101\0"[(r - 0x1000) as usize],
                0x1c02 => 8,
                _ => 0,
            })
        }
        fn select(&self, _: &Lease, addr: u8, r: u16) -> Result<(), PawnIoError> {
            assert_eq!(addr, 0x71);
            assert!(*self.0.held.lock().unwrap());
            *self.0.reg.lock().unwrap() = r;
            Ok(())
        }
        fn data(&self, _: &Lease, addr: u8, v: u8) -> Result<(), PawnIoError> {
            assert_eq!(addr, 0x71);
            assert!(*self.0.held.lock().unwrap());
            self.0
                .writes
                .lock()
                .unwrap()
                .push((*self.0.reg.lock().unwrap(), v));
            Ok(())
        }
    }
    #[test]
    fn locked_rgb_preserves_nonzero_spd_page() {
        let b = Arc::new(Bus {
            mr11: 0x8b,
            ..Bus::default()
        });
        let mut d = EneRamDriver::probe(Arc::new(Mock(b.clone())), 0x71)
            .unwrap()
            .unwrap();
        assert!(b.writes.lock().unwrap().is_empty());
        d.write_channel(0, &[Color { r: 1, g: 2, b: 3 }; 8])
            .unwrap();
        assert_eq!(
            &b.writes.lock().unwrap()[..5],
            &[
                (0x8020, 1),
                (0x80a0, 1),
                (0x8100, 1),
                (0x8101, 3),
                (0x8102, 2)
            ]
        );
        assert!(!*b.held.lock().unwrap());
        let c = Color::new(9, 8, 7);
        d.handoff_on_quit(
            &halo_core_types::EffectSpec::BreathingHalo {
                primary: c,
                secondary: c,
                dual_color: false,
                brightness: 1.,
                speed: 1.,
            },
            c,
            c,
            1.,
            1.,
        )
        .unwrap();
        let writes = b.writes.lock().unwrap();
        assert!(writes.ends_with(&[
            (0x8175, 9),
            (0x8176, 7),
            (0x8177, 8),
            (0x8021, 2),
            (0x8022, 2),
            (0x8023, 0),
            (0x8020, 0),
            (0x80a0, 1)
        ]));
        assert!(!writes.contains(&(0x80a0, 0xaa)));
        assert!(!*b.held.lock().unwrap());
        assert_eq!(b.mr11, 0x8b);
    }
    #[test]
    fn rejects_unverified_and_protected_addresses() {
        let b = Arc::new(Bus {
            bad: true,
            ..Bus::default()
        });
        let m = Arc::new(Mock(b.clone()));
        for a in [0x48, 0x4f, 0x50, 0x57, 0x71, 0x77] {
            assert!(EneRamDriver::probe(m.clone(), a).unwrap().is_none())
        }
        assert!(b.writes.lock().unwrap().is_empty());
        assert_eq!(*b.reg.lock().unwrap(), 0);
    }
}
