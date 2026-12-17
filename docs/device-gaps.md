# USB device families not yet supported

Generated from OpenRGB's USB detector table in `crates/devices/src/generated_ids.rs` and the drivers in `crates/devices/src`. halo-iro handles 67 of 268 OpenRGB USB controller families, covering 667 of 1124 named models. The ASUS ROG Claymore is the one model in a handled family that is still missing: it needs a remote-control handshake and numpad detection. Windows Dynamic Lighting (LampArray) devices work through the generic LampArray path regardless of family.

Each family below has its own wire protocol. Port one at a time from the OpenRGB controller source, test it against captured reports, and gate it behind experimental devices until someone confirms it on hardware.

SMBus, PCI and GPU families, network lights and SignalRGB plugins are tracked separately in the [parity roadmap](parity-roadmap.md).

| Family (OpenRGB detector) | Models | Examples |
| --- | ---: | --- |
| `CorsairPeripheralControllers` | 37 | Corsair Glaive RGB, Corsair Glaive RGB PRO, Corsair Harpoon RGB … |
| `CorsairV2HardwareControllers` | 26 | Corsair Dark Core RGB Pro SE (Wired), Corsair Dark Core RGB SE (Wired), Corsair K100 MX Red … |
| `CoolerMasterV2Keyboards` | 15 | Cooler Master CK530, Cooler Master CK530 V2, Cooler Master CK550 V1 / CK552 … |
| `CorsairV2SoftwareControllers` | 15 | Corsair Harpoon Wireless (Wired), Corsair Ironclaw Wireless (Wired), Corsair Ironclaw Wireless SE … |
| `EVisionKeyboards` | 14 | EVision Keyboard 0C45:5004, EVision Keyboard 0C45:5104, EVision Keyboard 0C45:5204 … |
| `RoccatVulcanKeyboardControllers` | 14 | Roccat Magma, Roccat Magma Mini, Roccat Pyro … |
| `GaiZhongGaiKeyboardControllers` | 9 | GaiZhongGai 17 PRO, GaiZhongGai 17+4+Touch PRO, GaiZhongGai 20 PRO … |
| `LogitechWireless` | 9 | Logitech G Pro Wireless Gaming Mouse, Logitech G403 Wireless Gaming Mouse, Logitech G502 Wireless Gaming Mouse … |
| `AresonControllers` | 8 | Redragon M901P-KS, Redragon M901P-KS (Wireless), Redragon M914 NIX … |
| `Lenovo4ZoneUSBControllers` | 8 | Lenovo 5 2020, Lenovo 5 2021, Lenovo 5 2021 Ideapad … |
| `AsusAuraUSBMonitor` | 7 | ASUS ROG PG32UQ, ASUS ROG Strix XG279Q, ASUS ROG Strix XG27AQ … |
| `AsusMonitorControllers` | 7 | Asus ROG Aura Monitor Light Bar, Asus ROG STRIX XG27ACDNG, Asus ROG STRIX XG27AQDMG … |
| `LenovoLegionUSBControllersGen7And8` | 7 | Lenovo Legion 5 Gen 10, Lenovo Legion 7 Gen 10, Lenovo Legion 7 Gen 7 … |
| `BloodyMouseControllers` | 5 | Bloody MP 50RS, Bloody W60 Pro, Bloody W70 Max … |
| `LenovoLegionUSBControllers` | 5 | Lenovo Legion 7 Gen 5, Lenovo Legion 7 Gen 6, Lenovo Legion 7S Gen 5 … |
| `RazerKrakenV3Controllers` | 5 | Razer Kraken Kitty Black Edition V2, Razer Kraken Kitty V2 Pro, Razer Kraken V3 … |
| `CoolerMasterV3Keyboards` | 4 | Cooler Master CK351, Cooler Master CK721, Cooler Master CK721 LINE … |
| `InstantMouseControllers` | 4 | Advanced GTA 250 USB Gaming Mouse, Anko KM43243952 USB Gaming Mouse, Anko KM43277483 USB Gaming Mouse … |
| `MSILaptop` | 4 | MSI GE68HX Keyboard, MSI GE68HX Lightbar, MSI Laptop Keyboard … |
| `RazerKrakenControllers` | 4 | Razer Kraken 7.1, Razer Kraken 7.1 Chroma, Razer Kraken 7.1 V2 … |
| `RazerKrakenV4Controllers` | 4 | Razer Kraken Kitty V3 Pro (Wired), Razer Kraken Kitty V3 Pro (Wireless), Razer Kraken V4 (Wired) … |
| `AsusAuraUSBHeadsetStand` | 3 | ASUS ROG Throne, ASUS ROG Throne QI, ASUS ROG Throne QI GUNDAM |
| `CoolerMasterARGBGen2A1` | 3 | Cooler Master ARGB Gen 2 A1, Cooler Master ARGB Gen 2 A1 Mini, Cooler Master ARGB Gen 2 A1 V2 |
| `CoolerMasterMouse` | 3 | Cooler Master MM530, Cooler Master MM720, Cooler Master MM730 |
| `CoolerMasterMousemats` | 3 | Cooler Master MP750 Large, Cooler Master MP750 Medium, Cooler Master MP750 XL |
| `CoolerMasterV1Keyboards` | 3 | Cooler Master MasterKeys Pro L, Cooler Master MasterKeys Pro L White, Cooler Master MasterKeys Pro S |
| `DasKeyboardControllers` | 3 | Das Keyboard 4Q RGB, Das Keyboard 5Q RGB, Das Keyboard 5QS RGB |
| `EVisionV2Keyboards` | 3 | EVision Keyboard 320F:5041, EVision Keyboard 320F:5055, KeebMonkey WK870 |
| `FnaticStreakKeyboard` | 3 | Fnatic Streak, Fnatic Streak65, Fnatic miniStreak |
| `GigabyteAorusLaptopBacklightControllers` | 3 | Gigabyte Aorus 15BKF Backlight, Gigabyte Aorus 16X Backlight, Gigabyte Aorus 17X Backlight |
| `GigabyteAorusLaptopKeyboardControllers` | 3 | Gigabyte Aorus 15BKF Keyboard, Gigabyte Aorus 16X Keyboard, Gigabyte Aorus 17X Keyboard |
| `HyperXAlloyOrigins60and65` | 3 | HyperX Alloy Origins 60, HyperX Alloy Origins 60 (HP), HyperX Alloy Origins 65 (HP) |
| `HyperXPulsefireFPSProControllers` | 3 | HyperX Pulsefire Core, HyperX Pulsefire Core (HP), HyperX Pulsefire FPS Pro |
| `RealtekBridgeControllers` | 3 | RTL9201, RTL9210, RTL9220 |
| `RoyuanLegacyKeyboardControllers` | 3 | Attack Shark K86 (USB Cable), Epomaker TH80 Pro (USB Cable), Epomaker TH80 Pro (USB Dongle) |
| `SinowealthMouse` | 3 | Everest GT-100 RGB, Glorious Model D / D-, Glorious Model O / O- |
| `AsusAuraCoreLaptopControllers` | 2 | ASUS ROG Strix SCAR 15, ASUS ROG Strix SCAR 17 |
| `AsusAuraUSBMousemats` | 2 | ASUS ROG Balteus, ASUS ROG Balteus Qi |
| `AsusAuraUSBRyuoAIO` | 2 | ASUS ROG Ryujin AIO, ASUS ROG Ryuo AIO |
| `AsusAuraUSBSpatha` | 2 | ASUS ROG Spatha Wired, ASUS ROG Spatha Wireless |
| `AsusROGAlly` | 2 | ASUS ROG Ally, ASUS ROG Ally X |
| `CoolerMasterGPU` | 2 | Cooler Master Radeon RX 6000 GPU, Cooler Master Radeon RX 6900 GPU |
| `CoolerMasterMonitor` | 2 | Cooler Master GM27-FQS ARGB Monitor, Cooler Master GM34-CWQ ARGB Monitor |
| `CorsairVoidControllers` | 2 | Corsair Void Pro USB, Corsair Void Pro Wireless |
| `DuckyKeyboardControllers` | 2 | Ducky One 2 RGB TKL, Ducky Shine 7/Ducky One 2 RGB |
| `EVGAKeyboardControllers` | 2 | EVGA Z15 Keyboard, EVGA Z20 Keyboard |
| `FractalDesignScapeControllers` | 2 | Fractal Design Scape, Fractal Design Scape (Wired) |
| `GMOW_Cable` | 2 | Glorious Model D / D- Wireless, Glorious Model O / O- Wireless |
| `GMOW_Dongle` | 2 | Glorious Model D / D- Wireless, Glorious Model O / O- Wireless |
| `GameSirControllers` | 2 | GameSir Nova 2 Lite, GameSir Nova 2 Lite (Wireless) |
| `HyperXAlloyElite2` | 2 | HyperX Alloy Elite 2, HyperX Alloy Elite 2 (HP) |
| `HyperXAlloyOrigins` | 2 | HyperX Alloy Origins, HyperX Alloy Origins (HP) |
| `HyperXAlloyOriginsCore` | 2 | HyperX Alloy Origins Core, HyperX Alloy Origins Core (HP) |
| `HyperXPulsefireDartControllers` | 2 | HyperX Pulsefire Dart (Wired), HyperX Pulsefire Dart (Wireless) |
| `HyperXPulsefireSurgeControllers` | 2 | HyperX Pulsefire Surge, HyperX Pulsefire Surge (HP) |
| `IonicoControllers` | 2 | Ionico Keyboard, Ionico Light Bar |
| `LogitechKeyboardG815` | 2 | Logitech G813 RGB Mechanical Gaming Keyboard, Logitech G815 RGB Mechanical Gaming Keyboard |
| `LogitechKeyboardG915` | 2 | Logitech G915 Wireless RGB Mechanical Gaming Keyboard, Logitech G915TKL Wireless RGB Mechanical Gaming Keyboard |
| `LogitechKeyboardG915Wired` | 2 | Logitech G915 Wireless RGB Mechanical Gaming Keyboard (Wired), Logitech G915TKL Wireless RGB Mechanical Gaming Keyboard (Wired) |
| `LogitechLightspeedReceiver` | 2 | Logitech G Powerplay Mousepad, Logitech Lightspeed Receiver |
| `LogitechMouseGPRO` | 2 | Logitech G Pro Gaming Mouse, Logitech G Pro HERO Gaming Mouse |
| `LogitechX56` | 2 | Logitech X56 Rhino Hotas Joystick, Logitech X56 Rhino Hotas Throttle |
| `MNTKeyboardControllers` | 2 | MNT Pocket Reform Keyboard, MNT Reform Keyboard |
| `NZXTKrakenControllers` | 2 | NZXT Kraken M2, NZXT Kraken X2 |
| `RedSquareKeyroxTKL` | 2 | Red Square Keyrox TKL, Red Square Keyrox TKL V2 |
| `RoccatKoneProAirControllers` | 2 | Roccat Kone Pro Air, Roccat Kone Pro Air (Wired) |
| `RoccatMouseControllers` | 2 | Roccat Kone Aimo, Roccat Kone Aimo 16K |
| `RoccatSenseAimoControllers` | 2 | Roccat Sense Aimo Mid, Roccat Sense Aimo XXL |
| `RoyuanAkkoKeyboardControllers` | 2 | Akko 3068B Plus / Dukharo VN66 (Vendor), Akko 3068B Plus / PC75B Plus |
| `SRGBmodsControllers` | 2 | SRGBMods LED Controller v1, SRGBmods Pico LED Controller |
| `ValkyrieKeyboardControllers` | 2 | Valkyrie VK99, Valkyrie VK99 Pro |
| `ViewSonicQG` | 2 | ViewSonic Monitor XG270QG, ViewSonic Monitor XG271QG |
| `AMDWraithPrismControllers` | 1 | AMD Wraith Prism |
| `AOCKeyboardControllers` | 1 | AOC GK500 |
| `AOCMouseControllers` | 1 | AOC GM500 |
| `AOCMousematControllers` | 1 | AOC AGON AMM700 |
| `AcerHIDControllers` | 1 | AcerNitroHidKeyboardController |
| `AlienwareAW3226QControllers` | 1 | Alienware AW3226Q |
| `AlienwareAW3423DWFControllers` | 1 | Alienware AW3423DWF |
| `AlienwareAW410KControllers` | 1 | Alienware AW410K |
| `AlienwareAW510KControllers` | 1 | Alienware AW510K |
| `AlienwareControllers` | 1 | Dell G Series LED Controller |
| `AlienwareMonitorControllers` | 1 | Alienware AW3225QF |
| `AnnePro2Controllers` | 1 | Anne Pro 2 |
| `AsusAuraCoreControllers` | 1 | ASUS Aura Core |
| `AsusAuraUSBLiquidCoolers` | 1 | ASUS ROG Strix LC III |
| `AsusAuraUSBROGStrixLC` | 1 | ASUS ROG Strix LC |
| `AsusAuraUSBStrixEvolve` | 1 | ASUS ROG Strix Evolve |
| `AsusAuraUSBTerminal` | 1 | ASUS ROG AURA Terminal |
| `AsusCerberusMech` | 1 | ASUS Cerberus Mech |
| `AsusSagarisKeyboard` | 1 | ASUS Sagaris GK1100 |
| `AsusStrixClaw` | 1 | ASUS ROG Strix Claw |
| `BloodyB820R` | 1 | Bloody B820R |
| `ClevoKeyboard8291` | 1 | Clevo Keyboard (ITE 8291) |
| `ClevoKeyboard829x` | 1 | Clevo Keyboard (ITE 829x) |
| `ClevoLightbarControllers` | 1 | CLEVO Lightbar |
| `CoolerMasterGD160` | 1 | Cooler Master GD160 ARGB Gaming Desk |
| `CoolerMasterMouse711` | 1 | Cooler Master MM711 |
| `CoolerMasterMouse712` | 1 | Cooler Master MM712 |
| `CoolerMasterRGB` | 1 | Cooler Master RGB |
| `CoolerMasterSmallARGB` | 1 | Cooler Master Small ARGB |
| `CorsairK55RGBPROXTControllers` | 1 | Corsair K55 RGB PRO XT |
| `Cougar700kEvo` | 1 | Cougar 700K EVO Gaming Keyboard |
| `CougarRevengerSTControllers` | 1 | Cougar Revenger ST |
| `CreativeSoundBlasterXG6Device` | 1 | Creative SoundBlasterX G6 |
| `CryorigH7QuadLumi` | 1 | CRYORIG H7 Quad Lumi |
| `DarkProjectKeyboardControllers` | 1 | Dark Project KD3B V2 |
| `DreamCheekyControllers` | 1 | Dream Cheeky Webmail Notifier |
| `DuckyOneSeriesControllers` | 1 | Ducky One Series RGB |
| `EKControllers` | 1 | EK Loop Connect |
| `EVGAX12` | 1 | EVGA X12 Gaming Mouse |
| `EdifierHaloControllers` | 1 | Edifier Halo Pixelbar |
| `ElgatoStreamDeckControllers` | 1 | Elgato Stream Deck MK.2 |
| `EndorfyKeyboards` | 1 | Endorfy Omnis |
| `GenesisXenon200` | 1 | Genesis Xenon 200 |
| `GigabyteAorusCPUCoolerControllers` | 1 | Gigabyte AORUS ATC800 |
| `GigabyteAorusMouseControllers` | 1 | Gigabyte Aorus M2 |
| `GigabyteAorusPCCaseControllers` | 1 | Gigabyte AORUS C300 GLASS |
| `GigabyteCastor3Controllers` | 1 | Gigabyte Aorus Waterforce X II 360 |
| `HPOmen30LController` | 1 | HP Omen 30L |
| `HYTEKeyboard` | 1 | HYTE Keeb TKL |
| `HoltekA070Controllers` | 1 | Holtek USB Gaming Mouse |
| `HyperXAlloyElite` | 1 | HyperX Alloy Elite RGB |
| `HyperXAlloyFPS` | 1 | HyperX Alloy FPS RGB |
| `HyperXEve1800` | 1 | HyperX Eve 1800 (HP) |
| `HyperXMicrophoneV2Controllers` | 1 | HyperX QuadCast 2 S |
| `HyperXOrigins2_65` | 1 | HyperX Origins 2 65 (HP) |
| `HyperXPulsefireHasteControllers` | 1 | HyperX Pulsefire Haste |
| `HyperXPulsefireRaidControllers` | 1 | HyperX Pulsefire Raid |
| `JGINYUEInternalUSBController` | 1 | JGINYUE Internal USB Controller |
| `JGINYUEInternalUSBV2Controller` | 1 | JGINYUE Internal USB ControllerV2 |
| `KeychronKeyboardControllers` | 1 | Keychron Gaming Keyboard 1 |
| `KlipschLuminaHIDControllers` | 1 | Klipsch ProMedia Lumina |
| `LGMonitorControllers` | 1 | LG 27GN950-B Monitor |
| `LegoDimensionsToypadBaseControllers` | 1 | Lego Dimensions Toypad Base |
| `LenovoLegionK500Controllers` | 1 | Lenovo Legion K500 |
| `LenovoLegionK510Controllers` | 1 | Lenovo Legion K510 Mini Pro |
| `LenovoLegionM300Controllers` | 1 | Lenovo Legion M300 |
| `LenovoMotherboardControllers` | 1 | Lenovo |
| `LexipMouseControllers` | 1 | Np93 ALPHA - Gaming Mouse |
| `LightSaltControllers` | 1 | LightSalt Peripherals |
| `LogitechG933` | 1 | Logitech G933 Lightsync Headset |
| `LogitechHIDPP20` | 1 | Logitech HID++ 2.0 |
| `LogitechKeyboardG213` | 1 | Logitech G213 |
| `LogitechKeyboardG915Receiver2` | 1 | Logitech G915 Wireless RGB Mechanical Gaming Keyboard (Receiver 2) |
| `LogitechMouseG203` | 1 | Logitech G203 Prodigy |
| `LogitechMouseG203L` | 1 | Logitech G203 Lightsync |
| `LogitechMouseG303` | 1 | Logitech G303 Daedalus Apex |
| `LogitechMouseG403` | 1 | Logitech G403 HERO |
| `LogitechMouseG600` | 1 | Logitech G600 Gaming Mouse |
| `LuxaforControllers` | 1 | Luxafor Flag |
| `MSI3ZoneControllers` | 1 | MSI 3-Zone Laptop |
| `MSIClutchGM11Controllers` | 1 | MSI Clutch GM11 controller |
| `MSIKeyboardController` | 1 | MSI Keyboard MS_1565 |
| `MSIMonitorController` | 1 | MSI Monitor (Gaming Controller) |
| `MSIOptixControllers` | 1 | MSI Optix controller |
| `MSIVigorGK30Controllers` | 1 | MSI Vigor GK30 controller |
| `MadCatzCyborgControllers` | 1 | MadCatz Cyborg Gaming Light |
| `MintakaKeyboardControllers` | 1 | VSG Mintaka |
| `Mountain60KeyboardControllers` | 1 | Mountain Everest 60 |
| `MountainKeyboardControllers` | 1 | Mountain Everest |
| `N5312AControllers` | 1 | N5312A USB Optical Mouse |
| `NZXTHue1Controllers` | 1 | NZXT Smart Device V1 |
| `NZXTMouseControllers` | 1 | NZXT Lift |
| `NvidiaESAControllers` | 1 | Nvidia ESA - Dell XPS 730x |
| `OKSKeyboardControllers` | 1 | OKS Optical Axis RGB |
| `PatriotViperMouseControllers` | 1 | Patriot Viper V550 |
| `PoseidonZRGBControllers` | 1 | Thermaltake Poseidon Z RGB |
| `RazerARGBControllers` | 1 | Razer Chroma Addressable RGB Controller |
| `RazerHanboControllers` | 1 | Razer Hanbo Chroma |
| `RealtekARGBControllers` | 1 | RTL9209 |
| `RobobloqLightStripController` | 1 | Robobloq Monitor Light Strip |
| `RoccatBurstCoreControllers` | 1 | Roccat Burst Core |
| `RoccatBurstProAirControllers` | 1 | Roccat Burst Pro Air |
| `RoccatBurstProControllers` | 1 | Roccat Burst Pro |
| `RoccatEloControllers` | 1 | Roccat Elo 7.1 |
| `RoccatHordeAimoKeyboardControllers` | 1 | Roccat Horde Aimo |
| `RoccatKoneProControllers` | 1 | Roccat Kone Pro |
| `RoccatKoneXPControllers` | 1 | Roccat Kone XP |
| `RoccatKoneXTDControllers` | 1 | Roccat Kone XTD |
| `RoccatKovaControllers` | 1 | Roccat Kova |
| `RoyuanGK68HEProKeyboardControllers` | 1 | Skyloong GK68HE Pro |
| `SayoDeviceController` | 1 | SayoDevice E1 |
| `SinowealthGenesisKeyboard` | 1 | Genesis Thor 300 |
| `SinowealthKeyboard10c` | 1 | Sinowealth Keyboard |
| `SkydimoHIDControllers` | 1 | Skydimo SK0902 |
| `SkyloongGK104Pro` | 1 | Skyloong GK104 Pro |
| `TecknetControllers` | 1 | Tecknet M008 |
| `ThingMBlink` | 1 | ThingM blink(1) mk2 |
| `TrustGXT114Controllers` | 1 | Trust GXT 114 |
| `TrustGXT180Controllers` | 1 | Trust GXT 180 |
| `TurtleBeachKP7Controllers` | 1 | Turtle Beach Command Series KP7 |
| `ViewSonicQC` | 1 | ViewSonic Monitor XG270QC |
| `WinbondGamingKeyboard` | 1 | Winbond Gaming Keyboard |
| `WiredEVGAMouse` | 1 | EVGA X20 Gaming Mouse |
| `WirelessEVGAMouse` | 1 | EVGA X20 USB Receiver |
| `WitmodKeyboard` | 1 | Witmod Keyboard |
| `XPGSummonerControllers` | 1 | XPG Summoner Gaming Keyboard |
| `ZETBladeOptical` | 1 | ZET Blade Optical |
| `ZalmanZSyncControllers` | 1 | Zalman Z Sync |
| `ZetFuryPro` | 1 | ZET Fury Pro |
