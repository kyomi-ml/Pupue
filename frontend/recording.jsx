import React, { useLayoutEffect, useEffect, useRef, useState } from "react";
import { AudioLines, Bookmark, Film, Scan, Plus, Camera, Check, ChevronDown, ChevronRight, Circle, Crop, Folder, Keyboard, Mic, Monitor, MousePointer2, Pause, Play, RefreshCw, History, SlidersHorizontal, Square, Volume2 } from "lucide-react";
import { Action, Card, Row, Select, Switch } from "./controls";
import { clipText } from "./clip-strings.mjs";
import { MixPanel } from "./mixer";
import { Shortcuts } from "./shortcuts";
import { duration, Moment, ReplaySettings, tooLarge } from "./replay";
import { recordText } from "./recording-strings.mjs";
import { action, inspect, useRecording } from "./recording-state";
export { recordText };
export { recordingBusy } from "./recording-state";
function useMenu(lang) {
  const data = useRecording();
  const [problem, error] = useState(""), [running, setRunning] = useState(false);
  const lock = useRef(false);
  const t = key => recordText(lang,key);
  const send = async (op, args) => {
    if (lock.current) return;
    lock.current = true;
    setRunning(true); error("");
    try { return await (op==="inspect" ? inspect(lang) : action(op, args)); }
    catch (e) { error(e.message || t("unavailable")); }
    finally { lock.current = false; setRunning(false); }
  };
  // A shortcut can open the source list on the same render. A read-only
  // refresh must never swallow the picker request under the command lock.
  useEffect(() => {
    let alive = true;
    inspect(lang).catch(e=>{if(alive&&!lock.current)error(e.message || t("unavailable"));});
    return ()=>{alive=false;};
  }, [lang]);
  return { data, send, problem, t, running, busy: running || data?.pending };
}
export function RecordingIcon({ lang }) {
  const data = useRecording();
  if (!data?.active) return null;
  const paused = data.stats.paused;
  return <i className={"record-signal" + (paused ? " paused" : "")} role="status" aria-label={recordText(lang,paused ? "pause" : "recording")} />;
}
export function RecordingLab({ ui }) {
  const {data, problem, send, t, busy} = useMenu(ui.lang);
  return <section className="lab-panel rec-lab" data-recording-lab="">
    <div><h2>{t("lab")}</h2>
      <p>{t("labHint")}</p>
      <p>{t("gpuHint")}</p>
      {problem ? <p role="alert">{problem}</p> : (data?.lab || data?.detail?.startsWith("Lab ") || data?.error) &&
        <p role="status">{[data.status, data.detail, data.note].filter(Boolean).join(" · ")}</p>}
    </div>
    <div className="gpu-tests">
    <Action disabled={!data || busy || data.active || data.photo} onClick={() => send("lab")}>
      <Play size={22} />{data?.lab ? t("working") : t("test")}
    </Action>
    <Action disabled={!data || busy || data.active || data.photo} onClick={()=>send("gpu_test")}>{t("testGpu")}</Action>
    </div>
  </section>;
}
const presets = [[1280,720,30,5000,"hardware"],[1920,1080,30,10000,"hardware"],[1920,1080,60,20000,"hardware"],[2560,1440,60,32000,"hardware"],[1280,720,30,5000,"software"]]
  .map(([width,height,fps,kbps,encoder])=>({width,height,fps,kbps,encoder}));
