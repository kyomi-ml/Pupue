import test from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { MouseRun } from "./lab-core.mjs";

// A fresh ES module per test keeps the bridge sequence, cached snapshots and
// event listener private, including on Node versions which treat .js as CJS.
const source = (
  await readFile(new URL("./bridge.js", import.meta.url), "utf8")
).replace("./locale.mjs", new URL("./locale.mjs", import.meta.url).href);
const moduleUrl =
  "data:text/javascript;base64," + Buffer.from(source).toString("base64");

async function setup(t, preview) {
  const messages = [];
  let receive;
  const webview = {
    addEventListener(name, listener) {
      assert.equal(name, "message");
      receive = listener;
    },
    postMessage(data) {
      messages.push(data);
    },
  };
  const oldWindow = globalThis.window;
  const oldDocument = globalThis.document;
  const toggles = [];
  const events = [];
  globalThis.window = { chrome: { webview }, preview, dispatchEvent: (e) => events.push(e.type) };
  globalThis.document = {
    documentElement: {
      classList: {
        toggle(...args) {
          toggles.push(args);
        },
      },
    },
  };
  t.after(() => {
    if (oldWindow === undefined) delete globalThis.window;
    else globalThis.window = oldWindow;
    if (oldDocument === undefined) delete globalThis.document;
    else globalThis.document = oldDocument;
  });
  const bridge = await import(moduleUrl + "#" + encodeURIComponent(t.name));
  return { ...bridge, messages, toggles, events, deliver: (data) => receive({ data }) };
}

test("the editor accepts only trigger fields from older schemas and snapshots", async (t) => {
  const { call, deliver, triggerGroups } = await setup(t);
  const keys = triggerGroups.flat();
  assert.equal(keys.length, 13);
  assert.equal(new Set(keys).size, keys.length);
  const values = { capture_fps: 60, aim_enabled: true, aim_recoil_mode: "offset" };
  const schema = Object.keys(values).map((key) => ({ key }));
  const current = { capture_fps: 60 };
  const init = call("init");
  deliver({ seq: 1, data: { values, schema, state: { values } } });
  const data = await init;
  assert.deepEqual(data.schema, [{ key: "capture_fps" }]);
  assert.deepEqual(data.values, current);
  assert.deepEqual(data.state.values, current);
  const reload = call("reload");
  deliver({ seq: 2, data: { values } });
  assert.deepEqual((await reload).values, current);
});

test("an older preview cannot restore removed fields through a preset", async (t) => {
  const values = { zone_height: 5, aim_enabled: true, aim_recoil_enabled: true };
  const schema = Object.keys(values).map((key) => ({ key }));
  const { call } = await setup(t, { values, schema, presets: { Legacy: values } });
  const init = await call("init");
  assert.deepEqual(init.schema, [{ key: "zone_height" }]);
  assert.deepEqual(init.values, { zone_height: 5 });
  assert.deepEqual((await call("presetRead", { name: "Legacy" })).edits, { zone_height: 5 });
});

test("init supplies the epoch for all calls and stale state replies cannot regress it", async (t) => {
  const { call, deliver, messages } = await setup(t);
  const init = call("init");
  assert.deepEqual(messages[0], {
    seq: 1,
    action: "init",
    connection: undefined,
  });
  const first = { connection: 1, revision: 9, connected: true, paused: false };
  deliver({
    seq: 1,
    data: { version: "6.0.0", schema: [], values: {}, state: first },
  });
  assert.deepEqual((await init).state, first);
  const pending = call("state");
  const original = { capture_fps: 120 };
  const save = call("save", { original, edits: { capture_fps: 60 } });
  assert.deepEqual(messages[2].original, original);
  assert.equal(messages[1].connection, 1);
  assert.equal(messages[2].connection, 1);
  const latest = { ...first, connection: 2, revision: 10, paused: true };
  deliver({
    seq: 3,
    data: { values: { capture_fps: 60 }, applied: { state: latest } },
  });
  assert.deepEqual((await save).applied.state, latest);
  deliver({ seq: 2, data: first });
  assert.deepEqual(await pending, latest);
  const state = call("state");
  assert.equal(messages[3].connection, 2);
  deliver({ seq: 4, data: { ...first, revision: 10 } });
  assert.deepEqual(await state, latest);
  const retry = call("init");
  deliver({ seq: 5, data: { state: first } });
  assert.deepEqual((await retry).state, latest);
});

