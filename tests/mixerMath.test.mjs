import assert from "node:assert/strict";
import { test } from "node:test";
import {
  busDestinationRouteUpdates,
  busDestinationSelection,
  channelPeak,
  copyBusChannels,
  copySourceBusTabs,
  createMixerState,
  editMatrixGain,
  masterPeaks,
  matrixGain,
  mixerBusHasDestination,
  mixerBusTabs,
  mixerHasRouting,
  mixerInputIsConnected,
  panGain,
  projectBus,
} from "../src/families/dice-eap/mixerMath.ts";

function matrix(rows = 2, cols = 2) {
  return {
    node: "test", rows, cols, row_labels: [], column_labels: [],
    gains: Array.from({ length: rows }, () => Array(cols).fill(null)),
    input_peaks_db: Array(cols).fill(null),
  };
}

test("mixer bus choices include named, mono and stereo buses but not stereo partners", () => {
  const mixer = createMixerState(matrix(5, 1));
  mixer.buses[0].stereo = true;
  mixer.buses[2].label = "Phones";
  mixer.buses[3].stereo = true;
  assert.deepEqual(mixerBusTabs(mixer.buses), [
    { index: 0, label: "Mix Out 1/2" },
    { index: 2, label: "Phones" },
    { index: 3, label: "Mix Out 4/5" },
  ]);
  assert.deepEqual(mixerBusTabs([]), []);
});

test("copy choices contain only other visible buses with matching stereo mode", () => {
  const mixer = createMixerState(matrix(7, 1));
  mixer.buses[0].stereo = true;
  mixer.buses[2].stereo = true;
  mixer.buses[4].label = "Phones";
  const router = {
    matrix_output_port_ids: ["a", "b", "c", "d", "e", "f", "g"],
    destinations: [{ source_id: "d" }, { source_id: "e" }],
  };
  assert.deepEqual(copySourceBusTabs(mixer, 0, router, false), [{ index: 2, label: "Mix Out 3/4" }]);
  assert.deepEqual(copySourceBusTabs(mixer, 0, router, true), [{ index: 2, label: "Mix Out 3/4" }]);
  assert.deepEqual(copySourceBusTabs(mixer, 5, router, true), [{ index: 4, label: "Phones" }]);
  assert.deepEqual(copySourceBusTabs(mixer, 4, router, true), []);
  assert.deepEqual(copySourceBusTabs(mixer, 5, null, true), [
    { index: 4, label: "Phones" }, { index: 6, label: "Mix Out 7" },
  ]);
});

test("mono bus copy projects channel settings with the destination master", () => {
  const mixer = createMixerState(matrix(2, 2));
  Object.assign(mixer.buses[0].channels[0], { fader_db: -6, label: "Vocal", muted: false });
  Object.assign(mixer.buses[0].channels[1], { fader_db: -9, muted: true });
  mixer.buses[1].master_db = -3;
  const copied = copyBusChannels(mixer, 0, 1);
  assert.equal(copied.buses[1].channels[0].label, "Vocal");
  assert.deepEqual(projectBus(copied, 1).map((cell) => cell.db), [-9, null]);
});

