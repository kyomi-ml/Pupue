import test from "node:test";
import assert from "node:assert/strict";
import {
  measure,
  summarizeFrames,
  summarizeProcess,
  WINDOW_MS,
} from "./performance-core.mjs";

const first = {
  atMs: 105,
  cpuMs: 35,
  processors: 4,
  workingMiB: 52,
  privateMiB: 48,
};
const last = {
  ...first,
  atMs: first.atMs + WINDOW_MS,
  cpuMs: first.cpuMs + WINDOW_MS,
  workingMiB: 56,
  privateMiB: 50,
};

test("frame percentiles use nearest ranks and count only strictly long intervals", () => {
  assert.equal(summarizeFrames([0, -1, NaN, Infinity, 12]), null);
  const values = [...Array(17).fill(8), 16, 33.3, 100];
  assert.deepEqual(summarizeFrames(values), {
    count: 20,
    p50: 8,
    p95: 33.3,
    max: 100,
    long: 1,
  });
});

test("CPU is normalized to available cores and memory is the final sample", () => {
  assert.deepEqual(summarizeProcess(first, last), {
    cpu: 25,
    workingMiB: 56,
    privateMiB: 50,
  });
  assert.equal(summarizeProcess(first, { ...last, cpuMs: 35 }).cpu, 0);
  for (const x of [
    null,
    { ...first, cpuMs: null },
    { ...first, cpuMs: 9999 },
    { ...first, processors: 2 },
    { ...first, atMs: last.atMs },
    { ...first, atMs: -2000 },
  ]) {
    assert.equal(summarizeProcess(x, last).cpu, null);
  }
  assert.equal(summarizeProcess(first, null), null);
  assert.equal(summarizeProcess(first, { ...last, workingMiB: NaN }), null);
});

function clock() {
  let frame = null,
    deadline = null;
  return {
    requestAnimationFrame(fn) {
      assert.equal(frame, null);
      frame = fn;
      return 1;
    },
    cancelAnimationFrame() {
      frame = null;
    },
    setTimeout(fn) {
      deadline = fn;
      return 2;
    },
    clearTimeout() {
      deadline = null;
    },
    tick(t) {
      const callback = frame;
      frame = null;
      callback(t);
    },
    expire() {
      deadline();
    },
    idle() {
      assert.equal(frame, null);
      assert.equal(deadline, null);
    },
  };
}
const flush = () => new Promise((resolve) => setImmediate(resolve));

test("one measurement obtains exactly two counters and releases all callbacks", async () => {
  const scheduler = clock(),
    controller = new AbortController();
  const snapshots = [first, last];
  const result = measure({
    clock: scheduler,
    signal: controller.signal,
    sample: () => snapshots.shift(),
  });
  await flush();
  for (let t = 0; t <= WINDOW_MS; t += 10) scheduler.tick(t);
  const out = await result;
  assert.deepEqual(out.frames, { count: 300, p50: 10, p95: 10, max: 10, long: 0 });
  assert.equal(out.host.cpu, 25);
  assert.equal(snapshots.length, 0);
  scheduler.idle();
});

test("the frame test remains useful when native counters are unavailable", async () => {
  const scheduler = clock(),
    controller = new AbortController();
  const result = measure({
    clock: scheduler,
    signal: controller.signal,
    sample: () => Promise.reject(Error("offline")),
  });
  await flush();
  for (let t = 0; t <= WINDOW_MS; t += 20) scheduler.tick(t);
  const out = await result;
  assert.equal(out.frames.count, 150);
  assert.equal(out.host, null);
  scheduler.idle();
});

test("input timing counts trusted presses, ignores repeats and releases listeners", async () => {
  for (const abort of [true, false]) {
    const scheduler = clock(), controller = new AbortController();
    const events = new Map();
    scheduler.addEventListener = (name, fn) => events.set(name, fn);
    scheduler.removeEventListener = (name) => events.delete(name);
    scheduler.performance = { now: () => 110 };
    const result = measure({ clock: scheduler, signal: controller.signal, sample: () => null });
    await flush();
    scheduler.tick(0);
    events.get("pointerdown")({ isTrusted: true, timeStamp: 85 });
    events.get("keydown")({ isTrusted: true, timeStamp: 97 });
    events.get("keydown")({ isTrusted: true, repeat: true, timeStamp: 0 });
    events.get("keydown")({ isTrusted: false, timeStamp: 1 });
    scheduler.tick(100);
    if (abort) controller.abort();
    else scheduler.tick(WINDOW_MS);
    const output = await result;
    if (abort) assert.equal(output, null);
    else assert.deepEqual(output.input, { count: 2, p95: 25, max: 25 });
    assert.equal(events.size, 0);
    scheduler.idle();
  }
});

test("closing before the first reply, cancellation and timeouts never continue sampling", async () => {
  for (const mode of ["early", "middle", "timeout"]) {
    const scheduler = clock(),
      controller = new AbortController();
    let calls = 0;
    const result = measure({
      clock: scheduler,
      signal: controller.signal,
      sample: () => {
        calls++;
        return first;
      },
    });
    if (mode !== "early") {
      await flush();
      scheduler.tick(0);
    }
    if (mode === "timeout") scheduler.expire();
    else controller.abort();
    assert.equal(await result, null);
    await flush();
    scheduler.idle();
    assert.equal(calls, 1);
  }
});
