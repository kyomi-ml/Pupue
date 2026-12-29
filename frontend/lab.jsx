import { RecordingLab } from "./recording";
import { labMessages } from "./lab-i18n.mjs";
import React, { useEffect, useRef, useState } from "react";
import {
  Activity,
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  Check,
  CircleStop,
  Download,
  Mouse,
  Play,
  RotateCcw,
  Save,
  Trash2,
} from "lucide-react";
import { GlassTabs } from "./glass/glass-tabs";
import {
  BIN_LABELS,
  MAX_HISTORY,
  MouseRun,
  comparison,
  differences,
  endings,
  fields,
  hasInput,
  motionProfile,
  quality,
  repeats,
  sampleCount,
  validateHistory,
} from "./lab-core.mjs";
import { download, makeExport, setupText } from "./lab-export.mjs";
import { Display } from "./lab-display";
import { PixelTest, pixelText } from "./pixel-test";

const storageKey = "silune.lab.history.1";
// The editor remounts sections on navigation. Retain the last unsaved
// measurement in this document only, independently of persistent history.
let latest = null;
let writing = Promise.resolve();

function useReports(ui) {
  const [reports, setReports] = useState([]);
  const [status, setStatus] = useState("loading");
  const [retry, setRetry] = useState(0);
  const native = !!window.chrome?.webview && !window.preview;
  const call = ui.call;
  useEffect(() => {
    let cancelled = false;
    async function read() {
      try {
        await writing;
        const values = native
          ? await call("labLoad")
          : JSON.parse(localStorage.getItem(storageKey) || "[]");
        if (cancelled) return;
        setReports(validateHistory(values));
        setStatus("ready");
      } catch {
        if (!cancelled) setStatus("unavailable");
      }
    }
    read();
    return () => {
      cancelled = true;
    };
  }, [retry, native, call]);
  async function save(values) {
    if (status !== "ready") return false;
    setStatus("saving");
    const result = (writing = (async () => {
      try {
        validateHistory(values);
        if (native) {
          const ack = await call("labSave", { reports: values, expected: reports });
          if (ack.saved !== values.length) throw Error("Incomplete write");
        } else {
          const current = JSON.parse(localStorage.getItem(storageKey) || "[]");
          if (JSON.stringify(current) !== JSON.stringify(reports))
            throw Error("Lab history changed");
          localStorage.setItem(storageKey, JSON.stringify(values));
        }
        setReports(values);
        setStatus("ready");
        return true;
      } catch {
        setStatus("unavailable");
        return false;
      }
    })());
    return result;
  }
  return {
    reports,
    save,
    status,
    reload: () => {
      setStatus("loading");
      setRetry((v) => v + 1);
    },
  };
}

function readout(value) {
  return value == null ? "—" : String(value);
}

function conditions(slot, target) {
  const scale = window.devicePixelRatio || 1;
  const zoom = parseFloat(document.documentElement.style.getPropertyValue("--scale")) || 1;
  return {
    slot, target,
    screen: [Math.round(screen.width * scale), Math.round(screen.height * scale)],
    viewport: [innerWidth, innerHeight],
    scale: Math.round(scale * 100),
    zoom: Math.round(zoom * 100),
    full: !!document.fullscreenElement || document.documentElement.classList.contains("fullscreen"),
  };
}

function Grade({ report, t }) {
  const c = report.conditions;
  const grade = quality(report);
  return (
    <div className="lab-grade">
      <strong>{t.quality[grade]}</strong>
      <span>{sampleCount(report)} · {t.samples}</span>
      {c && c.ended !== "timeout" && <span>{t.endings[endings.indexOf(c.ended)]}</span>}
      {!!repeats(report) && <span>{t.repeats} · {repeats(report)}</span>}
    </div>
  );
}

