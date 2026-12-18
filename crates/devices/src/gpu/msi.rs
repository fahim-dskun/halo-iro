//! MSI Mystic Light V1 (`MSIGPUController`) and V2 / ITE9 (`MSIGPUv2Controller`) drivers.

use super::{
    catalog, format_pci_id, gpu_descriptor, is_msi_suprim, pci_device, pci_subsystem_device,
    pci_subsystem_vendor, read_reg, write_block_paced, write_reg, write_reg_paced, Cadence,
    GpuDriver, GpuProtocol, FRAME_INTERVAL, ITE9_FRAME_INTERVAL, MAX_ATTEMPTS, NVIDIA_VENDOR_ID,
};
use halo_bus_nvapi::{DetectedNvidiaGpu, GpuI2cTransport};
use halo_core_types::{Color, DeviceError, EffectSpec, RgbDevice};
use std::time::{Duration, Instant};

pub(super) const MSI_GPU_ADDR: u8 = 0x68;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct MsiController {
    pub(super) addr: u8,
    pub(super) ite9: bool,
}

impl MsiController {
    pub(super) fn probe<T: GpuI2cTransport>(
        mut bus: T,
        gpu: &DetectedNvidiaGpu,
        experimental: bool,
    ) -> Result<GpuDriver<T>, DeviceError> {
        let addr = MSI_GPU_ADDR;
        let suprim = is_msi_suprim(gpu);
        let cat = catalog(gpu, addr);
        let ite9 = match cat {
            Some("msi") => false,
            Some("ite9") => true,
            None if experimental => pci_device(gpu) >= 0x2600,
            _ => {
                return Err(DeviceError::Io(
                    "MSI revision has no verified register layout".into(),
                ))
            }
        };

        if ite9 && cat == Some("ite9") {
            // ITE9 (MSIGPUv2, e.g. RTX 40/50 Gaming Trio) does not reliably mirror
            // mode/brightness/color registers on I2C readback (OpenRGB RGBController_MSIGPUv2).
            // Verify 0x68 ACKs on NVAPI I2C port 1 without rejecting non-mirroring readback.
            let _ = read_reg(&mut bus, gpu.index, addr, 0x22)?;
        } else {
            // Original MSI v1 & unverified variants must expose plausible, stable telemetry.
            let mut sample = || -> Result<_, DeviceError> {
                let brightness = read_reg(&mut bus, gpu.index, addr, 0x36)?;
                let speed = read_reg(&mut bus, gpu.index, addr, 0x38)?;
                if brightness > 100 || speed > 4 {
                    return Err(DeviceError::Io(format!(
                        "Invalid Mystic Light brightness {brightness} or speed {speed}"
                    )));
                }
                Ok((brightness, speed))
            };
            let first = sample()?;
            std::thread::sleep(Duration::from_millis(10));
            let second = sample()?;
            if first != second {
                return Err(DeviceError::Io(format!(
                    "Unstable Mystic Light brightness/speed ({first:?} != {second:?}), writes disabled"
                )));
            }

            if cat.is_none()
                && (first == (0, 0) || read_reg(&mut bus, gpu.index, addr, 0x22)? > 0x1c)
            {
                return Err(DeviceError::Io(
                    "Unrecognized Mystic Light telemetry".into(),
                ));
            }
        }

        let (id, model) = if suprim {
            (
                format!("msi-suprim-{}", gpu.index),
                "RTX 3080 Suprim".to_string(),
            )
        } else {
            let model = crate::registry::gpu_model_name(
                NVIDIA_VENDOR_ID,
                pci_device(gpu),
                pci_subsystem_vendor(gpu),
                pci_subsystem_device(gpu),
                addr,
            )
            .unwrap_or("Mystic Light GPU");
            (format!("msi-gpu-{}", gpu.index), model.to_string())
        };

        Ok(GpuDriver {
            cadence: Cadence::default(),
            bus,
            index: gpu.index,
            positions: vec![],
            protocol: GpuProtocol::Msi(Self { addr, ite9 }),
            descriptor: gpu_descriptor(id, "MSI", &model, "Shroud & Side Bar"),
        })
    }

    pub(super) fn frame_interval(self) -> Duration {
        if self.ite9 {
            ITE9_FRAME_INTERVAL
        } else {
            FRAME_INTERVAL
        }
    }

