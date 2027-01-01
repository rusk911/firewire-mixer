use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

use firewire_fireface_protocols::{
    former::{
        ff400::Ff400Protocol, ff800::Ff800Protocol, FormerMixerState, FormerOutputVolumeState,
        RmeFormerMixerSpecification, RmeFormerOutputSpecification,
    },
    latter::{
        ff802::Ff802Protocol, ucx::FfUcxProtocol, FfLatterMixerState, FfLatterOutputState,
        RmeFfLatterMixerSpecification, RmeFfLatterOutputSpecification,
        RmeFfPartiallyCommandableParamsOperation, RmeFfWhollyCommandableParamsOperation,
    },
    RmeFfPartiallyUpdatableParamsOperation, RmeFfWhollyUpdatableParamsOperation,
};
use hinawa::{prelude::{FwNodeExt, FwNodeExtManual}, FwNode, FwReq};
use serde::{Deserialize, Serialize};

use super::{Model, TIMEOUT_MS};
use crate::families::dice_eap::mixer::{config_directory, MixerState};
use crate::transport::{dice::DiceTransport, discovery};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedMixer {
    model: String,
    guid: String,
    pub gains: Vec<Vec<Option<f32>>>,
    pub mixer: MixerState,
}

impl SavedMixer {
    fn validate(&self, model: Model, guid: &str) -> Result<(), String> {
        let ports = model.ports();
        if self.model != model.name() || self.guid != guid
            || self.gains.len() != ports.destinations.len()
            || self.gains.iter().any(|row| row.len() != ports.sources.len()
                || row.iter().flatten().any(|db| !db.is_finite() || !(-60.0..=6.0).contains(db)))
            || self.mixer.buses.len() != ports.destinations.len()
        {
            return Err("Saved Fireface mixer has invalid identity, dimensions, or gains".to_owned());
        }
        for (index, bus) in self.mixer.buses.iter().enumerate() {
            if bus.channels.len() != ports.sources.len()
                || bus.stereo && (index + 1 >= self.mixer.buses.len()
                    || index > 0 && self.mixer.buses[index - 1].stereo)
                || bus.master_db.is_some_and(|db| !db.is_finite() || !(-60.0..=6.0).contains(&db))
            {
                return Err("Saved Fireface mixer has invalid buses".to_owned());
            }
            for (col, channel) in bus.channels.iter().enumerate() {
                if !channel.pan.is_finite() || !(-1.0..=1.0).contains(&channel.pan)
                    || channel.fader_db.is_some_and(|db| !db.is_finite() || !(-60.0..=6.0).contains(&db))
                    || !channel.compensation_db.is_finite()
                    || channel.matrix_overrides.iter().flatten().any(|db| !db.is_finite())
                    || channel.label_color.as_deref().is_some_and(|c| !crate::label_colors::is_valid_label_color(c))
                    || channel.stereo && (col + 1 >= bus.channels.len()
                        || col > 0 && bus.channels[col - 1].stereo)
                {
                    return Err("Saved Fireface mixer has invalid channels".to_owned());
                }
            }
        }
        Ok(())
    }
}

fn snapshot_path(guid: &str) -> Result<std::path::PathBuf, String> {
    if guid.len() != 16 || !guid.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid Fireface GUID".to_owned());
    }
    Ok(config_directory()?.join(format!("fireface-{guid}.json")))
}

fn load(model: Model, guid: &str) -> Result<Option<SavedMixer>, String> {
    let path = snapshot_path(guid)?;
    let data = match fs::read(&path) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(format!("Could not read {}: {error}", path.display())),
    };
    let saved: SavedMixer = serde_json::from_slice(&data)
        .map_err(|error| format!("Invalid Fireface configuration {}: {error}", path.display()))?;
    saved.validate(model, guid)?;
    Ok(Some(saved))
}

