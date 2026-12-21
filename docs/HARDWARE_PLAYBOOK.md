# Hardware protocols · Version 1.0

## USB keyboards and mice

Run `cargo run -p halo-iro-discovery` to collect USB identifiers, interfaces and usages without changing lights. Validate the exact HID collection before opening a device. The per-key keyboard driver is checked against 21 captured red, green and blue output reports. Those fixtures establish the output format only. Keep Static Only enabled for devices that may store lighting changes on board.

### MCHOSE Ace 68 Turbo 16K and Mix 87-III

Use interface 1 (usage page 0x0001, usage 0x0000, no report ID) of 3837:3026 or 3837:300D. Reports are 64 bytes framed as `[0x55, cmd, 0, sum, len, offset_lo, offset_hi, 0, data...]`, following the "GLW" protocol of MCHOSE's M HUB web driver. Live colors use the volatile music command 0xDD, which the firmware shows only while the active profile's effect is Custom. The driver saves that profile's lighting settings on open, switches it to Custom and writes the original settings back on drop. The Ace 68 has 72 lights (68 keys plus four spacebar segments). The Mix 87-III has 88 lights from M HUB's Mix 87 III key table, including the RT indicator. Ace 68 Turbo and Mix 87-III discovery always run.

### Ajazz AK820

Use interface 3, usage page 0xFF13, usage 1 of 0C45:8009 when the product name contains AK820. Wired commands are 65-byte feature reports: report id 0x00, then a 64-byte payload that starts with 04. Each write is followed by a feature read, and `[04, cmd, _, 01]` is the acknowledgement. Wait 35 ms before each write and 50 ms before each read. Every change is a session: start 04 18, the command, its data packets, commit 04 02, finish 04 F0. Send finish after a failure too. The first write selects per-key mode 0x80 through 04 13 in a settings session (start flag 1). Colors go to the 04 23 bank in a session with start flag 0: 144 slots of `[index, R, G, B]` at `index * 4`, nine 64-byte packets, `AA 55` in the last two bytes. The real-time frame 04 20 comes only from disassembly and did not change colors on a real AK820. A bank write takes about a second, so the keyboard starts in Static Only. The 81 key indexes come from the AK820 layout table. Discovery runs only while experimental devices are on.

### VXE R1 Pro

Use interface 1, usage page 0xFF02, usage 2 of 3554:F58A. The 1K dongle is named VXE NordicMouse 1K Dongle and is shared by the R1 Pro and R1 Pro Max. Reports are 17 bytes and start with 0x08. The checksum is 0x55 minus the sum of the first 16 bytes. Command 0x03 checks that the mouse is linked. Command 0x08 reads EEPROM and 0x07 writes it. The active DPI stage is at 0x04. That stage's color is at 0x2C + stage * 4, and the lamp color is at 0x54. Both are `[R, G, B, 0x55 - (R + G + B)]`. Byte 0x52 enables the light. These writes stay in the mouse, so the device starts in Static Only. Discovery runs only while experimental devices are on.

### Corsair HS80 RGB Wireless

Use interface 3, usage page 0xff42, usage 1. The USB cable is 1b1c:0a69 and is addressed as target 0x08. The receiver is 1b1c:0a6b and reaches the paired headset as target 0x09. Reports are 64 bytes and start with output id 0x02. Replies start with 0x01, then the channel, the echoed command and a status of 0. Lighting needs software render mode `01 03 00 02`, an open lighting handle `0D 00 01`, then a planar RGB write for the ear cups. Opening that handle again returns status 3, which means it is already open. Closing the device returns render mode to the headset firmware. Firmware 5.8.48 acknowledges a color while the microphone is muted and shows it after the arm comes down. Discovery runs only while experimental devices are on.

## ARGB headers

For ITE 0x5711 use interface 1 and the FF89:00CC collection. Leave FF89:0010 alone and reserve 0059:0001 for LampArray. A passive hub cannot tell the controller how many fans are connected. Its signal repeats across ports. A length limit or a configured buffer size does not establish the physical LED count.

## NVIDIA graphics cards

The PCI catalog in `manifests/nvidia-pci.csv` records numeric controller facts from the [OpenRGB detector tables](https://github.com/CalcProgrammer1/OpenRGB/tree/efb0857028a05ed28ad186a5c0ca322935bc89e9). It identifies potential transports. A write also requires a successful controller probe.

Use `halo-iro-daemon.exe --probe-gpu` for read-only diagnostics. MSI controllers require an exact PCI match and two matching brightness and speed samples at 0x68. Valid ranges are 0–100 and 0–4 respectively. Mode is a mutable setting. The static test reads the registers before and after a volatile update. Never send the profile-save command. Controllers requiring a write before discovery stay in diagnostics.

## Optional memory lighting

Use the signed PawnIO module for the platform, `SmbusPIIX4.bin` on supported AMD systems or `SmbusI801.bin` on Intel. Acquire `Global\Access_SMBUS.HTP.Method` around every SMBus transaction. Verify the ENE identity before RGB writes, preserve and restore SPD5118 MR11 on DDR5 and never write to PMIC addresses or SPD EEPROM. Read-only candidate signatures for other families do not enable writes.

## Other supported USB controllers

The IT5702 and IT8297 backend follows the documented [RGB Fusion 2 zone model](https://github.com/liquidctl/liquidctl/blob/main/docs/gigabyte-rgb-fusion2-guide.md) and [fixed-color wire format](https://github.com/liquidctl/liquidctl/blob/main/liquidctl/driver/rgb_fusion2.py). Only the FF89:00CC collection is eligible. The controller name must match the PID following the 0x60 query. The single-color zone numbers do not identify physical fan or strip wiring.

For 0B05:18F3, see the [Aura USB identity queries](https://openrgb-wiki.readthedocs.io/en/latest/asus/ASUS-Aura-USB/) and [configuration and direct-channel layout](https://github.com/TimP4w/HaloDaemon-plugins/blob/main/asus_aura_usb/docs/protocol.md). Only positively identified controllers with one to three declared headers and nonzero lengths of up to 120 LEDs are admitted. No stop, flash, configuration-save or guessed length command is sent during probing.

Both backends need bench validation. Do not add new PIDs by vendor match alone.

## Animated handoff on Quit

Only an explicit daemon quit requests handoff. The daemon stops rendering, finishes pending static frames, then selects onboard animations for eligible channels using already verified handles. A restart for elevation skips handoff. A hidden, disabled, failed, blacked-out or Static Only channel must never start an onboard animation. WebHID devices keep their last static frame. Their paint preview updates locally and the app commits the stroke on release. On other controllers a long stroke sends intermediate updates.

The protocol references are scoped to these OpenRGB controller directories.

- **GigabyteRGBFusion2USBController** for IT5711 direct-mode masks, zone selection, effect codes and timing.
- **MSIGPUController** for the original and newer MSI GPU mode, color, speed and brightness registers. The Suprim path does not issue a profile save.
- **ENESMBusController** for ENE memory mode and volatile apply registers. Keep the PawnIO identity checks, mutex and DDR5 page restoration.
- **AsusAuraUSBController**, **MSIMotherboardController** and **ASRockPolychromeUSBController** for supported USB board layouts, zones and effect packets.

Bench check each controller revision with one static channel and one animated channel where possible. Quit with handoff on, inspect the static channel and check for motion on the other channel. Reopen and confirm direct updates resume. Repeat with the setting off, with Static Only and with lights off. Confirm that a painted pattern survives a restart, including dimmed colors, and that the first LED and last LED match physical order. Packet tests cannot establish that a particular firmware retains a mode after the USB or bus handle closes.
