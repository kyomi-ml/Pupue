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
