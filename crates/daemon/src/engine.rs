//! Optional local SDK client. Never attach to an existing server.
use halo_core_types::*;
use halo_devices::{generated_ids as ids, lighting::Lighting};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::{self, Read, Write},
    net::TcpStream,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
type Devices = Vec<Box<dyn RgbDevice>>;
pub static STOPPING: AtomicBool = AtomicBool::new(false);
pub static RESCAN: Mutex<()> = Mutex::new(());
static CHILD: Mutex<Option<Child>> = Mutex::new(None);
static FAULT: AtomicBool = AtomicBool::new(false);
static STATUS: Mutex<String> = Mutex::new(String::new());
const HOST: (&str, u16) = ("127.0.0.1", 6743);

#[derive(Default)]
struct Claims {
    usb: HashSet<String>,
    pci: Vec<String>,
    names: HashSet<String>,
    ram: bool,
}
impl Claims {
    fn collect(
        c: &HaloConfig,
        usb: &[String],
        logs: &[String],
        native: &[Box<dyn RgbDevice>],
    ) -> Self {
        let mut s = Self::default();
        s.usb.extend(
            usb.iter()
                .chain(&c.yielded_vid_pids)
                .map(|x| x.to_lowercase()),
        );
        s.usb.insert("1b1c:1bf0".into());
        s.usb.extend(
            halo_devices::FILTERED
                .iter()
                .map(|(v, p, _)| format!("{v:04x}:{p:04x}")),
        );
        for d in native {
            let x = d.descriptor();
            s.names.insert(x.model.to_lowercase());
            s.ram |= x.bus == DeviceBus::SmbusPawnIo;
        }
        for line in logs.iter().filter(|x| x.contains("qualified:")) {
            if let Some((_, rest)) = line.split_once("PCI ") {
                if let Some((dev, sub)) = rest.split_once(" subsystem ") {
                    if let (Some((v, d)), Some((sv, p))) = (
                        dev.split_once(':'),
                        sub.split_whitespace()
                            .next()
                            .and_then(|x| x.split_once(':')),
                    ) {
                        s.pci
                            .push(format!("ven_{v}&dev_{d}&subsys_{p}{sv}").to_lowercase());
                    }
                }
            }
        }
        s
    }
    fn exclusions(&self, allow_ram: bool) -> Value {
        let mut off = json!({});
        for &(v, p, _, _, _, _, _, name) in ids::HID {
            if self.usb.iter().any(|x| {
                x.split_once(':').is_some_and(|(a, b)| {
                    (v < 0 || a == format!("{v:04x}")) && (p < 0 || b == format!("{p:04x}"))
                })
            }) {
                off[name] = json!(false);
            }
        }
        for &(v, d, s, p, _, _, name) in ids::PCI {
            if self
                .pci
                .contains(&format!("ven_{v:04x}&dev_{d:04x}&subsys_{p:04x}{s:04x}"))
            {
                off[name] = json!(false)
            }
        }
        if self.ram || !allow_ram {
            for &(f, name) in ids::I2C {
                if f.contains("DRAM") || f.contains("Crucial") {
                    off[name] = json!(false)
                }
            }
        }
        json!({"Detectors":{"detectors":off}})
    }
    fn owns(&self, name: &str, location: &str, kind: u32) -> bool {
        let loc = location.to_lowercase();
        (kind == 1 && self.ram)
            || self.names.contains(&name.to_lowercase())
            || self.usb.iter().any(|pair| {
                pair.split_once(':').is_some_and(|(v, p)| {
                    loc.contains(&format!("vid_{v}&pid_{p}")) || loc.contains(pair)
                })
            })
            || self.pci.iter().any(|id| loc.contains(id))
    }
}

