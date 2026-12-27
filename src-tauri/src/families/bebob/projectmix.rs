use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::sync::mpsc::{self, Sender};
use std::path::PathBuf;
use std::sync::Mutex;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use firewire_bebob_protocols::maudio::special::{
    HeadphoneSource as HardwareHeadphoneSource, MaudioSpecialAuxParameters,
    MaudioSpecialAuxProtocol, MaudioSpecialInputParameters, MaudioSpecialInputProtocol,
    MaudioSpecialMeterProtocol, MaudioSpecialMeterState,
    MaudioSpecialMixerParameters, MaudioSpecialMixerProtocol, MaudioSpecialOutputParameters,
    MaudioSpecialOutputProtocol, MaudioSpecialParameterProtocol, MaudioSpecialStateCache,
    OutputSource as HardwareOutputSource, SpecialParametersSerdes,
};
use hinawa::prelude::{FwNodeExt, FwNodeExtManual, FwReqExtManual};
use hinawa::{FwReqError, FwTcode};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

use crate::transport::{bebob::BebobTransport, discovery};

const PROJECTMIX_VENDOR_ID: u32 = 0x000d6c;
const PROJECTMIX_MODEL_ID: u32 = 0x010091;
const CONFIG_VERSION: u32 = 1;
const TRANSACTION_TIMEOUT_MS: u32 = 200;
const PROJECTMIX_PARAMETER_OFFSET: u64 = 0xffc7_0000_0000 + 0x0070_0000;
const WRITE_ATTEMPTS: usize = 4;
const WRITE_RETRY_DELAY: Duration = Duration::from_micros(100);
const INPUT_COUNT: usize = 22;
const PAIR_COUNT: usize = 11;
const INPUT_PAIR_LABELS: [&str; PAIR_COUNT] = [
    "Analog 1/2", "Analog 3/4", "Analog 5/6", "Analog 7/8", "S/PDIF 1/2",
    "ADAT 1/2", "ADAT 3/4", "ADAT 5/6", "ADAT 7/8", "DAW 1/2", "DAW 3/4",
];

fn write_parameters_partial<T, P>(
    transport: &BebobTransport,
    params: &T,
    cache: &mut MaudioSpecialStateCache,
    previous: &mut T,
) -> Result<(), String>
where
    T: Copy,
    P: MaudioSpecialParameterProtocol<T>,
{
    let mut next = cache.0;
    P::serialize(params, &mut next);
    for offset in changed_quadlet_offsets(&cache.0, &next, P::OFFSET_RANGES) {
        let end = offset + 4;
        write_parameter_range(transport, offset, &mut next[offset..end])?;
        cache.0[offset..end].copy_from_slice(&next[offset..end]);
    }
    *previous = *params;
    Ok(())
}

fn changed_quadlet_offsets(
    current: &[u8],
    next: &[u8],
    ranges: &[&Range<usize>],
) -> Vec<usize> {
    let mut offsets = Vec::new();
    for range in ranges {
        offsets.extend((range.start..range.end).step_by(4).filter(|offset| {
            let end = offset + 4;
            current[*offset..end] != next[*offset..end]
        }));
    }
    offsets
}

fn write_parameter_range(
    transport: &BebobTransport,
    offset: usize,
    data: &mut [u8],
) -> Result<(), String> {
    let tcode = parameter_tcode(data.len());
    let payload_prefix = data
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join("");
    crate::debug_log::record(
        "DEBUG",
        "firewire",
        format!("write {:?} address={:#x} bytes={} prefix={payload_prefix}", tcode, PROJECTMIX_PARAMETER_OFFSET + offset as u64, data.len()),
    );
    let mut last_error = None;
    for attempt in 0..WRITE_ATTEMPTS {
        match transport.request().transaction(
            transport.node(),
            tcode,
            PROJECTMIX_PARAMETER_OFFSET + offset as u64,
            data.len(),
            data,
            TRANSACTION_TIMEOUT_MS,
        ) {
            Ok(()) => {
                crate::debug_log::record(
                    "DEBUG",
                    "firewire",
                    format!("write accepted on attempt {}", attempt + 1),
                );
                return Ok(());
            }
            Err(error) => {
                crate::debug_log::record(
                    "WARN",
                    "firewire",
                    format!("attempt {}/{} failed: {error:?}", attempt + 1, WRITE_ATTEMPTS),
                );
                last_error = Some(error);
            }
        }
        if attempt + 1 < WRITE_ATTEMPTS {
            std::thread::sleep(WRITE_RETRY_DELAY);
        }
    }
    let response_error = last_error.as_ref().and_then(|error| error.kind::<FwReqError>());
    let block_busy = should_split_busy_block(tcode, data.len(), response_error);
    if block_busy {
        crate::debug_log::record(
            "WARN",
            "firewire",
            format!("block write at {:#x} returned RCODE_BUSY; retrying as quadlets", PROJECTMIX_PARAMETER_OFFSET + offset as u64),
        );
        for (index, quadlet) in data.chunks_exact_mut(4).enumerate() {
            write_parameter_range(transport, offset + index * 4, quadlet)?;
        }
        return Ok(());
    }
    Err(format!(
        "FireWire parameter write at {:#x} failed after {WRITE_ATTEMPTS} attempts: {}",
        PROJECTMIX_PARAMETER_OFFSET + offset as u64,
        last_error.map_or_else(|| "unknown error".to_owned(), |error| error.to_string()),
    ))
}

fn parameter_tcode(length: usize) -> FwTcode {
    if length == 4 {
        FwTcode::WriteQuadletRequest
    } else {
        FwTcode::WriteBlockRequest
    }
}

fn should_split_busy_block(tcode: FwTcode, length: usize, error: Option<FwReqError>) -> bool {
    tcode == FwTcode::WriteBlockRequest
        && length > 4
        && length.is_multiple_of(4)
        && error == Some(FwReqError::Busy)
}

