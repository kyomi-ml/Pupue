import { Library, Changes } from "./library";
import { updateLibrary, recordUse } from "./draft.mjs";
import { Vault } from "./vault";
import { issueLabels, reportRows, sessionPage } from "./diagnostics.mjs";
import { Performance } from "./performance";
import { Distribution } from "./distribution";
import { StudioPreferences } from "./studio";
import { tr } from "./locale.mjs";
import { clipText } from "./clip-strings.mjs";
import React, { useEffect, useState } from "react";
import { Action, Card, Row, Switch, Select, DeviceStatus } from "./controls";
import { call, text } from "./bridge";
import {
  ChevronRight,
  RefreshCw,
  Download,
  Copy,
  Trash2,
  Check,
  Pin,
  Plus,
} from "lucide-react";

const date = (value) =>
  value ? new Date(value).toLocaleString(document.documentElement.lang) : "—";
const confirmButtons = () => [
  [tr("Отменить"), false],
  [tr("Продолжить"), true],
];
function ComparePair({ ui, entries, revision = false, display }) {
  const [pair, setPair] = useState([]);
  const left = entries.find(([id]) => id === pair[0]) ?? entries[0];
  const other = entries.filter(([id]) => id !== left[0]);
  const right = other.find(([id]) => id === pair[1]) ?? other[0];
  const label = revision ? tr("История профиля") : tr("Наборы настроек");
  function compare() {
    ui.perform(async () => {
      const [a, b] = await Promise.all([left, right].map(([value]) => revision
        ? call("revisionRead", { id: value })
        : call("presetRead", { name: value })));
      display({
        pair: [left[1], right[1]], revision,
        compareTo: a.edits,
        edits: b.edits,
        skipped: [...new Set([...(a.skipped ?? []), ...(b.skipped ?? [])])],
      });
    });
  }
  const prefix = revision ? "revision" : "compare";
  return (
    <div className={"presetCompare" + (revision ? " revisionCompare" : "")}>
      <Select
        id={prefix + "-left"}
        name={label + " A"}
        options={entries}
        value={left[0]}
        change={(id) => setPair([id, id === right[0] ? left[0] : right[0]])}
      />
      <span aria-hidden>→</span>
      <Select
        id={prefix + "-right"}
        name={label + " B"}
        options={other}
        value={right[0]}
        change={(id) => setPair([left[0], id])}
      />
      <Action disabled={ui.busy} onClick={compare}>{tr("Сравнить")}</Action>
    </div>
  );
}
function Profiles({ ui }) {
  const [db, set] = useState({ presets: [], revisions: [] }),
    [name, type] = useState(""),
    [labels, label] = useState([]),
    [preview, display] = useState(null),
    [loadIndex, reload] = useState(0),
    [content, write] = useState("");
  async function writeLabels(record) {
    await call("workspaceSave", { key: "library", record });
    label(record);
  }
  function run(action, args = {}, importName, onError) {
    return ui.perform(async () => {
      const r = await call(action, args);
      if (r.presets) {
        set(r);
        ui.setProfileName(r.profileName);
        const next = updateLibrary(labels, r.presets, action, args);
        if (JSON.stringify(next) !== JSON.stringify(labels))
          await writeLabels(next);
        type("");
        display(null);
        ui.notify(tr("Наборы обновлены"));
      }
      if (r.edits)
        display({
          ...r,
          source: action === "presetRead" ? args.name : undefined,
          importArgs: importName && { content: args.content, name: importName },
        });
      if (r.content) write(r.content);
    }, onError);
  }
  const reloadProfiles = () => reload((n) => n + 1);
  useEffect(() => {
    if (ui.preset && !ui.busy) {
      run("presetRead", { name: ui.preset });
      ui.consumePreset();
    }
  }, [ui.preset, ui.busy]);
  useEffect(() => {
    let active = true;
    Promise.all([
      call("profiles"),
      call("workspaceLoad", { key: "library" }).catch((e) => {
        ui.error(e);
        return [];
      }),
    ])
      .then(([db, lib]) => {
        if (active) {
          set(db);
          if (Object.hasOwn(db, "profileName")) ui.setProfileName(db.profileName);
          label(updateLibrary(lib ?? [], db.presets));
        }
      })
      .catch(ui.error);
    return () => {
      active = false;
    };
  }, [loadIndex]);
  async function remove(n) {
    if (
      await ui.confirm({
        title: tr("Удалить набор «") + n + "»?",
        body: tr("Действующий профиль сохранится."),
        buttons: [
          [tr("Отменить"), false],
          [tr("Удалить"), true],
        ],
      })
    )
      run("presetDelete", { name: n });
  }
  function merge(edits) {
    const source = !preview.revision && (preview.source || preview.pair?.[1]);
    if (source)
      writeLabels(recordUse(labels, source)).catch(ui.error);
    display(null);
    ui.applyDraft(edits);
  }
  return (
    <>
      <Card title={tr("Наборы настроек")}>
        <Row title={db.presets.length + tr(" из ") + (db.limit || 9)}>
          <input
            placeholder={tr("Название")}
            aria-label={tr("Название набора")}
            className="name glass"
            maxLength="24"
            value={name}
            onChange={(e) => type(e.target.value)}
          />
          <Action
            disabled={!name || ui.dirty}
            onClick={() => run("presetSave", { name })}
          >
            {tr("Сохранить")}
          </Action>
        </Row>
        {db.presets.length > 0 && (
          <Library
            ui={ui}
            presets={db.presets}
            {...{ labels, name, run, remove }}
            write={writeLabels}
          />
        )}
      </Card>
      <p className="hint">
        {tr(
          "Набор сохраняет 23 параметра профиля на диске. Для переименования или копии введи новое имя в поле выше. Перед переносом можно проверить отличия.",
        )}
      </p>
      {preview && (
        <Changes
          ui={ui}
          preview={preview}
          merge={merge}
          savePreset={(name, onError) =>
            run("presetImport", { ...preview.importArgs, name }, undefined, onError)}
          close={() => display(null)}
        />
      )}
      {db.presets.length > 1 && (
        <Card title={tr("Сравнение наборов")}>
          <ComparePair ui={ui} entries={db.presets.map((n) => [n, n])} display={display} />
        </Card>
      )}
      <Card title={tr("Импорт и экспорт")}>
        <textarea
          value={content}
          maxLength="16384"
          aria-label={tr("JSON набора")}
          placeholder={tr("Вставь JSON набора или выгрузи текущие настройки")}
          onChange={(e) => write(e.target.value)}
        />
        <div className="actions">
          <Action onClick={() => run("presetExport")}>
            {tr("Экспортировать")}
          </Action>
          <Action
            disabled={!content}
            onClick={() => run("presetImport", { content })}
          >
            {tr("Проверить")}
          </Action>
          <Action
            disabled={!content || !name.trim() || ui.busy}
            onClick={() => run("presetImport", { content }, name.trim())}
          >
            {tr("Импортировать")}
          </Action>
        </div>
      </Card>
      {!window.preview && <Vault ui={ui} onRestored={reloadProfiles} />}
      <Card title={tr("История профиля")}>
        <p className="hint">
          {tr("Здесь можно сравнить и перенести в черновик только поля редактора.")}
        </p>
        {db.revisions.length > 1 && <ComparePair ui={ui} revision display={display}
          entries={db.revisions.map(({ id, stamp }, i) => [id, (i + 1) + " · " + date(stamp)])} />}
        {!db.revisions.length ? (
          <p>
            {tr("После первого изменения здесь появится предыдущая версия.")}
          </p>
        ) : (
          db.revisions.map((r) => (
            <Row key={r.id} title={date(r.stamp)}>
              <Action onClick={() => run("revisionRead", { id: r.id })}>
                {tr("Сравнить")}
              </Action>
            </Row>
          ))
        )}
      </Card>
    </>
  );
}
function Chart({ frames }) {
  if (!frames?.length) return null;
  const top = Math.max(1, ...frames);
  return (
    <svg
      className="chart"
      role="img"
      aria-label={tr("История FPS, максимум ") + top}
      viewBox="0 0 760 95"
      preserveAspectRatio="none"
    >
      <polyline
        fill="none"
        stroke="white"
        strokeWidth="2"
        points={frames
          .map((n, i) =>
            [(i * 760) / (frames.length - 1 || 1), 94 - (n / top) * 90].join(
              ",",
            ),
          )
          .join(" ")}
      />
    </svg>
  );
}
function Diagnostics({ ui }) {
  const [info, set] = useState(null),
    [failure, setFailure] = useState(false),
    [loading, setLoading] = useState(true),
    [db, list] = useState(null),
    [picked, choose] = useState([]),
    [compare, pair] = useState(null),
    [bundle, show] = useState(null),
    [retention, cleanup] = useState(null);
  async function refresh() {
    setLoading(true);
    setFailure(false);
    const [diagnosis, sessions] = await Promise.allSettled([
      call("doctor"),
      call("sessions"),
    ]);
    if (diagnosis.status === "fulfilled") set(diagnosis.value);
    if (sessions.status === "fulfilled") {
      list(sessions.value);
      choose([]);
      pair(null);
    }
    if (diagnosis.status === "rejected" || sessions.status === "rejected")
      setFailure(true);
    setLoading(false);
  }
  useEffect(() => {
    refresh().catch(ui.error);
  }, []);
  const perform = ui.perform;
  const page = sessionPage(db);
  function changePage(offset) {
    return perform(async () => {
      list(await call("sessions", { offset }));
      document.getElementById("history")?.scrollIntoView();
    });
  }
  async function select(id) {
    const next = picked.includes(id)
      ? picked.filter((x) => x !== id)
      : [...picked.slice(-1), id];
    choose(next);
    if (next.length === 2)
      pair(await call("sessionCompare", { id: next[0], other: next[1] }));
    else pair(null);
  }
  function issue(action) {
    if (action === "reconnect" || action === "check_connection")
      return ui.command("reconnect");
    if (action === "restore_profile" || action === "review_profile")
      return ui.go(4);
    if (action === "review_capture") return ui.go(1);
    if (action === "view_sessions")
      return document.getElementById("history")?.scrollIntoView();
    return perform(refresh);
  }
  return (
    <>
      <Card title={tr("Проверка состояния")} className="diagnosis">
        <Row title={<DeviceStatus state={ui.device} />}>
          <Action
            id="check-connection"
            disabled={ui.busy || loading}
            onClick={() =>
              perform(async () => {
                if (ui.s.standalone) await ui.probe();
                await refresh();
              })
            }
          >
            <RefreshCw size={20} /> {loading ? tr("Проверка…") : tr("Проверить")}
          </Action>
        </Row>
        {ui.s.standalone && <p className="hint">{tr("Автономный редактор без платы")}</p>}
        {failure && (
          <div className="diagnosisFailure" role="alert">
            {tr("Часть данных не обновилась.")}
            <Action disabled={ui.busy} onClick={() => perform(refresh)}>{tr("Повторить")}</Action>
          </div>
        )}
        <dl className="healthMetrics" aria-busy={loading}>
          <div>
            <dt>{tr("Частота захвата")}</dt>
            <dd>{ui.s.fps == null ? "—" : ui.s.fps + " FPS"}</dd>
          </div>
          <div>
            <dt>{info?.source === "journal" ? tr("Ответ в последнем сеансе") : tr("Последний ответ")}</dt>
            <dd>{info?.last_reply_age_s == null
              ? "—"
              : Number(info.last_reply_age_s).toLocaleString(ui.lang, {
                  minimumFractionDigits: 2, maximumFractionDigits: 2,
                }) + tr(" с")}</dd>
          </div>
          <div>
            <dt>{tr("Сеансы на странице")}</dt>
            <dd>{db ? page.loaded : "—"}</dd>
            {db && <small>{tr("Всего файлов")} · {page.total} · {tr("Пропущено")} · {page.skipped}</small>}
          </div>
        </dl>
        {info?.issues?.map((x) => {
          const labels = issueLabels(x);
          return (
            <Row key={x.code} title={labels.title}>
              <Action disabled={ui.busy || loading} onClick={() => issue(x.action)}>
                {labels.action}
              </Action>
            </Row>
          );
        })}
        {info && (
          <details>
            <summary>{tr("Отчёт")}</summary>
            <dl className="doctorReport">
              {reportRows(info.rows).map(({ heading, detail }, i) => (
                <div key={i}>
                  <dt>{heading}</dt>
                  <dd>{detail}</dd>
                </div>
              ))}
            </dl>
          </details>
        )}
      </Card>
      <Performance ui={ui} />
      <div id="history" />
      <Card title={tr("Сеансы")}>
        {db && !page.total && (
          <p>{tr("Здесь появятся данные после завершения сеанса.")}</p>
        )}
        {db && page.total > 0 && (
          <Row title={<span role="status">{page.start + 1}–{page.end} / {page.total} · {tr("Пропущено")} · {page.skipped}</span>}>
            <Action disabled={loading || ui.busy || page.previous == null} onClick={() => changePage(page.previous)}>
              {tr("Назад")}
            </Action>
            <Action disabled={loading || ui.busy || page.next == null} onClick={() => changePage(page.next)}>
              {tr("Вперёд")}
            </Action>
          </Row>
        )}
        {!db && <p>{loading ? tr("Проверка…") : tr("Нет данных")}</p>}
        {db?.sessions.map((x) => (
          <div key={x.id}>
            <Row title={date(x.saved_at)}>
              <span>{text(x.fps)} FPS</span>
              <Action
                aria-label={tr("Закрепить") + " · " + date(x.saved_at)}
                aria-pressed={x.pinned}
                primary={x.pinned}
                onClick={() =>
                  perform(async () =>
                    list(
                      await call("sessionPin", { id: x.id, pinned: !x.pinned, offset: page.start }),
                    ),
                  )
                }
              >
                <Pin />
              </Action>
              <Action
                primary={picked.includes(x.id)}
                aria-pressed={picked.includes(x.id)}
                disabled={ui.busy}
                onClick={() => perform(() => select(x.id))}
              >
                {picked.includes(x.id) ? tr("Выбран") : tr("Сравнить")}
              </Action>
            </Row>
            <Chart frames={x.fps_history} />
          </div>
        ))}
        {compare && (
          <div>
            {["fps", "frames", "errors", "version", "monitor", "capture"].map(
              (k, i) => (
                <Row
                  key={k}
                  title={
                    [
                      "FPS",
                      tr("Кадры"),
                      tr("Ошибки"),
                      tr("Версия"),
                      tr("Дисплей"),
                      tr("Область"),
                    ][i]
                  }
                >
                  {text(compare.before[k])} → {text(compare.after[k])}
                </Row>
              ),
            )}
          </div>
        )}
        <Row title={tr("Хранение журнала")}>
          <Action
            onClick={() =>
              perform(async () =>
                cleanup(
                  await call("retentionPreview", { max_bytes: 104857600 }),
                ),
              )
            }
          >
            {tr("Проверить лимит 100 МиБ")}
          </Action>
        </Row>
        {retention && (
          <Row
            title={tr("К удалению ") + retention.files.length + tr(" сеансов")}
          >
            <Action onClick={() => cleanup(null)}>{tr("Отмена")}</Action>
            <Action
              disabled={!retention.files.length}
              onClick={() =>
                perform(async () => {
                  await call("retentionApply", { id: retention.id });
                  cleanup(null);
                  await refresh();
                })
              }
            >
              {tr("Подтвердить очистку")}
            </Action>
          </Row>
        )}
      </Card>
      <Card title={tr("Поддержка")}>
        <Row title={tr("Пакет без исходных журналов")}>
          <Action
            onClick={() =>
              perform(async () => show(await call("bundlePreview")))
            }
          >
            {tr("Посмотреть")}
          </Action>
        </Row>
        {bundle && (
          <>
            <p>
              {tr("Исключено файлов ·")}
              {bundle.skipped.length}
            </p>
            {bundle.files.map((file) => (
              <details key={file}>
                <summary>{file}</summary>
                <pre>{bundle.contents[file]}</pre>
              </details>
            ))}
            <div className="actions">
              <Action onClick={() => show(null)}>{tr("Отмена")}</Action>
              <Action
                primary
                onClick={() =>
                  perform(async () => {
                    const r = await call("bundleSave", { id: bundle.id });
                    ui.notify(tr("Сохранено локально · ") + r.folder);
                    show(null);
                  })
                }
              >
                {tr("Сохранить на ПК")}
              </Action>
            </div>
          </>
        )}
      </Card>
    </>
  );
}
function Firmware({ ui }) {
  const [info, set] = useState(null);
  useEffect(() => {
    call("firmwareInfo").then(set).catch(ui.error);
  }, []);
  async function open() {
    if (
      !(await ui.confirm({
        title: tr("Открыть мастер прошивки?"),
        body: tr(
          "Сеанс будет остановлен. Продолжение потребует подтверждения в мастере и физического доступа к плате.",
        ),
        buttons: confirmButtons(),
      }))
    )
      return;
    await ui.perform(async () => {
      await call("pause", { enabled: true });
      await call("flash", { confirmed: true });
    });
  }
  return (
    <>
      <Card title="Arduino Leonardo">
        <Row title={tr("Установленная версия")}>
          {ui.s.connected ? "v" + ui.s.firmware : tr("Не проверялась")}
        </Row>
        <Row title={tr("Комплект прошивки")}>
          {info?.verified ? tr("Проверен") : info?.summary || tr("Проверка…")}
        </Row>
      </Card>
      <Card title={tr("Порядок обновления")}>
        {[
          tr("Проверить загрузчик и при необходимости нажать RESET"),
          tr("Сохранить резервную копию, если плата не пустая"),
          tr("Повторно нажать RESET по запросу мастера"),
          tr("Записать и проверить прошивку"),
          tr("Подключиться и проверить версию"),
        ].map((x, i) => (
          <Row key={i} title={i + 1 + "　" + x} />
        ))}
      </Card>
      <div className="actions">
        {!ui.s.canFlash && (
          <small>{tr("Откройте сеанс через трей для прошивки")}</small>
        )}
        <Action
          primary
          disabled={!ui.s.canFlash || !info?.verified || ui.busy || ui.dirty}
          onClick={open}
        >
          {tr("Открыть мастер")}
        </Action>
      </div>
    </>
  );
}
function DeveloperControls({ui}){
  const t=key=>clipText(ui.lang,key);
  const visible=!!ui.prefs.showTrigger;
  const live=!ui.s.standalone&&!window.preview;
  return <section id="developer-controls" className="developer card glass" aria-label={t("developers")} tabIndex={-1}>
    <div className="clip-row"><h2>{t("developers")}</h2>
      <button className="clip-chip" onClick={ui.closeDeveloper}>{tr("Закрыть")}</button>
    </div>
    <Row title={t("reveal")}>
      <Switch name={t("reveal")} id="show-trigger" value={visible} disabled={live||ui.busy||ui.data.controllerUnavailable||ui.dirty}
        onChange={v=>ui.setController(v,false)}/>
    </Row>
    {ui.data.controllerUnavailable?<p>{t("inspectProfile")}</p>:
      live?<p>{t("activeDevice")}</p>:ui.dirty?<p>{tr("Проверка изменений")}</p>:null}
  </section>;
}
function Settings({ ui }) {
  return (
    <>
      {ui.developer&&<DeveloperControls ui={ui}/>}
      <Card title={tr("Окно")}>
        {Object.entries({
          still: tr("Уменьшить движение"),
          opaque: tr("Уменьшить прозрачность"),
          highContrast: tr("Высокая контрастность"),
          pauseWave: tr("Остановить фоновую волну"),
        }).map(([k, label]) => (
          <Row key={k} title={label}>
            <Switch
              name={label}
              value={ui.prefs[k]}
              onChange={(v) => ui.preference(k, v)}
            />
          </Row>
        ))}
        <Transparency ui={ui} />
        <Row title={tr("Масштаб интерфейса")}>
          <Select
            id="ui-scale"
            name={tr("Масштаб интерфейса")}
            className="uiScale"
            value={ui.prefs.scale ?? 100}
            options={[
              [90, "90 %"],
              [100, "100 %"],
              [110, "110 %"],
            ]}
            change={(v) => ui.preference("scale", Number(v))}
          />
        </Row>
      </Card>
      <StudioPreferences ui={ui} />
      <Card title={tr("Приложение")}>
        <Row title={tr("Запускать вместе с Windows")}>
          <Switch
            disabled={ui.busy}
            name={tr("Запускать вместе с Windows")}
            value={ui.s.autostart}
            onChange={(v) => ui.toggleSetting("autostart", v)}
          />
        </Row>
      </Card>
      <Distribution ui={ui} />
      <Card title={tr("Восстановление")}>
        <Row title={tr("Файлы текущей поставки")}>
          <Action
            disabled={ui.busy}
            onClick={() =>
              ui.perform(async () => {
                const r = await call("checkLocal");
                ui.notify(tr("Проверена поставка ") + r.version);
              })
            }
          >
            {tr("Проверить")}
          </Action>
        </Row>
        {!ui.data.desktopOnly && <Row title={tr("Точка восстановления")}>
          <Action
            disabled={ui.busy || ui.dirty}
            onClick={() =>
              ui.perform(async () => {
                if (
                  await ui.confirm({
                    title: tr("Сохранить комплект восстановления?"),
                    body: tr(
                      "Понадобятся проверенные файлы поставки, профиль и прошивка.",
                    ),
                    buttons: confirmButtons(),
                  })
                ) {
                  const r = await call("restorePoint", { confirmed: true });
                  ui.notify(tr("Создана копия · ") + r.id);
                }
              })
            }
          >
            {tr("Создать")}
          </Action>
        </Row>}
      </Card>
      <Card title={tr("Клавиатура")}>
        <Row title={tr("Поиск")}>Ctrl + K</Row>
        {ui.controller&&<Row title={tr("Применить изменения")}>Ctrl + S</Row>}
        {ui.controller&&<Row title={tr("Отменить / повторить")}>Ctrl + Z / Ctrl + Y</Row>}
        <Row title={tr("Выйти из полноэкранного режима")}>Esc</Row>
      </Card>
    </>
  );
}
function Transparency({ ui }) {
  const value = ui.prefs.transparency ?? 100;
  const [preview, set] = useState(value);
  useEffect(() => set(value), [value]);
  function commit() {
    if (preview !== value) ui.preference("transparency", preview);
  }
  const label = tr("Прозрачность");
  return (
    <Row title={label}>
      <input type="range" min="0" max="100" step="5" aria-label={label}
        disabled={ui.prefs.opaque || ui.prefs.highContrast}
        value={preview}
        onChange={(e) => {
          set(e.target.valueAsNumber);
          e.target.closest(".shell").style.setProperty("--transparency", e.target.valueAsNumber / 100);
        }}
        onPointerUp={commit} onPointerCancel={commit} onBlur={commit} onKeyUp={commit}
      />
      <span>{ui.prefs.opaque || ui.prefs.highContrast ? 0 : preview}%</span>
    </Row>
  );
}
export function Tools({ ui }) {
  const Component = [Profiles, Diagnostics, Firmware, Settings][ui.page - 4];
  return (
    <div className="tools">
      <Component ui={ui} />
    </div>
  );
}