function Trace({ rows, end = Infinity }) {
  return (
    <svg
      className="lab-trace"
      viewBox="0 0 1000 1000"
      preserveAspectRatio="none"
      aria-hidden="true"
    >
      {rows.map((r, i) => {
        const points = r.trace.filter(([ms]) => ms <= end);
        if (!points.length) return null;
        const [, x, y] = points.at(-1);
        return (
          <g key={i} className={i ? "lab-line-b" : "lab-line-a"}>
            <polyline
              vectorEffect="non-scaling-stroke"
              fill="none"
              points={points.map(([, x, y]) => x + "," + y).join(" ")}
            />
            <ellipse cx={x} cy={y} rx="9" ry="17" />
          </g>
        );
      })}
    </svg>
  );
}

function Metrics({ report, t }) {
  const values = [
    [t.frequency, readout(report?.hz)],
    [t.moves, report?.moves ?? 0],
    [t.presses, report?.buttons.reduce((n, b) => n + b[0], 0) ?? 0],
    [t.gaps, report?.gaps ?? 0],
  ];
  return (
    <div className="lab-metrics">
      {values.map(([k, v]) => (
        <div key={k}>
          <span>{k}</span>
          <strong>{v}</strong>
        </div>
      ))}
    </div>
  );
}

const keys = (t) => t.buttons;
function Keys({ report, down, t }) {
  return (
    <div className="lab-keys">
      {keys(t).map((name, i) => (
        <span key={name} data-held={down?.[i] || undefined}>
          {name}
          <b>{down?.[i] ? t.down : (report?.buttons[i][0] ?? 0)}</b>
        </span>
      ))}
    </div>
  );
}

function Wheel({ report, t }) {
  const names = t.directions;
  return (
    <div className="lab-wheel">
      <span>{t.wheel}</span>
      {[ArrowUp, ArrowDown, ArrowLeft, ArrowRight].map((Icon, i) => (
        <b
          key={i}
          aria-label={names[i] + " " + (report?.wheel[i] ?? 0)}
          title={names[i]}
        >
          <Icon size={20} aria-hidden />
          {report?.wheel[i] ?? 0}
        </b>
      ))}
    </div>
  );
}

