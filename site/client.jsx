import { hydrateRoot } from "react-dom/client";
import { widgets } from "./widgets.jsx";

const root = document.documentElement;
for (const button of document.querySelectorAll("button[data-copy]")) {
  const status = button.nextElementSibling;
  const ru = root.lang === "ru";
  button.hidden = false;
  button.addEventListener("click", async () => {
    const value = button.dataset.copy;
    status.replaceChildren();
    try {
      await navigator.clipboard.writeText(value);
      status.textContent = ru ? "Скопировано" : "Copied";
    } catch {
      const field = document.createElement("input");
      field.readOnly = true;
      field.value = value;
      const label = ru ? "Скопируйте вручную" : "Copy manually";
      field.setAttribute("aria-label", label);
      status.append(label, field);
      field.focus();
      field.select();
    }
  });
}
for (const host of document.querySelectorAll("[data-widget]")) {
  const name = host.dataset.widget;
  const Widget = widgets[name];
  hydrateRoot(host, <Widget id={root.dataset.page} lang={root.lang} />, { identifierPrefix: name });
}

for (const trigger of document.querySelectorAll("[data-open]")) {
  const dialog = document.getElementById(trigger.dataset.open);
  const video = dialog.querySelector("video");
  trigger.addEventListener("click", () => {
    dialog.showModal();
    trigger.setAttribute("aria-expanded", "true");
    if (video) video.play().catch(() => video.focus());
  });
  dialog.addEventListener("click", (e) => {
    if (e.target.closest("[data-close]")) dialog.close();
    if (e.target !== dialog) return;
    const rect = dialog.getBoundingClientRect();
    if (e.clientX < rect.left || e.clientX > rect.right || e.clientY < rect.top || e.clientY > rect.bottom)
      dialog.close();
  });
  dialog.addEventListener("close", () => {
    trigger.setAttribute("aria-expanded", "false");
    video?.pause();
    trigger.focus({ preventScroll: true });
  });
}

// The opening ring changes only the backdrop of the second section. Keyboard
// focus, controls and scrolling never depend on the range of the animation.
const iris = document.querySelector('[data-page="home"] #test');
if (iris && "IntersectionObserver" in window) {
  const reduced = matchMedia("(prefers-reduced-motion: reduce), (width < 700px)");
  let visible = false;
  let raf = 0;
  function paint() {
    raf = 0;
    if (reduced.matches || document.hidden || !visible) return;
    const { top } = iris.getBoundingClientRect();
    const progress = Math.max(0, Math.min(1, (innerHeight - top) / (.86 * innerHeight)));
    iris.style.setProperty("--opening", (4 + 75 * progress) + "vmax");
  }
  function schedule() {
    if (visible && !document.hidden && !raf && !reduced.matches) raf = requestAnimationFrame(paint);
  }
  const observer = new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting;
    schedule();
  });
  observer.observe(iris);
  addEventListener("scroll", schedule, { passive: true });
  addEventListener("resize", schedule);
  document.addEventListener("visibilitychange", schedule);
  reduced.addEventListener("change", () => {
    if (reduced.matches) iris.style.removeProperty("--opening");
    else schedule();
  });
}
