# FireMix (Modern Linux FireWire Audio Interface Mixer)
Mixer for firewire audio interfaces
![FireMix main interface](img/main-mixer.png)

## Ubuntu Build Dependencies

Install the system packages required to build the Tauri application:

```bash
sudo apt update
sudo apt install -y build-essential pkg-config curl wget file libssl-dev \
        libwebkit2gtk-4.1-dev libxdo-dev librsvg2-dev libayatana-appindicator3-dev
```

`libwebkit2gtk-4.1-dev` provides the WebKitGTK, JavaScriptCoreGTK, and libsoup
development dependencies required by Tauri on Linux.

Check the Rust backend with:

```bash
cargo check --manifest-path src-tauri/Cargo.toml
```

Run the FireWire scanner without opening the GUI:

```bash
cargo run --manifest-path src-tauri/Cargo.toml --bin scan
```

Inspect the live DICE EAP matrix dimensions and port labels without changing hardware:

```bash
cargo run --manifest-path src-tauri/Cargo.toml --bin scan -- --matrix
```

Launch the desktop application:

```bash
npm run tauri:dev
```

## DICE Configuration

For DICE EAP devices, FireMix stores the mixer, matrix, router, nickname, clock
source, and sample rate in `~/.config/firemix/<device_guid>.json` (or under
`$XDG_CONFIG_HOME/firemix` when configured). On startup or reconnection, a saved
configuration is applied to the matching device, overwriting its current settings.
Invalid or mismatched snapshots are rejected; a hardware error during restore can
leave settings partially applied and is reported by the application.
Sample rate and clock source are changed only when streaming is inactive. If a
saved value differs while streaming is active, stop streaming manually and restart
FireMix to retry the restore; PipeWire is not stopped automatically.

## Monitor

The Monitor tab is available for Focusrite Saffire PRO 14, PRO 26 and PRO 40
DICE interfaces. Output levels use the device's relative 0–127 scale, shown as
percentages, rather than unverified dB values. Disable sets an output to maximum
and clears Mute, per fader Dim and GD, disconnecting the output from hardware
Dim and Mute. Reenabling restores the previous fader level, balance, Mute, Dim
and GD settings. Monitor settings, including disabled-output settings, stereo
links and balance, are saved in the device configuration and restored on
reconnection. Per fader Dim reduces the relative value by 20% and is unavailable
while an output is disabled or hardware control is active. Use the mouse wheel
to adjust a fader, double-click for maximum, or Alt+click for minimum.

Monitor meters estimate post-fader peaks using the relative output value as a
linear amplitude coefficient. This is not a calibrated dB reading: the device
does not document the relationship between its output values and attenuation.
The meters account for per-fader Dim and Mute and hardware Mute assignments;
the device's fixed Group Dim attenuation is unknown and is not included.

GD assigns an output to both the device's Group Dim and hardware Mute group.
Group Dim attenuation is fixed by the device; the available protocol does not
provide a depth control. Hardware control is available only on PRO 40, follows
the device encoder, and clears per fader Dim on enabled outputs. As with other FireWire writes, a
failed operation may leave a partially updated device; check its levels after an
error or reconnection.

Run the Mixer math tests with Node.js 22.6 or newer:

```bash
npm run test:mixer
```

Build the desktop application for release:

```bash
npm run tauri:build
```