import { tr } from "./locale.mjs";
export const triggerGroups = [
  [
    "monitor",
    "zone_width",
    "zone_height",
    "zone_offset_x",
    "zone_offset_y",
    "capture_fps",
    "color",
    "color_tolerance",
  ],
  ["trigger_mode", "gate_button", "always_enabled"],
  ["trigger_ttl_ms", "hold_click_interval_ms"],
];
const triggerKeys = new Set(triggerGroups.flat());
// Imported previews and old host snapshots can contain retired editor fields.
// Filter at the boundary, before building the palette or saving a draft.
const triggerSchema = (schema) => schema.filter(({ key }) => triggerKeys.has(key));
function triggerValues(values) {
  return Object.fromEntries(Object.entries(values).filter(([key]) => triggerKeys.has(key)));
}
const host = window.chrome?.webview;
const pending = new Map();
let next = 0;
let latest;
function acceptSnapshot(state) {
  if (Array.isArray(state?.schema)) state = { ...state, schema: triggerSchema(state.schema) };
  if (state?.values && typeof state.values === "object")
    state = { ...state, values: triggerValues(state.values) };
  if (
    !Number.isSafeInteger(state?.revision) ||
    !Number.isSafeInteger(state.connection)
  )
    return state;
  if (latest && state.revision <= latest.revision) return latest;
  latest = state;
  return state;
}
host?.addEventListener(
  "message",
  ({ data: { seq, data, error, fullscreen, labDisplayClosed } }) => {
    if (seq === 0 && data?.library) {
      window.dispatchEvent(new CustomEvent("silune-library", {detail:data.library}));
      return;
    }
    if (seq === 0 && data?.recording) {
      window.dispatchEvent(new CustomEvent("silune-recording", { detail: data.recording }));
      return;
    }
    if (labDisplayClosed) {
      window.dispatchEvent(new Event("silune-lab-close"));
      return;
    }
    if (typeof fullscreen === "boolean") {
      document.documentElement.classList.toggle("fullscreen", fullscreen);
      return;
    }
    const reply = pending.get(seq);
    if (!reply) return;
    pending.delete(seq);
    clearTimeout(reply.timer);
    if (error) {
      reply.reject(Error(error));
      return;
    }
    if (data?.state) data.state = acceptSnapshot(data.state);
    if (data?.applied?.state)
      data.applied.state = acceptSnapshot(data.applied.state);
    reply.resolve(acceptSnapshot(data));
  },
);
export function call(action, args = {}) {
  if (window.preview) return simulate(action, args);
  if (!host)
    return Promise.reject(
      Error(tr("Откройте редактор через Silune.exe --silune")),
    );
  const seq = ++next;
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      pending.delete(seq);
      reject(
        Error(tr("Нет ответа приложения. Проверьте состояние перед повтором.")),
      );
    }, 20000);
    pending.set(seq, { resolve, reject, timer });
    host.postMessage({ ...args, action, seq, connection: latest?.connection });
  });
}
export function frame(windowAction, edge) {
  if (host) host.postMessage({ window: windowAction, edge });
  else if (windowAction === "full")
    document.fullscreenElement
      ? document.exitFullscreen()
      : document.documentElement.requestFullscreen().catch(() => {});
  else if (windowAction === "close" || windowAction === "minimize")
    document.body.classList.add("away");
}
const simulated = {
  checked: true,
  connected: true,
  firmware: 8,
  protocol: 5,
  trigger: true,
  paused: false,
  canFlash: false,
};
let values = triggerValues(window.preview?.values ?? {});
const memory = new Map(Object.entries(window.preview?.workspace ?? {}));
async function simulate(action, args) {
  switch (action) {
    case "init":
      return {
        ...window.preview,
        schema: triggerSchema(window.preview.schema),
        values,
        state: window.preview.state ?? simulated,
        monitors: [
          { index: 1, name: tr("ZOWIE · 540 Гц"), width: 1920, height: 1080 },
        ],
      };
    case "workspaceLoad":
      return memory.get(args.key) ?? null;
    case "workspaceSave":
      memory.set(args.key, args.record);
      return { saved: true };
    case "labLoad":
      return memory.get("reports") ?? [];
    case "labSave":
      memory.set("reports", args.reports);
      return { saved: args.reports.length };
    case "sound":
    case "autostart":
      simulated[action] = args.enabled;
      return { enabled: args.enabled };
    case "devices":
      return { mice: [], monitors: [] };
    case "save":
      values = { ...values, ...triggerValues(args.edits) };
      return {
        values,
        applied: { status: tr("Изменено в демонстрационной сессии") },
      };
    case "reload":
      return { values };
    case "pause":
      simulated.paused = args.enabled;
      break;
    case "trigger":
      simulated.trigger = args.enabled;
      break;
    case "profiles":
      return {
        presets: Object.keys(window.preview.presets ?? {}),
        revisions: [],
        limit: 9,
      };
    case "presetRead":
      return {
        edits: triggerValues(window.preview.presets?.[args.name] ?? {}),
        skipped: [],
      };
    case "sessions":
      return { sessions: [] };
    case "doctor":
      return { issues: [], quality: {}, frame_health: {}, rows: [] };
    case "firmwareInfo":
      return { verified: false, summary: tr("Демонстрационный режим") };
    default:
      throw Error(tr("Это действие доступно в приложении Silune."));
  }
  return { ...simulated };
}
export const equal = (a, b) => JSON.stringify(a) === JSON.stringify(b);
export const text = (v) =>
  Array.isArray(v)
    ? v.join(", ")
    : typeof v === "boolean"
      ? v
        ? tr("Включено")
        : tr("Выключено")
      : String(v ?? "—");
