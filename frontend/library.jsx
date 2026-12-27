import React, { useState } from "react";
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
import { text } from "./bridge";
import { selectedChanges } from "./draft.mjs";
import { tr } from "./locale.mjs";
import { studioText } from "./studio-i18n.mjs";
const marks = [Layers, Circle, Diamond, Square, Triangle, Hexagon];

export function Library({ ui, labels, write, presets, name, run, remove }) {
  const [query, filter] = useState(""),
    [view, change] = useState("all"),
    [item, edit] = useState(null);
  const t = (key) => studioText(ui.lang, key);
  const entries = presets.map(
    (name) => labels.find((x) => x.name === name) ?? { name },
  );
  const matches = entries
    .filter(
      (x) =>
        !!x.archived === (view === "archived") &&
        (view !== "stars" || x.starred) &&
        [x.name, x.tags, x.note]
          .join(" ")
          .toLowerCase()
          .includes(query.trim().toLowerCase()),
    )
    .sort((a, b) => Number(!!b.starred) - Number(!!a.starred));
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
            ["archived", archive],
          ]}
        />
      </Row>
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
                {n}
                <small>{x.tags || x.note}</small>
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
            <Action primary disabled={ui.busy} onClick={() => save(item)}>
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
  const selectable = !importing && !preview.compareTo;
  const changes = selectedChanges(preview.edits, preview.compareTo ?? ui.f);
  const [selected, set] = useState(() => new Set(changes.map((c) => c.key)));
  const checked = changes.filter((c) => selected.has(c.key));
  const title = preview.pair ? tr("Сравнение наборов") : tr("Проверка изменений");
  const [before, after] = preview.pair ?? [tr("Было"), tr("Станет")];
  return (
    <StudioDialog
      title={title}
      className="labelEditor compareDraft"
      onClose={close}
    >
      <h2>{title}</h2>
      {importing && (
        <p>
          <strong>{importing.name}</strong>
          {" · "}
          {tr("Будет сохранён весь набор. Активный профиль останется прежним.")}
        </p>
      )}
      {changes.length > 0 && (
        <div className="diffHead">
          <span>{tr("Параметры")}</span>
          <span>{before}</span>
          <span>{after}</span>
        </div>
      )}
      <div className="diffList" tabIndex={0} role="group" aria-label={title}>
        {changes.map((c) => (
          <label key={c.key}>
            <span>
              {selectable && (
                <input
                  type="checkbox"
                  checked={selected.has(c.key)}
                  onChange={(e) => {
                    const next = new Set(selected);
                    if (e.target.checked) next.add(c.key);
                    else next.delete(c.key);
                    set(next);
                  }}
                />
              )}
              {ui.fields[c.key]?.label ?? c.key}
            </span>
            <code aria-label={before + " " + text(c.before)}>{text(c.before)}</code>
            <code aria-label={after + " " + text(c.after)}>{text(c.after)}</code>
          </label>
        ))}
        {!changes.length && <p>{tr("Значения полей редактора совпадают.")}</p>}
      </div>
      {selectable && changes.length > 0 && (
        <div className="diffSelection">
          <button onClick={() => set(new Set(
            checked.length === changes.length ? [] : changes.map((item) => item.key),
          ))}>
            {checked.length === changes.length ? tr("Снять выбор") : tr("Выбрать всё")}
          </button>
          <span role="status">{tr("Выбрано")} · {checked.length} / {changes.length}</span>
        </div>
      )}
      {!!preview.skipped.length && (
        <details>
          <summary>{tr("Поля вне редактора")} · {preview.skipped.length}</summary>
          <code>{preview.skipped.join(", ")}</code>
        </details>
      )}
      <div className="actions">
        <Action onClick={close}>{selectable || importing ? tr("Отменить") : tr("Готово")}</Action>
        {importing ? (
          <Action primary disabled={ui.busy} onClick={savePreset}>
            {tr("Сохранить набор")}
          </Action>
        ) : selectable && (
          <Action
            primary
            disabled={!checked.length}
            onClick={() =>
              merge(Object.fromEntries(checked.map((c) => [c.key, c.after])))
            }
          >
            {tr("В черновик")}
          </Action>
        )}
      </div>
    </StudioDialog>
  );
}
