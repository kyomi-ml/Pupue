import React, { useId, useLayoutEffect, useRef } from "react";

// Displace only the bevel of the compact lens. This is a fixed texture in
// layout coordinates, regenerated on size changes, never during a drag.
const textures = new Map();
function refractionMap(width, height, radius) {
  const key = [width, height, radius].join("/");
  if (textures.has(key)) return textures.get(key);
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const context = canvas.getContext("2d");
  if (!context) return null;
  const image = context.createImageData(width, height);
  const r = Math.min(radius, width / 2, height / 2);
  const bevel = Math.min(9, r);
  const clamp = (x, max) => Math.min(max - r, Math.max(r, x));
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const dx = x - clamp(x, width - 1);
      const dy = y - clamp(y, height - 1);
      const distance = Math.hypot(dx, dy);
      const depth = Math.max(0, Math.min(1, (r - distance) / bevel));
      const displacement = 119 * (1 - depth) ** 2 / Math.max(distance, 1);
      const i = (y * width + x) * 4;
      image.data[i] = 128 - dx * displacement;
      image.data[i + 1] = 128 - dy * displacement;
      image.data[i + 3] = 255;
    }
  }
  context.putImageData(image, 0, 0);
  const url = canvas.toDataURL();
  if (textures.size >= 8) textures.delete(textures.keys().next().value);
  textures.set(key, url);
  return url;
}

// The window uses CSS zoom. Keep the indicator, labels and pointer in the same
// layout space. Let Chromium interpolate transforms without rasterizing labels.
export function CompactLens({ value, orientation }) {
  const filter = "edge-" + useId().replace(/[^a-zA-Z0-9]/g, "");
  const map = useRef(null);
  const marker = useRef(null);
  const position = useRef(null);
  useLayoutEffect(() => {
    const lens = marker.current;
    const host = lens.parentElement;
    const vertical = orientation === "vertical";
    const offset = vertical ? "offsetTop" : "offsetLeft";
    const extent = vertical ? "offsetHeight" : "offsetWidth";
    let drag;
    let suppressClick = false;
    let imageSize;
    function move(x, y, stretch = 1) {
      lens.style.transform =
        "translate(" +
        x +
        "px," +
        y +
        "px) " +
        (vertical ? "scaleY(" : "scaleX(") +
        stretch +
        ")";
    }
    function sync(animate = false) {
      const current = host.querySelector(
        "[data-glass-highlight]",
      )?.parentElement;
      if (!current?.offsetWidth) {
        delete host.dataset.indicator;
        return;
      }
      drag = null;
      const ready = host.hasAttribute("data-indicator");
      lens.toggleAttribute("data-slide", animate && ready);
      lens.style.width = current.offsetWidth + "px";
      lens.style.height = current.offsetHeight + "px";
      const size = lens.style.width + lens.style.height;
      if (size !== imageSize && current.offsetWidth * current.offsetHeight < 120000) {
        imageSize = size;
        const url = refractionMap(current.offsetWidth, current.offsetHeight, vertical ? 19 : 15);
        if (url) {
          map.current.setAttribute("href", url);
          lens.style.setProperty("--refraction", "url(#" + filter + ")");
        }
      }
      move(current.offsetLeft, current.offsetTop);
      host.dataset.indicator = "";
    }
    position.current = sync;
    const axis = (e) => (vertical ? e.clientY : e.clientX);
    function down(e) {
      if (e.button !== 0 || !e.isPrimary || drag) return;
      suppressClick = false;
      const selected = host.querySelector(
        "[data-glass-highlight]",
      )?.parentElement;
      if (!selected?.contains(e.target)) return;
      const items = [
        ...host.querySelectorAll(":scope > button:not(:disabled)"),
      ];
      const rect = host.getBoundingClientRect();
      const scale = host[extent] / (vertical ? rect.height : rect.width);
      const box = lens.getBoundingClientRect();
      drag = {
        id: e.pointerId,
        items,
        start: axis(e),
        scale,
        from: (vertical ? box.top - rect.top : box.left - rect.left) * scale +
          (vertical ? host.scrollTop : host.scrollLeft),
        x: selected.offsetLeft,
        y: selected.offsetTop,
        marks: items.map((item) => item[offset]),
        moving: false,
      };
    }
    function follow(e) {
      if (drag?.id !== e.pointerId) return;
      const delta = axis(e) - drag.start;
      if (!drag.moving && Math.abs(delta) < 4) return;
      if (!drag.moving) {
        host.setPointerCapture(e.pointerId);
        lens.removeAttribute("data-slide");
        drag.moving = true;
      }
      const p = Math.max(
        drag.marks[0],
        Math.min(drag.marks.at(-1), drag.from + delta * drag.scale),
      );
      drag.last = p;
      move(vertical ? drag.x : p, vertical ? p : drag.y, 1.025);
    }
    function release(e) {
      if (drag?.id !== e.pointerId) return;
      const { moving, marks, last, items } = drag;
      drag = null;
      if (!moving) return;
      suppressClick = true;
      if (e.type === "pointerup") {
        const nearest = marks.reduce((a, b) =>
          Math.abs(last - a) <= Math.abs(last - b) ? a : b,
        );
        const item = items[marks.indexOf(nearest)];
        item.focus({ preventScroll: true });
        if (!item.querySelector("[data-glass-highlight]")) item.click();
      }
      sync(true);
    }
    function click(e) {
      if (suppressClick && e.detail) {
        e.preventDefault();
        e.stopPropagation();
        suppressClick = false;
      }
    }
    const observer = new ResizeObserver(() => sync());
    observer.observe(host);
    host.addEventListener("pointerdown", down);
    host.addEventListener("click", click, true);
    window.addEventListener("pointermove", follow);
    window.addEventListener("pointerup", release);
    window.addEventListener("pointercancel", release);
    return () => {
      observer.disconnect();
      host.removeEventListener("pointerdown", down);
      host.removeEventListener("click", click, true);
      window.removeEventListener("pointermove", follow);
      window.removeEventListener("pointerup", release);
      window.removeEventListener("pointercancel", release);
      delete host.dataset.indicator;
    };
  }, [orientation, filter]);
  useLayoutEffect(() => position.current?.(true), [value, orientation]);
  return (
    <span aria-hidden="true" ref={marker} className="lens indicator">
      <svg width="0" height="0" focusable="false">
        <defs>
          <filter id={filter} x="0%" y="0%" width="100%" height="100%" colorInterpolationFilters="sRGB">
            <feImage ref={map} preserveAspectRatio="none" result="edge" />
            <feDisplacementMap in="SourceGraphic" in2="edge" xChannelSelector="R" yChannelSelector="G" scale="11" />
          </filter>
        </defs>
      </svg>
    </span>
  );
}
