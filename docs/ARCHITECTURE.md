# halo-iro architecture · Version 1.1

## Desktop and lighting processes

The Tauri v2 desktop app edits scenes and layouts. The tray menu can switch profiles and toggle lights after the main window closes. The app connects to the daemon through the Windows named pipe `\\.\pipe\halo-iro-ipc`. Requests and replies use versioned, newline-delimited JSON.

The Rust daemon owns the hardware and stores settings in `%APPDATA%\halo-iro\config.toml`. Each render tick has three parts.

1. Take a short lock on the scene and calculate the LED colors in canvas coordinates.
2. Release the scene lock and submit changed frames to the hardware. Each driver controls its own timing.
3. Reacquire the scene lock and record results for the current device set. A pending frame stays eligible for the next tick.

## Identify and calibrate

A passive 5 V ARGB splitter repeats the same signal on every port. The wizard pulses one header and dims the other channels so the user can see what is connected. The calibration preview marks the final LED in red. Count the LEDs on one fan and set the number of mirrored copies separately.

Hardware counts take priority in Auto mode. For passive headers the default is 12 LEDs for case fans, 16 for a cooler and 30 for a strip. A manual calibration survives category changes. Auto returns to the hardware or category count.

Resetting a device removes just that channel's mapping and override. A full reset replaces the configuration, clears hidden devices and rediscovers hardware with RAM access disabled. The setup checkbox controls whether onboarding opens again.

## Shared devices

The conflict scanner offers a choice to yield a device, request that another application close, or ignore a conflict. Windows Dynamic Lighting has its own priority settings. If a LampArray is unavailable, the app can open those settings.

RAM access requires explicit opt-in. Each SMBus transaction holds `Global\Access_SMBUS.HTP.Method`. See the [hardware notes](HARDWARE_PLAYBOOK.md) for read checks and write limits.

## Updates

The installer puts both binaries in the same Velopack package. The app checks GitHub about 30 seconds after launch and then every six hours. An open window shows the offer and waits for Update and restart. A hidden window installs and restarts on its own. A manual check works even with automatic checks disabled. Only the opt-in channel accepts GitHub prereleases or prerelease version tags. Both channels use the win feed and a full package for each version.

After verifying the size and SHA-256, the app pauses new IPC requests, asks the daemon to exit through its named pipe and waits on that server process. A timeout cancels installation. Velopack's Update.exe waits for the UI process before replacing the directory and restarting halo-iro. The startup tray refresh connects to the new daemon. Fast install and update hooks exit before the tray, hardware and elevation code runs.

Publish the tag as v followed by the full Cargo version, for example v1.0.0. Attach the installer, portable ZIP, full nupkg, RELEASES and releases.win.json together. A commit on main whose subject is `Release halo-iro vX.Y.Z`, matching the package version and `docs/release-vX.Y.Z.md`, publishes those five assets. Keep the win channel for prereleases and mark them as prereleases on GitHub.
