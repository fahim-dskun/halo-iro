//! Modular GPU RGB controller architecture separating PCI/I2C/ADLX/HID transports from vendor controller families.
//!
//! Each board partner family (`msi`, `asus`, `gigabyte`, `evga`, `zotac`, `palit_pny`) implements hardware-verified
//! register identification and volatile lighting updates matching OpenRGB's GPU controllers.

mod amd;
mod asus;
mod evga;
mod gigabyte;
mod hid;
mod msi;
mod msi_blackwell;
mod nvidia_illum;
mod palit_pny;
mod partner;
mod pny_blackwell;
mod zotac;

use asus::AsusController;
use evga::EvgaController;
use gigabyte::GigabyteController;
pub use hid::detect_hid_gpus;
use msi::MsiController;
pub use msi::{restore_gpu_default, test_msi_lavender};
use msi_blackwell::MsiBlackwellController;
use palit_pny::PalitPnyController;
use partner::{partner_driver, probe_registry_row};
use pny_blackwell::PnyBlackwellController;
use zotac::ZotacController;

use halo_bus_nvapi::{DetectedNvidiaGpu, GpuI2cTransport, NvApiError};
use halo_core_types::{
    ChannelInfo, Color, DeviceBus, DeviceDescriptor, DeviceError, DeviceSyncMode, EffectSpec,
    Point2D, RgbDevice,
};
use std::time::{Duration, Instant};

const FRAME_INTERVAL: Duration = Duration::from_millis(60);
const ITE9_FRAME_INTERVAL: Duration = Duration::from_millis(260);
const MAX_ATTEMPTS: u8 = 5;

const NVIDIA_VENDOR_ID: u16 = 0x10de;
const AMD_VENDOR_ID: u16 = 0x1002;

#[derive(Default)]
struct Cadence {
    hardware: Option<halo_core_types::HardwareScene>,
    next: Option<Instant>,
    sent: Option<Vec<Color>>,
    failures: u8,
    last_failure: Option<Instant>,
}

/// Known NVIDIA/AMD board-partner PCI Subsystem Vendor IDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuPartner {
    Msi,
    Asus,
    Gigabyte,
    Colorful,
    Evga,
    Zotac,
    Palit,
    Gainward,
    Pny,
    Galax,
    Nvidia,
    Sapphire,
    PowerColor,
    Unknown(u16),
}

impl GpuPartner {
    pub fn from_subsystem_vendor(subsys_vendor: u16) -> Self {
        match subsys_vendor {
            0x1462 => Self::Msi,
            0x1043 => Self::Asus,
            0x1458 => Self::Gigabyte,
            0x7377 => Self::Colorful,
            0x3842 => Self::Evga,
            0x19da => Self::Zotac,
            0x1569 => Self::Palit,
            0x10b0 => Self::Gainward,
            0x196e => Self::Pny,
            0x1b4c => Self::Galax,
            0x10de => Self::Nvidia,
            0x1da2 | 0x174b => Self::Sapphire,
            0x148c => Self::PowerColor,
            other => Self::Unknown(other),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Msi => "MSI",
            Self::Asus => "ASUS",
            Self::Gigabyte => "Gigabyte / AORUS",
            Self::Colorful => "Colorful",
            Self::Evga => "EVGA",
            Self::Zotac => "Zotac",
            Self::Palit => "Palit",
            Self::Gainward => "Gainward",
            Self::Pny => "PNY",
            Self::Galax => "Galax / KFA2",
            Self::Nvidia => "NVIDIA",
            Self::Sapphire => "Sapphire",
            Self::PowerColor => "PowerColor",
            Self::Unknown(_) => "Unknown",
        }
    }
}

pub fn pci_vendor(gpu: &DetectedNvidiaGpu) -> u16 {
    (gpu.pci_device_id & 0xffff) as u16
}

pub fn pci_device(gpu: &DetectedNvidiaGpu) -> u16 {
    (gpu.pci_device_id >> 16) as u16
}

pub fn pci_subsystem_vendor(gpu: &DetectedNvidiaGpu) -> u16 {
    (gpu.pci_subsystem_id & 0xffff) as u16
}

pub fn pci_subsystem_device(gpu: &DetectedNvidiaGpu) -> u16 {
    (gpu.pci_subsystem_id >> 16) as u16
}

pub fn format_pci_id(gpu: &DetectedNvidiaGpu) -> String {
    format!(
        "GPU {} PCI {:04X}:{:04X} subsystem {:04X}:{:04X}",
        gpu.index,
        pci_vendor(gpu),
        pci_device(gpu),
        pci_subsystem_vendor(gpu),
        pci_subsystem_device(gpu),
    )
}

pub(super) fn i2c_err(e: NvApiError) -> DeviceError {
    transfer_error(e, "GPU transfer")
}

pub(super) fn transfer_error(e: NvApiError, operation: &str) -> DeviceError {
    let context = format!("{operation}: {e}");
    if matches!(e, NvApiError::Status(-1)) {
        DeviceError::TransientIo(context)
    } else {
        DeviceError::Io(context)
    }
}

pub(super) fn read_reg<T: GpuI2cTransport>(
    bus: &mut T,
    gpu_index: usize,
    addr: u8,
    reg: u8,
) -> Result<u8, DeviceError> {
    let mut byte = [0; 1];
    for attempt in 1..=MAX_ATTEMPTS {
        std::thread::sleep(Duration::from_millis(2));
        match bus.i2c_read(gpu_index, addr, &[reg], &mut byte) {
            Ok(()) => return Ok(byte[0]),
            Err(NvApiError::Status(-1)) if attempt < MAX_ATTEMPTS => {
                std::thread::sleep(Duration::from_millis(10 * attempt as u64));
            }
            Err(e) => {
                return Err(transfer_error(
                    e,
                    &format!(
                        "NvAPI_I2CReadEx port 1 addr {addr:#04x} reg {reg:#04x} (attempt {attempt})"
                    ),
                ))
            }
        }
    }
    unreachable!()
}

pub(super) fn write_reg<T: GpuI2cTransport>(
    bus: &mut T,
    gpu_index: usize,
    addr: u8,
    reg: u8,
    value: u8,
) -> Result<(), DeviceError> {
    std::thread::sleep(Duration::from_millis(2));
    bus.i2c_write(gpu_index, addr, &[reg], &[value])
        .map_err(|e| {
            transfer_error(
                e,
                &format!(
                    "NvAPI_I2CWriteEx port 1 addr {addr:#04x} reg {reg:#04x} value {value:#04x}"
                ),
            )
        })
}

