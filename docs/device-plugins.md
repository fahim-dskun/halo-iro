# Device plugin files

A plugin file tells halo-iro about a device it doesn't know yet, or corrects the layout of one it does. Put one JSON file per device in `%APPDATA%\halo-iro\plugins`, then restart halo-iro or rescan devices.

Plugin files only drive hardware while **Settings > Experimental devices** is on. A file with a mistake is skipped, and the reason shows in the app's diagnostics.

Every file needs a `name` and a `protocol`. `vendor` is optional. Positions are `[x, y]` cells on a grid, the way SignalRGB plugins list them. `grid_size` is `[columns, rows]`.

## QMK and VIA keyboards (`qmk_via`)

QMK, VIA and VialRGB keyboards already work without a file, but halo-iro doesn't know where their keys are. A file gives the keyboard its name and real key layout.

```json
{
  "name": "My 60% Keyboard",
  "vendor": "Custom",
  "protocol": "qmk_via",
  "vid": "0xFEED",
  "pid": "0x6060",
  "grid_size": [15, 5],
  "led_positions": [[0, 0], [1, 0], [2, 0]],
  "wire_indices": [0, 1, 2]
}
```

The file must list exactly as many LEDs as the keyboard reports. Otherwise halo-iro only uses the name. `wire_indices` is the keyboard's own LED number for each position. Leave it out if the positions are already in the keyboard's order.

## Razer keyboards and other Chroma matrix devices (`razer_matrix`)

Use this when a Razer device lights up wrong, or not at all. The file replaces the built-in Razer handling for that device.

```json
{
  "name": "Razer BlackWidow V3",
  "vendor": "Razer",
  "protocol": "razer_matrix",
  "category": "keyboard",
  "vid": "0x1532",
  "pid": "0x024E",
  "grid_size": [22, 6],
  "transaction_id": "0x1F"
}
```

- `grid_size` is the device's LED matrix. Copy it from OpenRGB's Razer device list. Rows can be at most 25 columns wide.
- `transaction_id` is `0x1F`, `0x3F` or `0xFF` (the default). OpenRGB's Razer device list has each model's value.
- Without `led_positions`, every cell of the grid is one LED. Add `led_positions` to light only the real keys. Each position is also its matrix cell.
- `interface`, `usage_page` and `usage` pick one USB interface when the device has several.

## MSI and PNY RTX 50-series graphics cards (`msi_blackwell`, `pny_blackwell`)

Use this for a card halo-iro doesn't list yet. The card must be from that brand: an `msi_blackwell` file only applies to MSI cards, a `pny_blackwell` file only to PNY cards. halo-iro reads the card's lighting controller before writing anything.

```json
{
  "name": "MSI GeForce RTX 5070 Example",
  "protocol": "msi_blackwell",
  "pci_device": "0x2F04",
  "pci_subdevice": "0x5399",
  "grid_size": [10, 2],
  "led_positions": [[0, 0], [1, 0], [2, 0], [8, 0], [9, 0], [7, 1]],
  "wire_indices": [0, 1, 2, 3, 4, 5]
}
```

Find `pci_device` and `pci_subdevice` in Device Manager, under the card's **Hardware Ids**: `DEV_2F04` and the first four digits of `SUBSYS_53991462`.

- MSI wire slots go from 0 to 31.
- PNY wire slots go from 0 to 63. Slots 0 to 16 are the first LED strand. Slot 17 and up are the second, starting again from 0.

## HyperX keyboards (`hyperx_planar`)

```json
{
  "name": "HyperX Alloy Example",
  "protocol": "hyperx_planar",
  "vid": "0x0951",
  "pid": "0x16E5",
  "interface": 3,
  "led_positions": [[0, 0], [1, 0]],
  "wire_indices": [0, 12]
}
```
