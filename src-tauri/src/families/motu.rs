use firewire_motu_protocols::{
    register_dsp::{
        MotuRegisterDspMixerMonauralSourceSpecification,
        RegisterDspMixerMonauralSourceState, RegisterDspMixerOutputState,
    },
    version_2::{F828mk2Protocol, F896hdProtocol, TravelerProtocol, UltraliteProtocol},
    MotuPartiallyUpdatableParamsOperation, MotuWhollyCacheableParamsOperation, TargetPort,
};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

use crate::transport::{dice::DiceTransport, discovery};

mod layout;
use layout::Layout;

pub struct Driver;

impl super::DeviceFamilyDriver for Driver {
    fn family(&self) -> super::DeviceFamily { super::DeviceFamily::Motu }

    fn supports(&self, device: &discovery::DeviceInfo) -> bool {
        device.supported && device.protocol.as_deref() == Some("MOTU")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    Ultralite,
    F828mk2,
    F896hd,
    Traveler,
}

impl Model {
    pub fn from_id(id: u32) -> Option<Self> {
        match id {
            0x0d => Some(Self::Ultralite),
            0x03 => Some(Self::F828mk2),
            0x05 => Some(Self::F896hd),
            0x09 => Some(Self::Traveler),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ultralite => "MOTU UltraLite",
            Self::F828mk2 => "MOTU 828mkII",
            Self::F896hd => "MOTU 896HD",
            Self::Traveler => "MOTU Traveler",
        }
    }
}

#[derive(Serialize)]
pub struct OptionLabel {
    value: usize,
    label: String,
}

#[derive(Serialize)]
pub struct Channel {
    label: String,
    gain: u8,
    pan: u8,
    mute: bool,
    solo: bool,
    stereo: bool,
    custom_label: Option<String>,
    label_color: Option<String>,
}

#[derive(Serialize)]
pub struct Bus {
    label: String,
    destination: usize,
    gain: u8,
    mute: bool,
    channels: Vec<Channel>,
}

#[derive(Serialize)]
pub struct MixerState {
    name: String,
    guid: String,
    destinations: Vec<OptionLabel>,
    buses: Vec<Bus>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MixerCommand {
    ChannelGain { bus: usize, channel: usize, value: u8 },
    ChannelPan { bus: usize, channel: usize, value: u8 },
    ChannelMute { bus: usize, channel: usize, value: bool },
    ChannelSolo { bus: usize, channel: usize, value: bool },
    BusGain { bus: usize, value: u8 },
    BusMute { bus: usize, value: bool },
    BusDestination { bus: usize, value: usize },
    ChannelStereo { bus: usize, channel: usize, value: bool },
    ChannelLabel { bus: usize, channel: usize, value: Option<String> },
    ChannelColor { bus: usize, channel: usize, value: Option<String> },
    BusLabel { bus: usize, value: Option<String> },
    PairGain { bus: usize, channel: usize, value: u8 },
    PairPan { bus: usize, channel: usize, value: u8 },
    PairMute { bus: usize, channel: usize, value: bool },
    PairSolo { bus: usize, channel: usize, value: bool },
}

#[derive(Default)]
pub struct Sessions(Mutex<()>);

trait Protocol:
    MotuRegisterDspMixerMonauralSourceSpecification
    + MotuWhollyCacheableParamsOperation<RegisterDspMixerMonauralSourceState>
    + MotuWhollyCacheableParamsOperation<RegisterDspMixerOutputState>
    + MotuPartiallyUpdatableParamsOperation<RegisterDspMixerMonauralSourceState>
    + MotuPartiallyUpdatableParamsOperation<RegisterDspMixerOutputState>
{}

impl<T> Protocol for T where
    T: MotuRegisterDspMixerMonauralSourceSpecification
        + MotuWhollyCacheableParamsOperation<RegisterDspMixerMonauralSourceState>
        + MotuWhollyCacheableParamsOperation<RegisterDspMixerOutputState>
        + MotuPartiallyUpdatableParamsOperation<RegisterDspMixerMonauralSourceState>
        + MotuPartiallyUpdatableParamsOperation<RegisterDspMixerOutputState>
{}

impl Sessions {
    pub fn access(&self, node: &str, guid: Option<&str>, command: Option<MixerCommand>) -> Result<MixerState, String> {
        let _guard = self.0.lock().map_err(|_| "MOTU mixer lock poisoned".to_owned())?;
        let device = discovery::inspect_device_path(node)?;
        if device.family != Some(super::DeviceFamily::Motu) {
            return Err("Not a supported MOTU mixer".to_owned());
        }
        let actual_guid = device.guid.as_deref().ok_or("MOTU device has no valid GUID")?;
        if guid.is_some_and(|expected| expected != actual_guid) {
            return Err("The FireWire device at this path has changed".to_owned());
        }
        let model = device.model_id.and_then(Model::from_id).ok_or("Unsupported MOTU model")?;
        let transport = DiceTransport::open(node)?;
        use hinawa::prelude::FwNodeExtManual;
        let rom = transport.node().config_rom().map_err(|e| format!("Could not verify MOTU device: {e}"))?;
        if discovery::parse_guid(rom).as_deref() != Some(actual_guid) {
            return Err("The FireWire device at this path has changed".to_owned());
        }
        match model {
            Model::Ultralite => access::<UltraliteProtocol>(&transport, model, actual_guid, command),
            Model::F828mk2 => access::<F828mk2Protocol>(&transport, model, actual_guid, command),
            Model::F896hd => access::<F896hdProtocol>(&transport, model, actual_guid, command),
            Model::Traveler => access::<TravelerProtocol>(&transport, model, actual_guid, command),
        }
    }
}

fn port_label(port: TargetPort) -> String {
    match port {
        TargetPort::Disabled => "Disabled".into(),
        TargetPort::Analog(n) => format!("Analog {}", n + 1),
        TargetPort::AnalogPair(n) => format!("Analog {} / {}", n * 2 + 1, n * 2 + 2),
        TargetPort::AesEbu(n) => format!("AES/EBU {}", n + 1),
        TargetPort::AesEbuPair => "AES/EBU 1 / 2".into(),
        TargetPort::Phone(n) => format!("Phones {}", n + 1),
        TargetPort::PhonePair => "Phones".into(),
        TargetPort::Main(n) => format!("Main {}", n + 1),
        TargetPort::MainPair => "Main".into(),
        TargetPort::Spdif(n) => format!("S/PDIF {}", n + 1),
        TargetPort::SpdifPair => "S/PDIF 1 / 2".into(),
        TargetPort::Adat(n) => format!("ADAT {}", n + 1),
        TargetPort::AdatPair(n) => format!("ADAT {} / {}", n * 2 + 1, n * 2 + 2),
        TargetPort::OpticalA(n) => format!("Optical A {}", n + 1),
        TargetPort::OpticalB(n) => format!("Optical B {}", n + 1),
        TargetPort::OpticalAPair(n) => format!("Optical A {} / {}", n * 2 + 1, n * 2 + 2),
        TargetPort::OpticalBPair(n) => format!("Optical B {} / {}", n * 2 + 1, n * 2 + 2),
        TargetPort::Analog6Pairs => "Analog 1–12".into(),
        TargetPort::Analog8Pairs => "Analog 1–16".into(),
    }
}

const TIMEOUT_MS: u32 = 200;

fn access<P: Protocol>(transport: &DiceTransport, model: Model, guid: &str, command: Option<MixerCommand>) -> Result<MixerState, String> {
    let mut req = transport.request().clone();
    let mut node = transport.node().clone();
    let mut sources = P::create_mixer_monaural_source_state();
    let mut outputs = RegisterDspMixerOutputState::default();
    <P as MotuWhollyCacheableParamsOperation<RegisterDspMixerMonauralSourceState>>::cache_wholly(
        &mut req, &mut node, &mut sources, TIMEOUT_MS,
    ).map_err(|e| format!("Could not read MOTU mixer sources: {e}"))?;
    <P as MotuWhollyCacheableParamsOperation<RegisterDspMixerOutputState>>::cache_wholly(
        &mut req, &mut node, &mut outputs, TIMEOUT_MS,
    ).map_err(|e| format!("Could not read MOTU mixer outputs: {e}"))?;
    let mut layout = Layout::load(model, guid, P::MIXER_SOURCES.len())?;
    let initial = build_state::<P>(model, guid, &sources, &outputs, &layout)?;

    if let Some(command) = command {
        if layout.apply(&command)? {
            layout.save(model, guid, P::MIXER_SOURCES.len())?;
            return build_state::<P>(model, guid, &sources, &outputs, &layout);
        }
        let mut next_sources = sources.clone();
        let mut next_outputs = outputs;
        apply_command::<P>(&mut next_sources, &mut next_outputs, &layout, command)?;
        <P as MotuPartiallyUpdatableParamsOperation<RegisterDspMixerMonauralSourceState>>::update_partially(
            &mut req, &mut node, &mut sources, next_sources, TIMEOUT_MS,
        ).map_err(|e| format!("Could not update MOTU mixer source; changes may be partially applied: {e}"))?;
        <P as MotuPartiallyUpdatableParamsOperation<RegisterDspMixerOutputState>>::update_partially(
            &mut req, &mut node, &mut outputs, next_outputs, TIMEOUT_MS,
        ).map_err(|e| format!("Could not update MOTU mixer output; changes may be partially applied: {e}"))?;
        outputs = next_outputs;
        build_state::<P>(model, guid, &sources, &outputs, &layout)
    } else {
        Ok(initial)
    }
}

fn apply_command<P: Protocol>(sources: &mut RegisterDspMixerMonauralSourceState, outputs: &mut RegisterDspMixerOutputState, layout: &Layout, command: MixerCommand) -> Result<(), String> {
    let channel = |bus: usize, channel: usize| {
        if bus >= sources.0.len() || channel >= P::MIXER_SOURCES.len() {
            Err("Invalid mixer channel".to_owned())
        } else { Ok((bus, channel)) }
    };
    let bus = |bus: usize| if bus < outputs.volume.len() { Ok(bus) } else { Err("Invalid mixer bus".to_owned()) };
    let level = |value: u8| if value <= 128 { Ok(value) } else { Err("Mixer value must be between 0 and 128".to_owned()) };
    let pair = |bus: usize, col: usize| {
        let (_, col) = channel(bus, col)?;
        let right = col.checked_add(1).filter(|right| *right < P::MIXER_SOURCES.len())
            .ok_or("Invalid stereo input pair")?;
        if !layout.linked(bus, col) { return Err("Input channels are not linked".to_owned()); }
        Ok((bus, col, right))
    };
    match command {
        MixerCommand::ChannelGain { bus, channel: col, value } => { let (b, c) = channel(bus, col)?; sources.0[b].gain[c] = level(value)?; }
        MixerCommand::ChannelPan { bus, channel: col, value } => { let (b, c) = channel(bus, col)?; sources.0[b].pan[c] = level(value)?; }
        MixerCommand::ChannelMute { bus, channel: col, value } => { let (b, c) = channel(bus, col)?; sources.0[b].mute[c] = value; }
        MixerCommand::ChannelSolo { bus, channel: col, value } => { let (b, c) = channel(bus, col)?; sources.0[b].solo[c] = value; }
        MixerCommand::BusGain { bus: b, value } => outputs.volume[bus(b)?] = level(value)?,
        MixerCommand::BusMute { bus: b, value } => outputs.mute[bus(b)?] = value,
        MixerCommand::BusDestination { bus: b, value } => {
            outputs.destination[bus(b)?] = *P::MIXER_OUTPUT_DESTINATIONS.get(value).ok_or("Invalid mixer destination")?;
        }
        MixerCommand::PairGain { bus, channel, value } => {
            let (b, left, right) = pair(bus, channel)?;
            let value = level(value)?;
            sources.0[b].gain[left] = value;
            sources.0[b].gain[right] = value;
        }
        MixerCommand::PairPan { bus, channel, value } => {
            let (b, left, right) = pair(bus, channel)?;
            let value = level(value)?;
            sources.0[b].pan[left] = value.saturating_sub(64) * 2;
            sources.0[b].pan[right] = value.min(64) * 2;
        }
        MixerCommand::PairMute { bus, channel, value } => {
            let (b, left, right) = pair(bus, channel)?;
            sources.0[b].mute[left] = value;
            sources.0[b].mute[right] = value;
        }
        MixerCommand::PairSolo { bus, channel, value } => {
            let (b, left, right) = pair(bus, channel)?;
            sources.0[b].solo[left] = value;
            sources.0[b].solo[right] = value;
        }
        MixerCommand::ChannelStereo { .. } | MixerCommand::ChannelLabel { .. }
        | MixerCommand::ChannelColor { .. } | MixerCommand::BusLabel { .. } => {
            return Err("Layout command cannot update hardware".to_owned());
        }
    }
    Ok(())
}

fn build_state<P: Protocol>(model: Model, guid: &str, sources: &RegisterDspMixerMonauralSourceState, outputs: &RegisterDspMixerOutputState, layout: &Layout) -> Result<MixerState, String> {
    if outputs.volume.iter().any(|&value| value > 128)
        || sources.0.iter().any(|source| source.gain.iter().chain(&source.pan).any(|&value| value > 128)) {
        return Err("MOTU device returned an invalid mixer value".to_owned());
    }
    let destinations = P::MIXER_OUTPUT_DESTINATIONS.iter().copied().enumerate()
        .map(|(value, port)| OptionLabel { value, label: port_label(port) }).collect();
    let buses = sources.0.iter().enumerate().map(|(index, source)| {
        let destination = P::MIXER_OUTPUT_DESTINATIONS.iter().position(|port| *port == outputs.destination[index])
            .ok_or("Invalid mixer destination returned by device")?;
        let channels = P::MIXER_SOURCES.iter().copied().enumerate().map(|(i, port)| Channel {
            label: match (model, port) {
                (Model::F828mk2, TargetPort::Analog(n @ 8..=9)) => format!("Mic {}", n - 7),
                _ => port_label(port),
            }, gain: source.gain[i], pan: source.pan[i],
            mute: source.mute[i], solo: source.solo[i],
            stereo: layout.buses[index].channels[i].stereo,
            custom_label: layout.buses[index].channels[i].label.clone(),
            label_color: layout.buses[index].channels[i].label_color.clone(),
        }).collect();
        Ok(Bus { label: layout.buses[index].label.clone().unwrap_or_else(|| format!("Mix {}", index + 1)), destination, gain: outputs.volume[index], mute: outputs.mute[index], channels })
    }).collect::<Result<Vec<_>, String>>()?;
    Ok(MixerState { name: model.name().into(), guid: guid.into(), destinations, buses })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ultralite_layout_and_control_updates_match_protocol() {
        let mut sources = UltraliteProtocol::create_mixer_monaural_source_state();
        let mut outputs = RegisterDspMixerOutputState::default();
        let layout = Layout::new(Model::Ultralite, "test", 10);
        let state = build_state::<UltraliteProtocol>(Model::Ultralite, "test", &sources, &outputs, &layout).unwrap();
        assert_eq!(state.buses.len(), 4);
        assert_eq!(state.buses[0].channels.len(), 10);
        assert_eq!(state.buses[0].channels[8].label, "S/PDIF 1");
        assert_eq!(state.destinations[6].label, "Main");
        apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
            MixerCommand::ChannelGain { bus: 2, channel: 8, value: 91 }).unwrap();
        apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
            MixerCommand::BusDestination { bus: 2, value: 6 }).unwrap();
        assert_eq!(sources.0[2].gain[8], 91);
        assert_eq!(sources.0[1].gain[8], 0);
        assert_eq!(outputs.destination[2], TargetPort::MainPair);
    }