/// Write a single register with mandatory 20 ms settle delay and transient-NACK retries (ITE9 MCU).
pub(super) fn write_reg_paced<T: GpuI2cTransport>(
    bus: &mut T,
    gpu_index: usize,
    addr: u8,
    reg: u8,
    value: u8,
) -> Result<(), DeviceError> {
    for attempt in 1..=MAX_ATTEMPTS {
        let res = bus.i2c_write(gpu_index, addr, &[reg], &[value]);
        std::thread::sleep(Duration::from_millis(20));
        match res {
            Ok(()) => return Ok(()),
            Err(NvApiError::Status(-1)) if attempt < MAX_ATTEMPTS => {
                std::thread::sleep(Duration::from_millis(10 * u64::from(attempt)));
            }
            Err(e) => {
                return Err(transfer_error(
                    e,
                    &format!(
                        "NvAPI_I2CWriteEx port 1 addr {addr:#04x} reg {reg:#04x} value {value:#04x} (attempt {attempt})"
                    ),
                ))
            }
        }
    }
    unreachable!()
}

/// Write a register block with mandatory 20 ms settle delay and transient-NACK retries (ITE9 MCU).
pub(super) fn write_block_paced<T: GpuI2cTransport>(
    bus: &mut T,
    gpu_index: usize,
    addr: u8,
    reg: u8,
    bytes: &[u8],
) -> Result<(), DeviceError> {
    for attempt in 1..=MAX_ATTEMPTS {
        let res = bus.i2c_write(gpu_index, addr, &[reg], bytes);
        std::thread::sleep(Duration::from_millis(20));
        match res {
            Ok(()) => return Ok(()),
            Err(NvApiError::Status(-1)) if attempt < MAX_ATTEMPTS => {
                std::thread::sleep(Duration::from_millis(10 * u64::from(attempt)));
            }
            Err(e) => {
                return Err(transfer_error(
                    e,
                    &format!(
                        "NvAPI_I2CWriteEx port 1 addr {addr:#04x} reg {reg:#04x} block len {} (attempt {attempt})",
                        bytes.len()
                    ),
                ))
            }
        }
    }
    unreachable!()
}

