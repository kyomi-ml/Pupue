import { tr, language, languageMode, localFields } from "./locale.mjs";
import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import {
  Home,
  FlaskConical,
  MousePointer2,
  Layers,
  Activity,
  Cpu,
  Video,
  Film,
  Settings,
  Search,
  Minus,
  X,
} from "lucide-react";
import { describeDevice } from "./device-state.mjs";
import { reconcileDraft, draftRecord, recover, rebaseHistory } from "./draft.mjs";
import { GlassLens } from "./glass/glass-lens";
import { Overview, Editor, PauseButton, Action, DraftActions, SessionNotice } from "./controls";
import { settingsGesture } from "./developer.mjs";
import { RecordingLab } from "./recording";
import { useMeasurement } from "./performance";
import { Lab } from "./lab";
import { Welcome } from "./studio";
import { DesktopScene, ScreenTitle } from "./desktop";
import { Recording, LiveSession, RecordingIcon, recordingBusy, recordText } from "./recording";
import { play } from "./feedback";
import { Tools } from "./tools";
import { Changes } from "./library";
import { Clips } from "./clips";
import { ConflictDialog } from "./diff";
import { recentCommands, searchCommands } from "./palette.mjs";
import { call, frame, equal, triggerGroups } from "./bridge";

// These IDs are shared with the native shortcuts and the recent command list.
const pages = [
  [0, "Обзор", Home],
  [9, "Запись", Video],
  [10, "Клипы", Film],
  [8, "Silune Lab", FlaskConical],
  [1, "Триггер", MousePointer2],
  [4, "Профили", Layers],
  [5, "Диагностика", Activity],
  [6, "Прошивка", Cpu],
  [7, "Настройки", Settings],
];
const triggerTab = (key) => triggerGroups.findIndex((group) => group.includes(key));
const navigationIds = new Set([
  ...pages.map(([id]) => "page-" + id),
  ...["source","quality","mixer","replay","folder","keys"].map(key=>"record-"+key),
  ...triggerGroups.flat().map((key) => "field-" + key),
]);
const prefsStart = () => {
  try {
    return JSON.parse(localStorage.getItem("silune.prefs") || "{}");
  } catch {
    return {};
  }
};
const surface = document.documentElement;
const visibility = () => surface.classList.toggle("hidden", document.hidden);
document.addEventListener("visibilitychange", visibility);
window.addEventListener("blur", () => surface.classList.add("inactive"));
window.addEventListener("focus", () => surface.classList.remove("inactive"));
visibility();
const motion = matchMedia("(prefers-reduced-motion: reduce)");
const solidSurfaces = matchMedia("(prefers-reduced-transparency: reduce)");
const nav = [0];
const noResults = { presets: [], labels: [], reports: [] };
let userScale = 1;
function resize() {
  const preview = document.body.classList.contains("preview");
  const small=innerWidth<780;
  const zoom=small?Math.min(.625,innerWidth/706):.625;
  surface.style.setProperty("--scale",Math.min(zoom*userScale,innerWidth/(small?680:1180)));
  const radius = Math.max(
    22,
    Math.min(
      36,
      Math.round(
        ((preview && !document.fullscreenElement
          ? Math.min(888, innerWidth)
          : innerWidth) *
          36) /
          1422,
      ),
    ),
  );
  surface.style.setProperty("--window-radius", radius + "px");
  document.body.classList.toggle("small", small);
}
addEventListener("resize", resize);
document.addEventListener("fullscreenchange", resize);
resize();
function App({ data }) {
  const measurement = useMeasurement(call);
  const [prefs, setPrefs] = useState(() => {
    const restored = { still: false, opaque: false, ...(data.prefs ?? prefsStart()) };
    if (Array.isArray(restored.recentCommands)) {
      restored.recentCommands = restored.recentCommands.filter(
        (id) => !/^(page|field)-/.test(id) || navigationIds.has(id),
      );
    }
    return restored;
  });
  const [developer,revealDeveloper]=useState(false);
  const gesture=useRef(null);
  gesture.current??=settingsGesture();
  const controller=(!data.controllerUnavailable&&(prefs.showTrigger===true||(!window.preview&&data.state.standalone===false)));
  const extensionPage=id=>[1,4,5,6].includes(id);
  const sections=pages.filter(([i])=>(controller||!extensionPage(i))&&(i!==6||!data.desktopOnly));
  const primary=sections.filter(([i])=>!extensionPage(i)||i===1);
  useEffect(()=>{
    const reset=()=>gesture.current.reset();
    const outside=e=>{if(!e.target.closest?.('nav [data-section="7"]'))reset();};
    const preventRepeatedKey=e=>{
      if(!e.target.closest?.('nav [data-section="7"]')||!["Enter"," "].includes(e.key))reset();
      else if(e.repeat)e.preventDefault();
    };
    document.addEventListener("pointerdown",outside,true);
    document.addEventListener("keydown",preventRepeatedKey,true);
    document.addEventListener("visibilitychange",reset);
    window.addEventListener("blur",reset);
    return ()=>{
      document.removeEventListener("pointerdown",outside,true);
      document.removeEventListener("keydown",preventRepeatedKey,true);
      document.removeEventListener("visibilitychange",reset);
      window.removeEventListener("blur",reset);
    };
  },[]);
  const sectionClick=id=>{
    if(id!==7)gesture.current.reset();
    const unlock=id===7&&gesture.current.press(performance.now());
    go(id);
    if(unlock){
      revealDeveloper(true);
      requestAnimationFrame(()=>{
        scroller.current?.scrollTo(0,0);
        document.getElementById("developer-controls")?.focus({preventScroll:true});
      });
    }
  };
  const available = (id) => sections.some(([i]) => i === id);
  const lastTriggerTab = useRef(0);
  const [recJump,setRecordingJump]=useState(null);
  const clips=useRef({});
  const [page, setPage] = useState(available(data.state.page) ? data.state.page : 0),
    [tab, assignTab] = useState(0),
    [idx, setIdx] = useState(0);
  const [query, search] = useState(""),
    [hit, highlight] = useState(0),
    [palette, showPalette] = useState(false),
    [resources, setResources] = useState(noResults),
    [startLabQuick, labQuick] = useState(false),
    [labReport, setLabReport] = useState(),
    [createBackup, requestBackup] = useState(false),
    [preset, setPreset] = useState();
  const [welcome, showWelcome] = useState(
    !!data.firstRun && !data.prefs?.onboarded,
  );
  const [devices, setDevices] = useState({ mice: [], monitors: data.monitors });
  useEffect(() => {
    if (!palette || !controller) return;
    let active = true;
    Promise.allSettled([
      call("profiles"), call("workspaceLoad", { key: "library" }), call("labLoad"),
    ]).then(([db, library, reports]) => {
      if (active) setResources({
        presets: db.value?.presets ?? [],
        labels: library.value ?? [],
        reports: reports.value ?? [],
      });
    });
    return () => { active = false; };
  }, [palette,controller]);
  useEffect(() => {
    let active = true;
    if (controller && (page===1||page===5||page===8)) {
      call("devices")
        .then((d) => {
          if (active&&Array.isArray(d?.mice)&&Array.isArray(d.monitors)) setDevices(d);
        })
        .catch(() => {});
    }
    return () => {
      active = false;
    };
  }, [controller,page]);
  const [monitors, displays] = useState(data.monitors);
  const [profileName, setProfileName] = useState(data.profileName);
  const [base, setBase] = useState(data.values),
    [f, setDraft] = useState(data.values),
    [s, replaceState] = useState(() => ({
      ...data.state,
      sound: data.state.sound ?? data.sound ?? true,
      autostart: data.state.autostart ?? data.autostart ?? false,
    }));
  const [lastRead, setLastRead] = useState(() => data.state.standalone
    ? (data.state.lastProbe?.ok ? data.state.lastProbe.atMs : null)
    : data.state.connected && Number.isFinite(data.state.boardAgeMs)
      ? Date.now() - data.state.boardAgeMs : null);
  const { sound } = s;
  function setState(next) {
    if (next?.standalone && next.lastProbe?.ok) setLastRead(next.lastProbe.atMs);
    if (!window.preview && next?.connected && next.checked && Number.isFinite(next.boardAgeMs))
      setLastRead(Date.now() - next.boardAgeMs);
    replaceState((old) => {
      const state = typeof next === "function" ? next(old) : next;
      return {
        ...state,
        sound: state.sound ?? old.sound,
        autostart: state.autostart ?? old.autostart,
      };
    });
  }
  const latestDraft = useRef(data.values);
  function draft(next) {
    latestDraft.current = next;
    setDraft(next);
  }
  const previous = useRef({ page, tab });
  const [dialog, modal] = useState(null),
    [reviewing, review] = useState(false),
    [notice, show] = useState(""),
    [busy, lock] = useState(false);
  useLayoutEffect(() => {
    userScale = [90, 110].includes(prefs.scale) ? prefs.scale / 100 : 1;
    resize();
  }, [prefs.scale]);
  const [reduced, setReduced] = useState(motion.matches);
  const [reduceGlass,setReduceGlass]=useState(solidSurfaces.matches);
  const solid=!!(prefs.opaque || prefs.highContrast || reduceGlass || prefs.transparency===0);
  const undo = useRef([]),
    redo = useRef([]),
    positions = useRef({}),
    input = useRef(),
    scroller = useRef(),
    timer = useRef(),
    pending = useRef(false),
    dialogRef = useRef();
  const mode = languageMode(prefs.lang, data.firstRun);
  const lang = language(mode);
  useLayoutEffect(() => {
    surface.lang = lang;
  }, [lang]);
  const names = Object.fromEntries(sections.map(([id, label]) => [id, id === 9 ? recordText(lang, "title") : id === 10 ? recordText(lang,"clips") : tr(label)]));
  const fields = React.useMemo(
    () => localFields(data.schema, lang),
    [data.schema, lang],
  );
  const dirty = !equal(f, base);
  useEffect(() => {
    if (s.page != null && page !== s.page) go(s.page);
  }, [s.page]);
  useEffect(() => {
    if (window.preview||!controller) return;
    let current=true;
    const refresh = () =>
      call("monitors")
        .then((r) => {if(current&&Array.isArray(r?.monitors))displays(r.monitors);})
        .catch(e=>{if(current)error(e);});
    window.addEventListener("focus", refresh);
    if (page === 1) refresh();
    return () => {current=false;window.removeEventListener("focus", refresh);};
  }, [page,controller]);
  const notify = (msg) => {
    show(tr(msg));
    clearTimeout(timer.current);
    timer.current = setTimeout(() => show(""), 4600);
  };
  const error = (e) => notify(e.message || String(e));
  const animate = !prefs.still && !reduced;
  const confirm = (options) =>
    new Promise((resolve) => modal({ ...options, resolve }));
  // Load before enabling writes, otherwise a clean startup erases a crash recovery.
  const [recovery, setRecovery] = useState(undefined);
  const draftTimer = useRef(),
    draftSaved = useRef(false);
  useEffect(() => {
    if(!controller)return;
    let active = true;
    call("workspaceLoad", { key: "draft" })
      .then((record) => {
        if (active) {
          draftSaved.current = !!record;
          setRecovery(record);
        }
      })
      .catch(error);
    return () => {
      active = false;
    };
  }, [controller]);
  const dropDraft = async () => {
    clearTimeout(draftTimer.current);
    await call("workspaceSave", { key: "draft", record: null });
    draftSaved.current = false;
  };
  useEffect(() => {
    if (!controller || recovery === undefined || welcome || s.wizard || dialog) return;
    if (recovery) {
      const { edits, conflicts } = recover(recovery, f);
      const count = Object.keys(edits).length;
      if (!count && !conflicts.length) {
        setRecovery(null);
        return;
      }
      confirm({
        title: tr("Восстановить черновик?"),
        body:
          tr("Можно вернуть полей в редактор") + " · " +
          count +
          (conflicts.length
            ? ". " + tr("Уже изменены и будут пропущены") + " · " +
              conflicts.map((k) => fields[k]?.label || k).join(", ")
            : ""),
        buttons: [
          [tr("Удалить черновик"), false],
          ...(count ? [[tr("Восстановить"), true]] : []),
        ],
      }).then((restore) => {
        if (restore === null) {
          setRecovery(null);
          draftSaved.current = false;
          return;
        }
        if (restore) patch(edits);
        setRecovery(null);
      });
    }
  }, [controller,recovery,welcome,s.wizard,dialog]);
  useEffect(() => {
    if (!controller || recovery !== null) return;
    if (!dirty) {
      if (draftSaved.current) dropDraft().catch(error);
      return;
    }
    draftTimer.current = setTimeout(() => {
      draftSaved.current = true;
      call("workspaceSave", {
        key: "draft",
        record: draftRecord(base, f),
      }).catch(error);
    }, 320);
    return () => clearTimeout(draftTimer.current);
  }, [controller,f,base,dirty,recovery]);
  const choose = (result) => {
    dialog.resolve(result);
    modal(null);
  };
  useEffect(() => {
    if (dialogRef.current && !dialogRef.current.open) dialogRef.current.showModal();
  }, [dialog]);
  useEffect(() => {
    const cb = (e) => setReduced(e.matches);
    const glass=e=>setReduceGlass(e.matches);
    motion.addEventListener("change", cb);
    solidSurfaces.addEventListener("change",glass);
    return () => {
      motion.removeEventListener("change", cb);
      solidSurfaces.removeEventListener("change",glass);
    };
  }, []);
  useEffect(() => {
    if (!prefs.uiSounds || !sound) return;
    function tap(event) {
      if (!event.isTrusted || !event.detail) return;
      const b = event.target.closest("button");
      if (!b || b.disabled || b.closest(".personal")) return;
      play(
        b.closest("nav")
          ? "navigate"
          : b.getAttribute("role") === "switch"
            ? "toggle"
            : b.classList.contains("primary")
              ? "complete"
              : "tap",
        prefs.soundVolume,
      );
    }
    document.addEventListener("click", tap, true);
    return () => document.removeEventListener("click", tap, true);
  }, [prefs.uiSounds, sound, prefs.soundVolume]);
  const latestPrefs = useRef(prefs);
  function preference(k, v) {
    const n = {
      ...latestPrefs.current,
      lang: languageMode(latestPrefs.current.lang, data.firstRun),
      ...(typeof k === "string" ? { [k]: v } : k),
    };
    latestPrefs.current = n;
    setPrefs(n);
    if (!window.preview) {
      call("preferences", { prefs: n }).catch(error);
      return;
    }
    try {
      localStorage.setItem("silune.prefs", JSON.stringify(n));
    } catch {
      notify(tr("Настройка действует до закрытия окна."));
    }
  }
  const refreshing = useRef(false);
  const settingsVersion = useRef(0);
  function toggleSetting(key, enabled) {
    return perform(async () => {
      settingsVersion.current++;
      const result = await call(key, { enabled });
      setState((old) => ({ ...old, [key]: result.enabled }));
    });
  }
  async function update(onDemand = false) {
    if (
      document.hidden ||
      refreshing.current ||
      pending.current ||
      (s.standalone && !onDemand) ||
      window.preview
    )
      return;
    refreshing.current = true;
    const version = settingsVersion.current;
    try {
      const state = await call("state");
      if (!pending.current && settingsVersion.current === version)
        setState(state);
    } catch (e) {
      error(e);
    } finally {
      refreshing.current = false;
    }
  }
  useEffect(() => {
    if (s.standalone || window.preview) return;
    let id;
    const visible = () => {
      clearInterval(id);
      if (document.hidden) return;
      update();
      id = setInterval(update, 850);
    };
    visible();
    document.addEventListener("visibilitychange", visible);
    return () => {
      document.removeEventListener("visibilitychange", visible);
      clearInterval(id);
    };
  }, []);
  useEffect(() => {
    if (page !== 7 || window.preview) return;
    const refreshSettings = () => update(true);
    refreshSettings();
    window.addEventListener("focus", refreshSettings);
    return () => window.removeEventListener("focus", refreshSettings);
  }, [page]);
  useEffect(() => {
    if (s.values && !busy && !dirty && !equal(base, s.values) && !s.outdated) {
      // Only a reload accepted here may replace the original values sent to save.
      let valid = true;
      call("reload")
        .then(({ values, profileName }) => {
          if (valid && !pending.current && equal(latestDraft.current, base)) {
            undo.current = rebaseHistory(undo.current, base, values);
            redo.current = rebaseHistory(redo.current, base, values);
            setProfileName(profileName);
            setBase(values);
            draft(values);
          }
        })
        .catch(error);
      return () => {
        valid = false;
      };
    }
  }, [s.values, busy, dirty]);
  async function perform(task, onError = error) {
    if (pending.current) return;
    pending.current = true;
    lock(true);
    try {
      return await task();
    } catch (e) {
      onError(e);
    } finally {
      pending.current = false;
      lock(false);
    }
  }
  const pausing = useRef(false);
  function command(action, enabled) {
    if (action === "reconnect" && s.standalone)
      return perform(async () => {
        const r = await probe();
        notify(
          r.ok ? tr("Проверено · сеанс выключен") : tr("Нет ответа платы"),
        );
      });
    if (action === "pause" && enabled && pending.current) {
      if (pausing.current) return;
      pausing.current = true;
      return call("pause", { enabled: true })
        .then((state) => {
          setState(state);
          if (state.stop === false)
            notify(tr("STOP не подтверждён. Проверьте подключение."));
        })
        .catch(error)
        .finally(() => {
          pausing.current = false;
        });
    }
    return perform(async () => {
      const args = action === "resumeSession" || action === "pixelStart"
        ? { confirmed: true, lang }
        : action === "pixelCancel" ? { run: enabled } : { enabled };
      const state = await call(action, args);
      setState(state);
      if (state.stop === false)
        notify(tr("STOP не подтверждён. Проверьте подключение."));
      else if (action === "pause" && state.paused !== enabled)
        notify(tr("Не удалось изменить состояние паузы."));
      else if (action === "resumeSession" && state.armed)
        notify(tr("Плата и мышь проверены. Сеанс возобновлён."));
      else if (action === "reconnect")
        notify(
          state.connected
            ? tr("Плата подключена")
            : tr("Плата пока недоступна"),
        );
    });
  }
  function position() {
    positions.current[page + "-" + tab] = scroller.current?.scrollTop || 0;
  }
  function go(next, t, where) {
    if (!available(next)) return;
    if(next!==7)revealDeveloper(false);
    if (next === 1 && !s.standalone && !s.paused && !window.preview)
      command("pause", true);
    position();
    if (where == null && next !== page) {
      nav.splice(idx + 1);
      nav.push(next);
      if (nav.length > 80) nav.shift();
      setIdx(nav.length - 1);
    }
    if (where != null) setIdx(where);
    if (next === 1 && t != null) lastTriggerTab.current = t;
    closePalette();
    if (next !== 4) {
      setPreset(undefined);
      requestBackup(false);
    }
    if (next !== 8) { labQuick(false); setLabReport(undefined); }
    if(next!==9)setRecordingJump(null);
    setPage(next);
    assignTab(next === 1 ? lastTriggerTab.current : 0);
  }
  function setTab(t) {
    position();
    lastTriggerTab.current = t;
    assignTab(t);
  }
  useLayoutEffect(() => {
    const pane = scroller.current;
    if (!pane) return;
    const last = previous.current;
    previous.current = { page, tab };
    pane.scrollTop = positions.current[page + "-" + tab] || 0;
    // Let the lens show direction. Keep text and controls stationary, and
    // avoid a new fade on rapid reversals, keyboard navigation or scrolling.
    if (!animate || last.page === page || pane.scrollTop ||
        document.activeElement?.matches(":focus-visible")) return;
    const now = performance.now();
    previous.current.at = now;
    if (now - last.at < 165) return;
    const fade = pane.animate([{ opacity: 0.92 }, { opacity: 1 }], {
      duration: 165,
      easing: "cubic-bezier(.23,1,.32,1)",
    });
    return () => fade.cancel();
  }, [page, tab, animate]);
  function patch(obj) {
    const current = latestDraft.current;
    undo.current = [...undo.current.slice(-79), current];
    redo.current = [];
    draft({ ...current, ...obj });
  }
  function applyDraft(edits) {
    const entries = Object.entries(edits).filter(([key, value]) =>
      Object.hasOwn(fields, key) && !equal(latestDraft.current[key], value));
    if (!entries.length) return;
    patch(Object.fromEntries(entries));
    notify(tr("Изменения перенесены в черновик. Проверьте и примените их."));
    go(1, triggerTab(entries[0][0]));
  }
  function edit(k, v) {
    patch({ [k]: v });
  }
  function history(back) {
    const [from, to] = back ? [undo, redo] : [redo, undo];
    if (from.current.length) {
      to.current.push(f);
      draft(from.current.pop());
    }
  }
  function cancel() {
    undo.current = [];
    redo.current = [];
    draft(base);
    notify(tr("Изменения отменены"));
  }
  function jump(key) {
    go(1, triggerTab(key));
    requestAnimationFrame(() => {
      const el = document.getElementById(key);
      el?.focus();
      el?.scrollIntoView({ block: "center" });
    });
  }
  function validate(k, v) {
    const info = fields[k];
    if (v === "") return tr("Введите значение");
    if (
      (info.min != null && v < info.min) ||
      (info.max != null && v > info.max)
    )
      return tr("Допустимо от ") + info.min + tr(" до ") + info.max;
    if (info.kind === "int" && !Number.isInteger(v))
      return tr("Введите целое число");
    if (
      Array.isArray(v) &&
      v.some((x) => !Number.isInteger(x) || x < 0 || x > 255)
    )
      return tr("Проверьте значения каналов цвета");
  }
  function save() {
    return perform(async () => {
      review(false);
      const edits = Object.fromEntries(
        Object.entries(f).filter(([k, v]) => !equal(v, base[k])),
      );
      if (!Object.keys(edits).length) {
        notify(tr("Нет изменений"));
        return;
      }
      for (const [k, v] of Object.entries(edits)) {
        const reason = validate(k, v);
        if (reason) {
          jump(k);
          notify(fields[k].label + " · " + reason);
          return;
        }
      }
      if (
        [
          "zone_width",
          "zone_height",
          "zone_offset_x",
          "zone_offset_y",
          "monitor",
        ].some((k) => k in edits)
      ) {
        const m = monitors.find((x) => x.index === f.monitor);
        if (!m) {
          jump("monitor");
          notify(tr("Дисплей недоступен. Выберите другой монитор."));
          return;
        }
        if (
          f.zone_width + 2 * Math.abs(f.zone_offset_x) > m.width ||
          f.zone_height + 2 * Math.abs(f.zone_offset_y) > m.height
        ) {
          jump("zone_width");
          notify(tr("Зона выходит за границы монитора. Проверьте смещение."));
          return;
        }
      }
      let resolutions = [];
      for (;;) {
        const r = await call("save", { original: base, edits, resolutions });
        if (r.conflicts) {
          const choices = await confirm({ conflicts: r.conflicts });
          if (!choices) return;
          const replaced = new Set(choices.map((item) => item.key));
          resolutions = [...resolutions.filter((item) => !replaced.has(item.key)), ...choices];
          continue;
        }
        // The user can keep typing while the session confirms STOP or saves.
        // Rebase those edits on the acknowledged revision, including undo steps.
        const merged = reconcileDraft(r.values, f, latestDraft.current);
        const changed = !equal(merged, r.values);
        const start = undo.current.lastIndexOf(f);
        const rebase = (entry) => reconcileDraft(r.values, f, entry);
        undo.current = !changed
          ? []
          : start < 0
            ? [r.values]
            : undo.current.slice(start).map(rebase);
        redo.current = changed ? redo.current.map(rebase) : [];
        setProfileName(r.profileName);
        setBase(r.values);
        draft(merged);
        setState(
          (old) =>
            r.applied.state ?? {
              ...old,
              values: r.values,
              outdated: !!r.applied.error,
            },
        );
        notify(
          r.applied.error
            ? tr("Сохранено. ") + r.applied.error
            : changed
              ? tr("Профиль сохранён. Новые правки остались в черновике.")
              : r.applied.status,
        );
        break;
      }
    });
  }
  function closePalette() {
    showPalette(false);
    search("");
    highlight(0);
    setResources(noResults);
  }
  function visit(section, id) {
    go(section);
    requestAnimationFrame(() => {
      const target = document.getElementById(id);
      target?.scrollIntoView({ block: "center" });
      target?.focus({ preventScroll: true });
    });
  }
  function quickTest() {
    labQuick(true);
    go(8);
  }
  const hits = palette ? searchCommands([
    ...(controller?[
    { id: "quick", label: tr("Проверить мышь за 15 с"), group: "Silune Lab", run: quickTest },
    ...(!busy && !window.preview ? [{
      id: "backup", label: tr("Создать резервную копию"), group: names[4],
      run: () => { requestBackup(true); go(4); },
    }] : []),
    { id: "diagnosis", label: tr("Проверка состояния"), group: names[5],
      run: () => visit(5, "check-connection") },
    ...(dirty && !busy ? [
      { id: "review", label: tr("Проверка изменений"), run: () => review(true) },
      { id: "apply", label: tr("Применить изменения"), group: "Ctrl S", run: () => save() },
    ] : []),
    ...(undo.current.length ? [{ id: "undo", label: tr("Отменить"), group: "Ctrl Z", run: () => history(true) }] : []),
    ...(redo.current.length ? [{ id: "redo", label: tr("Повторить"), group: "Ctrl Y", run: () => history(false) }] : []),
    ...resources.presets.map((label) => {
      const info = resources.labels.find((item) => item.name === label);
      return {
        label, group: tr("Наборы настроек"), hint: [info?.folder, info?.tags, info?.note].join(" "),
        run: () => { setPreset(label); go(4); },
      };
    }),
    ...resources.reports.map(({ created }) => ({
      label: tr("Отчёт") + " · " + new Date(created).toLocaleString(lang),
      group: "Silune Lab", run: () => { setLabReport(created); go(8); },
    })),
    ...Object.values(fields).map((o) => ({
      ...o, id: "field-" + o.key, group: names[1], run: () => jump(o.key),
    })),
    ]:[]),
    ...sections.map(([i]) => ({ id: "page-" + i, label: names[i], run: () => go(i) })),
    ...["source","quality","mixer","replay","folder","keys"].map(key=>({
      id:"record-"+key,label:recordText(lang,key),group:names[9],run:()=>ui.openRecording(key),
    })),
  ],query,prefs.recentCommands) : [];
  function execute(item) {
    if (!item) return;
    if (item.id) preference("recentCommands", recentCommands(prefs.recentCommands, item.id));
    closePalette();
    input.current?.blur();
    item.run();
  }
  useEffect(() => {
    function key(e) {
      if (
        dialog ||
        s.wizard ||
        e.defaultPrevented ||
        document.querySelector("dialog[open]")
      )
        return;
      if (e.key === "Escape") {
        if (palette) {
          closePalette();
          input.current?.blur();
        }
        else if(developer)revealDeveloper(false);
        else frame("escape");
      }
      if(e.altKey && ["ArrowLeft","ArrowRight"].includes(e.code)){
        const at=idx+(e.code==="ArrowLeft"?-1:1);
        if(nav[at]!=null){e.preventDefault();go(nav[at],null,at);}
      }
      if (e.ctrlKey && e.code === "KeyK") {
        e.preventDefault();
        showPalette(true);
        requestAnimationFrame(() => { input.current?.focus(); input.current?.select(); });
      }
      if (
        controller && e.ctrlKey &&
        ["KeyZ", "KeyY"].includes(e.code) &&
        !["INPUT", "TEXTAREA"].includes(e.target.tagName)
      ) {
        e.preventDefault();
        history(e.code === "KeyZ" && !e.shiftKey);
      }
      if (controller && e.ctrlKey && e.code === "KeyS") {
        e.preventDefault();
        save();
      }
    }
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  });
  const [, recheck] = useState(0);
  useEffect(() => {
    if (!s.standalone || !s.lastProbe) return;
    const remaining = s.lastProbe.atMs + 60001 - Date.now();
    if (remaining <= 0) return;
    const id = setTimeout(
      () => recheck((x) => x + 1),
      Math.min(remaining, 60001),
    );
    return () => clearTimeout(id);
  }, [s.lastProbe, s.standalone]);
  async function probe() {
    const result = await call("probe");
    if (result.state) setState(result.state);
    if (prefs.uiSounds && sound)
      play(result.ok ? "connect" : "disconnect", prefs.soundVolume);
    return result;
  }
  const ui = {
    lang,names,recJump,clips,controller,developer,
    closeDeveloper:()=>revealDeveloper(false),
    setController:(visible,start)=>perform(async()=>{
      if(!visible&&dirty){notify(tr("Проверка изменений"));return;}
      const next={...latestPrefs.current,showTrigger:visible,startTrigger:visible&&start};
      if(window.preview)localStorage.setItem("silune.prefs",JSON.stringify(next));
      else await call("preferences",{prefs:next});
      latestPrefs.current=next;setPrefs(next);
      if(!visible){
        setResources(noResults);setDevices({mice:[],monitors:data.monitors});
        setRecovery(undefined);
        undo.current=[];redo.current=[];
        const kept=nav.slice(0,idx+1).filter(id=>!extensionPage(id));
        nav.splice(0,nav.length,...kept);setIdx(kept.length-1);
      }
    }),
    openClip:item=>{clips.current.preview={mode:"play",item};go(10);},
    openRecording:target=>{go(9);setRecordingJump({target});},
    consumeRecording:()=>setRecordingJump(null),
    measurement,
    languageMode: mode,
    call,
    devices,
    lastRead,
    startLabQuick,
    quickTest,
    consumeLabQuick: () => { labQuick(false); return startLabQuick; },
    labReport,
    consumeLabReport: () => setLabReport(undefined),
    preset,
    consumePreset: () => setPreset(undefined),
    createBackup,
    consumeBackup: () => requestBackup(false),
    diagnostics: () => visit(5, "check-connection"),
    sound,
    toggleSetting,
    welcome: () => showWelcome(true),
    device: describeDevice(s),
    probe,
    data: { ...data, monitors, profileName },
    setProfileName,
    s,
    base,
    f,
    edit,
    patch,
    applyDraft,
    fields,
    go,
    tab,
    setTab,
    page,
    notify,
    command,
    animate,
    pics: data.pictures,
    busy,
    reviewDraft: () => review(true),
    cancel,
    save,
    confirm,
    perform,
    prefs,solid,
    preference,
    dirty,
    error,
  };
  async function close() {
    if (s.standalone && recordingBusy() && !(await confirm({title: recordText(lang,"finish"),body: recordText(lang,"finishHint"),buttons:[[tr("Назад"),false],[tr("Закрыть"),true]]}))) return;
    if (
      s.standalone &&
      dirty &&
      !(await confirm({
        title: tr("Закрыть без сохранения?"),
        body: tr("Изменения в черновике будут потеряны."),
        buttons: [
          [tr("Назад"), false],
          [tr("Закрыть"), true],
        ],
      }))
    )
      return;
    if (s.standalone && dirty) {
      try {
        await dropDraft();
      } catch (e) {
        error(e);
        return;
      }
    }
    frame("close");
  }
  return (
    <div
      className={
        "shell " +
        (solid ? "opaque " : "") +
        (prefs.highContrast ? "contrast " : "") +
        (!animate ? "still " : "")
      }
      style={{ "--transparency": (solid ? 0 : (prefs.transparency ?? 100)) / 100 }}
      data-section={page}
    >
      <DesktopScene ui={ui}/>
      <main inert={!!s.wizard}>
        <header className="topline">
        <div className="mac-caption">
          <div className="traffic" aria-label={tr("Управление окном")}>
            <button
              aria-label={tr("Закрыть")}
              title={s.standalone ? tr("Закрыть") : tr("Закрыть в трей")}
              onClick={close}
            >
              <X size={15} />
            </button>
            <button
              aria-label={tr("Свернуть")}
              title={tr("Свернуть")}
              onClick={() => frame("minimize")}
            >
              <Minus size={16} />
            </button>
            <button
              aria-label={tr("На весь экран")}
              title={tr("На весь экран")}
              onClick={() => frame("full")}
            >
              <svg width="13" height="13" viewBox="0 0 14 14">
                <path fill="currentColor" d="M1 1h9L1 10zm12 12H4l9-9z" />
              </svg>
            </button>
          </div>
          <div className="brand">Silune</div>
        </div>
          <nav data-glass-host="">
            <GlassLens
              compact
              value={extensionPage(page)?1:page}
              orientation="horizontal"
              disabled={!animate}
              surface="liquid"
            />
            {primary.map(([i, , Icon]) => {
              const name = names[i];
              const current=i===page||(i===1&&extensionPage(page));
              return (
                <React.Fragment key={name}>
                  <button
                    aria-label={name} title={name}
                    data-section={i}
                    aria-current={current ? "page" : undefined}
                    onClick={()=>sectionClick(i)}
                  >
                    {current && (
                      <span className="lens" data-glass-highlight="" />
                    )}
                    <Icon size={29} strokeWidth={1.73} />
                    <span>{name}</span>
                    {i === 9 && <RecordingIcon lang={lang} />}
                  </button>
                </React.Fragment>
              );
            })}
          </nav>
          <div className="session-actions">
            <LiveSession ui={ui}/>
              <div className="command-bar">
                <label className="search glass">
                  <Search size={25} />
                  <input
                    role="combobox"
                    aria-label={tr("Поиск")}
                    aria-keyshortcuts="Control+K"
                    aria-autocomplete="list"
                    aria-expanded={palette}
                    aria-controls={palette ? "search-hits" : undefined}
                    aria-activedescendant={hits[hit] ? "search-hit-" + hit : undefined}
                    ref={input}
                    value={query}
                    onFocus={() => showPalette(true)}
                    onBlur={closePalette}
                    onChange={(e) => {
                      showPalette(true);
                      search(e.target.value);
                      highlight(0);
                    }}
                    onKeyDown={(e) => {
                      if (!hits.length || e.nativeEvent.isComposing) return;
                      if (e.key === "Enter") execute(hits[hit]);
                      if (e.key === "Tab") closePalette();
                      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
                      e.preventDefault();
                      const delta = e.key === "ArrowDown" ? 1 : -1;
                      const next = (hit + delta + hits.length) % hits.length;
                      highlight(next);
                      document.getElementById("search-hit-" + next)?.scrollIntoView({ block: "nearest" });
                    }}
                    placeholder={tr("Поиск")}
                  />
                  <kbd aria-hidden="true">Ctrl K</kbd>
                </label>
                {palette && (
                  <div className="hits" role="listbox" id="search-hits" aria-label={tr("Поиск")}>
                    {hits.length ? (
                      hits.map((x, i) => (
                        <button
                          key={x.id ?? x.label + i}
                          role="option"
                          id={"search-hit-" + i}
                          aria-selected={i === hit}
                          tabIndex={-1}
                          onPointerMove={() => highlight(i)}
                          onMouseDown={(e) => e.preventDefault()}
                          onClick={() => execute(x)}
                        >
                          {x.label}
                          {x.group && <small>{x.group}</small>}
                        </button>
                      ))
                    ) : (
                      <span role="status">{tr("Ничего не найдено")}</span>
                    )}
                  </div>
                )}
              </div>
            {controller&&!s.standalone && <PauseButton {...ui} />}
          </div>
            </header>
            {controller&&<SessionNotice ui={ui} />}
            <article
              aria-labelledby="section-title"
              ref={scroller}
              onClick={closePalette}
            >
              <ScreenTitle ui={ui} title={names[page]}/>
              {controller&&extensionPage(page)&&<div className="controller-tabs" role="group" aria-label={names[1]}>
                {sections.filter(([id])=>extensionPage(id)).map(([id,,Icon])=>
                  <button className="clip-chip" key={id} data-control={id} aria-pressed={page===id} onClick={()=>go(id)}>
                    <Icon/>{id===1?tr("Управление"):names[id]}
                  </button>)}
              </div>}
              {page === 0 ? (
                <Overview ui={ui} />
              ) : page === 9 ? (
                <Recording ui={ui} />
              ) : page === 10 ? (
                <Clips ui={ui}/>
              ) : page === 8 ? (
                controller?<Lab ui={ui}/>:<div className="tools recording-lab"><RecordingLab ui={ui}/></div>
              ) : page === 1 ? (
                <Editor ui={ui} />
              ) : (
                <Tools key={page} ui={ui} />
              )}
            </article>
            {dirty && <DraftActions ui={ui} />}
      </main>
      {welcome && !s.wizard && (
        <Welcome
          ui={ui}
          done={(save, target) => {
            if (save) preference({ onboarded: true, lang: mode });
            else if (!prefs.lang) preference("lang", mode);
            showWelcome(false);
            if (target != null) go(target);
          }}
        />
      )}
      {reviewing && dirty && !s.wizard && (
        <Changes
          ui={ui}
          preview={{ edits: f, skipped: [], compareTo: base }}
          close={() => review(false)}
        />
      )}
      {s.wizard && !data.desktopOnly && (
        <div className="wizard">
          <div className="card glass">
            <h2>{tr("Прошивка Leonardo")}</h2>
            <p>{s.wizard.message || tr("Подготовка…")}</p>
            {s.wizard.backup && s.wizard.stage !== "confirm" && (
              <small>
                {tr("Резервная копия ·")}
                {s.wizard.backup}
              </small>
            )}
            {s.wizard.stage === "confirm" && (
              <p>
                {tr(
                  "Записать новую прошивку на эту плату? После начала записи отключать USB нельзя.",
                )}
              </p>
            )}
            <div className="actions">
              {s.wizard.canCancel && (
                <Action
                  onClick={() =>
                    perform(async () => setState(await call("cancelWrite")))
                  }
                >
                  {tr("Отменить")}
                </Action>
              )}
              {s.wizard.canConfirm && (
                <Action
                  primary
                  onClick={() =>
                    perform(async () =>
                      setState(await call("confirmWrite", { confirmed: true })),
                    )
                  }
                >
                  {tr("Подтвердить запись")}
                </Action>
              )}
              {s.wizard.finished && (
                <Action
                  primary
                  onClick={() => perform(() => call("endWizard"))}
                >
                  {tr("Завершить и выйти")}
                </Action>
              )}
            </div>
          </div>
        </div>
      )}
      {notice && (
        <div role="status" onClick={() => show("")} className="notice">
          {notice}
        </div>
      )}
      {dialog?.conflicts && <ConflictDialog ui={ui} conflicts={dialog.conflicts} choose={choose} />}
      {dialog && !dialog.conflicts && (
        <dialog
          ref={dialogRef}
          onCancel={(e) => {
            e.preventDefault();
            choose(null);
          }}
        >
          <h2>{dialog.title}</h2>
          <p>{dialog.body}</p>
          <div className="actions">
            {dialog.buttons.map(([label, value], i) => (
              <Action
                key={label}
                primary={i === dialog.buttons.length - 1}
                onClick={() => choose(value)}
              >
                {label}
              </Action>
            ))}
          </div>
        </dialog>
      )}
      {[1, 2, 3, 4, 5, 6, 7, 8].map((i) => (
        <i
          aria-hidden
          key={i}
          className={"edge e" + i}
          onPointerDown={() => frame("resize", i)}
        />
      ))}
    </div>
  );
}
const root = createRoot(document.getElementById("root"));
call("init")
  .then((data) => {
    // Predecode the next screen's illustration while the overview is open.
    const monitor = new Image();
    monitor.src = data.pictures.monitor;
    monitor.decode().catch(() => {});
    root.render(<App data={data} />);
  })
  .catch((e) => root.render(<div className="notice">{e.message}</div>));
if (window.preview) {
  const back = document.createElement("button");
  back.id = "back";
  back.innerText = "Вернуться в Silune";
  back.onclick = () => document.body.classList.remove("away");
  document.body.append(back);
}