function Measurement({
  t,
  onResult,
  stop,
  active,
  setActive,
  result,
  review,
  saved,
  persist,
  status,
  ui,
  slot,
  setSlot,
}) {
  const pad = useRef(null);
  const run = useRef(null);
  const [seconds, setSeconds] = useState(15);
  const [current, setCurrent] = useState(null);
  const [down, pressed] = useState([]);
  const [empty, noInput] = useState(false);
  const [replace, setReplace] = useState(false);
  const report = active ? current : result;
  const elapsed = () => performance.now() - run.current.start;
  const finish = (ended = "stopped", unmount = false) => {
    if (!run.current) return;
    const { data, limit, timer, tick, setup } = run.current;
    const duration = Math.min(limit, elapsed());
    if (differences(setup, conditions(setup.slot, limit)).length) ended = "changed";
    const value = data.snapshot(ended === "timeout" ? limit : duration, true, { ...setup, ended });
    run.current = null;
    clearTimeout(timer);
    clearInterval(tick);
    if (hasInput(value)) latest = value;
    if (unmount) return;
    noInput(!hasInput(value));
    if (hasInput(value)) onResult(value);
    pressed([]);
    setActive(false);
  };
  stop.current = finish;
  useEffect(() => {
    const node = pad.current;
    function wheel(event) {
      if (!run.current || event.ctrlKey) return;
      event.preventDefault();
      if (event.isTrusted && elapsed() < run.current.limit)
        run.current.data.scroll(event.deltaX, event.deltaY);
    }
    function blur() {
      stop.current?.("focus");
    }
    function resize() {
      const current = run.current;
      if (current && differences(current.setup, conditions(current.setup.slot, current.limit)).length)
        stop.current?.("changed");
    }
    function escape(event) {
      if (event.key === "Escape" && run.current) {
        event.preventDefault();
        event.stopPropagation();
        stop.current?.();
      }
    }
    node.addEventListener("wheel", wheel, { passive: false });
    window.addEventListener("blur", blur);
    window.addEventListener("resize", resize);
    window.addEventListener("keydown", escape, true);
    document.addEventListener("visibilitychange", blur);
    return () => {
      node.removeEventListener("wheel", wheel);
      window.removeEventListener("blur", blur);
      window.removeEventListener("resize", resize);
      window.removeEventListener("keydown", escape, true);
      document.removeEventListener("visibilitychange", blur);
      stop.current?.("switch", true);
      stop.current = null;
    };
  }, [stop]);
  useEffect(() => {
    if (!ui.startLabQuick || status === "saving" || (result && status === "loading")) return;
    if (ui.consumeLabQuick?.() && !run.current) {
      setSeconds(15);
      if (result && !saved) setReplace(true);
      else start(15);
    }
  }, [ui.startLabQuick, status]);
  function start(duration = seconds) {
    if (run.current) return;
    if (result && !saved && !replace) {
      setReplace(true);
      return;
    }
    setReplace(false);
    noInput(false);
    const data = new MouseRun();
    setCurrent(data.snapshot(0));
    setActive(true);
    const limit = duration * 1000;
    run.current = {
      data,
      limit,
      setup: conditions(slot, limit),
      start: performance.now(),
      timer: setTimeout(() => stop.current?.("timeout"), limit),
      tick: setInterval(() => {
        if (run.current) setCurrent(data.snapshot(Math.min(limit, elapsed())));
      }, 50),
    };
    pad.current.focus({ preventScroll: true });
  }
  function move(event) {
    const record = run.current;
    if (
      !record ||
      !event.isTrusted ||
      event.pointerType !== "mouse" ||
      elapsed() >= record.limit
    )
      return;
    const rect = event.currentTarget.getBoundingClientRect();
    const raw = event.nativeEvent;
    const parts = raw.getCoalescedEvents?.();
    for (const point of parts?.length ? parts : [raw]) {
      // Some engines coalesce earlier positions from outside the target.
      if (
        point.clientX < rect.left ||
        point.clientX >= rect.right ||
        point.clientY < rect.top ||
        point.clientY >= rect.bottom
      )
        continue;
      const t = point.timeStamp - record.start;
      if (t <= record.limit)
        record.data.move(
          t,
          (point.clientX - rect.x) / rect.width,
          (point.clientY - rect.y) / rect.height,
        );
    }
  }
  function button(event, held) {
    if (!run.current || !event.isTrusted) return;
    event.preventDefault();
    const time = event.timeStamp - run.current.start;
    if (time < 0 || time >= run.current.limit) return;
    run.current.data.button(time, event.button, held);
    pressed(run.current.data.buttons.map((b) => b.start != null));
    setCurrent(run.current.data.snapshot(time));
  }
  function leave() {
    if (run.current) {
      run.current.data.leave(Math.min(run.current.limit, elapsed()));
      pressed([]);
    }
  }
  const cancelDefault = (e) => {
    if (run.current) e.preventDefault();
  };
  return (
    <>
      <div className="lab-panel">
        <div className="lab-row">
          <h2>
            <Mouse size={28} />
            {t.mouseTitle}
          </h2>
          <select
            className="lab-btn"
            aria-label={t.fields[0]}
            title={t.slotHint}
            value={slot}
            disabled={active}
            onChange={(e) => setSlot(+e.target.value)}
          >
            {Array.from({ length: 8 }, (_, i) =>
              <option key={i} value={i + 1}>{t.fields[0]} {i + 1}</option>
            )}
          </select>
          {active ? (
            <b className="lab-clock">
              {Math.max(0, seconds - current.duration / 1000).toFixed(1)}{" "}
              {t.second}
            </b>
          ) : (
            <select
              className="lab-btn"
              aria-label={t.testDuration}
              value={seconds}
              onChange={(e) => setSeconds(+e.target.value)}
            >
              {[10, 15, 30, 60].map((s) => (
                <option key={s} value={s}>
                  {s} {t.second}
                </option>
              ))}
            </select>
          )}
          <button
            className="lab-btn lab-primary"
            disabled={replace || status === "saving"}
            onClick={active ? () => finish() : () => start()}
          >
            {active ? <CircleStop size={22} /> : <Play size={22} />}
            {active ? t.stop : t.start}
          </button>
        </div>
        {replace && (
          <div className="lab-row lab-warning" role="alert">
            <p>{t.replaceTest}</p>
            <button className="lab-btn" onClick={() => setReplace(false)}>
              {t.back}
            </button>
            <button className="lab-btn" onClick={() => start()}>
              {t.replace}
            </button>
          </div>
        )}
        <div
          className="lab-pad"
          ref={pad}
          tabIndex={0}
          role="group"
          data-active={active || undefined}
          aria-label={t.region}
          onMouseDown={(e) => button(e, true)}
          onMouseUp={(e) => button(e, false)}
          onPointerMove={move}
          onPointerLeave={leave}
          onPointerCancel={leave}
          onContextMenu={cancelDefault}
          onAuxClick={cancelDefault}
        >
          {!!report?.trace.length && <Trace rows={[report]} />}
          {(!active || !report?.trace.length) && (
            <div className="lab-guide">
              {active ? (
                <Activity size={38} />
              ) : report && !empty ? (
                <Check size={38} />
              ) : (
                <Mouse size={40} />
              )}
              <strong role="status">
                {active ? t.moveHere : empty ? t.empty : report ? t.complete : t.ready}
              </strong>
              <span>
                {active ? t.escape : empty && report ? t.previous : report ? t.resultBelow : t.tryButtons}
              </span>
            </div>
          )}
        </div>
        <Keys report={report} down={down} t={t} />
        <Wheel report={report} t={t} />
      </div>
      {result && !active && (
        <div className="lab-row" role="status">
          <div className="lab-result">
            <Grade report={result} t={t} />
            <span className="lab-note">
              {result.conditions && t.fields[0] + " " + result.conditions.slot + " · "}
              {saved ? t.stored : t.pending}
            </span>
          </div>
          {!saved && (
            <button className="lab-btn lab-primary" disabled={status !== "ready"} onClick={persist}>
              <Save size={20} /> {t.saveLatest}
            </button>
          )}
          <button className="lab-btn" onClick={review}>{t.fullReport}</button>
        </div>
      )}
      <Metrics report={report} t={t} />
      <p className="lab-note">{t.slotHint} {t.rateHelp}</p>
    </>
  );
}

