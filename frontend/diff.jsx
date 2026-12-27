import React, { useState } from "react";
import { Action } from "./controls";
import { StudioDialog } from "./studio";
import { text } from "./bridge";
import { tr } from "./locale.mjs";

// Keep parameters and formatted values in the same order in every preview.
// Callers retain the original typed values for saving and conflict checks.
export function DiffTable({ ui, changes, headings, selected, onChange }) {
  const disk = changes.some((row) => Object.hasOwn(row, "disk"));
  const columns = headings ?? [
    tr("Текущее"),
    ...(disk ? [tr("На диске")] : []),
    tr("Предлагается"),
  ];
  const eligible = changes.filter((row) => !row.locked);
  const selectable = !!selected && !!onChange && !!eligible.length;
  const count = eligible.filter((row) => selected?.has(row.key)).length;
  const all = count === eligible.length;
  const mode = disk ? " threeValues" : "";
  if (!changes.length) return <p>{tr("Значения полей редактора совпадают.")}</p>;
  return (
    <>
      <div className={"diffHead" + mode}>
        <span>{tr("Параметры")}</span>
        {columns.map((label, i) => <span key={i}>{label}</span>)}
      </div>
      <div className={"diffList" + mode} tabIndex={0} role="group" aria-label={tr("Проверка изменений")}>
        {changes.map((row) => {
          const label = ui.fields[row.key]?.label ?? row.key;
          return (
            <label key={row.key}>
              <span>
                {selectable && !row.locked && (
                  <input
                    type="checkbox"
                    aria-label={label}
                    checked={selected.has(row.key)}
                    onChange={(e) => {
                      const next = new Set(selected);
                      if (e.target.checked) next.add(row.key);
                      else next.delete(row.key);
                      onChange(next);
                    }}
                  />
                )}
                {label}
              </span>
              {[row.before, ...(disk ? [row.disk] : []), row.after].map((value, i) => (
                <code key={i} aria-label={columns[i] + " " + text(value)}>{text(value)}</code>
              ))}
            </label>
          );
        })}
      </div>
      <div className="diffSelection">
        {selectable && (
          <button onClick={() => onChange(new Set(all ? [] : eligible.map((row) => row.key)))}>
            {all ? tr("Снять выбор") : tr("Выбрать всё")}
          </button>
        )}
        <span role="status">
          {selectable
            ? tr("Выбрано") + " · " + count + " / " + eligible.length
            : tr("Изменения") + " · " + changes.length}
        </span>
      </div>
    </>
  );
}

export function ConflictDialog({ ui, conflicts, choose }) {
  const [selected, set] = useState(new Set());
  const cancel = () => choose(null);
  const title = tr("Профиль изменён на диске");
  return (
    <StudioDialog title={title} className="labelEditor compareDraft" onClose={cancel}>
      <h2>{title}</h2>
      <p>{tr("Отметьте правки из окна. Для остальных полей сохранятся значения с диска.")}</p>
      <DiffTable
        ui={ui}
        changes={conflicts.map(({ key, base, disk, draft }) => ({ key, before: base, disk, after: draft }))}
        headings={[tr("Было"), tr("На диске"), tr("Из окна")]}
        selected={selected}
        onChange={set}
      />
      <div className="actions">
        <Action onClick={cancel}>{tr("Отменить")}</Action>
        <Action primary onClick={() => choose(conflicts.map(({ key, disk }) => ({
          key, disk, use_draft: selected.has(key),
        })))}>
          {tr("Применить")}
        </Action>
      </div>
    </StudioDialog>
  );
}
