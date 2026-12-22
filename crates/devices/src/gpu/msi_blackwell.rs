//! MSI Blackwell (RTX 50-series) per-LED I2C lighting driver matching SignalRGB's `MSI_GPU_Blackwell.js`.
//!
//! Hardware register protocol on address `0x68` (NVAPI I2C port 1):
//! - Init (`softwareMode()`): `0x46 = 0x01` (RTX 50 flag), `0x06 = 0x00` (per-LED mode), `0x20 = 0x00`.
//! - Live frame (`grabColors()`): block write to register `0x04` containing `[0x01, (led_idx, R, G, B, 0x01) * N]`.

use super::{
    gpu_descriptor_with_leds, msi::MSI_GPU_ADDR, pci_device, pci_subsystem_device, pci_vendor,
    read_reg, transfer_error, write_reg, Cadence, GpuDriver, GpuProtocol, NVIDIA_VENDOR_ID,
};
use crate::gpu::msi::MsiController;
use halo_bus_nvapi::{DetectedNvidiaGpu, GpuI2cTransport};
use halo_core_types::{Color, DeviceError, Point2D};
use std::time::Duration;

const BLACKWELL_FRAME_INTERVAL: Duration = Duration::from_millis(33);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BlackwellLayout {
    GamingTrio,
    SuprimSoc,
    Vanguard,
}

impl BlackwellLayout {
    pub(super) const fn led_count(self) -> usize {
        match self {
            Self::GamingTrio => 6,
            Self::SuprimSoc => 15,
            Self::Vanguard => 23,
        }
    }

    pub(super) const fn wire_indices(self) -> &'static [u8] {
        match self {
            Self::GamingTrio => &[0, 1, 2, 3, 4, 5],
            Self::SuprimSoc => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14],
            Self::Vanguard => &[
                0, 1, 2, 3, 4, 5, 6, 7, 11, 8, 9, 10, 12, 18, 21, 22, 15, 16, 17, 19, 20, 13, 14,
            ],
        }
    }

    pub(super) const fn channel_label(self) -> &'static str {
        match self {
            Self::GamingTrio => "Logo & Fan Strips",
            Self::SuprimSoc => "Logo & Fan V-Strips",
            Self::Vanguard => "Edge Logo & Fan Strips",
        }
    }

    /// Convert SignalRGB pixmap `[x, y]` coordinates on a `[w, h]` grid into centered
    /// normalized canvas coordinates (`x` in `-0.5..=0.5`, proportional `y`).
    pub(super) fn normalized_positions(self) -> Vec<Point2D> {
        const GAMING_TRIO_POS: [(u8, u8); 6] = [(0, 0), (1, 0), (2, 0), (8, 0), (9, 0), (7, 1)];
        const SUPRIM_SOC_POS: [(u8, u8); 15] = [
            (0, 0),
            (1, 0),
            (2, 0),
            (3, 0),
            (1, 2),
            (2, 3),
            (3, 4),
            (4, 5),
            (5, 6),
            (6, 7),
            (5, 8),
            (4, 9),
            (3, 10),
            (2, 11),
            (1, 12),
        ];
        const VANGUARD_POS: [(u8, u8); 23] = [
            (10, 0),
            (11, 0),
            (12, 0),
            (13, 0),
            (14, 0),
            (15, 0),
            (16, 0),
            (17, 0),
            (18, 0),
            (14, 1),
            (15, 1),
            (16, 1),
            (18, 1),
            (5, 4),
            (10, 4),
            (11, 4),
            (2, 5),
            (3, 5),
            (4, 5),
            (8, 5),
            (9, 5),
            (0, 6),
            (1, 6),
        ];

        let (coords, w, h): (&[(u8, u8)], f32, f32) = match self {
            Self::GamingTrio => (&GAMING_TRIO_POS, 10.0, 2.0),
            Self::SuprimSoc => (&SUPRIM_SOC_POS, 7.0, 13.0),
            Self::Vanguard => (&VANGUARD_POS, 19.0, 7.0),
        };
        let span = (w - 1.0).max(1.0);
        let y_mid = (h - 1.0) / (2.0 * span);
        coords
            .iter()
            .map(|&(gx, gy)| Point2D {
                x: (f32::from(gx) / span) - 0.5,
                y: (f32::from(gy) / span) - y_mid,
            })
            .collect()
    }
}

