# Device support

**Tested** means hardware testing was reported; it does not imply that every
feature or hardware revision was tested. **Not confirmed** means hardware
testing has not been reported. Experimental devices have not been tested with
hardware.

## Supported devices

| Device | Family | State | Notes |
| --- | --- | --- | --- |
| M-Audio ProFire 2626 | DICE EAP | Tested | Mixer, matrix, router, and device-specific settings. |
| PreSonus FireStudio Mobile | DICE EAP | Tested | Mixer, matrix, and router. |
| Focusrite Saffire PRO 40 | DICE EAP | Tested | Mixer, matrix, router, monitor controls, and device-specific settings. |
| Focusrite Saffire PRO 26 | DICE EAP | Tested | Mixer, matrix, router, and monitor controls. This is the newer PRO 26, not the PRO 26 I/O. |
| M-Audio ProjectMix I/O | BeBoB | Tested | Mixer and meters; DAW input meters are unavailable. |
| Focusrite Saffire PRO 14 | DICE EAP | Not confirmed | Mixer, matrix, router, and monitor controls. |
| Avid Mbox 3 Pro | DICE EAP | Experimental, untested | Mixer, matrix, router, and reverb controls. |
| RME Fireface 400 | Fireface | Experimental, untested | Mixer and matrix; see the Fireface note below. |
| RME Fireface 800 | Fireface | Experimental, untested | Mixer and matrix; see the Fireface note below. |
| RME Fireface UCX | Fireface | Experimental, untested | Mixer and matrix; see the Fireface note below. |
| RME Fireface 802 | Fireface | Experimental, untested | Mixer and matrix; see the Fireface note below. |
| MOTU UltraLite (original FireWire) | MOTU | Experimental, untested | Four stereo mix buses and gain matrix; see the MOTU note below. |
| MOTU 828mkII | MOTU | Experimental, untested | Four stereo mix buses and gain matrix; see the MOTU note below. |
| MOTU 896HD | MOTU | Experimental, untested | Four stereo mix buses and gain matrix; see the MOTU note below. |
| MOTU Traveler | MOTU | Experimental, untested | Four stereo mix buses and gain matrix; see the MOTU note below. |

### Fireface

Opening a Fireface mixer clears its write-only matrix and restores the last
FireMix mixer state if available; on first use the matrix is silent. Hardware
output levels are set to 0 dB. Lower monitor volume before opening it. Clock
source changes can reset unreadable device settings; see the
[README](../README.md) for details.

### MOTU

The Mixer and Matrix control physical input levels for four stereo mix buses.
Playback channels, live meters, input trims, physical output levels, and effects
are not exposed. Mixer hardware state is not included in FireMix presets or
snapshots. Lower monitor volume before testing; mix and destination changes
affect audio immediately.

## Not supported

- **Focusrite Saffire PRO 26 I/O** (older BeBoB model): recognized, but its
  workspace is a placeholder without device controls. It is distinct from the
  tested DICE Saffire PRO 26.
- **RME Fireface UFX** (FireWire): not supported by the upstream protocol crate.
