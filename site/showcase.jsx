import { useEffect, useRef, useState } from "react";
import { ArrowUpRight, CirclePause, Monitor, Mouse, SlidersHorizontal, RotateCcw, Sun, Waves } from "lucide-react";
import { GlassTabs } from "../frontend/glass/glass-tabs";
import { links } from "./catalog.mjs";
import { Illustration } from "./artwork.jsx";

function useLessMotion() {
  const [less, set] = useState(false);
  useEffect(() => {
    const media = matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => set(media.matches);
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);
  return less;
}

// Draw the fine strands into a single backing surface. A CSS transform moves
// it as one piece while the pointer moves, with no idle draw loop.
function Interference() {
  const ref = useRef(null);
  useEffect(() => {
    const canvas = ref.current;
    const c = canvas.getContext("2d");
    if (!c) return;
    const draw = () => {
      const w = canvas.width = Math.round(canvas.clientWidth * Math.min(devicePixelRatio, 2));
      const h = canvas.height = Math.round(canvas.clientHeight * Math.min(devicePixelRatio, 2));
      c.scale(w / 960, h / 420);
      for (let i = 0; i < 76; i++) {
        c.beginPath();
        c.moveTo(-2, 200 + i * 0.9);
        c.bezierCurveTo(170, 100 - i * 1.4, 195, 427 - 1.2 * i, 450, 225 - i * .8);
        c.bezierCurveTo(746, 45 + i * 1.92, 750, 305 + i * 2.45, 995, 223 - .8 * i);
        c.strokeStyle = "rgba(228,235,248," + (.07 + .42 * (i / 76) ** 2) + ")";
        c.lineWidth = .64;
        c.stroke();
      }
    };
    const observer = new ResizeObserver(draw);
    observer.observe(canvas);
    return () => observer.disconnect();
  }, []);
  return <canvas aria-hidden="true" className="strands" ref={ref} />;
}

export function Showcase({ lang, id }) {
  const t = (en, ru) => lang === "ru" ? ru : en;
  const { asset, link } = links(lang, id);
  const [tab, change] = useState("mouse");
  const [light, illuminate] = useState(70);
  const [zoom, setZoom] = useState(100);
  const [wave, toggle] = useState(true);
  const [opaque, solid] = useState(false);
  const [motion, animate] = useState(true);
  const reduced = useLessMotion();
  const calm = reduced || !motion;
  const frame = useRef(0);
  const target = useRef(null);
  const drag = useRef(null);
  useEffect(() => () => cancelAnimationFrame(frame.current), []);
  const moveLight = (x, y) => {
    cancelAnimationFrame(frame.current);
    frame.current = requestAnimationFrame(() => {
      const host = target.current;
      if (!host) return;
      const rect = host.getBoundingClientRect();
      const clamp = (n) => Math.max(-1, Math.min(1, n));
      const dx = x == null ? 0 : clamp(2 * (x - rect.left) / rect.width - 1);
      const dy = y == null ? 0 : clamp(2 * (y - rect.top) / rect.height - 1);
      host.style.setProperty("--hx", dx * 23 + "%");
      host.style.setProperty("--hy", dy * 14 + "%");
      host.style.setProperty("--drift", dx * 18 + "px");
    });
  };
  function dragZoom(e) {
    const held = drag.current;
    if (held?.pointer === e.pointerId)
      setZoom(Math.max(75, Math.min(125, Math.round(held.zoom + (e.clientX - held.x) * .15))));
  }
  function reset() {
    illuminate(70);
    setZoom(100);
    solid(false);
    toggle(true);
    animate(true);
    change("mouse");
    moveLight(null);
  }
  const mouse = tab !== "display";
  const model = mouse ? "Finalmouse ULX" : "ZOWIE XL2586X";
  const editorLink = id === "features" || id === "lab" ? "#editor" : link("features");
  const controls = [
    { value: "mouse", label: t("Mouse", "Мышь"), icon: <Mouse /> },
    { value: "display", label: t("Display", "Экран"), icon: <Monitor /> },
    { value: "profile", label: t("Profile", "Профиль"), icon: <SlidersHorizontal /> },
  ];
  return <div className={"app-frame" + (opaque ? " solid" : "") + (calm ? " still" : "")}>
    <div className="bar">
      <div className="lights" aria-hidden="true"><i /><i /><i /></div>
      <GlassTabs compact aria-label={t("Preview mode", "Вид демонстрации")} value={tab}
        onValueChange={(v) => { change(v); moveLight(null); }}
        options={controls} className="scope" surface="liquid" highlightClassName="lens"
        disableMotion={calm} />
      <span className="bar-title">{t("Web demo", "Веб-демо")}</span>
    </div>
    <div className="instrument">
      <div className="stage" ref={target} style={{ "--intensity": light / 100, "--zoom": zoom / 100 }}
        onPointerMove={(e) => {
          if (!calm) moveLight(e.clientX, e.clientY);
          dragZoom(e);
        }}
        onPointerUp={dragZoom}
        onPointerDown={(e) => {
          if (!e.isPrimary || e.button !== 0) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          drag.current = { pointer: e.pointerId, zoom, x: e.clientX };
        }}
        onLostPointerCapture={() => { drag.current = null; }}
        onPointerLeave={() => moveLight(null)}>
        {wave && <Interference />}
        <Illustration key={mouse ? "mouse" : "monitor"} name={mouse ? "ulx" : "zowie"} asset={asset}
          alt={model} aria-hidden={false} sizes="(max-width: 860px) 94vw, (max-width: 1450px) 56vw, 810px"
          className={mouse ? "silhouette" : "silhouette monitor"} draggable="false" />
      </div>
      <div className="inspector">
        <div className="setting-top">
          <div className="heading-mini">{tab === "profile" ? t("Appearance", "Оформление") : model}</div>
          <button type="button" className="icon-btn" onClick={reset} title={t("Reset demo", "Сбросить демо")}
            aria-label={t("Reset demo", "Сбросить демо")}><RotateCcw /></button>
        </div>
        {tab === "profile" ?
          <div className="toggles">
            {[
              [t("Silver wave", "Волна"), wave, toggle, Waves],
              [t("Solid panels", "Плотный фон"), opaque, solid, Sun],
              [t("Follow pointer", "Следовать за курсором"), !calm, animate, CirclePause],
            ].map(([label, checked, action, Icon]) =>
              <button type="button" key={label} role="switch" aria-checked={checked} className="toggle"
                disabled={action === animate && reduced} onClick={() => action(!checked)}>
                <Icon /> {label}<span aria-hidden="true" /></button>)}
          </div> :
          <div className="sliders">
            <label>{t("Lighting", "Освещение")}<span>{light}%</span>
              <input aria-label={t("Lighting", "Освещение")} type="range" min="0" max="100" value={light}
                onChange={(e) => illuminate(e.target.valueAsNumber)} /></label>
            <label>{t("Zoom", "Масштаб")}<span>{zoom}%</span>
              <input aria-label={t("Zoom", "Масштаб")} type="range" min="75" max="125" value={zoom}
                onChange={(e) => setZoom(e.target.valueAsNumber)} /></label>
          </div>}
        <a className="studio-link text-link" href={tab === "profile" ? editorLink : link("devices/" + (mouse ? "ulx" : "xl2586x"))}>
          {tab === "profile" ? t("See editor features", "Возможности редактора") : t("Check device status", "Статус устройства")} <ArrowUpRight />
        </a>
      </div>
    </div>
  </div>;
}