test("copy replaces channel layout and effective gains but preserves destination master and PFM", () => {
  const mixer = createMixerState(matrix(4, 3));
  mixer.buses[0].stereo = true;
  mixer.buses[2].stereo = true;
  mixer.buses[2].master_db = -3;
  mixer.buses[2].label = "Destination";
  Object.assign(mixer.buses[0].channels[0], {
    stereo: true, label: "Guitar", label_color: "red", fader_db: -6, pan: 0.5,
    muted: false, solo: true, pfm: true, compensation_db: 2, matrix_overrides: [-9, -12],
  });
  Object.assign(mixer.buses[0].channels[1], { label: "Hidden partner", stereo: false });
  Object.assign(mixer.buses[0].channels[2], { muted: true, fader_db: null, pan: -1 });
  mixer.buses[2].channels[0].pfm = false;
  mixer.buses[2].channels[1].stereo = true;

  const copied = copyBusChannels(mixer, 0, 2);
  assert.equal(copied.buses[2].master_db, -3);
  assert.equal(copied.buses[2].label, "Destination");
  assert.deepEqual(copied.buses[2].channels, mixer.buses[0].channels.map((channel) => ({ ...channel, pfm: false })));
  assert.notEqual(copied.buses[2].channels[0].matrix_overrides, mixer.buses[0].channels[0].matrix_overrides);
  assert.equal(mixer.buses[2].channels[1].stereo, true);
  assert.deepEqual(projectBus(copied, 2).map((cell) => cell.db), [-12, null, null, -15, null, null]);
  copied.buses[2].master_db = null;
  assert.ok(projectBus(copied, 2).every((cell) => cell.db === null));
  assert.throws(() => copyBusChannels(mixer, 0, 1), /Cannot copy/);
  assert.throws(() => copyBusChannels(mixer, 0, 0), /Cannot copy/);
  mixer.buses[2].stereo = false;
  assert.throws(() => copyBusChannels(mixer, 0, 2), /Cannot copy/);
});

test("mixer routing visibility recognizes connected stereo sides and assigned bus destinations", () => {
  const mixer = createMixerState(matrix(2, 2));
  mixer.buses[0].stereo = true;
  const router = {
    matrix_input_port_ids: ["input-left", "input-right"],
    matrix_output_port_ids: ["output-left", "output-right"],
    destinations: [
      { port: { id: "input-left" }, source_id: null },
      { port: { id: "input-right" }, source_id: null },
      { port: { id: "speaker-left" }, source_id: null },
    ],
  };

  assert.equal(mixerHasRouting(router), false);
  assert.equal(mixerInputIsConnected(router, 0, true), false);
  assert.equal(mixerBusHasDestination(router, mixer, 0), false);

  router.destinations[1].source_id = "physical-input";
  assert.equal(mixerInputIsConnected(router, 0, true), true);
  assert.equal(mixerInputIsConnected(router, 0, false), false);
  assert.equal(mixerHasRouting(router), true);

  router.destinations[2].source_id = "output-right";
  assert.equal(mixerBusHasDestination(router, mixer, 0), true);
  assert.equal(mixerBusHasDestination(router, mixer, 1), false);
});

test("mixer meters follow PFM, mute, solo, stereo balance and master routing", () => {
  const mixer = createMixerState(matrix(2, 2));
  const bus = mixer.buses[0];
  const [channel, sibling] = bus.channels;
  channel.fader_db = -6;
  channel.stereo = true;
  channel.pan = 1;
  assert.equal(channelPeak(-12, channel, bus, 0, 0), null);
  assert.equal(channelPeak(-12, channel, bus, 0, 1), -18);
  channel.muted = true;
  assert.equal(channelPeak(-12, channel, bus, 0, 1), null);
  channel.pfm = true;
  assert.equal(channelPeak(-12, channel, bus, 0, 0), -12);
  channel.pfm = false;
  channel.muted = false;
  sibling.solo = true;
  assert.equal(channelPeak(-12, channel, bus, 0, 1), null);
  channel.solo = true;
  const router = {
    matrix_output_port_ids: ["left", "right"],
    destinations: [
      { source_id: "left", port: { id: "a" } },
      { source_id: "left", port: { id: "b" } },
      { source_id: "right", port: { id: "c" } },
    ],
  };
  bus.master_db = -3;
  const peaks = { a: -18, b: -6, c: null };
  assert.deepEqual(masterPeaks(0, true, router, (id) => peaks[id]), [-6, null]);
  bus.master_db = null;
  assert.deepEqual(masterPeaks(0, true, router, (id) => peaks[id]), [-6, null]);
  assert.deepEqual(masterPeaks(1, false, router, (id) => peaks[id]), [null]);
});

