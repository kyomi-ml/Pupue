import React, { useEffect, useRef, useState } from "react";
import { Archive, FileDown, FileUp, History } from "lucide-react";
import { Card, Action } from "./controls";
import { StudioDialog } from "./studio";
import { selectedChanges } from "./draft.mjs";
import { DiffTable } from "./diff";
import { call } from "./bridge";
import { tr } from "./locale.mjs";
import { vaultText } from "./vault-copy.mjs";

const request = (operation, args = {}) => call("vault", { operation, ...args });
const stamp = (item) => new Date(item.time).toLocaleString(document.documentElement.lang);
const select = (set, key) => {
  const next = new Set(set);
  if (!next.delete(key)) next.add(key);
  return next;
};
function download(content) {
  const link = document.createElement("a");
  link.download = "Silune.presets.json";
  link.href = URL.createObjectURL(new Blob([content], { type: "application/json" }));
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 5000);
}

export function Vault({ ui, onRestored }) {
  const [copies, update] = useState([]);
  const [dialog, open] = useState(null);
  const [error, showError] = useState("");
  const [selected, choose] = useState(new Set());
  const [focus, inspect] = useState("");
  const [ready, loaded] = useState(false);
  const file = useRef(null);
  const generation = useRef(0);
  const t = vaultText(ui.lang);
  const failed = (err) => showError(t[["empty", "changed"].includes(err?.message) ? err.message : "invalid"]);
  const run = (task) => ui.perform(async () => { showError(""); await task(); }, failed);
  function close() { open(null); showError(""); }
  useEffect(() => {
    const n = ++generation.current;
    request("list").then((r) => {
      if (n === generation.current) update(r.copies ?? []);
    }, (e) => { if (n === generation.current) failed(e); })
      .finally(() => { if (n === generation.current) loaded(true); });
    return () => { generation.current++; };
  }, []);
  const create = () => run(async () => {
    const r = await request("create", { confirmed: true });
    generation.current++;
    update(r.copies);
    loaded(true);
    ui.notify(t.created);
  });
  useEffect(() => {
    if (ui.createBackup && ready && !ui.busy) {
      ui.consumeBackup();
      create();
    }
  }, [ui.createBackup, ready, ui.busy]);
  const restore = (id) => run(async () => {
    const r = await request("restore", { id, confirmed: true });
    const changes = differences(r.edits);
    choose(new Set(changes.map((c) => c.key)));
    open({ type: "restore", changes, folder: r.folder });
  });
  function differences(values) {
    return selectedChanges(values ?? {}, ui.f);
  }
  function load(event) {
    const input = event.target.files[0];
    event.target.value = "";
    if (!input) return;
    run(async () => {
      if (input.size > 65536) throw Error("invalid");
      const content = await input.text();
      const r = await request("preview", { content });
      choose(new Set(r.names.slice(0, r.room)));
      inspect(r.names[0] ?? r.conflicts[0]);
      open({ type: "import", content, ...r });
    });
  }
  const exportAll = () => run(async () => {
    const r = await request("export");
    open({ type: "export", ...r });
  });
  const importChosen = () => run(async () => {
    await request("import", { content: dialog.content, names: [...selected], confirmed: true });
    close();
    onRestored();
    ui.notify(tr("Наборы обновлены"));
  });
  const title = dialog?.type === "restore" ? t.restored : dialog?.type === "export" ? t.export : t.import;
  return (
    <Card title={t.title} className="vault">
      <p>{t.hint}</p>
      <div className="actions">
        <Action id="vault-new-backup" disabled={ui.busy || !ready} onClick={create}><Archive size={16} />{t.create}</Action>
        <Action id="vault-export" disabled={ui.busy} onClick={exportAll}><FileDown size={16} />{t.export}</Action>
        <Action id="vault-import" disabled={ui.busy} onClick={() => file.current.click()}><FileUp size={16} />{t.import}</Action>
        <input ref={file} type="file" aria-label={t.import} hidden accept=".json,application/json" onChange={load} />
      </div>
      {error && !dialog && <p role="alert">{error}</p>}
      <div className="vaultList">
        {ready && !copies.length && <p>{t.noCopies}</p>}
        {copies.map((item) => (
          <details key={item.id}>
            <summary>
              <span>{item.id.startsWith("manual-") ? t.manual : item.id} · {stamp(item)}</span>
              <small>{t[item.status]} · {Math.ceil(item.bytes / 1024)} KiB</small>
            </summary>
            <p>{tr("Наборы настроек")} · {item.presets ?? "—"}</p>
            <code>{item.files.join(" · ")}</code>
            {item.status === "verified" &&
              <div className="actions">
                <Action disabled={ui.busy} onClick={() => restore(item.id)}><History size={16} />{t.restore}</Action>
              </div>}
          </details>
        ))}
      </div>
      {dialog && (
        <StudioDialog title={title} className="labelEditor compareDraft vaultDialog" onClose={() => !ui.busy && close()}>
          <h2>{title}</h2>
          {dialog.type === "restore" ? (
            <>
              <p>{t.hint}</p>
              <code dir="ltr">upgrade-backups/{dialog.folder}</code>
              <DiffTable ui={ui} changes={dialog.changes} selected={selected} onChange={choose} />
            </>
          ) : dialog.type === "export" ? (
            <>
              <p>{t.share}</p>
              <p>{dialog.names.join(" · ")}</p>
            </>
          ) : (
            <>
              <p>{t.share}</p>
              <div className="vaultChoices">
                {[...dialog.names, ...dialog.conflicts].map((name) => {
                  const exists = dialog.conflicts.includes(name);
                  return <div key={name}>
                    <input type="checkbox" aria-label={name} checked={selected.has(name)}
                      disabled={exists || (!selected.has(name) && selected.size >= dialog.room)}
                      onChange={() => { choose(select(selected, name)); inspect(name); }} />
                    <button aria-pressed={name === focus} onClick={() => inspect(name)}>{name}{exists ? " · " + t.exists : ""}</button>
                  </div>;
                })}
              </div>
              <p>{tr("Наборы настроек")} · {selected.size} / {dialog.room}</p>
              <DiffTable ui={ui} changes={differences(dialog.fields[focus])} headings={[tr("Текущее"),focus]} />
            </>
          )}
          {error && <p role="alert">{error}</p>}
          <div className="actions">
            <Action disabled={ui.busy} onClick={close}>{tr("Готово")}</Action>
            {dialog.type === "restore" && <Action primary disabled={!selected.size} onClick={() => {
              const edits = dialog.changes.filter((c) => selected.has(c.key)).map((c) => [c.key, c.after]);
              close(); ui.applyDraft(Object.fromEntries(edits));
            }}>{tr("В черновик")}</Action>}
            {dialog.type === "export" && <Action primary onClick={() => { download(dialog.content); close(); }}>{tr("Экспортировать")}</Action>}
            {dialog.type === "import" && <Action primary disabled={ui.busy || !selected.size} onClick={importChosen}>{tr("Импортировать")}</Action>}
          </div>
        </StudioDialog>
      )}
    </Card>
  );
}
