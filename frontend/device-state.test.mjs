import { test } from "node:test";
import assert from "node:assert/strict";
import { describeDevice as status } from "./device-state.mjs";
const offline = { standalone: true, checked: false };
test("the trigger preference never overrides an unarmed controller", () => {
  const idle = { checked: true, connected: true, armed: false, trigger: true };
  assert.equal(status(idle).kind, "observing");
  assert.equal(status({ ...idle, observation: "timeout" }).kind, "observing");
  assert.equal(status({ ...idle, paused: true }).kind, "paused");
  assert.equal(status({ ...idle, connected: false }).kind, "offline");
  assert.equal(status({ ...idle, stop: false }).kind, "danger");
  assert.equal(status({ ...idle, armed: true }).kind, "live");
});
const probed = { ...offline, checked: true, lastProbe: { ok: true, atMs: 100, firmware: 8, protocol: 5 } };
test("one-shot status is useful but cannot imply a live connection", () => {
  assert.equal(status(offline).kind, "idle");
  assert.equal(status(probed, 300).kind, "verified");
  assert.equal(status(probed, 300).firmware, 8);
  assert.equal(status({...offline, lastProbe: {atMs:300,ok:false}}, 300).kind, "offline");
});
test("stale or future probe does not claim current firmware", () => {
  for (const t of [50, 60_101]) {
    assert.equal(status(probed, t).kind, "stale");
    assert.equal(status(probed, t).firmware, undefined);
  }
});
test("STOP failure outranks connection or pause state", () => {
  const s = { checked:true, connected:true, paused:true };
  assert.equal(status(s).kind, "paused");
  assert.equal(status({...s, paused:false}).kind, "live");
  assert.equal(status({...s, connected:false, stop:false}).kind, "danger");
});