// SDK v1 uses little endian lengths, including the terminating NUL in strings.
fn send(s: &mut TcpStream, index: u32, id: u32, data: &[u8]) -> io::Result<()> {
    let mut bytes = b"ORGB".to_vec();
    for value in [index, id, data.len() as u32] {
        bytes.extend(value.to_le_bytes())
    }
    bytes.extend(data);
    s.write_all(&bytes)
}
fn number(r: &mut &[u8]) -> io::Result<u32> {
    let mut n = [0; 4];
    r.read_exact(&mut n)?;
    Ok(u32::from_le_bytes(n))
}
fn short(r: &mut &[u8]) -> io::Result<usize> {
    let mut n = [0; 2];
    r.read_exact(&mut n)?;
    Ok(u16::from_le_bytes(n) as usize)
}
fn take<'a>(r: &mut &'a [u8], n: usize) -> io::Result<&'a [u8]> {
    r.split_off(..n).ok_or(io::ErrorKind::UnexpectedEof.into())
}
fn string(r: &mut &[u8]) -> io::Result<String> {
    let n = short(r)?;
    Ok(String::from_utf8_lossy(take(r, n)?)
        .trim_end_matches('\0')
        .into())
}
fn request(s: &mut TcpStream, index: u32, id: u32, data: &[u8]) -> io::Result<Vec<u8>> {
    send(s, index, id, data)?;
    let mut h = [0; 16];
    s.read_exact(&mut h)?;
    let mut r = &h[..];
    if take(&mut r, 4)? != b"ORGB" || number(&mut r)? != index || number(&mut r)? != id {
        return Err(io::Error::other("Unexpected SDK reply"));
    }
    let n = number(&mut r)? as usize;
    if n > 4 * 1024 * 1024 {
        return Err(io::Error::other("Oversized SDK reply"));
    }
    let mut out = vec![0; n];
    s.read_exact(&mut out)?;
    Ok(out)
}
struct Controller {
    desc: DeviceDescriptor,
    category: DeviceCategory,
    index: u32,
    socket: Arc<Mutex<TcpStream>>,
    direct: bool,
}
impl RgbDevice for Controller {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.desc
    }
    fn category(&self) -> Option<DeviceCategory> {
        Some(self.category)
    }
    fn write_channel(&mut self, index: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if index != 0 || leds.len() != self.desc.channels[0].max_led_count {
            return Err(DeviceError::InvalidChannel(index));
        }
        let mut s = self
            .socket
            .lock()
            .map_err(|_| DeviceError::BusBusy("Engine unavailable".into()))?;
        let mut data = ((6 + leds.len() * 4) as u32).to_le_bytes().to_vec();
        data.extend((leds.len() as u16).to_le_bytes());
        for c in leds {
            data.extend([c.r, c.g, c.b, 0]);
        }
        let fault = |e: io::Error| {
            FAULT.store(true, Ordering::Release);
            DeviceError::Io(e.to_string())
        };
        if !self.direct {
            send(&mut s, self.index, 1100, &[]).map_err(fault)?;
            self.direct = true;
        }
        send(&mut s, self.index, 1050, &data).map_err(fault)
    }
}
fn parse(mut r: &[u8], claims: &Claims) -> io::Result<Option<(DeviceDescriptor, DeviceCategory)>> {
    let len = r.len();
    if number(&mut r)? as usize != len {
        return Err(io::Error::other("Invalid controller length"));
    }
    let kind = number(&mut r)?;
    let model = string(&mut r)?;
    let vendor = string(&mut r)?;
    let _description = string(&mut r)?;
    let _version = string(&mut r)?;
    let serial = string(&mut r)?;
    let location = string(&mut r)?;
    if claims.owns(&model, &location, kind) {
        return Ok(None);
    }
    let modes = short(&mut r)?;
    number(&mut r)?;
    for _ in 0..modes {
        string(&mut r)?;
        take(&mut r, 36)?;
        let n = short(&mut r)?;
        take(&mut r, 4 * n)?;
    }
    for _ in 0..short(&mut r)? {
        string(&mut r)?;
        take(&mut r, 16)?;
        let n = short(&mut r)?;
        take(&mut r, n)?;
    }
    let count = short(&mut r)?;
    if !(1..=4096).contains(&count) {
        return Ok(None);
    }
    use DeviceCategory::*;
    let category = match kind {
        0 => Motherboard,
        1 => Ram,
        2 => Gpu,
        3 => AioCooler,
        4 => LedStrip,
        5 => Keyboard,
        6 => Mouse,
        7 => DeskMat,
        8 => Headset,
        12 => CaseFans,
        _ => Other,
    };
    let hash = format!("{vendor}|{model}|{serial}|{location}")
        .bytes()
        .fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ b as u64).wrapping_mul(0x100000001b3)
        });
    let default_sync_mode = DeviceSyncMode::FullDynamic;
    Ok(Some((
        DeviceDescriptor {
            id: format!("engine-{hash:x}"),
            vendor,
            model: model.clone(),
            bus: DeviceBus::Extended,
            requires_pawnio: false,
            fully_supported: false,
            is_webhid_peripheral: false,
            default_sync_mode,
            channels: vec![ChannelInfo {
                index: 0,
                hardware_label: model,
                default_sync_mode,
                default_led_count: count,
                max_led_count: count,
                resizable: false,
                requires_user_mapping: false,
            }],
        },
        category,
    )))
}

