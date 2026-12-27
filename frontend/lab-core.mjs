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
  repeats: 0,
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
      if (b.prev !== null && time - b.prev >= 0 && time - b.prev <= 250) {
        b.pairs++;
        if (time - b.prev <= 40) b.repeats++;
      }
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

  snapshot(time, final = false, conditions) {
    const duration = Math.max(1, ms(time));
    return {
      created: this.created,
      duration,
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
      ...(final && conditions && {
        conditions: {
          ...conditions,
          activeMs: clamp(this.totalUs / 1000, duration),
          repeats: this.buttons.map((b) => b.repeats),
        },
      }),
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
const newKeys = keys.replace("created", "conditions,created");
export const endings = ["timeout", "stopped", "focus", "switch", "changed"];
const positive = (n) => bounded(n, 100000) && n > 0;
const percent = (n) => bounded(n, 1000) && n > 0;

function validConditions({ conditions: c, duration, buttons }) {
  return (
    !!c &&
    Object.keys(c).sort().join(",") ===
      "activeMs,ended,full,repeats,scale,screen,slot,target,viewport,zoom" &&
    bounded(c.slot, 8) && c.slot > 0 &&
    [10000, 15000, 30000, 60000].includes(c.target) &&
    c.target >= duration &&
    endings.includes(c.ended) &&
    (c.ended !== "timeout" || c.target === duration) &&
    bounded(c.activeMs, duration) &&
    vector(c.screen, 2, positive) &&
    vector(c.viewport, 2, positive) &&
    percent(c.scale) && percent(c.zoom) &&
    typeof c.full === "boolean" &&
    vector(c.repeats, 5, (n, i) => bounded(n, buttons[i][1]))
  );
}

export function validReport(r) {
  return (
    !!r &&
    Object.keys(r).sort().join(",") === (Object.hasOwn(r, "conditions") ? newKeys : keys) &&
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
    (!Object.hasOwn(r, "conditions") || validConditions(r)) &&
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

export const sampleCount = (r) => r.bins.slice(0, 6).reduce((a, b) => a + b, 0);
export const repeats = (r) => r.conditions?.repeats.reduce((a, b) => a + b, 0) ?? null;
export const grades = ["legacy", "no_intervals", "interrupted", "limited", "complete"];

// These are reproducibility hints, not a sensor health or USB rate estimate.
export function quality(r) {
  const c = r.conditions;
  const samples = sampleCount(r);
  if (!c) return 0;
  if (!samples) return 1;
  if (c.ended !== "timeout") return 2;
  if (samples < 100 || c.activeMs * 4 < c.target || r.tied * 10 > r.moves) return 3;
  return 4;
}

export const fields = ["slot", "target", "screen", "scale", "viewport", "zoom", "full"];
export function differences(a, b) {
  if (!a || !b) return [];
  return fields.filter((key) => String(a[key]) !== String(b[key]));
}

export function comparison(a, b) {
  if (!b) return null;
  const changed = differences(a.conditions, b.conditions);
  // The slot represents a manual choice. Comparing two mice is intentional.
  const comparable = quality(a) === 4 && quality(b) === 4 &&
    changed.every((k) => k === "slot") &&
    Math.min(a.moves, b.moves) * 2 >= Math.max(a.moves, b.moves);
  return { changed, comparable };
}

// Exports are allowlisted. Sharing the setup is opt-in. Coordinates, names,
// paths and OS identifiers have no representation in the output.
export function summaries(reports, privateMode = true) {
  const pair = comparison(...reports);
  return reports.map((r) => {
    const row = {
      duration_ms: r.duration,
      moves: r.moves,
      active_events_per_second: r.hz,
      same_or_earlier_timestamp: r.tied,
      gaps_over_50_ms: r.gaps,
      valid_intervals: sampleCount(r),
      sample_quality: grades[quality(r)],
      comparable: pair?.comparable ?? null,
      active_ms: r.conditions?.activeMs ?? null,
      target_ms: r.conditions?.target ?? null,
      ended: r.conditions?.ended ?? null,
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
      row[name + "_pairs_40_ms"] = r.conditions?.repeats[i] ?? null;
    });
    ["up", "down", "left", "right"].forEach((name, i) => {
      row["wheel_" + name] = r.wheel[i];
    });
    if (!privateMode) {
      const c = r.conditions;
      Object.assign(row, {
        started_unix_ms: r.created,
        mouse_slot: c?.slot ?? null,
        display_width_px: c?.screen[0] ?? null,
        display_height_px: c?.screen[1] ?? null,
        scale_pct: c?.scale ?? null,
        viewport_width_css: c?.viewport[0] ?? null,
        viewport_height_css: c?.viewport[1] ?? null,
        editor_zoom_pct: c?.zoom ?? null,
        fullscreen: c?.full ?? null,
      });
    }
    return row;
  });
}

export function serialize(reports, format, privateMode = true) {
  if (!reports.length || reports.length > 2 || !reports.every(validReport))
    throw Error("Invalid report");
  const rows = summaries(reports, privateMode);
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