fn save(saved: &SavedMixer) -> Result<(), String> {
    let path = snapshot_path(&saved.guid)?;
    let dir = config_directory()?;
    fs::create_dir_all(&dir).map_err(|error| format!("Could not create configuration directory: {error}"))?;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_nanos();
    let temp = dir.join(format!(".fireface-{}-{nonce}.tmp", std::process::id()));
    let data = serde_json::to_vec(saved).map_err(|error| format!("Could not serialize Fireface mixer: {error}"))?;
    let result = (|| {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
        file.write_all(&data)?;
        file.sync_all()?;
        fs::rename(&temp, &path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|error| format!("Could not save {}: {error}", path.display()))
}

enum Request {
    Read(mpsc::SyncSender<Result<Option<SavedMixer>, String>>),
    Write(u64, SavedMixer, mpsc::SyncSender<Result<(), String>>),
    Clock(String, mpsc::SyncSender<Result<(), String>>),
    Shutdown,
}

struct Entry {
    guid: String,
    sender: Sender<Request>,
    cancelled: Arc<AtomicBool>,
    worker: JoinHandle<()>,
    closed: bool,
}

#[derive(Default)]
pub struct Sessions(Mutex<HashMap<String, Entry>>);

impl Sessions {
    fn sender(&self, node: &str, guid: &str, create: bool) -> Result<Sender<Request>, String> {
        let mut sessions = self.0.lock().map_err(|_| "Fireface session lock poisoned".to_owned())?;
        if let Some(entry) = sessions.get(node) {
            if entry.guid == guid && !entry.closed && !entry.cancelled.load(Ordering::Acquire) {
                return Ok(entry.sender.clone());
            }
        }
        if !create {
            return Err("Fireface session is closed; reopen the device".to_owned());
        }
        if let Some(entry) = sessions.remove(node) {
            if !entry.closed {
                entry.cancelled.store(true, Ordering::Release);
            }
            let _ = entry.sender.send(Request::Shutdown);
            entry.worker.join().map_err(|_| "Previous Fireface session worker panicked".to_owned())?;
        }
        let device = discovery::inspect_device_path(node)?;
        if device.guid.as_deref() != Some(guid) || device.protocol.as_deref() != Some("Fireface") {
            return Err("Fireface device changed or is no longer available".to_owned());
        }
        let model = device.vendor_id.zip(device.model_id).and_then(|(v, m)| Model::from_ids(v, m))
            .ok_or_else(|| "Unsupported Fireface model".to_owned())?;
        let entry = start(node.to_owned(), guid.to_owned(), model)?;
        let sender = entry.sender.clone();
        sessions.insert(node.to_owned(), entry);
        Ok(sender)
    }

    pub fn read(&self, node: &str, guid: &str) -> Result<Option<SavedMixer>, String> {
        let sender = self.sender(node, guid, true)?;
        let (reply, result) = mpsc::sync_channel(1);
        sender.send(Request::Read(reply)).map_err(|_| "Fireface session stopped".to_owned())?;
        result.recv().map_err(|_| "Fireface session stopped".to_owned())?
    }

    pub fn write(&self, node: &str, guid: &str, revision: u64, gains: Vec<Vec<Option<f32>>>, mixer: MixerState) -> Result<(), String> {
        let sender = self.sender(node, guid, false)?;
        let device = discovery::inspect_device_path(node)?;
        if device.guid.as_deref() != Some(guid) {
            return Err("Fireface device changed".to_owned());
        }
        let model = device.vendor_id.zip(device.model_id).and_then(|(v, m)| Model::from_ids(v, m))
            .ok_or_else(|| "Unsupported Fireface model".to_owned())?;
        let saved = SavedMixer { model: model.name().to_owned(), guid: guid.to_owned(), gains, mixer };
        saved.validate(model, guid)?;
        let (reply, result) = mpsc::sync_channel(1);
        sender.send(Request::Write(revision, saved, reply)).map_err(|_| "Fireface session stopped; close and reopen the device".to_owned())?;
        result.recv().map_err(|_| "Fireface session stopped; close and reopen the device".to_owned())?
    }

    pub fn forget(&self, node: &str) {
        if let Ok(mut sessions) = self.0.lock() {
            if let Some(entry) = sessions.get_mut(node) {
                entry.closed = true;
                entry.cancelled.store(true, Ordering::Release);
                let _ = entry.sender.send(Request::Shutdown);
            }
        }
    }

    pub fn close(&self, node: &str) {
        if let Ok(mut sessions) = self.0.lock() {
            if let Some(entry) = sessions.get_mut(node) {
                entry.closed = true;
                let _ = entry.sender.send(Request::Shutdown);
            }
        }
    }

    pub fn set_clock(&self, node: &str, guid: &str, source: String) -> Result<(), String> {
        let sender = self.sender(node, guid, false)?;
        let (reply, result) = mpsc::sync_channel(1);
        sender.send(Request::Clock(source, reply)).map_err(|_| "Fireface session stopped".to_owned())?;
        result.recv().map_err(|_| "Fireface session stopped".to_owned())?
    }
}

fn start(node_path: String, guid: String, model: Model) -> Result<Entry, String> {
    let (sender, requests) = mpsc::channel();
    let (ready, initialized) = mpsc::sync_channel(1);
    let cancelled = Arc::new(AtomicBool::new(false));
    let worker_cancelled = cancelled.clone();
    let worker_guid = guid.clone();
    let worker = thread::Builder::new().name("firemix-fireface".to_owned()).spawn(move || {
        let mut session = match Session::open(&node_path, &worker_guid, model) {
            Ok(session) => { let _ = ready.send(Ok(())); session }
            Err(error) => { let _ = ready.send(Err(error)); return; }
        };
        let mut deferred = None;
        loop {
            let request = match deferred.take().or_else(|| requests.recv().ok()) {
                Some(request) => request,
                None => break,
            };
            if worker_cancelled.load(Ordering::Acquire) { break; }
            match request {
                Request::Read(reply) => { let _ = reply.send(Ok(session.saved.clone())); }
                Request::Write(mut revision, mut saved, reply) => {
                    let mut replies = vec![reply];
                    while let Ok(next) = requests.try_recv() {
                        match next {
                            Request::Write(next_revision, next_saved, next_reply) => {
                                if next_revision > revision {
                                    revision = next_revision;
                                    saved = next_saved;
                                }
                                replies.push(next_reply);
                            }
                            other => { deferred = Some(other); break; }
                        }
                    }
                    let result = if revision <= session.revision {
                        Ok(())
                    } else {
                        session.write(saved).map(|()| { session.revision = revision; })
                    };
                    let failed = result.is_err();
                    for reply in replies { let _ = reply.send(result.clone()); }
                    if failed { break; }
                }
                Request::Clock(source, reply) => {
                    let result = session.set_clock(&node_path, &source);
                    let _ = reply.send(result);
                }
                Request::Shutdown => break,
            }
        }
    }).map_err(|error| format!("Could not start Fireface session: {error}"))?;
    initialized.recv().map_err(|_| "Fireface initialization worker stopped".to_owned())??;
    Ok(Entry { guid, sender, cancelled, worker, closed: false })
}

enum Hardware {
    Former(FormerMixerState),
    Latter(FfLatterMixerState),
}

struct Session {
    model: Model,
    transport: DiceTransport,
    generation: u32,
    hardware: Hardware,
    saved: Option<SavedMixer>,
    revision: u64,
}

impl Session {
    fn open(node: &str, guid: &str, model: Model) -> Result<Self, String> {
        let saved = load(model, guid)?;
        let transport = DiceTransport::open(node)?;
        let rom = transport.node().config_rom()
            .map_err(|error| format!("Could not verify Fireface identity: {error}"))?;
        if discovery::parse_guid(rom).as_deref() != Some(guid) {
            return Err("The FireWire device changed during mixer initialization".to_owned());
        }
        let generation = transport.node().generation();
        let mut req = transport.request().clone();
        let mut fw_node = transport.node().clone();
        let hardware = match model {
            Model::Ff400 => initialize_former::<Ff400Protocol>(&mut req, &mut fw_node)?,
            Model::Ff800 => initialize_former::<Ff800Protocol>(&mut req, &mut fw_node)?,
            Model::Ucx => initialize_latter::<FfUcxProtocol>(&mut req, &mut fw_node)?,
            Model::Ff802 => initialize_latter::<Ff802Protocol>(&mut req, &mut fw_node)?,
        };
        if transport.node().generation() != generation {
            return Err("FireWire bus reset during mixer initialization; hardware state is unknown".to_owned());
        }
        let mut session = Self { model, transport, generation, hardware, saved: None, revision: 0 };
        if let Some(saved) = saved {
            session.write_hardware(&saved.gains)?;
            session.saved = Some(saved);
        }
        Ok(session)
    }

    fn write_hardware(&mut self, gains: &[Vec<Option<f32>>]) -> Result<(), String> {
        if self.transport.node().generation() != self.generation {
            return Err("FireWire bus reset; mixer hardware state is unknown".to_owned());
        }
        let mut req = self.transport.request().clone();
        let mut node = self.transport.node().clone();
        let result = match (&mut self.hardware, self.model) {
            (Hardware::Former(current), Model::Ff400) => write_former::<Ff400Protocol>(&mut req, &mut node, current, gains),
            (Hardware::Former(current), Model::Ff800) => write_former::<Ff800Protocol>(&mut req, &mut node, current, gains),
            (Hardware::Latter(current), Model::Ucx) => write_latter::<FfUcxProtocol>(&mut req, &mut node, current, gains),
            (Hardware::Latter(current), Model::Ff802) => write_latter::<Ff802Protocol>(&mut req, &mut node, current, gains),
            _ => Err("Invalid Fireface protocol state".to_owned()),
        };
        result.map_err(|error| format!("{error}; hardware state may be partially updated"))?;
        if self.transport.node().generation() != self.generation {
            return Err("FireWire bus reset during mixer update; hardware state is unknown".to_owned());
        }
        Ok(())
    }

    fn write(&mut self, saved: SavedMixer) -> Result<(), String> {
        self.write_hardware(&saved.gains)?;
        save(&saved).map_err(|error| format!("{error}; hardware changes were applied but not saved"))?;
        self.saved = Some(saved);
        Ok(())
    }

    fn set_clock(&mut self, node_path: &str, source: &str) -> Result<(), String> {
        if self.transport.node().generation() != self.generation {
            return Err("FireWire bus reset; close and reopen the device".to_owned());
        }
        let mut req = self.transport.request().clone();
        let mut node = self.transport.node().clone();
        super::clock::set_source(self.model, &mut req, &mut node, node_path, source)?;
        if self.transport.node().generation() != self.generation {
            return Err("FireWire bus reset during clock change; device state is unknown".to_owned());
        }
        Ok(())
    }
}

fn initialize_former<T>(req: &mut FwReq, node: &mut FwNode) -> Result<Hardware, String>
where
    T: RmeFormerMixerSpecification + RmeFormerOutputSpecification
        + RmeFfWhollyUpdatableParamsOperation<FormerMixerState>
        + RmeFfWhollyUpdatableParamsOperation<FormerOutputVolumeState>,
{
    let mixer = T::create_mixer_state();
    T::update_wholly(req, node, &mixer, TIMEOUT_MS)
        .map_err(|error| format!("Could not silence Fireface mixer: {error}; hardware state may be partially updated"))?;
    let mut output = T::create_output_volume_state();
    output.0.fill(T::VOL_ZERO);
    T::update_wholly(req, node, &output, TIMEOUT_MS)
        .map_err(|error| format!("Could not initialize Fireface outputs: {error}; hardware state may be partially updated"))?;
    Ok(Hardware::Former(mixer))
}

fn initialize_latter<T>(req: &mut FwReq, node: &mut FwNode) -> Result<Hardware, String>
where
    T: RmeFfLatterMixerSpecification + RmeFfLatterOutputSpecification
        + RmeFfWhollyCommandableParamsOperation<FfLatterMixerState>
        + RmeFfPartiallyCommandableParamsOperation<FfLatterOutputState>,
{
    let mixer = T::create_mixer_parameters();
    T::command_wholly(req, node, &mixer, TIMEOUT_MS)
        .map_err(|error| format!("Could not silence Fireface mixer: {error}; hardware state may be partially updated"))?;
    let mut previous = T::create_output_parameters();
    previous.vols.fill(T::PHYS_OUTPUT_VOL_MIN as i16);
    let output = T::create_output_parameters();
    T::command_partially(req, node, &mut previous, output, TIMEOUT_MS)
        .map_err(|error| format!("Could not initialize Fireface outputs: {error}; hardware state may be partially updated"))?;
    Ok(Hardware::Latter(mixer))
}

fn former_gain(db: Option<f32>) -> i32 {
    db.map_or(0, |db| (32768.0 * 10_f32.powf(db / 20.0)).round().clamp(0.0, 65536.0) as i32)
}

fn latter_gain(db: Option<f32>) -> u16 {
    db.map_or(0, |db| {
        let min = 10_f32.powf(-65.0 / 20.0);
        let max = 10_f32.powf(6.0 / 20.0);
        let amplitude = 10_f32.powf(db / 20.0);
        (32768.0 + 8192.0 * (amplitude - min) / (max - min)).round().clamp(32768.0, 40960.0) as u16
    })
}

fn write_former<T>(req: &mut FwReq, node: &mut FwNode, current: &mut FormerMixerState, gains: &[Vec<Option<f32>>]) -> Result<(), String>
where T: RmeFfPartiallyUpdatableParamsOperation<FormerMixerState> {
    let mut next = current.clone();
    map_former(&mut next, gains);
    T::update_partially(req, node, current, next, TIMEOUT_MS)
        .map_err(|error| format!("Fireface mixer write failed: {error}"))
}

fn map_former(next: &mut FormerMixerState, gains: &[Vec<Option<f32>>]) {
    for (row, values) in next.0.iter_mut().zip(gains) {
        for (slot, &db) in row.analog_gains.iter_mut().chain(&mut row.spdif_gains)
            .chain(&mut row.adat_gains).chain(&mut row.stream_gains).zip(values) {
            *slot = former_gain(db);
        }
    }
}

fn write_latter<T>(req: &mut FwReq, node: &mut FwNode, current: &mut FfLatterMixerState, gains: &[Vec<Option<f32>>]) -> Result<(), String>
where T: RmeFfPartiallyCommandableParamsOperation<FfLatterMixerState> {
    let mut next = current.clone();
    map_latter(&mut next, gains);
    T::command_partially(req, node, current, next, TIMEOUT_MS)
        .map_err(|error| format!("Fireface mixer write failed: {error}"))
}

fn map_latter(next: &mut FfLatterMixerState, gains: &[Vec<Option<f32>>]) {
    for (row, values) in next.0.iter_mut().zip(gains) {
        for (slot, &db) in row.line_gains.iter_mut().chain(&mut row.mic_gains)
            .chain(&mut row.spdif_gains).chain(&mut row.adat_gains).chain(&mut row.fx_return_gains)
            .chain(&mut row.stream_gains).zip(values) {
            *slot = latter_gain(db);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::families::dice_eap::mixer::{MixerBus, MixerChannel};

    fn snapshot() -> SavedMixer {
        let channel = MixerChannel {
            label: None, label_color: None, stereo: false, fader_db: None,
            pan: 0.0, muted: false, solo: false, pfm: false,
            compensation_db: 0.0, matrix_overrides: [None, None],
        };
        let bus = MixerBus { label: None, stereo: false, master_db: Some(0.0), channels: vec![channel; 36] };
        SavedMixer {
            model: Model::Ff400.name().to_owned(), guid: "0123456789abcdef".to_owned(),
            gains: vec![vec![None; 36]; 18], mixer: MixerState { buses: vec![bus; 18] },
        }
    }

    #[test]
    fn rejects_invalid_saved_mixer_before_any_hardware_write() {
        let mut saved = snapshot();
        assert!(saved.validate(Model::Ff400, "0123456789abcdef").is_ok());
        assert!(saved.validate(Model::Ff800, "0123456789abcdef").is_err());
        saved.gains[0][0] = Some(6.1);
        assert!(saved.validate(Model::Ff400, "0123456789abcdef").is_err());
        saved.gains[0][0] = None;
        saved.mixer.buses[17].stereo = true;
        assert!(saved.validate(Model::Ff400, "0123456789abcdef").is_err());
        saved.mixer.buses[17].stereo = false;
        saved.mixer.buses[0].channels.pop();
        assert!(saved.validate(Model::Ff400, "0123456789abcdef").is_err());
    }

    #[test]
    fn gains_respect_protocol_ranges() {
        assert_eq!(former_gain(None), 0);
        assert_eq!(former_gain(Some(0.0)), 0x8000);
        assert!((former_gain(Some(6.0)) - 0x10000).abs() < 200);
        assert_eq!(latter_gain(None), 0);
        assert!((i32::from(latter_gain(Some(0.0))) - 0x9000).abs() < 16);
        assert_eq!(latter_gain(Some(6.0)), 0xa000);
    }

    #[test]
    fn maps_former_sources_and_outputs_in_protocol_order() {
        let mut state = Ff400Protocol::create_mixer_state();
        let mut gains = vec![vec![None; 36]; 18];
        for col in [0, 8, 10, 18] { gains[3][col] = Some(0.0); }
        map_former(&mut state, &gains);
        assert_eq!(state.0[3].analog_gains[0], 0x8000);
        assert_eq!(state.0[3].spdif_gains[0], 0x8000);
        assert_eq!(state.0[3].adat_gains[0], 0x8000);
        assert_eq!(state.0[3].stream_gains[0], 0x8000);
        assert_eq!(state.0[2].stream_gains[0], 0);
    }

    #[test]
    fn maps_latter_fx_and_playback_without_shifting_groups() {
        let mut state = FfUcxProtocol::create_mixer_parameters();
        let mut gains = vec![vec![None; 38]; 18];
        for col in [0, 6, 8, 10, 18, 20] { gains[4][col] = Some(0.0); }
        map_latter(&mut state, &gains);
        let row = &state.0[4];
        let unity = latter_gain(Some(0.0));
        assert_eq!(row.line_gains[0], unity);
        assert_eq!(row.mic_gains[0], unity);
        assert_eq!(row.spdif_gains[0], unity);
        assert_eq!(row.adat_gains[0], unity);
        assert_eq!(row.fx_return_gains[0], unity);
        assert_eq!(row.stream_gains[0], unity);
        assert_eq!(state.0[3].stream_gains[0], 0);
    }

    #[test]
    fn transaction_error_is_propagated_without_advancing_cache() {
        struct FailingProtocol;
        impl RmeFfPartiallyUpdatableParamsOperation<FormerMixerState> for FailingProtocol {
            fn update_partially(
                _req: &mut FwReq, _node: &mut FwNode, _current: &mut FormerMixerState,
                _update: FormerMixerState, _timeout_ms: u32,
            ) -> Result<(), glib::Error> {
                Err(glib::Error::new(glib::FileError::Failed, "simulated bus reset"))
            }
        }
        let mut current = Ff400Protocol::create_mixer_state();
        let original = current.clone();
        let mut gains = vec![vec![None; 36]; 18];
        gains[0][0] = Some(0.0);
        let error = write_former::<FailingProtocol>(&mut FwReq::new(), &mut FwNode::new(), &mut current, &gains)
            .expect_err("transaction failure must reach the caller");
        assert!(error.contains("simulated bus reset"));
        assert_eq!(current, original);
    }
}
