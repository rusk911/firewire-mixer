use std::collections::HashMap;
use std::sync::Mutex;

use firewire_dice_protocols::focusrite::{
    OutGroupState, SaffireproOutGroupSpecification, spro14::SPro14Protocol,
    spro26::SPro26Protocol, spro40::SPro40Protocol,
};
use firewire_dice_protocols::tcat::extension::{
    ExtensionCaps, ExtensionSections,
    TcatExtensionSectionParamsOperation, TcatExtensionSectionPartialMutableParamsOperation,
};
use serde::{Deserialize, Serialize};
use hinawa::prelude::FwNodeExtManual;

use super::matrix::{ProtocolKind, device_protocol};
use crate::transport::{dice::DiceTransport, discovery};

const TIMEOUT: u32 = 200;

#[derive(Clone, Debug, Serialize)]
pub struct MonitorChannel {
    pub level: u8,
    pub enabled: bool,
    pub muted: bool,
    pub dim: bool,
    pub group_dim: bool,
    pub group_mute: bool,
    pub meter_port: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct MonitorState {
    pub node: String,
    pub channels: Vec<MonitorChannel>,
    pub group_dim: bool,
    pub hardware_mute: bool,
    pub hardware_control_available: bool,
    pub hardware_control: bool,
    pub stereo: Vec<bool>,
    pub balance: Vec<f32>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MonitorCommand {
    Level { channels: Vec<usize>, levels: Vec<u8>, #[serde(default)] balance: Option<f32> },
    Enable { channels: Vec<usize>, enabled: bool },
    Mute { channels: Vec<usize>, muted: bool },
    Dim { channels: Vec<usize>, dim: bool },
    GroupAssignment { channels: Vec<usize>, assigned: bool },
    GroupDim { enabled: bool },
    HardwareMute { enabled: bool },
    HardwareControl { enabled: bool },
    Stereo { pair: usize, enabled: bool },
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SavedMonitorChannel {
    pub level: u8,
    pub enabled: bool,
    pub muted: bool,
    pub dim: bool,
    pub group_dim: bool,
    pub group_mute: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct SavedMonitor {
    pub channels: Vec<SavedMonitorChannel>,
    pub stereo: Vec<bool>,
    pub balance: Vec<f32>,
    pub group_dim: bool,
    pub hardware_mute: bool,
    pub hardware_control: bool,
}

impl SavedMonitor {
    pub fn validate(&self, vendor: u32, model: u32) -> Result<(), String> {
        let count = match (vendor, model) {
            (0x00130e, 0x000009) => 4,
            (0x00130e, 0x000012) => 6,
            (0x00130e, 0x000005 | 0x000007 | 0x0000de) => 10,
            _ => return Err("Saved monitor is unsupported on this device".to_owned()),
        };
        if self.channels.len() != count || self.stereo.len() != count / 2 || self.balance.len() != count / 2
            || self.channels.iter().any(|channel| channel.level > 127)
            || self.balance.iter().any(|value| !value.is_finite() || !(-1.0..=1.0).contains(value))
            || (self.hardware_control && count != 10)
        {
            return Err("Saved monitor contains invalid channel settings".to_owned());
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Session {
    protocol: Option<ProtocolKind>,
    guid: Option<String>,
    levels: Vec<u8>,
    enabled: Vec<bool>,
    dims: Vec<bool>,
    saved_mutes: Vec<bool>,
    saved_dim_groups: Vec<bool>,
    saved_mute_groups: Vec<bool>,
    stereo: Vec<bool>,
    balance: Vec<f32>,
    group_dim: bool,
    hardware_mute: bool,
    hardware_control: bool,
}

#[derive(Default)]
pub struct MonitorSessions(Mutex<HashMap<String, Session>>);

trait MonitorProtocol: SaffireproOutGroupSpecification
    + TcatExtensionSectionParamsOperation<OutGroupState>
    + TcatExtensionSectionPartialMutableParamsOperation<OutGroupState>
{}

impl<T> MonitorProtocol for T where T: SaffireproOutGroupSpecification
    + TcatExtensionSectionParamsOperation<OutGroupState>
    + TcatExtensionSectionPartialMutableParamsOperation<OutGroupState>
{}

impl MonitorSessions {
    pub fn contains(&self, node: &str) -> Result<bool, String> {
        Ok(self.0.lock().map_err(|_| "Monitor session lock is poisoned".to_owned())?.contains_key(node))
    }

    pub fn forget(&self, node: &str) {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(node);
    }

    pub fn saved(&self, node: &str) -> Result<SavedMonitor, String> {
        let sessions = self.0.lock().map_err(|_| "Monitor session lock is poisoned".to_owned())?;
        let session = sessions.get(node).ok_or_else(|| "Monitor state is not loaded".to_owned())?;
        Ok(session.snapshot())
    }

    pub fn restore(&self, node: &str, saved: &SavedMonitor) -> Result<(), String> {
        let device = discovery::device_info_for_path(node)?;
        saved.validate(device.vendor_id.ok_or("Monitor vendor ID unavailable")?, device.model_id.ok_or("Monitor model ID unavailable")?)?;
        let protocol = device_protocol(&device)?;
        let transport = DiceTransport::open(node)?;
        if let Some(expected) = &device.guid {
            let rom = transport.node().config_rom().map_err(|error| format!("Failed to verify monitor device identity: {error}"))?;
            if discovery::parse_guid(rom).as_ref() != Some(expected) {
                return Err("Monitor device identity changed during restore".to_owned());
            }
        }
        let session = match protocol {
            ProtocolKind::SaffirePro14 => restore_for::<SPro14Protocol>(&transport, protocol, device.guid, saved),
            ProtocolKind::SaffirePro26 => restore_for::<SPro26Protocol>(&transport, protocol, device.guid, saved),
            ProtocolKind::SaffirePro40 => restore_for::<SPro40Protocol>(&transport, protocol, device.guid, saved),
            _ => return Err("Monitor controls are not supported on this device".to_owned()),
        }?;
        self.0.lock().map_err(|_| "Monitor session lock is poisoned".to_owned())?.insert(node.to_owned(), session);
        Ok(())
    }

    pub fn access(&self, node: &str, command: Option<MonitorCommand>) -> Result<MonitorState, String> {
        let mut sessions = self.0.lock().map_err(|_| "Monitor session lock is poisoned".to_owned())?;
        let cached = sessions.get(node).and_then(|session| {
            Some((session.protocol?, session.guid.clone()?))
        });
        let (protocol, expected_guid) = match cached {
            Some((protocol, guid)) => (protocol, Some(guid)),
            None => {
                let device = discovery::device_info_for_path(node)?;
                let protocol = device_protocol(&device)?;
                if let Some(session) = sessions.get(node) {
                    if session.guid != device.guid {
                        return Err("Monitor device identity changed; reconnect to the device".to_owned());
                    }
                }
                (protocol, device.guid)
            }
        };
        let transport = match DiceTransport::open(node) {
            Ok(transport) => transport,
            Err(error) => {
                if let Some(session) = sessions.get_mut(node) { session.protocol = None; }
                return Err(error);
            }
        };
        if let Some(expected) = &expected_guid {
            let rom = transport.node().config_rom()
                .map_err(|error| format!("Failed to verify monitor device identity: {error}"))?;
            if discovery::parse_guid(rom).as_ref() != Some(expected) {
                if let Some(session) = sessions.get_mut(node) { session.protocol = None; }
                return Err("Monitor device identity changed; reconnect to the device".to_owned());
            }
        }
        let result = match protocol {
            ProtocolKind::SaffirePro14 => access_for::<SPro14Protocol>(node, protocol, expected_guid, &transport, &mut sessions, command),
            ProtocolKind::SaffirePro26 => access_for::<SPro26Protocol>(node, protocol, expected_guid, &transport, &mut sessions, command),
            ProtocolKind::SaffirePro40 => access_for::<SPro40Protocol>(node, protocol, expected_guid, &transport, &mut sessions, command),
            _ => Err("Monitor controls are not supported on this device".to_owned()),
        };
        if result.is_err() {
            // Re-discover the device after a transport error or bus reset.
            if let Some(session) = sessions.get_mut(node) {
                session.protocol = None;
            }
        }
        result
    }
}

impl Session {
    fn snapshot(&self) -> SavedMonitor {
        SavedMonitor {
            channels: (0..self.levels.len()).map(|i| SavedMonitorChannel {
                level: self.levels[i], enabled: self.enabled[i], muted: self.saved_mutes[i],
                dim: self.dims[i], group_dim: self.saved_dim_groups[i], group_mute: self.saved_mute_groups[i],
            }).collect(),
            stereo: self.stereo.clone(),
            balance: self.balance.clone(),
            group_dim: self.group_dim,
            hardware_mute: self.hardware_mute,
            hardware_control: self.hardware_control,
        }
    }
}

fn restore_for<P: MonitorProtocol>(transport: &DiceTransport, protocol: ProtocolKind, guid: Option<String>, saved: &SavedMonitor) -> Result<Session, String> {
    let mut sections = ExtensionSections::default();
    P::read_extension_sections(transport.request(), transport.node(), &mut sections, TIMEOUT)
        .map_err(|e| format!("Failed to read monitor sections: {e}"))?;
    let caps = ExtensionCaps::default();
    let mut current = P::create_out_group_state();
    P::cache_extension_whole_params(transport.request(), transport.node(), &sections, &caps, &mut current, TIMEOUT)
        .map_err(|e| format!("Failed to read monitor controls: {e}"))?;
    let mut next = current.clone();
    next.dim_enabled = saved.group_dim;
    next.mute_enabled = saved.hardware_mute;
    for (i, channel) in saved.channels.iter().enumerate() {
        next.vol_hwctls[i] = channel.enabled && saved.hardware_control;
        next.vol_mutes[i] = channel.enabled && channel.muted;
        next.dim_hwctls[i] = channel.enabled && channel.group_dim;
        next.mute_hwctls[i] = channel.enabled && channel.group_mute;
        next.vols[i] = output_level(channel.level, channel.enabled, channel.dim && !saved.hardware_control);
    }
    P::update_extension_partial_params(transport.request(), transport.node(), &sections, &caps, &next, &mut current, TIMEOUT)
        .map_err(|e| format!("Failed to restore monitor controls; the device may be partially updated: {e}"))?;
    Ok(Session {
        protocol: Some(protocol), guid,
        levels: saved.channels.iter().map(|channel| channel.level).collect(),
        enabled: saved.channels.iter().map(|channel| channel.enabled).collect(),
        dims: saved.channels.iter().map(|channel| channel.dim).collect(),
        saved_mutes: saved.channels.iter().map(|channel| channel.muted).collect(),
        saved_dim_groups: saved.channels.iter().map(|channel| channel.group_dim).collect(),
        saved_mute_groups: saved.channels.iter().map(|channel| channel.group_mute).collect(),
        stereo: saved.stereo.clone(), balance: saved.balance.clone(), group_dim: saved.group_dim, hardware_mute: saved.hardware_mute,
        hardware_control: saved.hardware_control,
    })
}

fn access_for<P: MonitorProtocol>(
    node: &str,
    protocol: ProtocolKind,
    guid: Option<String>,
    transport: &DiceTransport,
    sessions: &mut HashMap<String, Session>,
    command: Option<MonitorCommand>,
) -> Result<MonitorState, String> {
    let mut sections = ExtensionSections::default();
    P::read_extension_sections(transport.request(), transport.node(), &mut sections, TIMEOUT)
        .map_err(|e| format!("Failed to read monitor sections: {e}"))?;
    let caps = ExtensionCaps::default();
    let mut current = P::create_out_group_state();
    P::cache_extension_whole_params(transport.request(), transport.node(), &sections, &caps, &mut current, TIMEOUT)
        .map_err(|e| format!("Failed to read monitor controls: {e}"))?;
    let mut session = sessions.get(node).cloned().unwrap_or_else(|| Session {
        protocol: Some(protocol),
        guid,
        levels: current.vols.iter().map(|&v| v.clamp(0, 127) as u8).collect(),
        enabled: vec![true; P::ENTRY_COUNT],
        dims: vec![false; P::ENTRY_COUNT],
        saved_mutes: current.vol_mutes.clone(),
        saved_dim_groups: current.dim_hwctls.clone(),
        saved_mute_groups: current.mute_hwctls.clone(),
        stereo: vec![false; P::ENTRY_COUNT / 2],
        balance: vec![0.0; P::ENTRY_COUNT / 2],
        group_dim: current.dim_enabled,
        hardware_mute: current.mute_enabled,
        hardware_control: P::HAS_VOL_HWCTL && current.vol_hwctls.iter().any(|&v| v),
    });
    session.protocol = Some(protocol);
    session.group_dim = current.dim_enabled;
    session.hardware_mute = current.mute_enabled;
    for i in 0..P::ENTRY_COUNT {
        if session.enabled[i] {
            session.saved_mutes[i] = current.vol_mutes[i];
            session.saved_dim_groups[i] = current.dim_hwctls[i];
            session.saved_mute_groups[i] = current.mute_hwctls[i];
        }
    }

    if session.hardware_control {
        for (i, &controlled) in current.vol_hwctls.iter().enumerate() {
            if controlled {
                session.levels[i] = hardware_control_level(current.hw_knob_value);
            }
        }
    } else {
        for (i, &volume) in current.vols.iter().enumerate() {
            if session.enabled[i] && !session.dims[i] {
                session.levels[i] = volume.clamp(0, 127) as u8;
            }
        }
    }

    if let Some(command) = command {
        let mut next = current.clone();
        apply_command::<P>(&mut session, &mut next, command)?;
        if let Err(error) = P::update_extension_partial_params(transport.request(), transport.node(), &sections, &caps, &next, &mut current, TIMEOUT) {
            sessions.remove(node);
            return Err(format!("Failed to update monitor controls; the device may be partially updated: {error}"));
        }
        current = next;
    }
    let channels = (0..P::ENTRY_COUNT).map(|i| MonitorChannel {
        level: if session.enabled[i] { session.levels[i] } else { 127 },
        enabled: session.enabled[i],
        muted: current.vol_mutes[i],
        dim: session.enabled[i] && !session.hardware_control && session.dims[i],
        group_dim: current.dim_hwctls[i],
        group_mute: current.mute_hwctls[i],
        meter_port: meter_port::<P>(i),
    }).collect();
    let state = MonitorState {
        node: node.to_owned(), channels, group_dim: current.dim_enabled,
        hardware_mute: current.mute_enabled, hardware_control_available: P::HAS_VOL_HWCTL,
        hardware_control: session.hardware_control,
        stereo: session.stereo.clone(),
        balance: session.balance.clone(),
    };
    sessions.insert(node.to_owned(), session);
    Ok(state)
}

fn meter_port<P: MonitorProtocol>(index: usize) -> String {
    if P::HAS_VOL_HWCTL && index >= 2 {
        format!("Ins1:{}", index - 2)
    } else {
        format!("Ins0:{index}")
    }
}

fn output_level(level: u8, enabled: bool, dim: bool) -> i8 {
    if !enabled { 127 } else if dim { ((u16::from(level) * 4 + 2) / 5) as i8 } else { level as i8 }
}

fn hardware_control_level(knob_value: i8) -> u8 {
    127 - knob_value.clamp(0, 127) as u8
}

fn apply_command<P: MonitorProtocol>(session: &mut Session, state: &mut OutGroupState, command: MonitorCommand) -> Result<(), String> {
    match command {
        MonitorCommand::GroupDim { enabled } => { state.dim_enabled = enabled; session.group_dim = enabled; }
        MonitorCommand::HardwareMute { enabled } => { state.mute_enabled = enabled; session.hardware_mute = enabled; }
        MonitorCommand::Stereo { pair, enabled } => {
            let stereo = session.stereo.get_mut(pair).ok_or_else(|| "Invalid monitor stereo pair".to_owned())?;
            *stereo = enabled;
            if enabled && session.enabled[pair * 2] && session.enabled[pair * 2 + 1] {
                let left = session.levels[pair * 2] as f32;
                let right = session.levels[pair * 2 + 1] as f32;
                let max = left.max(right);
                if max > 0.0 { session.balance[pair] = (right - left) / max; }
            }
        }
        MonitorCommand::HardwareControl { enabled } => {
            if !P::HAS_VOL_HWCTL { return Err("Hardware volume control is unavailable".to_owned()); }
            if enabled {
                for i in 0..P::ENTRY_COUNT {
                    if session.enabled[i] { session.dims[i] = false; }
                }
            }
            session.hardware_control = enabled;
            for i in 0..P::ENTRY_COUNT {
                state.vol_hwctls[i] = enabled && session.enabled[i];
                state.vols[i] = output_level(session.levels[i], session.enabled[i], session.dims[i] && !enabled);
            }
        }
        other => {
            let channels = match &other {
                MonitorCommand::Level { channels, .. } | MonitorCommand::Enable { channels, .. }
                | MonitorCommand::Mute { channels, .. } | MonitorCommand::Dim { channels, .. }
                | MonitorCommand::GroupAssignment { channels, .. } => channels,
                _ => unreachable!(),
            };
            if channels.is_empty() || channels.iter().any(|&i| i >= P::ENTRY_COUNT) {
                return Err("Invalid monitor output selection".to_owned());
            }
            if let MonitorCommand::Level { levels, balance, .. } = &other {
                if levels.len() != channels.len() || levels.iter().any(|&v| v > 127) {
                    return Err("Invalid monitor level".to_owned());
                }
                if session.hardware_control || channels.iter().any(|&i| !session.enabled[i]) {
                    return Err("Monitor level cannot be changed while hardware controlled or disabled".to_owned());
                }
                if let Some(balance) = balance {
                    if !balance.is_finite() || !(-1.0..=1.0).contains(balance)
                        || channels.len() != 2 || channels[0] % 2 != 0 || channels[1] != channels[0] + 1 {
                        return Err("Invalid monitor stereo balance".to_owned());
                    }
                    session.balance[channels[0] / 2] = *balance;
                }
            }
            if matches!(&other, MonitorCommand::Dim { dim: true, .. })
                && (session.hardware_control || channels.iter().any(|&i| !session.enabled[i])) {
                return Err("Per fader Dim is unavailable while hardware controlled or disabled".to_owned());
            }
            if (matches!(&other, MonitorCommand::Mute { muted: true, .. })
                || matches!(&other, MonitorCommand::GroupAssignment { assigned: true, .. }))
                && channels.iter().any(|&i| !session.enabled[i]) {
                return Err("Mute and Group Dim are unavailable on disabled outputs".to_owned());
            }
            for (position, &i) in channels.iter().enumerate() {
                match &other {
                    MonitorCommand::Level { levels, .. } => session.levels[i] = levels[position],
                    MonitorCommand::Enable { enabled, .. } => {
                        if !enabled && session.enabled[i] {
                            session.saved_mutes[i] = state.vol_mutes[i];
                            session.saved_dim_groups[i] = state.dim_hwctls[i];
                            session.saved_mute_groups[i] = state.mute_hwctls[i];
                            state.vol_mutes[i] = false;
                            state.dim_hwctls[i] = false;
                            state.mute_hwctls[i] = false;
                        } else if *enabled && !session.enabled[i] {
                            state.vol_mutes[i] = session.saved_mutes[i];
                            state.dim_hwctls[i] = session.saved_dim_groups[i];
                            state.mute_hwctls[i] = session.saved_mute_groups[i];
                        }
                        session.enabled[i] = *enabled;
                        state.vol_hwctls[i] = *enabled && session.hardware_control;
                    }
                    MonitorCommand::Mute { muted, .. } => { state.vol_mutes[i] = *muted; session.saved_mutes[i] = *muted; }
                    MonitorCommand::Dim { dim, .. } => session.dims[i] = *dim,
                    MonitorCommand::GroupAssignment { assigned, .. } => {
                        state.dim_hwctls[i] = *assigned;
                        state.mute_hwctls[i] = *assigned;
                        session.saved_dim_groups[i] = *assigned;
                        session.saved_mute_groups[i] = *assigned;
                    }
                    _ => unreachable!(),
                }
                if matches!(other, MonitorCommand::Level { .. } | MonitorCommand::Enable { .. } | MonitorCommand::Dim { .. }) {
                    state.vols[i] = output_level(session.levels[i], session.enabled[i], session.dims[i] && !session.hardware_control);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup<P: MonitorProtocol>() -> (Session, OutGroupState) {
        let session = Session {
            protocol: Some(ProtocolKind::SaffirePro14),
            guid: None,
            levels: vec![80; P::ENTRY_COUNT],
            enabled: vec![true; P::ENTRY_COUNT],
            dims: vec![false; P::ENTRY_COUNT],
            saved_mutes: vec![false; P::ENTRY_COUNT],
            saved_dim_groups: vec![false; P::ENTRY_COUNT],
            saved_mute_groups: vec![false; P::ENTRY_COUNT],
            stereo: vec![false; P::ENTRY_COUNT / 2],
            balance: vec![0.0; P::ENTRY_COUNT / 2],
            group_dim: false,
            hardware_mute: false,
            hardware_control: false,
        };
        let mut state = P::create_out_group_state();
        state.vols.fill(80);
        (session, state)
    }

    #[test]
    fn disabling_and_reenabling_restores_level() {
        let (mut session, mut state) = setup::<SPro26Protocol>();
        state.vol_mutes[0] = true;
        state.dim_hwctls[0] = true;
        state.mute_hwctls[0] = true;
        state.vol_hwctls[0] = true;
        session.dims[0] = true;
        apply_command::<SPro26Protocol>(&mut session, &mut state, MonitorCommand::Enable { channels: vec![0], enabled: false }).unwrap();
        assert_eq!(state.vols[0], 127);
        assert!(!session.enabled[0]);
        assert!(!state.vol_mutes[0] && !state.dim_hwctls[0] && !state.mute_hwctls[0] && !state.vol_hwctls[0] && session.dims[0]);
        assert!(apply_command::<SPro26Protocol>(&mut session, &mut state, MonitorCommand::Level { channels: vec![0], levels: vec![50], balance: None }).is_err());
        assert!(apply_command::<SPro26Protocol>(&mut session, &mut state, MonitorCommand::Mute { channels: vec![0], muted: true }).is_err());
        assert!(apply_command::<SPro26Protocol>(&mut session, &mut state, MonitorCommand::GroupAssignment { channels: vec![0], assigned: true }).is_err());
        apply_command::<SPro26Protocol>(&mut session, &mut state, MonitorCommand::Enable { channels: vec![0], enabled: true }).unwrap();
        assert_eq!(state.vols[0], 64);
        assert!(state.vol_mutes[0] && state.dim_hwctls[0] && state.mute_hwctls[0]);
    }

    #[test]
    fn disabled_stereo_pair_keeps_settings_and_balance_in_snapshot() {
        let (mut session, mut state) = setup::<SPro14Protocol>();
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::Stereo { pair: 0, enabled: true }).unwrap();
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::Level {
            channels: vec![0, 1], levels: vec![0, 0], balance: Some(0.7),
        }).unwrap();
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::Mute { channels: vec![0, 1], muted: true }).unwrap();
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::Dim { channels: vec![0, 1], dim: true }).unwrap();
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::GroupAssignment { channels: vec![0, 1], assigned: true }).unwrap();
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::Enable { channels: vec![0, 1], enabled: false }).unwrap();
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::Enable { channels: vec![0, 1], enabled: false }).unwrap();
        let saved = session.snapshot();
        assert_eq!(saved.balance[0], 0.7);
        assert!(saved.stereo[0]);
        assert!(saved.channels[..2].iter().all(|c| !c.enabled && c.muted && c.dim && c.group_dim && c.group_mute && c.level == 0));
        let round_trip: SavedMonitor = serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(round_trip, saved);
        saved.validate(0x00130e, 0x000009).unwrap();
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::Enable { channels: vec![0, 1], enabled: true }).unwrap();
        assert_eq!(&state.vols[..2], &[0, 0]);
        assert!(state.vol_mutes[..2].iter().all(|v| *v));
        assert!(state.dim_hwctls[..2].iter().all(|v| *v));
        assert_eq!(session.balance[0], 0.7);
    }

    #[test]
    fn saved_monitor_rejects_bad_dimensions_and_values() {
        let (session, _) = setup::<SPro14Protocol>();
        let mut saved = session.snapshot();
        assert!(saved.validate(0x00130e, 0x000009).is_ok());
        saved.channels[0].level = 128;
        assert!(saved.validate(0x00130e, 0x000009).is_err());
        saved.channels[0].level = 127;
        saved.balance[0] = 2.0;
        assert!(saved.validate(0x00130e, 0x000009).is_err());
        saved.balance[0] = 0.0;
        assert!(saved.validate(0x00130e, 0x000012).is_err());
        saved.hardware_control = true;
        assert!(saved.validate(0x00130e, 0x000009).is_err());
    }

    #[test]
    fn software_dim_preserves_level_and_updates_stereo_pair() {
        let (mut session, mut state) = setup::<SPro14Protocol>();
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::Dim { channels: vec![0, 1], dim: true }).unwrap();
        assert_eq!(&state.vols[..2], &[64, 64]);
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::Level { channels: vec![0, 1], levels: vec![100, 60], balance: Some(-0.4) }).unwrap();
        assert_eq!(&state.vols[..2], &[80, 48]);
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::Dim { channels: vec![0, 1], dim: false }).unwrap();
        assert_eq!(&state.vols[..2], &[100, 60]);
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::Level { channels: vec![0, 1], levels: vec![0, 127], balance: Some(1.0) }).unwrap();
        apply_command::<SPro14Protocol>(&mut session, &mut state, MonitorCommand::Dim { channels: vec![0, 1], dim: true }).unwrap();
        assert_eq!(&state.vols[..2], &[0, 102]);
    }

