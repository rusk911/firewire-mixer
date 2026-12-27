import assert from "node:assert/strict";
import fs from "node:fs";
import { test } from "node:test";
import { LABEL_COLORS, resolveLabelColor } from "../src/labelColors.ts";

function luminance(hex) {
  const channels = [1, 3, 5].map((index) => {
    const value = parseInt(hex.slice(index, index + 2), 16) / 255;
    return value <= 0.03928 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
}

function contrastRatio(a, b) {
  const la = luminance(a);
  const lb = luminance(b);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

test("label color palette defines 20 unique accessible colors matching Rust validation", () => {
  assert.equal(LABEL_COLORS.length, 20);
  const ids = new Set(LABEL_COLORS.map((entry) => entry.id));
  const backgrounds = new Set(LABEL_COLORS.map((entry) => entry.background.toLowerCase()));
  assert.equal(ids.size, 20);
  assert.equal(backgrounds.size, 20);

  for (const entry of LABEL_COLORS) {
    assert.match(entry.background, /^#[0-9a-f]{6}$/i);
    assert.match(entry.color, /^#[0-9a-f]{6}$/i);
    assert.ok(
      contrastRatio(entry.background, entry.color) >= 4.5,
      `${entry.id} contrast ratio is below 4.5:1`,
    );
    assert.deepEqual(resolveLabelColor(entry.id), entry);
  }

  assert.equal(resolveLabelColor(null), null);
  assert.equal(resolveLabelColor(undefined), null);
  assert.equal(resolveLabelColor("unknown"), null);

  const rustSource = fs.readFileSync(new URL("../src-tauri/src/label_colors.rs", import.meta.url), "utf8");
  const rustIds = [...rustSource.matchAll(/"([a-z]+)"/g)].map((match) => match[1]).slice(0, 20);
  assert.deepEqual(rustIds, LABEL_COLORS.map((entry) => entry.id));
});