const codec = v => v.encoder === "hardware" ? "GPU" : "CPU";
const quality = v => v.width+" × "+v.height+" · "+v.fps+" FPS · "+(v.kbps/1000)+" Mbps · "+codec(v);
const time = ms => [Math.floor(ms/3600000), Math.floor(ms/60000)%60, Math.floor(ms/1000)%60].map(x=>String(x).padStart(2,"0")).join(":");
const sourceName = (s,t) => s.kind === "window" ? s.label : s.kind === "displays" ? t("displays")+" · "+s.label : t("monitor")+" "+s.label+(s.kind==="duplicate" ? " · DXGI" : "");
function Picker({name,icon:Icon,label,disabled,open,pick,children}) {
  return <div className="rec-picker">
    <button className="rec-expand" disabled={disabled} aria-expanded={open} aria-label={name} aria-description={label} onClick={pick}>
      <Icon aria-hidden="true"/><strong>{name}</strong><span title={label}>{label}</span>
      {open ? <ChevronDown/> : <ChevronRight/>}
    </button>
    {open && <div className="rec-inset">{children}</div>}
  </div>;
}
function Sources({menu,apply}){
  const [items,set] = useState(null), [find,search] = useState("");
  const {send,t,running} = menu;
  async function load(){
    const result = await send("sources");
    if (result) set(result.items);
  }
  useEffect(()=>{load();},[]);
  const selected = items?.filter(i=>sourceName(i,t).toLowerCase().includes(find.trim().toLowerCase()));
  return <>
    <div className="rec-fields">
      <input type="search" aria-label={t("filter")} placeholder={t("filter")} value={find} onChange={e=>search(e.target.value)} />
      <Action onClick={load} disabled={running} aria-label={t("refresh")}><RefreshCw size={22}/></Action>
    </div>
    {items && !selected.length && <p>{t("empty")}</p>}
    <div className="rec-list">
      {[false,true].map(windows=>{
        const list=selected?.filter(i=>(i.kind==="window")===windows);
        if (!list?.length) return null;
        return <React.Fragment key={String(windows)}>
          {windows && <h3>{t("windows")}</h3>}
          {list.map(i=><button key={i.token} disabled={running} aria-pressed={i.current} onClick={()=>apply("select",{token:i.token})}>
            <span>{sourceName(i,t)}</span>{i.current && <Check size={21}/>}
          </button>)}
        </React.Fragment>;
      })}
    </div>
  </>;
}
const cardId=card=>card?[card.vendor,card.device,card.subsystem,card.revision,card.instance].join("-"):"";
function Numbers({menu,apply,crop=false}){
  const {data,t,busy} = menu;
  const [gpu,choose]=useState(data.gpu??null);
  const [cards,devices]=useState(null);
  useEffect(()=>{
    if(crop)return;
    let live=true;
    menu.send("gpus").then(result=>{if(live)devices(result?.items||[]);});
    return ()=>{live=false};
  },[crop]);
  const options=[[0,t("autoCard")],...(cards||[]).map((a,i)=>[i+1,a.name+(a.key.instance?" · "+(a.key.instance+1):"")])];
  const selected=gpu?(cards||[]).findIndex(a=>cardId(a.key)===cardId(gpu))+1:0;
  if(gpu&&!selected)options.push([-1,cards?t("unavailable"):t("working")]);
  const [w,h] = data.source?.size ?? [0,0];
  const [form,set] = useState(crop ? data.source.crop ?? {x:0,y:0,width:w,height:h} : data.video);
  const fields = crop ? ["x","y","width","height"] : ["width","height","fps","kbps"];
  const names = {x:"X",y:"Y",width:t("width"),height:t("height"),fps:"FPS",kbps:t("rate")};
  const valid = (crop||form.encoder==="software"||!gpu||selected>0) && fields.every(k=>Number.isSafeInteger(form[k])) && form.width>0 && form.height>0 &&
    (crop ? form.x>=0 && form.y>=0 && form.x + form.width<=w && form.y + form.height<=h :
     form.fps>0 && form.fps<=240 && form.kbps>=128 && form.kbps<=200000 &&
     form.width>=128 && form.height>=128 && form.width<=4096 && form.height<=4096 &&
     !(form.width%2 || form.height%2) && form.width*form.height<=4096*2160);
  return <form className="rec-numbers" onSubmit={e=>{ e.preventDefault(); if(valid) apply(crop?"crop":"video",crop?{region:form}:{video:form,gpu}); }}>
    {!crop && <div className="rec-list rec-presets">{presets.map(v=>
      <button key={quality(v)} type="button" disabled={busy} aria-pressed={quality(data.video)===quality(v)}
        onClick={()=>apply("video",{video:v,gpu})}><span>{quality(v)}</span>{quality(data.video)===quality(v) && <Check size={20}/>}</button>
    )}</div>}
    {!crop&&form.encoder==="hardware"&&<div className="rec-card-select">
      <label htmlFor="rec-gpu">{t("card")}</label>
      <Select id="rec-gpu" name={t("card")} value={gpu&&!selected?-1:selected} options={options}
        change={n=>{if(n>=0)choose(n===0?null:cards[n-1].key);}}/>
    </div>}
    <div className="rec-grid">{fields.map(k=><label key={k}>{names[k]}
      <input type="number" step={1} required value={form[k]} onChange={e=>set({...form,[k]:e.target.value===""?"":e.target.valueAsNumber})}/>
    </label>)}</div>
    <div className="rec-fields">
      {crop ? <Action type="button" disabled={busy} onClick={()=>apply("crop",{region:null})}>{t("whole")} · {w} × {h}</Action> :
        <Select id="record-encoder" name={t("encoder")} options={[["hardware","GPU"],["software","CPU"]]} value={form.encoder} change={encoder=>set({...form,encoder})}/>}
      {!valid && <small role="alert">{t("invalid")}</small>}
      <Action type="submit" disabled={!valid || busy} primary>{t("apply")}</Action>
    </div>
  </form>;
}
function Directory({menu,apply}){
  const {data,t,busy} = menu;
  const [path,set] = useState(data.folder);
  return <form className="rec-directory" onSubmit={e=>{e.preventDefault();apply("folder",{path:path.trim()});}}>
    <input required maxLength={1024} value={path} aria-label={t("folder")} onChange={e=>set(e.target.value)}/>
    <div className="rec-fields">
      <Action type="button" disabled={busy || data.defaultFolder} onClick={()=>apply("folder",{path:null})}>{t("defaults")}</Action>
      <Action type="submit" disabled={busy || !path.trim()} primary>{t("apply")}</Action>
    </div>
  </form>
}
export function Recording({ui}){
  const menu = useMenu(ui.lang);
  const {data,problem,send,t,running,busy} = menu;
  const [open,expand] = useState("");
  const transport = useRef(null);
  useEffect(()=>{
    if(!data||!ui.recJump)return;
    const target=ui.recJump.target;
    if(!data.active||target==="mixer"||target==="source"&&data.stats.paused)expand(target);
    else transport.current?.scrollIntoView({block:"start"});
    ui.consumeRecording();
  },[ui.recJump,!!data]);
  useLayoutEffect(()=>{
    if(!open)return;
    transport.current?.parentElement?.querySelector(".rec-expand[aria-expanded=true]")?.scrollIntoView({block:"start",behavior:"instant"});
  },[open]);
  const toggle = key => expand(prev=>prev===key?"":key);
  const apply = async (op,args) => {if(await send(op,args))expand("");};
  const controls = (name,icon,label,disabled) => ({icon,name:t(name),label,disabled,open:open===name,pick:()=>toggle(name)});
  if (!data) return <div className="rec-empty" role="status">{problem || t("working")}{problem && <Action onClick={()=>send("inspect",{ru:ui.lang==="ru"})}>{t("refresh")}</Action>}</div>;
  const {stats,active,source,video,tracks,replay} = data;
  const routed = data.mixer?.channels?.some(c=>c.settings.routes!=null);
  const outputCount = routed ? t("routes")+" · "+data.mixer.outputs.length : null;
  const buffering = replay && !replay.also_record;
  const over = !active && tooLarge(data);
  const locked = busy || active || data.lab || data.photo;
  const editing = locked && !(active && stats.paused && !busy);
  const sound = ["off","output",...(source?.window?["app","split"]:[])];
  const status = data.status || (stats.paused ? t("pause") : active ? t(buffering?"buffering":"recording") : t("ready"));
  const caption = [data.detail, data.note].filter(Boolean).join(" · ");
  return <div className="recording" onKeyDown={e=>{if(e.key==="Escape" && open){e.stopPropagation();expand("");}}}>
    <section ref={transport} className="rec-console glass" data-live={active && !stats.paused}>
      <div className="rec-shine" aria-hidden="true"/>
      <div className="rec-clock"><div className="rec-state"><i/>{status}</div>
        <strong role="timer">{time(stats.elapsed_ms)}</strong>
        <small>MP4 · H.264 · {outputCount || (tracks.length>1 ? t("mix")+" + "+tracks.length : tracks.length ? "AAC · 48 kHz" : t("silent"))}</small>
      </div>
      <div className="rec-transport">
        <Action disabled={!data.canSnapshot || busy} onClick={()=>send("snapshot")} aria-label={t("screenshot")} title={t("screenshot")}><Camera size={28}/></Action>
        {active && <Action disabled={busy || !data.started} onClick={()=>send("pause")} aria-label={t(stats.paused?"resume":"pause")} title={t(stats.paused?"resume":"pause")}>
          {stats.paused?<Play size={25}/>:<Pause size={25}/>}
        </Action>}
        <Action primary disabled={busy || data.lab || (active && !data.started) || (source && over)} onClick={()=>{
          if (!source && !active){expand("source");return;}
          expand("");transport.current?.scrollIntoView({block:"start"});send(active?"stop":"start");
        }}>
          {active?<Square size={20} fill="currentColor"/>:<Circle size={21} fill="currentColor"/>}
          {busy?t("working"):t(active?"stop":!source?"pick":buffering?"buffer":"start")}
        </Action>
      </div>
    </section>
    {active && <Moment menu={menu}/>}
    {over && <div role="alert" className="rec-feedback">{t("limit")}</div>}
    {buffering && !active && <div className="rec-feedback">{t("bufferOnly")}</div>}
    {(problem || caption || stats.disconnected?.length>0 || stats.missed>0) &&
      <div className="rec-feedback" role={problem || data.error ? "alert":"status"}>
        {problem || (stats.disconnected?.length ? t("lost") : caption)}
        {stats.missed>0 && <span>{t("missed")} · {stats.missed}</span>}
      </div>}
    <section className="rec-settings card glass">
      <Picker {...controls("source",Monitor,source?.label || t("pick"),editing)}><Sources menu={menu} apply={apply}/></Picker>
      {source && <Picker {...controls("area",Crop,source.crop ? source.crop.width+" × "+source.crop.height : t("whole"),editing)}><Numbers menu={menu} apply={apply} crop/></Picker>}
      <Picker {...controls("replay",History,replay?duration(replay.seconds)+" · "+replay.storage.toUpperCase()+(replay.also_record?" + MP4":""):t("off"),locked)}>
        <ReplaySettings menu={menu} apply={apply}/>
      </Picker>
      <Picker {...controls("quality",SlidersHorizontal,quality(video),locked)}><Numbers menu={menu} apply={apply}/></Picker>
      <Row title={t("cursor")} icon={MousePointer2}>{source?.duplicate ? <span>{t("driver")}</span> :
        <Switch name={t("cursor")} disabled={locked} value={data.cursor} onChange={enabled=>send("cursor",{enabled})}/>}</Row>
    </section>
    <section className="rec-settings card glass">
      <Row title={t("sound")} icon={Volume2}><fieldset disabled={locked}>
        <Select id="record-audio" name={t("sound")} value={data.sound} options={sound.map(k=>[k,t(k)])} change={sound=>send("sound",{sound})}/>
      </fieldset></Row>
      <Row title={t("microphone")} icon={Mic}><Switch name={t("microphone")} disabled={locked} value={data.mic} onChange={enabled=>send("microphone",{enabled})}/></Row>
      <Picker {...controls("mixer",AudioLines,data.mixer?.outputs?.length ? t("routes")+" · "+data.mixer.outputs.length : t("devices"),busy||data.lab)}>
        <MixPanel menu={menu} gate={ui.controller?(ui.f?.gate_button??ui.base?.gate_button):null}/>
      </Picker>
      {!!tracks.length && open!=="mixer" && <div className="rec-tracks">
        <AudioLines size={23}/><span>{outputCount || (tracks.length>1?t("mix")+" · "+t("separate").toLowerCase()+" × "+tracks.length:"AAC · 48 kHz")}</span>
        {stats.levels.map((v,i)=><meter key={i} aria-label={tracks[i]} min="0" max="1" value={v}/>)}
      </div>}
    </section>
    <section className="rec-settings card glass">
      <Picker {...controls("folder",Folder,data.folder,locked)}><Directory menu={menu} apply={apply}/></Picker>
      <Picker {...controls("keys",Keyboard,data.bindingConflict?t("conflict"):data.bindings?.length?String(data.bindings.length):t("off"),locked)}>
        <Shortcuts menu={menu} gate={ui.controller?(ui.f?.gate_button??ui.base?.gate_button):null}
          release={()=>action("learn",{enabled:false}).catch(()=>{})} apply={apply}/>
      </Picker>
    </section>
  </div>
}