test("channel and master faders share a +6 dB range and sum to +12 dB", () => {
  const state = matrix(1, 1);
  const mixer = createMixerState(state);
  const bus = mixer.buses[0];
  const channel = bus.channels[0];

  // Master at 0 dB is transparent: matrix receives the channel value unchanged.
  channel.fader_db = 3;
  bus.master_db = 0;
  assert.equal(projectBus(mixer, 0)[0].db, 3);

  // Both faders at +6 dB produce the Matrix cell maximum of +12 dB.
  channel.fader_db = 6;
  bus.master_db = 6;
  assert.equal(projectBus(mixer, 0)[0].db, 12);

  // Neither visible fader can exceed +6 dB.
  channel.fader_db = 6;
  bus.master_db = 6;
  assert.equal(channel.fader_db, 6);
  assert.equal(bus.master_db, 6);
});

test("pan follows the linear amplitude -6 dB law on channel only", () => {
  assert.equal(panGain(-1, "left"), 0);
  assert.equal(panGain(-1, "right"), null);
  assert.equal(panGain(1, "left"), null);
  assert.ok(Math.abs(panGain(0, "left") + 6.0206) < 0.001);
  assert.ok(Math.abs(matrixGain(0, 0, false, 0, "left") + 6.0206) < 0.001);
  assert.equal(matrixGain(-60, 0, false), null);
});

test("mute, solo and master silence affect only the selected bus", () => {
  const state = matrix();
  const mixer = createMixerState(state);
  const [bus0] = mixer.buses;
  const [ch0, ch1] = bus0.channels;
  ch0.fader_db = 0;
  ch1.fader_db = -12;
  ch0.solo = true;
  assert.deepEqual(projectBus(mixer, 0).map((cell) => cell.db), [0, null]);
  bus0.master_db = null;
  assert.deepEqual(projectBus(mixer, 0).map((cell) => cell.db), [null, null]);
  assert.equal(ch1.fader_db, -12);
});

test("matrix edit raises a muted master without moving sibling faders", () => {
  const state = matrix();
  const mixer = createMixerState(state);
  const [bus0] = mixer.buses;
  const [ch0, ch1] = bus0.channels;
  bus0.stereo = true;
  bus0.master_db = null;
  ch1.fader_db = -12;
  const result = editMatrixGain(mixer, state, 0, 0, 12);
  const [resBus0] = result.mixer.buses;
  const [resCh0, resCh1] = resBus0.channels;
  assert.equal(resCh0.fader_db, 6);
  assert.equal(resCh1.fader_db, -12);
  assert.equal(resBus0.master_db, 6);
  assert.ok(result.changes.some((cell) => cell.row === 0 && cell.col === 0 && Math.abs(cell.db - 12) < 0.001));
  assert.ok(result.changes.some((cell) => cell.col === 1));
  assert.equal(bus0.master_db, null);
});


test("matrix priority works when master pan makes one side silent", () => {
  const state = matrix();
  const mixer = createMixerState(state);
  mixer.buses[0].stereo = true;
  mixer.buses[0].master_db = 0;
  mixer.buses[0].channels[0].fader_db = 6;
  mixer.buses[0].channels[0].pan = 0;

  const centered = projectBus(mixer, 0);
  assert.ok(Math.abs(centered.find((c) => c.row === 0 && c.col === 0).db - (-0.0206)) < 0.001);
  assert.ok(Math.abs(centered.find((c) => c.row === 1 && c.col === 0).db - (-0.0206)) < 0.001);

  mixer.buses[0].channels[0].pan = -1;
  const hardLeft = projectBus(mixer, 0);
  assert.equal(hardLeft.find((c) => c.row === 0 && c.col === 0).db, 6);
  assert.equal(hardLeft.find((c) => c.row === 1 && c.col === 0).db, null);
});