function MotionPlot({ rows, t, at, total }) {
  const [field, choose] = useState(1);
  const [zoom, scale] = useState(1);
  const series = React.useMemo(
    () => rows.map((r) => motionProfile(r.trace)),
    [rows],
  );
  const width = total / zoom;
  const from = Math.max(0, Math.min(total - width, at - width / 2));
  const position = (t) => (1000 * (t - from)) / width;
  const peak = Math.max(
    0,
    ...series.flatMap((points) => points.map((p) => p[field] ?? 0)),
  );
  const names = t.motionMetrics;
  const seconds = t.second;
  const units = t.units + seconds + (field === 2 ? "²" : "");
  const peaks = series.map((points) => {
    const values = points.map((p) => p[field]).filter((n) => n != null);
    return values.length ? Math.max(...values).toFixed(2) : "—";
  });
  if (!series.some((points) => points.length)) return null;
  return (
    <div className="lab-motion">
      <div className="lab-row">
        <select
          className="lab-btn"
          aria-label={t.whatMotion}
          value={field}
          onChange={(e) => choose(+e.target.value)}
        >
          {names.map((name, i) => (
            <option key={i} value={i + 1}>
              {name}
            </option>
          ))}
        </select>
        <select
          className="lab-btn"
          aria-label={t.timeScale}
          value={zoom}
          onChange={(e) => scale(+e.target.value)}
        >
          {[1, 2, 4].map((n) => (
            <option key={n} value={n}>
              {n}×
            </option>
          ))}
        </select>
        <p>
          {t.peak} {peaks.map((v, i) => (i ? "B " : "A ") + v).join("  ·  ")}{" "}
          {units}
        </p>
      </div>
      <svg viewBox="0 0 1000 140" preserveAspectRatio="none" aria-hidden="true">
        {series.map((points, i) => {
          let previous = -1;
          let path = "";
          for (const point of points) {
            if (point[field] == null) continue;
            const t = point[0];
            path +=
              (previous < 0 || t - previous > 500 ? "M" : "L") +
              position(t).toFixed(1) +
              " " +
              (136 - (130 * point[field]) / (peak || 1)).toFixed(1);
            previous = t;
          }
          return (
            <path
              className={i ? "lab-line-b" : "lab-line-a"}
              key={i}
              d={path}
              vectorEffect="non-scaling-stroke"
            />
          );
        })}
        <line
          x1={position(at)}
          y1="0"
          x2={position(at)}
          y2="140"
          stroke="#fff9"
          strokeWidth="2"
        />
      </svg>
      <div className="lab-axis">
        <span>
          {(from / 1000).toFixed(2)} {seconds}
        </span>
        <span>
          {((from + width) / 1000).toFixed(2)} {seconds}
        </span>
      </div>
    </div>
  );
}

