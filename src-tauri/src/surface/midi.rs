use std::collections::BTreeMap;

use alsa::Direction;
use alsa::card;
use alsa::ctl::Ctl;
use alsa::rawmidi::{Info, Iter, Rawmidi};
use serde::Serialize;

const EAGAIN: i32 = 11;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SurfaceDevice {
    pub id: String,
    pub name: String,
}

/// Lists ALSA raw MIDI ports that can be both read and written.
pub fn list_devices() -> Result<Vec<SurfaceDevice>, String> {
    let mut devices = Vec::new();
    for card in card::Iter::new() {
        let card = card.map_err(|error| format!("Could not enumerate sound cards: {error}"))?;
        let card_name = card.get_name().unwrap_or_else(|_| format!("Card {}", card.get_index()));
        let Ok(ctl) = Ctl::from_card(&card, false) else { continue };
        // (device, subdevice) -> (has capture, has playback, name)
        let mut ports: BTreeMap<(i32, i32), (bool, bool, String)> = BTreeMap::new();
        for info in Iter::new(&ctl).flatten() {
            let entry = ports.entry((info.get_device(), info.get_subdevice())).or_default();
            match info.get_stream() {
                Direction::Capture => entry.0 = true,
                Direction::Playback => entry.1 = true,
            }
            entry.2 = port_name(&info, &card_name);
        }
        for ((device, subdevice), (capture, playback, name)) in ports {
            if capture && playback {
                devices.push(SurfaceDevice {
                    id: format!("hw:{},{device},{subdevice}", card.get_index()),
                    name,
                });
            }
        }
    }
    Ok(devices)
}

fn port_name(info: &Info, card_name: &str) -> String {
    match info.get_subdevice_name() {
        Ok(name) if !name.is_empty() => name,
        _ => card_name.to_owned(),
    }
}

pub struct MidiPort {
    input: Rawmidi,
    output: Rawmidi,
}

impl MidiPort {
    pub fn open(id: &str) -> Result<Self, String> {
        let input = Rawmidi::new(id, Direction::Capture, true)
            .map_err(|error| format!("Could not open MIDI input {id}: {error}"))?;
        let output = Rawmidi::new(id, Direction::Playback, true)
            .map_err(|error| format!("Could not open MIDI output {id}: {error}"))?;
        Ok(Self { input, output })
    }

    /// Non-blocking read; returns an empty slice when nothing is pending.
    pub fn read<'a>(&self, buffer: &'a mut [u8]) -> Result<&'a [u8], String> {
        match self.input.read(buffer) {
            Ok(count) => Ok(&buffer[..count]),
            Err(error) if error.errno() == EAGAIN => Ok(&buffer[..0]),
            Err(error) => Err(format!("MIDI read failed: {error}")),
        }
    }

    pub fn write(&self, mut data: &[u8]) -> Result<(), String> {
        let mut retries = 0;
        while !data.is_empty() {
            match self.output.write(data) {
                Ok(count) => { data = &data[count..]; retries = 0; }
                Err(error) if error.errno() == EAGAIN && retries < 50 => {
                    retries += 1;
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                Err(error) => return Err(format!("MIDI write failed: {error}")),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn listing_devices_does_not_fail() {
        let devices = super::list_devices().expect("list MIDI devices");
        eprintln!("{devices:?}");
    }
}
