//! Mackie Control Universal protocol driver. Talks to a surface over ALSA raw MIDI.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::midi::MidiPort;
use super::{SurfaceAction, SurfaceCommand, SurfaceContext, SurfaceStrip, WorkerMessage};

const CHANNELS: usize = 8;
const DEVICE_ID: u8 = 0x14;
const NOTE_SOLO: u8 = 0x08;
const NOTE_MUTE: u8 = 0x10;
const NOTE_SELECT: u8 = 0x18;
const NOTE_VSELECT: u8 = 0x20;
// ProjectMix: AUX1 and Pan select what the encoders control; they report these note numbers.
const NOTE_AUX1: u8 = 0x2D;
const NOTE_PAN: u8 = 0x2A;
const NOTE_BANK_LEFT: u8 = 0x2E;
const NOTE_BANK_RIGHT: u8 = 0x2F;
const NOTE_CHANNEL_LEFT: u8 = 0x30;
const NOTE_CHANNEL_RIGHT: u8 = 0x31;
const CC_ENCODER: u8 = 0x10;
const CC_RING: u8 = 0x30;
const HOLD: Duration = Duration::from_millis(700);
const METER_INTERVAL: Duration = Duration::from_millis(50);
const FADER_MAX: f32 = 16383.0;
const MIN_DB: f32 = -60.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Midi {
    NoteOn { note: u8, velocity: u8 },
    Controller { controller: u8, value: u8 },
    PitchBend { channel: u8, value: u16 },
}

#[derive(Default)]
struct Parser {
    status: u8,
    data: [u8; 2],
    count: usize,
    sysex: bool,
}

impl Parser {
    fn push(&mut self, byte: u8) -> Option<Midi> {
        if byte >= 0xF8 {
            return None;
        }
        if byte == 0xF0 {
            self.sysex = true;
            self.status = 0;
            return None;
        }
        if byte == 0xF7 {
            self.sysex = false;
            return None;
        }
        if byte >= 0x80 {
            self.sysex = false;
            self.status = byte;
            self.count = 0;
            return None;
        }
        if self.sysex || self.status == 0 {
            return None;
        }
        self.data[self.count] = byte;
        self.count += 1;
        if self.count < 2 {
            return None;
        }
        self.count = 0;
        let [first, second] = self.data;
        match self.status & 0xF0 {
            0x90 => Some(Midi::NoteOn { note: first, velocity: second }),
            0xB0 => Some(Midi::Controller { controller: first, value: second }),
            0xE0 => Some(Midi::PitchBend {
                channel: self.status & 0x0F,
                value: u16::from(first) | (u16::from(second) << 7),
            }),
            _ => None,
        }
    }
}

fn fader_position(db: f32) -> u16 {
    ((db.clamp(MIN_DB, 0.0) - MIN_DB) / -MIN_DB * FADER_MAX).round() as u16
}

fn fader_db(position: u16) -> f32 {
    if position == 0 {
        return MIN_DB;
    }
    let db = f32::from(position) / FADER_MAX * -MIN_DB + MIN_DB;
    ((db * 2.0).round() / 2.0).clamp(MIN_DB, 0.0)
}

fn meter_level(db: Option<f32>) -> u8 {
    match db {
        Some(db) if db.is_finite() && db > MIN_DB => ((db - MIN_DB) / -MIN_DB * 12.0).round().clamp(0.0, 12.0) as u8,
        _ => 0,
    }
}

fn lcd_cell(text: &str) -> String {
    let mut cell: String = text.chars().map(|c| if c.is_ascii() && !c.is_ascii_control() { c } else { '?' }).take(7).collect();
    while cell.len() < 7 {
        cell.push(' ');
    }
    cell
}

fn db_text(db: f32, prefix: &str) -> String {
    if db <= MIN_DB { format!("{prefix}-inf") } else { format!("{prefix}{db:.1}") }
}