fn initial_parameter_cache(
    input: &MaudioSpecialInputParameters,
    output: &MaudioSpecialOutputParameters,
    aux: &MaudioSpecialAuxParameters,
    mixer: &MaudioSpecialMixerParameters,
) -> MaudioSpecialStateCache {
    let mut cache = MaudioSpecialStateCache::default();
    MaudioSpecialInputProtocol::serialize(input, &mut cache.0);
    MaudioSpecialOutputProtocol::serialize(output, &mut cache.0);
    MaudioSpecialAuxProtocol::serialize(aux, &mut cache.0);
    MaudioSpecialMixerProtocol::serialize(mixer, &mut cache.0);
    cache.0[0x98..0x9c].fill(0);
    cache
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AnalogOutputSource {
    Mixer,
    Aux,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HeadphoneOutputSource {
    #[serde(rename = "mixer_output_12")]
    MixerOutput12,
    #[serde(rename = "mixer_output_34")]
    MixerOutput34,
    Aux,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LevelEncoderMode {
    #[default]
    SwReturnBus,
    InputBus,
    #[serde(alias = "output_bus")]
    AnalogOutputs,
    AuxMaster,
    AuxSend,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct ProjectMixConfig {
    version: u32,
    guid: String,
    input_gains: [i16; INPUT_COUNT],
    input_sends: [i16; INPUT_COUNT],
    input_pans: [i16; INPUT_COUNT],
    #[serde(default)]
    input_labels: [Option<String>; PAIR_COUNT],
    #[serde(default)]
    input_side_labels: [[Option<String>; 2]; PAIR_COUNT],
    #[serde(default)]
    input_label_colors: [Option<String>; PAIR_COUNT],
    #[serde(default)]
    input_side_label_colors: [[Option<String>; 2]; PAIR_COUNT],
    stereo_pairs: [bool; PAIR_COUNT],
    stereo_balance: [i16; PAIR_COUNT],
    routes: [[bool; PAIR_COUNT]; 2],
    muted_pairs: [bool; PAIR_COUNT],
    solo_pairs: [bool; PAIR_COUNT],
    aux_master: [i16; 2],
    output_gains: [i16; 8],
    #[serde(default = "default_output_stereo")]
    output_stereo: [bool; 4],
    #[serde(default)]
    output_balance: [i16; 4],
    #[serde(default)]
    output_mute: [bool; 4],
    #[serde(default)]
    output_solo: [bool; 2],
    #[serde(default = "default_aux_stereo")]
    aux_stereo: bool,
    #[serde(default)]
    aux_balance: i16,
    #[serde(default)]
    aux_mute: bool,
    #[serde(default)]
    level_encoder_mode: LevelEncoderMode,
    analog_sources: [AnalogOutputSource; 2],
    headphone_sources: [HeadphoneOutputSource; 2],
}

#[derive(Clone, Debug, Serialize)]
pub struct MixerViewState {
    pub buses: [MixerBus; 2],
    pub inputs: Vec<MixerInput>,
    pub aux_master: MixerMaster,
    pub outputs: Vec<MixerOutput>,
    pub meter_error: Option<String>,
    pub level_encoder_mode: LevelEncoderMode,
}

#[derive(Clone, Debug, Serialize)]
pub struct MixerBus {
    pub id: usize,
    pub label: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct MixerInput {
    pub id: usize,
    pub label: String,
    pub custom_label: Option<String>,
    pub side_labels: [Option<String>; 2],
    pub label_color: Option<String>,
    pub side_label_colors: [Option<String>; 2],
    pub levels_db: [Option<f32>; 2],
    pub meter_db: Option<[f32; 2]>,
    pub aux_send_db: [Option<f32>; 2],
    pub pan: [f32; 2],
    pub balance: f32,
    pub linked: bool,
    pub pan_available: bool,
    pub bus_assignments: [bool; 2],
    pub effective_bus_assignments: [bool; 2],
    pub muted: bool,
    pub solo: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct MixerMaster {
    pub levels_db: [Option<f32>; 2],
    pub meter_db: Option<[f32; 2]>,
    pub linked: bool,
    pub balance: f32,
    pub muted: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct MixerOption {
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct MixerOutput {
    pub id: usize,
    pub label: String,
    pub levels_db: [Option<f32>; 2],
    pub meter_db: Option<[f32; 2]>,
    pub linked: bool,
    pub balance: f32,
    pub muted: bool,
    pub solo: bool,
    pub source: MixerOption,
    pub source_options: Vec<MixerOption>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MixerCommand {
    InputGain { input: usize, side: Option<usize>, value_db: Option<f32> },
    InputLabel { input: usize, side: Option<usize>, label: Option<String> },
    InputLabelColor { input: usize, side: Option<usize>, color: Option<String> },
    InputPan { input: usize, side: Option<usize>, value: f32 },
    AuxSend { input: usize, side: Option<usize>, value_db: Option<f32> },
    BusAssignment { input: usize, bus: usize, enabled: bool },
    Mute { input: usize, enabled: bool },
    Solo { input: usize, enabled: bool },
    StereoLink { input: usize, enabled: bool },
    AuxMaster { side: Option<usize>, value_db: Option<f32> },
    OutputGain { output: usize, side: Option<usize>, value_db: Option<f32> },
    MasterStereo { output: Option<usize>, enabled: bool },
    MasterBalance { output: Option<usize>, value: f32 },
    MasterMute { output: Option<usize>, enabled: bool },
    OutputSolo { output: usize, enabled: bool },
    LevelEncoderMode { mode: LevelEncoderMode },
    OutputSource { output: usize, source: String },
}

struct ProjectMixSession {
    guid: String,
    transport: BebobTransport,
    cache: MaudioSpecialStateCache,
    input: MaudioSpecialInputParameters,
    aux: MaudioSpecialAuxParameters,
    mixer: MaudioSpecialMixerParameters,
    output: MaudioSpecialOutputParameters,
    meter: MaudioSpecialMeterState,
    meter_available: bool,
    meter_error: Option<String>,
    last_meter_read: Option<Instant>,
    meter_initialized: bool,
    pending_error: Option<String>,
    config: ProjectMixConfig,
}

struct ProjectMixRequest {
    command: Option<MixerCommand>,
    response: mpsc::SyncSender<Result<MixerViewState, String>>,
}

#[derive(Default)]
pub struct ProjectMixSessions(Mutex<HashMap<String, Sender<ProjectMixRequest>>>);

impl ProjectMixSessions {
    pub fn access(
        &self,
        node_path: &str,
        command: Option<MixerCommand>,
    ) -> Result<MixerViewState, String> {
        let sender = {
            let mut sessions = self
                .0
                .lock()
                .map_err(|_| "ProjectMix session lock is poisoned".to_owned())?;
            if let Some(sender) = sessions.get(node_path) {
                sender.clone()
            } else {
                let device = discovery::device_info_for_path(node_path)?;
                if device.vendor_id != Some(PROJECTMIX_VENDOR_ID)
                    || device.model_id != Some(PROJECTMIX_MODEL_ID)
                {
                    return Err("Device is not an M-Audio ProjectMix I/O".to_owned());
                }
                let guid = device
                    .guid
                    .clone()
                    .ok_or_else(|| "ProjectMix I/O has no valid hardware GUID".to_owned())?;
                let sender = start_session(node_path.to_owned(), guid)?;
                sessions.insert(node_path.to_owned(), sender.clone());
                sender
            }
        };

        let (response, result) = mpsc::sync_channel(1);
        if sender.send(ProjectMixRequest { command, response }).is_err() {
            self.remove_session(node_path);
            return Err("ProjectMix session worker stopped".to_owned());
        }
        let state = result
            .recv()
            .map_err(|_| "ProjectMix session worker stopped".to_owned())?;
        if state.is_err() {
            self.remove_session(node_path);
        }
        state
    }

    fn remove_session(&self, node_path: &str) {
        if let Ok(mut sessions) = self.0.lock() {
            sessions.remove(node_path);
        }
    }
}

fn start_session(node_path: String, guid: String) -> Result<Sender<ProjectMixRequest>, String> {
    let (sender, requests) = mpsc::channel::<ProjectMixRequest>();
    let (ready, initialized) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("firemix-projectmix".to_owned())
        .spawn(move || {
            let mut session = match ProjectMixSession::open(&node_path, &guid) {
                Ok(session) => {
                    crate::debug_log::record("INFO", "projectmix", "session ready");
                    let _ = ready.send(Ok(()));
                    session
                }
                Err(error) => {
                    crate::debug_log::record("ERROR", "projectmix", format!("session initialization failed: {error}"));
                    let _ = ready.send(Err(error));
                    return;
                }
            };
            loop {
                match requests.recv_timeout(Duration::from_millis(50)) {
                    Ok(request) => {
                        let result = session.access(request.command);
                        let failed = result.is_err();
                        if let Err(error) = &result {
                            crate::debug_log::record("ERROR", "projectmix", format!("mixer request failed: {error}"));
                        }
                        let _ = request.response.send(result);
                        if failed { break; }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        if session.pending_error.is_none() {
                            if let Err(error) = session.poll_meters() {
                                crate::debug_log::record("ERROR", "projectmix", format!("encoder update failed: {error}"));
                                session.pending_error = Some(error);
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        })
        .map_err(|error| format!("Could not start ProjectMix worker: {error}"))?;
    initialized
        .recv()
        .map_err(|_| "ProjectMix worker stopped during startup".to_owned())??;
    Ok(sender)
}

impl ProjectMixSession {
    fn open(node_path: &str, guid: &str) -> Result<Self, String> {
        crate::debug_log::record("INFO", "projectmix", format!("opening node {node_path}"));
        let transport = BebobTransport::open(node_path)?;
        crate::debug_log::record(
            "INFO",
            "firewire",
            format!(
                "opened node-id={:#06x} local-node-id={:#06x} generation={}",
                transport.node().node_id(),
                transport.node().local_node_id(),
                transport.node().generation(),
            ),
        );
        let rom = transport
            .node()
            .config_rom()
            .map_err(|error| format!("Failed to verify ProjectMix identity: {error}"))?;
        if discovery::parse_guid(rom).as_deref() != Some(guid) {
            return Err("ProjectMix identity changed while connecting".to_owned());
        }

        let path = config_path(guid)?;
        let mut config = match fs::read(&path) {
            Ok(data) => {
                let config: ProjectMixConfig = serde_json::from_slice(&data)
                    .map_err(|error| format!("Invalid ProjectMix configuration: {error}"))?;
                validate_config(&config, guid)?;
                crate::debug_log::record("INFO", "projectmix", "restoring saved config");
                config
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                crate::debug_log::record("INFO", "projectmix", "using FFADO-compatible first-run defaults");
                default_config(guid)
            }
            Err(error) => return Err(format!("Could not read ProjectMix configuration: {error}")),
        };
        config.solo_pairs = [false; PAIR_COUNT];
        config.output_solo = [false; 2];
        for pair in 0..9 {
            if config.stereo_pairs[pair] {
                let balance = config.stereo_balance[pair];
                apply_stereo_pan(&mut config, pair, balance);
            }
        }

        let mut session = Self {
            guid: guid.to_owned(),
            transport,
            cache: MaudioSpecialStateCache::default(),
            input: input_parameters(&config),
            aux: aux_parameters(&config),
            mixer: mixer_parameters(&config),
            output: output_parameters(&config),
            meter: MaudioSpecialMeterState::default(),
            meter_available: false,
            meter_error: None,
            last_meter_read: None,
            meter_initialized: false,
            pending_error: None,
            config,
        };
        session.write_all()?;
        session.persist()?;
        Ok(session)
    }

    fn access(&mut self, command: Option<MixerCommand>) -> Result<MixerViewState, String> {
        if let Some(error) = self.pending_error.take() { return Err(error); }
        self.verify_identity()?;
        if let Some(command) = command {
            self.apply(command)?;
        }
        self.poll_meters()?;
        Ok(self.state())
    }

    fn verify_identity(&self) -> Result<(), String> {
        let rom = self
            .transport
            .node()
            .config_rom()
            .map_err(|error| format!("Failed to verify ProjectMix identity: {error}"))?;
        if discovery::parse_guid(rom).as_deref() != Some(self.guid.as_str()) {
            return Err("ProjectMix identity changed; reconnect to the device".to_owned());
        }
        Ok(())
    }

    fn poll_meters(&mut self) -> Result<(), String> {
        if self.last_meter_read.is_some_and(|last| last.elapsed() < Duration::from_millis(50)) {
            return Ok(());
        }
        self.last_meter_read = Some(Instant::now());
        const ROTARY_BASE: i16 = i16::MIN / 2;
        self.meter.rotaries = [ROTARY_BASE; 3];
        match MaudioSpecialMeterProtocol::cache(
            self.transport.request(), self.transport.node(), &mut self.meter, TRANSACTION_TIMEOUT_MS,
        ) {
            Ok(()) => { self.meter_available = true; self.meter_error = None; }
            Err(error) => {
                self.meter_available = false;
                self.meter_initialized = false;
                self.meter_error = Some(error.to_string());
                return Ok(());
            }
        }
        let initialized = std::mem::replace(&mut self.meter_initialized, true);
        if !initialized { return Ok(()); }
        let deltas = self.meter.rotaries.map(|value| i32::from(value) - i32::from(ROTARY_BASE));
        if deltas.iter().any(|delta| *delta != 0) { self.verify_identity()?; }
        let writes = apply_encoder_deltas(&mut self.config, deltas);
        if writes.input {
            let next = input_parameters(&self.config);
            write_parameters_partial::<_, MaudioSpecialInputProtocol>(
                &self.transport, &next, &mut self.cache, &mut self.input,
            ).map_err(|error| format!("Failed to update ProjectMix encoder inputs: {error}"))?;
        }
        if writes.aux { self.update_aux()?; }
        if writes.output { self.update_master(Some(0))?; }
        if writes != EncoderWrites::default() { self.persist()?; }
        Ok(())
    }

    fn write_all(&mut self) -> Result<(), String> {
        self.cache = initial_parameter_cache(&self.input, &self.output, &self.aux, &self.mixer);
        crate::debug_log::record("INFO", "projectmix", "writing FFADO-compatible 160-byte initial cache");
        write_parameter_range(&self.transport, 0, &mut self.cache.0)
            .map_err(|error| format!("Failed to initialize ProjectMix parameters: {error}"))?;
        crate::debug_log::record("INFO", "projectmix", "initial cache accepted");
        Ok(())
    }

    fn apply(&mut self, command: MixerCommand) -> Result<(), String> {
        crate::debug_log::record("DEBUG", "projectmix", format!("control {command:?}"));
        match command {
            MixerCommand::InputLabel { input, side, label } => {
                set_input_label(&mut self.config, input, side, label)?;
            }
            MixerCommand::InputLabelColor { input, side, color } => {
                set_input_label_color(&mut self.config, input, side, color)?;
            }
            MixerCommand::InputGain { input, side, value_db } => {
                let value = raw_gain(value_db)?;
                let indices = pair_channels(input)?;
                for index in command_channels(indices, side)? {
                    self.config.input_gains[index] = value;
                }
                let next = input_parameters(&self.config);
                write_parameters_partial::<_, MaudioSpecialInputProtocol>(
                    &self.transport, &next, &mut self.cache, &mut self.input,
                )
                .map_err(|error| format!("Failed to update ProjectMix input level: {error}"))?;
            }
            MixerCommand::InputPan { input, side, value } => {
                let value = raw_pan(value)?;
                let indices = pair_channels(input)?;
                if let Some(side) = side {
                    let index = channel_index(indices, side)?;
                    if index >= 18 {
                        return Err("Pan is unavailable for an unlinked DAW stream input".to_owned());
                    }
                    self.config.input_pans[index] = hardware_pan(value);
                } else {
                    self.config.stereo_balance[input] = value;
                    apply_stereo_pan(&mut self.config, input, value);
                }
                let next = input_parameters(&self.config);
                write_parameters_partial::<_, MaudioSpecialInputProtocol>(
                    &self.transport, &next, &mut self.cache, &mut self.input,
                )
                .map_err(|error| format!("Failed to update ProjectMix pan: {error}"))?;
            }
            MixerCommand::AuxSend { input, side, value_db } => {
                let value = raw_gain(value_db)?;
                let indices = pair_channels(input)?;
                for index in command_channels(indices, side)? {
                    self.config.input_sends[index] = value;
                }
                let next = aux_parameters(&self.config);
                write_parameters_partial::<_, MaudioSpecialAuxProtocol>(
                    &self.transport, &next, &mut self.cache, &mut self.aux,
                )
                .map_err(|error| format!("Failed to update ProjectMix Aux send: {error}"))?;
            }
            MixerCommand::BusAssignment { input, bus, enabled } => {
                validate_pair_bus(input, bus)?;
                self.config.routes[bus][input] = enabled;
                self.update_routes()?;
            }
            MixerCommand::Mute { input, enabled } => {
                validate_pair(input)?;
                self.config.muted_pairs[input] = enabled;
                self.update_routes()?;
            }
            MixerCommand::Solo { input, enabled } => {
                validate_pair(input)?;
                self.config.solo_pairs[input] = enabled;
                self.update_routes()?;
                self.update_aux()?;
            }
            MixerCommand::StereoLink { input, enabled } => {
                validate_pair(input)?;
                let was_enabled = self.config.stereo_pairs[input];
                if was_enabled != enabled {
                    if enabled {
                        let indices = pair_channels(input)?;
                        let gain = average(self.config.input_gains[indices[0]], self.config.input_gains[indices[1]]);
                        let send = average(self.config.input_sends[indices[0]], self.config.input_sends[indices[1]]);
                        self.config.input_gains[indices[0]] = gain;
                        self.config.input_gains[indices[1]] = gain;
                        self.config.input_sends[indices[0]] = send;
                        self.config.input_sends[indices[1]] = send;
                        self.config.stereo_balance[input] = 0;
                        apply_stereo_pan(&mut self.config, input, 0);
                    } else if input >= 9 {
                        let indices = pair_channels(input)?;
                        let gains = stream_stereo_gains(
                            self.config.input_gains[indices[0]],
                            self.config.stereo_balance[input],
                        );
                        self.config.input_gains[indices[0]] = gains[0];
                        self.config.input_gains[indices[1]] = gains[1];
                        self.config.stereo_balance[input] = 0;
                    }
                    self.config.stereo_pairs[input] = enabled;
                    let next = input_parameters(&self.config);
                    write_parameters_partial::<_, MaudioSpecialInputProtocol>(
                        &self.transport, &next, &mut self.cache, &mut self.input,
                    )
                    .map_err(|error| format!("Failed to change ProjectMix stereo linking: {error}"))?;
                    let next_aux = aux_parameters(&self.config);
                    write_parameters_partial::<_, MaudioSpecialAuxProtocol>(
                        &self.transport, &next_aux, &mut self.cache, &mut self.aux,
                    )
                    .map_err(|error| format!("Failed to update linked ProjectMix Aux sends: {error}"))?;
                }
            }
            MixerCommand::AuxMaster { side, value_db } => {
                let value = raw_gain(value_db)?;
                let (gains, _, _, _) = master_settings(&mut self.config, None)?;
                for index in command_channels([0, 1], side)? { gains[index] = value; }
                self.update_master(None)?;
            }
            MixerCommand::OutputGain { output, side, value_db } => {
                let value = raw_gain(value_db)?;
                let (gains, _, _, _) = master_settings(&mut self.config, Some(output))?;
                for index in command_channels([0, 1], side)? { gains[index] = value; }
                self.update_master(Some(output))?;
            }
            MixerCommand::MasterStereo { output, enabled } => {
                if set_master_stereo(&mut self.config, output, enabled)? {
                    self.update_master(output)?;
                }
            }
            MixerCommand::MasterBalance { output, value } => {
                let (_, linked, balance, _) = master_settings(&mut self.config, output)?;
                if !*linked { return Err("ProjectMix output balance requires stereo linking".to_owned()); }
                *balance = raw_pan(value)?;
                self.update_master(output)?;
            }
            MixerCommand::MasterMute { output, enabled } => {
                let (_, _, _, muted) = master_settings(&mut self.config, output)?;
                *muted = enabled;
                self.update_master(output)?;
            }
            MixerCommand::OutputSolo { output, enabled } => {
                let solo = self.config.output_solo.get_mut(output)
                    .ok_or_else(|| "ProjectMix solo is available only on analog outputs".to_owned())?;
                *solo = enabled;
                self.update_master(Some(output))?;
            }
            MixerCommand::LevelEncoderMode { mode } => {
                self.config.level_encoder_mode = mode;
            }
            MixerCommand::OutputSource { output, source } => {
                if output >= 4 {
                    return Err("ProjectMix output index must be between 0 and 3".to_owned());
                }
                if output < 2 {
                    self.config.analog_sources[output] = match source.as_str() {
                        "mixer" => AnalogOutputSource::Mixer,
                        "aux" => AnalogOutputSource::Aux,
                        _ => return Err(format!("Unsupported ProjectMix analog output source '{source}'")),
                    };
                } else {
                    self.config.headphone_sources[output - 2] = match source.as_str() {
                        "mixer_output_12" => HeadphoneOutputSource::MixerOutput12,
                        "mixer_output_34" => HeadphoneOutputSource::MixerOutput34,
                        "aux" => HeadphoneOutputSource::Aux,
                        _ => return Err(format!("Unsupported ProjectMix headphone source '{source}'")),
                    };
                }
                let next = output_parameters(&self.config);
                write_parameters_partial::<_, MaudioSpecialOutputProtocol>(
                    &self.transport, &next, &mut self.cache, &mut self.output,
                )
                .map_err(|error| format!("Failed to update ProjectMix output source: {error}"))?;
            }
        }
        self.persist()
    }

    fn update_routes(&mut self) -> Result<(), String> {
        let next = mixer_parameters(&self.config);
        write_parameters_partial::<_, MaudioSpecialMixerProtocol>(
            &self.transport, &next, &mut self.cache, &mut self.mixer,
        )
        .map_err(|error| format!("Failed to update ProjectMix routing: {error}"))
    }

    fn update_master(&mut self, output: Option<usize>) -> Result<(), String> {
        if output.is_some() {
            let next = output_parameters(&self.config);
            write_parameters_partial::<_, MaudioSpecialOutputProtocol>(
                &self.transport, &next, &mut self.cache, &mut self.output,
            ).map_err(|error| format!("Failed to update ProjectMix output: {error}"))
        } else {
            let next = aux_parameters(&self.config);
            write_parameters_partial::<_, MaudioSpecialAuxProtocol>(
                &self.transport, &next, &mut self.cache, &mut self.aux,
            ).map_err(|error| format!("Failed to update ProjectMix Aux master: {error}"))
        }
    }

    fn update_aux(&mut self) -> Result<(), String> {
        let next = aux_parameters(&self.config);
        write_parameters_partial::<_, MaudioSpecialAuxProtocol>(
            &self.transport, &next, &mut self.cache, &mut self.aux,
        )
        .map_err(|error| format!("Failed to update ProjectMix Aux routing: {error}"))
    }

    fn state(&self) -> MixerViewState {
        let effective = effective_routes(&self.config);
        let inputs = (0..PAIR_COUNT)
            .map(|id| {
                let indices = [id * 2, id * 2 + 1];
                MixerInput {
                    id,
                    label: INPUT_PAIR_LABELS[id].to_owned(),
                    custom_label: self.config.input_labels[id].clone(),
                    side_labels: self.config.input_side_labels[id].clone(),
                    label_color: self.config.input_label_colors[id].clone(),
                    side_label_colors: self.config.input_side_label_colors[id].clone(),
                    levels_db: indices.map(|index| raw_db(self.config.input_gains[index])),
                    meter_db: self.meter_available.then(|| input_meter_levels(&self.meter, id)).flatten(),
                    aux_send_db: indices.map(|index| raw_db(self.config.input_sends[index])),
                    pan: indices.map(|index| f32::from(hardware_pan(self.config.input_pans[index])) / 32768.0),
                    balance: f32::from(self.config.stereo_balance[id]) / 32768.0,
                    linked: self.config.stereo_pairs[id],
                    pan_available: id < 9 || self.config.stereo_pairs[id],
                    bus_assignments: std::array::from_fn(|bus| self.config.routes[bus][id]),
                    effective_bus_assignments: std::array::from_fn(|bus| effective[bus][id]),
                    muted: self.config.muted_pairs[id],
                    solo: self.config.solo_pairs[id],
                }
            })
            .collect();

        let outputs = (0..4)
            .map(|id| {
                let start = if id < 2 { id * 2 } else { 4 + (id - 2) * 2 };
                let (source, source_options) = if id < 2 {
                    let options = vec![
                        MixerOption { value: "mixer".to_owned(), label: "Mixer".to_owned() },
                        MixerOption { value: "aux".to_owned(), label: "Aux".to_owned() },
                    ];
                    let source = match self.config.analog_sources[id] {
                        AnalogOutputSource::Mixer => options[0].clone(),
                        AnalogOutputSource::Aux => options[1].clone(),
                    };
                    (source, options)
                } else {
                    let options = vec![
                        MixerOption { value: "mixer_output_12".to_owned(), label: "Mix 1/2".to_owned() },
                        MixerOption { value: "mixer_output_34".to_owned(), label: "Mix 3/4".to_owned() },
                        MixerOption { value: "aux".to_owned(), label: "Aux".to_owned() },
                    ];
                    let source = match self.config.headphone_sources[id - 2] {
                        HeadphoneOutputSource::MixerOutput12 => options[0].clone(),
                        HeadphoneOutputSource::MixerOutput34 => options[1].clone(),
                        HeadphoneOutputSource::Aux => options[2].clone(),
                    };
                    (source, options)
                };
                let label = ["Out 1/2", "Out 3/4", "Headphones 1", "Headphones 2"][id];
                MixerOutput {
                    id,
                    label: label.to_owned(),
                    levels_db: [raw_db(self.config.output_gains[start]), raw_db(self.config.output_gains[start + 1])],
                    meter_db: self.meter_available.then(|| output_meter_levels(&self.meter, id)).flatten(),
                    linked: self.config.output_stereo[id],
                    balance: f32::from(self.config.output_balance[id]) / 32768.0,
                    muted: self.config.output_mute[id],
                    solo: id < 2 && self.config.output_solo[id],
                    source,
                    source_options,
                }
            })
            .collect();

        MixerViewState {
            buses: [
                MixerBus { id: 0, label: "1/2".to_owned() },
                MixerBus { id: 1, label: "3/4".to_owned() },
            ],
            inputs,
            aux_master: MixerMaster {
                levels_db: self.config.aux_master.map(raw_db),
                meter_db: self.meter_available.then(|| self.meter.aux_outputs.map(meter_db)),
                linked: self.config.aux_stereo,
                balance: f32::from(self.config.aux_balance) / 32768.0,
                muted: self.config.aux_mute,
            },
            outputs,
            meter_error: self.meter_error.clone(),
            level_encoder_mode: self.config.level_encoder_mode,
        }
    }

    fn persist(&self) -> Result<(), String> {
        let path = config_path(&self.guid)?;
        let directory = path
            .parent()
            .ok_or_else(|| "ProjectMix config path has no parent directory".to_owned())?;
        fs::create_dir_all(directory)
            .map_err(|error| format!("Could not create FireMix config directory: {error}"))?;
        let data = serde_json::to_vec_pretty(&self.config)
            .map_err(|error| format!("Could not serialize ProjectMix config: {error}"))?;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_nanos();
        let temporary = directory.join(format!(".{}.{}.tmp", std::process::id(), nonce));
        fs::write(&temporary, data)
            .map_err(|error| format!("Could not write ProjectMix config: {error}"))?;
        if let Err(error) = fs::rename(&temporary, &path) {
            let _ = fs::remove_file(&temporary);
            return Err(format!("Could not save ProjectMix config: {error}"));
        }
        Ok(())
    }
}

fn meter_db(value: i16) -> f32 {
    if value <= MaudioSpecialMeterProtocol::LEVEL_MIN {
        -144.0
    } else {
        20.0 * (f32::from(value) / f32::from(MaudioSpecialMeterProtocol::LEVEL_MAX)).log10()
    }
}

fn input_meter_levels(meter: &MaudioSpecialMeterState, input: usize) -> Option<[f32; 2]> {
    let values = match input {
        0..=3 => &meter.analog_inputs[input * 2..input * 2 + 2],
        4 => &meter.spdif_inputs[..],
        5..=8 => &meter.adat_inputs[(input - 5) * 2..(input - 5) * 2 + 2],
        _ => return None,
    };
    Some([meter_db(values[0]), meter_db(values[1])])
}

fn output_meter_levels(meter: &MaudioSpecialMeterState, output: usize) -> Option<[f32; 2]> {
    let values = match output {
        0..=1 => &meter.analog_outputs[output * 2..output * 2 + 2],
        2..=3 => &meter.headphone[(output - 2) * 2..(output - 2) * 2 + 2],
        _ => return None,
    };
    Some([meter_db(values[0]), meter_db(values[1])])
}

fn config_path(guid: &str) -> Result<PathBuf, String> {
    if guid.len() != 16 || !guid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("Invalid ProjectMix hardware GUID".to_owned());
    }
    let directory = dirs::config_dir()
        .ok_or_else(|| "Could not determine the configuration directory".to_owned())?
        .join("firemix");
    Ok(directory.join(format!("{guid}-projectmix.json")))
}

fn validate_config(config: &ProjectMixConfig, guid: &str) -> Result<(), String> {
    if config.version != CONFIG_VERSION || config.guid != guid {
        return Err("ProjectMix config version or device GUID does not match".to_owned());
    }
    if config.input_gains.iter().any(|value| *value > 0)
        || config.input_sends.iter().any(|value| *value > 0)
        || config.aux_master.iter().any(|value| *value > 0)
        || config.output_gains.iter().any(|value| *value > 0)
    {
        return Err("ProjectMix config contains out-of-range gain values".to_owned());
    }
    if config.input_label_colors.iter().chain(config.input_side_label_colors.iter().flatten())
        .flatten()
        .any(|color| !crate::label_colors::is_valid_label_color(color))
    {
        return Err("ProjectMix config contains an invalid label color".to_owned());
    }
    Ok(())
}

fn set_input_label(config: &mut ProjectMixConfig, input: usize, side: Option<usize>, label: Option<String>) -> Result<(), String> {
    let target = match side {
        Some(side) => config.input_side_labels.get_mut(input)
            .and_then(|labels| labels.get_mut(side)),
        None => config.input_labels.get_mut(input),
    }.ok_or_else(|| "ProjectMix input pair or side is out of range".to_owned())?;
    *target = label.and_then(|value| {
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    });
    Ok(())
}

fn set_input_label_color(config: &mut ProjectMixConfig, input: usize, side: Option<usize>, color: Option<String>) -> Result<(), String> {
    let target = match side {
        Some(side) => config.input_side_label_colors.get_mut(input)
            .and_then(|colors| colors.get_mut(side)),
        None => config.input_label_colors.get_mut(input),
    }.ok_or_else(|| "ProjectMix input pair or side is out of range".to_owned())?;
    *target = match color {
        Some(value) if !value.trim().is_empty() => {
            let trimmed = value.trim();
            if !crate::label_colors::is_valid_label_color(trimmed) {
                return Err(format!("Invalid label color '{trimmed}'"));
            }
            Some(trimmed.to_owned())
        }
        _ => None,
    };
    Ok(())
}

fn default_config(guid: &str) -> ProjectMixConfig {
    let input_gains = [0; INPUT_COUNT];
    let mut input_pans = [0; INPUT_COUNT];
    for pair in 0..9 {
        input_pans[pair * 2] = 0x7ffe;
        input_pans[pair * 2 + 1] = i16::MIN;
    }

    ProjectMixConfig {
        version: CONFIG_VERSION,
        guid: guid.to_owned(),
        input_gains,
        input_sends: [0; INPUT_COUNT],
        input_pans,
        input_labels: std::array::from_fn(|_| None),
        input_side_labels: std::array::from_fn(|_| [None, None]),
        input_label_colors: std::array::from_fn(|_| None),
        input_side_label_colors: std::array::from_fn(|_| [None, None]),
        stereo_pairs: [true; PAIR_COUNT],
        stereo_balance: [0; PAIR_COUNT],
        routes: [[false; PAIR_COUNT]; 2],
        muted_pairs: [false; PAIR_COUNT],
        solo_pairs: [false; PAIR_COUNT],
        aux_master: [0; 2],
        output_gains: [0; 8],
        output_stereo: default_output_stereo(),
        output_balance: [0; 4],
        output_mute: [false; 4],
        output_solo: [false; 2],
        aux_stereo: default_aux_stereo(),
        aux_balance: 0,
        aux_mute: false,
        level_encoder_mode: LevelEncoderMode::default(),
        analog_sources: [AnalogOutputSource::Mixer; 2],
        headphone_sources: [HeadphoneOutputSource::MixerOutput12; 2],
    }
}

fn default_output_stereo() -> [bool; 4] { [true; 4] }

fn default_aux_stereo() -> bool { true }

#[derive(Default, Debug, PartialEq, Eq)]
struct EncoderWrites { input: bool, aux: bool, output: bool }

fn adjust_encoder_gain(value: i16, delta: i32) -> i16 {
    if delta == 0 { return value; }
    const FLOOR: i32 = -60 * 256;
    if value == i16::MIN && delta < 0 { return value; }
    let current = if value == i16::MIN { FLOOR } else { i32::from(value) };
    let next = (current + delta).clamp(FLOOR, 0);
    if next <= FLOOR { i16::MIN } else { next as i16 }
}

fn adjust_encoder_gains(gains: &mut [i16], delta: i32) -> bool {
    let mut changed = false;
    for gain in gains {
        let next = adjust_encoder_gain(*gain, delta);
        changed |= next != *gain;
        *gain = next;
    }
    changed
}

fn apply_encoder_deltas(config: &mut ProjectMixConfig, deltas: [i32; 3]) -> EncoderWrites {
    let mut writes = EncoderWrites::default();
    for (headphone, delta) in deltas[..2].iter().copied().enumerate() {
        if delta != 0 {
            let gains = &mut config.output_gains[4 + headphone * 2..6 + headphone * 2];
            writes.output |= adjust_encoder_gains(gains, delta);
        }
    }
    let delta = deltas[2];
    if delta != 0 {
        match config.level_encoder_mode {
            LevelEncoderMode::SwReturnBus => writes.input |= adjust_encoder_gains(&mut config.input_gains[18..22], delta),
            LevelEncoderMode::InputBus => writes.input |= adjust_encoder_gains(&mut config.input_gains[..18], delta),
            LevelEncoderMode::AnalogOutputs => writes.output |= adjust_encoder_gains(&mut config.output_gains[..4], delta),
            LevelEncoderMode::AuxMaster => writes.aux |= adjust_encoder_gains(&mut config.aux_master, delta),
            LevelEncoderMode::AuxSend => writes.aux |= adjust_encoder_gains(&mut config.input_sends, delta),
        }
    }
    writes
}

fn master_settings(config: &mut ProjectMixConfig, output: Option<usize>) -> Result<(&mut [i16], &mut bool, &mut i16, &mut bool), String> {
    match output {
        None => Ok((&mut config.aux_master, &mut config.aux_stereo, &mut config.aux_balance, &mut config.aux_mute)),
        Some(index) if index < 4 => Ok((
            &mut config.output_gains[index * 2..index * 2 + 2], &mut config.output_stereo[index],
            &mut config.output_balance[index], &mut config.output_mute[index],
        )),
        _ => Err("ProjectMix output index must be between 0 and 3".to_owned()),
    }
}

fn balanced_master_gains(gains: [i16; 2], balance: i16) -> [i16; 2] {
    [stream_stereo_gains(gains[0], balance)[0], stream_stereo_gains(gains[1], balance)[1]]
}

fn set_master_stereo(config: &mut ProjectMixConfig, output: Option<usize>, enabled: bool) -> Result<bool, String> {
    let (gains, linked, balance, _) = master_settings(config, output)?;
    if *linked == enabled { return Ok(false); }
    if enabled {
        let gain = average(gains[0], gains[1]);
        gains.fill(gain);
    } else {
        gains.copy_from_slice(&balanced_master_gains([gains[0], gains[1]], *balance));
    }
    *linked = enabled;
    *balance = 0;
    Ok(true)
}

fn effective_master_gains(gains: [i16; 2], linked: bool, balance: i16, muted: bool) -> [i16; 2] {
    if muted {
        [i16::MIN; 2]
    } else if linked {
        balanced_master_gains(gains, balance)
    } else {
        gains
    }
}

fn input_parameters(config: &ProjectMixConfig) -> MaudioSpecialInputParameters {
    let mut stream_gains = std::array::from_fn(|index| config.input_gains[18 + index]);
    for (pair_offset, pair) in (9..11).enumerate() {
        if config.stereo_pairs[pair] {
            let balance = config.stereo_balance[pair];
            let indices = [18 + pair_offset * 2, 19 + pair_offset * 2];
            let gains = stream_stereo_gains(config.input_gains[indices[0]], balance);
            stream_gains[pair_offset * 2] = gains[0];
            stream_gains[pair_offset * 2 + 1] = gains[1];
        }
    }
    MaudioSpecialInputParameters {
        stream_gains,
        analog_gains: std::array::from_fn(|index| config.input_gains[index]),
        spdif_gains: std::array::from_fn(|index| config.input_gains[8 + index]),
        adat_gains: std::array::from_fn(|index| config.input_gains[10 + index]),
        analog_balances: std::array::from_fn(|index| config.input_pans[index]),
        spdif_balances: std::array::from_fn(|index| config.input_pans[8 + index]),
        adat_balances: std::array::from_fn(|index| config.input_pans[10 + index]),
    }
}

fn aux_parameters(config: &ProjectMixConfig) -> MaudioSpecialAuxParameters {
    let has_solo = config.solo_pairs.iter().any(|solo| *solo);
    let send = |index: usize| {
        let pair = index / 2;
        if has_solo && !config.solo_pairs[pair] {
            i16::MIN
        } else {
            config.input_sends[index]
        }
    };
    MaudioSpecialAuxParameters {
        output_volumes: effective_master_gains(config.aux_master, config.aux_stereo, config.aux_balance, config.aux_mute),
        analog_gains: std::array::from_fn(send),
        spdif_gains: std::array::from_fn(|index| send(8 + index)),
        adat_gains: std::array::from_fn(|index| send(10 + index)),
        stream_gains: std::array::from_fn(|index| send(18 + index)),
    }
}

fn mixer_parameters(config: &ProjectMixConfig) -> MaudioSpecialMixerParameters {
    let routes = effective_routes(config);
    MaudioSpecialMixerParameters {
        analog_pairs: std::array::from_fn(|bus| std::array::from_fn(|index| routes[bus][index])),
        spdif_pairs: std::array::from_fn(|bus| routes[bus][4]),
        adat_pairs: std::array::from_fn(|bus| std::array::from_fn(|index| routes[bus][5 + index])),
        stream_pairs: std::array::from_fn(|bus| std::array::from_fn(|index| routes[bus][9 + index])),
    }
}

fn output_parameters(config: &ProjectMixConfig) -> MaudioSpecialOutputParameters {
    let solo_active = config.output_solo.iter().any(|enabled| *enabled);
    let gains: [[i16; 2]; 4] = std::array::from_fn(|output| {
        let start = output * 2;
        let muted = config.output_mute[output]
            || (output < 2 && solo_active && !config.output_solo[output]);
        effective_master_gains(
            [config.output_gains[start], config.output_gains[start + 1]],
            config.output_stereo[output], config.output_balance[output], muted,
        )
    });
    MaudioSpecialOutputParameters {
        analog_volumes: std::array::from_fn(|index| gains[index / 2][index % 2]),
        analog_pair_sources: config.analog_sources.map(|source| match source {
            AnalogOutputSource::Mixer => HardwareOutputSource::MixerOutputPair,
            AnalogOutputSource::Aux => HardwareOutputSource::AuxOutputPair0,
        }),
        headphone_volumes: std::array::from_fn(|index| gains[2 + index / 2][index % 2]),
        headphone_pair_sources: config.headphone_sources.map(|source| match source {
            HeadphoneOutputSource::MixerOutput12 => HardwareHeadphoneSource::MixerOutputPair0,
            HeadphoneOutputSource::MixerOutput34 => HardwareHeadphoneSource::MixerOutputPair1,
            HeadphoneOutputSource::Aux => HardwareHeadphoneSource::AuxOutputPair0,
        }),
    }
}

fn effective_routes(config: &ProjectMixConfig) -> [[bool; PAIR_COUNT]; 2] {
    let has_solo = config.solo_pairs.iter().any(|solo| *solo);
    std::array::from_fn(|bus| {
        std::array::from_fn(|pair| {
            if config.muted_pairs[pair] {
                false
            } else if has_solo {
                config.solo_pairs[pair]
            } else {
                config.routes[bus][pair]
            }
        })
    })
}

fn apply_stereo_pan(config: &mut ProjectMixConfig, pair: usize, value: i16) {
    if pair < 9 {
        let indices = [pair * 2, pair * 2 + 1];
        let centered = [0x7ffe_i16, i16::MIN];
        if value > 0 {
            let span = i32::from(centered[0]) - i32::from(i16::MIN);
            config.input_pans[indices[0]] = (i32::from(centered[0]) - i32::from(value) * span / i32::from(i16::MAX)) as i16;
            config.input_pans[indices[1]] = centered[1];
        } else if value < 0 {
            config.input_pans[indices[0]] = centered[0];
            let span = i32::from(i16::MAX) - i32::from(centered[1]);
            config.input_pans[indices[1]] = (i32::from(centered[1]) + i32::from(value.unsigned_abs()) * span / 32768) as i16;
        } else {
            config.input_pans[indices[0]] = centered[0];
            config.input_pans[indices[1]] = centered[1];
        }
    }
}

fn hardware_pan(value: i16) -> i16 {
    match value {
        i16::MIN => i16::MAX,
        i16::MAX => i16::MIN,
        _ => -value,
    }
}

fn stream_stereo_gains(gain: i16, balance: i16) -> [i16; 2] {
    let balance_range = if balance > 0 { i32::from(i16::MAX) } else { 32768 };
    let attenuation = (i32::from(balance.unsigned_abs()) * 32768 / balance_range).min(32768);
    let mut gains = [gain, gain];
    if balance > 0 {
        gains[0] = (i32::from(gain) - attenuation).max(i32::from(i16::MIN)) as i16;
    } else if balance < 0 {
        gains[1] = (i32::from(gain) - attenuation).max(i32::from(i16::MIN)) as i16;
    }
    gains
}

fn raw_db(value: i16) -> Option<f32> {
    (value != i16::MIN).then(|| f32::from(value) / 256.0)
}

fn raw_gain(value_db: Option<f32>) -> Result<i16, String> {
    match value_db {
        None => Ok(i16::MIN),
        Some(value) if value.is_finite() && (-128.0..=0.0).contains(&value) => {
            Ok((value * 256.0).round() as i16)
        }
        Some(value) => Err(format!("Mixer gain must be finite and between -128 and 0 dB, got {value}")),
    }
}

fn raw_pan(value: f32) -> Result<i16, String> {
    if !value.is_finite() || !(-1.0..=1.0).contains(&value) {
        return Err(format!("Mixer pan must be finite and between -1 and 1, got {value}"));
    }
    Ok(if value <= -1.0 { i16::MIN } else { (value * f32::from(i16::MAX)).round() as i16 })
}

fn average(left: i16, right: i16) -> i16 {
    ((i32::from(left) + i32::from(right)) / 2) as i16
}

fn pair_channels(pair: usize) -> Result<[usize; 2], String> {
    validate_pair(pair)?;
    Ok([pair * 2, pair * 2 + 1])
}

fn validate_pair(pair: usize) -> Result<(), String> {
    if pair >= PAIR_COUNT {
        Err(format!("ProjectMix input pair must be between 0 and {}", PAIR_COUNT - 1))
    } else {
        Ok(())
    }
}

fn validate_pair_bus(pair: usize, bus: usize) -> Result<(), String> {
    validate_pair(pair)?;
    if bus >= 2 {
        Err("ProjectMix output bus must be 0 or 1".to_owned())
    } else {
        Ok(())
    }
}

fn channel_index(indices: [usize; 2], channel: usize) -> Result<usize, String> {
    indices
        .get(channel)
        .copied()
        .ok_or_else(|| "ProjectMix channel must be 0 or 1 within a pair".to_owned())
}

fn command_channels(indices: [usize; 2], channel: Option<usize>) -> Result<Vec<usize>, String> {
    match channel {
        Some(channel) => Ok(vec![channel_index(indices, channel)?]),
        None => Ok(indices.to_vec()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoder_targets_and_mode_survive_configuration_round_trip() {
        let mut config = default_config("0000000000000001");
        config.input_gains.fill(-2048);
        config.input_sends.fill(-2048);
        config.output_gains.fill(-2048);
        config.level_encoder_mode = LevelEncoderMode::InputBus;
        let writes = apply_encoder_deltas(&mut config, [1024, -1024, 1024]);
        assert_eq!(writes, EncoderWrites { input: true, aux: false, output: true });
        assert_eq!(&config.input_gains[..18], &[-1024; 18]);
        assert_eq!(&config.input_gains[18..], &[-2048; 4]);
        assert_eq!(&config.output_gains[4..], &[-1024, -1024, -3072, -3072]);
        let restored: ProjectMixConfig = serde_json::from_slice(&serde_json::to_vec(&config).unwrap()).unwrap();
        assert_eq!(restored.level_encoder_mode, LevelEncoderMode::InputBus);
        config.level_encoder_mode = LevelEncoderMode::AnalogOutputs;
        assert_eq!(apply_encoder_deltas(&mut config, [0, 0, -1024]), EncoderWrites { input: false, aux: false, output: true });
        assert_eq!(&config.output_gains[..4], &[-3072; 4]);
        assert_eq!(&config.output_gains[4..], &[-1024, -1024, -3072, -3072]);
        assert_eq!(config.aux_master, [0; 2]);
        config.level_encoder_mode = LevelEncoderMode::AuxMaster;
        assert_eq!(apply_encoder_deltas(&mut config, [0, 0, -1024]), EncoderWrites { input: false, aux: true, output: false });
        assert_eq!(config.aux_master, [-1024; 2]);
        assert_eq!(&config.output_gains[..4], &[-3072; 4]);
        let restored: ProjectMixConfig = serde_json::from_slice(&serde_json::to_vec(&config).unwrap()).unwrap();
        assert_eq!(restored.level_encoder_mode, LevelEncoderMode::AuxMaster);
        config.level_encoder_mode = LevelEncoderMode::AuxSend;
        assert_eq!(apply_encoder_deltas(&mut config, [0, 0, 1024]).aux, true);
        assert_eq!(config.input_sends, [-1024; INPUT_COUNT]);
        config.level_encoder_mode = LevelEncoderMode::SwReturnBus;
        assert_eq!(apply_encoder_deltas(&mut config, [0, 0, -1024]).input, true);
        assert_eq!(&config.input_gains[18..], &[-3072; 4]);
        assert_eq!(adjust_encoder_gain(i16::MIN, 1024), -56 * 256);
        assert_eq!(adjust_encoder_gain(i16::MIN, -1024), i16::MIN);
        assert_eq!(adjust_encoder_gain(-256, 1024), 0);
        let mut legacy = serde_json::to_value(&config).unwrap();
        legacy["level_encoder_mode"] = "output_bus".into();
        let restored: ProjectMixConfig = serde_json::from_value(legacy.clone()).unwrap();
        assert_eq!(restored.level_encoder_mode, LevelEncoderMode::AnalogOutputs);
        legacy.as_object_mut().unwrap().remove("level_encoder_mode");
        let restored: ProjectMixConfig = serde_json::from_value(legacy).unwrap();
        assert_eq!(restored.level_encoder_mode, LevelEncoderMode::SwReturnBus);
    }

    #[test]
    fn output_mute_solo_and_balance_preserve_stored_faders() {
        let mut config = default_config("0000000000000001");
        config.output_gains = [-256, -256, -512, -512, -768, -768, -1024, -1024];
        config.aux_master = [-1280, -1280];
        config.output_solo[0] = true;
        let output = output_parameters(&config);
        assert_eq!(output.analog_volumes, [-256, -256, i16::MIN, i16::MIN]);
        assert_eq!(output.headphone_volumes, [-768, -768, -1024, -1024]);
        assert_eq!(aux_parameters(&config).output_volumes, [-1280, -1280]);
        config.output_mute[0] = true;
        config.aux_mute = true;
        assert_eq!(output_parameters(&config).analog_volumes, [i16::MIN; 4]);
        assert_eq!(aux_parameters(&config).output_volumes, [i16::MIN; 2]);
        config.output_mute[0] = false;
        config.output_solo = [false; 2];
        config.aux_mute = false;
        config.output_balance[0] = i16::MIN;
        assert_eq!(output_parameters(&config).analog_volumes, [-256, i16::MIN, -512, -512]);
        assert_eq!(config.output_gains[..4], [-256, -256, -512, -512]);
        config.output_balance[0] = 0;
        config.output_gains[1] = -384;
        assert_eq!(output_parameters(&config).analog_volumes[..2], [-256, -384]);
        let mut legacy = serde_json::to_value(&config).unwrap();
        for field in ["output_stereo", "output_balance", "output_mute", "output_solo", "aux_stereo", "aux_balance", "aux_mute"] {
            legacy.as_object_mut().unwrap().remove(field);
        }
        let restored: ProjectMixConfig = serde_json::from_value(legacy).unwrap();
        assert_eq!(restored.output_stereo, [true; 4]);
        assert!(restored.aux_stereo);
        assert_eq!(output_parameters(&restored).analog_volumes[..2], [-256, -384]);
    }

    #[test]
    fn master_stereo_split_preserves_balance_and_link_averages() {
        let mut config = default_config("0000000000000001");
        config.output_gains[..2].copy_from_slice(&[-256, -512]);
        config.output_balance[0] = i16::MIN;
        let before = output_parameters(&config).analog_volumes;
        assert!(set_master_stereo(&mut config, Some(0), false).unwrap());
        assert_eq!(output_parameters(&config).analog_volumes, before);
        assert!(!config.output_stereo[0]);
        assert_eq!(config.output_balance[0], 0);
        config.output_gains[..2].copy_from_slice(&[-256, -512]);
        assert!(set_master_stereo(&mut config, Some(0), true).unwrap());
        assert_eq!(&config.output_gains[..2], &[-384, -384]);
        assert!(!set_master_stereo(&mut config, Some(0), true).unwrap());
        config.aux_balance = i16::MAX;
        let before_aux = aux_parameters(&config).output_volumes;
        assert!(set_master_stereo(&mut config, None, false).unwrap());
        assert_eq!(aux_parameters(&config).output_volumes, before_aux);
        assert!(set_master_stereo(&mut config, Some(4), true).is_err());
    }

    #[test]
    #[ignore = "requires FIREMIX_METER_NODE pointing to a connected ProjectMix"]
    fn connected_projectmix_meter_is_readable() {
        let node = std::env::var("FIREMIX_METER_NODE").expect("FIREMIX_METER_NODE is required");
        let transport = BebobTransport::open(&node).expect("ProjectMix transport should open");
        let mut meter = MaudioSpecialMeterState::default();
        MaudioSpecialMeterProtocol::cache(transport.request(), transport.node(), &mut meter, TRANSACTION_TIMEOUT_MS)
            .expect("ProjectMix meter should be readable");
        println!("analog inputs: {:?}; analog outputs: {:?} ({:?} dBFS); headphones: {:?}; aux: {:?}",
            meter.analog_inputs, meter.analog_outputs, meter.analog_outputs.map(meter_db), meter.headphone, meter.aux_outputs);
        let mut peaks = [0; 4];
        for _ in 0..50 {
            MaudioSpecialMeterProtocol::cache(transport.request(), transport.node(), &mut meter, TRANSACTION_TIMEOUT_MS)
                .expect("ProjectMix meter should remain readable");
            for (peak, level) in peaks.iter_mut().zip(meter.analog_outputs) {
                *peak = (*peak).max(level);
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        println!("two-second analog output peaks: {:?} ({:?} dBFS)", peaks, peaks.map(meter_db));
    }

    #[test]
    fn projectmix_meter_mapping_uses_protocol_channels_and_scale() {
        let mut meter = MaudioSpecialMeterState::default();
        meter.analog_inputs[2] = i16::MAX;
        meter.spdif_inputs[0] = i16::MAX;
        meter.adat_inputs[6] = i16::MAX;
        meter.analog_outputs[2] = i16::MAX;
        meter.headphone[2] = i16::MAX;
        assert_eq!(meter_db(0), -144.0);
        assert_eq!(meter_db(i16::MAX), 0.0);
        assert!((meter_db(i16::MAX / 2) + 6.02).abs() < 0.01);
        assert!(meter_db(1) < -90.0);
        assert!((meter_db(41) + 58.05).abs() < 0.1);
        assert!((meter_db(578) + 35.07).abs() < 0.1);
        assert_eq!(input_meter_levels(&meter, 1), Some([0.0, -144.0]));
        assert_eq!(input_meter_levels(&meter, 4), Some([0.0, -144.0]));
        assert_eq!(input_meter_levels(&meter, 8), Some([0.0, -144.0]));
        assert_eq!(input_meter_levels(&meter, 9), None);
        assert_eq!(output_meter_levels(&meter, 1), Some([0.0, -144.0]));
        assert_eq!(output_meter_levels(&meter, 3), Some([0.0, -144.0]));
        assert_eq!(output_meter_levels(&meter, 4), None);
    }

    #[test]
    fn input_labels_round_trip_and_old_configs_remain_compatible() {
        let mut config = default_config("0000000000000001");
        set_input_label(&mut config, 1, None, Some("  Vocals  ".to_owned())).unwrap();
        set_input_label(&mut config, 1, Some(0), Some(" Left mic ".to_owned())).unwrap();
        set_input_label(&mut config, 1, Some(1), Some("Right mic".to_owned())).unwrap();
        let mut json = serde_json::to_value(&config).unwrap();
        let restored: ProjectMixConfig = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(restored.input_labels[1].as_deref(), Some("Vocals"));
        assert_eq!(restored.input_side_labels[1], [Some("Left mic".to_owned()), Some("Right mic".to_owned())]);
        json.as_object_mut().unwrap().remove("input_side_labels");
        let previous_config: ProjectMixConfig = serde_json::from_value(json.clone()).unwrap();
        assert!(previous_config.input_side_labels.iter().flatten().all(Option::is_none));
        assert_eq!(previous_config.input_labels[1].as_deref(), Some("Vocals"));
        json.as_object_mut().unwrap().remove("input_labels");
        let old_config: ProjectMixConfig = serde_json::from_value(json).unwrap();
        assert!(old_config.input_labels.iter().all(Option::is_none));
        set_input_label(&mut config, 1, None, Some("  ".to_owned())).unwrap();
        assert_eq!(config.input_labels[1], None);
        assert!(set_input_label(&mut config, PAIR_COUNT, None, Some("Invalid".to_owned())).is_err());
        assert!(set_input_label(&mut config, 1, Some(2), Some("Invalid".to_owned())).is_err());
        let command: MixerCommand = serde_json::from_str(r#"{"type":"input_label","input":1,"label":"old"}"#).unwrap();
        assert!(matches!(command, MixerCommand::InputLabel { side: None, .. }));

        set_input_label_color(&mut config, 1, None, Some("teal".to_owned())).unwrap();
        set_input_label_color(&mut config, 1, Some(0), Some("amber".to_owned())).unwrap();
        set_input_label_color(&mut config, 1, Some(1), None).unwrap();
        validate_config(&config, "0000000000000001").unwrap();
        let mut color_json = serde_json::to_value(&config).unwrap();
        let restored_colors: ProjectMixConfig = serde_json::from_value(color_json.clone()).unwrap();
        assert_eq!(restored_colors.input_label_colors[1].as_deref(), Some("teal"));
        assert_eq!(restored_colors.input_side_label_colors[1], [Some("amber".to_owned()), None]);
        color_json.as_object_mut().unwrap().remove("input_label_colors");
        color_json.as_object_mut().unwrap().remove("input_side_label_colors");
        let legacy_colors: ProjectMixConfig = serde_json::from_value(color_json).unwrap();
        assert!(legacy_colors.input_label_colors.iter().all(Option::is_none));
        assert!(legacy_colors.input_side_label_colors.iter().flatten().all(Option::is_none));
        assert!(set_input_label_color(&mut config, 1, None, Some("invalid".to_owned())).is_err());
        assert!(set_input_label_color(&mut config, PAIR_COUNT, None, Some("teal".to_owned())).is_err());
        assert!(set_input_label_color(&mut config, 1, Some(2), Some("teal".to_owned())).is_err());
        config.input_label_colors[0] = Some("invalid".to_owned());
        assert!(validate_config(&config, "0000000000000001").is_err());
    }

    #[test]
    fn parameter_address_matches_bebob_application_space() {
        assert_eq!(PROJECTMIX_PARAMETER_OFFSET, 0xffc7_0070_0000);
    }

    #[test]
    fn parameter_writes_choose_quadlet_or_block_tcode_by_payload_size() {
        assert_eq!(parameter_tcode(4), FwTcode::WriteQuadletRequest);
        assert_eq!(parameter_tcode(8), FwTcode::WriteBlockRequest);
        assert_eq!(parameter_tcode(0xa0), FwTcode::WriteBlockRequest);
    }

    #[test]
    fn only_busy_block_writes_fall_back_to_quadlets() {
        assert!(should_split_busy_block(FwTcode::WriteBlockRequest, 0xa0, Some(FwReqError::Busy)));
        assert!(!should_split_busy_block(FwTcode::WriteQuadletRequest, 4, Some(FwReqError::Busy)));
        assert!(!should_split_busy_block(FwTcode::WriteBlockRequest, 0xa0, Some(FwReqError::AddressError)));
        assert!(!should_split_busy_block(FwTcode::WriteBlockRequest, 7, Some(FwReqError::Busy)));
    }

    #[test]
    fn partial_parameter_update_targets_only_changed_quadlets() {
        let current = [0; 16];
        let mut next = current;
        next[8..12].copy_from_slice(&[1, 2, 3, 4]);
        let ranges = [0..16];
        let range_refs = [&ranges[0]];

        assert_eq!(changed_quadlet_offsets(&current, &next, &range_refs), [8]);
    }

    #[test]
    fn first_run_cache_matches_ffado_projectmix_initialization_image() {
        let config = default_config("0000000000000001");
        let cache = initial_parameter_cache(
            &input_parameters(&config),
            &output_parameters(&config),
            &aux_parameters(&config),
            &mixer_parameters(&config),
        );
        let expected_balance_words = [0x7f, 0xfe, 0x80, 0x00].repeat(9);

        assert_eq!(&cache.0[..0x40], &[0; 0x40]);
        assert_eq!(&cache.0[0x40..0x64], expected_balance_words);
        assert_eq!(&cache.0[0x64..], &[0; 0x3c]);
    }

    #[test]
    fn first_solo_routes_only_soloed_unmuted_pairs_to_both_buses() {
        let mut config = default_config("0000000000000001");
        config.routes[0][0] = true;
        config.routes[1][1] = true;
        config.solo_pairs[2] = true;

        let routes = effective_routes(&config);

        assert!(routes[0][2]);
        assert!(routes[1][2]);
        assert!(!routes[0][0]);
        assert!(!routes[1][1]);
    }

    #[test]
    fn mute_overrides_solo_and_aux_sends_are_independent() {
        let mut config = default_config("0000000000000001");
        config.solo_pairs[2] = true;
        config.muted_pairs[2] = true;
        config.input_sends[4] = -12000;

        assert!(effective_routes(&config).iter().all(|bus| !bus[2]));
        assert_eq!(config.input_sends[4], -12000);
        assert_eq!(aux_parameters(&config).analog_gains[4], -12000);
        assert_eq!(aux_parameters(&config).analog_gains[0], i16::MIN);
        assert_eq!(aux_parameters(&config).adat_gains[0], i16::MIN);
    }

    #[test]
    fn stream_balance_attenuates_the_opposite_side() {
        assert_eq!(stream_stereo_gains(0, 0), [0, 0]);
        assert_eq!(stream_stereo_gains(0, i16::MAX), [i16::MIN, 0]);
        assert_eq!(stream_stereo_gains(0, i16::MIN), [0, i16::MIN]);
    }

    #[test]
    fn physical_pan_and_stereo_balance_follow_ui_direction() {
        assert_eq!(hardware_pan(raw_pan(-1.0).unwrap()), i16::MAX);
        assert_eq!(hardware_pan(raw_pan(1.0).unwrap()), i16::MIN);
        assert_eq!(hardware_pan(0), 0);

        let mut config = default_config("0000000000000001");
        for pair in [0, 4, 8] {
            let start = pair * 2;
            apply_stereo_pan(&mut config, pair, 0);
            assert_eq!(&config.input_pans[start..start + 2], &[0x7ffe, i16::MIN]);
            apply_stereo_pan(&mut config, pair, i16::MIN);
            assert_eq!(&config.input_pans[start..start + 2], &[0x7ffe, i16::MAX]);
            apply_stereo_pan(&mut config, pair, i16::MAX);
            assert_eq!(&config.input_pans[start..start + 2], &[i16::MIN, i16::MIN]);
            apply_stereo_pan(&mut config, pair, -16384);
            assert_eq!(&config.input_pans[start..start + 2], &[0x7ffe, -1]);
            apply_stereo_pan(&mut config, pair, 16384);
            assert_eq!(&config.input_pans[start..start + 2], &[-2, i16::MIN]);
        }
    }
}