function Replay({ rows, t }) {
  const [until, setUntil] = useState(Infinity);
  const [playing, toggle] = useState(false);
  const total = Math.max(...rows.map((r) => r.duration));
  const pos = useRef(total);
  useEffect(() => {
    if (!playing) return;
    let handle;
    const start = performance.now() - pos.current;
    function frame(t) {
      pos.current = Math.min(total, Math.max(0, t - start));
      setUntil(pos.current);
      if (pos.current < total) handle = requestAnimationFrame(frame);
      else toggle(false);
    }
    const hide = () => {
      if (document.hidden) toggle(false);
    };
    document.addEventListener("visibilitychange", hide);
    handle = requestAnimationFrame(frame);
    return () => {
      cancelAnimationFrame(handle);
      document.removeEventListener("visibilitychange", hide);
    };
  }, [playing, total]);
  return (
    <div className="lab-panel">
      <div className="lab-row">
        <h2>{t.trace}</h2>
        <button
          className="lab-btn"
          onClick={() => {
            if (pos.current >= total) pos.current = 0;
            toggle(!playing);
          }}
        >
          {playing ? <CircleStop size={20} /> : <RotateCcw size={20} />}
          {playing ? t.pause : t.replay}
        </button>
      </div>
      <div className="lab-pad">
        <Trace rows={rows} end={until} />
      </div>
      <input
        aria-label={t.position}
        type="range"
        style={{ "--ratio": Math.min(100, (100 * until) / total) + "%" }}
        min={0}
        max={total}
        value={Math.min(total, Math.round(until))}
        onChange={(e) => {
          toggle(false);
          pos.current = +e.target.value;
          setUntil(pos.current);
        }}
      />
      <MotionPlot rows={rows} t={t} at={Math.min(total, until)} total={total} />
      <p className="lab-note">{t.traceHelp}</p>
    </div>
  );
}

function Histogram({ rows, t }) {
  const max = Math.max(1, ...rows.flatMap((r) => r.bins));
  return (
    <div className="lab-panel">
      <h2>{t.intervals}</h2>
      <div className="lab-bars" role="list">
        {BIN_LABELS.map((label, i) => (
          <div key={label} role="listitem">
            <div className="lab-barsets">
              {rows.map((r, n) => (
                <i
                  key={n}
                  style={{
                    height: r.bins[i]
                      ? Math.max(2, (100 * r.bins[i]) / max) + "%"
                      : "0%",
                  }}
                />
              ))}
            </div>
            <b>{label}</b>
            {rows.map((r, n) => (
              <span key={n}>
                {rows.length > 1 ? (n ? "B " : "A ") : ""}
                {r.bins[i]}
              </span>
            ))}
          </div>
        ))}
      </div>
      <p className="lab-note">{t.percentileHelp}</p>
    </div>
  );
}

