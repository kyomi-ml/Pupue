// Silune Lab only counts mouse input observed in the test surface.
export const MAX_MS = 60_000;
export const MAX_HISTORY = 12;
const COUNT_LIMIT = 1_000_000;
const LIMITS = [1, 2, 4, 8, 16, 50];
export const BIN_LABELS = ["≤1", "1–2", "2–4", "4–8", "8–16", "16–50", ">50"];
const QUANTILES = [0.5, 0.95, 0.99, 0.999];
const clamp = (x, max) => Math.round(Math.max(0, Math.min(max, x)));
const ms = (x) => clamp(x, MAX_MS);
const freshButton = () => ({
  count: 0,
  pairs: 0,
  sum: 0,
  max: 0,
  start: null,
  prev: null,
});

// Exact nearest ranks over positive, microsecond-rounded intervals up to 50 ms.
// A fixed array bounds both memory and the work done on Stop.
function ranks(hist, size) {
  if (size === 0) return QUANTILES.map(() => null);
  const out = [];
  let cumulative = 0;
  for (let us = 1; us < hist.length && out.length < 4; us++) {
    cumulative += hist[us];
    while (
      out.length < 4 &&
      cumulative >= Math.ceil(QUANTILES[out.length] * size)
    )
      out.push(us / 1000);
  }
  return out;
}

export class MouseRun {
  constructor(created = Date.now()) {
    this.created = created;
    this.moves = this.tied = this.totalUs = this.samples = 0;
    this.hist = new Uint32Array(50_001);
    this.bins = Array(7).fill(0);
    this.buttons = Array.from({ length: 5 }, freshButton);
    this.wheel = [0, 0, 0, 0];
    this.prev = null;
    this.trace = [];
    this.step = 16;
  }

  move(time, x, y) {
    if (
      this.moves >= COUNT_LIMIT ||
      !Number.isFinite(time) ||
      time < 0 ||
      time > MAX_MS ||
      !Number.isFinite(x) ||
      !Number.isFinite(y)
    )
      return;
    this.moves++;
    if (this.prev !== null) {
      const dt = Math.round((time - this.prev) * 1000);
      if (dt <= 0) this.tied++;
      else if (dt > 50_000) this.bins[6]++;
      else {
        this.hist[dt]++;
        this.totalUs += dt;
        this.samples++;
        this.bins[LIMITS.findIndex((limit) => dt <= limit * 1000)]++;
      }
    }
    this.prev = Math.max(time, this.prev ?? 0);
    // Keep an evenly decimated path, never OS or screen coordinates.
    if (!this.trace.length || time - this.trace.at(-1)[0] >= this.step) {
      if (this.trace.length >= 240) {
        this.trace = this.trace.filter((_, i) => i % 2 === 0);
        this.step *= 2;
      }
      this.trace.push([ms(time), clamp(x * 1000, 1000), clamp(y * 1000, 1000)]);
    }
  }

  button(time, index, down) {
    if (
      !Number.isInteger(index) ||
      !Number.isFinite(time) ||
      time < 0 ||
      time > MAX_MS
    )
      return;
    const b = this.buttons[index];
    if (!b) return;
    if (down && b.start === null && b.count < COUNT_LIMIT) {
      b.count++;
      if (b.prev !== null && time - b.prev >= 0 && time - b.prev <= 250)
        b.pairs++;
      b.start = b.prev = time;
    } else if (!down && b.start !== null) {
      const hold = Math.max(0, time - b.start);
      b.sum += hold;
      b.max = Math.max(b.max, hold);
      b.start = null;
    }
  }

  scroll(dx, dy) {
    for (const [i, delta] of [-dy, dy, -dx, dx].entries()) {
      if (delta > 0 && this.wheel[i] < COUNT_LIMIT) this.wheel[i]++;
    }
  }

  leave(time) {
    this.prev = null;
    this.buttons.forEach((b, i) => {
      this.button(Math.min(MAX_MS, time), i, false);
      b.prev = null;
    });
  }

  snapshot(time, final = false) {
    return {
      created: this.created,
      duration: Math.max(1, ms(time)),
      moves: this.moves,
      tied: this.tied,
      gaps: this.bins[6],
      hz: this.samples
        ? Math.round((this.samples * 1e7) / this.totalUs) / 10
        : null,
      intervals: final
        ? ranks(this.hist, this.samples)
        : QUANTILES.map(() => null),
      bins: this.bins.slice(),
      buttons: this.buttons.map((b) => {
        const current = b.start === null ? 0 : Math.max(0, time - b.start);
        return [
          b.count,
          b.pairs,
          ms(b.sum + current),
          ms(Math.max(b.max, current)),
        ];
      }),
      wheel: this.wheel.slice(),
      trace: this.trace.slice(),
    };
  }
}

