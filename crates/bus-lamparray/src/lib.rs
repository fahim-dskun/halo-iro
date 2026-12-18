use halo_core_types::RgbDevice;
#[cfg(all(windows, feature = "hotkeys"))]
pub mod hotkeys;
#[cfg(all(windows, feature = "hotkeys"))]
pub mod launch;

#[cfg(any(windows, test))]
fn normalize(points: &[[f32; 3]]) -> Vec<halo_core_types::Point2D> {
    if points.is_empty() || points.iter().flatten().any(|v| !v.is_finite()) {
        return Vec::new();
    }
    let mut lo = points[0];
    let mut hi = points[0];
    for p in points {
        for i in 0..3 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    let span = |i: usize| hi[i] - lo[i];
    let y = if span(1) == 0.0 { 2 } else { 1 };
    let x = if span(0) == 0.0 && y == 1 { 2 } else { 0 };
    let scale = span(x).max(span(y));
    if scale <= f32::EPSILON {
        return Vec::new();
    }
    points
        .iter()
        .map(|p| {
            let axis = |i: usize| (p[i] - (lo[i] + hi[i]) * 0.5) / scale;
            halo_core_types::Point2D {
                x: axis(x),
                y: axis(y),
            }
        })
        .collect()
}

#[test]
fn physical_layout_preserves_index_and_aspect() {
    let p = normalize(&[[2., 1., 0.], [0., 0., 0.], [1., 0., 0.]]);
    assert_eq!((p[0].x, p[0].y, p[1].x, p[2].x), (0.5, 0.25, -0.5, 0.));
    assert!(normalize(&[[0.; 3]; 3]).is_empty());
}

#[cfg(windows)]
mod native {
    use halo_core_types::{
        ChannelInfo, Color, DeviceBus, DeviceDescriptor, DeviceError, RgbDevice,
    };
    use windows::{
        core::Result,
        Devices::{Enumeration::DeviceInformation, Lights::LampArray},
    };
    struct Array {
        positions: Vec<halo_core_types::Point2D>,
        category: halo_core_types::DeviceCategory,
        handle: LampArray,
        descriptor: DeviceDescriptor,
    }
    impl RgbDevice for Array {
        fn usb_pair(&self) -> Option<(u16, u16)> {
            Some((
                self.handle.HardwareVendorId().ok()?,
                self.handle.HardwareProductId().ok()?,
            ))
        }
        fn category(&self) -> Option<halo_core_types::DeviceCategory> {
            Some(self.category)
        }
        fn physical_positions(&self) -> &[halo_core_types::Point2D] {
            &self.positions
        }
        fn descriptor(&self) -> &DeviceDescriptor {
            &self.descriptor
        }
        fn unavailable(&self) -> bool {
            matches!(self.handle.IsAvailable(), Ok(false))
        }
        fn write_channel(
            &mut self,
            ch: usize,
            leds: &[Color],
        ) -> std::result::Result<(), DeviceError> {
            if ch != 0 {
                return Err(DeviceError::InvalidChannel(ch));
            }
            if self.unavailable() {
                return Ok(());
            }
            if leds.len() != self.descriptor.channels[0].max_led_count {
                return Err(DeviceError::Io("Invalid lamp count".into()));
            }
            let colors: Vec<_> = leds
                .iter()
                .map(|c| windows::UI::Color {
                    A: 255,
                    R: c.r,
                    G: c.g,
                    B: c.b,
                })
                .collect();
            let indices: Vec<_> = (0..colors.len() as i32).collect();
            self.handle
                .SetColorsForIndices(&colors, &indices)
                .map_err(|e| DeviceError::Io(e.to_string()))
        }
    }
    /// Discovers Windows LampArrays, skipping any device whose VID:PID is listed
    /// in `skip` (lower-case `vid:pid`) so a dedicated HID driver and LampArray
    /// never write to the same hardware at once.
    pub fn discover(skip: &[String]) -> Result<Vec<Box<dyn RgbDevice>>> {
        let query = LampArray::GetDeviceSelector()?;
        let list = DeviceInformation::FindAllAsyncAqsFilter(&query)?.join()?;
        let mut devices: Vec<Box<dyn RgbDevice>> = Vec::new();
        for info in list {
            let Ok(id) = info.Id() else {
                continue;
            };
            let path = id.to_string().to_ascii_lowercase();
            if skip
                .iter()
                .filter_map(|s| s.split_once(':'))
                .any(|(v, p)| path.contains(&format!("vid_{v}&pid_{p}").to_ascii_lowercase()))
            {
                continue;
            }
            let Ok(handle) = LampArray::FromIdAsync(&id).and_then(|op| op.join()) else {
                continue;
            };
            let Ok(n @ 1..=4096) = handle.LampCount() else {
                continue;
            };
            if let (Ok(vid), Ok(pid)) = (handle.HardwareVendorId(), handle.HardwareProductId()) {
                let pair = format!("{vid:04x}:{pid:04x}");
                if skip.iter().any(|s| s.eq_ignore_ascii_case(&pair)) {
                    continue;
                }
            }
            use halo_core_types::DeviceCategory as Cat;
            use windows::Devices::Lights::LampArrayKind as Kind;
            let (category, fallback) = match handle.LampArrayKind().ok() {
                Some(Kind::Keyboard) => (Cat::Keyboard, "Keyboard"),
                Some(Kind::Mouse) => (Cat::Mouse, "Mouse"),
                Some(Kind::Headset) => (Cat::Headset, "Headset"),
                Some(Kind::GameController) => (Cat::Other, "Game controller"),
                Some(Kind::Chassis) => (Cat::Motherboard, "Chassis lights"),
                Some(Kind::Peripheral) => (Cat::Other, "Lighting accessory"),
                _ => (Cat::Other, "Windows lighting device"),
            };
            let name = info
                .Name()
                .ok()
                .map(|s| s.to_string())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| fallback.into());
            let webhid = matches!(category, Cat::Keyboard | Cat::Mouse)
                && halo_core_types::is_webhid_peripheral(
                    handle.HardwareVendorId().unwrap_or_default(),
                    0x59,
                    "",
                    &name,
                );
            let sync = if webhid {
                halo_core_types::DeviceSyncMode::StaticOnly
            } else {
                halo_core_types::DeviceSyncMode::FullDynamic
            };
            let points = (0..n)
                .map(|i| handle.GetLampInfo(i)?.Position().map(|p| [p.X, p.Y, p.Z]))
                .collect::<Result<Vec<_>>>();
            let positions = points.map(|p| super::normalize(&p)).unwrap_or_default();
            devices.push(Box::new(Array {
                positions,
                category,
                handle,
                descriptor: DeviceDescriptor {
                    is_webhid_peripheral: webhid,
                    default_sync_mode: sync,
                    id: format!("lamparray-{id}"),
                    vendor: "Windows".into(),
                    model: name.clone(),
                    bus: DeviceBus::WindowsLampArray,
                    requires_pawnio: false,
                    fully_supported: true,
                    channels: vec![ChannelInfo {
                        default_sync_mode: sync,
                        index: 0,
                        hardware_label: name,
                        default_led_count: n as usize,
                        max_led_count: n as usize,
                        resizable: false,
                        requires_user_mapping: false,
                    }],
                },
            }));
        }
        Ok(devices)
    }
}
pub fn discover(skip: &[String]) -> Result<Vec<Box<dyn RgbDevice>>, String> {
    #[cfg(windows)]
    {
        native::discover(skip).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = skip;
        Ok(Vec::new())
    }
}
