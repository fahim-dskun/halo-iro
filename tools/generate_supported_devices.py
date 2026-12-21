"""Write docs/supported-devices.md from the device catalog and the drivers that use it.

python tools/generate_supported_devices.py          rewrite the page
python tools/generate_supported_devices.py --check  fail if the page is out of date
"""
from collections import defaultdict
from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "crates/devices/src"
PAGE = ROOT / "docs/supported-devices.md"

CONFIRMED, NATIVE, ISSUE, ENGINE = "Confirmed", "Built in, untested", "Known problem", "Extended engine"
ORDER = [CONFIRMED, NATIVE, ISSUE, ENGINE]

# Hardware somebody has watched change color. Add a model only after a report like that.
CONFIRMED_MODELS = [
    ("Corsair", "Memory", "Corsair Vengeance RGB DDR5"),
    ("MCHOSE", "USB devices", "MCHOSE Ace 68 Turbo 16K"),
    ("MCHOSE", "USB devices", "MCHOSE Mix 87-III"),
]

# Built-in drivers that differ from the OpenRGB protocol. Remove an entry when its driver is fixed.
KNOWN_ISSUES = [
    (r"DetectLianLi(UniHub|Strimer)", "Lian Li Uni Hub and Strimer L Connect",
     "The driver sends a packet format these hubs don't use."),
    (r"DetectCoolerMasterARGB$", "Cooler Master ARGB",
     "Color packets have the wrong layout and never mark the last packet."),
    (r"DetectSteelSeries", "SteelSeries, except the Rival 3 (`1038:184C`)",
     "One generic packet is sent to every model, but these models use several different protocols."),
    (r"DetectCorsairCommanderCore", "Corsair Commander Core and Commander Core XT",
     "Each port overwrites the others, and most models get packets of the wrong size."),
    (r"DetectWooting", "Wooting One and Two (Legacy)",
     "They get the packet format of newer Wooting keyboards. Newer models use the extended engine."),
    (r"DetectCorsairLightingNode", "Corsair Lighting Node, Commander Pro, LS100 and LT100",
     "Colors are right, but a still color isn't refreshed, so the controller can return to its own lighting."),
    (r"DetectLGMonitor", "LG 27GN950-B",
     "A still color isn't refreshed, so the monitor can return to its own lighting."),
]

# Detectors whose drivers match on USB IDs or a name prefix, so their names aren't in the source.
NATIVE_WITHOUT_NAME = re.compile(
    r"DetectSteelSeries|DetectLianLi(UniHub|Strimer)|DetectSony(DS4|DualSense)Controllers$"
    r"|DetectAsusAuraUSB(Motherboards|Addressable)$|DetectGigabyteRGBFusion2USB|DetectPolychromeUSB"
)
AMD_NATIVE = re.compile(r"DetectSapphire|DetectPowerColor")
SKIP = {"DetectHIDLampArrayControllers"}

# Registered through a macro that extract_openrgb_ids.py doesn't read.
ENGINE_EXTRA = ["Wooting " + n for n in (
    "One", "Two", "Two Lekker Edition", "Two HE", "Two HE (ARM)", "60HE", "60HE (ARM)", "60HE+",
    "60HEv2", "80HE", "UwU RGB")]

# Built-in drivers for hardware the OpenRGB catalog doesn't list.
NATIVE_EXTRA = [("Ajazz", "Ajazz AK820"), ("DrunkDeer", "DrunkDeer A75"),
                ("Gigabyte", "Gigabyte X870 motherboards (`048D:5711`)"), ("VXE", "VXE R1 Pro (1K dongle)")]

NETWORK = ["Elgato Key Light", "Govee (LAN control)", "LIFX", "Nanoleaf", "Philips Hue", "Philips Wiz",
           "TP-Link Kasa", "WLED, DDP and E1.31", "Yeelight"]

BRANDS = {b.split()[0]: b for b in ("Cooler Master", "Lian Li", "Mad Catz", "Dark Project", "Das Keyboard",
          "Turtle Beach", "Red Square", "Dream Cheeky", "Tt eSPORTS")}
BRAND_FIX = {"AcerNitroHidKeyboardController": "Acer", "Anne": "Obinslab", "Asus": "ASUS", "Attack": "Attack Shark",
             "CLEVO": "Clevo", "Nvidia": "NVIDIA", "RTL9201": "Realtek", "RTL9209": "Realtek", "RTL9210": "Realtek",
             "RTL9220": "Realtek", "Raspberry": "Raspberry Pi", "SRGBMods": "SRGBmods"}


def rows(text):
    return re.findall(r'\(([^()"]*),\s*"([^"]*)",\s*"([^"]*)"\)', text)


def driver_source():
    parts = []
    for path in SRC.rglob("*.rs"):
        if path.name not in ("generated_ids.rs", "registry.rs"):
            parts.append(re.split(r"#\[cfg\(test\)\]\s*mod ", path.read_text(encoding="utf-8"))[0])
    return "\n".join(parts)


def brand(name):
    first = name.split()[0]
    if first in BRANDS and name.startswith(BRANDS[first]):
        return BRANDS[first]
    return BRAND_FIX.get(first, first)