pub(super) fn query_i2c<T: GpuI2cTransport>(
    bus: &mut T,
    index: usize,
    addr: u8,
    packet: &[u8],
    answer: &mut [u8],
) -> Result<(), DeviceError> {
    for attempt in 1..=MAX_ATTEMPTS {
        let result = bus
            .i2c_write(index, addr, &[], packet)
            .and_then(|_| bus.i2c_read(index, addr, &[], answer));
        if !matches!(result, Err(NvApiError::Status(-1))) || attempt == MAX_ATTEMPTS {
            return result.map_err(|e| {
                transfer_error(
                    e,
                    &format!("NvAPI_I2CQuery port 1 addr {addr:#04x} (attempt {attempt})"),
                )
            });
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    unreachable!()
}

enum GpuProtocol {
    Msi(MsiController),
    MsiBlackwell(MsiBlackwellController),
    PnyBlackwell(PnyBlackwellController),
    Asus(AsusController),
    Gigabyte(GigabyteController),
    Evga(EvgaController),
    Zotac(ZotacController),
    PalitPny(PalitPnyController),
}

pub struct GpuDriver<T> {
    bus: T,
    index: usize,
    cadence: Cadence,
    positions: Vec<Point2D>,
    protocol: GpuProtocol,
    descriptor: DeviceDescriptor,
}

fn gpu_descriptor(id: String, vendor: &str, model: &str, channel_label: &str) -> DeviceDescriptor {
    gpu_descriptor_with_leds(id, vendor, model, channel_label, 1)
}

fn gpu_descriptor_with_leds(
    id: String,
    vendor: &str,
    model: &str,
    channel_label: &str,
    led_count: usize,
) -> DeviceDescriptor {
    DeviceDescriptor {
        is_webhid_peripheral: false,
        default_sync_mode: DeviceSyncMode::FullDynamic,
        id,
        vendor: vendor.into(),
        model: model.into(),
        bus: DeviceBus::NvapiI2c,
        requires_pawnio: false,
        fully_supported: true,
        channels: vec![ChannelInfo {
            default_sync_mode: DeviceSyncMode::FullDynamic,
            index: 0,
            hardware_label: channel_label.into(),
            default_led_count: led_count,
            max_led_count: led_count,
            resizable: false,
            requires_user_mapping: false,
        }],
    }
}

pub(super) fn catalog(g: &DetectedNvidiaGpu, addr: u8) -> Option<&'static str> {
    crate::registry::gpu_protocol(
        pci_device(g),
        pci_subsystem_vendor(g),
        pci_subsystem_device(g),
        addr,
    )
}

pub(super) fn is_msi_suprim(gpu: &DetectedNvidiaGpu) -> bool {
    pci_vendor(gpu) == NVIDIA_VENDOR_ID
        && matches!(pci_device(gpu), 0x2206 | 0x2216 | 0x220a)
        && gpu.pci_subsystem_id == 0x38971462
}

impl<T: GpuI2cTransport + Clone> GpuDriver<T> {
    /// Probe one NVIDIA GPU by PCI/subsystem registry and controller signature validation
    /// before enabling any volatile lighting writes.
    pub fn probe(bus: T, gpu: &DetectedNvidiaGpu) -> Result<Self, DeviceError> {
        Self::probe_configured(bus, gpu, true)
    }

    fn probe_configured(
        mut bus: T,
        gpu: &DetectedNvidiaGpu,
        experimental: bool,
    ) -> Result<Self, DeviceError> {
        if pci_vendor(gpu) != NVIDIA_VENDOR_ID {
            return Err(DeviceError::Io("Non-NVIDIA PCI vendor".into()));
        }
        let raw_partner = GpuPartner::from_subsystem_vendor(pci_subsystem_vendor(gpu));

        // 1. Authoritative OpenRGB PCI catalog dispatch (when enabled or always for safe read-validated MSI).
        if experimental {
            if let Some(result) = probe_registry_row(bus.clone(), gpu, raw_partner) {
                return result;
            }
        }

        // 2. Fallback read-only signature checks by partner controller family.
        let partner = if (catalog(gpu, 0x08) == Some("palit1")
            || catalog(gpu, 0x49) == Some("palit2"))
            && matches!(raw_partner, GpuPartner::Unknown(_))
        {
            GpuPartner::Palit
        } else {
            raw_partner
        };

        let guarded_addr = match partner {
            GpuPartner::Evga => Some(0x2d),
            GpuPartner::Zotac => Some(0x49),
            _ => None,
        };
        if guarded_addr.is_some_and(|a| {
            catalog(gpu, a)
                != Some(if partner == GpuPartner::Zotac {
                    "zotac"
                } else {
                    "evga"
                })
        }) {
            return Err(DeviceError::Io(format!(
                "{} unknown PCI revision, no I2C access",
                partner.name()
            )));
        }

        match partner {
            GpuPartner::Msi => {
                if MsiBlackwellController::is_blackwell_candidate(gpu)
                    && (catalog(gpu, msi::MSI_GPU_ADDR) == Some("ite9")
                        || msi_blackwell::lookup(pci_device(gpu), pci_subsystem_device(gpu))
                            .is_some())
                {
                    MsiBlackwellController::probe(bus, gpu)
                } else {
                    MsiController::probe(bus, gpu, experimental)
                }
            }
            GpuPartner::Asus => AsusController::probe_aura(bus, gpu, experimental),
            GpuPartner::Evga => EvgaController::probe_v3(bus, gpu),
            GpuPartner::Palit | GpuPartner::Gainward | GpuPartner::Pny => {
                if partner == GpuPartner::Pny && PnyBlackwellController::is_blackwell_candidate(gpu)
                {
                    PnyBlackwellController::probe(bus, gpu)
                } else {
                    PalitPnyController::probe_palit(bus, gpu, partner)
                }
            }
            GpuPartner::Zotac => ZotacController::probe_v2(bus, gpu),
            GpuPartner::Gigabyte if experimental => {
                if let Some(ctrl) =
                    GigabyteController::probe_blackwell_readonly(&mut bus, gpu.index)?
                {
                    Ok(partner_driver(
                        bus,
                        gpu,
                        partner,
                        GpuProtocol::Gigabyte(ctrl),
                        "RGB Fusion GPU",
                    ))
                } else {
                    Err(DeviceError::Io(
                        "No compatible Gigabyte / AORUS LED controller".into(),
                    ))
                }
            }
            GpuPartner::Gigabyte | GpuPartner::Colorful | GpuPartner::Galax => {
                Err(DeviceError::Io(format!(
                    "{} protocol requires write-before-read handshake or experimental probe",
                    partner.name()
                )))
            }
            GpuPartner::Nvidia => Err(DeviceError::Io(
                "NVIDIA card uses NVAPI ClientIllum path when supported".into(),
            )),
            GpuPartner::Sapphire | GpuPartner::PowerColor => Err(DeviceError::Io(format!(
                "{} card uses AMD ADL I2C path",
                partner.name()
            ))),
            GpuPartner::Unknown(subven) => Err(DeviceError::Io(format!(
                "unsupported subsystem vendor 0x{subven:04X}, no I2C access"
            ))),
        }
    }
}

impl<T: GpuI2cTransport> RgbDevice for GpuDriver<T> {
    fn hardware_capable(&self) -> bool {
        matches!(self.protocol, GpuProtocol::Msi(_))
            && self.descriptor.channels[0].default_led_count == 1
    }
    fn play_hardware(
        &mut self,
        scene: halo_core_types::HardwareScene,
    ) -> Result<bool, DeviceError> {
        let GpuProtocol::Msi(msi) = self.protocol else {
            return Err(DeviceError::Io("Unsupported GPU mode".into()));
        };
        if self.cadence.hardware == Some(scene) {
            return Ok(true);
        }
        if self.cadence.next.is_some_and(|t| t > Instant::now()) {
            return Ok(false);
        }
        self.cadence.next = Some(Instant::now() + self.frame_interval());
        self.cadence.sent = None;
        self.cadence.hardware = None;
        msi.animate(&mut self.bus, self.index, scene)?;
        self.cadence.hardware = Some(scene);
        Ok(true)
    }
    fn handoff_on_quit(
        &mut self,
        effect: &EffectSpec,
        primary: Color,
        secondary: Color,
        brightness: f32,
        speed: f32,
    ) -> Result<(), DeviceError> {
        let scene = halo_core_types::Handoff {
            effect: effect.clone(),
            primary,
            secondary,
            brightness,
            speed,
        };
        match &self.protocol {
            GpuProtocol::MsiBlackwell(bw) => {
                bw.handoff_on_quit(&mut self.bus, self.index, &mut self.cadence, &scene)
            }
            GpuProtocol::Msi(msi) => {
                msi.handoff_on_quit(&mut self.bus, self.index, &mut self.cadence, &scene)
            }
            _ => Ok(()),
        }
    }

    fn physical_positions(&self) -> &[Point2D] {
        &self.positions
    }

    fn reported_led_count(&self, info: &ChannelInfo) -> Option<usize> {
        Some(info.default_led_count)
    }

    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn write_channel(&mut self, i: usize, leds: &[Color]) -> Result<(), DeviceError> {
        loop {
            if self.submit(i, leds, Instant::now())? {
                return Ok(());
            }
            if let Some(next) = self.cadence.next {
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        }
    }

    fn try_write_channel(&mut self, i: usize, leds: &[Color]) -> Result<bool, DeviceError> {
        self.submit(i, leds, Instant::now())
    }
}

impl<T: GpuI2cTransport> GpuDriver<T> {
    fn frame_interval(&self) -> Duration {
        match &self.protocol {
            GpuProtocol::MsiBlackwell(bw) => bw.frame_interval(),
            GpuProtocol::PnyBlackwell(pb) => pb.frame_interval(),
            GpuProtocol::Msi(msi) => msi.frame_interval(),
            _ => FRAME_INTERVAL,
        }
    }

    fn submit(&mut self, i: usize, leds: &[Color], now: Instant) -> Result<bool, DeviceError> {
        if i != 0 {
            return Err(DeviceError::InvalidChannel(i));
        }
        let expected = self.descriptor.channels[0].default_led_count;
        if leds.len() != expected {
            return Err(DeviceError::Io(format!(
                "Expected {expected} GPU color(s), got {}",
                leds.len()
            )));
        }
        if self.cadence.sent.as_deref() == Some(leds) {
            return Ok(true);
        }
        if self.cadence.next.is_some_and(|deadline| now < deadline) {
            return Ok(false);
        }
        if self.cadence.last_failure.is_some_and(|failed_at| {
            now.saturating_duration_since(failed_at) >= Duration::from_secs(2)
        }) {
            self.cadence.failures = 0;
        }
        self.cadence.next = Some(now + self.frame_interval());
        self.cadence.hardware = None;
        match self.transmit(i, leds) {
            Ok(()) => {
                self.cadence.sent = Some(leds.to_vec());
                self.cadence.failures = 0;
                self.cadence.last_failure = None;
                Ok(true)
            }
            Err(e @ DeviceError::TransientIo(_)) => {
                // A partial frame invalidates the cached colors so the next attempt re-sends setup.
                self.cadence.sent = None;
                self.cadence.failures = self.cadence.failures.saturating_add(1);
                self.cadence.last_failure = Some(now);
                if self.cadence.failures >= MAX_ATTEMPTS {
                    Err(e)
                } else {
                    Ok(false)
                }
            }
            Err(e) => {
                self.cadence.sent = None;
                Err(e)
            }
        }
    }

    fn transmit(&mut self, i: usize, leds: &[Color]) -> Result<(), DeviceError> {
        if i != 0 {
            return Err(DeviceError::InvalidChannel(i));
        }
        let expected = self.descriptor.channels[0].default_led_count;
        if leds.len() != expected || leds.is_empty() {
            return Err(DeviceError::Io(format!(
                "Expected {expected} GPU LED color(s), got {}",
                leds.len()
            )));
        }
        let setup = self.cadence.sent.is_none();
        let color = leds[0];
        match &mut self.protocol {
            GpuProtocol::MsiBlackwell(bw) => bw.apply_leds(&mut self.bus, self.index, leds, setup),
            GpuProtocol::PnyBlackwell(pb) => pb.apply_leds(&mut self.bus, self.index, leds),
            GpuProtocol::Msi(msi) => msi.apply_color(&mut self.bus, self.index, color, setup),
            GpuProtocol::Asus(ctrl) => ctrl.apply_color(&mut self.bus, self.index, color, setup),
            GpuProtocol::Gigabyte(ctrl) => {
                ctrl.apply_color(&mut self.bus, self.index, color, setup)
            }
            GpuProtocol::Evga(ctrl) => ctrl.apply_color(&mut self.bus, self.index, color, setup),
            GpuProtocol::Zotac(ctrl) => ctrl.apply_color(&mut self.bus, self.index, color),
            GpuProtocol::PalitPny(ctrl) => {
                ctrl.apply_color(&mut self.bus, self.index, color, setup)
            }
        }
    }
}

pub fn detect_with<T: GpuI2cTransport + Clone + 'static>(
    bus: &T,
    gpus: &[DetectedNvidiaGpu],
    log: &mut Vec<String>,
) -> Vec<Box<dyn RgbDevice>> {
    detect_policy(bus, gpus, log, true)
}

fn detect_policy<T: GpuI2cTransport + Clone + 'static>(
    bus: &T,
    gpus: &[DetectedNvidiaGpu],
    log: &mut Vec<String>,
    experimental: bool,
) -> Vec<Box<dyn RgbDevice>> {
    let mut devices: Vec<Box<dyn RgbDevice>> = Vec::new();
    for g in gpus {
        let id = format_pci_id(g);
        match GpuDriver::probe_configured(bus.clone(), g, experimental) {
            Ok(d) => {
                let desc = d.descriptor();
                let label = if desc.model.starts_with(desc.vendor.as_str()) {
                    desc.model.clone()
                } else {
                    format!("{} {}", desc.vendor, desc.model)
                };
                log.push(format!("{id} qualified: {label}"));
                devices.push(Box::new(d));
            }
            Err(e) => {
                log.push(format!("{id} - {e}"));
            }
        }
    }
    devices
}

