//! PNY Blackwell (RTX 50-series) dual-strand 41-LED I2C GPU controller matching `PNY_Blackwell_GPU.js`.
//!
//! Hardware register protocol on address `0x60` (NVAPI I2C port 1):
//! - Strand `0x02`: 17-LED arrow chevron (local wire indices `0..17`).
//! - Strand `0x04`: 24-LED fans + side PNY logo (local wire indices `0..24`).
//! - Packet format per LED: `[0x09, 0xff, strand_local_idx, 0x00, R, G, B]`.

use super::{
    gpu_descriptor_with_leds, i2c_err, pci_device, pci_subsystem_device, pci_vendor, read_reg,
    Cadence, GpuDriver, GpuProtocol, NVIDIA_VENDOR_ID,
};
use halo_bus_nvapi::{DetectedNvidiaGpu, GpuI2cTransport};
use halo_core_types::{Color, DeviceError, Point2D};
use std::time::Duration;

const PNY_BLACKWELL_ADDR: u8 = 0x60;
const PNY_BLACKWELL_LEDS: usize = 41;
const PNY_FRAME_INTERVAL: Duration = Duration::from_millis(33);

/// Wire order matching SignalRGB's `PNY_Blackwell_GPU.js` `vLeds` array (41 LEDs).
const PNY_WIRE_INDICES: [u8; PNY_BLACKWELL_LEDS] = [
    37, 38, 39, 40, // Side PNY 01..04 (strand 0x04: 20..23)
    19, 29, 20, 18, 28, 9, 30, 21, 17, 27, 10, 8, 11, 7, 31, 12, 13, 6, 14, 5, 22, 15, 4, 32, 26,
    36, 16, 3, 25, 35, 0, 1, 2, 23, 24, 34, 33,
];

/// SignalRGB `[30, 13]` grid coordinates matching `PNY_Blackwell_GPU.js` `vLedPositions`.
const PNY_GRID_COORDS: [(u8, u8); PNY_BLACKWELL_LEDS] = [
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (7, 3),
    (23, 3),
    (3, 4),
    (9, 4),
    (20, 4),
    (24, 4),
    (27, 4),
    (1, 5),
    (11, 5),
    (19, 5),
    (22, 5),
    (25, 5),
    (23, 6),
    (26, 6),
    (28, 6),
    (24, 7),
    (25, 7),
    (27, 7),
    (25, 8),
    (28, 8),
    (1, 9),
    (24, 9),
    (27, 9),
    (29, 9),
    (11, 10),
    (19, 10),
    (23, 10),
    (26, 10),
    (9, 11),
    (20, 11),
    (22, 11),
    (24, 11),
    (25, 11),
    (3, 12),
    (7, 12),
    (23, 12),
    (27, 12),
];

