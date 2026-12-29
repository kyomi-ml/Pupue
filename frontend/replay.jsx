import React, { useState } from "react";
import { Bookmark, Film, TimerReset } from "lucide-react";
import { Action, Row, Select, Switch } from "./controls";

const defaults = {seconds:30, also_record:false, storage:"ssd"};
export const duration = seconds => [Math.floor(seconds/60),seconds%60].map(n=>String(n).padStart(2,"0")).join(":");
const bytes = (data,options) => {
  const count = data.tracks.length;
  const rate = data.video.kbps + 160*(data.mixer?.outputs?.length ?? count+Number(count>1));
  return rate*125*(options.seconds+2);
};
export const tooLarge = (data,options=data.replay) => options?.storage==="ram" && bytes(data,options)>96*1024*1024;

export function ReplaySettings({menu,apply}){
  const {t,data,busy} = menu;
  const [values,set] = useState(data.replay || defaults);
  const [enabled,toggle] = useState(!!data.replay);
  const update = changes => set(old=>({...old,...changes}));
  const fits = Number.isSafeInteger(values.seconds) && values.seconds>=15 && values.seconds<=1200;
  const over = tooLarge(data,values);
  return <section className="rec-replay">
    <Row title={t("history")}><Switch name={t("history")} value={enabled} onChange={toggle} disabled={busy}/></Row>
    {enabled && <>
      <div className="rec-fields">
        <label>{t("seconds")}
          <input type="number" step={1} min={15} max={1200} required value={values.seconds}
            onChange={e=>update({seconds:e.target.value===""?"":e.target.valueAsNumber})}/>
        </label>
        <Select id="replay-storage" name={t("storage")} options={[["ssd","SSD"],["ram","RAM"]]}
          value={values.storage} change={storage=>update({storage})}/>
      </div>
      <div className="rec-duration">{[15,30,60,120,300,600,1200].map(seconds=>
        <button key={seconds} aria-pressed={seconds===values.seconds}
          onClick={()=>update({seconds})}>{duration(seconds)}</button>
      )}</div>
      <Row title={t("full")}><Switch name={t("full")} value={values.also_record}
        onChange={also_record=>update({also_record})} disabled={busy}/></Row>
      {!values.also_record && <p>{t("bufferOnly")}</p>}
      {fits && data.bindings?.some(b=>b.seconds>values.seconds) && <p role="alert">{t("shortBuffer")}</p>}
    </>}
    <div className="rec-fields">
      {enabled && (!fits || over ?
        <small role="alert">{fits?t("limit"):t("seconds")+" · 15–1200"}</small> :
        <span>{values.storage.toUpperCase()} ≈ {Math.ceil(bytes(data,values)/1048576)} MiB{values.storage==="ram"?" / 96 MiB":""}</span>)}
      <Action primary disabled={busy || (enabled && (!fits || over || data.bindings?.some(b=>b.seconds>values.seconds)))}
        onClick={()=>apply("replay",{options:enabled?values:null})}>{t("apply")}</Action>
    </div>
  </section>;
}

export function Moment({menu}){
  const {t,data,send,busy}=menu;
  const {stats,replay,started}=data;
  const disabled = busy || !started || !stats.elapsed_ms;
  const available = Math.floor((stats.replay_ms||0)/1000);
  return <section className="rec-moment card glass">
    {replay && <div className="rec-line">
      <TimerReset size={23}/><span>{duration(available)} / {duration(replay.seconds)}</span>
      <progress aria-label={t("storage")} value={available} max={replay.seconds}/>
      <span>{t("clips")} · {data.savedClips}</span>
      {stats.pending_clips>0 && <span>{t("pending")} · {stats.pending_clips}</span>}
    </div>}
    <div className="rec-fields">
      {replay && <Action primary disabled={disabled || stats.pending_clips>=32}
        onClick={()=>send("clip",{short:false})}><Film size={21}/>{t("clip")}</Action>}
      {replay?.seconds>15 && <Action disabled={disabled || stats.pending_clips>=32}
        onClick={()=>send("clip",{short:true})} aria-label={t("clip")+" · 00:15"}>00:15</Action>}
      <Action disabled={disabled || stats.markers>=4096}
        aria-label={t("marker")} onClick={()=>send("mark")}><Bookmark size={21}/>{t("marker")}{stats.markers>0 && " · "+stats.markers}</Action>
    </div>
  </section>;
}
