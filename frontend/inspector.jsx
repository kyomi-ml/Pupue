import React, { useEffect, useRef, useState } from "react";
import { RotateCcw, Mouse, Monitor, Move3d } from "lucide-react";
import { ModelDialog, themes } from "./studio";
import { Select, Action } from "./controls";
import { tr } from "./locale.mjs";

export function deviceTitle(ui) {
  if (window.preview) return "Finalmouse ULX";
  const single = ui.devices.mice?.length === 1 ? ui.devices.mice[0].name : "";
  if (!ui.s.standalone || ui.s.lastProbe?.mouse)
    return ui.lang === "ru" ? "Мышь через плату" : "Controller mouse";
  return single || (ui.lang === "ru" ? "Устройства ввода" : "Input devices");
}
function autoStyle(title) {
  if (/superlight/i.test(title)) return "superlight";
  if (/viper/i.test(title)) return "viper";
  if (/zowie/i.test(title)) return "zowie";
  if (/lamzu/i.test(title)) return "lamzu";
  if (/pulsar/i.test(title)) return "pulsar";
  if (/rival/i.test(title)) return "rival";
  if (/ulx|finalmouse/i.test(title)) return "ulx";
  return "generic";
}
export function Inspector({ ui, kind, onClose }) {
  const ru = ui.lang === "ru";
  const canvas = useRef(),
    scene = useRef(null),
    reset = useRef();
  const [failure, failed] = useState(false);
  const [mode, setMode] = useState(kind);
  const monitor = mode === "monitor";
  const style = ui.prefs.mouseTheme ?? "auto";
  const physical = deviceTitle(ui);
  const model = style === "auto" ? autoStyle(physical) : style;
  const label = monitor
    ? "ZOWIE XL2586X"
    : themes.find(([k]) => k === model)?.[1];
  useEffect(() => {
    let active = true;
    failed(false);
    const el = canvas.current;
    function lost(e) {
      e.preventDefault();
      if (active) failed(true);
    }
    el.addEventListener("webglcontextlost", lost);
    import("./hardware-scene.js")
      .then(({ attachScene }) => {
        if (active) scene.current = attachScene(el, mode, model, !ui.animate);
      })
      .catch(() => {
        if (active) failed(true);
      });
    return () => {
      active = false;
      clearTimeout(reset.current);
      el.removeEventListener("webglcontextlost", lost);
      scene.current?.dispose();
      scene.current = null;
    };
  }, [mode, model, ui.animate]);
  function up(e) {
    scene.current?.hold(0);
    if (e.currentTarget.hasPointerCapture(e.pointerId))
      e.currentTarget.releasePointerCapture(e.pointerId);
  }
  const caption = ru
    ? "Вращайте модель мышью или стрелками"
    : "Drag or use the arrow keys to rotate";
  return (
    <ModelDialog onClose={onClose} title={label} className="inspect3d">
      <div className="modelTools">
        <button aria-pressed={!monitor} onClick={() => setMode("mouse")}>
          <Mouse size={25} />
          {ru ? "Мышь" : "Mouse"}
        </button>
        <button aria-pressed={monitor} onClick={() => setMode("monitor")}>
          <Monitor size={25} />
          {tr("Монитор")}
        </button>
        <div className="projections">
          {[
            [ru ? "Спереди" : "Front", monitor ? 0 : Math.PI / 2, 0],
            [ru ? "Сбоку" : "Side", monitor ? Math.PI / 2 : 0, 0],
            [ru ? "Сверху" : "Top", 0, Math.PI / 2],
            [ru ? "Сзади" : "Rear", monitor ? Math.PI : -Math.PI / 2, 0],
          ].map(([label, yaw, pitch]) => (
            <button
              key={label}
              disabled={failure}
              onClick={() => scene.current?.project(yaw, pitch)}
            >
              {label}
            </button>
          ))}
        </div>
      </div>
      <div className="stage3d">
        <canvas
          key={mode + model + ui.animate}
          ref={canvas}
          aria-label={caption}
          tabIndex={0}
          style={{ opacity: failure ? 0 : 1 }}
          onPointerDown={(e) => {
            clearTimeout(reset.current);
            e.currentTarget.setPointerCapture(e.pointerId);
            scene.current?.hold(e.buttons);
          }}
          onPointerMove={(e) => {
            if (e.currentTarget.hasPointerCapture(e.pointerId))
              scene.current?.rotate(e.movementX * 0.01, e.movementY * 0.01);
          }}
          onPointerUp={up}
          onPointerCancel={up}
          onLostPointerCapture={() => scene.current?.hold(0)}
          onWheel={(e) => scene.current?.wheel(e.deltaY)}
          onContextMenu={(e) => e.preventDefault()}
          onKeyDown={(e) => {
            if (e.key.startsWith("Arrow")) {
              e.preventDefault();
              scene.current?.rotate(
                { ArrowLeft: -0.22, ArrowRight: 0.22 }[e.key] || 0,
                { ArrowUp: 0.2, ArrowDown: -0.2 }[e.key] || 0,
              );
            } else if (e.key === "Home") scene.current?.reset();
          }}
        />
        {failure && (
          <img
            src={monitor ? ui.pics.monitor : ui.pics.mouse}
            alt={ru ? "Иллюстрация" : "Illustration"}
          />
        )}
        <span className="hint3d">
          <Move3d size={23} />
          {failure
            ? ru
              ? "3D недоступно · иллюстрация"
              : "3D unavailable · illustration"
            : caption}
        </span>
        {!failure && (
          <Action
            onClick={() => scene.current?.reset()}
            title={ru ? "Сбросить" : "Reset"}
          >
            <RotateCcw />
          </Action>
        )}
      </div>
      <div className="modelFoot">
        <div>
          <h2>{label}</h2>
          <p>
            {!monitor && model === "ulx"
              ? "Lion M · 121.3 × 62 × 37 mm"
              : monitor
                ? "24.1″ · 1920 × 1080 · 540 Hz"
                : physical}
          </p>
        </div>
        {monitor ? (
          <span>
            {ui.devices.monitors
              ?.map((x) =>
                [x.width + " × " + x.height, x.hz ? x.hz + " Hz" : null]
                  .filter(Boolean)
                  .join(" · "),
              )
              .join(" / ")}
          </span>
        ) : (
          <Select
            id="viewer-style"
            name="Model"
            options={themes}
            value={style}
            change={(v) => ui.preference("mouseTheme", v)}
          />
        )}
      </div>
    </ModelDialog>
  );
}