pub(super) fn lookup(pci_dev: u16, subdev: u16) -> Option<&'static str> {
    match (pci_dev, subdev) {
        (0x2d04, 0x143e | 0x1442) => Some("PNY GeForce RTX 5060 Ti EPIC-X"),
        (0x2f04, 0x1439) => Some("PNY GeForce RTX 5070 ARGB Epic-X OC"),
        (0x2c05, 0x144a | 0x143a) => Some("PNY GeForce RTX 5070 Ti EPIC-X"),
        (0x2c02, 0x1435) => Some("PNY GeForce RTX 5080 EPIC-X"),
        (0x2b85, 0x1446) => Some("PNY GeForce RTX 5090 EPIC-X"),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub(super) struct PnyBlackwellController {
    pub(super) addr: u8,
    /// Wire slot of each LED: 0-16 on the first strand, 17 and up on the second.
    wire: Vec<u8>,
    previous: Vec<Color>,
    frames_since_full: u8,
}

impl Default for PnyBlackwellController {
    fn default() -> Self {
        Self {
            addr: PNY_BLACKWELL_ADDR,
            wire: PNY_WIRE_INDICES.to_vec(),
            previous: Vec::new(),
            frames_since_full: 60,
        }
    }
}

impl PnyBlackwellController {
    pub(super) fn is_blackwell_candidate(gpu: &DetectedNvidiaGpu) -> bool {
        pci_vendor(gpu) == NVIDIA_VENDOR_ID
            && lookup(pci_device(gpu), pci_subsystem_device(gpu)).is_some()
    }

    pub(super) fn normalized_positions() -> Vec<Point2D> {
        let span = 29.0f32;
        let y_mid = 12.0f32 / (2.0 * span);
        PNY_GRID_COORDS
            .iter()
            .map(|&(gx, gy)| Point2D {
                x: (f32::from(gx) / span) - 0.5,
                y: (f32::from(gy) / span) - y_mid,
            })
            .collect()
    }

    /// Probe a card described by a `pny_blackwell` plugin file.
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
        let _ = read_reg(&mut bus, gpu.index, PNY_BLACKWELL_ADDR, 0x82)?;
        let mut positions = p.normalized_positions();
        if positions.len() != wire.len() {
            positions = Vec::new();
        }
        let count = wire.len();
        Ok(GpuDriver {
            cadence: Cadence::default(),
            bus,
            index: gpu.index,
            positions,
            protocol: GpuProtocol::PnyBlackwell(Self {
                wire,
                ..Self::default()
            }),
            descriptor: gpu_descriptor_with_leds(
                format!("pny-gpu-{}", gpu.index),
                "PNY",
                &p.name,
                "Plugin Layout",
                count,
            ),
        })
    }

    pub(super) fn probe<T: GpuI2cTransport>(
        mut bus: T,
        gpu: &DetectedNvidiaGpu,
    ) -> Result<GpuDriver<T>, DeviceError> {
        let dev = pci_device(gpu);
        let subdev = pci_subsystem_device(gpu);
        let model = crate::registry::gpu_model_name(
            NVIDIA_VENDOR_ID,
            dev,
            0x196e,
            subdev,
            PNY_BLACKWELL_ADDR,
        )
        .or_else(|| lookup(dev, subdev))
        .unwrap_or("PNY Blackwell EPIC-X GPU");

        // Read-only ACK qualification at 0x60 reg 0x82 before permitting live writes.
        let _ = read_reg(&mut bus, gpu.index, PNY_BLACKWELL_ADDR, 0x82)?;

        Ok(GpuDriver {
            cadence: Cadence::default(),
            bus,
            index: gpu.index,
            positions: Self::normalized_positions(),
            protocol: GpuProtocol::PnyBlackwell(Self::default()),
            descriptor: gpu_descriptor_with_leds(
                format!("pny-gpu-{}", gpu.index),
                "PNY",
                model,
                "Chevron, Fans & Logo",
                PNY_BLACKWELL_LEDS,
            ),
        })
    }

    pub(super) const fn frame_interval(&self) -> Duration {
        PNY_FRAME_INTERVAL
    }

    pub(super) fn apply_leds<T: GpuI2cTransport>(
        &mut self,
        bus: &mut T,
        index: usize,
        leds: &[Color],
    ) -> Result<(), DeviceError> {
        let full_frame = self.previous.len() != leds.len() || self.frames_since_full >= 60;
        if full_frame {
            self.frames_since_full = 0;
        } else {
            self.frames_since_full = self.frames_since_full.saturating_add(1);
        }

        for (i, (&c, &wire_idx)) in leds.iter().zip(&self.wire).enumerate() {
            if !full_frame && self.previous.get(i) == Some(&c) {
                continue;
            }
            let (strand_reg, local_idx) = if wire_idx < 17 {
                (0x02u8, wire_idx)
            } else {
                (0x04u8, wire_idx - 17)
            };
            bus.i2c_write(
                index,
                self.addr,
                &[strand_reg],
                &[0x09, 0xff, local_idx, 0x00, c.r, c.g, c.b],
            )
            .map_err(i2c_err)?;
        }
        self.previous = leds.to_vec();
        Ok(())
    }
}