/// What has been written to the surface, so only changes are sent.
#[derive(Default)]
struct Sent {
    faders: [Option<u16>; CHANNELS],
    master_fader: Option<u16>,
    leds: HashMap<u8, bool>,
    rings: [Option<u8>; CHANNELS],
    meters: [Option<u8>; CHANNELS],
    top: Option<String>,
    bottom: Option<String>,
}

#[derive(Default)]
struct Surface {
    active: bool,
    owner: String,
    strips: Vec<SurfaceStrip>,
    master: Option<SurfaceStrip>,
    bank: usize,
    aux_mode: bool,
    holds: HashMap<(String, &'static str), Instant>,
    sent: Sent,
    last_meter: Option<Instant>,
}

impl Surface {
    /// Aux sends exist only when the published strips provide them.
    fn aux_available(&self) -> bool {
        self.strips.iter().any(|strip| strip.aux_db.is_some())
    }

    fn max_bank(&self) -> usize {
        self.strips.len().saturating_sub(CHANNELS)
    }

    fn apply_context(&mut self, owner: String, context: Option<SurfaceContext>, now: Instant) {
        let Some(context) = context else {
            if self.owner == owner {
                self.active = false;
                self.master = None;
                for strip in &mut self.strips {
                    strip.meter_db = None;
                }
            }
            return;
        };
        let same_owner = self.owner == owner;
        let previous: HashMap<String, SurfaceStrip> = if same_owner {
            std::mem::take(&mut self.strips).into_iter().map(|strip| (strip.id.clone(), strip)).collect()
        } else {
            self.holds.clear();
            self.bank = 0;
            HashMap::new()
        };
        self.holds.retain(|_, until| *until > now);
        let mut master = context.master;
        if let Some(master) = &mut master {
            let held = self.holds.contains_key(&(master.id.clone(), "fader"));
            if let (true, Some(old)) = (held && same_owner, self.master.as_ref()) {
                master.fader_db = old.fader_db;
            }
        }
        self.master = master;
        let mut strips = context.strips;
        for strip in &mut strips {
            let Some(old) = previous.get(&strip.id) else { continue };
            let held = |field: &'static str| self.holds.contains_key(&(strip.id.clone(), field));
            if held("fader") { strip.fader_db = old.fader_db; }
            if held("aux") { strip.aux_db = old.aux_db; }
            if held("pan") { strip.pan = old.pan; }
            if held("mute") { strip.muted = old.muted; }
            if held("solo") { strip.solo = old.solo; }
        }
        if self.holds.keys().any(|(_, field)| *field == "select") {
            if let Some(selected) = previous.values().find(|strip| strip.selected).map(|strip| strip.id.clone()) {
                for strip in &mut strips {
                    strip.selected = strip.id == selected;
                }
            }
        }
        self.owner = owner;
        self.active = true;
        self.strips = strips;
        self.bank = self.bank.min(self.max_bank());
        if self.aux_mode && !self.aux_available() {
            self.aux_mode = false;
            self.sent = Sent::default();
        }
    }

    fn hold(&mut self, id: &str, field: &'static str, now: Instant) {
        self.holds.insert((id.to_owned(), field), now + HOLD);
    }

