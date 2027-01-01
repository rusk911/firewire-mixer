import assert from "node:assert/strict";
import { test } from "node:test";
import {
  busLabel, createPreview, destinationLabel, setBusStereo, setChannelStereo, setMatrixGain, updateBus, updateChannel,
} from "../src/families/fixed-mixer/previewState.ts";

const ports = {
  sources: ["Input 1", "Input 2", "Playback 1", "Playback 2"],
  destinations: ["Out 1", "Out 2", "Out 3", "Out 4"],
};

test("preview starts silent with destination-named stereo tabs and fixed sources", () => {
  const state = createPreview(ports);
  assert.equal(busLabel(state, 0), "Out 1 / Out 2");
  assert.deepEqual(state.matrix.column_labels, ports.sources);
  assert.deepEqual(state.matrix.gains, Array.from({ length: 4 }, () => [null, null, null, null]));
  assert.equal(state.mixer.buses[0].stereo, true);
  assert.equal(state.mixer.buses[1].stereo, false);
  assert.equal(state.mixer.buses[2].stereo, true);
});

test("faders, pan and mute update only the selected bus matrix", () => {
  let state = createPreview(ports);
  state = updateChannel(state, 0, 0, { fader_db: 0, pan: -1 });
  assert.equal(state.matrix.gains[0][0], 0);
  assert.equal(state.matrix.gains[1][0], null);
  assert.equal(state.matrix.gains[2][0], null);
  state = updateChannel(state, 0, 0, { muted: true });
  assert.equal(state.matrix.gains[0][0], null);
  state = updateChannel(state, 0, 0, { muted: false, pan: 1 });
  assert.equal(state.matrix.gains[0][0], null);
  assert.equal(state.matrix.gains[1][0], 0);
});

test("stereo source links use balance and mono buses can pair with a right neighbor", () => {
  let state = createPreview(ports);
  state = updateChannel(state, 0, 0, { fader_db: 0, pan: 0 });
  state = setChannelStereo(state, 0, 0, true);
  assert.equal(state.matrix.gains[0][0], 0);
  assert.equal(state.matrix.gains[1][0], null);
  assert.equal(state.matrix.gains[0][1], null);
  assert.equal(state.matrix.gains[1][1], 0);
  state = setBusStereo(state, 0, false);
  state = setBusStereo(state, 2, false);
  state = setBusStereo(state, 1, true);
  assert.equal(state.mixer.buses[1].stereo, true);
  assert.equal(busLabel(state, 1), "Out 2 / Out 3");
  assert.equal(setBusStereo(state, 2, true), state);
});

test("matrix edits and label/color changes update preview state independently", () => {
  let state = createPreview(ports);
  state = setMatrixGain(state, 0, 0, 0);
  assert.equal(state.matrix.gains[0][0], 0);
  assert.equal(state.mixer.buses[0].channels[0].pan, -1);
  const matrix = state.matrix.gains;
  state = updateChannel(state, 0, 0, { label: "Vocal", label_color: "red" });
  state = updateBus(state, 0, { label: "Phones" });
  assert.deepEqual(state.matrix.gains, matrix);
  assert.equal(state.mixer.buses[0].channels[0].label, "Vocal");
  assert.equal(state.mixer.buses[0].channels[0].label_color, "red");
  assert.equal(busLabel(state, 0), "Phones");
  assert.equal(destinationLabel(state, 0), "Out 1 / Out 2");
  assert.equal(setMatrixGain(state, 4, 0, 0), state);
});

test("Fireface matrix values never exceed the hardware gain limit", () => {
  let state = createPreview(ports);
  state = updateChannel(state, 0, 0, { fader_db: 6, pan: -1 });
  state = updateBus(state, 0, { master_db: 6 });
  assert.equal(state.matrix.gains[0][0], 6);
  state = setMatrixGain(state, 0, 0, 12);
  assert.equal(state.matrix.gains[0][0], 6);
});
