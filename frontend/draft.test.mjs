import test from "node:test";
import assert from "node:assert/strict";
import { rebaseHistory, reconcileDraft } from "./draft.mjs";

test("idle reload preserves undo/redo only for unchanged fields, in order", () => {
  const initial = { monitor: 1, width: 5, rgb: [1, 2, 3], old: true };
  const next = { monitor: 2, width: 5, rgb: [4, 5, 6], added: false };
  const history = [
    { ...initial, width: 7 },
    { ...initial, width: 6, monitor: 3 },
    { ...initial, width: 6 },
    { ...initial, rgb: [0, 0, 0] },
  ];
  const rebased = rebaseHistory(history, initial, next);
  assert.deepEqual(rebased, [{ ...next, width: 7 }, { ...next, width: 6 }]);
  assert.deepEqual(rebaseHistory(rebased, next, { ...next, width: 8 }), []);
  assert.equal(history[1].monitor, 3);
});

test("the pending draft survives a slow save and external changes", () => {
  const submitted = { tolerance: 69, rgb: [250, 100, 250], display: 1 };
  const disk = { tolerance: 69, rgb: [40, 50, 60], display: 2 };
  const latest = { ...submitted, tolerance: 70, rgb: [250, 100, 250] };
  const merged = reconcileDraft(disk, submitted, latest);
  assert.deepEqual(merged, { tolerance: 70, rgb: [40, 50, 60], display: 2 });
  assert.equal(disk.tolerance, 69);
  assert.equal(reconcileDraft(disk, submitted, submitted), disk);
});
test("a later colour edit coexists with a change to trigger activation", () => {
  const submitted = { always_enabled: false, color: [1, 2, 3] };
  const disk = { ...submitted, always_enabled: true };
  const latest = { ...submitted, color: [5, 6, 7] };
  assert.deepEqual(reconcileDraft(disk, submitted, latest), {
    always_enabled: true,
    color: [5, 6, 7],
  });
});

import {
  draftRecord,
  recover,
  selectedChanges,
  updateLibrary,
} from "./draft.mjs";
test("recovering an old draft saves only supported trigger edits", () => {
  const record = {
    base: { zone_width: 5, aim_enabled: false, aim_recoil_mode: "offset" },
    edits: { zone_width: 6, aim_enabled: true, aim_recoil_mode: "move" },
  };
  const current = { zone_width: 5 };
  const result = recover(record, current);
  assert.deepEqual(result, { edits: { zone_width: 6 }, conflicts: [] });
  assert.deepEqual(draftRecord(current, { ...current, ...result.edits }), {
    base: current, edits: { zone_width: 6 },
  });
  assert.deepEqual(recover(record, { capture_fps: 60 }), { edits: {}, conflicts: [] });
});
test("draft recovery skips resolved fields and detects external edits", () => {
  const base = { a: 1, b: 2, c: 3, d: [1, 2] },
    edits = { a: 2, b: 4, c: 5 };
  const record = draftRecord(base, { ...edits, d: [1, 2], unrelated: 42 });
  assert.deepEqual(record, { base: { a: 1, b: 2, c: 3 }, edits });
  assert.deepEqual(recover(record, { ...base, b: 6, c: 5 }), {
    edits: { a: 2 },
    conflicts: ["b"],
  });
  assert.equal(draftRecord(base, base), null);
  assert.deepEqual(recover(null, base), { edits: {}, conflicts: [] });
  assert.deepEqual(
    selectedChanges({ a: 2, b: 3, missing: 1 }, { a: 2, b: 1 }),
    [{ key: "b", before: 1, after: 3 }],
  );
});
test("notes survive rename and duplication, deleted sets do not reappear", () => {
  const A = { name: "A", tags: "b", starred: true };
  const B = { ...A, name: "B" };
  for (const [op, names, expected] of [
    ["presetRename", ["B"], [B]],
    ["presetDuplicate", ["A", "B"], [A, B]],
    ["presetDelete", [], []],
  ]) {
    assert.deepEqual(
      updateLibrary([A], names, op, { name: "A", newName: "B" }),
      expected,
    );
  }
});