    pub(super) fn apply_color<T: GpuI2cTransport>(
        self,
        bus: &mut T,
        index: usize,
        color: Color,
        setup: bool,
    ) -> Result<(), DeviceError> {
        // Ampere V1 uses direct register writes without the ITE9 idle latch.
        // Never commit to flash (register 0x3f) during live color updates.
        if !self.ite9 {
            if setup {
                write_reg(bus, index, self.addr, 0x26, 0)?;
            }
            for &base in &[0x30u8, 0x27, 0x2a] {
                for (reg, v) in [(base, color.r), (base + 1, color.g), (base + 2, color.b)] {
                    write_reg(bus, index, self.addr, reg, v)?;
                }
            }
            if setup {
                write_reg(bus, index, self.addr, 0x36, 100)?;
                write_reg(bus, index, self.addr, 0x38, 2)?;
            }
            return write_reg(bus, index, self.addr, 0x22, 0x13);
        }

        // OpenRGB MSIGPUv2 (ITE9):
        // - Switch CONTROL (0x46) = 0x01 (NON_RGBMODE) on setup so custom colors apply even after
        //   rainbow/flowing hardware effects.
        // - Latch UNKNOWN (0x2e) = 0x00 and MODE (0x22) = 0x1c (IDLE).
        // - Write both SetRGB1 (0x30..0x32, RGB) and SetRGB1V2..3V2 (0x27..0x29, 3-byte [B, G, R]
        //   blocks) so single-zone and multi-zone Gaming Trio / Suprim V2 boards both update.
        // - Set BRIGHTNESS (0x36) = 100, SPEED (0x38) = 2, and MODE (0x22) = 0x13 (STATIC).
        if setup {
            write_reg_paced(bus, index, self.addr, 0x46, 0x01)?;
        }
        write_reg_paced(bus, index, self.addr, 0x2e, 0x00)?;
        write_reg_paced(bus, index, self.addr, 0x22, 0x1c)?;
        for (reg, v) in [(0x30u8, color.r), (0x31, color.g), (0x32, color.b)] {
            write_reg_paced(bus, index, self.addr, reg, v)?;
        }
        let bgr = [color.b, color.g, color.r];
        for reg in [0x27u8, 0x28, 0x29] {
            write_block_paced(bus, index, self.addr, reg, &bgr)?;
        }
        write_reg_paced(bus, index, self.addr, 0x36, 100)?;
        if setup {
            write_reg_paced(bus, index, self.addr, 0x38, 0x02)?;
        }
        write_reg_paced(bus, index, self.addr, 0x22, 0x13)
    }

