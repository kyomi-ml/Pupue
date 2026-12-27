import assert from "node:assert/strict";
import test from "node:test";
import pixelCopy from "./locales/pixel.json" with { type: "json" };
import {
  MAX_HISTORY,
  MouseRun,
  comparison,
  hasInput,
  motionProfile,
  quality,
  repeats,
  sampleCount,
  serialize,
  validateHistory,
  validReport,
} from "./lab-core.mjs";
import { imagePdf, setupText } from "./lab-export.mjs";

test("native prompts and pixel reports share complete language catalogs", () => {
  assert.deepEqual(Object.keys(pixelCopy).sort(), ["de", "en", "es", "fr", "ja", "ko", "pt", "ru", "tr", "zh"]);
  const keys = Object.keys(pixelCopy.ru).sort();
  for (const [language, catalog] of Object.entries(pixelCopy)) {
    assert.deepEqual(Object.keys(catalog).sort(), keys, language);
    for (const value of Object.values(catalog)) assert.ok(value.trim(), language);
    for (const key of ["ready", "hold", "release"]) assert.match(catalog[key], /XButton 2/, language);
  }
});
import { labLocales, labMessages } from "./lab-i18n.mjs";

test("each Lab catalog provides all labels and ordered chart dimensions", () => {
  for (const [lang, catalog] of Object.entries(labLocales)) {
    assert.deepEqual(
      Object.keys(catalog).sort(),
      Object.keys(labLocales.en).sort(),
    );
    for (const [key, reference] of Object.entries(labLocales.en)) {
      const localized = catalog[key];
      assert.equal(
        Array.isArray(localized),
        Array.isArray(reference),
        lang + " " + key,
      );
      if (Array.isArray(reference))
        assert.equal(localized.length, reference.length);
      for (const text of [localized].flat())
        assert.ok(text.trim(), lang + " " + key);
    }
    assert.equal(labMessages(lang).locale, catalog.locale);
    assert.doesNotThrow(() => new Intl.DateTimeFormat(catalog.locale));
  }
  assert.equal(labMessages("constructor").locale, labLocales.en.locale);
  assert.equal(labMessages("unknown").locale, labLocales.en.locale);
});

test("empty, stationary, and same-time samples do not imply a measured rate", () => {
  const run = new MouseRun();
  assert.equal(hasInput(run.snapshot(0)), false);
  run.move(10, 0.2, 0.4);
  run.move(10, 0.3, 0.4);
  run.move(8, 0.3, 0.4);
  const r = run.snapshot(12, true);
  assert.equal(r.hz, null);
  assert.equal(r.tied, 2);
  assert.deepEqual(r.intervals, [null, null, null, null]);
  assert.ok(validReport(r));
});

test("nearest ranks, exact bin boundaries and inactivity exclusion", () => {
  const run = new MouseRun();
  for (const t of [0, 1, 3, 7, 15, 31, 81, 132]) run.move(t, 0.5, 0.2);
  const r = run.snapshot(140, true);
  assert.deepEqual(r.bins, [1, 1, 1, 1, 1, 1, 1]);
  assert.deepEqual(r.intervals, [4, 50, 50, 50]);
  assert.equal(r.gaps, 1);
  assert.equal(r.hz, 74.1);
  run.leave(145);
  run.move(152, 0.9, 0.8);
  assert.equal(run.snapshot(153).hz, r.hz);
});

test("X buttons, repeats, simultaneous holds, rapid pairs and wheel axes", () => {
  const run = new MouseRun();
  run.button(100, 4, true);
  run.button(110, 4, true);
  run.button(150, 3, true);
  run.button(160, 4, false);
  run.button(350, 4, true);
  run.button(400, 6, true);
  run.button(410, 0, false);
  run.scroll(-8, 24);
  run.scroll(5, -12);
  run.scroll(0, -1);
  const snapshot = run.snapshot(500);
  assert.deepEqual(snapshot.buttons[4], [2, 1, 210, 150]);
  assert.deepEqual(snapshot.buttons[3], [1, 0, 350, 350]);
  run.leave(550);
  const r = run.snapshot(800, true);
  assert.deepEqual(r.buttons[4], [2, 1, 260, 200]);
  assert.deepEqual(r.buttons[3], [1, 0, 400, 400]);
  assert.deepEqual(r.wheel, [2, 1, 1, 1]);
  assert.equal(r.buttons.length, 5);
  assert.ok(hasInput(r));
});

