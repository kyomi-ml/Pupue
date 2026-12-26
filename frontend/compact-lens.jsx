import React, { useLayoutEffect, useRef } from "react";

// The window uses CSS zoom. Keep the indicator, labels and pointer in the same
// layout space. Let Chromium interpolate transforms without rasterizing labels.
export function CompactLens({ value, orientation }) {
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
    function move(x, y, stretch = 1) {
      lens.style.transform =
        "translate3d(" +
        x +
        "px," +
        y +
        "px,0) " +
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
        from: (vertical ? box.top - rect.top : box.left - rect.left) * scale,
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
  }, [orientation]);
  useLayoutEffect(() => position.current?.(true), [value, orientation]);
  return <span aria-hidden="true" ref={marker} className="lens indicator" />;
}
