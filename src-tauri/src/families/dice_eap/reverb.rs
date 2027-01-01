use std::sync::Mutex;

use firewire_dice_protocols::avid::{Mbox3Protocol, Mbox3SpecificParams, ReverbType};
use firewire_dice_protocols::tcat::extension::{
    caps_section::TcatExtensionCapsSectionOperation, ExtensionCaps, ExtensionSections,
    TcatExtensionOperation, TcatExtensionSectionParamsOperation,
    TcatExtensionSectionPartialMutableParamsOperation,
};
use hinawa::prelude::FwNodeExtManual;
use serde::{Deserialize, Serialize};

use crate::transport::{dice::DiceTransport, discovery};

const TIMEOUT_MS: u32 = 200;
static REVERB_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReverbAlgorithm {
    Room1, Room2, Room3, Hall1, Hall2, Plate, Delay, Echo,
}

impl From<ReverbType> for ReverbAlgorithm {
    fn from(value: ReverbType) -> Self {
        match value {
            ReverbType::Room1 => Self::Room1,
            ReverbType::Room2 => Self::Room2,
            ReverbType::Room3 => Self::Room3,
            ReverbType::Hall1 => Self::Hall1,
            ReverbType::Hall2 => Self::Hall2,
            ReverbType::Plate => Self::Plate,
            ReverbType::Delay => Self::Delay,
            ReverbType::Echo => Self::Echo,
        }
    }
}

impl From<ReverbAlgorithm> for ReverbType {
    fn from(value: ReverbAlgorithm) -> Self {
        match value {
            ReverbAlgorithm::Room1 => Self::Room1,
            ReverbAlgorithm::Room2 => Self::Room2,
            ReverbAlgorithm::Room3 => Self::Room3,
            ReverbAlgorithm::Hall1 => Self::Hall1,
            ReverbAlgorithm::Hall2 => Self::Hall2,
            ReverbAlgorithm::Plate => Self::Plate,
            ReverbAlgorithm::Delay => Self::Delay,
            ReverbAlgorithm::Echo => Self::Echo,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct ReverbState {
    algorithm: ReverbAlgorithm,
    return_level: u8,
    duration: u8,
    feedback: u8,
}

impl From<&Mbox3SpecificParams> for ReverbState {
    fn from(params: &Mbox3SpecificParams) -> Self {
        Self {
            algorithm: params.reverb_type.into(),
            return_level: params.reverb_volume,
            duration: params.reverb_duration,
            feedback: params.reverb_feedback,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ReverbCommand {
    Algorithm { value: ReverbAlgorithm },
    ReturnLevel { value: u8 },
    Duration { value: u8 },
    Feedback { value: u8 },
}

fn apply_command(params: &mut Mbox3SpecificParams, command: ReverbCommand) {
    match command {
        ReverbCommand::Algorithm { value } => params.reverb_type = value.into(),
        ReverbCommand::ReturnLevel { value } => params.reverb_volume = value,
        ReverbCommand::Duration { value } => params.reverb_duration = value,
        ReverbCommand::Feedback { value } => params.reverb_feedback = value,
    }
}

pub fn access(node: &str, guid: &str, command: Option<ReverbCommand>) -> Result<ReverbState, String> {
    let _guard = REVERB_LOCK.lock().map_err(|_| "Reverb lock is poisoned".to_owned())?;
    let device = discovery::inspect_device_path(node)?;
    if !device.reverb_available || device.guid.as_deref() != Some(guid) {
        return Err("Reverb device identity changed or controls are unavailable".to_owned());
    }
    let transport = DiceTransport::open(node)?;
    let rom = transport.node().config_rom()
        .map_err(|error| format!("Failed to verify reverb device identity: {error}"))?;
    if discovery::parse_guid(rom).as_deref() != Some(guid) {
        return Err("Reverb device identity changed; reconnect to the device".to_owned());
    }
    let mut sections = ExtensionSections::default();
    Mbox3Protocol::read_extension_sections(transport.request(), transport.node(), &mut sections, TIMEOUT_MS)
        .map_err(|error| format!("Failed to read reverb sections: {error}"))?;
    let mut caps = ExtensionCaps::default();
    Mbox3Protocol::read_extension_caps(transport.request(), transport.node(), &sections, &mut caps, TIMEOUT_MS)
        .map_err(|error| format!("Failed to read reverb capabilities: {error}"))?;
    let mut current = Mbox3SpecificParams::default();
    Mbox3Protocol::cache_extension_whole_params(transport.request(), transport.node(), &sections, &caps, &mut current, TIMEOUT_MS)
        .map_err(|error| format!("Failed to read reverb: {error}"))?;
    if let Some(command) = command {
        let mut next = current;
        apply_command(&mut next, command);
        Mbox3Protocol::update_extension_partial_params(
            transport.request(), transport.node(), &sections, &caps, &next, &mut current, TIMEOUT_MS,
        ).map_err(|error| format!("Failed to update reverb; refresh the device state: {error}"))?;
    }
    Ok((&current).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_change_only_the_requested_parameter() {
        let original = Mbox3SpecificParams {
            phantom_powering: true, output_trims: [12; 6], reverb_volume: 40,
            reverb_duration: 50, reverb_feedback: 60, ..Default::default()
        };
        let mut actual = original;
        apply_command(&mut actual, ReverbCommand::Feedback { value: 255 });
        let mut expected = original;
        expected.reverb_feedback = 255;
        assert_eq!(actual, expected);
        apply_command(&mut actual, ReverbCommand::Algorithm { value: ReverbAlgorithm::Echo });
        assert_eq!(actual.reverb_type, ReverbType::Echo);
        assert_eq!(ReverbAlgorithm::from(actual.reverb_type), ReverbAlgorithm::Echo);
    }

    #[test]
    fn invalid_commands_are_rejected() {
        assert!(serde_json::from_str::<ReverbCommand>(r#"{"type":"feedback","value":256}"#).is_err());
        assert!(serde_json::from_str::<ReverbCommand>(r#"{"type":"algorithm","value":"unknown"}"#).is_err());
    }
}
