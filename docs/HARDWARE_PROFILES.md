# Supported & Test Hardware Profiles

For current implementation and hardware testing status, see
[Device support](DEVICES.md). This document is a technical profile reference;
an upstream protocol module does not necessarily mean FireMix implements its controls.

All devices are identified via IEEE 1212 Config ROM (`vendor_id`, `model_id`) read from `/dev/fw*` via `hinawa::FwNode`.

## Group 1: TCAT DICE EAP (`firewire-dice-protocols`)
These 4 devices share the standard **DICE Extended Application Protocol (EAP)** (`tcat::extension`) for Mixer, Router, Peak meters, and Standalone flash storage, plus small vendor-specific sections.

1. **Presonus FireStudio Mobile** (Primary MVP Target)
   - Vendor ID: `0x000a92` | Model ID: `0x000011`
   - Protocol module: `firewire_dice_protocols::presonus::fstudio_mobile`
   - Features: 18x8 EAP mixer/router, stereo channel linking, output trim. No software-controlled preamps.

2. **M-Audio ProFire 2626**
   - Vendor ID: `0x000d6c` | Model ID: `0x000010` (verify via Config ROM)
   - Protocol module: `firewire_dice_protocols::maudio::profire2626`
   - Features: 26x26 EAP mixer/router, master volume knob assignment, optical port mode (ADAT/SPDIF), mute button.

3. **Focusrite Saffire PRO 26** (Grey chassis, DICE generation — NOT the older PRO 26 I/O)
   - Vendor ID: `0x00130e` | Model ID: `0x000012`
   - Protocol module: `firewire_dice_protocols::focusrite::saffirepro26`
   - Features: EAP mixer/router + Focusrite vendor block (Monitor Dim/Mute, HW/SW knob control, line/inst/pad switches).

4. **Focusrite Saffire PRO 40**
   - Vendor ID: `0x00130e` | Model ID: `0x000005` (observed Config ROM), `0x000007`, or `0x0000de` for other revisions
   - Protocol module: `firewire_dice_protocols::focusrite::saffirepro40`
   - Features: Same architecture as PRO 26, larger channel count (20x20), dual ADAT/SPDIF routing.

## Group 2: BridgeCo BeBoB (`firewire-bebob-protocols`)
Uses AV/C FCP (Function Control Protocol) transactions via `hinawa::FwFcp` instead of direct memory-mapped registers.

5. **Focusrite Saffire PRO 26 I/O** (Older silver/blue rack unit)
   - Vendor ID: `0x00130e` | Model ID: `0x000003`
   - Upstream protocol module: `firewire_bebob_protocols::focusrite::saffirepro26io`
   - FireMix recognizes this model but currently provides only a placeholder workspace, without device controls.

6. **M-Audio ProjectMix I/O**
   - Vendor ID: `0x000d6c` | Model ID: `0x010091`
   - Protocol module: `firewire_bebob_protocols::maudio::special`
   - Metering: analog, S/PDIF and ADAT inputs; analog, headphone and Aux outputs. DAW input meters are not provided by this protocol and are shown as unavailable.
   - Meter magnitudes are converted logarithmically relative to the protocol's maximum; zero is displayed as silence. If reading fails, controls remain usable and the interface marks meters unavailable.
   - Analog output Solo suppresses the other analog output only; headphone and Aux outputs remain independent. Output Mute preserves the underlying fader levels.
   - Headphone encoders adjust their respective output pairs. The saved Level encoder mode separately adjusts DAW returns, physical inputs, analog outputs, the Aux master, or input Aux sends. The former `output_bus` setting is restored as `analog_outputs`.
