// Presentation intervals represent WebView animation callbacks only.
export const WINDOW_MS = 3000;
export const LONG_MS = 33.3;

function positive(n) {
  return Number.isFinite(n) && n > 0;
}
export function summarizeFrames(intervals) {
  const values = intervals.filter(positive).sort((a, b) => a - b);
  if (values.length < 2) return null;
  const rank = (p) => values[Math.ceil(p * values.length) - 1];
  return {
    count: values.length,
    p50: rank(0.5),
    p95: rank(0.95),
    max: values.at(-1),
    long: values.filter((ms) => ms > LONG_MS).length,
  };
}

export function summarizeProcess(first, last) {
  if (
    !last ||
    !positive(last.workingMiB) ||
    !Number.isFinite(last.privateMiB) ||
    last.privateMiB < 0
  )
    return null;
  let cpu = null;
  if (
    first &&
    positive(first.cpuMs) &&
    positive(last.cpuMs) &&
    last.cpuMs >= first.cpuMs &&
    Number.isInteger(first.processors) &&
    first.processors > 0 &&
    first.processors === last.processors
  ) {
    const duration = last.atMs - first.atMs;
    // A blocked bridge may deliver a much longer sample than the frame run.
    if (duration >= WINDOW_MS - 100 && duration <= WINDOW_MS + 750) {
      cpu = Math.min(
        100,
        (100 * (last.cpuMs - first.cpuMs)) / duration / first.processors,
      );
    }
  }
  return { cpu, workingMiB: last.workingMiB, privateMiB: last.privateMiB };
}

// Bounded, cancellable observation. Waiting for native counters does not
// contribute to frame percentiles. Browser-only previews receive null samples.
export function measure({ sample, signal, clock = globalThis }) {
  return new Promise((resolve) => {
    if (signal.aborted) {
      resolve(null);
      return;
    }
    let done = false,
      frameId,
      timer;
    function finish(value) {
      if (done) return;
      done = true;
      clock.cancelAnimationFrame(frameId);
      clock.clearTimeout(timer);
      signal.removeEventListener("abort", cancel);
      resolve(value);
    }
    function cancel() {
      finish(null);
    }
    signal.addEventListener("abort", cancel, { once: true });
    timer = clock.setTimeout(cancel, WINDOW_MS + 3000);
    async function read() {
      try {
        return await sample();
      } catch {
        return null;
      }
    }
    read().then((first) => {
      if (done) return;
      const intervals = [];
      let start, previous;
      function frame(at) {
        if (done) return;
        if (start === undefined) start = at;
        if (previous !== undefined && at > previous)
          intervals.push(at - previous);
        previous = Math.max(previous ?? at, at);
        if (at - start < WINDOW_MS && intervals.length < 10000) {
          frameId = clock.requestAnimationFrame(frame);
          return;
        }
        const frames = summarizeFrames(intervals);
        if (!frames) {
          cancel();
          return;
        }
        read().then((last) =>
          finish({ frames, host: summarizeProcess(first, last) }),
        );
      }
      frameId = clock.requestAnimationFrame(frame);
    });
  });
}
