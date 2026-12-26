import { tr } from "./locale.mjs";
import React, { useEffect, useState } from "react";
import { Action, Card, Row, Switch, Select } from "./controls";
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

const date = (value) => (value ? new Date(value).toLocaleString(document.documentElement.lang) : "—");
const confirmButtons = () => [
  [tr("Отменить"), false],
  [tr("Продолжить"), true],
];
function Profiles({ ui }) {
  const [db, set] = useState({ presets: [], revisions: [] }),
    [name, type] = useState(""),
    [preview, display] = useState(null),
    [content, write] = useState("");
  function run(action, args = {}) {
    return ui.perform(async () => {
      const r = await call(action, args);
      if (r.presets) {
        set(r);
        type("");
        ui.notify(tr("Наборы обновлены"));
      }
      if (r.edits) display(r);
      if (r.content) write(r.content);
    });
  }
  useEffect(() => {
    call("profiles").then(set).catch(ui.error);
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
  function merge() {
    ui.patch(preview.edits);
    display(null);
    ui.notify(tr("Изменения перенесены в черновик. Проверьте и примените их."));
    ui.go(1);
  }
  return (
    <>
      <Card title={tr("Наборы настроек")}>
        <Row title={db.presets.length + tr(" из ") + (db.limit || 9)}>
          <input
            placeholder={tr("Название")}
            aria-label={tr("Название набора")}
            className="name glass"
            maxLength="64"
            value={name}
            onChange={(e) => type(e.target.value)}
          />
          <Action
            disabled={!name || ui.dirty}
            onClick={() => run("presetSave", { name })}
          >
            {tr("Сохранить")}</Action>
        </Row>
        {db.presets.map((n) => (
          <Row key={n} title={n} onOpen={() => run("presetRead", { name: n })}>
            <Action
              title={tr("Введите новое имя в поле выше")}
              disabled={!name}
              onClick={() => run("presetRename", { name: n, newName: name })}
            >
              {tr("Переименовать")}</Action>
            <Action
              disabled={!name}
              title={tr("Дублировать под новым именем")}
              onClick={() => run("presetDuplicate", { name: n, newName: name })}
            >
              <Copy />
            </Action>
            <Action
              title={tr("Экспорт")}
              onClick={() => run("presetExport", { name: n })}
            >
              <Download />
            </Action>
            <Action title={tr("Удалить")} onClick={() => remove(n)}>
              <Trash2 />
            </Action>
          </Row>
        ))}
      </Card>
      <p className="hint">
        {tr("Набор сохраняет 23 параметра профиля на диске. Для переименования или копии введи новое имя в поле выше. Перед переносом можно проверить отличия.")}</p>
      {preview && (
        <dialog open className="inspection">
          <h2>{tr("Проверка изменений")}</h2>
          {preview.changes.map((c) => (
            <Row key={c.key} title={ui.fields[c.key]?.label || c.key}>
              {text(c.before)} → {text(c.after)}
            </Row>
          ))}
          {!preview.changes.length && <p>{tr("Значения совпадают.")}</p>}
          <p>
            {Object.keys(preview.edits).length} {tr("полей редактора. Пропущено")}{" "}
            {preview.skipped.length}.
          </p>
          <div className="actions">
            <Action onClick={() => display(null)}>{tr("Отменить")}</Action>
            <Action primary onClick={merge}>
              {tr("В черновик")}</Action>
          </div>
        </dialog>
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
          <Action onClick={() => run("presetExport")}>{tr("Экспортировать")}</Action>
          <Action
            disabled={!content}
            onClick={() => run("presetImport", { content })}
          >
            {tr("Проверить")}</Action>
          <Action
            disabled={!content || !name}
            onClick={() => run("presetImport", { name, content })}
          >
            {tr("Импортировать")}</Action>
        </div>
      </Card>
      <Card title={tr("История профиля")}>
        {!db.revisions.length ? (
          <p>{tr("После первого изменения здесь появится предыдущая версия.")}</p>
        ) : (
          db.revisions.map((r) => (
            <Row key={r.id} title={date(r.stamp)}>
              <Action onClick={() => run("revisionRead", { id: r.id })}>
                {tr("Сравнить")}</Action>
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
    [db, list] = useState({ sessions: [] }),
    [picked, choose] = useState([]),
    [compare, pair] = useState(null),
    [bundle, show] = useState(null),
    [retention, cleanup] = useState(null);
  async function refresh() {
    const [i, d] = await Promise.all([call("doctor"), call("sessions")]);
    set(i);
    list(d);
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
      <Card title={tr("Проверка состояния")}>
        <Row
          title={tr(ui.device.text)}
        >
          <Action disabled={ui.busy} onClick={() => perform(async () => {
            if (ui.s.standalone) await ui.probe();
            await refresh();
          })}>
            <RefreshCw size={20} /> {tr("Проверить")}</Action>
        </Row>
        <Row title={tr("Частота захвата")}>
          {ui.s.fps == null ? tr("Нет данных") : ui.s.fps + " FPS"}
        </Row>
        <Row title={tr("Последний ответ")}>
          {info?.last_reply_age_s == null
            ? tr("Нет данных")
            : Number(info.last_reply_age_s).toFixed(2) + tr(" с")}
        </Row>
        <Row title={tr("Захват и контроль сеанса")}>{tr("GDI · 2 000 мс")}</Row>
        {info?.issues?.map((x) => (
          <Row key={x.code} title={x.title || x.code}>
            <Action onClick={() => issue(x.action)}>
              {x.action_label || tr("Повторить")}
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
      <div id="history" />
      <Card title={tr("Сеансы")}>
        {!db.sessions.length && (
          <p>{tr("Здесь появятся данные после завершения сеанса.")}</p>
        )}
        {db.sessions.map((x) => (
          <div key={x.id}>
            <Row title={date(x.saved_at)}>
              <span>{text(x.fps)} FPS</span>
              <Action
                aria-label={tr("Закрепить")}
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
                    ["FPS", tr("Кадры"), tr("Ошибки"), tr("Версия"), tr("Дисплей"), tr("Область")][
                      i
                    ]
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
            {tr("Проверить лимит 100 МиБ")}</Action>
        </Row>
        {retention && (
          <Row title={tr("К удалению ") + retention.files.length + tr(" сеансов")}>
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
              {tr("Подтвердить очистку")}</Action>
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
            {tr("Посмотреть")}</Action>
        </Row>
        {bundle && (
          <>
            <p>{tr("Исключено файлов ·")}{bundle.skipped.length}</p>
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
                {tr("Сохранить на ПК")}</Action>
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
        body: tr("Сеанс будет остановлен. Продолжение потребует подтверждения в мастере и физического доступа к плате."),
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
          {tr("Открыть мастер")}</Action>
      </div>
    </>
  );
}
function Settings({ ui }) {
  const [options, change] = useState({
      sound: ui.data.sound,
      autostart: ui.data.autostart,
    }),
    [checking, wait] = useState(false),
    [version, update] = useState(null);
  async function updates() {
    wait(true);
    try {
      const result = await call("updates");
      update(
        result.version
          ? tr("Доступна ") + result.version
          : tr("Установлена последняя версия"),
      );
    } catch (e) {
      ui.error(e);
    } finally {
      wait(false);
    }
  }
  return (
    <>
      <Card title={tr("Окно")}>
        <Row title={ui.lang === "en" ? "Language" : "Язык"}>
          <Select id="language" name="Language / Язык" value={ui.prefs.lang ?? "ru"}
            options={[["ru","Русский"],["en","English"],["auto",ui.lang === "en" ? "System" : "Системный"]]}
            change={v=>ui.preference("lang",v)} />
        </Row>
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
      <Card title={tr("Приложение")}>
        {Object.entries({
          sound: tr("Звуки"),
          autostart: tr("Запускать вместе с Windows"),
        }).map(([k, label]) => (
          <Row key={k} title={label}>
            <Switch
              disabled={ui.busy}
              name={label}
              value={options[k]}
              onChange={(v) =>
                ui.perform(async () => {
                  const r = await call(k, { enabled: v });
                  change({ ...options, [k]: r.enabled });
                })
              }
            />
          </Row>
        ))}
        <Row title={"Silune · " + ui.data.version}>
          <Action disabled={checking} onClick={updates}>
            {checking ? tr("Проверка…") : tr("Проверить обновления")}
          </Action>
        </Row>
        {version && <p>{version}</p>}
      </Card>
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
            {tr("Проверить")}</Action>
        </Row>
        <Row title={tr("Точка восстановления")}>
          <Action
            disabled={ui.busy || ui.dirty}
            onClick={() =>
              ui.perform(async () => {
                if (
                  await ui.confirm({
                    title: tr("Сохранить комплект восстановления?"),
                    body: tr("Понадобятся проверенные файлы поставки, профиль и прошивка."),
                    buttons: confirmButtons(),
                  })
                ) {
                  const r = await call("restorePoint", { confirmed: true });
                  ui.notify(tr("Создана копия · ") + r.id);
                }
              })
            }
          >
            {tr("Создать")}</Action>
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
