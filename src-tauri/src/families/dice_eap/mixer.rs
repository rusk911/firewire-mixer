use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::{matrix::{MatrixCellUpdate, MatrixStore}, monitor::{MonitorSessions, SavedMonitor}, router, DiceGlobalState};
use crate::families::DeviceFamily;
use crate::transport::discovery::{self, DeviceInfo};

const SNAPSHOT_VERSION: u32 = 1;

#[derive(Default)]
pub struct RestoreStatus {
	errors: Mutex<HashMap<String, String>>,
}

impl RestoreStatus {
	pub fn set(&self, node: &str, error: Option<String>) {
		let mut errors = self.errors.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
		if let Some(error) = error {
			errors.insert(node.to_owned(), error);
		} else {
			errors.remove(node);
		}
	}

	pub fn check(&self, node: &str) -> Result<(), String> {
		let errors = self.errors.lock().map_err(|_| "Restore status lock poisoned".to_owned())?;
		match errors.get(node) {
			Some(error) => Err(format!("Device configuration was not restored: {error}")),
			None => Ok(()),
		}
	}
}

#[derive(Clone)]
struct PendingMixer {
	revision: u64,
	mixer: MixerState,
	updates: Vec<MatrixCellUpdate>,
	dirty: bool,
	valid: bool,
}

#[derive(Default)]
pub struct MixerSessions {
	entries: Mutex<HashMap<String, PendingMixer>>,
	save_lock: Mutex<()>,
}

impl MixerSessions {
	fn replace_state(&self, node: &str, mixer: MixerState) -> Result<u64, String> {
		let mut entries = self.entries.lock().map_err(|_| "Mixer session lock poisoned".to_owned())?;
		let revision = entries.get(node).map_or(1, |entry| entry.revision.saturating_add(1));
		entries.insert(node.to_owned(), PendingMixer {
			revision,
			mixer,
			updates: Vec::new(),
			dirty: false,
			valid: true,
		});
		Ok(revision)
	}

	pub fn replace(&self, node: &str, mixer: MixerState) -> Result<u64, String> {
		let _guard = self.save_lock.lock().map_err(|_| "Mixer save lock poisoned".to_owned())?;
		self.replace_state(node, mixer)
	}

	pub fn load_user_preset(
		&self,
		node: &str,
		store: &MatrixStore,
		name: &str,
	) -> Result<(DeviceSnapshot, u64), String> {
		let _guard = self.save_lock.lock().map_err(|_| "Mixer save lock poisoned".to_owned())?;
		let snapshot = load_user_preset(node, store, name)?;
		let revision = self.replace_state(node, snapshot.mixer.clone())?;
		Ok((snapshot, revision))
	}

	pub fn load_builtin_preset(
		&self,
		node: &str,
		store: &MatrixStore,
		mixer: MixerState,
		name: &str,
	) -> Result<(DeviceSnapshot, u64), String> {
		let _guard = self.save_lock.lock().map_err(|_| "Mixer save lock poisoned".to_owned())?;
		let snapshot = load_builtin_preset(node, store, mixer, name)?;
		let revision = self.replace_state(node, snapshot.mixer.clone())?;
		Ok((snapshot, revision))
	}

	pub fn save_preset(
		&self,
		node: &str,
		store: &MatrixStore,
		mixer: MixerState,
		name: &str,
		overwrite: bool,
	) -> Result<String, String> {
		let _guard = self.save_lock.lock().map_err(|_| "Mixer save lock poisoned".to_owned())?;
		save_user_preset(node, store, mixer, name, overwrite)
	}

	pub fn set_hide_unused(
		&self,
		node: &str,
		store: &MatrixStore,
		status: &RestoreStatus,
		mixer: MixerState,
		hide_unused: bool,
	) -> Result<(), String> {
		status.check(node)?;
		let _guard = self.save_lock.lock().map_err(|_| "Mixer save lock poisoned".to_owned())?;
		let mut snapshot = match read_configuration(node)? {
			Some(snapshot) => snapshot,
			None => capture_configuration(node, store, mixer)?,
		};
		snapshot.hide_unused = hide_unused;
		save_snapshot(&config_directory()?, &snapshot)
	}

	pub fn save_monitor(&self, node: &str, store: &MatrixStore, status: &RestoreStatus, monitor: &MonitorSessions) -> Result<(), String> {
		status.check(node)?;
		let _guard = self.save_lock.lock().map_err(|_| "Mixer save lock poisoned".to_owned())?;
		let saved_monitor = monitor.saved(node)?;
		let mut snapshot = match read_configuration(node)? {
			Some(snapshot) => snapshot,
			None => {
				let mixer = self.current(node).and_then(|(_, mixer)| mixer)
					.ok_or_else(|| "Mixer configuration is not ready; cannot save Monitor".to_owned())?;
				capture_configuration(node, store, mixer)?
			}
		};
		snapshot.monitor = Some(saved_monitor);
		save_snapshot(&config_directory()?, &snapshot)
	}

	pub fn stage(&self, node: &str, revision: u64, mixer: MixerState, updates: Vec<MatrixCellUpdate>) -> Result<(), String> {
		let mut entries = self.entries.lock().map_err(|_| "Mixer session lock poisoned".to_owned())?;
		if entries.get(node).is_some_and(|entry| entry.revision > revision) {
			return Ok(());
		}
		entries.insert(node.to_owned(), PendingMixer { revision, mixer, updates, dirty: true, valid: true });
		Ok(())
	}