pub fn detect(log: &mut Vec<String>) -> Vec<Box<dyn RgbDevice>> {
    detect_configured(log, true, &[])
}

/// A graphics card plugin file for this card. Each protocol only applies to its own brand.
fn gpu_plugin<'a>(
    plugins: &'a [crate::plugin_loader::DevicePluginManifest],
    gpu: &DetectedNvidiaGpu,
) -> Option<&'a crate::plugin_loader::DevicePluginManifest> {
    use crate::plugin_loader::PluginProtocol;
    if pci_vendor(gpu) != NVIDIA_VENDOR_ID {
        return None;
    }
    let (dev, subven, subdev) = (
        pci_device(gpu),
        pci_subsystem_vendor(gpu),
        pci_subsystem_device(gpu),
    );
    plugins.iter().find(|p| match p.protocol {
        PluginProtocol::MsiBlackwell => {
            subven == 0x1462 && p.matches_pci(&p.protocol, dev, subven, subdev)
        }
        PluginProtocol::PnyBlackwell => {
            subven == 0x196e && p.matches_pci(&p.protocol, dev, subven, subdev)
        }
        _ => false,
    })
}

impl<T: GpuI2cTransport + Clone> GpuDriver<T> {
    fn probe_plugin(
        bus: T,
        gpu: &DetectedNvidiaGpu,
        p: &crate::plugin_loader::DevicePluginManifest,
    ) -> Result<Self, DeviceError> {
        use crate::plugin_loader::PluginProtocol;
        match p.protocol {
            PluginProtocol::MsiBlackwell => MsiBlackwellController::probe_plugin(bus, gpu, p),
            PluginProtocol::PnyBlackwell => PnyBlackwellController::probe_plugin(bus, gpu, p),
            _ => Err(DeviceError::Io("Not a graphics card plugin".into())),
        }
    }
}

#[cfg(windows)]
pub fn detect_configured(
    log: &mut Vec<String>,
    experimental: bool,
    plugins: &[crate::plugin_loader::DevicePluginManifest],
) -> Vec<Box<dyn RgbDevice>> {
    use halo_bus_nvapi::{AmdSession, Session};
    let mut devices: Vec<Box<dyn RgbDevice>> = Vec::new();
    match Session::open() {
        Ok(s) => {
            if s.gpus.is_empty() {
                log.push("NVAPI returned no physical GPUs".into());
            }
            for g in &s.gpus {
                let id = format_pci_id(g);
                if let Some(p) = gpu_plugin(plugins, g).filter(|_| experimental) {
                    match GpuDriver::probe_plugin(s.clone(), g, p) {
                        Ok(d) => {
                            log.push(format!("{id} qualified from plugin file: {}", p.name));
                            devices.push(Box::new(d));
                            continue;
                        }
                        Err(e) => log.push(format!("{id} plugin {} - {e}", p.name)),
                    }
                }
                match GpuDriver::probe_configured(s.clone(), g, experimental) {
                    Ok(d) => {
                        let desc = d.descriptor();
                        let label = if desc.model.starts_with(desc.vendor.as_str()) {
                            desc.model.clone()
                        } else {
                            format!("{} {}", desc.vendor, desc.model)
                        };
                        log.push(format!("{id} qualified: {label}"));
                        devices.push(Box::new(d));
                    }
                    Err(e) => {
                        if let Some(fe) = nvidia_illum::probe(s.clone(), g) {
                            let desc = fe.descriptor();
                            let label = if desc.model.starts_with(desc.vendor.as_str()) {
                                desc.model.clone()
                            } else {
                                format!("{} {}", desc.vendor, desc.model)
                            };
                            log.push(format!("{id} qualified: {label}"));
                            devices.push(fe);
                        } else {
                            log.push(format!("{id} - {e}"));
                        }
                    }
                }
            }
        }
        Err(e) => {
            log.push(format!("NVAPI: {e}"));
        }
    }
    match AmdSession::open() {
        Ok(amd) => {
            log.push(format!("AMD ADL: {} adapters", amd.gpus.len()));
            amd::detect_amd_gpus(&amd, log, &mut devices)
        }
        Err(err) => log.push(format!("AMD ADL: {err:?}")),
    }
    devices
}

