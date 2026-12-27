import { displayLabel, tr } from "./locale.mjs";
import { selectedChanges } from "./draft.mjs";
import { Wave } from "./wave";
import React, { useRef, useState } from "react";
import {
  ChevronsUpDown,
  Check,
  Pause,
  Play,
  Pin,
  Pipette,
  Eye,
  Crosshair,
  Zap,
  FlaskConical,
  CirclePause,
  RefreshCw,
  ChevronRight,
} from "lucide-react";
import { GlassTabs } from "./glass/glass-tabs";
import { triggerGroups, aimGroups, recoil, text, frame } from "./bridge";

export function Switch({ name, value, onChange, disabled = false, id }) {
  return (
    <button
      id={id}
      role="switch"
      aria-label={name}
      aria-checked={!!value}
      disabled={disabled}
      onClick={() => onChange(!value)}
      className="toggle"
    >
      <i />
    </button>
  );
}
export function Row({ title, children, icon: Icon, onOpen }) {
  const label = (
    <>
      {Icon && (
        <span className="tile">
          <Icon size={28} fill={Icon === Zap ? "white" : "none"} />
        </span>
      )}
      {title}
    </>
  );
  return (
    <div className="row">
      {onOpen ? (
        <button className="rowlink" onClick={onOpen}>
          {label}
        </button>
      ) : (
        <span className="title">{label}</span>
      )}
      <div className="right">{children}</div>
    </div>
  );
}
export function Card({ title, children, className = "" }) {
  return (
    <section className={className}>
      {title && <h2>{title}</h2>}
      <div className="card glass">{children}</div>
    </section>
  );
}
export function Action({ children, primary, ...props }) {
  return (
    <button className={"button glass " + (primary ? "primary" : "")} {...props}>
      {children}
    </button>
  );
}
export function PauseButton({ s, command, busy }) {
  const Icon = s.paused ? Play : Pause;
  return (
    <button
      className="pause glass"
      disabled={s.standalone || (busy && s.paused)}
      title={s.standalone ? tr("Автономный редактор без платы") : undefined}
      onClick={() => command("pause", !s.paused)}
    >
      <Icon fill="currentColor" size={22} />
      {s.standalone
        ? tr("Без платы")
        : s.paused
          ? tr("Продолжить")
          : tr("Пауза")}
    </button>
  );
}
export function SessionNotice({ ui }) {
  const { s, busy, command } = ui;
  if (!s.observation || s.standalone || s.paused) return null;
  const message = s.stop === false
    ? tr("STOP не подтверждён. Проверьте подключение.")
    : s.observation === "timeout"
      ? tr("Плата не ответила за 3,5 с. Клики остановлены.")
      : s.observation === "mouse"
        ? tr("Проверьте подключение мыши к плате.")
        : s.observation === "waiting"
          ? tr("Ожидание отпускания кнопки активации.")
          : tr("Сеанс остановлен. Клики отключены.");
  return (
    <div className="sessionNotice glass" role="status">
      <CirclePause size={27} aria-hidden />
      <div>
        <strong>{tr("Наблюдение")}</strong>
        <p>{message} {s.canResume && tr("Отпустите кнопку активации.")}</p>
      </div>
      {s.canResume && (
        <Action disabled={busy} onClick={() => command("resumeSession")}>
          <RefreshCw size={18} aria-hidden />{tr("Проверить и возобновить")}
        </Action>
      )}
    </div>
  );
}
const actions = () => [
  [tr("Цветовой триггер"), Zap],
  [tr("Наведение"), Eye],
  [tr("Компенсация отдачи"), Crosshair],
];
function deviceTitle(ui) {
  const single = ui.devices.mice?.length === 1 ? ui.devices.mice[0].name : "";
  if (ui.device.kind === "verified" && ui.s.lastProbe.mouse === true)
    return tr("Мышь через плату");
  return single || tr("Устройства ввода");
}

