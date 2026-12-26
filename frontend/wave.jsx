import React from "react";

// The two traces are in the same 1100 x 334 design coordinates as the hero.
// Rasterize once. The compositor moves the near and far layers independently.
const rails = [
  [
    142, 149, 151, 139, 124, 109, 110, 125, 162, 202, 220, 167, 130, 113, 127,
    155, 169, 179,
  ],
  [
    215, 254, 273, 260, 218, 172, 151, 154, 193, 159, 97, 61, 29, 26, 56, 121,
    165, 181,
  ],
];
function curve(row, u) {
  const i = Math.floor(u),
    t = u - i;
  const a = row[Math.max(0, i - 1)],
    b = row[i],
    c = row[i + 1],
    d = row[Math.min(i + 2, row.length - 1)];
  return (
    b +
    0.5 *
      t *
      (c - a + t * (2 * a - 5 * b + 4 * c - d + t * (3 * (b - c) + d - a)))
  );
}
function mesh() {
  const surface = document.createElement("canvas");
  surface.width = 2200;
  surface.height = 668;
  const c = surface.getContext("2d");
  if (!c) return "";
  c.scale(2, 2);
  c.globalCompositeOperation = "lighter";
  const highlight = c.createLinearGradient(0, 0, 1100, 0);
  for (const [at, shade] of [
    [0, "#ffffff15"],
    [0.14, "#ffffff4d"],
    [0.21, "#ffffff49"],
    [0.36, "#ffffffe0"],
    [0.52, "#ffffff09"],
    [0.75, "#fffffff2"],
    [0.9, "#ffffff5c"],
    [1, "#ffffff24"],
  ])
    highlight.addColorStop(at, shade);
  for (let j = 0; j <= 42; j++) {
    const t = j / 42,
      edge = Math.abs(2 * t - 1);
    c.beginPath();
    for (let i = 0; i < 1100; i += 3.35) {
      const x = i + 2.9 * Math.sin(t * 5 + i / 102) + t * 1.6;
      const u = Math.max(0, Math.min(16.99, x / 65));
      const y =
        curve(rails[0], u) * (1 - t) +
        curve(rails[1], u) * t +
        Math.sin(Math.PI * t) * 21 * Math.cos(x / 123 + t * 2.4);
      if (j === 0 || j === 42) c.lineTo(x, y);
      else {
        const d = 0.72 + 0.82 * Math.sin(i * 0.16 + t * 9) ** 2;
        c.rect(x, y, d, d);
      }
    }
    if (j === 0 || j === 42) {
      c.save();
      c.lineWidth = 1.25;
      c.shadowColor = "#ffffff";
      c.shadowBlur = 23;
      c.strokeStyle = highlight;
      c.globalAlpha = j ? 0.89 : 0.25;
      c.stroke();
      c.restore();
    } else {
      c.fillStyle = "rgba(241,243,249," + (0.24 + 0.48 * edge ** 3) + ")";
      c.fill();
    }
  }
  return surface.toDataURL();
}
let cached;
export const Wave = React.memo(function Wave({ animate }) {
  cached ??= mesh();
  return (
    <div aria-hidden className={"wave" + (animate ? " drifting" : "")}>
      <div className="mist" />
      <img alt="" src={cached} draggable="false" />
    </div>
  );
});