    #[test]
    fn hardware_control_applies_only_to_enabled_outputs_and_clears_dim() {
        let (mut session, mut state) = setup::<SPro40Protocol>();
        apply_command::<SPro40Protocol>(&mut session, &mut state, MonitorCommand::Dim { channels: vec![0], dim: true }).unwrap();
        apply_command::<SPro40Protocol>(&mut session, &mut state, MonitorCommand::Enable { channels: vec![1], enabled: false }).unwrap();
        apply_command::<SPro40Protocol>(&mut session, &mut state, MonitorCommand::HardwareControl { enabled: true }).unwrap();
        assert!(!session.dims[0]);
        assert!(state.vol_hwctls[0]);
        assert!(!state.vol_hwctls[1]);
        assert_eq!(state.vols[1], 127);
        assert!(apply_command::<SPro40Protocol>(&mut session, &mut state, MonitorCommand::Dim { channels: vec![0], dim: true }).is_err());
        assert!(apply_command::<SPro40Protocol>(&mut session, &mut state, MonitorCommand::Level { channels: vec![0], levels: vec![30], balance: None }).is_err());
        assert!(apply_command::<SPro14Protocol>(&mut setup::<SPro14Protocol>().0, &mut SPro14Protocol::create_out_group_state(), MonitorCommand::HardwareControl { enabled: true }).is_err());
    }

