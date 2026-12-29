import React, { useEffect, useRef, useState } from "react";
import { ArrowLeft, ChevronRight, Film, FolderInput, LockKeyhole, Pause, Play, RotateCw, Volume2, VolumeX } from "lucide-react";
import { call } from "./bridge";
import { clipText } from "./clip-strings.mjs";

export const requestClip=(op,fields={})=>call("clips",{request:{op,...fields}});
export const clock=ms=>{
  const seconds=Math.max(0,Math.floor(ms/1000));
  const two=n=>String(n).padStart(2,"0");
  if(!Number.isFinite(seconds))return "–:––";
  return (seconds>=3600?Math.floor(seconds/3600)+":":"")+two(Math.floor(seconds/60)%60)+":"+two(seconds%60);
};
export const size=bytes=>{
  const i=Math.min(4,Math.max(0,Math.floor(Math.log(bytes||1)/Math.log(1024))));
  return Number((bytes/1024**i).toFixed(i<2?0:1))+" "+["B","KiB","MiB","GiB","TiB"][i];
};

// Visibility, not catalog size, controls work. Keep one decoder request in
// flight, drop hidden entries from the queue and free images on unmount.
const visible=new Set();
let decoding=false;
async function drain(){
  if(decoding||document.hidden)return;
  decoding=true;
  try{
    while(visible.size&&!document.hidden) {
      const job=visible.values().next().value;
      visible.delete(job);
      await job();
    }
  }finally{decoding=false;}
}
document.addEventListener("visibilitychange",drain);
export function Cover({item,t}){
  const node=useRef(null);
  const [preview,setPreview]=useState(null);
  useEffect(()=>{
    if(item.trash||!item.available)return;
    let alive=true,done=false;
    const show=async()=>{
      if(!alive||done)return;
      done=true;
      try{
        const data=await requestClip("thumbnail",{id:item.id});
        if(alive&&data?.image)setPreview(data);
      }catch{ /* A missing poster must not prevent playback or restoration. */ }
    };
    const observer=new IntersectionObserver(([entry])=>{
      if(!entry.isIntersecting)visible.delete(show);
      else if(!done){visible.add(show);drain();}
    });
    observer.observe(node.current);
    return ()=>{alive=false;visible.delete(show);observer.disconnect();};
  },[item.id,item.trash,item.available,item.changed]);
  const duration=item.duration||preview?.duration;
  return <span className="clip-cover" ref={node}>
    {preview?.image?<img alt="" decoding="async" src={preview.image}/>:<Film aria-hidden="true"/>}
    {item.protected&&<LockKeyhole className="clip-lock" aria-label={t("protected")}/>}
    {duration>0&&<time>{clock(duration)}</time>}
    {item.available&&!item.trash&&<span className="clip-play"><Play fill="currentColor"/></span>}
  </span>;
}

export function RecentClips({ui}){
  const t=k=>clipText(ui.lang,k);
  const [items,set]=useState([]);
  useEffect(()=>{
    if(window.preview)return;
    let version=0;
    async function refresh(){
      const n=++version;
      const list=await requestClip("list",{query:{}}).catch(()=>null);
      if(n===version&&list?.items)set(list.items.filter(i=>i.available).slice(0,3));
    }
    refresh();
    window.addEventListener("silune-library",refresh);
    return ()=>{version++;window.removeEventListener("silune-library",refresh);};
  },[]);
  return <section className="recent-clips glass" aria-labelledby="latest-title">
    <div className="clip-row">
      <h2 id="latest-title">{t("clips")}</h2>
      <button onClick={()=>ui.go(10)}>{t("all")}<ChevronRight/></button>
    </div>
    {items.length?<div>{items.map(item=><button key={item.id} className="latest-row" onClick={()=>ui.openClip(item)}>
      <Cover item={item} t={t}/>
      <span><strong>{item.title}</strong><small>{[item.game,new Date(item.changed).toLocaleString(ui.lang,{day:"numeric",month:"short",hour:"2-digit",minute:"2-digit"})].filter(Boolean).join(" · ")}</small></span>
      <small>{size(item.bytes)}</small>
      <ChevronRight/>
    </button>)}</div>:
      <div className="latest-empty"><Film/><span>{t("none")}</span>
        <button className="clip-chip" onClick={()=>{ui.clips.current.tools="import";ui.go(10);}}><FolderInput/>{t("import")}</button>
      </div>}
  </section>;
}

