use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::{MixerCommand, Model};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct ChannelLayout {
    pub stereo: bool,
    pub label: Option<String>,
    pub label_color: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct BusLayout {
    pub label: Option<String>,
    pub channels: Vec<ChannelLayout>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Layout {
    version: u8,
    guid: String,
    model: String,
    pub buses: Vec<BusLayout>,
}

impl Layout {
    pub(super) fn new(model: Model, guid: &str, channels: usize) -> Self {
        Self {
            version: 1,
            guid: guid.to_owned(),
            model: model.name().to_owned(),
            buses: (0..4).map(|_| BusLayout {
                label: None,
                channels: vec![ChannelLayout::default(); channels],
            }).collect(),
        }
    }

    fn validate(&self, model: Model, guid: &str, channels: usize) -> Result<(), String> {
        if self.version != 1 || self.guid != guid || self.model != model.name()
            || self.buses.len() != 4
            || self.buses.iter().any(|bus| {
                bus.channels.len() != channels || bus.channels.iter().enumerate().any(|(i, channel)| {
                    channel.label_color.as_deref().is_some_and(|color| !crate::label_colors::is_valid_label_color(color))
                        || channel.stereo && (i + 1 >= channels || i > 0 && bus.channels[i - 1].stereo)
                })
            })
        {
            return Err("Invalid MOTU mixer layout identity, dimensions, links, or colors".to_owned());
        }
        Ok(())
    }

    pub fn load(model: Model, guid: &str, channels: usize) -> Result<Self, String> {
        let directory = crate::families::dice_eap::mixer::config_directory()?;
        Self::load_from(&directory, model, guid, channels)
    }

    fn load_from(directory: &Path, model: Model, guid: &str, channels: usize) -> Result<Self, String> {
        let path = layout_path(directory, guid)?;
        let layout = match fs::read(&path) {
            Ok(data) => serde_json::from_slice::<Self>(&data)
                .map_err(|error| format!("Invalid MOTU mixer layout {}: {error}", path.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::new(model, guid, channels),
            Err(error) => return Err(format!("Could not read MOTU mixer layout {}: {error}", path.display())),
        };
        layout.validate(model, guid, channels)?;
        Ok(layout)
    }

    pub fn save(&self, model: Model, guid: &str, channels: usize) -> Result<(), String> {
        let directory = crate::families::dice_eap::mixer::config_directory()?;
        self.save_to(&directory, model, guid, channels)
    }

    fn save_to(&self, directory: &Path, model: Model, guid: &str, channels: usize) -> Result<(), String> {
        self.validate(model, guid, channels)?;
        let path = layout_path(directory, guid)?;
        let data = serde_json::to_vec(self).map_err(|error| format!("Could not serialize MOTU mixer layout: {error}"))?;
        fs::create_dir_all(directory).map_err(|error| format!("Could not create configuration directory: {error}"))?;
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_nanos();
        let temporary = directory.join(format!(".motu-{}-{nonce}.tmp", std::process::id()));
        let result = (|| {
            let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
            file.write_all(&data)?;
            file.sync_all()?;
            fs::rename(&temporary, &path)
        })();
        if result.is_err() { let _ = fs::remove_file(&temporary); }
        result.map_err(|error| format!("Could not save MOTU mixer layout {}: {error}", path.display()))
    }

    pub fn apply(&mut self, command: &MixerCommand) -> Result<bool, String> {
        match command {
            MixerCommand::ChannelStereo { bus, channel, value } => {
                let channels = &mut self.buses.get_mut(*bus).ok_or("Invalid mixer bus")?.channels;
                let partner = channel.checked_add(1).ok_or("Invalid mixer channel")?;
                if partner >= channels.len()
                    || *channel > 0 && channels[*channel - 1].stereo
                    || *value && channels[partner].stereo
                {
                    return Err("Invalid or overlapping stereo input pair".to_owned());
                }
                channels[*channel].stereo = *value;
            }
            MixerCommand::ChannelLabel { bus, channel, value } => {
                let entry = self.buses.get_mut(*bus).and_then(|b| b.channels.get_mut(*channel)).ok_or("Invalid mixer channel")?;
                entry.label = value.as_ref().and_then(|value| {
                    let value = value.trim();
                    (!value.is_empty()).then(|| value.to_owned())
                });
            }
            MixerCommand::ChannelColor { bus, channel, value } => {
                if value.as_deref().is_some_and(|color| !crate::label_colors::is_valid_label_color(color)) {
                    return Err("Invalid channel label color".to_owned());
                }
                let entry = self.buses.get_mut(*bus).and_then(|b| b.channels.get_mut(*channel)).ok_or("Invalid mixer channel")?;
                entry.label_color = value.clone();
            }
            MixerCommand::BusLabel { bus, value } => {
                let entry = self.buses.get_mut(*bus).ok_or("Invalid mixer bus")?;
                entry.label = value.as_ref().and_then(|value| {
                    let value = value.trim();
                    (!value.is_empty()).then(|| value.to_owned())
                });
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub fn linked(&self, bus: usize, channel: usize) -> bool {
        self.buses.get(bus).and_then(|b| b.channels.get(channel)).is_some_and(|c| c.stereo)
    }
}

fn layout_path(directory: &Path, guid: &str) -> Result<PathBuf, String> {
    if guid.len() != 16 || !guid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Invalid MOTU hardware GUID".to_owned());
    }
    Ok(directory.join(format!("motu-{guid}-layout.json")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_bus_scoped_and_never_overlap() {
        let mut layout = Layout::new(Model::Ultralite, "0011223344556677", 4);
        layout.apply(&MixerCommand::ChannelStereo { bus: 0, channel: 0, value: true }).unwrap();
        assert!(layout.linked(0, 0));
        assert!(!layout.linked(1, 0));
        assert!(layout.apply(&MixerCommand::ChannelStereo { bus: 0, channel: 1, value: true }).is_err());
        assert!(layout.apply(&MixerCommand::ChannelStereo { bus: 0, channel: 3, value: true }).is_err());
        layout.apply(&MixerCommand::ChannelStereo { bus: 0, channel: 0, value: false }).unwrap();
        assert!(!layout.linked(0, 0));
    }

    #[test]
    fn layout_round_trips_and_rejects_mismatched_devices() {
        let guid = "0011223344556677";
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let directory = std::env::temp_dir().join(format!("firemix-motu-layout-{}-{nonce}", std::process::id()));
        let mut layout = Layout::new(Model::Ultralite, guid, 10);
        layout.apply(&MixerCommand::ChannelStereo { bus: 1, channel: 2, value: true }).unwrap();
        layout.apply(&MixerCommand::ChannelLabel { bus: 1, channel: 2, value: Some(" Keys ".into()) }).unwrap();
        layout.apply(&MixerCommand::ChannelColor { bus: 1, channel: 2, value: Some("teal".into()) }).unwrap();
        layout.apply(&MixerCommand::BusLabel { bus: 1, value: Some("Monitor".into()) }).unwrap();
        layout.save_to(&directory, Model::Ultralite, guid, 10).unwrap();
        let loaded = Layout::load_from(&directory, Model::Ultralite, guid, 10).unwrap();
        assert!(loaded.linked(1, 2));
        assert_eq!(loaded.buses[1].channels[2].label.as_deref(), Some("Keys"));
        assert_eq!(loaded.buses[1].channels[2].label_color.as_deref(), Some("teal"));
        assert_eq!(loaded.buses[1].label.as_deref(), Some("Monitor"));
        assert!(Layout::load_from(&directory, Model::Traveler, guid, 10).is_err());
        assert!(Layout::load_from(&directory, Model::Ultralite, guid, 9).is_err());
        assert!(Layout::load_from(&directory, Model::Ultralite, "../invalid", 10).is_err());
        assert!(layout.apply(&MixerCommand::ChannelColor { bus: 1, channel: 2, value: Some("invalid".into()) }).is_err());
        fs::remove_file(layout_path(&directory, guid).unwrap()).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
