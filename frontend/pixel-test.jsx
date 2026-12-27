import React from "react";
import { Check, ChevronDown, Crosshair, Info, MousePointer2, Play, RotateCcw, Square } from "lucide-react";
import { tr } from "./locale.mjs";
import copy from "./locales/pixel.json" with { type: "json" };

const phases = ["background", "outside", "center", "cleared", "repeat", "after"];
export const pixelText = (lang) => Object.hasOwn(copy, lang) ? copy[lang] : copy.en;

function Conditions({ value }) {
  if (!value) return null;
  return <div className="pixel-spec">
    <span>{tr("Дисплей")} {value.monitor}</span>
    <span>{value.width} × {value.height} px</span>
    <span>X {value.x} · Y {value.y}</span>
    <span>{value.rgb} · Δ &lt; {value.tolerance}</span>
  </div>;
}

function RemovalTiming({ removals, clicks, t, ms, expanded }) {
  if (!Array.isArray(removals) || removals.length !== 2) return null;
  const signed = ({ lastClickMs: n }, index) => {
    if (n == null) return "—";
    // Click receipt and removal can fall in the same millisecond.
    // The following blank phase keeps the exact ordering in that case.
    if (n === 0) return clicks[index === 0 ? 3 : 5] > 0 ? t.justAfter : t.justBefore;
    return (n < 0 ? "−" : "+") + ms(Math.abs(n));
  };
  const rows = [
    ["clearSentMs", t.clearSent],
    ["firstBlankMs", t.firstBlank],
    ["staleFrames", t.pendingFrames],
    ["queueMs", t.queueWait],
  ];
  return (
    <details className="pixel-timing" open={expanded || undefined}>
      <summary>
        <span>{t.lastClick}</span>
        <strong>{removals.map(signed).join("  /  ")}</strong>
        <ChevronDown size={20} aria-hidden />
      </summary>
      <p>{t.edgeHelp}</p>
      <dl>
        {rows.map(([key, label]) => <div key={key}>
          <dt>{label}</dt>
          {removals.map((r, i) => <dd key={i}>
            {key === "staleFrames" ? (r[key] ?? "—") : ms(r[key])}
          </dd>)}
        </div>)}
      </dl>
      <p>{t.writeHelp}</p>
    </details>
  );
}

function Results({ result, t, lang, current }) {
  const format = new Intl.NumberFormat(lang, { maximumFractionDigits: 2 });
  const ms = (n) => n == null ? "—" : format.format(n) + " " + t.ms;
  const { outcome, clicks, interval, firstMs, falseClicks } = result;
  const passed = outcome === "pass";
  const Icon = passed ? Check : Info;
  const details = ["pass", "falseClicks", "missed", "unverified"].includes(outcome);
  const changed = result.conditions && ["width", "height", "x", "y", "monitor", "rgb", "tolerance"]
    .some((key) => result.conditions[key] !== current?.[key]);
  return (
    <div className="lab-panel pixel-result">
      <h2 role="status"><Icon size={25} aria-hidden />{t[outcome] ?? t.interrupted}</h2>
      {changed && <Conditions value={result.conditions} />}
      {details && <>
        <dl className="pixel-summary">
          <div><dt>{t.first}</dt><dd>{firstMs.map(ms).join("  /  ")}</dd></div>
          <div><dt>{t.mean}</dt><dd>{ms(interval?.meanMs)}</dd></div>
          <div><dt>{t.falseClicks}</dt><dd>{falseClicks}</dd></div>
        </dl>
        <RemovalTiming removals={result.removals} clicks={clicks} t={t} ms={ms} expanded={falseClicks > 0} />
        <table className="pixel-table">
          <thead><tr><th scope="col">{t.title}</th><th scope="col">{t.frames}</th><th scope="col">{t.clicks}</th></tr></thead>
          <tbody>{phases.map((key, i) => {
            const target = i === 2 || i === 4;
            const failed = result.invalid[i] > 0 || result.frames[i] < 3 || (clicks[i] > 0) !== target;
            return <tr key={key} data-target={target}>
              <th scope="row"><small>0{i + 1}</small>{t[key]}</th>
              <td>{result.frames[i]}{result.invalid[i] > 0 && " / " + (result.frames[i] + result.invalid[i])}</td>
              <td>{failed && <span aria-label={t[outcome]}>! </span>}{clicks[i]}</td>
            </tr>;
          })}</tbody>
        </table>
        <p className="lab-note">{t.note}</p>
      </>}
    </div>
  );
}

export function PixelTest({ ui, t }) {
  const { s, lang, busy, dirty, command } = ui;
  const { conditions, last, active, blocked } = s.pixel ?? {};
  const reason = !s.pixel || s.standalone || window.preview ? "offline" : dirty ? "dirty" : blocked;
  const Icon = active ? Square : last ? RotateCcw : Play;
  const title = active ? t.cancel : last ? t.again : t.launch;
  const completed = !active && last;
  return (
    <div className="pixel-test">
      <div className="lab-panel">
        <div className="lab-row">
          <h2><Crosshair size={25} aria-hidden />{t.title}</h2>
          <button className="lab-btn lab-primary" disabled={busy || (!active && !!reason)}
            aria-describedby="pixel-instructions"
            onClick={() => command(active ? "pixelCancel" : "pixelStart", active)}>
            <Icon size={18} aria-hidden />{title}
          </button>
        </div>
        <p id="pixel-instructions">{active ? t.ready : t.intro}</p>
        <Conditions value={conditions} />
        {reason && !active ? <div className="lab-row pixel-info">
          <Info size={20} aria-hidden />
          <p role="status">{t[reason]}</p>
          {reason === "gate" && <button className="lab-btn" onClick={() => ui.go(1)}>{tr("Цветовой триггер")}</button>}
        </div> : <div className="pixel-info">
          <MousePointer2 size={20} aria-hidden />
          <p>{t.early} {t.still}</p>
        </div>}
      </div>
      {completed && <Results result={last} t={t} lang={lang} current={conditions} />}
    </div>
  );
}