test("unsolicited events, duplicate replies and errors do not resolve another request", async (t) => {
  const { call, frame, messages, deliver, toggles, events } = await setup(t);
  const run = new MouseRun(10000);
  run.button(10, 4, true);
  const reports = [run.snapshot(55, true)];
  const read = call("labLoad");
  const save = call("labSave", { reports, expected: [] });
  assert.deepEqual(messages[1], {
    action: "labSave",
    reports,
    expected: [],
    seq: 2,
    connection: undefined,
  });
  deliver({ seq: 2, fullscreen: true });
  deliver({ seq: 2, labDisplayClosed: true });
  assert.deepEqual(events, ["silune-lab-close"]);
  assert.deepEqual(toggles, [["fullscreen", true]]);
  deliver({ seq: 999, data: { connection: 47, revision: 5 } });
  deliver({ seq: 2, data: { saved: 1 } });
  deliver({ seq: 2, error: "duplicate" });
  deliver({ seq: 1, data: reports });
  assert.deepEqual(await save, { saved: 1 });
  assert.deepEqual(await read, reports);
  const failure = call("labLoad");
  assert.equal(messages[2].connection, undefined);
  deliver({ seq: 3, error: "read failed" });
  await assert.rejects(failure, /read failed/);
  frame("resize", 8);
  frame("minimize");
  assert.deepEqual(messages.slice(3), [
    { window: "resize", edge: 8 },
    { window: "minimize", edge: undefined },
  ]);
});

test("offline snapshots and probes never produce a live connection epoch", async (t) => {
  const { call, messages, deliver } = await setup(t);
  const state = {
    standalone: true,
    checked: false,
    connected: false,
    trigger: false,
    paused: true,
    lastProbe: null,
  };
  const offline = call("init");
  deliver({ seq: 1, data: { state } });
  assert.deepEqual((await offline).state, state);
  const probe = call("probe");
  const result = {
    ok: true,
    atMs: 90,
    firmware: 8,
    protocol: 5,
    mouse: true,
    error: null,
  };
  const updated = { ...state, checked: true, lastProbe: result };
  deliver({ seq: 2, data: { ...result, state: updated } });
  assert.equal((await probe).state.connected, false);
  const current = call("state");
  assert.equal(messages[2].connection, undefined);
  deliver({ seq: 3, data: updated });
  assert.deepEqual(await current, updated);
});

test("preview init, editor and Lab use memory and send no host requests", async (t) => {
  const preview = { version: "6.0.0", schema: [], values: { capture_fps: 60 } };
  const { call, messages } = await setup(t, preview);
  const data = await call("init");
  assert.deepEqual(data.values, preview.values);
  assert.equal(data.state.connected, true);
  assert.equal(
    (await call("save", { original: data.values, edits: { capture_fps: 120 } })).values.capture_fps,
    120,
  );
  assert.equal((await call("init")).values.capture_fps, 120);
  const record = { base: { capture_fps: 60 }, edits: { capture_fps: 120 } };
  await call("workspaceSave", { key: "draft", record });
  assert.deepEqual(await call("workspaceLoad", { key: "draft" }), record);
  assert.deepEqual(await call("devices"), { mice: [], monitors: [] });
  const run = new MouseRun();
  run.move(10, 0.2, 0.3);
  const reports = [run.snapshot(12, true)];
  assert.deepEqual(await call("labLoad"), []);
  assert.deepEqual(await call("labSave", { reports }), { saved: 1 });
  assert.deepEqual(await call("labLoad"), reports);
  await assert.rejects(call("updates"));
  assert.deepEqual(messages, []);
});