test("a 60 s test at 8k synthetic events/s has bounded trace and storage", () => {
  const run = new MouseRun();
  run.move(-1, 0.2, 0.5);
  run.move(1, NaN, 0);
  for (let i = 0; i <= 60_000 * 8; i++) run.move(i / 8, i % 2, i - 250);
  const r = run.snapshot(60_000, true);
  assert.equal(r.hz, 8000);
  assert.equal(r.moves, 480_001);
  assert.deepEqual(r.intervals, [0.125, 0.125, 0.125, 0.125]);
  assert.ok(r.trace.length <= 240);
  assert.ok(validReport(r));
  const history = Array.from({ length: MAX_HISTORY }, (_, i) => ({
    ...r,
    created: r.created + i,
  }));
  assert.ok(
    Buffer.byteLength(JSON.stringify(validateHistory(history))) < 100_000,
  );
  assert.throws(() => validateHistory([...history, { ...r, created: 1 }]));
});

test("privacy whitelist, shape and bounds of reports survive JSON storage", () => {
  const run = new MouseRun();
  run.move(15, 0.12, 0.68);
  run.move(16, 0.43, 0.28);
  const r = run.snapshot(23, true);
  assert.deepEqual(validateHistory(JSON.parse(JSON.stringify([r]))), [r]);
  assert.throws(() => validateHistory([r, r]));
  for (const invalid of [
    { name: "test" },
    { trace: [[4, -1, 50]] },
    { trace: [[24, 1, 1]] },
    {
      trace: [
        [10, 1, 1],
        [9, 1, 1],
      ],
    },
    { duration: 60_001 },
    { hz: Infinity },
    { gaps: 5 },
    { buttons: [[1, 2, 3, 4]] },
    { wheel: [1, 2, 3, "x"] },
    { intervals: [null, 0, 1, 2] },
  ]) {
    assert.equal(validReport({ ...r, ...invalid }), false);
    assert.throws(() => serialize([{ ...r, ...invalid }], "json"));
  }
});

test("public JSON and CSV keep zero versus unavailable and redact timestamps and trace", () => {
  const run = new MouseRun(1890000000000);
  run.button(0, 4, true);
  const a = run.snapshot(1000, true);
  run.move(1200, 0.34, 0.24);
  run.move(1202, 0.41, 0.47);
  const b = run.snapshot(1300, true);
  const json = serialize([a, b], "json");
  const { rows } = JSON.parse(json);
  assert.equal(rows[0].active_events_per_second, null);
  assert.equal(rows[0].x2_held_ms, 1000);
  assert.equal(rows[1].active_events_per_second, 500);
  const csv = serialize([a, b], "csv");
  const lines = csv.trimEnd().split("\r\n");
  assert.equal(lines.length, 3);
  assert.ok(
    lines.every((l) => l.split(",").length === Object.keys(rows[0]).length),
  );
  for (const data of [csv, json])
    assert.doesNotMatch(data, /1890000000000|trace|created/);
});

test("PDF byte positions and startxref are correct for binary JPEG data", async () => {
  const blob = imagePdf(
    new Uint8Array([0xff, 0xd8, 0x00, 0xfe, 0xff, 0xd9]),
    1600,
    1080,
  );
  const pdf = Buffer.from(await blob.arrayBuffer()).toString("latin1");
  const offset = Number(pdf.match(/startxref\n(\d+)/)[1]);
  assert.equal(pdf.slice(offset, offset + 4), "xref");
  const refs = pdf.slice(offset).split("\n").slice(3, 8);
  refs.forEach((v, i) => {
    const pos = Number(v.substring(0, 10));
    assert.equal(pdf.slice(pos, pos + 7), i + 1 + " 0 obj");
  });
});

test("movement speed and acceleration use normalized deltas and skip pauses", () => {
  assert.deepEqual(
    motionProfile([
      [0, 0, 0],
      [100, 100, 0],
      [200, 200, 0],
      [300, 100, 0],
      [1000, 0, 0],
      [1100, 0, 100],
      [1100, 0, 100],
    ]),
    [
      [100, 1, null],
      [200, 1, 0],
      [300, 1, 20],
      [1100, 1, null],
    ],
  );
});

