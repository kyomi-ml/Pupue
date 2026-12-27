import React, { useEffect, useRef, useState } from "react";
import { Maximize, X } from "lucide-react";

const colors = [
  "linear-gradient(90deg,black,white)",
  "#18191e", "#fff", "#000", "#f00", "#0f0", "#00f", "#808080",
  "#191919", "#e6e6e6",
  "linear-gradient(90deg,#000 0%,#fff 50%,#000 100%)",
  "#141414",
];
const sweep = 1;
const frames = 11;
const speeds = [120, 240, 480, 960, 1920];
const dynamic = (id) => id === sweep || id === frames;

function Pattern({ name, pattern, moving, speed }) {
  const bar = useRef(null);
  const position = useRef(0);
  useEffect(() => {
    position.current = 0;
  }, [pattern]);
  useEffect(() => {
    const node = bar.current;
    if (!node || !moving) return;
    let request;
    let last = null;
    let span;
    const measure = () => {
      const width = node.parentElement.getBoundingClientRect().width;
      span = Math.max(1, width - node.getBoundingClientRect().width);
    };
    const observer = new ResizeObserver(measure);
    observer.observe(node.parentElement);
    measure();
    // One visible surface and one callback at a time. A frame advances by
    // one tile per WebView callback. The sweep instead follows elapsed time.
    function tick(time) {
      if (pattern === frames) {
        const n = position.current;
        node.style.transform =
          "translate(" + (n % 8) * 100 + "%," + Math.floor(n / 8) * 100 + "%)";
        position.current = (n + 1) % 32;
      } else {
        const elapsed = last == null ? 0 : Math.max(0, time - last);
        const phase = (position.current + elapsed * speed / (1000 * span)) % 2;
        position.current = phase;
        node.style.transform = "translateX(" + (1 - Math.abs(phase - 1)) * (94 / 6) * 100 + "%)";
      }
      last = time;
      request = requestAnimationFrame(tick);
    }
    request = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(request);
      observer.disconnect();
    };
  }, [pattern, moving, speed]);
  return (
    <div className="lab-swatch" role="img" aria-label={name}
      style={{ background: colors[pattern] }}>
      {dynamic(pattern) && (
        <i key={pattern} ref={bar} className={pattern === frames ? "lab-tile" : "lab-stripe"} />
      )}
    </div>
  );
}

export function Display({ t, ui }) {
  const [pattern, change] = useState(0);
  const [open, show] = useState(false);
  const [moving, play] = useState(false);
  const [speed, setSpeed] = useState(480);
  const [monitor, choose] = useState(0);
  const [displays, refresh] = useState(ui.data.monitors);
  const [retry, setRetry] = useState(false);
  const dialog = useRef(null);
  const transferred = useRef(false);
  const timer = useRef(null);
  const native = !!window.chrome?.webview && !window.preview;
  const call = ui.call;
  const labels = t.patterns;
  const autoplay = ui.animate && !ui.prefs?.pauseWave;
  const target = displays.find((m) => m.index === monitor);

  function refreshDisplays() {
    if (native) call("monitors").then((r) => {
      if (Array.isArray(r.monitors)) refresh(r.monitors);
    }).catch(() => ui.notify(t.displayError));
  }
  async function restore() {
    if (!transferred.current) return;
    transferred.current = false;
    try {
      await call("labRestore");
      setRetry(false);
    } catch {
      transferred.current = true;
      setRetry(true);
      ui.notify(t.displayError);
    }
  }
  useEffect(() => {
    const node = dialog.current;
    const cancel = () => {
      node.close();
      choose(0);
      refreshDisplays();
    };
    const hide = () => {
      if (document.hidden) {
        play(false);
        node.close();
      }
    };
    refreshDisplays();
    window.addEventListener("silune-lab-close", cancel);
    document.addEventListener("visibilitychange", hide);
    return () => {
      window.removeEventListener("silune-lab-close", cancel);
      document.removeEventListener("visibilitychange", hide);
      clearTimeout(timer.current);
      restore();
    };
  }, [call]);
  useEffect(() => {
    if (!autoplay) play(false);
  }, [autoplay]);

  function select(index) {
    change(index);
    play(index === sweep && autoplay && !document.hidden);
  }
  const next = () => select((pattern + 1) % labels.length);
  function controls() {
    const node = dialog.current;
    node.removeAttribute("data-idle");
    clearTimeout(timer.current);
    timer.current = setTimeout(() => node.setAttribute("data-idle", ""), 1500);
  }
  async function expand() {
    const node = dialog.current;
    if (node.open || retry) return;
    node.showModal();
    show(true);
    controls();
    if (!target || !native) return;
    const { index, width, height } = target;
    transferred.current = true;
    try {
      const reply = await call("labDisplay", { index, width, height });
      if (!reply.active) throw Error("Display unavailable");
    } catch {
      node.close();
      restore();
      refreshDisplays();
      ui.notify(t.displayError);
    }
  }
  const view = (full) => (
    <Pattern name={labels[pattern]} pattern={pattern} speed={speed} moving={moving && open === full} />
  );
  return (
    <div className="lab-panel">
      <div className="lab-row">
        <h2>{labels[pattern]}</h2>
        {pattern === sweep && (
          <select className="lab-btn" aria-label={t.motionMetrics[0]} value={speed}
            onChange={(e) => setSpeed(+e.target.value)}>
            {speeds.map((n) => <option key={n} value={n}>{n} px/{t.second}</option>)}
          </select>
        )}
        {dynamic(pattern) && (
          <button className="lab-btn" aria-pressed={moving} onClick={() => play(!moving)}>
            {moving ? t.pause : t.play}
          </button>
        )}
      </div>
      {view(false)}
      <div className="lab-patterns">
        {labels.map((label, i) => (
          <button key={i} aria-pressed={i === pattern} className="lab-btn" onClick={() => select(i)}>
            <i style={{ background: colors[i] }} />
            {label}
          </button>
        ))}
      </div>
      <div className="lab-row">
        {native && (
          <label>
            {t.tabs[1]}
            <select value={target?.index ?? 0} onFocus={refreshDisplays} onChange={(e) => choose(+e.target.value)}>
              <option value={0}>{t.windowed}</option>
              {displays.map(({ index, width, height, hz }) => (
                <option key={index} value={index}>{index} · {width}×{height}{hz ? " · " + hz + " Hz" : ""}</option>
              ))}
            </select>
          </label>
        )}
        <button className="lab-btn lab-primary" onClick={retry ? restore : expand}>
          <Maximize size={21} />
          {retry ? t.retry : target ? t.fields[6] : t.fill}
        </button>
      </div>
      <p className="lab-note">{t.displayHelp} {pattern === frames ? t.frameHint : t.screenHint}</p>
      <dialog ref={dialog} className="lab-screen" aria-label={labels[pattern]}
        onPointerMove={controls}
        onClose={() => {
          clearTimeout(timer.current);
          show(false);
          restore();
        }}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "ArrowRight") next();
          if (e.key === "ArrowLeft") select((pattern + labels.length - 1) % labels.length);
          if (e.key === " " && dynamic(pattern) && e.target === dialog.current.firstElementChild) {
            e.preventDefault();
            play(!moving);
          }
        }}>
        <button aria-label={t.nextPattern} onClick={next}>{view(true)}</button>
        <button className="lab-screen-exit" aria-label={t.close} onClick={() => dialog.current.close()}>
          <X size={25} />
        </button>
      </dialog>
    </div>
  );
}
