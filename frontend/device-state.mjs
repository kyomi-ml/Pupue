// A read-only probe never takes ownership of the live session.
export function describeDevice(s, now = Date.now()) {
  if (s.standalone) {
    const p = s.lastProbe;
    if (!p) return { text: "Плата не проверялась", kind: "idle" };
    const age = now - Number(p.atMs);
    if (!Number.isFinite(age) || age < 0 || age > 60_000)
      return { text: "Проверка устарела", kind: "stale" };
    if (!p.ok) return { text: "Нет ответа платы", kind: "offline" };
    return {
      text: "Проверено · сеанс выключен",
      kind: "verified", firmware: p.firmware, protocol: p.protocol,
    };
  }
  if (s.stop === false) return { text: "STOP не подтверждён", kind: "danger" };
  if (!s.checked) return { text: "Плата не проверялась", kind: "idle" };
  if (!s.connected) return { text: "Нет ответа платы", kind: "offline" };
  if (!s.paused && (s.armed === false || s.observation))
    return {
      text: "Наблюдение",
      kind: "observing", firmware: s.firmware, protocol: s.protocol,
    };
  return {
    text: s.paused ? "На паузе" : "Подключено",
    kind: s.paused ? "paused" : "live", firmware: s.firmware, protocol: s.protocol,
  };
}
