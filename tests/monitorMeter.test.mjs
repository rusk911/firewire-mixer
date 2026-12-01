import { test } from "node:test";
import assert from "node:assert/strict";
import { monitorMeterDb, monitorMeterPercent } from "../src/families/dice-eap/monitorMeter.ts";

const channel = { level: 127, enabled: true, muted: false, dim: false, group_mute: false };

test("post-fader meter applies the estimated linear amplitude", () => {
  assert.equal(monitorMeterDb(-12, channel, false), -12);
  assert.ok(Math.abs(monitorMeterDb(-12, { ...channel, level: 64 }, false) - (-12 + 20 * Math.log10(64 / 127))) < 1e-10);
  assert.equal(monitorMeterDb(-12, { ...channel, level: 0 }, false), null);
  assert.equal(monitorMeterDb(null, channel, false), null);
  assert.equal(monitorMeterPercent(null), 0);
  assert.equal(monitorMeterPercent(-60), 0);
  assert.equal(monitorMeterPercent(0), 100);
});

test("dim applies the same rounded relative level as the device write", () => {
  const actual = monitorMeterDb(-6, { ...channel, level: 64, dim: true }, false);
  assert.ok(Math.abs(actual - (-6 + 20 * Math.log10(51 / 127))) < 1e-10);
  assert.equal(monitorMeterDb(-6, { ...channel, level: 1, dim: true }, false), -6 + 20 * Math.log10(1 / 127));
});

test("mute assignments and disabled outputs", () => {
  assert.equal(monitorMeterDb(-12, { ...channel, muted: true }, false), null);
  assert.equal(monitorMeterDb(-12, { ...channel, group_mute: true }, true), null);
  assert.equal(monitorMeterDb(-12, channel, true), -12);
  assert.equal(monitorMeterDb(-12, { ...channel, enabled: false, level: 0, dim: true, muted: true, group_mute: true }, true), -12);
});

test("stereo channels are calculated independently", () => {
  const left = monitorMeterDb(-10, { ...channel, level: 127 }, false);
  const right = monitorMeterDb(-10, { ...channel, level: 32 }, false);
  assert.equal(left, -10);
  assert.ok(right < left);
});
