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
      { ...source, name: newName },
    ];
  }
  return next;
}