    #[test]
    fn rejects_out_of_range_commands_and_hardware_values() {
        let mut sources = UltraliteProtocol::create_mixer_monaural_source_state();
        let mut outputs = RegisterDspMixerOutputState::default();
        let layout = Layout::new(Model::Ultralite, "test", 10);
        assert!(apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
            MixerCommand::ChannelPan { bus: 4, channel: 0, value: 64 }).is_err());
        assert!(apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
            MixerCommand::ChannelGain { bus: 0, channel: 10, value: 64 }).is_err());
        assert!(apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
            MixerCommand::BusGain { bus: 0, value: 129 }).is_err());
        assert!(apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
            MixerCommand::BusDestination { bus: 0, value: 8 }).is_err());
        sources.0[0].pan[0] = 129;
        assert!(build_state::<UltraliteProtocol>(Model::Ultralite, "test", &sources, &outputs, &layout).is_err());
    }

    #[test]
    fn profiles_use_model_specific_sources_and_destinations() {
        let mk2 = build_state::<F828mk2Protocol>(Model::F828mk2, "test",
            &F828mk2Protocol::create_mixer_monaural_source_state(), &RegisterDspMixerOutputState::default(),
            &Layout::new(Model::F828mk2, "test", F828mk2Protocol::MIXER_SOURCES.len())).unwrap();
        assert_eq!(mk2.buses[0].channels.len(), 20);
        assert_eq!(mk2.buses[0].channels[8].label, "Mic 1");
        let traveler = build_state::<TravelerProtocol>(Model::Traveler, "test",
            &TravelerProtocol::create_mixer_monaural_source_state(), &RegisterDspMixerOutputState::default(),
            &Layout::new(Model::Traveler, "test", TravelerProtocol::MIXER_SOURCES.len())).unwrap();
        assert_eq!(traveler.buses[0].channels[8].label, "AES/EBU 1");
        let hd = build_state::<F896hdProtocol>(Model::F896hd, "test",
            &F896hdProtocol::create_mixer_monaural_source_state(), &RegisterDspMixerOutputState::default(),
            &Layout::new(Model::F896hd, "test", F896hdProtocol::MIXER_SOURCES.len())).unwrap();
        assert_eq!(hd.buses[0].channels.len(), 18);
        assert_eq!(hd.buses[0].channels[10].label, "ADAT 1");
        assert_eq!(Model::from_id(0x15), None);
    }

    #[test]
    fn paired_commands_require_link_and_apply_native_balance() {
        let mut sources = UltraliteProtocol::create_mixer_monaural_source_state();
        let mut outputs = RegisterDspMixerOutputState::default();
        let mut layout = Layout::new(Model::Ultralite, "test", 10);
        let before = sources.clone();
        layout.apply(&MixerCommand::ChannelStereo { bus: 0, channel: 0, value: true }).unwrap();
        assert_eq!(sources.0[0].gain, before.0[0].gain);
        assert!(apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
            MixerCommand::PairGain { bus: 1, channel: 0, value: 30 }).is_err());
        assert!(apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
            MixerCommand::PairGain { bus: 0, channel: 9, value: 30 }).is_err());
        assert!(apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
            MixerCommand::PairPan { bus: 0, channel: 0, value: 129 }).is_err());
        for (value, left, right) in [(0, 0, 0), (64, 0, 128), (128, 128, 128)] {
            apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
                MixerCommand::PairPan { bus: 0, channel: 0, value }).unwrap();
            assert_eq!((sources.0[0].pan[0], sources.0[0].pan[1]), (left, right));
        }
        apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
            MixerCommand::PairGain { bus: 0, channel: 0, value: 91 }).unwrap();
        assert_eq!((sources.0[0].gain[0], sources.0[0].gain[1]), (91, 91));
        apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
            MixerCommand::PairMute { bus: 0, channel: 0, value: true }).unwrap();
        assert!(sources.0[0].mute[0] && sources.0[0].mute[1]);
        apply_command::<UltraliteProtocol>(&mut sources, &mut outputs, &layout,
            MixerCommand::PairSolo { bus: 0, channel: 0, value: true }).unwrap();
        assert!(sources.0[0].solo[0] && sources.0[0].solo[1]);
    }
}
