import { useEffect, useRef, useState } from "react";
import { RotateCcw, Activity, Play, Square, ArrowUpRight } from "lucide-react";
import { links } from "./catalog.mjs";

const zero = () => ({ moves: 0, clicks: 0, wheel: 0 });

export function Trace({ lang, id }) {
  const t = (en, ru) => lang === "ru" ? ru : en;
  const [active, setActive] = useState(false);
  const area = useRef(null);
  const plot = useRef(null);
  const series = useRef([]);
  const counts = useRef(zero());
  const [readout, setReadout] = useState(zero);
  const [hasRun, setRun] = useState(false);
  function reset() {
    counts.current = zero();
    series.current = [];
    setReadout(zero());
    setRun(false);
    const canvas = plot.current;
    canvas?.getContext("2d")?.clearRect(0, 0, canvas.width, canvas.height);
  }
  useEffect(() => {
    const host = area.current;
    const canvas = plot.current;
    const c = canvas.getContext("2d");
    let frame = 0;
    let continuous = false;
    function draw() {
      frame = 0;
      setReadout({ ...counts.current });
      if (!c) return;
      c.clearRect(0, 0, canvas.width, canvas.height);
      const points = series.current;
      if (!points.length) return;
      const ratio = Math.min(2, devicePixelRatio);
      c.lineCap = c.lineJoin = "round";
      c.strokeStyle = "#f3f5ff";
      c.fillStyle = "white";
      c.lineWidth = ratio * 1.65;
      c.beginPath();
      for (const [x, y, join] of points) {
        const a = x * canvas.width, b = y * canvas.height;
        if (join) c.lineTo(a, b); else c.moveTo(a, b);
      }
      c.stroke();
      const last = points.at(-1);
      c.beginPath();
      c.arc(last[0] * canvas.width, last[1] * canvas.height, 4 * ratio, 0, Math.PI * 2);
      c.fill();
    }
    function schedule() {
      if (!frame) frame = requestAnimationFrame(draw);
    }
    const observer = new ResizeObserver(() => {
      const ratio = Math.min(2, devicePixelRatio);
      canvas.width = host.clientWidth * ratio;
      canvas.height = host.clientHeight * ratio;
      schedule();
    });
    observer.observe(host);
    function pointer(e) {
      if (!e.isPrimary) return;
      const r = host.getBoundingClientRect();
      // Touch and pen can retain implicit capture after leaving the grid.
      if (e.clientX < r.left || e.clientX >= r.right ||
          e.clientY < r.top || e.clientY >= r.bottom) {
        leave();
        return;
      }
      if (e.type === "pointermove") counts.current.moves++;
      else {
        if (e.button !== 0) e.preventDefault();
        counts.current.clicks++;
      }
      series.current.push([(e.clientX - r.left) / r.width, (e.clientY - r.top) / r.height, continuous]);
      if (series.current.length > 720) series.current.shift();
      continuous = true;
      schedule();
    }
    function leave() { continuous = false; }
    function preventMenu(e) { e.preventDefault(); }
    function roll(e) {
      if (e.metaKey || e.ctrlKey) return;
      e.preventDefault();
      counts.current.wheel++;
      schedule();
    }
    function visibility() {
      if (document.hidden) setActive(false);
    }
    if (active) {
      host.addEventListener("pointermove", pointer);
      host.addEventListener("pointerdown", pointer);
      host.addEventListener("pointerleave", leave);
      host.addEventListener("contextmenu", preventMenu);
      host.addEventListener("auxclick", preventMenu);
      host.addEventListener("wheel", roll, { passive: false });
      document.addEventListener("visibilitychange", visibility);
    }
    return () => {
      host.removeEventListener("pointermove", pointer);
      host.removeEventListener("pointerdown", pointer);
      host.removeEventListener("pointerleave", leave);
      host.removeEventListener("contextmenu", preventMenu);
      host.removeEventListener("auxclick", preventMenu);
      host.removeEventListener("wheel", roll);
      document.removeEventListener("visibilitychange", visibility);
      observer.disconnect();
      cancelAnimationFrame(frame);
    };
  }, [active]);
  const actions = [
    [t("Moves", "Движения"), readout.moves],
    [t("Presses", "Нажатия"), readout.clicks],
    [t("Scroll events", "Прокрутка"), readout.wheel],
  ];
  return <div className="lab-demo">
    <div className="lab-copy">
      {id === "home" ? <h2>{t("Try the mouse test", "Проверка мыши")}</h2> :
        <h1>{t("Browser mouse test", "Тест мыши в браузере")}</h1>}
      <p>{t(
        "Start the test, then move, press or scroll inside the grid. A trackpad or a finger works too.",
        "Запустите тест и проведите курсором по сетке, нажмите кнопку или прокрутите колесо. Подойдёт и трекпад, и касание.",
      )}</p>
      <p>{t(
        "The counters show browser events. The browser may combine movements, so these counts cannot establish a USB polling rate.",
        "Счётчики показывают события браузера. Он может объединять движения, поэтому по ним нельзя измерить частоту опроса USB.",
      )}</p>
      <div className="actions">
        <button type="button" className="button primary" aria-controls="pad" aria-pressed={active}
          onClick={() => { setActive(!active); setRun(true); }}>
          {active ? <Square /> : <Play />}
          {active ? t("Pause test", "Пауза") : hasRun ? t("Resume test", "Продолжить") : t("Start test", "Начать тест")}
        </button>
        <button type="button" className="button secondary" onClick={() => { setActive(false); reset(); }}
          disabled={!hasRun && !active}><RotateCcw />{t("Clear data", "Очистить")}</button>
      </div>
      <a className="text-link" href={links(lang, id).link(id === "home" ? "lab" : "benchmarks")}>
        {id === "home" ? t("Open Silune Lab", "Открыть Silune Lab") : t("Read test results", "Результаты тестов")} <ArrowUpRight />
      </a>
      {hasRun && !active && (readout.moves || readout.clicks || readout.wheel) > 0 && (
        <p className="lab-next">{t(
          "To compare runs and export charts in Silune, open Lab in developer settings.",
          "Чтобы сравнить тесты и сохранить графики в Silune, откройте Lab в настройках разработчика.",
        )} <a className="text-link" href={links(lang, id).link("download")}>
          {t("Download Silune", "Скачать Silune")} <ArrowUpRight />
        </a></p>
      )}
    </div>
    <div className="trace-display">
      <div className="trace-header">
        <span><Activity />Silune Lab</span>
        <span role="status">{active ? t("Recording", "Идёт тест") : hasRun ? t("Paused", "На паузе") : t("Ready", "Готово")}</span>
      </div>
      <div id="pad" ref={area} className={"pad" + (active ? " active" : "")}
        role="region" aria-label={t("Mouse test grid", "Поле проверки мыши")}>
        <canvas aria-hidden="true" hidden={readout.moves + readout.clicks === 0} ref={plot} />
        {readout.moves + readout.clicks === 0 && <span className="pad-hint">
          {active ? t("Move here", "Двигайте здесь") : t("Test area", "Область теста")}</span>}
      </div>
      <dl className="numbers">{actions.map(([label, count]) =>
        <div key={label}><dt>{label}</dt><dd>{count}</dd></div>)}</dl>
    </div>
  </div>;
}
