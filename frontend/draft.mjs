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