fn launch(claims: Claims, ram: bool) -> io::Result<Devices> {
    let path = std::env::current_exe()?
        .with_file_name("engine")
        .join("OpenRGB.exe");
    if !path.is_file() {
        return Err(io::Error::other("Engine missing from this build"));
    }
    let dir = std::path::PathBuf::from(std::env::var_os("APPDATA").ok_or(io::ErrorKind::NotFound)?)
        .join("halo-iro/engine-config");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("OpenRGB.json"),
        serde_json::to_vec_pretty(&claims.exclusions(ram))?,
    )?;
    drop(std::net::TcpListener::bind(HOST)?);
    let mut cmd = Command::new(&path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut slot = CHILD.lock().unwrap();
    if slot.is_some() {
        return Err(io::Error::other("Already running"));
    }
    let mut child = cmd
        .current_dir(path.parent().unwrap())
        .args([
            "--noautoconnect",
            "--server",
            "--server-host",
            "127.0.0.1",
            "--server-port",
            "6743",
            "--config",
        ])
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    halo_conflict_guard::track_engine(child.id());
    let started = Instant::now();
    let connect = (|| loop {
        if STOPPING.load(Ordering::Acquire) || child.try_wait()?.is_some() {
            return Err(io::Error::other("Engine exited during discovery"));
        }
        if let Ok(s) =
            TcpStream::connect_timeout(&([127, 0, 0, 1], 6743).into(), Duration::from_millis(150))
        {
            return Ok(s);
        }
        if started.elapsed() > Duration::from_secs(15) {
            return Err(io::Error::other("Engine startup timed out"));
        }
        std::thread::sleep(Duration::from_millis(100));
    })();
    *slot = Some(child);
    drop(slot);
    let mut s = connect?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    s.set_write_timeout(Some(Duration::from_millis(200)))?;
    s.set_nodelay(true)?;
    let version = 1u32.to_le_bytes();
    if number(&mut &request(&mut s, 0, 40, &version)?[..])? == 0 {
        return Err(io::Error::other("SDK v1 unavailable"));
    }
    let count = number(&mut &request(&mut s, 0, 0, &[])?[..])?;
    let shared = Arc::new(Mutex::new(s.try_clone()?));
    let mut seen = HashSet::new();
    let mut out = Devices::new();
    for index in 0..count.min(128) {
        let body = request(&mut s, index, 1, &version)?;
        if let Ok(Some((desc, category))) = parse(&body, &claims) {
            if seen.insert(desc.id.clone()) {
                out.push(Box::new(Controller {
                    index,
                    desc,
                    category,
                    socket: shared.clone(),
                    direct: false,
                }))
            }
        }
    }
    Ok(out)
}
pub fn status() -> Value {
    json!({"pid":CHILD.lock().unwrap().as_ref().map(Child::id),"state":STATUS.lock().unwrap().clone()})
}
pub fn stop() {
    if let Some(mut child) = CHILD.lock().unwrap().take() {
        // There is no remote shutdown packet. Only reap the exact owned child handle.
        let _ = child.kill();
        let _ = child.wait();
        halo_conflict_guard::track_engine(0);
    }
    FAULT.store(false, Ordering::Release);
}
pub fn discover(config: HaloConfig) -> Result<Lighting, String> {
    Lighting::discover_with(config, |c, usb, gpu, native| {
        if !c.extended_engine || std::env::var_os("HALO_IRO_FORCE_VIRTUAL_RIG").is_some() {
            *STATUS.lock().unwrap() = "Disabled".into();
            return vec![];
        }
        match launch(Claims::collect(c, usb, gpu, native), c.pawnio_opt_in) {
            Ok(devices) => {
                *STATUS.lock().unwrap() = format!("Ready, {} devices", devices.len());
                devices
            }
            Err(e) => {
                stop();
                *STATUS.lock().unwrap() = e.to_string();
                vec![]
            }
        }
    })
}
#[cfg(windows)]
pub fn watch(rig: Arc<crate::commands::Rig>, done: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        while !done.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_secs(5));
            let crashed = CHILD
                .lock()
                .unwrap()
                .as_mut()
                .is_some_and(|child| !matches!(child.try_wait(), Ok(None)));
            if (crashed || FAULT.load(Ordering::Acquire)) && !done.load(Ordering::Acquire) {
                if let Ok(c) = crate::commands::load_config() {
                    let _ = crate::commands::rediscover(&rig, c);
                }
            }
        }
    });
}
#[test]
fn excludes_before_and_after_discovery() {
    let claims = Claims::collect(
        &HaloConfig::default(),
        &["048d:5702".into()],
        &["GPU 0 PCI 10DE:2216 subsystem 1462:3897 qualified: MSI".into()],
        &[],
    );
    assert_eq!(
        claims.exclusions(false)["Detectors"]["detectors"]["Gigabyte RGB Fusion 2 USB"],
        false
    );
    assert!(claims.owns("X", "HID#VID_048D&PID_5702", 0));
    assert!(claims.owns("GPU", "PCI\\VEN_10DE&DEV_2216&SUBSYS_38971462", 2));
    assert!(!claims.owns("X", "HID#VID_048D&PID_5703", 0));
    assert!(parse(&[0; 4], &claims).is_err());
}
#[test]
fn reads_v1_controller() {
    let (d, c) = parse(&crate::openrgb_sdk::sdk_fixture(), &Claims::default())
        .unwrap()
        .unwrap();
    assert_eq!(c, DeviceCategory::Keyboard);
    assert_eq!(d.channels[0].max_led_count, 12);
}
