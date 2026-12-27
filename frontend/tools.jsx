import { Library, Changes } from "./library";
import { updateLibrary } from "./draft.mjs";
import { Performance } from "./performance";
import { Distribution } from "./distribution";
import { StudioPreferences } from "./studio";
import { tr } from "./locale.mjs";
import React, { useEffect, useState } from "react";
import { Action, Card, Row, Switch, Select, DeviceStatus } from "./controls";
import { call, text, route } from "./bridge";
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
function Profiles({ ui }) {
  const [db, set] = useState({ presets: [], revisions: [] }),
    [name, type] = useState(""),
    [labels, label] = useState([]),
    [preview, display] = useState(null),
    [pair, setPair] = useState([]),
    [content, write] = useState("");
  async function writeLabels(record) {
    await call("workspaceSave", { key: "library", record });
    label(record);
  }
  function run(action, args = {}, importName) {
    return ui.perform(async () => {
      const r = await call(action, args);
      if (r.presets) {
        set(r);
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
          importArgs: importName && { content: args.content, name: importName },
        });
      if (r.content) write(r.content);
    });
  }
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
          label(updateLibrary(lib ?? [], db.presets));
        }
      })
      .catch(ui.error);
    return () => {
      active = false;
    };
  }, []);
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
    ui.patch(edits);
    display(null);
    ui.notify(tr("Изменения перенесены в черновик. Проверьте и примените их."));
    const [page, tab] = route(Object.keys(edits)[0]);
    ui.go(page, tab);
  }
  const left = db.presets.includes(pair[0]) ? pair[0] : db.presets[0];
  const other = db.presets.filter((n) => n !== left);
  const right = other.includes(pair[1]) ? pair[1] : other[0];
  function comparePresets() {
    ui.perform(async () => {
      const [a, b] = await Promise.all(
        [left, right].map((name) => call("presetRead", { name })),
      );
      display({
        pair: [left, right],
        compareTo: a.edits,
        edits: b.edits,
        skipped: [...new Set([...a.skipped, ...b.skipped])],
      });
    });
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
          savePreset={() => run("presetImport", preview.importArgs)}
          close={() => display(null)}
        />
      )}
      {db.presets.length > 1 && (
        <Card title={tr("Сравнение наборов")}>
          <div className="presetCompare">
            <Select
              id="compare-left"
              name={tr("Наборы настроек") + " A"}
              options={db.presets.map((n) => [n, n])}
              value={left}
              change={(n) => setPair([n, n === right ? left : right])}
            />
            <span aria-hidden>→</span>
            <Select
              id="compare-right"
              name={tr("Наборы настроек") + " B"}
              options={other.map((n) => [n, n])}
              value={right}
              change={(n) => setPair([left, n])}
            />
            <Action disabled={ui.busy} onClick={comparePresets}>{tr("Сравнить")}</Action>
          </div>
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
      <Card title={tr("История профиля")}>
        <p className="hint">
          {tr("Здесь можно сравнить и перенести в черновик только поля редактора.")}
        </p>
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
            <dt>{tr("Сеансы")}</dt>
            <dd>{db?.sessions.length ?? "—"}</dd>
          </div>
        </dl>
        {info?.issues?.map((x) => (
          <Row key={x.code} title={tr(x.title || x.code)}>
            <Action disabled={ui.busy || loading} onClick={() => issue(x.action)}>
              {tr(x.action_label || "Повторить")}
            </Action>
          </Row>
        ))}
        {info && (
          <details>
            <summary>{tr("Отчёт")}</summary>
            <pre>{JSON.stringify(info.rows, null, 2)}</pre>
          </details>
        )}
      </Card>
      <Performance ui={ui} />
      <div id="history" />
      <Card title={tr("Сеансы")}>
        {db?.sessions.length === 0 && (
          <p>{tr("Здесь появятся данные после завершения сеанса.")}</p>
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
                      await call("sessionPin", { id: x.id, pinned: !x.pinned }),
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
function Settings({ ui }) {
  return (
    <>
      <Card title={tr("Окно")}>
        {Object.entries({
          still: tr("Уменьшить движение"),
          opaque: tr("Уменьшить прозрачность"),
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
        <Row title={tr("Компактное окно")}>
          <Action onClick={ui.compact}>{tr("Открыть")}</Action>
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
        <Row title={tr("Точка восстановления")}>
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
        </Row>
      </Card>
      <Card title={tr("Клавиатура")}>
        <Row title={tr("Поиск")}>Ctrl + K</Row>
        <Row title={tr("Применить изменения")}>Ctrl + S</Row>
        <Row title={tr("Отменить / повторить")}>Ctrl + Z / Ctrl + Y</Row>
        <Row title={tr("Выйти из полноэкранного режима")}>Esc</Row>
      </Card>
    </>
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