function Report({ rows, t, notify }) {
  const [pending, setPending] = useState(false);
  const [privateMode, redact] = useState(true);
  const pair = comparison(...rows);
  async function exportAs(ext) {
    if (pending) return;
    setPending(true);
    try {
      const blob = await makeExport(rows, ext, t, privateMode);
      download(blob, ext);
      notify(t.downloadStarted);
    } catch {
      notify(t.exportFailed);
    } finally {
      setPending(false);
    }
  }
  const metrics = [
    [t.duration, (r) => r.duration / 1000],
    [t.frequency, (r) => r.hz],
    [t.movements, (r) => r.moves],
    [t.samples, sampleCount],
    [t.active, (r) => r.conditions && r.conditions.activeMs / 1000],
    [t.repeats, repeats],
    [t.gaps, (r) => r.gaps],
    [t.tied, (r) => r.tied],
    ...["P50", "P95", "P99", t.highPercentile].map((p, i) => [
      p + t.milliseconds,
      (r) => r.intervals[i],
    ]),
  ];
  return (
    <>
      <div className="lab-panel">
        <h2>{t.sampleTitle}</h2>
        <div className="lab-grades">
          {rows.map((r, i) => (
            <section key={i}>
              <b>{i ? "B" : "A"}</b>
              <Grade report={r} t={t} />
              <p className="lab-note">{setupText(r, t)}</p>
            </section>
          ))}
        </div>
        {pair && (
          <div className="lab-warning" role="status">
            <strong>{pair.comparable ? t.comparable : t.caution}</strong>
            {!!pair.changed.length && (
              <p className="lab-note">{t.different} · {pair.changed.map((k) => t.fields[fields.indexOf(k)]).join(", ")}</p>
            )}
          </div>
        )}
        <p className="lab-note">{t.qualityHint}</p>
      </div>
      <div className="lab-panel">
        <div className="lab-row">
          <h2>
            <Download size={25} />
            {t.export}
          </h2>
          {["json", "csv", "png", "pdf"].map((ext) => (
            <button
              key={ext}
              className="lab-btn"
              disabled={pending}
              onClick={() => exportAs(ext)}
            >
              {ext.toUpperCase()}
            </button>
          ))}
        </div>
        <button className="lab-btn" role="switch" aria-checked={privateMode}
          disabled={pending} onClick={() => redact(!privateMode)}>
          <i className="lab-switch" />{t.privateMode}
        </button>
        <p className="lab-note">{privateMode ? t.privacy : t.includeSetup}</p>
        <details className="lab-preview">
          <summary>{privateMode ? t.excluded : t.included}</summary>
          {rows.map((r, i) => (
            <p key={i}>{i ? "B" : "A"} · {setupText(r, t, true)}</p>
          ))}
        </details>
      </div>
      <div className="lab-panel">
        <table>
          <thead>
            <tr>
              <th>{t.metric}</th>
              {rows.map((r, i) => (
                <th key={i}>{i ? "B" : "A"}</th>
              ))}
              {pair && <th>Δ B − A</th>}
            </tr>
          </thead>
          <tbody>
            {metrics.map(([label, fn]) => (
              <tr key={label}>
                <th scope="row">{label}</th>
                {rows.map((r, i) => (
                  <td key={i}>{readout(fn(r))}</td>
                ))}
                {pair && (
                  <td>{fn(rows[0]) == null || fn(rows[1]) == null
                    ? "—"
                    : Number((fn(rows[1]) - fn(rows[0])).toFixed(3))}</td>
                )}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <Histogram rows={rows} t={t} />
      {rows.some((r) => r.trace.length > 0) && (
        <Replay rows={rows} t={t} key={rows.map((r) => r.created).join("-")} />
      )}
      {rows.map((r, i) => (
        <div className="lab-panel" key={i}>
          <h2>
            {i ? "B" : "A"} · {t.input}
          </h2>
          <table>
            <thead>
              <tr>
                {t.buttonHeadings.map((label) => (
                  <th key={label}>{label}</th>
                ))}
                <th>≤40{t.milliseconds.replace(/^,/, "")}</th>
              </tr>
            </thead>
            <tbody>
              {r.buttons.map((b, j) => (
                <tr key={j}>
                  <th scope="row">{keys(t)[j]}</th>
                  {b.map((v, k) => (
                    <td key={k}>{v}</td>
                  ))}
                  <td>{readout(r.conditions?.repeats[j])}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <Wheel report={r} t={t} />
          <p className="lab-note">{t.clickHelp} {t.repeatHint}</p>
        </div>
      ))}
    </>
  );
}

export function Lab({ ui }) {
  const t = labMessages(ui.lang);
  const [tab, show] = useState(0);
  const [active, setActive] = useState(false);
  const [result, setResult] = useState(latest);
  const [primary, pick] = useState(null);
  const [other, compare] = useState(null);
  const [slot, setSlot] = useState(latest?.conditions?.slot ?? 1);
  const { reports, save, status, reload } = useReports(ui);
  const stop = useRef(null);
  const saved = !!result && reports.some((r) => r.created === result.created);
  const unsaved = !!result && !saved;
  const options = unsaved ? [result, ...reports] : reports;
  const selected = options.find((r) => r.created === primary) ?? result ?? reports[0];
  const second = options.find((r) => r.created === other && r.created !== selected?.created);
  const pixel = pixelText(ui.lang);
  const labels = [...t.tabs, pixel.tab];
  const date = (r) =>
    (r.conditions ? t.fields[0] + " " + r.conditions.slot + " · " : "") +
    new Date(r.created).toLocaleString(t.locale) +
    "  ·  " +
    (r.duration / 1000).toFixed(1) +
    t.durationSuffix;
  function navigate(i) {
    if (tab === i) return;
    if (active) stop.current?.("switch");
    show(i);
  }
  useEffect(() => {
    if (ui.startLabQuick) navigate(0);
  }, [ui.startLabQuick]);
  useEffect(() => {
    if (ui.labReport == null || status === "loading" || status === "saving") return;
    navigate(2);
    if (options.some((r) => r.created === ui.labReport)) {
      pick(ui.labReport);
      compare(null);
    } else ui.notify(t.notFound);
    ui.consumeLabReport?.();
  }, [ui.labReport, status]);
  useEffect(() => {
    if (status === "ready" && primary != null && !options.some((r) => r.created === primary)) {
      pick(null);
      compare(null);
    }
  }, [status, reports]);
  function measured(r) {
    setResult(r);
    pick(null);
    compare(null);
  }
  async function persist() {
    if (!result || saved || status !== "ready") return;
    if (
      reports.length >= MAX_HISTORY &&
      !(await ui.confirm({
        title: t.overwriteOldest,
        body: t.capacity,
        buttons: [
          [t.cancel, false],
          [t.replace, true],
        ],
      }))
    )
      return;
    if (await save([result, ...reports].slice(0, MAX_HISTORY))) {
      ui.notify(t.saved);
    }
  }
  async function remove() {
    if (
      status !== "ready" ||
      !selected ||
      !(await ui.confirm({
        title: t.confirmDelete,
        body: date(selected),
        buttons: [
          [t.cancel, false],
          [t.remove, true],
        ],
      }))
    )
      return;
    if (await save(reports.filter((r) => r.created !== selected.created))) {
      if (result?.created === selected.created) {
        latest = null;
        setResult(null);
      }
      pick(null);
      compare(null);
    }
  }
  return (
    <div className="silune-lab">
      <GlassTabs
        compact
        disableMotion={!ui.animate}
        className="tabs lab-tabs"
        surface="liquid"
        highlightClassName="lens"
        aria-label="Silune Lab"
        value={String(tab)}
        onValueChange={(v) => navigate(+v)}
        options={labels.map((label, i) => ({ label, value: String(i) }))}
      />
      {tab === 0 && !active && <RecordingLab ui={ui} />}
      {tab === 0 && (
        <Measurement
          {...{ t, active, setActive, result, stop, saved, persist, status, ui, slot, setSlot }}
          onResult={measured}
          review={() => {
            pick(null);
            compare(null);
            navigate(2);
          }}
        />
      )}
      {tab === 0 && !active && status === "unavailable" && (
        <div className="lab-row">
          <p role="alert">{t.offline}</p>
          <button className="lab-btn" onClick={reload}>{t.retry}</button>
        </div>
      )}
      {tab === 1 && <Display t={t} ui={ui} />}
      {tab === 3 && <PixelTest ui={ui} t={pixel} />}
      {tab === 2 && (
        <>
          <div className="lab-panel">
            <div className="lab-row">
              <h2>
                {t.localTests} · {reports.length}/{MAX_HISTORY}
              </h2>
              {unsaved && (
                <button
                  className="lab-btn lab-primary"
                  disabled={status !== "ready"}
                  onClick={persist}
                >
                  <Save size={20} />
                  {t.saveLatest}
                </button>
              )}
            </div>
            {status === "loading" && <p role="status">{t.loading}</p>}
            {status === "unavailable" && (
              <div className="lab-row">
                <p role="alert">{t.offline}</p>
                <button className="lab-btn" onClick={reload}>
                  {t.retry}
                </button>
              </div>
            )}
            {selected ? (
              <>
                <div className="lab-row">
                  <label>
                    A · {t.before}
                    <select
                      value={selected.created}
                      onChange={(e) => {
                        pick(+e.target.value);
                        compare(null);
                      }}
                    >
                      {options.map((r) => (
                        <option key={r.created} value={r.created}>
                          {r === result && unsaved ? t.unsaved + " · " : ""}
                          {date(r)}
                        </option>
                      ))}
                    </select>
                  </label>
                  <button
                    className="lab-btn"
                    disabled={
                      status !== "ready" || (selected === result && unsaved)
                    }
                    aria-label={t.deleteSelection}
                    onClick={remove}
                  >
                    <Trash2 size={22} />
                  </button>
                </div>
                <div className="lab-row">
                  <label>
                    B · {t.after}
                    <select
                      value={second?.created ?? ""}
                      disabled={options.every(
                        (r) => r.created === selected.created,
                      )}
                      onChange={(e) =>
                        compare(e.target.value ? +e.target.value : null)
                      }
                    >
                      <option value="">{t.compare}</option>
                      {options
                        .filter((r) => r.created !== selected.created)
                        .map((r) => (
                          <option key={r.created} value={r.created}>
                            {r === result && unsaved ? t.unsaved + " · " : ""}
                            {date(r)}
                          </option>
                        ))}
                    </select>
                  </label>
                  {second && (
                    <button className="lab-btn" onClick={() => {
                      pick(second.created);
                      compare(selected.created);
                    }}>{t.swap}</button>
                  )}
                </div>
                <p className="lab-note">{t.localHint}</p>
              </>
            ) : (
              status === "ready" && (
                <div className="lab-row">
                  <p>{t.firstReport}</p>
                  <button className="lab-btn" onClick={() => navigate(0)}>
                    {t.goMouse}
                  </button>
                </div>
              )
            )}
          </div>
          {selected && (
            <Report
              key={selected.created + "/" + second?.created}
              rows={second ? [selected, second] : [selected]}
              t={t}
              notify={ui.notify}
            />
          )}
        </>
      )}
    </div>
  );
}
