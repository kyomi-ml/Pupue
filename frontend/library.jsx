import React, { useRef, useState } from "react";
import {
  Archive,
  ArchiveRestore,
  Copy,
  Download,
  Star,
  Trash2,
  Tag,
  Pencil,
  Layers,
  Circle,
  Diamond,
  Square,
  Triangle,
  Hexagon,
} from "lucide-react";
import { Action, Row, Select } from "./controls";
import { StudioDialog } from "./studio";
import { presetChanges } from "./draft.mjs";
import { DiffTable } from "./diff";
import { tr } from "./locale.mjs";
import { studioText } from "./studio-i18n.mjs";
const marks = [Layers, Circle, Diamond, Square, Triangle, Hexagon];

export function Library({ ui, labels, write, presets, name, run, remove }) {
  const [query, filter] = useState(""),
    [view, change] = useState("all"),
    [folder, selectFolder] = useState(""),
    [item, edit] = useState(null);
  const t = (key) => studioText(ui.lang, key);
  const entries = presets.map(
    (name) => labels.find((x) => x.name === name) ?? { name },
  );
  const folders = [...new Set(entries.map((x) => x.folder).filter(Boolean))].sort();
  const active = folders.includes(folder) ? folder : "";
  const matches = entries
    .filter(
      (x) =>
        !!x.archived === (view === "archived") &&
        (view !== "stars" || x.starred) &&
        (view !== "recent" || x.usedAt) &&
        (!active || active === x.folder) &&
        [x.name, x.tags, x.note, x.folder]
          .join(" ")
          .toLowerCase()
          .includes(query.trim().toLowerCase()),
    )
    .sort((a, b) => view === "recent"
      ? b.usedAt - a.usedAt
      : Number(!!b.starred) - Number(!!a.starred));
  const save = (entry) =>
    ui.perform(async () => {
      await write([...labels.filter((x) => x.name !== entry.name), entry]);
      edit(null);
    });
  const placeholder = t("search");
  const star = t("stars"),
    tags = t("tags"),
    notes = t("note"),
    archive = t("archive");
  return (
    <>
      <Row
        title={
          <input
            className="glass tagQuery"
            placeholder={placeholder}
            aria-label={placeholder}
            value={query}
            onChange={(e) => filter(e.target.value)}
          />
        }
      >
        <Select
          id="library-view"
          name={t("filter")}
          value={view}
          change={change}
          options={[
            ["all", t("active")],
            ["stars", star],
            ["recent", tr("Недавние")],
            ["archived", archive],
          ]}
        />
      </Row>
      {folders.length > 0 && (
        <Row title={tr("Папка")}>
          <Select
            id="library-folder"
            name={tr("Папка")}
            options={[["", tr("Все папки")], ...folders.map((f) => [f, f])]}
            value={active}
            change={selectFolder}
          />
        </Row>
      )}
      {!matches.length && <p className="hint">{t("empty")}</p>}
      {matches.map((x) => {
        const n = x.name;
        const Icon = marks[x.icon ?? 0];
        const Store = x.archived ? ArchiveRestore : Archive;
        return (
          <Row
            key={n}
            icon={Icon}
            title={
              <span className="presetText">
                <span>{n}</span>
                <small>{view === "recent"
                  ? new Date(x.usedAt).toLocaleString(ui.lang) + " · ×" + x.uses
                  : [x.folder, x.tags || x.note].filter(Boolean).join(" · ")}</small>
              </span>
            }
            onOpen={() => run("presetRead", { name: n })}
          >
            <Action
              title={star}
              aria-label={star + " · " + n}
              aria-pressed={!!x.starred}
              onClick={() => save({ ...x, starred: !x.starred })}
            >
              <Star fill={x.starred ? "currentColor" : "none"} />
            </Action>
            <Action
              title={tags}
              aria-label={tags + " · " + n}
              onClick={() => edit(x)}
            >
              <Tag />
            </Action>
            <Action
              title={x.archived ? t("restore") : archive}
              onClick={() => save({ ...x, archived: !x.archived })}
            >
              <Store />
            </Action>
            <Action
              disabled={!name}
              title={
                tr("Переименовать") +
                " · " +
                tr("Введите новое имя в поле выше")
              }
              onClick={() => run("presetRename", { name: n, newName: name })}
            >
              <Pencil />
            </Action>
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
        );
      })}
      {item && (
        <StudioDialog
          title={item.name}
          className="labelEditor"
          onClose={() => edit(null)}
        >
          <h2>{item.name}</h2>
          <div className="actions">
            {marks.map((Mark, i) => (
              <Action
                key={i}
                aria-pressed={(item.icon ?? 0) === i}
                aria-label={t("icon") + " " + (i + 1)}
                onClick={() => edit({ ...item, icon: i })}
              >
                <Mark />
              </Action>
            ))}
          </div>
          <label>
            {tr("Папка")}
            <input
              className="glass"
              maxLength={48}
              list="folder-options"
              value={item.folder ?? ""}
              onChange={(e) => edit({ ...item, folder: e.target.value })}
            />
            <datalist id="folder-options">
              {folders.map((f) => <option value={f} key={f} />)}
            </datalist>
          </label>
          <label>
            {tags}
            <input
              className="glass"
              maxLength={120}
              value={item.tags ?? ""}
              onChange={(e) => edit({ ...item, tags: e.target.value })}
            />
          </label>
          <label>
            {notes}
            <textarea
              maxLength={256}
              value={item.note ?? ""}
              onChange={(e) => edit({ ...item, note: e.target.value })}
            />
          </label>
          <div className="actions">
            <Action onClick={() => edit(null)}>{tr("Отменить")}</Action>
            <Action primary disabled={ui.busy} onClick={() => save({ ...item, folder: item.folder?.trim() })}>
              {tr("Сохранить")}
            </Action>
          </div>
        </StudioDialog>
      )}
    </>
  );
}