// One inline video. No remote playback, native pop-out menu or fullscreen.
export function ClipPlayer({item,t,close}){
  const video=useRef(null);
  const [attempt,retry]=useState(0),[problem,fail]=useState(false);
  const [muted,mute]=useState(true),[playing,play]=useState(false);
  const [total,setTotal]=useState(0),[position,seek]=useState(0);
  useEffect(()=>{
    const el=video.current;
    let alive=true,url;
    const revoke=()=>{if(url)requestClip("close",{url}).catch(()=>{});};
    fail(false);setTotal(0);seek(0);mute(true);play(false);
    requestClip("play",{id:item.id}).then(result=>{
      url=result?.url;
      if(!alive){revoke();return;}
      if(!url)throw Error();
      el.muted=true;el.src=url;
    }).catch(()=>{if(alive)fail(true);});
    const hide=()=>{if(document.hidden)el.pause();};
    document.addEventListener("visibilitychange",hide);
    return ()=>{
      alive=false;document.removeEventListener("visibilitychange",hide);
      el.pause();el.removeAttribute("src");el.load();revoke();
    };
  },[item.id,attempt]);
  const toggle=()=>{
    const el=video.current;
    if(el.paused)el.play().catch(e=>{if(e.name!=="AbortError")fail(true);});
    else el.pause();
  };
  const measure=({currentTarget:el})=>{
    if(Number.isFinite(el.duration)&&el.duration>0)setTotal(el.duration);
    else if(el.readyState>0)setTotal(el.seekable.length?el.seekable.end(el.seekable.length-1):item.duration/1000);
  };
  return <section className="clip-player" aria-label={item.title}>
    <div className="clip-row"><button type="button" className="clip-chip" onClick={close}><ArrowLeft/>{t("back")}</button><strong>{item.title}</strong></div>
    <video ref={video} hidden={problem} muted={muted} playsInline preload="metadata" disablePictureInPicture disableRemotePlayback
      controlsList="nofullscreen nodownload noremoteplayback" onContextMenu={e=>e.preventDefault()} onClick={toggle}
      onLoadedMetadata={measure} onDurationChange={measure} onLoadedData={measure}
      onTimeUpdate={e=>seek(e.currentTarget.currentTime)} onPlay={()=>play(true)} onPause={()=>play(false)} onError={e=>{if(e.currentTarget.hasAttribute("src"))fail(true);}}/>
    {problem?<div role="alert" className="clip-row">{t("failed")}<button className="clip-chip" onClick={()=>retry(a=>a+1)}><RotateCw/>{t("retry")}</button></div>:
      <div className="clip-row transport">
        <button className="clip-chip light" aria-label={t(playing?"pause":"play")} onClick={toggle} disabled={!total}>{playing?<Pause/>:<Play fill="currentColor"/>}</button>
        <time>{clock(position*1000)}</time>
        <input aria-label={t("seek")} type="range" min="0" max={total||1} step="0.05" disabled={!total} value={Math.min(total,position)}
          onChange={e=>{const s=Number(e.target.value);video.current.currentTime=s;seek(s);}}/>
        <time aria-label={total?t("duration"):undefined}>{total?clock(Math.round(total*1000)):"–:––"}</time>
        <button className="clip-chip" aria-label={t(muted?"audio":"mute")} onClick={()=>mute(!muted)}>{muted?<VolumeX/>:<Volume2/>}</button>
      </div>}
  </section>;
}
