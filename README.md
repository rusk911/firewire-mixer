# FireMix (Modern Linux FireWire Audio Interface Mixer)
Mixer for firewire audio interfaces

See [device support and testing status](docs/DEVICES.md) for the full list.

![FireMix main DICE EAP interface](img/main-mixer.png)
![FireMix main DICE EAP interface](img/monitor-bus.png)
![FireMix matrix DICE EAP interface](img/matrix.png)
![FireMix router DICE EAP interface](img/router.png)
![FireMix Saffire PRO 40 monitor tab](img/saffire_pro_40.png)
![FireMix main ProjectMix interface](img/projectmix.png)

Fireface 400, 800, UCX, and 802 support is experimental and has not been tested
with hardware. The FireWire UFX is not supported by the upstream protocol crate.

MOTU UltraLite (original FireWire), 828mkII, 896HD, and Traveler mixer support is
experimental and has not been tested with hardware. The Mixer and Matrix tabs
control the four stereo mix buses and their per-bus physical input levels; Mixer also
controls pan, mute, solo, bus levels, and bus destinations. Values are displayed
on a 0–100 scale, mapped to native 0–128 positions, not calibrated dB. The
matrix represents each stereo mix as one row; pan is controlled separately. Playback channels, live meters,
input trims, physical output levels, and effects are not exposed. Mixer state
is read from the hardware and is not included in FireMix presets or snapshots.
Adjacent inputs can be linked in the Mixer without changing their hardware
settings; subsequent linked adjustments affect both channels. Differing values
remain visible until adjusted. Input links, labels, and colors are saved per
device and bus on this computer; double-click a bus tab to rename it.
Double-click a fader to set maximum or pan to center; Alt-click sets minimum
and Ctrl-click sets 75%.
Use Refresh to read changes made on the device. Lower monitor volume before
testing: changing the mix or its destination affects audio immediately.

Avid Mbox 3 Pro support is experimental and has not been tested with hardware.
Its DICE mixer, matrix and router use the upstream device specification. The
Reverb tab controls the effect type, return level, duration and feedback on the
device's 0–255 scale. Use the Router tab to connect the reverb inputs and outputs;
reverb changes are written directly to the device and are not included in
FireMix presets or snapshots.
Built-in routing presets leave reverb disconnected. Check routing and lower
monitor volume before testing to avoid feedback.

Opening a Fireface mixer clears its write-only matrix, sets hardware outputs to
0 dB, and restores the last FireMix mixer state if one exists. On first use the
matrix is silent. Lower monitor volume before testing: restoring a saved mix
can produce sound. Mixer settings and labels are saved per device GUID; they
cannot be read back from the hardware. FX return meters are unavailable.

The sample rate is displayed read-only because the audio host controls it.
Clock-source changes are blocked while an ALSA PCM is open or its status is
unavailable. The device configuration is write-only: changing clock source can
reset unreadable settings such as phantom power, nominal levels and digital
routing to defaults. FireMix displays a warning before applying it.

## Download