    #[test]
    fn hardware_control_encoder_value_is_inverted_for_fader() {
        assert_eq!(hardware_control_level(0), 127);
        assert_eq!(hardware_control_level(127), 0);
        assert_eq!(hardware_control_level(64), 63);
    }

    #[test]
    fn group_assignment_and_invalid_selection() {
        let (mut session, mut state) = setup::<SPro26Protocol>();
        apply_command::<SPro26Protocol>(&mut session, &mut state, MonitorCommand::GroupAssignment { channels: vec![0, 1], assigned: true }).unwrap();
        assert_eq!(&state.dim_hwctls[..2], &[true, true]);
        assert_eq!(&state.mute_hwctls[..2], &[true, true]);
        assert!(apply_command::<SPro26Protocol>(&mut session, &mut state, MonitorCommand::Mute { channels: vec![0, 6], muted: true }).is_err());
        assert!(!state.vol_mutes[0]);
    }

    #[test]
    fn analog_meters_follow_device_output_blocks() {
        assert_eq!((0..4).map(meter_port::<SPro14Protocol>).collect::<Vec<_>>(), ["Ins0:0", "Ins0:1", "Ins0:2", "Ins0:3"]);
        assert_eq!(meter_port::<SPro26Protocol>(5), "Ins0:5");
        assert_eq!((0..10).map(meter_port::<SPro40Protocol>).collect::<Vec<_>>(),
            ["Ins0:0", "Ins0:1", "Ins1:0", "Ins1:1", "Ins1:2", "Ins1:3", "Ins1:4", "Ins1:5", "Ins1:6", "Ins1:7"]);
    }

    #[test]
    #[ignore = "requires a connected device specified by FIREMIX_MONITOR_NODE"]
    fn reads_connected_monitor_without_writes() {
        let node = std::env::var("FIREMIX_MONITOR_NODE").expect("set FIREMIX_MONITOR_NODE");
        let sessions = MonitorSessions::default();
        let state = sessions.access(&node, None).expect("read monitor state");
        assert!(!state.channels.is_empty());
        assert!(state.channels.iter().all(|channel| channel.level <= 127));
        println!("Monitor: {} outputs, hardware control available: {}", state.channels.len(), state.hardware_control_available);
        let started = std::time::Instant::now();
        for _ in 0..10 {
            sessions.access(&node, None).expect("repeat monitor read");
        }
        println!("Average cached monitor read: {:?}", started.elapsed() / 10);
    }
}
