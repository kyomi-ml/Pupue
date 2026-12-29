import React, { useEffect, useRef, useState } from "react";
import { AudioLines, ChevronDown, Headphones, Mic, Plus, RefreshCw, Trash2, Volume2, VolumeX } from "lucide-react";
import { Action, Row, Select, Switch } from "./controls";
import { keys, modifiers, problem } from "./shortcuts.mjs";

const roles={Application:"app",System:"output",Other:"other",Microphone:"microphone"};
const categories={input:"microphone",output:"output",application:"app"};
const title=(t,c)=> c.label ? (c.settings.name.startsWith("Voice ")?t("voice")+" · ":"")+c.label : t(roles[c.settings.name]||categories[c.input]);
const autoRoutes=(count,index)=> count===1 ? 1 : 1 | (2<<index);

function Fader({menu,index,channel,gate}){
  const {data,busy,t,send}=menu;
  const {active,mixer}=data;
  const [values,set]=useState(channel.settings);
  const el=useRef(null);
  useEffect(()=>{el.current?.scrollIntoView({block:"nearest",behavior:"instant"});},[]);
  const edit=patch=>set(s=>({...s,...patch}));
  const {ptt,routes,delay_ms,monitor}=values;
  const change=async patch=>{const settings={...values,...patch};if(await send("channel",{index,settings}))set(settings);};
  const mask=routes??(channel.settings.routes==null?channel.assigned:null)??autoRoutes(mixer.channels.length,index);
  const chord=ptt&&{key:ptt[0],modifiers:ptt[1],gesture:"press",hold_ms:0};
  const error=ptt && (problem(chord,[],gate) || (data.bindings?.some(b=>b.key===ptt[0]&&b.modifiers===ptt[1])?"conflict":null));
  const canListen=!!mixer.headphones && !mixer.channels.some(c=>["output","other"].includes(c.input));
  const valid=!error && Number.isInteger(delay_ms) && delay_ms>=0 && delay_ms<=2000 && mask && (!monitor||canListen)
    && mixer.channels.some((c,i)=>(index===i?mask:(c.settings.routes??1))&1);
  const changed=Object.keys(values).some(k=>JSON.stringify(values[k])!==JSON.stringify(channel.settings[k]));
  return <section ref={el} className="mix-fader" aria-label={title(t,channel)}>
    <div className="mix-gain">
      <label htmlFor="rec-gain">{t("gain")} · {Math.round(values.volume*100)}%</label>
      <input id="rec-gain" type="range" min="0" max="400" value={Math.round(values.volume*100)}
        onChange={e=>edit({volume:e.target.valueAsNumber/100})}/>
      <label className="mix-delay">{t("delay")}<input type="number" min="0" max="2000"
        value={delay_ms} onChange={e=>edit({delay_ms:e.target.value===""?"":e.target.valueAsNumber})}/></label>
    </div>
    <div className="mix-checks">
      <Row title={t("mono")}><Switch name={t("mono")} value={values.mono} onChange={mono=>edit({mono})}/></Row>
      <Row title={t("mute")}><Switch name={t("mute")} value={values.mute} onChange={mute=>edit({mute})}/></Row>
    </div>
    {!active && channel.input==="input" && <>
      <div className="mix-checks">
        <Row title={t("ptt")}><Switch name={t("ptt")} value={!!ptt} onChange={yes=>edit({ptt:yes?[115,0]:null})}/></Row>
        <Row title={t("listen")}><Switch name={t("listen")} value={monitor} disabled={!canListen&&!monitor} onChange={monitor=>edit({monitor})}/></Row>
      </div>
      {!canListen && <small>{t("micTip")}</small>}
      {ptt && <div className="rec-fields">
        <Select id="rec-ptt" name={t("key")} value={ptt[0]} options={keys} change={k=>edit({ptt:[k,ptt[1]]})}/>
        <div className="rec-duration">{modifiers.map(([flag,name])=>
          <button key={flag} aria-pressed={!!(ptt[1]&flag)} onClick={()=>edit({ptt:[ptt[0],ptt[1]^flag]})}>{name}</button>)}</div>
      </div>}
      {error && <small role="alert">{t(error)}</small>}
    </>}
    {!active && <>
      <Row title={t("automatic")}><Switch name={t("automatic")} value={routes==null} onChange={yes=>edit({routes:yes?null:mask})}/></Row>
      {routes!=null && <div className="rec-duration" role="group" aria-label={t("routes")}>
        {[t("mix"),"A","B","C","D","E"].map((name,i)=><button key={name}
           aria-pressed={!!(mask&(1<<i))} onClick={()=>edit({routes:mask^(1<<i)})}>{name}</button>)}
      </div>}
    </>}
    <div className="rec-fields">
      {channel.extra && !active && <Action disabled={busy} onClick={()=>send("remove_audio",{index})}><Trash2 size={20}/>{t("remove")}</Action>}
      {!valid && !error && <small role="alert">{t("invalid")}</small>}
      <Action primary onClick={()=>change({})} disabled={!valid||busy||!changed}>{t("apply")}</Action>
    </div>
  </section>;
}
export function MixPanel({menu,gate}){
  const {data,t,busy,send}=menu;
  const {active,mixer,stats}=data;
  const [open,expand]=useState("");
  const [list,sources]=useState(null);
  const [role,choose]=useState("application");
  const [id,pick]=useState(0);
  const refresh=async()=>{const out=await send("audio_list");if(out){sources(out.items);pick(0);}};
  if(!mixer)return null;
  const labels=[["application",t("app")],["voice",t("voice")],["input",t("microphone")],["output",t("output")],["headphones",t("headphones")]];
  const kind=role==="voice"?"application":role==="headphones"?"output":role;
  const options=list?.filter(s=>s.kind===kind).map(s=>[s.token,s.label])||[];
  const output=mixer.channels.some(c=>c.input==="output"||c.input==="other");
  const conflict=kind==="application" && output || role==="output" && mixer.channels.some(c=>c.input==="application");
  const assign=async()=>{
    const selecting=role==="headphones";
    const saved=selecting?await send("headphones",{token:id}):await send("add_audio",{token:id,voice:role==="voice"});
    if(saved){pick(0);sources(null);expand("");}
  };
  return <section className="mix-panel">
    {mixer.outputs.length>0 && <div className="mix-outputs"><AudioLines size={22}/><span>{t("routes")}</span>
      {mixer.outputs.map((name,i)=><small key={i}>{i+1} · {i===0?t("mix"):roles[name]?t(roles[name]):name}</small>)}
    </div>}
    {mixer.channels.map((c,i)=>{
      const s=c.settings;
      const name=title(t,c);
      const Icon=c.input==="input"?Mic:Volume2;
      const isOpen=open===s.name;
      return <div key={s.name} className="mix-strip">
        <div className="mix-summary">
          <button className="mix-name" aria-expanded={isOpen} onClick={()=>expand(isOpen?"":s.name)} title={name}>
            <Icon size={24}/><span>{name}</span><ChevronDown size={18}/></button>
          <meter min="0" max="1" value={active?stats.levels[i]||0:0} aria-label={t("gain")+" · "+name}/>
          <span>{Math.round(s.volume*100)}%</span>
          <button className="mix-mute" aria-label={t("mute")+" · "+name} title={t("mute")} aria-pressed={s.mute} disabled={busy}
            onClick={()=>send("channel",{index:i,settings:{...s,mute:!s.mute}})}>
              {s.mute?<VolumeX/>:<Volume2/>}
          </button>
        </div>
        {isOpen && <Fader key={JSON.stringify(s)} menu={menu} index={i} channel={c} gate={gate}/>}
      </div>;
    })}
    {stats.monitor_lost && <small role="alert">{t("monitorLost")}</small>}
    {mixer.headphones && <div className="rec-fields"><Headphones size={22}/><span>{mixer.headphones}</span>
      {!active && <Action disabled={busy} onClick={()=>send("headphones",{token:null})}>{t("off")}</Action>}
    </div>}
    {!active && <>
      <div className="rec-fields">
        <Action disabled={busy} onClick={refresh}>{list?<RefreshCw size={21}/>:<Plus size={21}/>}{t(list?"refresh":"devices")}</Action>
        {!list && <small>{mixer.channels.length} / 5</small>}
      </div>
      {list && <div className="mix-source">
        <Select name={t("source")} id="rec-mix-role" options={labels} value={role} change={r=>{choose(r);pick(0);}}/>
        <Select name={t("devices")} id="rec-mix-device" options={[[0,t(options.length?"pick":"empty")],...options]} value={id} change={pick}/>
        <Action primary disabled={busy||!id||conflict||(role!=="headphones"&&mixer.channels.length>=5)} onClick={assign}>
          {t(role==="headphones"?"apply":"addSource")}
        </Action>
      </div>}
      {list && conflict && <small role="alert">{t("duplicate")}</small>}
    </>}
  </section>;
}
