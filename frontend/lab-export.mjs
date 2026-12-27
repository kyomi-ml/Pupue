import {
  BIN_LABELS,
  comparison,
  quality,
  repeats,
  sampleCount,
  serialize,
  validReport,
} from "./lab-core.mjs";

export function setupText(report, t, date = false) {
  const c = report.conditions;
  const values = date ? [new Date(report.created).toLocaleString(t.locale)] : [];
  if (c) {
    values.push(
      t.fields[0] + " " + c.slot,
      c.screen.join("×") + " px",
      t.fields[3] + " " + c.scale + "%",
      c.viewport.join("×") + " CSS px",
      t.fields[5] + " " + c.zoom + "%",
      c.full ? t.fields[6] : t.windowed,
    );
  } else values.push(t.quality[0]);
  return values.join(" · ");
}

// A fixed-size single-page PDF. The page is the same offline chart as the PNG.
// Keep JPEG data binary and count byte offsets, including non-ASCII bytes.
export function imagePdf(bytes, width, height) {
  const chunks = [];
  const offsets = [0];
  let length = 0;
  const encoder = new TextEncoder();
  function write(input) {
    const data = typeof input === "string" ? encoder.encode(input) : input;
    chunks.push(data);
    length += data.byteLength;
  }
  function object(id, value) {
    offsets.push(length);
    write(id + " 0 obj\n" + value + "\nendobj\n");
  }
  const w = 720;
  const h = Math.round((w * height) / width);
  const draw = "q\n" + w + " 0 0 " + h + " 0 0 cm\n/Chart Do\nQ\n";
  write("%PDF-1.4\n");
  object(1, "<< /Type /Catalog /Pages 2 0 R >>");
  object(2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
  object(
    3,
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 " +
      w +
      " " +
      h +
      "] /Resources << /XObject << /Chart 5 0 R >> >> /Contents 4 0 R >>",
  );
  object(4, "<< /Length " + draw.length + " >>\nstream\n" + draw + "endstream");
  offsets.push(length);
  write(
    "5 0 obj\n<< /Type /XObject /Subtype /Image /Width " +
      width +
      " /Height " +
      height +
      " /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length " +
      bytes.byteLength +
      " >>\nstream\n",
  );
  write(bytes);
  write("\nendstream\nendobj\n");
  const xref = length;
  write("xref\n0 6\n0000000000 65535 f \n");
  for (const pos of offsets.slice(1))
    write(String(pos).padStart(10, "0") + " 00000 n \n");
  write("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n" + xref + "\n%%EOF\n");
  return new Blob(chunks, { type: "application/pdf" });
}

function artwork(reports, t, privateMode) {
  const canvas = document.createElement("canvas");
  canvas.width = 1600;
  canvas.height = privateMode ? 1500 : 1550;
  const c = canvas.getContext("2d", { alpha: false });
  const ink = "#f4f4f6";
  const muted = "#b5b6bf";
  const bg = c.createLinearGradient(0, 0, 420, 1080);
  bg.addColorStop(0, "#292a2f");
  bg.addColorStop(1, "#101113");
  c.fillStyle = bg;
  c.fillRect(0, 0, canvas.width, canvas.height);

  const text = (
    value,
    x,
    y,
    size,
    color = ink,
    weight = 500,
    maxWidth = 1456,
  ) => {
    c.fillStyle = color;
    c.font = weight + " " + size + "px Silune, 'Segoe UI', sans-serif";
    c.fillText(String(value), x, y, maxWidth);
  };
  const labels = t.chartLabels;
  text("Silune Lab 2.0", 72, 98, 56, ink, 650);
  text(t.chartSubtitle, 72, 153, 27, muted);
  c.textAlign = "right";
  const pair = comparison(...reports);
  text(pair ? (pair.comparable ? t.comparable : t.caution) : "A", 1526, 96, 28, muted, 600, 980);
  c.textAlign = "left";
  const max = Math.max(1, ...reports.flatMap((r) => r.bins));
  reports.forEach((r, i) => {
    const x = 70 + 745 * i;
    const width = reports.length === 1 ? 1460 : 714;
    c.fillStyle = "#ffffff0b";
    c.beginPath();
    c.roundRect(x, 201, width, 1140, 28);
    c.fill();
    text(i ? "B" : "A", x + 36, 280, 30, muted);
    text(r.hz ?? "—", x + 99, 283, 60, ink, 620, 280);
    c.textAlign = "right";
    text(t.chartFrequency, x + width - 36, 280, 26, muted, 500, width - 430);
    c.textAlign = "left";
    const cell = (width - 72) / 7;
    r.bins.forEach((n, j) => {
      const px = x + 36 + cell * j;
      const h = n === 0 ? 1 : Math.max(3, (n * 118) / max);
      c.fillStyle = i ? "#989ba6" : "#dfdfe4";
      c.fillRect(px + 5, 460 - h, cell - 10, h);
      c.textAlign = "center";
      text(BIN_LABELS[j], px + cell / 2, 494, 20, muted);
      c.textAlign = "left";
    });
    const data = [
      r.duration / 1000,
      r.moves,
      r.gaps,
      ...r.intervals,
      r.buttons.reduce((sum, b) => sum + b[0], 0),
      r.wheel.reduce((sum, n) => sum + n, 0),
      repeats(r),
      sampleCount(r),
    ];
    data.forEach((v, j) => {
      text([...labels, t.repeats, t.samples][j], x + 36, 560 + 43 * j, 26, muted, 500, width - 255);
      c.textAlign = "right";
      text(v ?? "—", x + width - 36, 560 + 43 * j, 26, ink, 600);
      c.textAlign = "left";
    });
    text(t.quality[quality(r)], x + 36, 1060, 27, ink, 650, width - 72);
    // Per-axis and per-button counts use one common scale for A and B.
    const counts = (item) => [...item.buttons.map((b) => b[0]), ...item.wheel];
    const top = Math.max(1, ...reports.flatMap(counts));
    const step = (width - 72) / 9;
    c.textAlign = "center";
    counts(r).forEach((value, j) => {
      const px = x + 36 + step * j;
      const h = value ? Math.max(2, value * 92 / top) : 1;
      c.fillStyle = j < 5 ? "#e1e2e8" : "#979ca8";
      c.fillRect(px + 5, 1210 - h, step - 10, h);
      text(value, px + step / 2, 1246, 21, ink, 550, step - 6);
      text([...t.buttons, "↑", "↓", "←", "→"][j], px + step / 2, 1286, 21, muted, 500, step - 5);
    });
    c.textAlign = "left";
    if (!privateMode) {
      const setup = setupText(r, t, true).split(" · ");
      text(setup.slice(0, 4).join(" · "), x + 8, 1380, 21, ink, 500, width - 16);
      text(setup.slice(4).join(" · "), x + 8, 1414, 21, ink, 500, width - 16);
    }
  });
  text(t.repeatHint, 72, canvas.height - 92, 24, muted);
  text(t.chartNote, 72, canvas.height - 44, 26, muted);
  return canvas;
}

function encode(canvas, format) {
  return new Promise((resolve, reject) => {
    canvas.toBlob(
      (blob) => (blob ? resolve(blob) : reject(Error("Cannot encode chart"))),
      format,
      0.96,
    );
  });
}

export async function makeExport(reports, ext, t, privateMode = true) {
  if (!reports.length || reports.length > 2 || !reports.every(validReport))
    throw Error("Invalid report");
  if (ext === "json" || ext === "csv")
    return new Blob([serialize(reports, ext, privateMode)], {
      type: ext === "csv" ? "text/csv" : "application/json",
    });
  const canvas = artwork(reports, t, privateMode);
  if (ext === "png") return encode(canvas, "image/png");
  if (ext !== "pdf") throw Error("Unknown format");
  const jpeg = await encode(canvas, "image/jpeg");
  return imagePdf(
    new Uint8Array(await jpeg.arrayBuffer()),
    canvas.width,
    canvas.height,
  );
}

export function download(blob, ext) {
  const a = document.createElement("a");
  if (!("download" in a)) throw Error("No download support");
  const url = URL.createObjectURL(blob);
  a.href = url;
  a.download = "Silune-Lab." + ext;
  document.body.append(a);
  try {
    a.click();
  } finally {
    a.remove();
    window.setTimeout(() => URL.revokeObjectURL(url), 60_000);
  }
}
