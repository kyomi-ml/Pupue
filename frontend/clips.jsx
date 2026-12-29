import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Check, ChevronLeft, ChevronRight, Film, Heart, ListFilter, Pencil, Plus, Search, Trash2, Undo2 } from "lucide-react";
import { clipText } from "./clip-strings.mjs";
import { ClipPlayer, Cover, requestClip, size } from "./clip-preview";
import { EditClip, Filters, Sources, fields } from "./clip-actions";

function ClipTile({item,open,run,busy,t,lang}){
  const pair={id:item.id,revision:item.revision};
  const go=(event,mode)=>open({mode,item},event.currentTarget);
  return <section className="clip-tile" aria-label={item.title}>
    <button className="clip-entry" aria-label={t("play")+" · "+item.title} disabled={item.trash||!item.available} onClick={e=>go(e,"play")}>
      <Cover item={item} t={t}/>
      <strong title={item.title}>{item.title}</strong>
    </button>
    <div className="clip-caption">
      <small title={item.game||item.file}>{item.available?item.game||new Date(item.changed).toLocaleDateString(lang):t("missing")}</small>
      {item.trash?<><button aria-label={t("restore")} title={t("restore")} disabled={busy} onClick={()=>run("trash",{...pair,removed:false})}><Undo2/></button>
      {item.origin==="replay"&&item.available&&!item.favorite&&!item.protected&&
        <button aria-label={t("deleteFile")} title={t("deleteFile")} disabled={busy} onClick={async e=>{
          const button=e.currentTarget;
          const proof=await run("prepare_erase",pair);
          if(proof)open({mode:"erase",proof,item},button);
        }}><Trash2/></button>}</>:<>
        <button aria-label={t("favorites")} title={t("favorites")} aria-pressed={item.favorite} disabled={busy}
          onClick={()=>run("edit",{...pair,changes:{...fields(item),favorite:!item.favorite}})}>
          <Heart fill={item.favorite?"currentColor":"none"}/></button>
        <button aria-label={t("change")} title={t("change")} disabled={busy} onClick={e=>go(e,"edit")}><Pencil/></button>
      </>}
    </div>
  </section>;
}
export function Clips({ui}){
  const t=k=>clipText(ui.lang,k);
  const session=ui.clips.current;
  session.lang=ui.lang;
  const [q,set]=useState(session.query||{}),[list,show]=useState(session.list);
  const [tools,display]=useState(session.tools||"");
  const [view,viewAs]=useState(session.preview||session.view||null);
  const [problem,fail]=useState(""),[busy,wait]=useState(false),[loading,load]=useState(false);
  const [update,refresh]=useState(0),[progress,tell]=useState(session.list?.progress||{});
  const lock=useRef(false),top=useRef(null),last=useRef(null),status=useRef(null);
  const reload=()=>refresh(n=>n+1);
  const page=offset=>{set(q=>({...q,offset}));top.current?.closest("article")?.scrollTo(0,0);};
  const change=opts=>set(q=>({...q,offset:0,...opts}));
  const open=(next,source)=>{
    last.current=source;viewAs(next);fail("");
  };
  const close=()=>{
    if(view?.mode==="edit")session.edit=null;
    const previous=view?.mode==="play"?session.view:null;
    viewAs(previous);fail("");
    if(previous)return;
    const button=last.current;
    requestAnimationFrame(()=>{
      if(button?.isConnected&&!button.disabled)button.focus();
      else top.current?.querySelector("input")?.focus({preventScroll:true});
    });
  };
  useLayoutEffect(()=>{
    session.query=q;session.tools=tools;session.list=list;
    // Never persist playback grants or delete confirmations between screens.
    session.preview=null;
    if(view?.mode!=="play")session.view=view?.mode==="edit"?view:null;
  },[q,view,list,tools,session]);
  useLayoutEffect(()=>{
    if(!view)return;
    const article=top.current?.closest("article");
    if(article)article.scrollTop=0;
    top.current?.querySelector(".clip-player button,.clip-edit input,.clip-confirm button")?.focus({preventScroll:true});
  },[view]);
  useEffect(()=>{
    if(!view||busy)return;
    const escape=e=>{
      if(e.key==="Escape"&&!e.defaultPrevented&&!document.getElementById("search-hits")){
        e.preventDefault();
        close();
      }
    };
    document.addEventListener("keydown",escape);
    return ()=>document.removeEventListener("keydown",escape);
  },[view,busy]);
  useEffect(()=>{
    const saved=e=>{if(e.detail.saved)reload();else fail(t("error"));};
    window.addEventListener("silune-library",saved);
    return ()=>window.removeEventListener("silune-library",saved);
  },[ui.lang]);
  useEffect(()=>{
    let valid=true;
    const debounced=(status.current?.text||"")!==(q.text||"");
    status.current=q;
    load(true);
    const timer=setTimeout(async()=>{
      try{
        const result=await requestClip("list",{query:q});
        if(!Array.isArray(result?.items))throw Error(t("error"));
        if(valid){show(result);tell(result.progress||{});}
      }catch(e){if(valid)fail(e.message||t("error"));}
      finally{if(valid)load(false);}
    },debounced?160:0);
    return ()=>{valid=false;clearTimeout(timer);};
  },[q,update]);
  useEffect(()=>{
    if(!progress.running)return;
    let valid=true;
    const timer=setTimeout(async()=>{
      try{
        const next=await requestClip("progress");
        if(valid){tell(next);if(!next.running)reload();}
      }catch(e){if(valid){fail(e.message||t("error"));tell({failed:true});}}
    },300);
    return ()=>{valid=false;clearTimeout(timer);};
  },[progress]);
  const run=async(op,options={})=>{
    if(lock.current)return;
    lock.current=true;wait(true);fail("");
    try{
      const data=await requestClip(op,options);
      if(!data)throw Error(t("error"));
      if(data.progress)tell(data.progress);
      if(op==="cancel")tell(data);
      if(op!=="prepare_erase")reload();
      if(["import","recordings"].includes(op))set({});
      return data;
    }catch(e){fail(e.message||t("error"));}
    finally{lock.current=false;wait(false);}
  };
  const sourceBusy=busy||progress.running;
  const filtered=q.day||q.game||q.album||q.folder||q.tag;
  const fresh=!filtered&&!q.favorites&&!q.trash&&!q.text;
  const tabs=[["all",Film],["favorites",Heart],["trash",Trash2]];
  const panel=name=>display(prev=>prev===name?"":name);
  return <div className="clips" ref={top}>
    {problem&&<div role="alert" className="clip-pane clip-row"><strong>{t("error")}</strong>{problem!==t("error")&&<span>{problem}</span>}
      <button className="clip-chip" onClick={()=>{fail("");reload();}}>{t("refresh")}</button></div>}
    {view?.mode==="play"&&<ClipPlayer item={view.item} t={t} close={close}/>}
    {view?.mode==="edit"&&<EditClip session={session} item={view.item} t={t} busy={busy} run={run} close={close}/>}
    {view?.mode==="erase"&&<div className="clip-pane clip-confirm" role="group" aria-label={t("deleteFile")}>
      <h2>{t("deleteFile")}?</h2>
      <p>{view.proof.file} · {size(view.proof.bytes)}</p>
      <div className="clip-row">
        <button className="clip-chip light" disabled={busy} onClick={close}>{t("cancel")}</button>
        <button className="clip-chip destructive" disabled={sourceBusy} onClick={async()=>{
          if(await run("confirm_erase",{ticket:view.proof.ticket}))close();
        }}><Trash2/>{t("deleteFile")}</button>
      </div>
    </div>}
    {!view&&<><div className="clip-row clip-bar">
      <div className="clip-tabs">
        {tabs.map(([key,Icon])=><button key={key} aria-pressed={(q.trash?"trash":q.favorites?"favorites":"all")===key}
          onClick={()=>change({trash:key==="trash",favorites:key==="favorites"})}><Icon/>{t(key)}</button>)}
      </div>
      <label className="clip-search"><Search/><input type="search" maxLength="160" placeholder={t("search")} aria-label={t("search")}
        value={q.text||""} onChange={e=>change({text:e.target.value})}/></label>
      <button className="clip-chip" title={t("filters")} aria-label={t("filters")} aria-expanded={tools==="filters"} onClick={()=>panel("filters")}>
        <ListFilter/>{filtered&&<Check/>}
      </button>
      <button className="clip-chip light" title={t("folders")} aria-expanded={tools==="import"} onClick={()=>panel("import")}><Plus/>{t("new")}</button>
    </div>
    {tools==="filters"&&<Filters list={list} q={q} t={t} change={change}/>}
    {tools==="import"&&<Sources ui={ui} list={list} busy={sourceBusy} run={run} t={t}/>}
    {q.trash&&<p>{t("filesStay")}</p>}
    {(progress.running||progress.failed||progress.stopped||tools==="import"&&progress.scanned>0)&&<div className="clip-row" role="status">
      <span>{progress.failed?t("error"):progress.stopped?t("stopped"):t("indexed")} · {progress.indexed||0} / {progress.scanned||0}</span>
      {!!progress.skipped&&<span>{t("skipped")} · {progress.skipped}</span>}
      {progress.running&&<button className="clip-chip" disabled={busy} onClick={()=>run("cancel")}>{t("stop")}</button>}
    </div>}</>}
    <div hidden={!!view} aria-busy={loading}>
      {list?.total>0?<><div className="clip-grid">{list.items.map(item=><ClipTile key={item.id} item={item} open={open} t={t} run={run} lang={ui.lang} busy={busy||loading}/>)}</div>
        <div className="clip-row pagination">
          {list.total>list.limit&&<button className="clip-chip" aria-label={t("back")} onClick={()=>page(list.offset-list.limit)} disabled={list.offset<=0||loading}><ChevronLeft/></button>}
          <span>{list.offset+1}–{list.offset+list.items.length} / {list.total}</span>
          {list.total>list.limit&&<button className="clip-chip" aria-label={t("next")} onClick={()=>page(list.offset+list.limit)} disabled={list.offset+list.limit>=list.total||loading}><ChevronRight/></button>}
        </div></>:!problem&&<div className="clip-empty">
          <Film size={64}/><h2>{t(!list?"working":fresh?"none":"noResults")}</h2>
          {list&&(fresh?<div className="clip-row">
            <button className="clip-chip light" onClick={()=>ui.openRecording("source")}>{t("pick")}</button>
            {tools!=="import"&&<button className="clip-chip" disabled={sourceBusy} onClick={()=>run("recordings")}>{t("scan")}</button>}
          </div>:<button className="clip-chip" onClick={()=>set({})}>{t("reset")}</button>)}
        </div>}
    </div>
  </div>;
}