#[cfg(not(windows))]
pub fn detect_configured(
    _: &mut Vec<String>,
    _: bool,
    _: &[crate::plugin_loader::DevicePluginManifest],
) -> Vec<Box<dyn RgbDevice>> {
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Clone, Default)]
    struct MockBus {
        reads: HashMap<(u8, Vec<u8>), Vec<u8>>,
        events: Vec<(u8, Vec<u8>, Option<Vec<u8>>)>,
        nacks: u8,
        read_nacks: u8,
        unstable: bool,
    }

    impl GpuI2cTransport for MockBus {
        fn i2c_read(
            &mut self,
            _gpu_index: usize,
            addr: u8,
            reg: &[u8],
            out: &mut [u8],
        ) -> Result<(), NvApiError> {
            self.events.push((addr, reg.to_vec(), None));
            if self.read_nacks > 0 {
                self.read_nacks -= 1;
                return Err(NvApiError::Status(-1));
            }
            let Some(bytes) = self.reads.get(&(addr, reg.to_vec())) else {
                return Err(NvApiError::Status(-1));
            };
            let n = out.len().min(bytes.len());
            out[..n].copy_from_slice(&bytes[..n]);
            if self.unstable && self.events.len() == 4 {
                out[0] += 1;
            }
            Ok(())
        }

        fn i2c_write(
            &mut self,
            _gpu_index: usize,
            addr: u8,
            reg: &[u8],
            data: &[u8],
        ) -> Result<(), NvApiError> {
            self.events.push((addr, reg.to_vec(), Some(data.to_vec())));
            if self.nacks > 0 {
                self.nacks -= 1;
                return Err(NvApiError::Status(-1));
            }
            Ok(())
        }
    }

    fn gpu(device_id: u32, subsys_id: u32) -> DetectedNvidiaGpu {
        DetectedNvidiaGpu {
            index: 0,
            pci_device_id: device_id,
            pci_subsystem_id: subsys_id,
            vendor_name: "NVIDIA".into(),
        }
    }

    #[test]
    fn subsystem_vendor_dispatch_covers_all_seven_partners() {
        assert_eq!(GpuPartner::from_subsystem_vendor(0x1462), GpuPartner::Msi);
        assert_eq!(GpuPartner::from_subsystem_vendor(0x1043), GpuPartner::Asus);
        assert_eq!(
            GpuPartner::from_subsystem_vendor(0x1458),
            GpuPartner::Gigabyte
        );
        assert_eq!(
            GpuPartner::from_subsystem_vendor(0x7377),
            GpuPartner::Colorful
        );
        assert_eq!(GpuPartner::from_subsystem_vendor(0x3842), GpuPartner::Evga);
        assert_eq!(GpuPartner::from_subsystem_vendor(0x19da), GpuPartner::Zotac);
        assert_eq!(GpuPartner::from_subsystem_vendor(0x1569), GpuPartner::Palit);
        assert_eq!(
            GpuPartner::from_subsystem_vendor(0x10b0),
            GpuPartner::Gainward
        );
        assert_eq!(GpuPartner::from_subsystem_vendor(0x196e), GpuPartner::Pny);
        assert_eq!(
            GpuPartner::from_subsystem_vendor(0x9999),
            GpuPartner::Unknown(0x9999)
        );
    }

    #[test]
    fn refuses_blind_writes_on_failed_probes_and_unverified_partners() {
        for (subven, name) in [
            (0x1458, "Gigabyte"),
            (0x7377, "Colorful"),
            (0x9999, "unsupported"),
            (0x1043, "ASUS"),
            (0x3842, "EVGA"),
            (0x1569, "Palit"),
            (0x19da, "Zotac"),
        ] {
            let mut bus = MockBus::default();
            for addr in [0x08u8, 0x29, 0x2a, 0x2d, 0x49, 0x68] {
                bus.reads.insert((addr, vec![]), vec![0xff; 20]);
                for reg in [0x00u8, 0x07, 0x20, 0x21, 0x22, 0x36, 0x60, 0xb1, 0xc0, 0xe0] {
                    bus.reads.insert((addr, vec![reg]), vec![0xff; 10]);
                }
            }
            let mut log = Vec::new();
            let found = detect_with(
                &bus,
                &[gpu(0x221610de, (0x1234 << 16) | subven as u32)],
                &mut log,
            );
            assert!(
                found.is_empty(),
                "{name} should not qualify on floating bus"
            );
            assert!(
                bus.events.iter().all(|(_, _, w)| w.is_none()),
                "{name} issued writes during failed probe"
            );
            assert!(log[0].contains("PCI 10DE:2216 subsystem"));
            assert!(log[0].contains(&format!("{subven:04X}:1234")));
        }
    }

    #[test]
    fn asus_evga_palit_and_zotac_probes_verify_before_writing() {
        let mut bus = MockBus::default();
        bus.reads.insert((0x29, vec![0x20]), vec![0x15]);
        bus.reads.insert((0x29, vec![0x21]), vec![0x89]);
        let mut dev = GpuDriver::probe(bus, &gpu(0x1c8110de, 0x85d81043)).unwrap();
        assert_eq!(dev.descriptor().vendor, "ASUS");
        assert_eq!(dev.descriptor().model, "ROG / Aura GPU");
        dev.write_channel(0, &[Color::new(10, 20, 30)]).unwrap();
        assert_eq!(
            &dev.bus.events[2..],
            &[
                (0x29, vec![0x07], Some(vec![0x01])),
                (0x29, vec![0x04], Some(vec![10])),
                (0x29, vec![0x05], Some(vec![20])),
                (0x29, vec![0x06], Some(vec![30])),
            ]
        );

        let mut bus = MockBus::default();
        bus.reads.insert((0x2d, vec![0xb1]), vec![0, 0, 0, 0, 1, 2]);
        bus.reads
            .insert((0x2d, vec![0xc0]), vec![9, 1, 1, 0, 0, 12, 8, 0, 0, 0]);
        let mut dev = GpuDriver::probe(bus, &gpu(0x220610de, 0x38973842)).unwrap();
        assert_eq!(dev.descriptor().vendor, "EVGA");
        dev.write_channel(0, &[Color::new(1, 2, 3)]).unwrap();
        assert_eq!(
            dev.bus.events[2],
            (0x2d, vec![0xb2], Some(vec![0x04, 0xc6, 0xeb, 0xea, 0x15]))
        );

        let mut bus = MockBus::default();
        for (i, &b) in b"PALIT".iter().enumerate() {
            bus.reads.insert((0x08, vec![0x07 + i as u8]), vec![b]);
        }
        let mut dev = GpuDriver::probe(bus, &gpu(0x1b8010de, 0x1b8010b0)).unwrap();
        dev.write_channel(0, &[Color::new(4, 5, 6)]).unwrap();
        assert_eq!(dev.bus.events.last().unwrap().2, Some(vec![0xff]));

        let mut bus = MockBus::default();
        bus.reads.insert(
            (0x49, vec![]),
            vec![
                1, 0, 0, 0, 1, 0, 0, 255, 0, 0, 0, 255, 0, 0, 1, 0, 0, 0, 0, 0,
            ],
        );
        let mut dev = GpuDriver::probe(bus, &gpu(0x248810de, 0x861719da)).unwrap();
        dev.write_channel(0, &[Color::new(7, 8, 9)]).unwrap();
        assert_eq!(dev.bus.events.last().unwrap().0, 0x49);
    }

    #[test]
    fn read_only_qualification_before_volatile_static_frame() {
        let suprim = gpu(0x221610de, 0x38971462);
        for mode in [0x00, 0x42, 0x77, 0xff] {
            let mut bus = MockBus::default();
            bus.reads.insert((0x68, vec![0x22]), vec![mode]);
            bus.reads.insert((0x68, vec![0x36]), vec![100]);
            bus.reads.insert((0x68, vec![0x38]), vec![4]);
            let d = GpuDriver::probe(bus, &suprim).unwrap();
            assert_eq!(
                d.bus.events,
                [0x36, 0x38, 0x36, 0x38].map(|r| (0x68, vec![r], None))
            );
            if mode != 0x42 {
                continue;
            }
            let mut d = d;
            d.write_channel(0, &[Color::new(9, 7, 5)]).unwrap();
            assert_eq!(
                &d.bus.events[4..],
                &[
                    (0x68, vec![0x26], Some(vec![0])),
                    (0x68, vec![0x30], Some(vec![9])),
                    (0x68, vec![0x31], Some(vec![7])),
                    (0x68, vec![0x32], Some(vec![5])),
                    (0x68, vec![0x27], Some(vec![9])),
                    (0x68, vec![0x28], Some(vec![7])),
                    (0x68, vec![0x29], Some(vec![5])),
                    (0x68, vec![0x2a], Some(vec![9])),
                    (0x68, vec![0x2b], Some(vec![7])),
                    (0x68, vec![0x2c], Some(vec![5])),
                    (0x68, vec![0x36], Some(vec![100])),
                    (0x68, vec![0x38], Some(vec![2])),
                    (0x68, vec![0x22], Some(vec![0x13])),
                ]
            );
            assert!(
                !d.bus
                    .events
                    .iter()
                    .any(|(_, reg, w)| *reg == vec![0x3f] && w.is_some()),
                "static frames must never touch the flash-commit register"
            );
        }
    }

    #[test]
    fn quit_is_volatile_and_only_changes_supported_modes() {
        let mut bus = MockBus::default();
        bus.reads.insert((0x68, vec![0x36]), vec![100]);
        bus.reads.insert((0x68, vec![0x38]), vec![2]);
        let mut d = GpuDriver::probe(bus, &gpu(0x221610de, 0x38971462)).unwrap();
        let c = Color::new(4, 7, 9);
        d.handoff_on_quit(
            &EffectSpec::CustomLeds {
                per_led_colors: vec![c],
                animation: Default::default(),
                motion: Default::default(),
                speed: 1.0,
                sensitivity: 1.0,
            },
            c,
            c,
            1.,
            1.,
        )
        .unwrap();
        assert_eq!(d.bus.events.len(), 4);
        d.bus.nacks = 1;
        d.handoff_on_quit(
            &EffectSpec::RainbowCycle {
                speed: 1.,
                palette: None,
            },
            c,
            c,
            0.6,
            1.,
        )
        .unwrap();
        assert_eq!(
            d.bus.events.last(),
            Some(&(0x68, vec![0x22], Some(vec![8])))
        );
        d.handoff_on_quit(
            &EffectSpec::BreathingHalo {
                primary: c,
                secondary: c,
                speed: 1.,
                brightness: 1.,
                dual_color: false,
            },
            c,
            c,
            1.,
            1.,
        )
        .unwrap();
        assert_eq!(
            d.bus.events.last(),
            Some(&(0x68, vec![0x22], Some(vec![4])))
        );
        assert!(d.bus.events.iter().all(|(_, r, _)| r != &[0x3f]));
    }

    #[test]
    fn suprim_retries_transient_reads_without_writes() {
        let mut bus = MockBus::default();
        bus.reads.insert((0x68, vec![0x38]), vec![2]);
        bus.reads.insert((0x68, vec![0x36]), vec![100]);
        bus.read_nacks = 1;
        let mut driver = GpuDriver::probe(bus, &gpu(0x221610de, 0x38971462)).unwrap();
        assert_eq!(driver.bus.events.len(), 5);
        driver.bus.read_nacks = MAX_ATTEMPTS;
        let err = read_reg(&mut driver.bus, 0, 0x68, 0x36).unwrap_err();
        assert!(err.to_string().contains("0x36"));
        assert_eq!(driver.bus.events.len(), 5 + usize::from(MAX_ATTEMPTS));
        assert!(driver.bus.events.iter().all(|(_, _, w)| w.is_none()));
    }

    #[test]
    fn msi_hardware_uses_unscaled_palette_and_never_saves() {
        use halo_core_types::{HardwareMode::*, HardwareScene};
        for ite9 in [false, true] {
            for (mode, id) in [
                (Rainbow, 8),
                (Gradient, 9),
                (Whirling, 15),
                (Breathing, 4),
                (Stacking, 13),
            ] {
                let mut bus = MockBus::default();
                let m = msi::MsiController { addr: 0x68, ite9 };
                m.animate(
                    &mut bus,
                    0,
                    HardwareScene {
                        mode,
                        primary: Color::new(240, 100, 10),
                        secondary: Color::WHITE,
                        brightness: 0.4,
                        speed: 1.,
                    },
                )
                .unwrap();
                assert!(bus.events.iter().all(|(_, r, _)| r != &[0x3f]));
                for (reg, value) in [(0x30, 240), (0x36, 40), (0x22, id)] {
                    assert!(bus.events.contains(&(0x68, vec![reg], Some(vec![value]))));
                }
                bus.events.clear();
                m.apply_color(&mut bus, 0, Color::new(60, 30, 10), true)
                    .unwrap();
                assert!(bus.events.contains(&(0x68, vec![0x36], Some(vec![100]))));
            }
        }
    }
    #[test]
    fn paced_suprim_recovers_on_next_tick_and_deduplicates() {
        let mut bus = MockBus::default();
        bus.reads.insert((0x68, vec![0x38]), vec![2]);
        bus.reads.insert((0x68, vec![0x36]), vec![100]);
        let mut d = GpuDriver::probe(bus, &gpu(0x221610de, 0x38971462)).unwrap();
        let start = Instant::now();
        d.bus.nacks = 1;
        assert!(!d.submit(0, &[Color::WHITE], start).unwrap());
        assert!(!d
            .submit(0, &[Color::BLACK], start + Duration::from_millis(59))
            .unwrap());
        assert_eq!(d.bus.events.len(), 5);
        assert!(d
            .submit(0, &[Color::BLACK], start + FRAME_INTERVAL)
            .unwrap());
        let count = d.bus.events.len();
        assert!(d
            .submit(0, &[Color::BLACK], start + FRAME_INTERVAL * 2)
            .unwrap());
        assert_eq!(d.bus.events.len(), count);
        d.bus.nacks = 5;
        for n in 2..6 {
            assert!(!d
                .submit(0, &[Color::WHITE], start + FRAME_INTERVAL * n)
                .unwrap());
        }
        assert!(d
            .submit(0, &[Color::WHITE], start + FRAME_INTERVAL * 6)
            .unwrap_err()
            .to_string()
            .contains("0x26"));
    }

    #[test]
    fn evga_turing_never_commits_the_profile() {
        let mut bus = MockBus::default();
        bus.reads.insert((0x49, vec![0x60]), vec![1]);
        let mut d = GpuDriver::probe(bus, &gpu(0x1e0410de, 0x22813842)).unwrap();
        d.write_channel(0, &[Color::new(24, 33, 49)]).unwrap();
        assert!(d
            .bus
            .events
            .iter()
            .any(|(_, r, w)| r == &[0x6c] && w.as_deref() == Some(&[24][..])));
        assert!(d
            .bus
            .events
            .iter()
            .all(|(_, r, _)| r != &[0x1f] && r != &[0x23]));
    }

    #[test]
    fn gigabyte_fallback_requires_a_controller_reply() {
        let mut bus = MockBus::default();
        bus.reads.insert((0x75, vec![]), vec![1, 2, 1, 0]);
        let card = gpu(0x2f0410de, 0xaaaa1458);
        assert!(GpuDriver::probe_configured(bus.clone(), &card, false).is_err());
        let d = GpuDriver::probe(bus, &card).unwrap();
        assert!(d.bus.events.iter().all(|(_, _, w)| w.is_none()));
    }

    #[test]
    fn msi_fallback_checks_mode_and_can_be_disabled() {
        let mut bus = MockBus::default();
        for (reg, v) in [(0x36, 80), (0x38, 2), (0x22, 0x13)] {
            bus.reads.insert((0x68, vec![reg]), vec![v]);
        }
        let card = gpu(0x2f0410de, 0xaaaa1462);
        assert!(GpuDriver::probe_configured(bus.clone(), &card, false).is_err());
        let mut driver = GpuDriver::probe(bus, &card).unwrap();
        assert!(matches!(
            driver.protocol,
            GpuProtocol::Msi(MsiController { ite9: true, .. })
        ));
        driver.write_channel(0, &[Color::WHITE]).unwrap();
        assert!(driver.bus.events.iter().all(|(_, reg, _)| reg != &[0x3f]));
    }

    #[test]
    fn msi_probe_rejects_unstable_or_invalid_telemetry_and_unknown_pci() {
        for (brightness, speed, unstable, subsystem) in [
            (101, 2, false, 0x38971462),
            (100, 5, false, 0x38971462),
            (100, 2, true, 0x38971462),
            (100, 2, false, 0xabcd1462),
        ] {
            let mut bus = MockBus {
                unstable,
                ..Default::default()
            };
            bus.reads.insert((0x68, vec![0x36]), vec![brightness]);
            bus.reads.insert((0x68, vec![0x38]), vec![speed]);
            assert!(GpuDriver::probe(bus, &gpu(0x221610de, subsystem)).is_err());
        }

        let mut bus = MockBus::default();
        bus.reads.insert((0x68, vec![0x38]), vec![0]);
        bus.reads.insert((0x68, vec![0x36]), vec![0]);
        let mut d = GpuDriver::probe(bus, &gpu(0x221610de, 0x38971462)).unwrap();
        d.write_channel(0, &[Color::new(1, 2, 3)]).unwrap();
        assert!(d
            .bus
            .events
            .iter()
            .any(|(_, reg, w)| *reg == vec![0x36] && w.as_deref() == Some(&[100u8][..])));
    }

    #[test]
    fn rtx_5070_gaming_trio_uses_blackwell_6led_layout_and_block_protocol() {
        let mut bus = MockBus::default();
        bus.reads.insert((0x68, vec![0x06]), vec![0x00]);
        bus.unstable = true;
        bus.read_nacks = 1;
        let card = gpu(0x2f0410de, 0x53221462);
        let mut d = GpuDriver::probe_configured(bus, &card, false).unwrap();
        assert_eq!(d.descriptor().vendor, "MSI");
        assert_eq!(d.descriptor().model, "MSI GeForce RTX 5070 Gaming Trio");
        assert_eq!(
            d.descriptor().default_sync_mode,
            DeviceSyncMode::FullDynamic
        );
        assert_eq!(d.descriptor().channels[0].default_led_count, 6);
        assert_eq!(d.reported_led_count(&d.descriptor().channels[0]), Some(6));
        assert_eq!(d.physical_positions().len(), 6);
        assert!(matches!(
            d.protocol,
            GpuProtocol::MsiBlackwell(MsiBlackwellController {
                addr: 0x68,
                layout: msi_blackwell::BlackwellLayout::GamingTrio,
                custom: None,
            })
        ));

        let leds = [
            Color::new(255, 118, 192),
            Color::new(210, 120, 224),
            Color::new(175, 122, 255),
            Color::new(105, 202, 255),
            Color::new(180, 215, 190),
            Color::new(255, 228, 128),
        ];
        d.write_channel(0, &leds).unwrap();
        assert!(d
            .bus
            .events
            .iter()
            .any(|(_, reg, w)| reg == &[0x46] && w.as_deref() == Some(&[0x01u8][..])));
        assert!(d
            .bus
            .events
            .iter()
            .any(|(_, reg, w)| reg == &[0x06] && w.as_deref() == Some(&[0x00u8][..])));
        assert!(d
            .bus
            .events
            .iter()
            .any(|(_, reg, w)| reg == &[0x20] && w.as_deref() == Some(&[0x00u8][..])));
        let blk = d
            .bus
            .events
            .iter()
            .find(|(_, reg, w)| reg == &[0x04] && w.is_some())
            .and_then(|(_, _, w)| w.as_deref())
            .expect("reg 0x04 block write");
        assert_eq!(blk.len(), 31);
        assert_eq!(blk[0], 0x01);
        assert_eq!(&blk[1..6], &[0, 255, 118, 192, 0x01]);
        assert_eq!(&blk[26..31], &[5, 255, 228, 128, 0x01]);
        assert!(d.bus.events.iter().all(|(_, reg, _)| reg != &[0x3f]));
    }

    #[test]
    fn msi_blackwell_vanguard_maps_wire_indices_in_signalrgb_order() {
        let mut bus = MockBus::default();
        bus.reads.insert((0x68, vec![0x06]), vec![0x00]);
        let card = gpu(0x2f0410de, 0x53211462);
        let d = GpuDriver::probe(bus, &card).unwrap();
        assert_eq!(d.descriptor().channels[0].default_led_count, 23);
        let GpuProtocol::MsiBlackwell(bw) = d.protocol else {
            panic!("expected MsiBlackwell");
        };
        let mut leds = vec![Color::BLACK; 23];
        leds[8] = Color::new(11, 22, 33); // wire index 11
        let pkt = bw.led_packet(&leds);
        assert_eq!(pkt.len(), 1 + 23 * 5);
        assert_eq!(&pkt[1 + 11 * 5..1 + 11 * 5 + 5], &[11, 11, 22, 33, 0x01]);
    }

    #[test]
    fn pny_blackwell_splits_arrow_and_fan_strands_with_41_leds() {
        let mut bus = MockBus::default();
        bus.reads.insert((0x60, vec![0x82]), vec![0x01]);
        let card = gpu(0x2f0410de, 0x1439196e);
        let mut d = GpuDriver::probe(bus, &card).unwrap();
        assert_eq!(d.descriptor().vendor, "PNY");
        assert_eq!(d.descriptor().channels[0].default_led_count, 41);
        assert_eq!(d.physical_positions().len(), 41);
        let mut leds = vec![Color::BLACK; 41];
        leds[0] = Color::new(10, 20, 30); // wire idx 37 -> strand 0x04 local idx 20
        leds[9] = Color::new(40, 50, 60); // wire idx 9 -> strand 0x02 local idx 9
        d.write_channel(0, &leds).unwrap();
        assert!(d.bus.events.iter().any(|(a, r, w)| *a == 0x60
            && r == &[0x04]
            && w.as_deref() == Some(&[0x09, 0xff, 20, 0x00, 10, 20, 30][..])));
        assert!(d.bus.events.iter().any(|(a, r, w)| *a == 0x60
            && r == &[0x02]
            && w.as_deref() == Some(&[0x09, 0xff, 9, 0x00, 40, 50, 60][..])));
    }

    #[test]
    fn pny_lovelace_retains_three_zone_writes_without_blackwell_setup() {
        let board = gpu(0x268410de, 0x13ae196e);
        let mut driver = GpuDriver::probe(MockBus::default(), &board).unwrap();
        assert_eq!(driver.descriptor().vendor, "PNY");
        assert!(driver.bus.events.is_empty());
        driver.write_channel(0, &[Color::new(18, 52, 86)]).unwrap();
        let expected: Vec<_> = (0..3)
            .map(|led| (0x60, vec![2], Some(vec![6, 255, led, 0, 18, 52, 86])))
            .collect();
        assert_eq!(driver.bus.events, expected);
    }

    #[test]
    fn graphics_card_plugins_only_apply_to_their_brand_and_set_the_wiring() {
        let msi: crate::plugin_loader::DevicePluginManifest = serde_json::from_str(
            r#"{"name":"MSI RTX 5070 Test","protocol":"msi_blackwell","pci_device":"0x2f04","pci_subdevice":"0x5399","wire_indices":[3,0]}"#,
        )
        .unwrap();
        let pny: crate::plugin_loader::DevicePluginManifest = serde_json::from_str(
            r#"{"name":"PNY RTX 5070 Test","protocol":"pny_blackwell","pci_device":"0x2f04","pci_subdevice":"0x5399","wire_indices":[2,18]}"#,
        )
        .unwrap();
        let plugins = [msi, pny];
        let msi_card = gpu(0x2f0410de, 0x53991462);
        let pny_card = gpu(0x2f0410de, 0x5399196e);
        let other = gpu(0x2f0410de, 0x53991043);
        assert_eq!(
            gpu_plugin(&plugins, &msi_card).unwrap().name,
            "MSI RTX 5070 Test"
        );
        assert_eq!(
            gpu_plugin(&plugins, &pny_card).unwrap().name,
            "PNY RTX 5070 Test"
        );
        assert!(gpu_plugin(&plugins, &other).is_none());

        let mut bus = MockBus::default();
        bus.reads.insert((0x68, vec![0x06]), vec![0x00]);
        let d = GpuDriver::probe_plugin(bus, &msi_card, &plugins[0]).unwrap();
        assert_eq!(d.descriptor().model, "MSI RTX 5070 Test");
        assert_eq!(d.descriptor().channels[0].default_led_count, 2);
        let GpuProtocol::MsiBlackwell(bw) = &d.protocol else {
            panic!("expected MsiBlackwell");
        };
        let pkt = bw.led_packet(&[Color::new(1, 2, 3), Color::new(4, 5, 6)]);
        assert_eq!(pkt.len(), 1 + 4 * 5);
        assert_eq!(&pkt[1..6], &[0, 4, 5, 6, 1]);
        assert_eq!(&pkt[16..21], &[3, 1, 2, 3, 1]);

        let mut bus = MockBus::default();
        bus.reads.insert((0x60, vec![0x82]), vec![0x00]);
        let mut d = GpuDriver::probe_plugin(bus, &pny_card, &plugins[1]).unwrap();
        d.write_channel(0, &[Color::new(9, 9, 9), Color::new(7, 7, 7)])
            .unwrap();
        let writes: Vec<_> = d
            .bus
            .events
            .iter()
            .filter_map(|(_, r, w)| Some((r.clone(), w.clone()?)))
            .collect();
        assert!(writes.contains(&(vec![0x02], vec![0x09, 0xff, 2, 0, 9, 9, 9])));
        assert!(writes.contains(&(vec![0x04], vec![0x09, 0xff, 1, 0, 7, 7, 7])));
    }
}