pub(super) fn lookup(pci_dev: u16, subdev: u16) -> Option<(BlackwellLayout, &'static str)> {
    match (pci_dev, subdev) {
        (0x2d05, 0x5372) => Some((
            BlackwellLayout::GamingTrio,
            "MSI GeForce RTX 5060 Gaming Trio",
        )),
        (0x2d04, 0x5353) => Some((
            BlackwellLayout::GamingTrio,
            "MSI GeForce RTX 5060 Ti Gaming Trio",
        )),
        (0x2d04, 0x5360) => Some((
            BlackwellLayout::GamingTrio,
            "MSI GeForce RTX 5060 Ti Gaming Trio OC",
        )),
        (0x2d04, 0x5361) => Some((
            BlackwellLayout::GamingTrio,
            "MSI GeForce RTX 5060 Ti Gaming OC",
        )),
        (0x2d04, 0x5354) => Some((
            BlackwellLayout::GamingTrio,
            "MSI GeForce RTX 5060 Ti 16G Gaming OC",
        )),
        (0x2d04, 0x5352) => Some((
            BlackwellLayout::Vanguard,
            "MSI GeForce RTX 5060 Ti Vanguard SOC",
        )),
        (0x2f04, 0x5322) => Some((
            BlackwellLayout::GamingTrio,
            "MSI GeForce RTX 5070 Gaming Trio",
        )),
        (0x2f04, 0x5321) => Some((
            BlackwellLayout::Vanguard,
            "MSI GeForce RTX 5070 Vanguard SOC",
        )),
        (0x2c05, 0x5315) => Some((
            BlackwellLayout::GamingTrio,
            "MSI GeForce RTX 5070 Ti Gaming Trio",
        )),
        (0x2c05, 0x5314) => Some((
            BlackwellLayout::Vanguard,
            "MSI GeForce RTX 5070 Ti Vanguard SOC",
        )),
        (0x2c05, 0x5318) => Some((
            BlackwellLayout::GamingTrio,
            "MSI GeForce RTX 5070 Ti MLG Edition",
        )),
        (0x2c02, 0x5315) => Some((
            BlackwellLayout::GamingTrio,
            "MSI GeForce RTX 5080 Gaming Trio",
        )),
        (0x2c02, 0x5314) => Some((
            BlackwellLayout::Vanguard,
            "MSI GeForce RTX 5080 Vanguard SOC",
        )),
        (0x2c02, 0x5313) => Some((
            BlackwellLayout::SuprimSoc,
            "MSI GeForce RTX 5080 Suprim SOC",
        )),
        (0x2c02, 0x5312) => Some((
            BlackwellLayout::SuprimSoc,
            "MSI GeForce RTX 5080 Suprim Liquid SOC",
        )),
        (0x2b85, 0x5303) => Some((
            BlackwellLayout::GamingTrio,
            "MSI GeForce RTX 5090 Gaming Trio",
        )),
        (0x2b85, 0x5302) => Some((
            BlackwellLayout::Vanguard,
            "MSI GeForce RTX 5090 Vanguard SOC",
        )),
        (0x2b85, 0x5301) => Some((
            BlackwellLayout::SuprimSoc,
            "MSI GeForce RTX 5090 Suprim SOC",
        )),
        (0x2b85, 0x5300) => Some((
            BlackwellLayout::SuprimSoc,
            "MSI GeForce RTX 5090 Suprim Liquid SOC",
        )),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MsiBlackwellController {
    pub(super) addr: u8,
    pub(super) layout: BlackwellLayout,
    /// Wire slots from a plugin file, replacing the layout's.
    pub(super) custom: Option<Vec<u8>>,
}

impl MsiBlackwellController {
    pub(super) fn is_blackwell_candidate(gpu: &DetectedNvidiaGpu) -> bool {
        if pci_vendor(gpu) != NVIDIA_VENDOR_ID {
            return false;
        }
        let dev = pci_device(gpu);
        let subdev = pci_subsystem_device(gpu);
        lookup(dev, subdev).is_some()
            || matches!(dev, 0x2b85 | 0x2c02 | 0x2c05 | 0x2d04 | 0x2d05 | 0x2f04)
    }

    fn wire(&self) -> &[u8] {
        self.custom
            .as_deref()
            .unwrap_or_else(|| self.layout.wire_indices())
    }

    /// Probe a card described by an `msi_blackwell` plugin file.
    pub(super) fn probe_plugin<T: GpuI2cTransport>(
        mut bus: T,
        gpu: &DetectedNvidiaGpu,
        p: &crate::plugin_loader::DevicePluginManifest,
    ) -> Result<GpuDriver<T>, DeviceError> {
        let wire: Vec<u8> = p
            .wire_slots()
            .iter()
            .map(|&w| u8::try_from(w).unwrap_or(u8::MAX))
            .collect();
        let _ = read_reg(&mut bus, gpu.index, MSI_GPU_ADDR, 0x06)?;
        let mut positions = p.normalized_positions();
        if positions.len() != wire.len() {
            positions = Vec::new();
        }
        Ok(GpuDriver {
            cadence: Cadence::default(),
            bus,
            index: gpu.index,
            positions,
            descriptor: gpu_descriptor_with_leds(
                format!("msi-gpu-{}", gpu.index),
                "MSI",
                &p.name,
                "Plugin Layout",
                wire.len(),
            ),
            protocol: GpuProtocol::MsiBlackwell(Self {
                addr: MSI_GPU_ADDR,
                layout: BlackwellLayout::GamingTrio,
                custom: Some(wire),
            }),
        })
    }

    pub(super) fn probe<T: GpuI2cTransport>(
        mut bus: T,
        gpu: &DetectedNvidiaGpu,
    ) -> Result<GpuDriver<T>, DeviceError> {
        let dev = pci_device(gpu);
        let subdev = pci_subsystem_device(gpu);
        let (layout, fallback_model) =
            lookup(dev, subdev).unwrap_or((BlackwellLayout::GamingTrio, "MSI Blackwell GPU"));

        // Read-only qualification at 0x68 (per-LED mode register 0x06) before enabling writes.
        let mode_reg = read_reg(&mut bus, gpu.index, MSI_GPU_ADDR, 0x06)?;
        let model =
            crate::registry::gpu_model_name(NVIDIA_VENDOR_ID, dev, 0x1462, subdev, MSI_GPU_ADDR)
                .unwrap_or(fallback_model);

        if std::env::var_os("HALO_IRO_TRACE_GPU").is_some() {
            eprintln!(
                "[msi-blackwell] gpu {} PCI 10DE:{dev:04X} sub 1462:{subdev:04X} probe OK (addr=0x68 reg 0x06={mode_reg:#04x}, {} LEDs)",
                gpu.index,
                layout.led_count()
            );
        }

        let positions = layout.normalized_positions();
        Ok(GpuDriver {
            cadence: Cadence::default(),
            bus,
            index: gpu.index,
            positions,
            protocol: GpuProtocol::MsiBlackwell(Self {
                addr: MSI_GPU_ADDR,
                layout,
                custom: None,
            }),
            descriptor: gpu_descriptor_with_leds(
                format!("msi-gpu-{}", gpu.index),
                "MSI",
                model,
                layout.channel_label(),
                layout.led_count(),
            ),
        })
    }

    pub(super) const fn frame_interval(&self) -> Duration {
        BLACKWELL_FRAME_INTERVAL
    }

    pub(super) fn led_packet(&self, leds: &[Color]) -> Vec<u8> {
        let indices = self.wire();
        let max_slot = indices.iter().copied().max().unwrap_or(0) as usize + 1;
        let mut pkt = vec![0u8; 1 + max_slot * 5];
        pkt[0] = 0x01;
        let fallback = leds.first().copied().unwrap_or(Color::BLACK);
        for (i, &wire_idx) in indices.iter().enumerate() {
            let c = leds.get(i).copied().unwrap_or(fallback);
            let off = usize::from(wire_idx) * 5 + 1;
            pkt[off] = wire_idx;
            pkt[off + 1] = c.r;
            pkt[off + 2] = c.g;
            pkt[off + 3] = c.b;
            pkt[off + 4] = 0x01;
        }
        pkt
    }

    pub(super) fn apply_leds<T: GpuI2cTransport>(
        &self,
        bus: &mut T,
        index: usize,
        leds: &[Color],
        setup: bool,
    ) -> Result<(), DeviceError> {
        if setup {
            // SignalRGB MSI_GPU_Blackwell.js softwareMode() per-LED initialization:
            write_reg(bus, index, self.addr, 0x46, 0x01)?;
            write_reg(bus, index, self.addr, 0x06, 0x00)?;
            write_reg(bus, index, self.addr, 0x20, 0x00)?;
            eprintln!(
                "[msi-blackwell] gpu {index} initialized per-LED software mode at 0x{:02x} ({} LEDs)",
                self.addr,
                self.wire().len()
            );
        }
        let pkt = self.led_packet(leds);
        bus.i2c_write(index, self.addr, &[0x04], &pkt)
            .map_err(|e| {
                let err = transfer_error(
                    e,
                    &format!(
                        "NvAPI_I2CWriteEx port 1 addr {:#04x} reg 0x04 block len {}",
                        self.addr,
                        pkt.len()
                    ),
                );
                eprintln!("[msi-blackwell] gpu {index} write failed: {err}");
                err
            })?;
        if setup || std::env::var_os("HALO_IRO_TRACE_GPU").is_some() {
            let c0 = leds.first().copied().unwrap_or(Color::BLACK);
            eprintln!(
                "[msi-blackwell] gpu {index} wrote reg 0x04 ({} bytes, led0=({},{},{})) -> OK",
                pkt.len(),
                c0.r,
                c0.g,
                c0.b
            );
        }
        Ok(())
    }

    pub(super) fn handoff_on_quit<T: GpuI2cTransport>(
        &self,
        bus: &mut T,
        index: usize,
        cadence: &mut Cadence,
        scene: &halo_core_types::Handoff,
    ) -> Result<(), DeviceError> {
        // Exit per-LED direct override before delegating volatile onboard animation to ITE9.
        let _ = write_reg(bus, index, self.addr, 0x06, 0x01);
        MsiController {
            addr: self.addr,
            ite9: true,
        }
        .handoff_on_quit(bus, index, cadence, scene)
    }
}
