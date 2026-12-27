import test from "node:test";
import assert from "node:assert/strict";
import { issueLabels, sessionPage } from "./diagnostics.mjs";
import { presetChanges, recordUse, updateLibrary } from "./draft.mjs";
import { language } from "./locale.mjs";
import { recentCommands, searchCommands } from "./palette.mjs";

test("journal offsets include corrupt files without counting them as sessions", () => {
  for (const [total, skipped, loaded, next] of [
    [0, 0, 0, null], [100, 0, 100, null], [101, 0, 100, 100],
    [101, 1, 99, 100], [101, 100, 0, 100],
  ]) {
    const data = sessionPage({ sessions: Array(loaded), total, skipped, offset: 0 });
    assert.deepEqual(data, { total, skipped, loaded, next, start: 0, end: loaded + skipped, previous: null });
  }
  const second = sessionPage({ sessions: [{}], skipped: 0, total: 101, offset: 100 });
  assert.equal(second.previous, 0);
  assert.equal(second.next, null);
});

test("doctor codes provide localized titles, actions and counts for all editor languages", () => {
  for (const lang of ["en", "es", "de", "fr", "tr", "pt", "zh", "ja", "ko", "ru"]) {
    language(lang);
    for (const [code, action] of [
      ["session.empty", "view_sessions"], ["session.unreadable", "retry"],
      ["profile.unreadable", "restore_profile"], ["profile.invalid_seal", "review_profile"],
      ["profile.warnings", "review_profile"], ["firmware.unavailable", "check_installation"],
      ["device.no_reply", "reconnect"], ["device.io_error", "check_connection"],
      ["device.timeouts", "check_connection"], ["capture.errors", "review_capture"],
      ["aim.capture_error", "review_capture"],
    ]) {
      const labels = issueLabels({ code, action, title: "stale", action_label: "stale", count: 2 });
      assert.match(labels.title, / · 2$/);
      for (const label of Object.values(labels)) {
        assert.doesNotMatch(label, /stale/);
        assert.equal(/[а-яё]/i.test(label), lang === "ru", lang + " " + label);
      }
    }
  }
});

test("pair transfer shows current value, A and B, excluding no-op and unavailable edits", () => {
  const comparison = { pair: ["A", "B"], compareTo: { width: 5, gap: 1, missing: 4 },
    edits: { width: 7, gap: 2, missing: 5 } };
  assert.deepEqual(presetChanges(comparison, { width: 8, gap: 2 }), [
    { key: "width", before: 8, disk: 5, after: 7, locked: false },
    { key: "gap", before: 2, disk: 1, after: 2, locked: true },
    { key: "missing", before: undefined, disk: 4, after: 5, locked: true },
  ]);
});

test("using a preset records history, duplicating it preserves organization only", () => {
  const label = { name: "A", folder: "Studio", note: "Desk" };
  const latest = recordUse(recordUse([label], "A", 99), "A", 150);
  assert.deepEqual(latest, [{ ...label, usedAt: 150, uses: 2 }]);
  const copy = updateLibrary(latest, ["A", "B"], "presetDuplicate", { name: "A", newName: "B" });
  assert.deepEqual(copy[1], { ...label, name: "B" });
});

test("palette ranks exact names before descriptions and bounds the recent list", () => {
  const items = [
    { id: "page-5", label: "Diagnostics", hint: "Reports" },
    { id: "page-4", label: "Reports", group: "Silune Lab" },
  ];
  assert.equal(searchCommands(items, "reports")[0], items[1]);
  assert.deepEqual(searchCommands(items, "lab reports"), [items[1]]);
  assert.equal(searchCommands(items, "", ["missing", "page-4"])[0], items[1]);
  assert.deepEqual(recentCommands(["page-4", "page-5"], "page-5"), ["page-5", "page-4"]);
  assert.equal(recentCommands(Array(12).fill("a"), "b").length, 8);
});