    fn handle(&mut self, message: Midi, now: Instant) -> Vec<(String, SurfaceAction)> {
        let mut actions = Vec::new();
        if !self.active {
            return actions;
        }
        match message {
            Midi::PitchBend { channel, value } if usize::from(channel) < CHANNELS => {
                let index = self.bank + usize::from(channel);
                let Some(strip) = self.strips.get_mut(index) else { return actions };
                let db = fader_db(value);
                self.sent.faders[usize::from(channel)] = Some(fader_position(db));
                if (db - strip.fader_db).abs() > f32::EPSILON {
                    strip.fader_db = db;
                    let id = strip.id.clone();
                    self.hold(&id, "fader", now);
                    actions.push((id, SurfaceAction::Fader { value_db: db }));
                }
            }
            Midi::PitchBend { channel, value } if usize::from(channel) == CHANNELS => {
                let Some(master) = self.master.as_mut() else { return actions };
                let db = fader_db(value);
                self.sent.master_fader = Some(fader_position(db));
                if (db - master.fader_db).abs() > f32::EPSILON {
                    master.fader_db = db;
                    let id = master.id.clone();
                    self.hold(&id, "fader", now);
                    actions.push((id, SurfaceAction::Fader { value_db: db }));
                }
            }
            Midi::NoteOn { note, velocity } if velocity > 0 => self.handle_button(note, now, &mut actions),
            Midi::Controller { controller, value } if (CC_ENCODER..CC_ENCODER + CHANNELS as u8).contains(&controller) => {
                let magnitude = f32::from(value & 0x3F);
                let delta = if value & 0x40 != 0 { -magnitude } else { magnitude };
                let index = self.bank + usize::from(controller - CC_ENCODER);
                let aux_mode = self.aux_mode;
                let Some(strip) = self.strips.get_mut(index) else { return actions };
                let id = strip.id.clone();
                if aux_mode {
                    if let Some(aux) = strip.aux_db {
                        let next = (aux + delta).clamp(MIN_DB, 0.0);
                        if next != aux {
                            strip.aux_db = Some(next);
                            actions.push((id.clone(), SurfaceAction::Aux { value_db: next }));
                            self.hold(&id, "aux", now);
                        }
                    }
                } else if let Some(pan) = strip.pan {
                    let next = ((pan + delta * 0.05).clamp(-1.0, 1.0) * 100.0).round() / 100.0;
                    if next != pan {
                        strip.pan = Some(next);
                        actions.push((id.clone(), SurfaceAction::Pan { value: next }));
                        self.hold(&id, "pan", now);
                    }
                }
            }
            _ => {}
        }
        actions
    }

    fn handle_button(&mut self, note: u8, now: Instant, actions: &mut Vec<(String, SurfaceAction)>) {
        let channel = |base: u8| (note >= base && note < base + CHANNELS as u8).then(|| usize::from(note - base));
        if let Some(channel) = channel(NOTE_SOLO) {
            if let Some(strip) = self.strips.get_mut(self.bank + channel) {
                strip.solo = !strip.solo;
                let (id, enabled) = (strip.id.clone(), strip.solo);
                self.hold(&id, "solo", now);
                actions.push((id, SurfaceAction::Solo { enabled }));
            }
        } else if let Some(channel) = channel(NOTE_MUTE) {
            if let Some(strip) = self.strips.get_mut(self.bank + channel) {
                strip.muted = !strip.muted;
                let (id, enabled) = (strip.id.clone(), strip.muted);
                self.hold(&id, "mute", now);
                actions.push((id, SurfaceAction::Mute { enabled }));
            }
        } else if let Some(channel) = channel(NOTE_SELECT) {
            let index = self.bank + channel;
            if index < self.strips.len() {
                for (position, strip) in self.strips.iter_mut().enumerate() {
                    strip.selected = position == index;
                }
                let id = self.strips[index].id.clone();
                self.hold(&id, "select", now);
                actions.push((id, SurfaceAction::Select));
            }
        } else if let Some(channel) = channel(NOTE_VSELECT) {
            if let Some(strip) = self.strips.get_mut(self.bank + channel) {
                if !self.aux_mode && strip.pan.is_some_and(|pan| pan != 0.0) {
                    strip.pan = Some(0.0);
                    let id = strip.id.clone();
                    self.hold(&id, "pan", now);
                    actions.push((id, SurfaceAction::Pan { value: 0.0 }));
                }
            }
        } else {
            let max_bank = self.max_bank();
            let previous = (self.bank, self.aux_mode);
            match note {
                NOTE_AUX1 => self.aux_mode = self.aux_available(),
                NOTE_PAN => self.aux_mode = false,
                NOTE_BANK_LEFT => self.bank = self.bank.saturating_sub(CHANNELS),
                NOTE_BANK_RIGHT => self.bank = (self.bank + CHANNELS).min(max_bank),
                NOTE_CHANNEL_LEFT => self.bank = self.bank.saturating_sub(1),
                NOTE_CHANNEL_RIGHT => self.bank = (self.bank + 1).min(max_bank),
                _ => crate::debug_log::record("INFO", "surface", format!("unmapped control surface button 0x{note:02X}")),
            }
            if previous != (self.bank, self.aux_mode) {
                self.sent = Sent::default();
            }
        }
    }