	pub fn current(&self, node: &str) -> Option<(u64, Option<MixerState>)> {
		self.entries.lock().ok()?.get(node).map(|entry| (entry.revision, entry.valid.then(|| entry.mixer.clone())))
	}

	pub fn discard(&self, node: &str, revision: u64) -> Result<(), String> {
		let mut entries = self.entries.lock().map_err(|_| "Mixer session lock poisoned".to_owned())?;
		if entries.get(node).is_some_and(|entry| entry.revision > revision) {
			return Ok(());
		}
		entries.insert(node.to_owned(), PendingMixer {
			revision, mixer: MixerState { buses: Vec::new() }, updates: Vec::new(), dirty: false, valid: false,
		});
		Ok(())
	}

	pub fn forget(&self, node: &str) {
		if let Ok(mut entries) = self.entries.lock() {
			entries.remove(node);
		}
	}

	pub fn save(&self, node: &str, store: &MatrixStore, status: &RestoreStatus, revision: u64, mixer: MixerState) -> Result<(), String> {
		status.check(node)?;
		let _guard = self.save_lock.lock().map_err(|_| "Mixer save lock poisoned".to_owned())?;
		if self.entries.lock().map_err(|_| "Mixer session lock poisoned".to_owned())?
			.get(node).is_some_and(|entry| entry.revision > revision) {
			return Ok(());
		}
		save_configuration(node, store, mixer)?;
		let mut entries = self.entries.lock().map_err(|_| "Mixer session lock poisoned".to_owned())?;
		if let Some(entry) = entries.get_mut(node)
			&& entry.revision <= revision {
				entry.dirty = false;
				entry.updates.clear();
			}
		Ok(())
	}

	pub fn flush(&self, node: &str, store: &MatrixStore, status: &RestoreStatus) -> Result<(), String> {
		status.check(node)?;
		let _guard = self.save_lock.lock().map_err(|_| "Mixer save lock poisoned".to_owned())?;
		loop {
			let pending = self.entries.lock().map_err(|_| "Mixer session lock poisoned".to_owned())?.get(node).cloned();
			let Some(pending) = pending.filter(|entry| entry.dirty) else { return Ok(()) };
			if !pending.updates.is_empty() {
				store.get_state(node)?;
				store.set_cells(node, &pending.updates)?;
			}
			save_configuration(node, store, pending.mixer)?;
			let mut entries = self.entries.lock().map_err(|_| "Mixer session lock poisoned".to_owned())?;
			if let Some(entry) = entries.get_mut(node)
				&& entry.revision == pending.revision {
					entry.dirty = false;
					entry.updates.clear();
					return Ok(());
				}
		}
	}