export function Overview({ ui }) {
  const { s, base, pics, go, command, quick, animate, busy } = ui;
  const state = ui.device;
  const title = deviceTitle(ui);
  const offline = s.standalone || !s.connected;
  const display = ui.data.monitors.find((m) => m.index === base.monitor);
  const pending = selectedChanges(ui.f, base).length;
  const profile = ui.data.profileName || tr("Активный профиль");
  const time = (ms) => new Date(ms).toLocaleTimeString(ui.lang);
  return (
    <div className="overview">
      <div className="hero">
        <Wave animate={animate && !ui.prefs.pauseWave} />
        <img src={pics.mouse} alt="" draggable="false" />
        <div className="device">
          <h1 title={title}>{title}</h1>
          <p className="activeProfile">
            <button title={profile} onClick={() => go(4)}>{profile}</button>
            <span>{tr("Изменения")} · {pending}</span>
          </p>
          <div className="status">
            <button title={tr("Диагностика")} onClick={ui.diagnostics}>
              <DeviceStatus state={state} />
              <ChevronRight size={20} />
            </button>
          </div>
          <small className="lastRead">
            {tr("Последнее чтение")} · {ui.lastRead ? time(ui.lastRead) : "—"}
            {s.lastProbe && !s.lastProbe.ok && " · " + tr("Проверка") + " " + time(s.lastProbe.atMs)}
          </small>
          {offline && (
            <Action primary onClick={ui.quickTest}>
              <FlaskConical size={22} /> {tr("Проверить мышь за 15 с")}
            </Action>
          )}
        </div>
      </div>
      <Card title={tr("Управление")} className="management">
        {actions().map(([label, Icon], i) => (
          <Row key={label} title={label} icon={Icon} onOpen={() => go(i + 1)}>
            {i !== 0 && s.blocked && <small>{tr("Выключено F2")}</small>}
            {i === 0 && (offline || state.kind === "observing") ? <ChevronRight aria-hidden /> : <Switch
              name={label}
              disabled={busy || (i === 0 && (s.standalone || !s.connected))}
              value={[s.trigger, base.aim_enabled, base.aim_recoil_enabled][i]}
              onChange={(v) =>
                i === 0
                  ? command("trigger", v)
                  : quick(i === 1 ? "aim_enabled" : "aim_recoil_enabled", v)
              }
            />}
          </Row>
        ))}
      </Card>
      <Card title={tr("Устройство")} className="hardware">
        {offline && !state.firmware ? (
          <>
            <Row title={tr("Монитор")}>
              {display ? displayLabel(display) : tr("Недоступен · ") + base.monitor}
            </Row>
            <Row title={tr("Разрешение")}>
              {display ? display.width + " × " + display.height + " px" : "—"}
            </Row>
          </>
        ) : (
          <>
            <Row title={tr("Прошивка")}>{state.firmware ? "v" + state.firmware : "—"}</Row>
            <Row title={tr("Протокол")}>{state.protocol ? "RawHID v" + state.protocol : "—"}</Row>
          </>
        )}
        <Row title={tr("Зона захвата")}>
          {base.zone_width} × {base.zone_height} px
        </Row>
      </Card>
    </div>
  );
}
export function DeviceStatus({ state }) {
  const mark = {
    paused: "Ⅱ",
    observing: "Ⅱ",
    idle: "–",
    stale: "…",
    offline: "×",
    danger: "!",
  }[state.kind];
  return (
    <span className="deviceStatus" data-kind={state.kind} role="status">
      <i aria-hidden>{mark || <Check size={16} strokeWidth={4} />}</i>
      {tr(state.text)}
    </span>
  );
}

