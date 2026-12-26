import test from "node:test";
import assert from "node:assert/strict";
import * as T from "three";
import { lion, LION } from "./ulx.mjs";

test("the built Lion mesh fits its envelope in mm, including wheel, feet and keys", () => {
  const group = new T.Group();
  const { buttons, wheel } = lion(group);
  const bounds = new T.Box3().setFromObject(group, true);
  const size = bounds.getSize(new T.Vector3());
  for (const [axis, value] of [
    ["x", LION.length],
    ["y", LION.height],
    ["z", LION.width],
  ]) {
    assert.ok(Math.abs(size[axis] - value) < 0.05, axis + " " + size[axis]);
  }
  assert.ok(Math.abs(bounds.min.y) < 0.01);
  assert.equal(buttons.length, 5);
  assert.equal(buttons[1], wheel);
  group.traverse((mesh) => {
    if (!mesh.geometry) return;
    for (const attr of ["position", "normal"])
      assert.ok(mesh.geometry.attributes[attr].array.every(Number.isFinite));
    mesh.geometry.dispose();
    mesh.material.dispose();
  });
});