// One compact indicator follows a running recording across the main menu.
export function LiveSession({ui}){
  const data=useRecording();
  useEffect(()=>{if(!data&&!window.preview)void inspect(ui.lang).catch(()=>{});},[ui.lang]);
  if(!data?.active||data.lab||ui.page===0||ui.page===9)return null;
  const t=k=>recordText(ui.lang,k);
  return <button className="live-session" onClick={()=>ui.go(9)} title={t("title")}>
    {data.stats.paused?<Pause/>:<Circle fill="currentColor"/>}
    <span>{time(data.stats.elapsed_ms)}</span>
  </button>;
}

function SourceView({ui,data,send,t,busy}){
  const [image,show]=useState(null), [loading,wait]=useState(false),[error,fail]=useState(false);
  const source=data?.source;
  const locked=busy||data?.lab||data?.photo||data?.active&&!data.stats.paused;
  const v=data?.video;
  const valid=!!source&&!!image&&image.key===source.key;
  const preview=async()=>{
    if(loading||!source)return;
    wait(true);fail(false);
    try{
      const result=await action("preview",{key:source.key});
      if(!result?.image)throw Error();
      if(document.hidden)return;
      show({key:source.key,src:result.image});
    }catch{fail(true);}
    finally{wait(false);}
  };
  useEffect(()=>{
    const clear=()=>{if(document.hidden)show(null);};
    document.addEventListener("visibilitychange",clear);
    return ()=>document.removeEventListener("visibilitychange",clear);
  },[]);
  const tool=(name,Icon,command,disabled)=><button disabled={disabled} aria-label={t(name)} title={t(name)} onClick={command}><Icon/></button>;
  return <section className="source-view" aria-label={t("source")} data-image={!!valid}>
    {valid?<img src={image.src} alt={t("preview")}/>:<div className="frame-grid" aria-hidden="true"/>}
    <div className="source-info">
      <span><Monitor/>{source?.label||t("source")}</span>
      <span>{v?v.width+" × "+v.height+" · "+v.fps+" FPS":"MP4 · H.264"}</span>
    </div>
    {!valid&&<div className="source-center">
      <div className="capture-mark" aria-hidden="true"><div/><div/><div/></div>
      {source?<button className="frame-action" disabled={loading||busy||!data.canSnapshot} onClick={preview}>
        <Scan/>{t(loading?"working":"preview")}
      </button>:<button className="frame-action" disabled={locked} onClick={()=>ui.openRecording("source")}><Plus/>{t("pick")}</button>}
      {error&&<span role="alert">{t("missingSource")}</span>}
    </div>}
    <div className="source-tools">
      {source?<button className="choose-again" disabled={locked} onClick={()=>ui.openRecording("source")}><Monitor/>{t("pick")}</button>:
        <span>MP4 · H.264</span>}
      <div>
        {valid&&tool("refresh",RefreshCw,preview,busy||loading||!data.canSnapshot)}
        {source&&tool("area",Crop,()=>ui.openRecording("area"),locked)}
        {tool("screenshot",Camera,()=>send("snapshot"),busy||!data?.canSnapshot)}
      </div>
    </div>
  </section>;
}
export function CaptureHome({ui}){
  const data=useRecording();
  const t=k=>clipText(ui.lang,k);
  const [pending,setPending]=useState(false);
  const lock=useRef(false);
  const active=data?.active&&!data.lab;
  const busy=pending||data?.pending||data?.lab||data?.photo;
  const locked=active||busy;
  const paused=data?.stats?.paused;
  const stats=data?.stats;
  const source=data?.source;
  const v=data?.video;
  const over=source&&!active&&tooLarge(data);
  const opt=data?.replay;
  const only=opt&&!opt.also_record;
  const actionName=active?"stop":only?"buffer":"start";
  const send=async(op,args)=>{
    if(lock.current||busy)return;
    lock.current=true;setPending(true);
    try{await action(op,args);}
    catch(e){ui.error(e);}
    finally{lock.current=false;setPending(false);}
  };
  const button=(key,Icon,text,disabled)=><button className="quick-option" disabled={!!disabled} onClick={()=>ui.openRecording(key)} title={t(key)}>
    <Icon/><strong>{t(key)}</strong><small>{text}</small><ChevronRight/>
  </button>;
  const quick=(key,Icon,command,disabled)=><button className="rec-mini" title={t(key)} aria-label={t(key)} onClick={command} disabled={disabled}><Icon/></button>;
  return <>
    <SourceView {...{ui,data,send,t,busy}} key={data?.source?.key??"empty"}/>
    <section className="capture-controls glass" data-live={!!active}>
      <div className="capture-title">
        <h2>{t("title")}</h2>
        <span>{active?t(paused?"pause":only?"buffering":"recording"):data?.lab?"Lab":v?codec(v):"H.264"}</span>
      </div>
      <div className="time-actions">
        <strong role="timer">{time(stats?.elapsed_ms||0)}</strong>
        <div>
          {active?<>
            {quick("marker",Bookmark,()=>send("mark"),busy||!data.started)}
            {quick("clip",Film,()=>send("clip",{short:false}),busy||!data.started||!opt||!stats.elapsed_ms||stats.pending_clips>=32)}
          </>:<>
            {quick("folder",Folder,()=>ui.openRecording("folder"),busy)}
            {quick("keys",Keyboard,()=>ui.openRecording("keys"),busy)}
          </>}
        </div>
      </div>
      <div className="home-start">
        <button className="start-capture" disabled={!!(busy||over||!source&&!active||active&&!data.started)} onClick={()=>send(active?"stop":"start")}>
          {active?<Square fill="currentColor"/>:<Circle fill="currentColor"/>}{t(pending?"working":actionName)}
        </button>
        {active&&quick(paused?"resume":"pause",paused?Play:Pause,()=>send("pause"),busy||!data.started)}
      </div>
      {active&&opt&&<progress value={stats.replay_ms||0} max={1000*opt.seconds} aria-label={t("replay")}/>}
      {over&&<span role="alert">{t("limit")}</span>}
      {data?.error&&<button className="capture-alert" onClick={()=>ui.go(9)}>{data.status}<ChevronRight/></button>}
      <div className="quick-options">
        {button("quality",SlidersHorizontal,v?v.height+"p · "+v.fps+" FPS":"H.264",locked)}
        {button("source",Monitor,source?.label||t("pick"),locked)}
        {button("replay",History,opt?duration(opt.seconds):t("off"),locked)}
      </div>
    </section>
  </>;
}