def collect():
    catalog = (SRC / "generated_ids.rs").read_text(encoding="utf-8")
    pci, rest = catalog.split("pub static HID", 1)
    hid = rest.split("pub static I2C", 1)[0]
    source = driver_source()
    found = {}

    def add(maker, category, name, status):
        old = found.get((maker, category, name))
        if old is None or ORDER.index(status) < ORDER.index(old):
            found[maker, category, name] = status

    for ids, detector, name in rows(pci):
        vendor = int(ids.split(",")[0], 16)
        if vendor == 0x10DE:
            native = f'"{detector}"' in source or detector.startswith("DetectGigabyteRGBFusion2Blackwell")
        else:
            native = vendor == 0x1002 and bool(AMD_NATIVE.match(detector))
        add(brand(name), "Graphics cards", name, NATIVE if native else ENGINE)

    for ids, detector, name in rows(hid):
        if detector in SKIP:
            continue
        vid, pid = (int(x, 16) if "x" in x else -1 for x in ids.replace(" ", "").split(",")[:2])
        issue = any(re.match(p, detector) for p, _, _ in KNOWN_ISSUES)
        if (vid, pid) == (0x1038, 0x184C):
            status = NATIVE
        elif issue:
            status = ISSUE
        elif f'"{detector}"' in source or NATIVE_WITHOUT_NAME.match(detector):
            status = NATIVE
        else:
            status = ENGINE
        add(brand(name), "USB devices", name, status)

    for name in ENGINE_EXTRA:
        add("Wooting", "USB devices", name, ENGINE)
    for maker, name in NATIVE_EXTRA:
        add(maker, "USB devices", name, NATIVE)
    for row in CONFIRMED_MODELS:
        add(*row, CONFIRMED)
    return found


def render(found):
    counts = defaultdict(int)
    brands = defaultdict(lambda: defaultdict(list))
    for (maker, category, name), status in found.items():
        counts[status] += 1
        brands[maker][category, status].append(name)
    total = sum(counts.values())
    confirmed = "\n".join(f"- {name}" for _, _, name in CONFIRMED_MODELS)
    network_issue = ("WLED", "Packets ask WLED to resume its own effect after 2 seconds, and a still color isn't resent.")
    issues = "\n".join(f"| {models} | {problem} |" for models, problem in [k[1:] for k in KNOWN_ISSUES] + [network_issue])
    out = f"""# Supported devices

<!-- Generated by tools/generate_supported_devices.py. Edit that script, not this page. -->

Press **Ctrl+F** and type your model. This page lists {total:,} models. Being listed doesn't guarantee that a device works: that also depends on its firmware and revision.

| Status | Models | Meaning |
| --- | ---: | --- |
| {CONFIRMED} | {counts[CONFIRMED]:,} | Someone has seen halo-iro light this device. |
| {NATIVE} | {counts[NATIVE]:,} | halo-iro has its own driver, but nobody has confirmed it on this model yet. |
| {ISSUE} | {counts[ISSUE]:,} | halo-iro has its own driver, but the code differs from the OpenRGB protocol, so it may not work properly. See [Known problems](#known-problems). |
| {ENGINE} | {counts[ENGINE]:,} | The bundled OpenRGB engine handles it. Leave **Extended Hardware Engine** on in Settings. |

Most built-in drivers only run while **experimental devices** are on, which is the default.

Is your device working, or not working? [Open an issue](https://github.com/fahim-dskun/halo-iro/issues) with the model and what you saw.

## Confirmed

{confirmed}

## Known problems

For these devices, try turning off **experimental devices** in Settings with **Extended Hardware Engine** on. The bundled OpenRGB engine can then control the USB devices. This also turns off the other experimental drivers.

| Devices | Problem |
| --- | --- |
{issues}

## Not listed by model

- **Memory:** ENE-based RGB RAM (such as G.Skill Trident Z), Corsair Vengeance and Dominator, Crucial Ballistix and Gigabyte AORUS are detected by their controller. RAM needs [PawnIO](https://github.com/namazso/PawnIO).
- **Keyboards:** QMK and VIA keyboards are detected by protocol.
- **Windows Dynamic Lighting:** devices that support it can work without their own driver.
- **Network lights:** {", ".join(NETWORK)}.

## Devices by brand
"""
    for maker in sorted(brands, key=str.lower):
        out += f"\n### {maker}\n\n| Type | Status | Models |\n| --- | --- | --- |\n"
        for (category, status), names in sorted(brands[maker].items(), key=lambda x: (x[0][0], ORDER.index(x[0][1]))):
            models = "<br>".join(n.replace("|", "\\|") for n in sorted(names, key=str.lower))
            out += f"| {category} | {status} | {models} |\n"
    return out


def main():
    page = render(collect())
    if "--check" in sys.argv:
        if not PAGE.exists() or PAGE.read_text(encoding="utf-8") != page:
            sys.exit("docs/supported-devices.md is out of date. Run tools/generate_supported_devices.py")
        return
    PAGE.write_text(page, encoding="utf-8", newline="\n")
    print(f"Wrote {PAGE.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