export function hasInput(report) {
  return (
    report.moves > 0 ||
    report.buttons.some(([n]) => n > 0) ||
    report.wheel.some(Boolean)
  );
}

// Velocity and acceleration are expressed in the normalized test area. A
// change of DPI or surface size need not be interpreted as physical motion.
export function motionProfile(trace) {
  const series = [];
  let velocity = null;
  for (let i = 1; i < trace.length; i++) {
    const [t, x, y] = trace[i];
    const [start, sx, sy] = trace[i - 1];
    const dt = t - start;
    if (dt <= 0 || dt > 500) {
      velocity = null;
      continue;
    }
    // Both axes span 1000 normalized units, time is in ms.
    const vx = (x - sx) / dt;
    const vy = (y - sy) / dt;
    const accel =
      velocity &&
      (2000 * Math.hypot(vx - velocity.x, vy - velocity.y)) /
        (velocity.dt + dt);
    series.push([t, Math.hypot(vx, vy), accel]);
    velocity = { x: vx, y: vy, dt };
  }
  return series;
}

function bounded(n, max) {
  return Number.isSafeInteger(n) && n >= 0 && n <= max;
}
function vector(values, length, check) {
  return (
    Array.isArray(values) && values.length === length && values.every(check)
  );
}
const count = (n) => bounded(n, COUNT_LIMIT);
const interval = (n) => n === null || (Number.isFinite(n) && n > 0 && n <= 50);
const keys =
  "bins,buttons,created,duration,gaps,hz,intervals,moves,tied,trace,wheel";

export function validReport(r) {
  return (
    !!r &&
    Object.keys(r).sort().join(",") === keys &&
    bounded(r.created, 8_640_000_000_000_000) &&
    bounded(r.duration, MAX_MS) &&
    r.duration > 0 &&
    count(r.moves) &&
    count(r.tied) &&
    count(r.gaps) &&
    (r.hz === null ||
      (Number.isFinite(r.hz) && r.hz > 0 && r.hz <= COUNT_LIMIT)) &&
    vector(r.intervals, 4, interval) &&
    vector(r.wheel, 4, count) &&
    vector(r.bins, 7, count) &&
    r.bins[6] === r.gaps &&
    vector(r.buttons, 5, (b) =>
      vector(b, 4, (x, i) => (i < 2 ? count(x) : bounded(x, MAX_MS))),
    ) &&
    Array.isArray(r.trace) &&
    r.trace.length <= 240 &&
    r.trace.every(
      (point, i) =>
        vector(point, 3, (v, j) => bounded(v, j ? 1000 : r.duration)) &&
        (!i || point[0] >= r.trace[i - 1][0]),
    )
  );
}

export function validateHistory(values) {
  if (
    !Array.isArray(values) ||
    values.length > MAX_HISTORY ||
    !values.every(validReport) ||
    new Set(values.map((v) => v.created)).size !== values.length
  )
    throw Error("Invalid Lab history");
  return values;
}

// Public reports deliberately omit dates, UI state and the pointer trajectory.
export function summaries(reports) {
  return reports.map((r) => {
    const row = {
      duration_ms: r.duration,
      moves: r.moves,
      active_events_per_second: r.hz,
      same_or_earlier_timestamp: r.tied,
      gaps_over_50_ms: r.gaps,
    };
    ["p50", "p95", "p99", "p999"].forEach((name, i) => {
      row[name + "_ms"] = r.intervals[i];
    });
    [...LIMITS, "over_50"].forEach((limit, i) => {
      row["bin_" + (i < 6 ? "to_" : "") + limit + "_ms"] = r.bins[i];
    });
    ["primary", "middle", "secondary", "x1", "x2"].forEach((name, i) => {
      ["presses", "rapid_250_ms", "held_ms", "max_hold_ms"].forEach(
        (field, j) => {
          row[name + "_" + field] = r.buttons[i][j];
        },
      );
    });
    ["up", "down", "left", "right"].forEach((name, i) => {
      row["wheel_" + name] = r.wheel[i];
    });
    return row;
  });
}

export function serialize(reports, format) {
  if (!reports.length || reports.length > 2 || !reports.every(validReport))
    throw Error("Invalid report");
  const rows = summaries(reports);
  if (format === "json")
    return JSON.stringify(
      { schema: "silune.lab/1", source: "webview-pointer-events", rows },
      null,
      2,
    );
  if (format !== "csv") throw Error("Unknown format");
  return (
    [Object.keys(rows[0]), ...rows.map(Object.values)]
      .map((a) => a.join(","))
      .join("\r\n") + "\r\n"
  );
}