export function HomeAudio({ui}){
  const t=k=>clipText(ui.lang,k);
  const data=useRecording();
  const lock=useRef(false);
  const [pending,setPending]=useState(false);
  const busy=!data||pending||data?.pending||data?.lab||data?.photo;
  const disabled=busy||data?.active;
  const send=async(op,args)=>{
    if(lock.current||disabled)return;
    lock.current=true;setPending(true);
    try{await action(op,args);}
    catch(e){ui.error(e);}
    finally{lock.current=false;setPending(false);}
  };
  const names=["off","output",...(data?.source?.window?["app","split"]:[])];
  return <section className="audio-overview glass">
    <div>
      <h2>{t("audioHome")}</h2>
      <button disabled={busy} onClick={()=>ui.openRecording("mixer")}>{t("mixer")}<ChevronRight/></button>
    </div>
    <div className="home-audio-row">
      <Volume2/>
      <fieldset disabled={disabled}>
        <Select id="overview-audio" name={t("sound")} value={data?.sound||"off"} options={names.map(k=>[k,t(k)])} change={sound=>send("sound",{sound})}/>
      </fieldset>
    </div>
    <div className="home-audio-row">
      <Mic/><span>{t("microphone")}</span>
      <Switch name={t("microphone")} disabled={disabled} value={!!data?.mic} onChange={enabled=>send("microphone",{enabled})}/>
    </div>
    {data?.active&&data.stats.levels?.length>0&&<div className="home-levels">
      {data.stats.levels.map((v,i)=><meter key={i} min={0} max={1} value={v} title={data.tracks[i]} aria-label={data.tracks[i]}/>)}
    </div>}
  </section>;
}