    fn render(&mut self, now: Instant) -> Vec<u8> {
        let mut out = Vec::new();
        let meters_due = self.last_meter.is_none_or(|last| now.duration_since(last) >= METER_INTERVAL);
        if meters_due {
            self.last_meter = Some(now);
        }
        let mut top = String::new();
        let mut bottom = String::new();
        for channel in 0..CHANNELS {
            let strip = self.strips.get(self.bank + channel);
            let index = channel as u8;
            if let Some(strip) = strip {
                let position = fader_position(strip.fader_db);
                if self.sent.faders[channel] != Some(position) {
                    self.sent.faders[channel] = Some(position);
                    out.extend([0xE0 | index, (position & 0x7F) as u8, (position >> 7) as u8]);
                }
            }
            for (base, on) in [
                (NOTE_SOLO, strip.is_some_and(|strip| strip.solo)),
                (NOTE_MUTE, strip.is_some_and(|strip| strip.muted)),
                (NOTE_SELECT, strip.is_some_and(|strip| strip.selected)),
            ] {
                if self.sent.leds.insert(base + index, on) != Some(on) {
                    out.extend([0x90, base + index, if on { 0x7F } else { 0 }]);
                }
            }
            let ring = strip.map_or(0, |strip| self.ring_code(strip));
            if self.sent.rings[channel] != Some(ring) {
                self.sent.rings[channel] = Some(ring);
                out.extend([0xB0, CC_RING + index, ring]);
            }
            if meters_due {
                let level = meter_level(strip.and_then(|strip| strip.meter_db));
                if self.sent.meters[channel] != Some(level) {
                    self.sent.meters[channel] = Some(level);
                    out.extend([0xD0, (index << 4) | level]);
                }
            }
            top.push_str(&lcd_cell(strip.map_or("", |strip| &strip.name)));
            bottom.push_str(&lcd_cell(&strip.map_or(String::new(), |strip| match (self.aux_mode, strip.aux_db) {
                (true, Some(aux)) => db_text(aux, "A"),
                (true, None) => String::new(),
                (false, _) => db_text(strip.fader_db, ""),
            })));
        }
        if let Some(master) = &self.master {
            let position = fader_position(master.fader_db);
            if self.sent.master_fader != Some(position) {
                self.sent.master_fader = Some(position);
                out.extend([0xE0 | CHANNELS as u8, (position & 0x7F) as u8, (position >> 7) as u8]);
            }
        }
        let aux_mode = self.aux_mode;
        for (note, on) in [(NOTE_AUX1, aux_mode), (NOTE_PAN, !aux_mode)] {
            if self.sent.leds.insert(note, on) != Some(on) {
                out.extend([0x90, note, if on { 0x7F } else { 0 }]);
            }
        }
        for (offset, text, sent) in [(0u8, top, &mut self.sent.top), (0x38, bottom, &mut self.sent.bottom)] {
            if sent.as_deref() != Some(text.as_str()) {
                out.extend([0xF0, 0x00, 0x00, 0x66, DEVICE_ID, 0x12, offset]);
                out.extend(text.bytes());
                out.push(0xF7);
                *sent = Some(text);
            }
        }
        out
    }