function measured(overrides = {}) {
  const run = new MouseRun(1890000000000);
  for (let t = 0; t <= 15000; t += 10) run.move(t, t / 15000, 0.1);
  return run.snapshot(15000, true, {
    slot: 1, target: 15000, screen: [3840, 2160], viewport: [1200, 800],
    scale: 150, zoom: 84, full: false, ended: "timeout", ...overrides,
  });
}

test("sample quality and comparison use active time, event count, duration and setup", () => {
  const a = measured();
  const b = measured({ slot: 2 });
  assert.equal(quality(a), 4);
  assert.equal(sampleCount(a), 1500);
  assert.deepEqual(comparison(a, b), { changed: ["slot"], comparable: true });
  for (const [field, value] of Object.entries({
    target: 30000, scale: 125, zoom: 90, full: true, screen: [1920, 1080], viewport: [1300, 800],
  })) {
    const report = measured({ [field]: value, ...(field === "target" && { ended: "focus" }) });
    assert.ok(validReport(report));
    assert.deepEqual(comparison(a, report), { changed: [field], comparable: false });
  }
  const short = measured({ ended: "changed" });
  assert.equal(quality(short), 2);
  assert.equal(comparison(a, short).comparable, false);
  assert.equal(comparison(a, { ...b, moves: a.moves * 2 + 1 }).comparable, false);
  assert.equal(quality({ ...a, tied: 151 }), 3);
  assert.equal(quality({ ...a, conditions: { ...a.conditions, activeMs: 3749 } }), 3);
  const legacy = new MouseRun().snapshot(1000, true);
  assert.equal(quality(legacy), 0);
  assert.equal(comparison(legacy, b).comparable, false);
  assert.equal(quality(new MouseRun().snapshot(15000, true, a.conditions)), 1);
});

test("only distinct presses following release are counted at the 40 ms boundary", () => {
  const run = new MouseRun();
  for (const t of [0, 40, 81]) {
    run.button(t, 3, true);
    run.button(t + 10, 3, true);
    run.button(t + 20, 3, false);
  }
  run.leave(102);
  run.button(103, 3, true);
  const r = run.snapshot(15000, true, measured().conditions);
  assert.ok(validReport(r));
  assert.equal(repeats(r), 1);
  assert.deepEqual(r.conditions.repeats, [0, 0, 0, 1, 0]);
  assert.equal(r.buttons[3][1], 2);
  assert.equal(JSON.parse(serialize([r], "json")).rows[0].x1_pairs_40_ms, 1);
});

test("setup is validated at storage and export boundaries, private mode omits identifiers", () => {
  const r = measured();
  const en = labMessages("en");
  assert.match(setupText(r, en, true), /3840×2160 px/);
  for (const invalid of [
    { slot: 0 }, { target: 13000 }, { scale: 0 }, { zoom: 1400 },
    { screen: [null, 1080] }, { viewport: [-1, 0] }, { ended: "path" },
    { full: 1 }, { activeMs: 16000 }, { serial: "private" }, { repeats: [1, 0, 0, 0, 0] },
  ]) {
    const value = { ...r, conditions: { ...r.conditions, ...invalid } };
    assert.throws(() => validateHistory([value]));
    assert.throws(() => serialize([value], "csv", false));
  }
  for (const format of ["json", "csv"]) {
    assert.doesNotMatch(serialize([r], format), /started_unix|mouse_slot|display_width|viewport|1890000000000|trace/);
    const local = serialize([r], format, false);
    assert.match(local, /1890000000000/);
    assert.match(local, /3840/);
    assert.doesNotMatch(local, /trace/);
  }
});

test("largest timestamp and trace shapes fit a 128 KiB labSave bridge message twice", () => {
  const r = measured();
  const reports = Array.from({ length: 12 }, (_, i) => ({
    ...r, created: 8640000000000000 - i, duration: 60000,
    conditions: { ...r.conditions, target: 60000, repeats: Array(5).fill(1000000) },
    trace: Array(240).fill([60000, 1000, 1000]),
    buttons: Array(5).fill([1000000, 1000000, 60000, 60000]),
    moves: 1000000, tied: 1000000, gaps: 1000000, bins: Array(7).fill(1000000),
    wheel: Array(4).fill(1000000),
  }));
  validateHistory(reports);
  const message = { seq: 1, connection: 1, action: "labSave", reports, expected: reports };
  assert.ok(Buffer.byteLength(JSON.stringify(message)) < 128 * 1024);
});
