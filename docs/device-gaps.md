# USB device families not yet supported

Generated from OpenRGB's USB detector table in `crates/devices/src/generated_ids.rs` and the drivers in `crates/devices/src`. halo-iro handles 272 of 272 OpenRGB USB controller families, covering 1128 of 1128 named models. The ASUS ROG Claymore is the one model in a handled family that is still missing: it needs a remote-control handshake and numpad detection. Windows Dynamic Lighting (LampArray) devices work through the generic LampArray path regardless of family.

Each family below has its own wire protocol. Port one at a time from the OpenRGB controller source, test it against captured reports, and gate it behind experimental devices until someone confirms it on hardware.

SMBus, PCI and GPU families, network lights and SignalRGB plugins are tracked separately in the [parity roadmap](parity-roadmap.md).

| Family (OpenRGB detector) | Models | Examples |
| --- | ---: | --- |
