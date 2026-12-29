import React, { useEffect, useRef, useState } from "react";
import { Check, Plus, Trash2 } from "lucide-react";
import { Action, Select, Switch } from "./controls";
import { defaults, keys, modifiers, label, learn, problem } from "./shortcuts.mjs";
import { duration } from "./replay";

const names={record:"title",pause:"pause",snapshot:"screenshot",clip:"clip",mark:"marker"};
const gestures={press:"tap",hold:"hold",while_held:"while"};
export function Shortcuts({menu,gate,apply,release}){
  const {t,send,data,busy}=menu;
  const [bindings,set]=useState(data.bindings||[]);
  const [active,edit]=useState(-1);
  const [warning,warn]=useState(false);
  const button=useRef(null), pending=useRef(false), editor=useRef(null);
  const listening=data.learning;
  const b=bindings[active];
  const update=patch=>set(items=>items.map((item,i)=>i===active?{...item,...patch}:item));
  const errors=bindings.map(item=>problem(item,bindings,gate,data.replay?.seconds));
  const blocked=errors.some(Boolean);
  function close(){
    if(pending.current){
      pending.current=false;
      release();
    }
  }
  useEffect(()=>()=>{close();},[]);
  useEffect(()=>{
    if(active<0)return;
    editor.current?.scrollIntoView({block:"center",behavior:"instant"});
    editor.current?.querySelector("select")?.focus({preventScroll:true});
  },[active]);
  const begin=async()=>{
    if(listening){close();return;}
    pending.current=true;
    warn(false);
    const result=await send("learn",{enabled:true});
    if(!result || !pending.current)return;
    button.current?.focus({preventScroll:true});
  };
  function bind(e){
    if(!listening && !pending.current)return;
    if(e.code==="Tab"){close();return;}
    e.preventDefault();e.stopPropagation();
    if(e.code==="Escape"){close();return;}
    if(["Shift","Control","Alt","Meta"].includes(e.key))return;
    const chord=learn(e);
    if(!chord){warn(true);return;}
    warn(false);
    update(chord);
    close();
  }
  const preset=mods=>{set(mods?defaults(mods):[]);edit(-1);};
  function add(){
    const next=defaults()[1];
    const free=keys.slice(0,23).find(([key])=>!bindings.some(b=>b.modifiers===3 && b.key===key));
    set([...bindings,{...next,key:free?.[0]??116}]);
    edit(bindings.length);
  }
  const gesturesFor = b && Object.entries(gestures).filter(([g])=>g!=="while_held" || b.command==="record");
  return <section className="rec-binds">
    <div className="rec-duration">
      <button onClick={()=>preset(3)}>Ctrl + Alt · F5–F10</button>
      <button onClick={()=>preset(6)}>Ctrl + Shift · F5–F10</button>
      <button onClick={()=>preset(0)}>{t("off")}</button>
    </div>
    {data.bindingConflict && <p role="alert">{t("conflict")}</p>}
    <div className="rec-key-list">
      {bindings.map((v,i)=><button key={i} aria-expanded={active===i} onClick={()=>{edit(i===active?-1:i);warn(false);}}>
        <span>{t(names[v.command])} {v.command==="clip" && (v.seconds!=null?duration(v.seconds):"")}</span>
        <small>{errors[i]?t(errors[i]):t(gestures[v.gesture])+(v.hold_ms?" · "+v.hold_ms+" ms":"")}</small>
        <kbd>{label(v)}</kbd>
      </button>)}
    </div>
    {b && <div className="rec-bind-edit" ref={editor}>
      <div className="rec-bind-grid">
        <label>{t("action")}<Select name={t("action")} id="rec-command" value={b.command}
          options={Object.entries(names).map(([v,n])=>[v,t(n)])}
          change={command=>update({command,seconds:null,...(b.gesture==="while_held"?{gesture:"press",hold_ms:0}:{})})}/></label>
        <label>{t("gesture")}<Select name={t("gesture")} id="rec-gesture" value={b.gesture}
          options={gesturesFor.map(([v,n])=>[v,t(n)])}
          change={gesture=>update({gesture,hold_ms:gesture==="hold"?b.hold_ms||500:0})}/></label>
        <label>{t("key")}<Select name={t("key")} id="rec-key" value={b.key} options={keys} change={key=>update({key})}/></label>
        {b.gesture!=="press" && <label>{t("threshold")}<input type="number" step={1} min={b.gesture==="hold"?100:0} max={5000} required
          value={b.hold_ms} onChange={e=>update({hold_ms:e.target.value===""?"":e.target.valueAsNumber})}/></label>}
      </div>
      <div className="rec-fields">
        <div className="rec-duration">{modifiers.map(([flag,name])=>
          <button key={flag} aria-pressed={!!(b.modifiers&flag)} onClick={()=>update({modifiers:b.modifiers^flag})}>{name}</button>)}</div>
        <button ref={button} className="button rec-learn" aria-pressed={!!listening}
          onClick={begin} onKeyDown={bind} onMouseDown={e=>{if(e.button===3||e.button===4)bind(e);}}
          onBlur={close}>{listening?t("listening"):t("learn")}</button>
      </div>
      {b.command==="clip" && <div className="rec-fields">
        <span>{t("fromBuffer")}</span>
        <Switch name={t("fromBuffer")} value={b.seconds===null} onChange={yes=>update({seconds:yes?null:15})}/>
        {b.seconds!==null && <label>{t("length")}<input type="number" min={15} max={1200} required
          value={b.seconds} onChange={e=>update({seconds:e.target.value===""?"":e.target.valueAsNumber})}/></label>}
      </div>}
      <p>{t("pair")}</p>
      <p>{t("keyHint")}</p>
      {(errors[active] || warning) && <p role="alert">{t(errors[active] || "invalid")}</p>}
      <div className="rec-fields">
        <Action onClick={()=>{set(bindings.filter((_,i)=>i!==active));edit(-1);}}><Trash2 size={20}/>{t("remove")}</Action>
        <Action onClick={()=>edit(-1)} disabled={!!errors[active]} aria-label={t("apply")+" · "+t("key")}><Check size={20}/>{label(b)}</Action>
      </div>
    </div>}
    <div className="rec-fields">
      <Action onClick={add} disabled={bindings.length>=24 || busy}><Plus size={21}/>{t("addKey")}</Action>
      <Action primary onClick={()=>apply("bindings",{bindings})} disabled={busy || listening || blocked}>{t("apply")}</Action>
    </div>
  </section>;
}
