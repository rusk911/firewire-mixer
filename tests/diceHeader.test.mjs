import assert from "node:assert/strict";
import { after, test } from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { createServer } from "vite";

const server = await createServer({ server: { middlewareMode: true }, appType: "custom" });
after(() => server.close());
const { DiceHeader } = await server.ssrLoadModule("/src/families/dice-eap/DiceHeader.tsx");

const device = { node_path: "/dev/fw1", name: "Test device" };
const state = {
  nickname: "Studio",
  clock_source: "internal",
  clock_sources: [{ value: "internal", label: "Internal" }],
  sample_rate: 48000,
  sample_rates: [48000],
  clock_locked: true,
  stream_active: false,
};

function render(streamActive, statusUnavailable = false) {
  return renderToStaticMarkup(React.createElement(DiceHeader, {
    device,
    state: { ...state, stream_active: streamActive },
    statusUnavailable,
    onNicknameSave: async () => {},
    onClockSourceSelect: () => {},
    onSampleRateSelect: () => {},
  }));
}

for (const [label, streaming, unavailable, disabled] of [
  ["inactive", false, false, false],
  ["streaming", true, false, true],
  ["status unavailable", false, true, true],
]) {
  test(`clock controls are ${disabled ? "read-only" : "editable"} when ${label}`, () => {
    const markup = render(streaming, unavailable);
    const selects = [...markup.matchAll(/<select\b[^>]*>/g)].map((match) => match[0]);
    assert.equal(selects.length, 2);
    for (const select of selects) {
      assert.equal(/\bdisabled(?:=|[ >])/.test(select), disabled);
    }
    assert.match(markup, /Internal/);
    assert.match(markup, /48 kHz/);
    assert.doesNotMatch(markup.match(/<input\b[^>]*>/)[0], /\bdisabled/);
    if (disabled) assert.match(selects[0], /title="/);
  });
}