You can download the latest version of Firewire Mixer from the [GitHub Releases](https://github.com/rusk911/firewire-mixer/releases) page.

## Installation (Ubuntu / Debian)

Firewire Mixer provides an APT repository for easy installation and updates.

Add the repository and install the application using the following commands:

```bash
# Install required dependencies
sudo apt update
sudo apt install -y curl gnupg

# Create the keyrings directory
sudo install -d -m 0755 /etc/apt/keyrings

# Download and install the repository signing key
curl -fsSL https://rusk911.github.io/firewire-mixer/firemix-archive-keyring.gpg \
  | sudo tee /etc/apt/keyrings/firemix.gpg > /dev/null

# Set key permissions
sudo chmod 644 /etc/apt/keyrings/firemix.gpg

# Add the APT repository
echo "deb [arch=amd64 signed-by=/etc/apt/keyrings/firemix.gpg] https://rusk911.github.io/firewire-mixer stable main" \
  | sudo tee /etc/apt/sources.list.d/firemix.list

# Update package lists
sudo apt update

# Install Firewire Mixer
sudo apt install firemix
```

### Updating

Once installed, Firewire Mixer can be updated along with your other system packages:

```bash
sudo apt update
sudo apt upgrade
```

### Supported Architecture

- `amd64` (x86_64)

## Installation (Arch Linux)

Firewire Mixer provides a signed `pacman` repository containing `firemix` and its `libhinawa-git` and `libhitaki-git` dependencies (which are installed automatically).

Add the repository signing key and repository entry, then install the package:

```bash
# Download, import, and locally sign the repository signing key
curl -fsSL https://rusk911.github.io/firewire-mixer/archlinux/firemix-archive-keyring.asc \
  -o /tmp/firemix-archive-keyring.asc
sudo pacman-key --add /tmp/firemix-archive-keyring.asc
sudo pacman-key --lsign-key "$(gpg --show-keys --with-colons /tmp/firemix-archive-keyring.asc | awk -F: '$1 == "fpr" { print $10; exit }')"
rm -f /tmp/firemix-archive-keyring.asc

# Add the repository to /etc/pacman.conf
printf '\n[firemix]\nServer = https://rusk911.github.io/firewire-mixer/archlinux/$arch\n' \
  | sudo tee -a /etc/pacman.conf

# Sync package databases and install Firewire Mixer and its dependencies
sudo pacman -Syu firemix
```

### Updating

Once installed, Firewire Mixer and its dependencies update alongside your other system packages:

```bash
sudo pacman -Syu
```

### Supported Architecture

- `x86_64`

## Ubuntu Build Dependencies

Install the system packages required to build the Tauri application:

```bash
sudo apt update
sudo apt install -y build-essential pkg-config curl wget file libssl-dev \
        libwebkit2gtk-4.1-dev libxdo-dev librsvg2-dev libayatana-appindicator3-dev \
        libhinawa-dev libhitaki-dev libasound2-dev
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
source, sample rate, and mixer display preferences (including **Hide unused**)
in `~/.config/firemix/<device_guid>.json` (or under
`$XDG_CONFIG_HOME/firemix` when configured). On startup or reconnection, a saved
configuration is applied to the matching device, overwriting its current settings.
Invalid or mismatched snapshots are rejected; a hardware error during restore can
leave settings partially applied and is reported by the application.
Sample rate and clock source are read-only while streaming is active; the device
status refreshes every two seconds. If status cannot be refreshed, these controls
remain read-only until communication is restored. If a
saved value differs while streaming is active, stop streaming manually and restart
FireMix to retry the restore; PipeWire is not stopped automatically.

In the Mixer tab, **Copy from…** below the master fader copies input channel
stereo links, labels and colors, pan/balance, faders, mute, and solo from another
visible bus with the same mono/stereo mode. Hidden inputs are copied too. The
destination master level and routing are unchanged; copying can change the audio
mix immediately.

The **Settings → Preset** section provides built-in routing/mixer presets and
user presets stored as `<device_guid>-<sample_rate>-<name>.json` beside the device
configuration. Loading a preset applies it to the device while continuing to use
the normal `<device_guid>.json` configuration. The last loaded user preset can be
overwritten with **Save** in the device tab bar or **Ctrl+S**; built-in presets
must be saved as a new user preset from the Preset section.

## Themes

Open **Settings → Appearance** from the tray to choose **Dark gray**, **Light
ivory**, **Blue aqua**, or **Green forest** (the default color scheme). Theme
changes apply immediately to all open FireMix windows. Channel label colors
remain independent of the application theme.

Use **Export selected theme as CSS** to save an editable copy in
`$XDG_CONFIG_HOME/firemix/themes/` (normally `~/.config/firemix/themes/`).
Select the exported theme in the Appearance page after editing; use **Reload
theme CSS** to apply later edits without restarting FireMix. Remote mixer pages
pick up the selected theme when refreshed.

## Remote mixer buses

Enable **Settings → System → Enable websockets server** to share the mixer buses
of an open DICE EAP device window. On the device's **Settings** tab, choose a
bus and scan its QR code with a phone or tablet on the same network. The browser opens that bus;
its tabs can switch to the other buses. Closing the device window disconnects
remote clients. Controls cover levels, balance, mute, solo and PFM; routing,
stereo links and label editing remain in the desktop application. Changes are
applied through the device window and saved with the mixer configuration.
Double-tap a remote fader to set it to maximum.
Channel and master level meters follow the desktop mixer, including PFM; meter
polling continues while the server is enabled even if another device tab is open.
On a touch screen, drag vertically on a fader to change its level or horizontally
to scroll the channel strips; a tap on a fader sets its level.
In landscape orientation, tap **Full screen** to hide browser chrome where the
browser supports the Fullscreen API. Browsers require a user gesture and do not
permit entering full screen automatically on rotation; some mobile browsers do
not support full screen for web pages. Turning back to portrait exits full screen
when it was entered using this button.

The server listens on all IPv4 interfaces on TCP port 17890 and uses unencrypted
HTTP and WebSocket connections without authentication. Anyone able to reach this
port can control the shared mixer, including from outside the local network if
network or firewall rules permit it. Enable it only on a trusted network. The QR
address is chosen automatically and may need to be replaced with another local
IPv4 address on computers with multiple network interfaces. Bus links may change
when the mixer configuration changes.

## Mackie Control surface

In **Settings → System** enable *Enable Mackie Control* and pick the MIDI port of the surface
(e.g. `ProjectMix MIDI 1`). The surface drives the last focused mixer window, even when another
application or the Settings window has focus. Focusing another mixer window transfers control;
closing the controlled window or leaving its Mixer tab releases it. The surface controls faders,
pan, mute, solo and SEL. The AUX1 button switches the encoders to the aux send and Pan back to pan (both have LEDs),
`<`/`>` bank by one channel and `<<`/`>>` by eight. The ProjectMix master fader is ignored; on DICE devices it is bound to the master fader of the
selected bus (the AUX1/Pan mode is forced to Pan there). The Monitor tab is not controlled. The ProjectMix
workspace reports channel names and peak meters to the surface. It needs `libasound2-dev` to build.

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

Build Debian and AppImage packages on Linux:

```bash
npm ci
./scripts/package-linux.sh
```

The script uses Tauri's release bundler and may download AppImage packaging tools
on its first run. By default, the packages are written to
`src-tauri/target/release/bundle/deb/` and
`src-tauri/target/release/bundle/appimage/`; `CARGO_TARGET_DIR` changes the
target directory. AppImages normally need FUSE 2 on the system where they run
(`libfuse2` or `libfuse2t64`, depending on the distribution). Build on a
distribution no newer than the oldest intended target to improve compatibility.
When running the AppImage, use **Settings → System → Add desktop integration**
to add FireMix to your application menu for the current user. If you move the
AppImage, use **Fix system integration** in the same place to update its launcher.
When a FireMix desktop entry is installed, **Settings → System → Launch on
system startup** enables or disables launching it at login for the current user.
In each device window, **Settings → Mixer → Open device window on startup**
opens that device if it is found by the first successful scan. **Start
minimized** applies to that device's window. Devices connected later can still
be opened from the tray.
The Debian package requires the `libhinawa4` and `libhitaki0` runtime packages to be available in
the target distribution's repositories.