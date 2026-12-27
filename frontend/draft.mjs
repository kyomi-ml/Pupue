// Keep edits made after Apply, including an explicit return to the old value.
// Use the acknowledged profile for unchanged fields and for disk resolutions.
export function reconcileDraft(saved, submitted, latest) {
  if (latest === submitted) return saved;
  const result = { ...saved };
  for (const [key, value] of Object.entries(latest)) {
    if (JSON.stringify(value) !== JSON.stringify(submitted[key]))
      result[key] = value;
  }
  return result;
}

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

// On an idle reload, undo/redo may still contain snapshots from another
// revision. Keep steps only for fields untouched by the external writer.
export function rebaseHistory(stack, previous, current) {
  const keys = Object.keys(current).filter((k) => same(previous[k], current[k]));
  const result = [];
  let last = current;
  for (let i = stack.length - 1; i >= 0; i--) {
    const snapshot = { ...current };
    for (const key of keys)
      if (Object.hasOwn(stack[i], key)) snapshot[key] = stack[i][key];
    if (!same(last, snapshot)) {
      result.push(snapshot);
      last = snapshot;
    }
  }
  return result.reverse();
}

export function draftRecord(base, current) {
  const origin = {},
    edits = {};
  for (const [key, value] of Object.entries(current)) {
    if (Object.hasOwn(base, key) && !same(value, base[key])) {
      origin[key] = base[key];
      edits[key] = value;
    }
  }
  return Object.keys(edits).length ? { base: origin, edits } : null;
}
export function recover(record, current) {
  const edits = {},
    conflicts = [];
  for (const [k, v] of Object.entries(record?.edits ?? {})) {
    if (!Object.hasOwn(current, k) || same(current[k], v)) continue;
    if (same(current[k], record.base[k])) edits[k] = v;
    else conflicts.push(k);
  }
  return { edits, conflicts };
}
export function selectedChanges(edits, current) {
  return Object.entries(edits)
    .filter(([k, v]) => Object.hasOwn(current, k) && !same(v, current[k]))
    .map(([key, after]) => ({ key, before: current[key], after }));
}
export function presetChanges(preview, current) {
  const rows = selectedChanges(preview.edits, preview.compareTo ?? current);
  if (!preview.pair) return rows;
  return rows.map(({ key, before, after }) => ({
    key, before: current[key], disk: before, after,
    locked: !Object.hasOwn(current, key) || same(after, current[key]),
  }));
}

export function recordUse(labels, name, now = Date.now()) {
  const original = labels.find((x) => x.name === name) ?? { name };
  return [
    ...labels.filter((x) => x.name !== name),
    { ...original, usedAt: now, uses: Math.min((original.uses ?? 0) + 1, 0xffffffff) },
  ];
}
export function updateLibrary(labels, presets, action, { name, newName } = {}) {
  const next = labels.filter((l) => presets.includes(l.name));
  const source = labels.find((l) => l.name === name);
  if (
    source &&
    newName &&
    name !== newName &&
    presets.includes(newName) &&
    (action === "presetRename" || action === "presetDuplicate")
  ) {
    return [
      ...next.filter((l) => l.name !== newName),
      action === "presetRename" ? { ...source, name: newName } : copyLabel(source, newName),
    ];
  }
  return next;
}
function copyLabel({ usedAt, uses, ...label }, name) {
  return { ...label, name };
}