export function Changes({ ui, preview, merge, savePreset, close }) {
  const importing = preview.importArgs;
  const [name, rename] = useState(importing?.name ?? "");
  const input = useRef();
  const [error, fail] = useState("");
  const changes = presetChanges(preview, ui.f);
  const [selected, set] = useState(() => new Set(
    changes.filter((c) => !c.locked).map((c) => c.key),
  ));
  const checked = changes.filter((c) => !c.locked && selected.has(c.key));
  const title = preview.revision ? tr("История профиля")
    : preview.pair ? tr("Сравнение наборов") : tr("Проверка изменений");
  const source = preview.pair?.[1] ?? preview.source;
  const dismiss = () => { if (!ui.busy || !importing) close(); };
  function submit() {
    savePreset(name.trim(), (e) => {
      fail(tr(e.message));
      requestAnimationFrame(() => {
        input.current?.focus();
        input.current?.select();
      });
    });
  }
  return (
    <StudioDialog
      title={title}
      className="labelEditor compareDraft"
      onClose={dismiss}
    >
      <h2>{title}</h2>
      {source && <p><strong>{source}</strong> → {tr("В черновик")}</p>}
      {importing && (
        <>
          <label>
            {tr("Название набора")}
            <input ref={input} className="glass" maxLength="24"
              value={name} disabled={ui.busy}
              aria-invalid={!!error}
              aria-describedby={error ? "import-error" : undefined}
              onChange={(e) => { rename(e.target.value); fail(""); }}
            />
          </label>
          {error && <p id="import-error" role="alert">{error}</p>}
          <p>{tr("В черновик попадут отмеченные поля. «Сохранить набор» сохранит весь набор отдельно.")}</p>
        </>
      )}
      <DiffTable
        ui={ui}
        changes={changes}
        headings={preview.pair ? [tr("Текущее"), ...preview.pair] : undefined}
        selected={merge ? selected : undefined}
        onChange={merge ? set : undefined}
      />
      {!!preview.skipped?.length && (
        <details>
          <summary>{tr("Поля вне редактора")} · {preview.skipped.length}</summary>
          <code>{preview.skipped.join(", ")}</code>
        </details>
      )}
      <div className="actions">
        <Action disabled={ui.busy && !!importing} onClick={dismiss}>
          {merge ? tr("Отменить") : tr("Готово")}
        </Action>
        {merge && (
          <Action
            primary={!importing}
            disabled={ui.busy || !checked.length}
            onClick={() => merge(Object.fromEntries(checked.map((c) => [c.key, c.after])))}
          >
            {tr("В черновик")}
          </Action>
        )}
        {importing && (
          <Action primary disabled={ui.busy || !name.trim()} onClick={submit}>
            {tr("Сохранить набор")}
          </Action>
        )}
      </div>
    </StudioDialog>
  );
}