    // Both generations use volatile mode 0x09 (Flowing) for a moving gradient.
    pub(super) fn animate<T: GpuI2cTransport>(
        self,
        bus: &mut T,
        index: usize,
        s: halo_core_types::HardwareScene,
    ) -> Result<(), DeviceError> {
        use halo_core_types::HardwareMode::*;
        let mode = match s.mode {
            Rainbow => 8,
            Gradient => 9,
            Whirling => 15,
            Breathing => 4,
            Stacking => 13,
        };
        let a = s.primary;
        let b = s.secondary;
        if self.ite9 {
            for (r, v) in [(0x46, u8::from(mode != 8)), (0x2e, 0), (0x22, 0x1c)] {
                write_reg_paced(bus, index, self.addr, r, v)?
            }
            for (r, c) in [(0x27, a), (0x28, b), (0x29, a.lerp(b, 0.5))] {
                write_block_paced(bus, index, self.addr, r, &[c.b, c.g, c.r])?
            }
        } else {
            write_reg(bus, index, self.addr, 0x26, 0)?;
            for (base, c) in [(0x27, b), (0x2a, a.lerp(b, 0.5))] {
                for (i, value) in [c.r, c.g, c.b].into_iter().enumerate() {
                    write_reg(bus, index, self.addr, base + i as u8, value)?
                }
            }
        }
        let level = (s.brightness.clamp(0., 1.) * 5.).round().max(1.) as u8 * 20;
        let speed = if s.speed < 0.75 {
            4
        } else if s.speed > 1.5 {
            1
        } else {
            2
        };
        for (r, v) in [
            (0x30, a.r),
            (0x31, a.g),
            (0x32, a.b),
            (0x36, level),
            (0x38, speed),
            (0x22, mode),
        ] {
            write_reg_paced(bus, index, self.addr, r, v)?
        }
        Ok(())
    }
    pub(super) fn handoff_on_quit<T: GpuI2cTransport>(
        self,
        bus: &mut T,
        index: usize,
        cadence: &mut Cadence,
        scene: &halo_core_types::Handoff,
    ) -> Result<(), DeviceError> {
        let mode = match scene.effect {
            EffectSpec::BreathingHalo { .. } => 0x04,
            EffectSpec::HaloIro { .. }
            | EffectSpec::HaloIroV2 { .. }
            | EffectSpec::PastelDiffusion { .. } => {
                if self.ite9 {
                    0x09 // Flowing on ITE9
                } else {
                    0x08
                }
            }
            EffectSpec::SpectrumWave { .. } | EffectSpec::RainbowCycle { .. } => 0x08,
            _ => return Ok(()),
        };
        if scene.brightness <= 0. {
            return Ok(());
        }
        let level = (scene.brightness.clamp(0., 1.) * 5.).round().max(1.) as u8 * 20;
        let rate = if scene.speed < 0.75 {
            4
        } else if scene.speed > 1.5 {
            1
        } else {
            2
        };
        // Volatile hardware-effect transition on quit; deliberately never writes 0x3f.
        for attempt in 1..=MAX_ATTEMPTS {
            if let Some(deadline) = cadence.next {
                std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
            }
            cadence.next = Some(Instant::now() + FRAME_INTERVAL);
            let result = (|| {
                if self.ite9 {
                    if mode == 8 {
                        let reverse =
                            matches!(scene.effect, EffectSpec::SpectrumWave { reverse: true, .. });
                        write_reg(bus, index, self.addr, 0x46, if reverse { 2 } else { 0 })?;
                    }
                    write_reg(bus, index, self.addr, 0x2e, 0)?;
                    write_reg(bus, index, self.addr, 0x22, 0x1c)?;
                    if mode == 4 {
                        let other = if matches!(
                            scene.effect,
                            EffectSpec::BreathingHalo {
                                dual_color: true,
                                ..
                            }
                        ) {
                            scene.secondary
                        } else {
                            scene.primary
                        };
                        for (reg, c) in [(0x27, scene.primary), (0x28, other)] {
                            write_block_paced(bus, index, self.addr, reg, &[c.b, c.g, c.r])?;
                        }
                    }
                } else if mode == 4 {
                    for (reg, value) in [
                        (0x26, 0),
                        (0x30, scene.primary.r),
                        (0x31, scene.primary.g),
                        (0x32, scene.primary.b),
                    ] {
                        write_reg(bus, index, self.addr, reg, value)?;
                    }
                }
                write_reg(bus, index, self.addr, 0x36, level)?;
                write_reg(bus, index, self.addr, 0x38, rate)?;
                write_reg(bus, index, self.addr, 0x22, mode)
            })();
            if !matches!(result, Err(DeviceError::TransientIo(_))) || attempt == MAX_ATTEMPTS {
                return result;
            }
        }
        unreachable!()
    }
}

#[derive(PartialEq)]
struct MsiState {
    mode: u8,
    brightness: u8,
    speed: u8,
    color: Color,
}

impl std::fmt::Display for MsiState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "mode 0x{:02X}, brightness {}, speed {}, RGB ({}, {}, {})",
            self.mode, self.brightness, self.speed, self.color.r, self.color.g, self.color.b
        )
    }
}

fn msi_state<T: GpuI2cTransport>(
    bus: &mut T,
    index: usize,
    addr: u8,
) -> Result<MsiState, DeviceError> {
    let mode = read_reg(bus, index, addr, 0x22)?;
    let brightness = read_reg(bus, index, addr, 0x36)?;
    let speed = read_reg(bus, index, addr, 0x38)?;
    let r = read_reg(bus, index, addr, 0x30)?;
    let g = read_reg(bus, index, addr, 0x31)?;
    let b = read_reg(bus, index, addr, 0x32)?;
    Ok(MsiState {
        mode,
        brightness,
        speed,
        color: Color::new(r, g, b),
    })
}