    fn ring_code(&self, strip: &SurfaceStrip) -> u8 {
        if self.aux_mode {
            strip.aux_db.map_or(0, |aux| 0x20 | ((aux.clamp(MIN_DB, 0.0) - MIN_DB) / -MIN_DB * 11.0).round() as u8)
        } else {
            strip.pan.map_or(0, |pan| 1 + ((pan.clamp(-1.0, 1.0) + 1.0) / 2.0 * 10.0).round() as u8)
        }
    }
}

pub fn spawn(
    device: &str,
    emit: impl Fn(SurfaceCommand) + Send + 'static,
) -> Result<(Sender<WorkerMessage>, JoinHandle<()>), String> {
    let port = MidiPort::open(device)?;
    let (sender, receiver) = mpsc::channel();
    let name = device.to_owned();
    let handle = std::thread::Builder::new()
        .name("firemix-mackie".to_owned())
        .spawn(move || {
            if let Err(error) = run(&port, &receiver, &emit) {
                crate::debug_log::record("ERROR", "surface", format!("{name}: {error}"));
            }
        })
        .map_err(|error| format!("Could not start Mackie Control worker: {error}"))?;
    Ok((sender, handle))
}

fn run(port: &MidiPort, receiver: &Receiver<WorkerMessage>, emit: &impl Fn(SurfaceCommand)) -> Result<(), String> {
    let mut surface = Surface::default();
    let mut parser = Parser::default();
    let mut buffer = [0u8; 256];
    loop {
        let now = Instant::now();
        loop {
            match receiver.try_recv() {
                Ok(WorkerMessage::Context { owner, context }) => surface.apply_context(owner, context, now),
                Ok(WorkerMessage::Stop) | Err(TryRecvError::Disconnected) => {
                    surface.strips.clear();
                    surface.aux_mode = false;
                    let _ = port.write(&surface.render(now));
                    return Ok(());
                }
                Err(TryRecvError::Empty) => break,
            }
        }
        let bytes = port.read(&mut buffer)?;
        for message in bytes.iter().filter_map(|byte| parser.push(*byte)) {
            for (strip, action) in surface.handle(message, now) {
                emit(SurfaceCommand { owner: surface.owner.clone(), strip, action });
            }
        }
        let output = surface.render(now);
        if !output.is_empty() {
            port.write(&output)?;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip(id: &str) -> SurfaceStrip {
        SurfaceStrip {
            id: id.to_owned(), name: id.to_owned(), fader_db: -10.0, pan: Some(0.0), aux_db: Some(-20.0),
            ..SurfaceStrip::default()
        }
    }

    fn surface(count: usize) -> Surface {
        let mut surface = Surface::default();
        let strips = (0..count).map(|index| strip(&index.to_string())).collect();
        surface.apply_context("w".to_owned(), Some(SurfaceContext { strips, ..SurfaceContext::default() }), Instant::now());
        surface
    }

    fn feed(surface: &mut Surface, bytes: &[u8]) -> Vec<(String, SurfaceAction)> {
        let mut parser = Parser::default();
        let now = Instant::now();
        bytes.iter().filter_map(|byte| parser.push(*byte)).flat_map(|message| surface.handle(message, now)).collect()
    }

    #[test]
    fn fader_round_trip() {
        assert_eq!(fader_db(0), -60.0);
        assert_eq!(fader_db(16383), 0.0);
        assert_eq!(fader_db(fader_position(-12.5)), -12.5);
    }

    #[test]
    fn pitch_bend_moves_fader_of_banked_strip() {
        let mut surface = surface(16);
        surface.bank = 8;
        let actions = feed(&mut surface, &[0xE1, 0x7F, 0x7F]);
        assert_eq!(actions, vec![("9".to_owned(), SurfaceAction::Fader { value_db: 0.0 })]);
        assert!(feed(&mut surface, &[0xE8, 0x00, 0x00]).is_empty(), "master fader is ignored");
    }

    #[test]
    fn bank_buttons_move_by_one_and_eight() {
        let mut surface = surface(20);
        feed(&mut surface, &[0x90, NOTE_CHANNEL_RIGHT, 0x7F]);
        assert_eq!(surface.bank, 1);
        feed(&mut surface, &[0x90, NOTE_BANK_RIGHT, 0x7F]);
        assert_eq!(surface.bank, 9);
        feed(&mut surface, &[0x90, NOTE_BANK_RIGHT, 0x7F]);
        assert_eq!(surface.bank, 12);
        feed(&mut surface, &[0x90, NOTE_BANK_LEFT, 0x7F]);
        assert_eq!(surface.bank, 4);
        feed(&mut surface, &[0x90, NOTE_CHANNEL_LEFT, 0x7F]);
        assert_eq!(surface.bank, 3);
    }

    #[test]
    fn encoders_control_pan_or_aux_send() {
        let mut surface = surface(4);
        assert_eq!(feed(&mut surface, &[0xB0, 0x11, 0x02]), vec![("1".to_owned(), SurfaceAction::Pan { value: 0.1 })]);
        feed(&mut surface, &[0x90, NOTE_AUX1, 0x7F]);
        assert_eq!(feed(&mut surface, &[0xB0, 0x10, 0x43]), vec![("0".to_owned(), SurfaceAction::Aux { value_db: -23.0 })]);
    }

    #[test]
    fn buttons_toggle_and_select() {
        let mut surface = surface(4);
        assert_eq!(feed(&mut surface, &[0x90, NOTE_MUTE + 2, 0x7F]), vec![("2".to_owned(), SurfaceAction::Mute { enabled: true })]);
        assert_eq!(feed(&mut surface, &[0x90, NOTE_SOLO + 1, 0x7F]), vec![("1".to_owned(), SurfaceAction::Solo { enabled: true })]);
        assert_eq!(feed(&mut surface, &[0x90, NOTE_SELECT + 3, 0x7F]), vec![("3".to_owned(), SurfaceAction::Select)]);
        assert!(surface.strips[3].selected);
    }

    #[test]
    fn master_fader_and_aux_gating() {
        let mut surface = surface(2);
        let mut master = strip("master");
        master.aux_db = None;
        let strips = vec![SurfaceStrip { aux_db: None, ..strip("0") }];
        let context = SurfaceContext { strips, master: Some(master) };
        surface.apply_context("w".to_owned(), Some(context), Instant::now());
        assert_eq!(feed(&mut surface, &[0xE8, 0x7F, 0x7F]), vec![("master".to_owned(), SurfaceAction::Fader { value_db: 0.0 })]);
        feed(&mut surface, &[0x90, NOTE_AUX1, 0x7F]);
        assert!(!surface.aux_mode, "aux is unavailable without aux sends");
    }

    #[test]
    fn inactive_surface_ignores_input() {
        let mut surface = surface(4);
        surface.apply_context("w".to_owned(), None, Instant::now());
        assert!(feed(&mut surface, &[0x90, NOTE_MUTE, 0x7F]).is_empty());
    }

    #[test]
    fn held_values_survive_stale_context() {
        let mut surface = surface(2);
        feed(&mut surface, &[0xE0, 0x7F, 0x7F]);
        let stale = SurfaceContext { strips: vec![strip("0"), strip("1")], master: None };
        surface.apply_context("w".to_owned(), Some(stale), Instant::now());
        assert_eq!(surface.strips[0].fader_db, 0.0);
        assert_eq!(surface.strips[1].fader_db, -10.0);
    }

    #[test]
    fn render_sends_only_changes() {
        let mut surface = surface(2);
        let first = surface.render(Instant::now());
        assert!(!first.is_empty());
        assert!(surface.render(Instant::now()).is_empty());
    }
}
