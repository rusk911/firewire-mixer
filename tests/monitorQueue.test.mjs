import { test } from "node:test";
import assert from "node:assert/strict";
import { MonitorQueue } from "../src/families/dice-eap/monitorQueue.ts";

function deferred() {
  let resolve;
  const promise = new Promise((done) => { resolve = done; });
  return { promise, resolve };
}

test("sends the first level immediately and coalesces intermediate levels", async () => {
  const first = deferred();
  const idle = deferred();
  const sent = [];
  const queue = new MonitorQueue(async (value) => {
    sent.push(value);
    if (value === 1) await first.promise;
  }, assert.fail, idle.resolve);
  queue.enqueue(1, "0");
  assert.deepEqual(sent, [1]);
  queue.enqueue(2, "0");
  queue.enqueue(3, "0");
  queue.enqueue(4, "0");
  assert.equal(queue.busy, true);
  first.resolve();
  await idle.promise;
  assert.deepEqual(sent, [1, 4]);
  assert.equal(queue.busy, false);
});

test("control commands and different channels preserve ordering", async () => {
  const first = deferred();
  const idle = deferred();
  const sent = [];
  const queue = new MonitorQueue(async (value) => {
    sent.push(value);
    if (value === "first") await first.promise;
  }, assert.fail, idle.resolve);
  queue.enqueue("first", "0");
  queue.enqueue("level before mute", "0");
  queue.enqueue("mute");
  queue.enqueue("level after mute", "0");
  queue.enqueue("other output", "1");
  first.resolve();
  await idle.promise;
  assert.deepEqual(sent, ["first", "level before mute", "mute", "level after mute", "other output"]);
});

test("reports errors and continues queued commands", async () => {
  const first = deferred();
  const idle = deferred();
  const sent = [];
  const errors = [];
  const queue = new MonitorQueue(async (value) => {
    sent.push(value);
    if (value === 1) { await first.promise; throw new Error("bus reset"); }
  }, (error) => errors.push(error.message), idle.resolve);
  queue.enqueue(1, "0");
  queue.enqueue(2, "0");
  first.resolve();
  await idle.promise;
  assert.deepEqual(errors, ["bus reset"]);
  assert.deepEqual(sent, [1, 2]);
});