/// Probe every qualified MSI GPU, drive it to a lavender frame
/// and print the live state so the write path can be verified on real hardware.
pub fn test_msi_lavender() -> Result<(), DeviceError> {
    use halo_bus_nvapi::Session;
    let session = Session::open().map_err(|e| DeviceError::Io(e.to_string()))?;
    let mut log = vec![];
    enum Target {
        Blackwell(GpuDriver<Session>, usize, usize),
        Legacy(GpuDriver<Session>, usize, MsiController),
    }
    let mut target: Option<Target> = None;
    for g in &session.gpus {
        let id = format_pci_id(g);
        match GpuDriver::probe(session.clone(), g) {
            Ok(d) => {
                let desc = d.descriptor();
                let leds = desc.channels.first().map_or(1, |c| c.default_led_count);
                let label = if desc.model.starts_with(desc.vendor.as_str()) {
                    desc.model.clone()
                } else {
                    format!("{} {}", desc.vendor, desc.model)
                };
                log.push(format!("{id} qualified: {label} ({leds} LEDs)"));
                match d.protocol {
                    GpuProtocol::MsiBlackwell(_) => {
                        target = Some(Target::Blackwell(d, g.index, leds));
                    }
                    GpuProtocol::Msi(msi) => {
                        target = Some(Target::Legacy(d, g.index, msi));
                    }
                    _ => {}
                }
            }
            Err(e) => log.push(format!("{id} - {e}")),
        }
    }
    for line in log {
        println!("{line}");
    }
    match target {
        Some(Target::Blackwell(mut driver, index, leds)) => {
            let before_06 = read_reg(&mut driver.bus, index, MSI_GPU_ADDR, 0x06)?;
            println!("before: Blackwell 0x68 reg 0x06 = {before_06:#04x}");
            let color = Color::new(200, 161, 234);
            let frame = vec![color; leds];
            driver.write_channel(0, &frame)?;
            std::thread::sleep(Duration::from_millis(50));
            let after_06 = read_reg(&mut driver.bus, index, MSI_GPU_ADDR, 0x06)?;
            println!(
                "after:  Blackwell 0x68 reg 0x06 = {after_06:#04x}, wrote {leds} LEDs RGB ({}, {}, {}) via reg 0x04",
                color.r, color.g, color.b
            );
            Ok(())
        }
        Some(Target::Legacy(mut driver, index, msi)) => {
            let before = msi_state(&mut driver.bus, index, msi.addr)?;
            println!("before: {before}");
            if !msi.ite9 && (before.speed > 4 || before.brightness > 100) {
                return Err(DeviceError::Io(
                    "MSI state changed during probe, writes disabled".into(),
                ));
            }
            let color = if before.color == Color::new(200, 161, 234) {
                Color::MISTY_LAVENDER
            } else {
                Color::new(200, 161, 234)
            };
            driver.write_channel(0, &[color])?;
            std::thread::sleep(Duration::from_secs(2));
            let after = msi_state(&mut driver.bus, index, msi.addr)?;
            println!("after:  {after}");
            if !msi.ite9
                && after
                    != (MsiState {
                        mode: 0x13,
                        brightness: 100,
                        speed: 2,
                        color,
                    })
            {
                return Err(DeviceError::Io("Suprim readback mismatch".into()));
            }
            Ok(())
        }
        None => Err(DeviceError::Io("No qualified MSI GPU".into())),
    }
}

/// Drive every qualified MSI GPU back to a clean full-brightness white static
/// frame. Only volatile RAM registers are touched (never the 0x3F flash
/// commit), so the card returns to a known-good state that other software
/// can take over.
pub fn restore_gpu_default() -> Result<(), DeviceError> {
    use halo_bus_nvapi::Session;
    let session = Session::open().map_err(|e| DeviceError::Io(e.to_string()))?;
    let mut restored = false;
    for g in &session.gpus {
        let id = format_pci_id(g);
        match GpuDriver::probe(session.clone(), g) {
            Ok(mut driver) => match driver.protocol {
                GpuProtocol::MsiBlackwell(_) => {
                    let leds = driver
                        .descriptor()
                        .channels
                        .first()
                        .map_or(1, |c| c.default_led_count);
                    let before_06 = read_reg(&mut driver.bus, g.index, MSI_GPU_ADDR, 0x06)?;
                    println!("{id}: before: Blackwell reg 0x06 = {before_06:#04x}");
                    driver.write_channel(0, &vec![Color::WHITE; leds])?;
                    println!("{id}: restored: Blackwell {leds} LEDs white via reg 0x04");
                    restored = true;
                }
                GpuProtocol::Msi(msi) => {
                    println!(
                        "{id}: before: {}",
                        msi_state(&mut driver.bus, g.index, msi.addr)?
                    );
                    driver.write_channel(0, &[Color::WHITE])?;
                    std::thread::sleep(Duration::from_secs(1));
                    println!(
                        "{id}: restored: {}",
                        msi_state(&mut driver.bus, g.index, msi.addr)?
                    );
                    restored = true;
                }
                _ => {}
            },
            Err(e) => println!("{id} - {e}"),
        }
    }
    if !restored {
        return Err(DeviceError::Io("No qualified MSI GPU".into()));
    }
    Ok(())
}