test("linked channels share mute and solo without modifying the next bus", () => {
  const state = matrix(2, 3);
  const mixer = createMixerState(state);
  mixer.buses[0].channels[0].stereo = true;
  mixer.buses[0].channels[0].fader_db = 0;
  mixer.buses[0].channels[0].solo = true;
  mixer.buses[0].channels[2].fader_db = -6;
  assert.deepEqual(projectBus(mixer, 0).map((cell) => cell.db), [0, 0, null]);
  mixer.buses[0].channels[0].muted = true;
  assert.deepEqual(projectBus(mixer, 0).map((cell) => cell.db), [null, null, null]);
  assert.equal(mixer.buses[1].channels[0].muted, false);
});

test("initial mixer preserves hardware levels outside visible fader range", () => {
  const state = matrix(1, 2);
  state.gains[0] = [12.04, -64];
  const mixer = createMixerState(state);
  assert.equal(mixer.buses[0].channels[0].fader_db, 6);
  assert.ok(Math.abs(mixer.buses[0].channels[0].compensation_db - 6.04) < 0.0001);
  assert.equal(mixer.buses[0].channels[1].fader_db, -59.9);
  assert.ok(Math.abs(mixer.buses[0].channels[1].compensation_db + 4.1) < 0.0001);
});

test("stereo channel on stereo bus routes L->L and R->R with balance law up to +12 dB", () => {
  const state = matrix(2, 2);
  const mixer = createMixerState(state);
  const [bus0] = mixer.buses;
  const [ch0] = bus0.channels;

  bus0.stereo = true;
  bus0.master_db = 6;
  ch0.stereo = true;
  ch0.fader_db = 6;
  ch0.pan = 0;

  const centered = projectBus(mixer, 0);
  const cell = (r, c) => centered.find((item) => item.row === r && item.col === c).db;
  assert.equal(cell(0, 0), 12);
  assert.equal(cell(0, 1), null);
  assert.equal(cell(1, 0), null);
  assert.equal(cell(1, 1), 12);

  ch0.pan = -1;
  const hardLeft = projectBus(mixer, 0);
  const cellLeft = (r, c) => hardLeft.find((item) => item.row === r && item.col === c).db;
  assert.equal(cellLeft(0, 0), 12);
  assert.equal(cellLeft(0, 1), null);
  assert.equal(cellLeft(1, 0), null);
  assert.equal(cellLeft(1, 1), null);

  ch0.pan = 1;
  const hardRight = projectBus(mixer, 0);
  const cellRight = (r, c) => hardRight.find((item) => item.row === r && item.col === c).db;
  assert.equal(cellRight(0, 0), null);
  assert.equal(cellRight(0, 1), null);
  assert.equal(cellRight(1, 0), null);
  assert.equal(cellRight(1, 1), 12);

  const editState = matrix(2, 2);
  editState.gains = [[6, null], [null, 0]];
  const edited = editMatrixGain(mixer, editState, 0, 0, 12);
  const [editedBus0] = edited.mixer.buses;
  const [editedCh0] = editedBus0.channels;
  assert.equal(editedCh0.fader_db, 6);
  assert.equal(editedBus0.master_db, 6);
  assert.ok(Math.abs(editedCh0.pan - (-0.7488)) < 0.001);
});

