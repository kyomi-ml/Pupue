// Only built-in identifiers are persisted. Preset names, notes, search text
// and measurement timestamps belong to their own local stores.
export function recentCommands(ids = [], command) {
  return [command, ...ids.filter((id) => id !== command)].slice(0, 8);
}

export function searchCommands(commands, query, recent = []) {
  const normalize = (text) => text.toLowerCase().replaceAll("ё", "е");
  const q = normalize(query.trim());
  if (!q) {
    const pinned = recent.map((id) => commands.find((x) => x.id === id)).filter(Boolean);
    return [...pinned, ...commands.filter((x) => !pinned.includes(x))].slice(0, 12);
  }
  const words = q.split(/\s+/);
  const rank = (x) => {
    const label = normalize(x.label);
    if (label === q) return 0;
    if (label.startsWith(q)) return 1;
    if (label.includes(q)) return 2;
    const all = normalize([label, x.key, x.hint, x.group].join(" "));
    return words.every((word) => all.includes(word)) ? 3 : 4;
  };
  return commands
    .map((command) => ({ command, rank: rank(command) }))
    .filter((hit) => hit.rank < 4)
    .sort((a, b) => a.rank - b.rank)
    .slice(0, 12)
    .map((hit) => hit.command);
}
