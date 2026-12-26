import test from "node:test";
import assert from "node:assert/strict";
import { reconcileDraft } from "./draft.mjs";

test("the pending draft survives a slow save and external changes", () => {
  const submitted = { tolerance: 69, rgb: [250, 100, 250], display: 1 };
  const disk = { tolerance: 69, rgb: [40, 50, 60], display: 2 };
  const latest = { ...submitted, tolerance: 70, rgb: [250, 100, 250] };
  const merged = reconcileDraft(disk, submitted, latest);
  assert.deepEqual(merged, { tolerance: 70, rgb: [40, 50, 60], display: 2 });
  assert.equal(disk.tolerance, 69);
  assert.equal(reconcileDraft(disk, submitted, submitted), disk);
});
test("a later colour edit coexists with an acknowledged quick switch", () => {
  const submitted = { enabled: false, rgb: [1, 2, 3] };
  const disk = { ...submitted, enabled: true };
  const latest = { ...submitted, rgb: [5, 6, 7] };
  assert.deepEqual(reconcileDraft(disk, submitted, latest), {
    enabled: true,
    rgb: [5, 6, 7],
  });
});

import {
  draftRecord,
  recover,
  selectedChanges,
  updateLibrary,
} from "./draft.mjs";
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
