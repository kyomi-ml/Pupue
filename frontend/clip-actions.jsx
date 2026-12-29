import React, { useState } from "react";
import { ChevronRight, Folder, FolderInput, HardDrive, Heart, LockKeyhole, RefreshCw, ShieldCheck, Trash2 } from "lucide-react";
import { size } from "./clip-preview";

export function Filters({list,q,change,t}){
  return <div className="clip-pane clip-fields">
    {["game","tag","album"].map(k=><label key={k}>{t(k)}
      <select value={q[k]||""} onChange={e=>change({[k]:e.target.value})}><option value="">{t("all")}</option>
        {(list?.[k+"s"]||[]).map(name=><option key={name}>{name}</option>)}
      </select>
    </label>)}
    <label>{t("date")}<input type="date" value={q.day||""} onChange={e=>change({day:e.target.value})}/></label>
    <label>{t("folderName")}<select value={q.folder||""} onChange={e=>change({folder:Number(e.target.value)||null})}>
      <option value="">{t("all")}</option>
      {list?.folders.map(f=><option key={f.id} value={f.id}>{f.root}</option>)}
    </select></label>
    <button className="clip-chip" onClick={()=>change({text:"",game:"",tag:"",day:"",album:"",folder:null})}>{t("reset")}</button>
  </div>;
}

const pathValue=text=>text.trim().replace(/^"(.*)"$/,"$1");
export function Sources({ui,list,busy,run,t}){
  const session=ui.clips.current;
  const [path,input]=useState(session.path||"");
  const [selected,select]=useState(session.folder||0);
  const [moving,move]=useState(false);
  const [newPath,setPath]=useState("");
  const [edited,edit]=useState(null);
  const [count,moved]=useState(null);
  const current=list?.folders.find(f=>f.id===selected)||list?.folders[0];
  const quota=edited??current?.quota??0;
  const choose=id=>{
    select(id);session.folder=id;move(false);setPath("");edit(null);moved(null);
  };
  const submit=async e=>{
    e.preventDefault();
    const result=await run("import",{path:pathValue(path)});
    if(result){
      input("");session.path="";
      if(result.folder)choose(result.folder);
    }
  };
  return <div className="clip-pane clip-sources">
    <form onSubmit={submit}>
      <div className="clip-row">
        <label>{t("folderOrFile")}<input type="text" spellCheck="false" maxLength="2048" placeholder="D:\Videos" disabled={busy}
          value={path} onChange={e=>{input(e.target.value);session.path=e.target.value;}}/></label>
        <button className="clip-chip light" type="submit" disabled={busy||!path.trim()}><FolderInput/>{t("import")}</button>
        <button type="button" className="clip-chip" disabled={busy} onClick={async()=>{const result=await run("recordings");if(result?.folder)choose(result.folder);}}><RefreshCw/>{t("scan")}</button>
      </div>
      <p>{t("importTip")}</p>
    </form>
    {current&&<section aria-label={t("folders")}>
      <div className="clip-row">
        <label>{t("folders")}<select value={current.id} disabled={busy} onChange={e=>{
          choose(Number(e.target.value));
        }}>{list.folders.map(f=><option key={f.id} value={f.id}>{f.root}</option>)}</select></label>
        <button className="clip-chip" disabled={busy} onClick={()=>run("rescan",{folder:current.id})}><RefreshCw/>{t("rescan")}</button>
        <button className="clip-chip" disabled={busy} aria-expanded={moving} onClick={()=>move(!moving)}><Folder/>{t("relocate")}</button>
      </div>
      {moving&&<form className="clip-row" onSubmit={async e=>{
        e.preventDefault();
        if(await run("relocate",{folder:current.id,path:pathValue(newPath)})){move(false);setPath("");}
      }}>
        <label>{t("folderName")}<input type="text" maxLength="2048" value={newPath} onChange={e=>setPath(e.target.value)}/></label>
        <button className="clip-chip" disabled={busy||!newPath.trim()}>{t("apply")}<ChevronRight/></button>
      </form>}
      <form className="clip-row" onSubmit={async e=>{
        e.preventDefault();
        const data=await run("budget",{folder:current.id,mib:Number(quota)});
        if(data){moved(data.moved);edit(null);}
      }}>
        <div className="clip-usage"><strong><HardDrive/>{size(current.bytes)}</strong>
          <span>{t("trash")} · {size(current.trash)}</span></div>
        <label>{t("budget")}<input type="number" step="1" min="0" max="16777216" required value={quota}
          onChange={e=>{edit(e.target.value);moved(null);}}/></label>
        <button className="clip-chip" type="submit" disabled={busy||quota===""||Number(quota)===0&&current.quota===0}>{t("apply")}</button>
        {count!==null&&<span role="status">{t("hide")} · {count}</span>}
      </form>
      <p>{t("policy")}</p>
    </section>}
  </div>;
}

export function fields(item){
  const {title,game,tags,albums,favorite,protected:locked}=item;
  return {title,game,tags,albums,favorite,protected:locked};
}
const split=names=>names.split(",").map(x=>x.trim()).filter(Boolean);
export function EditClip({session,item,t,busy,run,close}){
  const [draft,setDraft]=useState(()=>session.edit?.id===item.id?session.edit.fields:{
    ...fields(item),tags:item.tags.join(", "),albums:item.albums.join(", "),
  });
  const update=patch=>{
    const f={...draft,...patch};
    setDraft(f);session.edit={id:item.id,fields:f};
  };
  const id={id:item.id,revision:item.revision};
  const save=async e=>{
    e.preventDefault();
    const changes={...draft,tags:split(draft.tags),albums:split(draft.albums)};
    if(await run("edit",{...id,changes}))close();
  };
  return <form className="clip-pane clip-edit" onSubmit={save}>
    <h2>{t("change")}</h2>
    <p>{item.file} · {size(item.bytes)} · {new Date(item.changed).toLocaleString(session.lang)}</p>
    <div className="clip-fields">
      {["name","game","tags","albums"].map((k,i)=>{
        const field=i?k:"title";
        return <label key={field}>{t(k)}<input type="text" maxLength={[160,80,800,800][i]} required={!i} disabled={busy}
          value={draft[field]} onChange={e=>update({[field]:e.target.value})} placeholder={i>=2?t("commas"):""}/></label>;
      })}
    </div>
    <div className="clip-row">
      <button type="button" className="clip-chip" aria-pressed={draft.favorite} disabled={busy} onClick={()=>update({favorite:!draft.favorite})}><Heart fill={draft.favorite?"currentColor":"none"}/>{t("favorites")}</button>
      <button type="button" className="clip-chip" aria-pressed={draft.protected} disabled={busy||item.origin==="import"}
        onClick={()=>update({protected:!draft.protected})}>{draft.protected?<ShieldCheck/>:<LockKeyhole/>}{t("protected")}</button>
      <button type="button" className="clip-chip" disabled={busy} onClick={async()=>{if(await run("trash",{...id,removed:true}))close();}}><Trash2/>{t("hide")}</button>
      <span className="clip-spacer"/>
      <button type="button" className="clip-chip" disabled={busy} onClick={close}>{t("cancel")}</button>
      <button className="clip-chip light" type="submit" disabled={busy||!draft.title.trim()}>{t("apply")}</button>
    </div>
  </form>;
}