test("bus destination selection tracks mono, paired stereo, fan-out and non-paired router assignments", () => {
  const makeRouter = (routes = {}) => ({
    matrix_output_port_ids: ["Mixer:0", "Mixer:1"],
    destinations: [
      { port: { id: "Ins0:0", label: "Line Out 1", group: "Physical Outputs", stereo_partner_id: "Ins0:1" }, source_id: routes["Ins0:0"] ?? null },
      { port: { id: "Ins0:1", label: "Line Out 2", group: "Physical Outputs", stereo_partner_id: null }, source_id: routes["Ins0:1"] ?? null },
      { port: { id: "Ins0:2", label: "Line Out 3", group: "Physical Outputs", stereo_partner_id: "Ins0:3" }, source_id: routes["Ins0:2"] ?? null },
      { port: { id: "Ins0:3", label: "Line Out 4", group: "Physical Outputs", stereo_partner_id: null }, source_id: routes["Ins0:3"] ?? null },
      { port: { id: "Aes:0", label: "S/PDIF Out 1", group: "Physical Outputs", stereo_partner_id: "Aes:1" }, source_id: routes["Aes:0"] ?? null },
    ],
  });

  // Disconnected
  assert.equal(busDestinationSelection(makeRouter(), 0, false).selected, "");
  assert.equal(busDestinationSelection(makeRouter(), 0, true).selected, "");

  // Paired stereo destination (Line Out 1 / Line Out 2)
  const paired = makeRouter({ "Ins0:0": "Mixer:0", "Ins0:1": "Mixer:1" });
  const pairedSelection = busDestinationSelection(paired, 0, true);
  assert.equal(pairedSelection.selected, "Ins0:0");
  assert.deepEqual(pairedSelection.pairs.map((port) => port.id), ["Ins0:0", "Ins0:2"]);

  // Switching stereo pair connects new pair and disconnects old pair
  assert.deepEqual(busDestinationRouteUpdates(paired, 0, true, "Ins0:2"), [
    { destinationId: "Ins0:2", sourceId: "Mixer:0" },
    { destinationId: "Ins0:3", sourceId: "Mixer:1" },
    { destinationId: "Ins0:0", sourceId: null },
    { destinationId: "Ins0:1", sourceId: null },
  ]);

  // Disconnecting stereo pair clears both sides
  assert.deepEqual(busDestinationRouteUpdates(paired, 0, true, ""), [
    { destinationId: "Ins0:0", sourceId: null },
    { destinationId: "Ins0:1", sourceId: null },
  ]);

  // Non-paired stereo destination (Line Out 1 / Line Out 3) -> custom destination
  const nonPaired = makeRouter({ "Ins0:0": "Mixer:0", "Ins0:2": "Mixer:1" });
  assert.equal(busDestinationSelection(nonPaired, 0, true).selected, "__custom__");

  // Re-selecting Line Out 1 / Line Out 2 keeps Ins0:0, updates Ins0:1, disconnects Ins0:2
  assert.deepEqual(busDestinationRouteUpdates(nonPaired, 0, true, "Ins0:0"), [
    { destinationId: "Ins0:1", sourceId: "Mixer:1" },
    { destinationId: "Ins0:2", sourceId: null },
  ]);

  // Swapped stereo pair -> custom destination, selecting canonical pair updates both without disconnecting
  const swapped = makeRouter({ "Ins0:0": "Mixer:1", "Ins0:1": "Mixer:0" });
  assert.equal(busDestinationSelection(swapped, 0, true).selected, "__custom__");
  assert.deepEqual(busDestinationRouteUpdates(swapped, 0, true, "Ins0:0"), [
    { destinationId: "Ins0:0", sourceId: "Mixer:0" },
    { destinationId: "Ins0:1", sourceId: "Mixer:1" },
  ]);

  // Single side connected on stereo bus -> custom destination
  const half = makeRouter({ "Ins0:0": "Mixer:0" });
  assert.equal(busDestinationSelection(half, 0, true).selected, "__custom__");

  // Fan-out on mono bus -> custom destination
  const fanOut = makeRouter({ "Ins0:0": "Mixer:0", "Ins0:2": "Mixer:0" });
  assert.equal(busDestinationSelection(fanOut, 0, false).selected, "__custom__");
  assert.deepEqual(busDestinationRouteUpdates(fanOut, 0, false, "Ins0:0"), [
    { destinationId: "Ins0:2", sourceId: null },
  ]);

  // Mono single destination
  const mono = makeRouter({ "Ins0:0": "Mixer:0" });
  assert.equal(busDestinationSelection(mono, 0, false).selected, "Ins0:0");
  assert.deepEqual(busDestinationRouteUpdates(mono, 0, false, "Ins0:1"), [
    { destinationId: "Ins0:1", sourceId: "Mixer:0" },
    { destinationId: "Ins0:0", sourceId: null },
  ]);
});
