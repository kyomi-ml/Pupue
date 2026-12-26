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

const date = (value) => (value ? new Date(value).toLocaleString("ru-RU") : "—");
const confirmButtons = [
  ["Отменить", false],
  ["Продолжить", true],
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
        ui.notify("Наборы обновлены");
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
        title: "Удалить набор «" + n + "»?",
        body: "Действующий профиль сохранится.",
        buttons: [
          ["Отменить", false],
          ["Удалить", true],
        ],
      })
    )
      run("presetDelete", { name: n });
  }
  function merge() {
    ui.patch(preview.edits);
    display(null);
    ui.notify("Изменения перенесены в черновик. Проверьте и примените их.");
    ui.go(1);
  }
  return (
    <>
      <Card title="Наборы настроек">
        <Row title={db.presets.length + " из " + (db.limit || 9)}>
          <input
            placeholder="Название"
            aria-label="Название набора"
            className="name glass"
            maxLength="64"
            value={name}
            onChange={(e) => type(e.target.value)}
          />
          <Action
            disabled={!name || ui.dirty}
            onClick={() => run("presetSave", { name })}
          >
            Сохранить
          </Action>
        </Row>
        {db.presets.map((n) => (
          <Row key={n} title={n} onOpen={() => run("presetRead", { name: n })}>
            <Action
              title="Введите новое имя в поле выше"
              disabled={!name}
              onClick={() => run("presetRename", { name: n, newName: name })}
            >
              Переименовать
            </Action>
            <Action
              disabled={!name}
              title="Дублировать под новым именем"
              onClick={() => run("presetDuplicate", { name: n, newName: name })}
            >
              <Copy />
            </Action>
            <Action
              title="Экспорт"
              onClick={() => run("presetExport", { name: n })}
            >
              <Download />
            </Action>
            <Action title="Удалить" onClick={() => remove(n)}>
              <Trash2 />
            </Action>
          </Row>
        ))}
      </Card>
      <p className="hint">
        Набор сохраняет 23 параметра профиля на диске. Для переименования или
        копии введи новое имя в поле выше. Перед переносом можно проверить
        отличия.
      </p>
      {preview && (
        <dialog open className="inspection">
          <h2>Проверка изменений</h2>
          {preview.changes.map((c) => (
            <Row key={c.key} title={ui.fields[c.key]?.label || c.key}>
              {text(c.before)} → {text(c.after)}
            </Row>
          ))}
          {!preview.changes.length && <p>Значения совпадают.</p>}
          <p>
            {Object.keys(preview.edits).length} полей редактора. Пропущено{" "}
            {preview.skipped.length}.
          </p>
          <div className="actions">
            <Action onClick={() => display(null)}>Отменить</Action>
            <Action primary onClick={merge}>
              В черновик
            </Action>
          </div>
        </dialog>
      )}
      <Card title="Импорт и экспорт">
        <textarea
          value={content}
          maxLength="16384"
          aria-label="JSON набора"
          placeholder="Вставь JSON набора или выгрузи текущие настройки"
          onChange={(e) => write(e.target.value)}
        />
        <div className="actions">
          <Action onClick={() => run("presetExport")}>Экспортировать</Action>
          <Action
            disabled={!content}
            onClick={() => run("presetImport", { content })}
          >
            Проверить
          </Action>
          <Action
            disabled={!content || !name}
            onClick={() => run("presetImport", { name, content })}
          >
            Импортировать
          </Action>
        </div>
      </Card>
      <Card title="История профиля">
        {!db.revisions.length ? (
          <p>После первого изменения здесь появится предыдущая версия.</p>
        ) : (
          db.revisions.map((r) => (
            <Row key={r.id} title={date(r.stamp)}>
              <Action onClick={() => run("revisionRead", { id: r.id })}>
                Сравнить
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
      aria-label={"История FPS, максимум " + top}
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
      <Card title="Проверка состояния">
        <Row
          title={
            ui.s.connected
              ? "Плата подключена"
              : ui.s.checked
                ? "Нет ответа платы"
                : "Плата не проверялась"
          }
        >
          <Action disabled={ui.busy} onClick={() => perform(refresh)}>
            <RefreshCw size={20} /> Проверить
          </Action>
        </Row>
        <Row title="Частота захвата">
          {ui.s.fps == null ? "Нет данных" : ui.s.fps + " FPS"}
        </Row>
        <Row title="Последний ответ">
          {info?.last_reply_age_s == null
            ? "Нет данных"
            : Number(info.last_reply_age_s).toFixed(2) + " с"}
        </Row>
        <Row title="Захват и контроль сеанса">GDI · 2 000 мс</Row>
        {info?.issues?.map((x) => (
          <Row key={x.code} title={x.title || x.code}>
            <Action onClick={() => issue(x.action)}>
              {x.action_label || "Повторить"}
            </Action>
          </Row>
        ))}
        {info && (
          <details>
            <summary>Отчёт</summary>
            <pre>{JSON.stringify(info.rows, null, 2)}</pre>
          </details>
        )}
      </Card>
      <div id="history" />
      <Card title="Сеансы">
        {!db.sessions.length && (
          <p>Здесь появятся данные после завершения сеанса.</p>
        )}
        {db.sessions.map((x) => (
          <div key={x.id}>
            <Row title={date(x.saved_at)}>
              <span>{text(x.fps)} FPS</span>
              <Action
                aria-label="Закрепить"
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
                {picked.includes(x.id) ? "Выбран" : "Сравнить"}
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
                    ["FPS", "Кадры", "Ошибки", "Версия", "Дисплей", "Область"][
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
        <Row title="Хранение журнала">
          <Action
            onClick={() =>
              perform(async () =>
                cleanup(
                  await call("retentionPreview", { max_bytes: 104857600 }),
                ),
              )
            }
          >
            Проверить лимит 100 МиБ
          </Action>
        </Row>
        {retention && (
          <Row title={"К удалению " + retention.files.length + " сеансов"}>
            <Action onClick={() => cleanup(null)}>Отмена</Action>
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
              Подтвердить очистку
            </Action>
          </Row>
        )}
      </Card>
      <Card title="Поддержка">
        <Row title="Пакет без исходных журналов">
          <Action
            onClick={() =>
              perform(async () => show(await call("bundlePreview")))
            }
          >
            Посмотреть
          </Action>
        </Row>
        {bundle && (
          <>
            <p>Исключено файлов · {bundle.skipped.length}</p>
            {bundle.files.map((file) => (
              <details key={file}>
                <summary>{file}</summary>
                <pre>{bundle.contents[file]}</pre>
              </details>
            ))}
            <div className="actions">
              <Action onClick={() => show(null)}>Отмена</Action>
              <Action
                primary
                onClick={() =>
                  perform(async () => {
                    const r = await call("bundleSave", { id: bundle.id });
                    ui.notify("Сохранено локально · " + r.folder);
                    show(null);
                  })
                }
              >
                Сохранить на ПК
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
        title: "Открыть мастер прошивки?",
        body: "Сеанс будет остановлен. Продолжение потребует подтверждения в мастере и физического доступа к плате.",
        buttons: confirmButtons,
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
        <Row title="Установленная версия">
          {ui.s.connected ? "v" + ui.s.firmware : "Не проверялась"}
        </Row>
        <Row title="Комплект прошивки">
          {info?.verified ? "Проверен" : info?.summary || "Проверка…"}
        </Row>
      </Card>
      <Card title="Порядок обновления">
        {[
          "Проверить загрузчик и при необходимости нажать RESET",
          "Сохранить резервную копию, если плата не пустая",
          "Повторно нажать RESET по запросу мастера",
          "Записать и проверить прошивку",
          "Подключиться и проверить версию",
        ].map((x, i) => (
          <Row key={i} title={i + 1 + "　" + x} />
        ))}
      </Card>
      <div className="actions">
        {!ui.s.canFlash && (
          <small>Откройте сеанс через трей для прошивки</small>
        )}
        <Action
          primary
          disabled={!ui.s.canFlash || !info?.verified || ui.busy || ui.dirty}
          onClick={open}
        >
          Открыть мастер
        </Action>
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
          ? "Доступна " + result.version
          : "Установлена последняя версия",
      );
    } catch (e) {
      ui.error(e);
    } finally {
      wait(false);
    }
  }
  return (
    <>
      <Card title="Окно">
        {Object.entries({
          still: "Уменьшить движение",
          opaque: "Уменьшить прозрачность",
          pauseWave: "Остановить фоновую волну",
        }).map(([k, label]) => (
          <Row key={k} title={label}>
            <Switch
              name={label}
              value={ui.prefs[k]}
              onChange={(v) => ui.preference(k, v)}
            />
          </Row>
        ))}
        <Row title="Масштаб интерфейса">
          <Select
            id="ui-scale"
            name="Масштаб интерфейса"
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
        <Row title="Компактное окно">
          <Action onClick={ui.compact}>Открыть</Action>
        </Row>
      </Card>
      <Card title="Приложение">
        {Object.entries({
          sound: "Звуки",
          autostart: "Запускать вместе с Windows",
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
            {checking ? "Проверка…" : "Проверить обновления"}
          </Action>
        </Row>
        {version && <p>{version}</p>}
      </Card>
      <Card title="Восстановление">
        <Row title="Файлы текущей поставки">
          <Action
            disabled={ui.busy}
            onClick={() =>
              ui.perform(async () => {
                const r = await call("checkLocal");
                ui.notify("Проверена поставка " + r.version);
              })
            }
          >
            Проверить
          </Action>
        </Row>
        <Row title="Точка восстановления">
          <Action
            disabled={ui.busy || ui.dirty}
            onClick={() =>
              ui.perform(async () => {
                if (
                  await ui.confirm({
                    title: "Сохранить комплект восстановления?",
                    body: "Понадобятся проверенные файлы поставки, профиль и прошивка.",
                    buttons: confirmButtons,
                  })
                ) {
                  const r = await call("restorePoint", { confirmed: true });
                  ui.notify("Создана копия · " + r.id);
                }
              })
            }
          >
            Создать
          </Action>
        </Row>
      </Card>
      <Card title="Клавиатура">
        <Row title="Поиск">Ctrl + K</Row>
        <Row title="Применить изменения">Ctrl + S</Row>
        <Row title="Отменить / повторить">Ctrl + Z / Ctrl + Y</Row>
        <Row title="Выйти из полноэкранного режима">Esc</Row>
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