export function DraftActions({ ui }) {
  const { f, base, busy, dirty } = ui;
  const changes = dirty ? selectedChanges(f, base) : [];
  return (
    <footer className={dirty ? "draftBar" : ""} aria-label={tr("Применить изменения")}>
      {dirty && (
        <button
          className="dirty"
          title={tr("Проверка изменений")}
          disabled={busy}
          onClick={ui.reviewDraft}
        >
          <span>{changes.length}</span>
          {tr("Изменения")}
        </button>
      )}
      <Action onClick={ui.cancel} disabled={busy || !dirty}>
        {tr("Отменить")}
      </Action>
      <Action
        primary
        disabled={busy || !dirty}
        aria-keyshortcuts="Control+S"
        title={tr("Применить изменения") + " · Ctrl S"}
        onClick={() => ui.save()}
      >
        {tr("Применить")}
      </Action>
    </footer>
  );
}
export function Select({ id, name, options, value, change, className = "" }) {
  return (
    <span className={"select glass " + className}>
      <select
        id={id}
        aria-label={name}
        value={value}
        onChange={(e) =>
          change(options.find((x) => String(x[0]) === e.target.value)[0])
        }
      >
        {options.map(([v, label]) => (
          <option key={v} value={v}>
            {label}
          </option>
        ))}
      </select>
      <ChevronsUpDown size={25} />
    </span>
  );
}
function Input({ k, ui, axis, slot }) {
  const { fields, f, edit } = ui,
    info = fields[k];
  const v = slot == null ? f[k] : f[k][slot];
  const numeric = info.kind !== "text";
  return (
    <span className={"input glass " + (axis ? "axis" : "")} title={info.hint}>
      {axis}
      <input
        id={slot == null || slot === 0 ? k : undefined}
        type={numeric ? "number" : "text"}
        value={v ?? ""}
        aria-label={info.label + (slot == null ? "" : " " + (slot + 1))}
        min={slot != null ? 0 : (info.min ?? undefined)}
        max={
          slot != null
            ? info.kind === "hsv" && slot === 0
              ? 179
              : 255
            : (info.max ?? undefined)
        }
        step={info.kind === "float" ? "any" : 1}
        onChange={(e) => {
          const val =
            numeric && e.target.value !== ""
              ? Number(e.target.value)
              : e.target.value;
          edit(
            k,
            slot == null ? val : f[k].map((x, i) => (slot === i ? val : x)),
          );
        }}
      />
    </span>
  );
}
function Field({ k, ui }) {
  const { fields, f, edit } = ui,
    info = fields[k];
  if (info.kind === "bool")
    return (
      <Switch
        id={k}
        name={info.label}
        value={f[k]}
        onChange={(v) => edit(k, v)}
      />
    );
  if (info.kind.endsWith("choice"))
    return (
      <Select
        id={k}
        name={info.label}
        options={info.choices.map((x) => [
          x,
          x + (k === "capture_fps" ? " FPS" : ""),
        ])}
        value={f[k]}
        change={(v) => edit(k, v)}
      />
    );
  if (info.kind === "hsv")
    return (
      <>
        {[0, 1, 2].map((n) => (
          <Input key={n} k={k} slot={n} ui={ui} />
        ))}
      </>
    );
  return <Input k={k} ui={ui} />;
}
function Capture({ ui }) {
  const { data, pics, f, edit, fields, notify } = ui,
    box = useRef(null),
    [rgb, setRgb] = useState(false);
  const displays = data.monitors.map((x) => [x.index, displayLabel(x)]);
  if (!displays.some((d) => d[0] === f.monitor))
    displays.push([f.monitor, tr("Недоступен · ") + f.monitor]);
  const display = data.monitors.find((x) => x.index === f.monitor) || {
    width: 1920,
    height: 1080,
  };
  const clamp = (n, max) => Math.min(max, Math.max(-max, n));
  function move(e) {
    const r = box.current.getBoundingClientRect();
    ui.patch({
      zone_offset_x: Math.round(
        clamp((e.clientX - r.left) / r.width - 0.5, 0.5) *
          (display.width - f.zone_width),
      ),
      zone_offset_y: Math.round(
        clamp((e.clientY - r.top) / r.height - 0.5, 0.5) *
          (display.height - f.zone_height),
      ),
    });
  }
  async function pick() {
    if (!window.EyeDropper) {
      setRgb(true);
      return;
    }
    try {
      const c = (await new EyeDropper().open()).sRGBHex;
      edit(
        "color",
        [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16)),
      );
    } catch (e) {
      if (e.name !== "AbortError") {
        setRgb(true);
        notify(tr("Введите RGB вручную"));
      }
    }
  }
  return (
    <div className="capture">
      <h2>{tr("Область захвата")}</h2>
      <div className="card glass zone">
        <div className="display">
          <img src={pics.monitor} draggable="false" alt="" />
          <button
            ref={box}
            className="target"
            aria-label={tr("Выбрать центр зоны на мониторе")}
            title={tr(
              "Перетащите перекрестие. Двойной щелчок возвращает центр.",
            )}
            onPointerDown={(e) => {
              e.currentTarget.setPointerCapture(e.pointerId);
              move(e);
            }}
            onPointerMove={(e) => {
              if (
                e.buttons === 1 &&
                e.currentTarget.hasPointerCapture(e.pointerId)
              )
                move(e);
            }}
            onDoubleClick={() =>
              ui.patch({ zone_offset_x: 0, zone_offset_y: 0 })
            }
            onKeyDown={(e) => {
              if (e.key.startsWith("Arrow")) {
                e.preventDefault();
                const x = ["ArrowLeft", "ArrowRight"].includes(e.key);
                const key = x ? "zone_offset_x" : "zone_offset_y";
                edit(
                  key,
                  Number(f[key]) +
                    (["ArrowLeft", "ArrowUp"].includes(e.key) ? -1 : 1),
                );
              }
            }}
          >
            <i
              style={{
                left:
                  50 + clamp((f.zone_offset_x / display.width) * 100, 49) + "%",
                top:
                  50 +
                  clamp((f.zone_offset_y / display.height) * 100, 49) +
                  "%",
              }}
            />
          </button>
        </div>
        <div>
          <Row title={tr("Монитор")}>
            <Select
              id="monitor"
              name={tr("Монитор")}
              value={f.monitor}
              options={displays}
              change={(v) => edit("monitor", v)}
            />
          </Row>
          <Row title={tr("Размер зоны")}>
            <Input k="zone_width" ui={ui} />×<Input k="zone_height" ui={ui} />
            px
          </Row>
          <Row title={tr("Смещение")}>
            <Input axis="X" k="zone_offset_x" ui={ui} />
            <Input axis="Y" k="zone_offset_y" ui={ui} />
          </Row>
        </div>
      </div>
      <Card title={tr("Параметры")} className="params">
        <Row title={tr("Частота захвата")}>
          <Field k="capture_fps" ui={ui} />
        </Row>
        <Row title={tr("Цвет цели")}>
          <button
            className="pick glass"
            title={tr("Пипетка")}
            aria-label={tr("Пипетка")}
            onClick={pick}
          >
            <Pipette size={23} />
          </button>
          {rgb ? (
            <>
              {[0, 1, 2].map((n) => (
                <Input key={n} k="color" slot={n} ui={ui} />
              ))}
              <button onClick={() => setRgb(false)} aria-label={tr("Готово")}>
                <Check />
              </button>
            </>
          ) : (
            <button
              aria-label={tr("Изменить RGB")}
              id="color"
              onClick={() => setRgb(true)}
            >
              {text(f.color)}
            </button>
          )}
        </Row>
        <Row title={tr("Допуск цвета")}>
          <input
            aria-label={tr("Допуск цвета, ползунок")}
            type="range"
            min="0"
            max={fields.color_tolerance.max}
            value={f.color_tolerance || 0}
            style={{
              "--ratio":
                (f.color_tolerance / fields.color_tolerance.max) * 100 + "%",
            }}
            onChange={(e) => edit("color_tolerance", +e.target.value)}
          />
          <Input k="color_tolerance" ui={ui} />
        </Row>
      </Card>
    </div>
  );
}
export function Editor({ ui }) {
  const { page, tab, setTab, s, f, fields, command, edit, busy } = ui;
  const [title, icon] = actions()[page - 1];
  const key = page === 2 ? "aim_enabled" : "aim_recoil_enabled";
  const tabs =
    page === 1
      ? [tr("Захват"), tr("Срабатывание"), tr("Тайминги")]
      : page === 2
        ? [tr("Основное"), tr("Область"), tr("Цвет"), tr("Клавиши")]
        : [];
  const list =
    page === 1 ? triggerGroups[tab] : page === 2 ? aimGroups[tab] : recoil;
  return (
    <div className="editor">
      <Card className="master">
        <Row title={title} icon={icon}>
          <Switch
            id={page === 1 ? "trigger" : key}
            name={title}
            disabled={busy || (page === 1 && (!s.connected || s.standalone))}
            value={page === 1 ? s.trigger : f[key]}
            onChange={(v) =>
              page === 1 ? command("trigger", v) : edit(key, v)
            }
          />
        </Row>
      </Card>
      {tabs.length > 0 && (
        <GlassTabs
          compact
          disableMotion={!ui.animate}
          key={page}
          className={"tabs " + (tabs.length === 4 ? "four" : "")}
          surface="liquid"
          highlightClassName="lens"
          aria-label={tr("Группа параметров")}
          value={String(tab)}
          onValueChange={(v) => setTab(+v)}
          options={tabs.map((label, i) => ({ label, value: String(i) }))}
        />
      )}
      {page === 1 && tab === 0 ? (
        <Capture ui={ui} />
      ) : (
        <>
          {page !== 1 && (s.blocked || (s.connected && !s.capable)) && (
            <p className="hint">
              {s.blocked
                ? tr("Режим выключен клавишей F2.")
                : tr("Функция не поддерживается платой.")}
            </p>
          )}
          <Card className="fields" title={tabs[tab] || tr("Параметры")}>
            {list.map((k) => (
              <Row
                key={k}
                title={
                  <label htmlFor={k} title={fields[k].hint}>
                    {fields[k].label}
                  </label>
                }
              >
                <Field ui={ui} k={k} />
              </Row>
            ))}
          </Card>
        </>
      )}
      {!ui.dirty && <DraftActions ui={ui} />}
    </div>
  );
}