	pub fn flush_all(&self, store: &MatrixStore, status: &RestoreStatus) {
		let nodes: Vec<_> = self.entries.lock().unwrap_or_else(std::sync::PoisonError::into_inner).keys().cloned().collect();
		for node in nodes {
			if let Err(error) = self.flush(&node, store, status) {
				eprintln!("Could not save mixer for {node} on exit: {error}");
			}
		}
	}
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MixerChannel {
	pub label: Option<String>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub label_color: Option<String>,
	pub stereo: bool,
	pub fader_db: Option<f32>,
	pub pan: f32,
	pub muted: bool,
	pub solo: bool,
	pub pfm: bool,
	pub compensation_db: f32,
	#[serde(default)]
	pub matrix_overrides: [Option<f32>; 2],
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MixerBus {
	pub label: Option<String>,
	pub stereo: bool,
	pub master_db: Option<f32>,
	pub channels: Vec<MixerChannel>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct MixerState {
	pub buses: Vec<MixerBus>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum SavedSourceBlock {
	Aes, Adat, Mixer, Ins0, Ins1, ArmAprAudio, Avs0, Avs1, Mute, Reserved(u8),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum SavedDestinationBlock {
	Aes, Adat, MixerTx0, MixerTx1, Ins0, Ins1, ArmApbAudio, Avs0, Avs1, Reserved(u8),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedSource {
	pub block: SavedSourceBlock,
	pub channel: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedDestination {
	pub block: SavedDestinationBlock,
	pub channel: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedRoute {
	pub source: SavedSource,
	pub destination: SavedDestination,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct DeviceSnapshot {
	pub version: u32,
	pub guid: String,
	pub vendor_id: u32,
	pub model_id: u32,
	pub nickname: String,
	pub clock_source: String,
	pub sample_rate: Option<u32>,
	pub matrix: Vec<Vec<u16>>,
	pub routes: Vec<SavedRoute>,
	pub mixer: MixerState,
	#[serde(default)]
	pub hide_unused: bool,
	#[serde(default)]
	pub loaded_preset: Option<String>,
	#[serde(default, skip_serializing_if = "Option::is_none")]
	pub monitor: Option<SavedMonitor>,
}

impl DeviceSnapshot {
	pub fn validate(&self, guid: &str, vendor_id: u32, model_id: u32) -> Result<(), String> {
		validate_guid(guid)?;
		if self.version != SNAPSHOT_VERSION || self.guid != guid
			|| self.vendor_id != vendor_id || self.model_id != model_id {
			return Err("Configuration does not match the connected device or supported version".to_owned());
		}
		if let Some(monitor) = &self.monitor {
			monitor.validate(vendor_id, model_id)?;
		}
		if self.matrix.is_empty() || self.matrix[0].is_empty()
			|| self.matrix.iter().any(|row| row.len() != self.matrix[0].len())
			|| self.mixer.buses.is_empty() || self.mixer.buses.len() > self.matrix.len()
			|| self.mixer.buses.iter().any(|bus| bus.channels.is_empty()
				|| bus.channels.len() != self.mixer.buses[0].channels.len()
				|| bus.channels.len() > self.matrix[0].len()) {
			return Err("Configuration has inconsistent mixer dimensions".to_owned());
		}
		if self.routes.iter().any(|route| {
			route.source.channel > 15 || route.destination.channel > 15
				|| matches!(route.source.block, SavedSourceBlock::Reserved(value) if value > 15)
				|| matches!(route.destination.block, SavedDestinationBlock::Reserved(value) if value > 15)
		}) {
			return Err("Configuration contains invalid router blocks or channels".to_owned());
		}
		for (index, bus) in self.mixer.buses.iter().enumerate() {
			if bus.stereo && (index + 1 >= self.mixer.buses.len() || (index > 0 && self.mixer.buses[index - 1].stereo)) {
				return Err("Configuration contains overlapping stereo buses".to_owned());
			}
			if bus.master_db.is_some_and(|db| !db.is_finite() || !(-60.0..=6.0).contains(&db))
				|| bus.channels.iter().enumerate().any(|(channel_index, channel)| {
					!(-1.0..=1.0).contains(&channel.pan)
						|| channel.fader_db.is_some_and(|db| !db.is_finite() || !(-60.0..=12.0).contains(&db))
						|| !channel.compensation_db.is_finite()
						|| channel.label_color.as_deref().is_some_and(|color| !crate::label_colors::is_valid_label_color(color))
						|| channel.matrix_overrides.iter().flatten().any(|db| !db.is_finite())
						|| (channel.stereo && (channel_index + 1 >= bus.channels.len()
							|| (channel_index > 0 && bus.channels[channel_index - 1].stereo)))
				}) {
				return Err("Configuration contains invalid mixer values".to_owned());
			}
		}
		Ok(())
	}
}

fn validate_guid(guid: &str) -> Result<(), String> {
	if guid.len() != 16 || !guid.bytes().all(|byte| byte.is_ascii_hexdigit()) {
		return Err("Invalid device GUID".to_owned());
	}
	Ok(())
}

fn snapshot_path(directory: &Path, guid: &str) -> Result<PathBuf, String> {
	validate_guid(guid)?;
	Ok(directory.join(format!("{guid}.json")))
}

pub fn config_directory() -> Result<PathBuf, String> {
	dirs::config_dir().map(|directory| directory.join("firemix"))
		.ok_or_else(|| "Could not determine the configuration directory".to_owned())
}

pub fn load_snapshot(directory: &Path, guid: &str) -> Result<Option<DeviceSnapshot>, String> {
	let path = snapshot_path(directory, guid)?;
	match fs::read(&path) {
		Ok(data) => serde_json::from_slice(&data).map(Some)
			.map_err(|error| format!("Invalid configuration {}: {error}", path.display())),
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
		Err(error) => Err(format!("Could not read configuration {}: {error}", path.display())),
	}
}

pub fn save_snapshot(directory: &Path, snapshot: &DeviceSnapshot) -> Result<(), String> {
	snapshot.validate(&snapshot.guid, snapshot.vendor_id, snapshot.model_id)?;
	let path = snapshot_path(directory, &snapshot.guid)?;
	save_snapshot_to_path(directory, &path, snapshot)
}

fn save_snapshot_to_path(directory: &Path, path: &Path, snapshot: &DeviceSnapshot) -> Result<(), String> {
	snapshot.validate(&snapshot.guid, snapshot.vendor_id, snapshot.model_id)?;
	let data = serde_json::to_vec_pretty(snapshot).map_err(|error| error.to_string())?;
	fs::create_dir_all(directory).map_err(|error| format!("Could not create configuration directory: {error}"))?;
	let nonce = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|error| error.to_string())?.as_nanos();
	let temporary = directory.join(format!(".{}.{}.tmp", std::process::id(), nonce));
	let result = (|| {
		let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
		file.write_all(&data)?;
		file.sync_all()?;
		fs::rename(&temporary, &path)
	})();
	if result.is_err() {
		let _ = fs::remove_file(&temporary);
	}
	result.map_err(|error| format!("Could not save configuration {}: {error}", path.display()))
}

fn validate_preset_name(name: &str) -> Result<&str, String> {
	let name = name.trim();
	if name.is_empty() || name.len() > 80 || name.chars().any(|character| character.is_control() || matches!(character, '/' | '\\')) {
		return Err("Preset name must be 1–80 characters and cannot contain path separators".to_owned());
	}
	Ok(name)
}

fn preset_path(directory: &Path, guid: &str, sample_rate: u32, name: &str) -> Result<PathBuf, String> {
	validate_guid(guid)?;
	let name = validate_preset_name(name)?;
	Ok(directory.join(format!("{guid}-{sample_rate}-{name}.json")))
}

pub const BUILTIN_PRESETS: [&str; 4] = ["Full reset", "AD/DA", "Monitoring", "Tracking"];

#[derive(Clone, Debug, Serialize)]
pub struct PresetCatalog {
	pub sample_rate: Option<u32>,
	pub loaded_preset: Option<String>,
	pub builtin_presets: Vec<String>,
	pub user_presets: Vec<String>,
}

pub fn preset_catalog(node: &str) -> Result<PresetCatalog, String> {
	let (_, guid, vendor_id, model_id) = dice_identity(node)?;
	let global = super::get_global_state(node)?;
	let snapshot = load_snapshot(&config_directory()?, &guid)?;
	if let Some(snapshot) = &snapshot {
		snapshot.validate(&guid, vendor_id, model_id)?;
	}
	let sample_rate = global.sample_rate;
	let mut user_presets = Vec::new();
	if let Some(rate) = sample_rate {
		let directory = config_directory()?;
		let prefix = format!("{guid}-{rate}-");
		match fs::read_dir(&directory) {
			Ok(entries) => {
				for entry in entries {
					let entry = entry.map_err(|error| format!("Could not list presets: {error}"))?;
					let file_name = entry.file_name();
					let Some(file_name) = file_name.to_str() else { continue };
					let Some(name) = file_name.strip_prefix(&prefix).and_then(|value| value.strip_suffix(".json")) else { continue };
					let name = validate_preset_name(name)?;
					let data = fs::read(entry.path()).map_err(|error| format!("Could not read preset {}: {error}", entry.path().display()))?;
					let preset: DeviceSnapshot = serde_json::from_slice(&data)
						.map_err(|error| format!("Invalid preset {}: {error}", entry.path().display()))?;
					preset.validate(&guid, vendor_id, model_id)?;
					if preset.sample_rate != Some(rate) {
						continue;
					}
					user_presets.push(name.to_owned());
				}
			}
			Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
			Err(error) => return Err(format!("Could not list device presets: {error}")),
		}
		user_presets.sort_unstable_by_key(|name| name.to_lowercase());
	}
	Ok(PresetCatalog {
		sample_rate,
		loaded_preset: snapshot.and_then(|snapshot| snapshot.loaded_preset),
		builtin_presets: if sample_rate.is_some() { BUILTIN_PRESETS.iter().map(|name| (*name).to_owned()).collect() } else { Vec::new() },
		user_presets,
	})
}

pub fn save_user_preset(
	node: &str,
	store: &MatrixStore,
	mixer: MixerState,
	name: &str,
	overwrite: bool,
) -> Result<String, String> {
	let name = validate_preset_name(name)?.to_owned();
	let mut snapshot = capture_configuration(node, store, mixer)?;
	let sample_rate = snapshot.sample_rate.ok_or_else(|| "The device sample rate is unavailable".to_owned())?;
	let directory = config_directory()?;
	let path = preset_path(&directory, &snapshot.guid, sample_rate, &name)?;
	if path.exists() && !overwrite {
		return Err(format!("A preset named '{name}' already exists for {sample_rate} Hz"));
	}
	if let Some(current) = load_snapshot(&directory, &snapshot.guid)? {
		current.validate(&snapshot.guid, snapshot.vendor_id, snapshot.model_id)?;
		snapshot.hide_unused = current.hide_unused;
		snapshot.monitor = current.monitor;
	}
	snapshot.loaded_preset = None;
	save_snapshot_to_path(&directory, &path, &snapshot)?;
	Ok(name)
}

pub fn load_user_preset(
	node: &str,
	store: &MatrixStore,
	name: &str,
) -> Result<DeviceSnapshot, String> {
	let (_, guid, vendor_id, model_id) = dice_identity(node)?;
	let global = super::get_global_state(node)?;
	let sample_rate = global.sample_rate.ok_or_else(|| "The device sample rate is unavailable".to_owned())?;
	let directory = config_directory()?;
	let path = preset_path(&directory, &guid, sample_rate, name)?;
	let data = fs::read(&path).map_err(|error| format!("Could not read preset {}: {error}", path.display()))?;
	let mut snapshot: DeviceSnapshot = serde_json::from_slice(&data)
		.map_err(|error| format!("Invalid preset {}: {error}", path.display()))?;
	snapshot.validate(&guid, vendor_id, model_id)?;
	if snapshot.sample_rate != Some(sample_rate) {
		return Err(format!("Preset '{name}' does not match the current sample rate"));
	}
	restore_snapshot(node, store, &snapshot)?;
	snapshot.loaded_preset = Some(validate_preset_name(name)?.to_owned());
	save_snapshot(&directory, &snapshot)?;
	Ok(snapshot)
}

pub fn load_builtin_preset(node: &str, store: &MatrixStore, mixer: MixerState, name: &str) -> Result<DeviceSnapshot, String> {
	if !BUILTIN_PRESETS.contains(&name) {
		return Err(format!("Unknown built-in preset '{name}'"));
	}
	let mut snapshot = capture_configuration(node, store, mixer)?;
	let directory = config_directory()?;
	if let Some(current) = load_snapshot(&directory, &snapshot.guid)? {
		current.validate(&snapshot.guid, snapshot.vendor_id, snapshot.model_id)?;
		snapshot.hide_unused = current.hide_unused;
		snapshot.monitor = current.monitor;
	}
	snapshot.routes = router::preset_routes(node, name)?;
	snapshot.matrix.iter_mut().for_each(|row| row.fill(0));
	snapshot.mixer = if name == "Monitoring" {
		monitoring_mixer(&snapshot.matrix)
	} else {
		disabled_mixer(&snapshot.matrix)
	};
	if name == "Monitoring" {
		for (row, cells) in snapshot.matrix.iter_mut().enumerate() {
			if let Some(cell) = cells.get_mut(row) {
				*cell = 16_384;
			}
		}
	}
	snapshot.loaded_preset = None;
	snapshot.validate(&snapshot.guid, snapshot.vendor_id, snapshot.model_id)?;
	restore_snapshot(node, store, &snapshot)?;
	save_snapshot(&directory, &snapshot)?;
	Ok(snapshot)
}

fn disabled_mixer(matrix: &[Vec<u16>]) -> MixerState {
	MixerState {
		buses: matrix.iter().map(|row| MixerBus {
			label: None,
			stereo: false,
			master_db: None,
			channels: row.iter().map(|_| MixerChannel {
				label: None,
				label_color: None,
				stereo: false,
				fader_db: None,
				pan: 0.0,
				muted: false,
				solo: false,
				pfm: false,
				compensation_db: 0.0,
				matrix_overrides: [None, None],
			}).collect(),
		}).collect(),
	}
}

fn monitoring_mixer(matrix: &[Vec<u16>]) -> MixerState {
	MixerState {
		buses: matrix.iter().enumerate().map(|(row_index, row)| MixerBus {
			label: None,
			stereo: false,
			master_db: Some(0.0),
			channels: row.iter().enumerate().map(|(channel_index, _)| MixerChannel {
				label: None,
				label_color: None,
				stereo: false,
				fader_db: (channel_index == row_index).then_some(0.0),
				pan: 0.0,
				muted: false,
				solo: false,
				pfm: false,
				compensation_db: 0.0,
				matrix_overrides: [None, None],
			}).collect(),
		}).collect(),
	}
}

fn dice_identity(node: &str) -> Result<(DeviceInfo, String, u32, u32), String> {
	let device = discovery::device_info_for_path(node)?;
	if device.family != Some(DeviceFamily::DiceEap) {
		return Err(format!("{node} is not a DICE EAP device"));
	}
	let guid = device.guid.clone().ok_or_else(|| format!("{node} has no valid hardware GUID"))?;
	let vendor = device.vendor_id.ok_or_else(|| "Device vendor ID is unavailable".to_owned())?;
	let model = device.model_id.ok_or_else(|| "Device model ID is unavailable".to_owned())?;
	Ok((device, guid, vendor, model))
}

pub fn capture_configuration(node: &str, store: &MatrixStore, mixer: MixerState) -> Result<DeviceSnapshot, String> {
	let (_, guid, vendor_id, model_id) = dice_identity(node)?;
	let global = super::get_global_state(node)?;
	let snapshot = DeviceSnapshot {
		version: SNAPSHOT_VERSION,
		guid,
		vendor_id,
		model_id,
		nickname: global.nickname,
		clock_source: global.clock_source,
		sample_rate: global.sample_rate,
		matrix: store.raw_coefficients(node)?,
		routes: router::raw_routes(node)?,
		mixer,
		hide_unused: false,
		loaded_preset: None,
		monitor: None,
	};
	snapshot.validate(&snapshot.guid, vendor_id, model_id)?;
	Ok(snapshot)
}

pub fn save_configuration(node: &str, store: &MatrixStore, mixer: MixerState) -> Result<(), String> {
	let mut snapshot = capture_configuration(node, store, mixer)?;
	let old = load_snapshot(&config_directory()?, &snapshot.guid)?;
	if let Some(old) = old {
		old.validate(&snapshot.guid, snapshot.vendor_id, snapshot.model_id)?;
		snapshot.monitor = old.monitor;
		snapshot.hide_unused = old.hide_unused;
		snapshot.loaded_preset = old.loaded_preset;
	}
	save_snapshot(&config_directory()?, &snapshot)
}

pub fn read_configuration(node: &str) -> Result<Option<DeviceSnapshot>, String> {
	let (_, guid, vendor, model) = dice_identity(node)?;
	let snapshot = load_snapshot(&config_directory()?, &guid)?;
	if let Some(snapshot) = &snapshot {
		snapshot.validate(&guid, vendor, model)?;
	}
	Ok(snapshot)
}

pub fn clear_loaded_preset(node: &str) -> Result<(), String> {
	let Some(mut snapshot) = read_configuration(node)? else { return Ok(()) };
	if snapshot.loaded_preset.take().is_some() {
		save_snapshot(&config_directory()?, &snapshot)?;
	}
	Ok(())
}

// DICE routers use a rate mode rather than an exact sample rate. Rates within
// the same mode (for example 44.1/48 kHz or 88.2/96 kHz) have compatible
// routing layouts and can be restored while an audio stream is active.
fn sample_rate_mode(rate: u32) -> Option<u8> {
	match rate {
		44_100 | 48_000 => Some(1),
		88_200 | 96_000 => Some(2),
		_ => None,
	}
}

fn sample_rates_compatible(current: u32, saved: u32) -> bool {
	current == saved || sample_rate_mode(current).is_some_and(|mode| sample_rate_mode(saved) == Some(mode))
}

fn stream_change_plan(global: &DiceGlobalState, snapshot: &DeviceSnapshot) -> Result<(bool, bool), String> {
	let change_rate = match snapshot.sample_rate {
		Some(saved_rate) if global.stream_active => {
			// current_rate is the rate actually detected on the active stream;
			// clock_config.rate may merely be the device's configured rate.
			let active_rate = global.detected_sample_rate.or(global.sample_rate);
			if let Some(current_rate) = active_rate {
				if !sample_rates_compatible(current_rate, saved_rate) {
					return Err(format!(
						"Cannot restore configuration: saved sample rate {saved_rate} Hz is incompatible with active stream rate {current_rate} Hz"
					));
				}
			}
			// Do not try to change the device clock while streaming. The rate
			// mode is compatible, so mixer/matrix/router restoration can proceed.
			false
		},
		Some(saved_rate) => super::stream_safe_change(global.sample_rate, Some(saved_rate), false, "sample rate")?,
		None => false,
	};
	let change_source = super::stream_safe_change(&global.clock_source, &snapshot.clock_source, global.stream_active, "clock source")?;
	Ok((change_rate, change_source))
}

pub fn restore_configuration(node: &str, store: &MatrixStore) -> Result<Option<MixerState>, String> {
	let Some(snapshot) = read_configuration(node)? else { return Ok(None) };
	restore_snapshot(node, store, &snapshot).map(Some)
}

fn restore_snapshot(node: &str, store: &MatrixStore, snapshot: &DeviceSnapshot) -> Result<MixerState, String> {
	let global = super::get_global_state(node)?;
	if !global.clock_sources.iter().any(|source| source.value == snapshot.clock_source) {
		return Err("Saved clock source is unavailable on the device".to_owned());
	}
	if snapshot.sample_rate.is_some_and(|rate| !global.sample_rates.contains(&rate)) {
		return Err("Saved sample rate is unavailable on the device".to_owned());
	}
	let (change_rate, change_source) = stream_change_plan(&global, &snapshot)?;
	let current = store.raw_coefficients(node)?;
	if current.len() != snapshot.matrix.len()
		|| current.iter().zip(&snapshot.matrix).any(|(actual, saved)| actual.len() != saved.len()) {
		return Err("Saved matrix dimensions do not match the device".to_owned());
	}
	router::validate_restorable_routes(node, &snapshot.routes, snapshot.sample_rate)?;
	if let Some(rate) = snapshot.sample_rate.filter(|_| change_rate) {
		super::set_sample_rate(node, rate).map_err(|error| format!("Could not restore sample rate: {error}"))?;
	}
	if change_source {
		super::set_clock_source(node, &snapshot.clock_source).map_err(|error| format!("Could not restore clock source: {error}"))?;
	}
	super::set_nickname(node, &snapshot.nickname).map_err(|error| format!("Could not restore nickname: {error}"))?;
	store.invalidate(node);
	router::restore_routes(node, &snapshot.routes, snapshot.sample_rate)?;
	store.restore_coefficients(node, &snapshot.matrix)?;
	Ok(snapshot.mixer.clone())
}

#[cfg(test)]
mod tests {
	use super::*;

	fn snapshot() -> DeviceSnapshot {
		DeviceSnapshot {
			version: SNAPSHOT_VERSION,
			guid: "00130e0401408671".to_owned(),
			vendor_id: 0x00130e,
			model_id: 5,
			nickname: "Mixer".to_owned(),
			clock_source: "Internal".to_owned(),
			sample_rate: Some(48000),
			matrix: vec![vec![0, 16384]],
			routes: vec![SavedRoute {
				source: SavedSource { block: SavedSourceBlock::Mute, channel: 0 },
				destination: SavedDestination { block: SavedDestinationBlock::MixerTx0, channel: 0 },
			}],
			hide_unused: false,
			loaded_preset: None,
			mixer: MixerState { buses: vec![MixerBus {
				label: None, stereo: false, master_db: Some(0.0),
				channels: vec![MixerChannel {
					label: None, label_color: None, stereo: false, fader_db: None, pan: 0.0,
					muted: false, solo: false, pfm: false, compensation_db: 0.0, matrix_overrides: [None, None],
				}; 2],
			}] },
			monitor: None,
		}
	}

	#[test]
	fn restore_clock_plan_skips_matching_values_and_blocks_changes_during_streaming() {
		let saved = snapshot();
		let mut global = DiceGlobalState {
			node: "/dev/fw1".to_owned(), nickname: "Mixer".to_owned(), clock_sources: vec![],
			clock_source: "Internal".to_owned(), sample_rates: vec![], sample_rate: Some(48000),
			detected_sample_rate: Some(48000), clock_locked: true, stream_active: true,
		};
		assert_eq!(stream_change_plan(&global, &saved), Ok((false, false)));
		global.sample_rate = Some(96000);
		global.detected_sample_rate = Some(96000);
		assert!(stream_change_plan(&global, &saved).expect_err("active rate change").contains("sample rate"));
		global.sample_rate = Some(48000);
		global.detected_sample_rate = Some(48000);
		global.clock_source = "Adat".to_owned();
		assert!(stream_change_plan(&global, &saved).expect_err("active source change").contains("clock source"));
		global.stream_active = false;
		global.sample_rate = Some(44100);
		assert_eq!(stream_change_plan(&global, &saved), Ok((true, true)));
	}

	#[test]
	fn active_stream_allows_sample_rates_within_the_same_dice_rate_mode() {
		let mut saved = snapshot(); // saved rate: 48 kHz
		let mut global = DiceGlobalState {
			node: "/dev/fw1".to_owned(), nickname: "Mixer".to_owned(), clock_sources: vec![],
			clock_source: "Internal".to_owned(), sample_rates: vec![], sample_rate: Some(48_000),
			detected_sample_rate: Some(44_100), clock_locked: true, stream_active: true,
		};
		assert_eq!(stream_change_plan(&global, &saved), Ok((false, false)));
		global.detected_sample_rate = Some(96_000);
		assert!(stream_change_plan(&global, &saved).unwrap_err().contains("incompatible"));

		saved.sample_rate = Some(96_000);
		global.detected_sample_rate = Some(88_200);
		assert_eq!(stream_change_plan(&global, &saved), Ok((false, false)));
		global.detected_sample_rate = Some(48_000);
		assert!(stream_change_plan(&global, &saved).unwrap_err().contains("incompatible"));
	}

	#[test]
	fn active_stream_uses_detected_rate_instead_of_configured_rate() {
		let saved = snapshot(); // saved rate: 48 kHz
		let global = DiceGlobalState {
			node: "/dev/fw1".to_owned(), nickname: "Mixer".to_owned(), clock_sources: vec![],
			clock_source: "Internal".to_owned(), sample_rates: vec![], sample_rate: Some(96_000),
			detected_sample_rate: Some(44_100), clock_locked: true, stream_active: true,
		};
		assert_eq!(stream_change_plan(&global, &saved), Ok((false, false)));
	}

	#[test]
	fn rejects_wrong_device_and_invalid_dimensions() {
		let mut saved = snapshot();
		assert!(saved.validate(&saved.guid, saved.vendor_id, 7).is_err());
		assert!(saved.validate("../invalid-path", saved.vendor_id, saved.model_id).is_err());
		saved.matrix.push(vec![0]);
		assert!(saved.validate(&saved.guid, saved.vendor_id, saved.model_id).is_err());
	}

	#[test]
	fn rejects_router_values_that_would_be_truncated() {
		let mut saved = snapshot();
		saved.routes[0].destination.channel = 16;
		assert!(saved.validate(&saved.guid, saved.vendor_id, saved.model_id).is_err());
	}

	#[test]
	fn snapshot_round_trips_without_losing_raw_coefficients() {
		let directory = std::env::temp_dir().join(format!("firemix-test-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos()));
		let mut saved = snapshot();
		saved.hide_unused = true;
		saved.loaded_preset = Some("Main Stage".to_owned());
		assert_eq!(load_snapshot(&directory, &saved.guid).expect("missing file"), None);
		save_snapshot(&directory, &saved).expect("save snapshot");
		assert_eq!(load_snapshot(&directory, &saved.guid).expect("load snapshot"), Some(saved));
		fs::remove_dir_all(directory).expect("remove test directory");
	}

	#[test]
	fn legacy_snapshot_defaults_hide_unused_to_false() {
		let saved = snapshot();
		let mut value = serde_json::to_value(saved).expect("serialize snapshot");
		let object = value.as_object_mut().expect("snapshot object");
		object.remove("hide_unused");
		object.remove("loaded_preset");
		let loaded: DeviceSnapshot = serde_json::from_value(value).expect("load legacy snapshot");
		assert!(!loaded.hide_unused);
		assert_eq!(loaded.loaded_preset, None);
	}

	#[test]
	fn label_colors_round_trip_and_invalid_colors_are_rejected() {
		let mut saved = snapshot();
		let json = serde_json::to_string(&saved).unwrap();
		assert!(!json.contains("label_color"));
		assert_eq!(serde_json::from_str::<DeviceSnapshot>(&json).unwrap(), saved);

		saved.mixer.buses[0].channels[0].label_color = Some("amber".to_owned());
		saved.validate(&saved.guid, saved.vendor_id, saved.model_id).unwrap();
		let serialized = serde_json::to_string(&saved).unwrap();
		let restored: DeviceSnapshot = serde_json::from_str(&serialized).unwrap();
		assert_eq!(restored.mixer.buses[0].channels[0].label_color.as_deref(), Some("amber"));

		saved.mixer.buses[0].channels[0].label_color = Some("not-a-color".to_owned());
		assert!(saved.validate(&saved.guid, saved.vendor_id, saved.model_id).is_err());
	}

	#[test]
	fn built_in_mixer_states_disable_every_cell_or_create_unity_diagonal() {
		let dimensions = vec![vec![0; 3]; 3];
		let disabled = disabled_mixer(&dimensions);
		assert!(disabled.buses.iter().all(|bus| bus.master_db.is_none()
			&& bus.channels.iter().all(|channel| channel.fader_db.is_none())));

		let monitoring = monitoring_mixer(&dimensions);
		assert!(monitoring.buses.iter().all(|bus| bus.master_db == Some(0.0)));
		for (row, bus) in monitoring.buses.iter().enumerate() {
			for (col, channel) in bus.channels.iter().enumerate() {
				assert_eq!(channel.fader_db, (row == col).then_some(0.0));
			}
		}
	}

	#[test]
	fn preset_files_include_the_exact_sample_rate_and_safe_device_name() {
		let directory = Path::new("/config/firemix");
		assert_eq!(
			preset_path(directory, "00130e0401408671", 48_000, "Main Stage").unwrap(),
			directory.join("00130e0401408671-48000-Main Stage.json"),
		);
		assert!(preset_path(directory, "00130e0401408671", 48_000, "../escape").is_err());
	}

	#[test]
	fn legacy_snapshot_and_monitor_round_trip() {
		use super::super::monitor::SavedMonitorChannel;
		let legacy = snapshot();
		let json = serde_json::to_string(&legacy).unwrap();
		assert!(!json.contains("\"monitor\""));
		assert_eq!(serde_json::from_str::<DeviceSnapshot>(&json).unwrap(), legacy);
		let mut saved = legacy;
		saved.monitor = Some(SavedMonitor {
			channels: vec![SavedMonitorChannel { level: 78, enabled: false, muted: true, dim: true, group_dim: true, group_mute: true }; 10],
			stereo: vec![true, false, false, false, false],
			balance: vec![-0.3, 0.0, 0.0, 0.0, 0.0],
			group_dim: true, hardware_mute: false, hardware_control: true,
		});
		saved.validate(&saved.guid, saved.vendor_id, saved.model_id).unwrap();
		let json = serde_json::to_string(&saved).unwrap();
		assert_eq!(serde_json::from_str::<DeviceSnapshot>(&json).unwrap(), saved);
		let directory = std::env::temp_dir().join(format!("firemix-monitor-test-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
		save_snapshot(&directory, &saved).unwrap();
		assert_eq!(load_snapshot(&directory, &saved.guid).unwrap(), Some(saved.clone()));
		fs::remove_file(snapshot_path(&directory, &saved.guid).unwrap()).unwrap();
		fs::remove_dir(directory).unwrap();
	}

	#[test]
	fn session_ignores_out_of_order_mixer_updates() {
		let sessions = MixerSessions::default();
		let mut newer = snapshot().mixer;
		newer.buses[0].channels[0].fader_db = Some(-12.0);
		let older = snapshot().mixer;
		sessions.stage("/dev/fw1", 2, newer.clone(), vec![MatrixCellUpdate { row: 0, col: 0, db: Some(-12.0) }]).expect("stage newer");
		sessions.stage("/dev/fw1", 1, older, vec![]).expect("stage older");
		assert_eq!(sessions.current("/dev/fw1"), Some((2, Some(newer))));
		let entries = sessions.entries.lock().expect("session lock");
		assert_eq!(entries["/dev/fw1"].updates.len(), 1);
	}

	#[test]
	fn discarded_session_preserves_revision_and_rejects_late_updates() {
		let sessions = MixerSessions::default();
		sessions.discard("/dev/fw1", 5).expect("discard");
		sessions.stage("/dev/fw1", 4, snapshot().mixer, vec![]).expect("late update");
		assert_eq!(sessions.current("/dev/fw1"), Some((5, None)));
		sessions.stage("/dev/fw1", 6, snapshot().mixer, vec![]).expect("new update");
		assert!(sessions.current("/dev/fw1").expect("current").1.is_some());
	}

	#[test]
	#[ignore = "requires a DICE device specified by FIREMIX_TEST_NODE"]
	fn reads_full_configuration_without_hardware_writes() {
		let node = std::env::var("FIREMIX_TEST_NODE").expect("FIREMIX_TEST_NODE must name a device");
		let store = MatrixStore::default();
		let matrix = store.get_state(&node).expect("matrix state");
		let mixer = MixerState { buses: matrix.gains.iter().map(|row| MixerBus {
			label: None, stereo: false, master_db: Some(0.0),
			channels: row.iter().map(|gain| MixerChannel {
				label: None, label_color: None, stereo: false, fader_db: gain.map(|db| db.clamp(-59.9, 12.0)), pan: 0.0,
				muted: false, solo: false, pfm: false, compensation_db: 0.0, matrix_overrides: [None, None],
			}).collect(),
		}).collect() };
		let saved = capture_configuration(&node, &store, mixer).expect("capture snapshot");
		router::validate_restorable_routes(&node, &saved.routes, saved.sample_rate).expect("validate saved routes");
		assert_eq!(saved.mixer.buses.len(), matrix.rows);
		assert!(!saved.routes.is_empty());
		let directory = std::env::temp_dir().join(format!("firemix-hardware-test-{}-{}", std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).expect("clock").as_nanos()));
		save_snapshot(&directory, &saved).expect("save snapshot");
		assert_eq!(load_snapshot(&directory, &saved.guid).expect("load snapshot"), Some(saved.clone()));
		fs::remove_dir_all(directory).expect("remove test directory");
		println!("GUID {}, {} matrix rows, {} router entries", saved.guid, saved.matrix.len(), saved.routes.len());
	}

	#[test]
	#[ignore = "requires a DICE device and saved snapshot specified by FIREMIX_TEST_NODE"]
	fn reads_saved_clock_state_without_hardware_writes() {
		let node = std::env::var("FIREMIX_TEST_NODE").expect("FIREMIX_TEST_NODE must name a device");
		let saved = read_configuration(&node).expect("read saved configuration").expect("saved snapshot");
		let global = super::super::get_global_state(&node).expect("read current global state");
		let rate_change = saved.sample_rate.map(|rate| super::super::stream_safe_change(global.sample_rate, Some(rate), global.stream_active, "sample rate"));
		let source_change = super::super::stream_safe_change(&global.clock_source, &saved.clock_source, global.stream_active, "clock source");
		println!("stream_active={}, sample_rate_matches={}, clock_source_matches={}", global.stream_active, global.sample_rate == saved.sample_rate, global.clock_source == saved.clock_source);
		if global.stream_active {
			assert!(!matches!(rate_change, Some(Ok(true))));
			assert_ne!(source_change, Ok(true));
		}
	}
}