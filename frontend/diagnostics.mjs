import { tr } from "./locale.mjs";

const issues = {
  "session.empty": "Сохранённых сеансов пока нет",
  "session.unreadable": "Последний сеанс недоступен",
  "profile.unreadable": "Профиль недоступен",
  "profile.invalid_seal": "Нарушена целостность профиля",
  "profile.warnings": "Предупреждения в профиле",
  "firmware.unavailable": "Комплект прошивки недоступен",
  "device.no_reply": "Нет ответа платы",
  "device.timeouts": "Превышено время ожидания ответа",
  "device.io_error": "Ошибки связи с платой",
  "capture.errors": "Ошибки захвата экрана",
  "aim.capture_error": "Ошибка захвата области наведения",
};
const actions = {
  restore_profile: "Восстановить профиль",
  review_profile: "Проверить настройки",
  check_installation: "Проверить установку",
  view_sessions: "Открыть сеансы",
  reconnect: "Переподключить",
  check_connection: "Проверить подключение",
  review_capture: "Проверить захват",
  retry: "Повторить",
};
export function issueLabels(issue) {
  const { code, action, title, action_label, count } = issue;
  const message = Object.hasOwn(issues, code) ? issues[code] : title || code;
  const label = Object.hasOwn(actions, action) ? actions[action] : action_label || actions.retry;
  return {
    title: tr(message) + (count > 1 ? " · " + count : ""),
    action: tr(label),
  };
}

// Older hosts send the report as label/value pairs. Only localize the
// presentation. The original report remains available to native export.
export function reportRows(rows = []) {
  const aliases = {
    "записей пока нет": issues["session.empty"],
    "проверенный комплект прошивки не найден": issues["firmware.unavailable"],
    "Проверьте параметры профиля": actions.review_profile,
  };
  return rows.map(({ label, value }) => {
    const heading = label === "Кадры / ошибки" ? tr("Кадры") + " / " + tr("Ошибки") : tr(label);
    let detail = tr(Object.hasOwn(aliases, value) ? aliases[value] : value);
    if (typeof detail === "string") {
      if (label === "Захват") detail = detail.replace(/экран (\d+)$/, tr("Дисплей") + " $1");
      if (label === "Кадры / ошибки") detail = detail.replaceAll("Нет данных", tr("Нет данных"));
      if (label === "Ответ платы на момент снимка")
        detail = detail.replace(/ с назад$/, " " + tr("с"));
    }
    return { heading, detail };
  });
}

// The journal offset is measured in files, including unreadable records.
export function sessionPage(page) {
  const loaded = page?.sessions.length ?? 0;
  const skipped = page?.skipped ?? 0;
  const start = page?.offset ?? 0;
  const end = start + loaded + skipped;
  const total = page?.total ?? end;
  return {
    loaded, skipped, start, end, total,
    previous: start ? Math.max(0, start - 100) : null,
    next: end > start && end < total ? end : null,
  };
}
