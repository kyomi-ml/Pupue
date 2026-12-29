import React, { useEffect, useLayoutEffect, useRef } from "react";
import { SlidersHorizontal, Mic, AudioLines, Circle, History, Keyboard, Settings2 } from "lucide-react";
import { useRecording } from "./recording-state";
import { renderer } from "./material";
import { recordText } from "./recording-strings.mjs";

// Like Luma, measure the fixed hit boxes, never the animated discs themselves.
function proximity(root){
  const host=root.querySelector(".traffic");
  if(!host)return ()=>{};
  const buttons=Array.from(host.children);
  let frame=0,box,x,y,near=false;
  const clear=()=>{
    if(!near)return;
    cancelAnimationFrame(frame);frame=0;near=false;
    for(const b of buttons)b.style.removeProperty("--dot-scale");
  };
  const measure=()=>{box=null;clear();};
  const paint=()=>{
    frame=0;
    for(const [i,b] of buttons.entries()){
      const dx=x-box.left-(i+.5)*box.width/buttons.length;
      const t=Math.max(0,1-Math.hypot(dx,y-box.top-box.height/2)/52);
      const size=(1+.4*t*t*(3-2*t)).toFixed(3);
      if(b.style.getPropertyValue("--dot-scale")!==size)b.style.setProperty("--dot-scale",size);
    }
  };
  const move=e=>{
    if(e.pointerType==="touch"||!document.hasFocus())return;
    x=e.clientX;y=e.clientY;
    box??=host.getBoundingClientRect();
    if(!box.width||x<box.left-52||x>box.right+52||y<box.top-52||y>box.bottom+52){clear();return;}
    near=true;
    if(!frame)frame=requestAnimationFrame(paint);
  };
  const observer=new ResizeObserver(measure);observer.observe(host);
  window.addEventListener("pointermove",move,{passive:true});
  window.addEventListener("blur",clear);
  root.addEventListener("pointerleave",clear);
  return ()=>{observer.disconnect();window.removeEventListener("pointermove",move);window.removeEventListener("blur",clear);root.removeEventListener("pointerleave",clear);clear();};
}
function geometry(canvas){
  const root=canvas.parentElement;
  const bounds=canvas.getBoundingClientRect();
  const {width,height}=bounds;
  const ratio=Math.min(1.25,devicePixelRatio,Math.sqrt(1050000/Math.max(1,width*height)));
  const px=n=>Math.round(n*ratio);
  const surface=selector=>{
    const b=root.querySelector(selector)?.getBoundingClientRect();
    if(!b?.width||!b.height)return [0,0,0,0];
    return [b.left-bounds.left+b.width/2,bounds.bottom-b.bottom+b.height/2,b.width/2,b.height/2];
  };
  const hero=root.querySelector(".record-hero")?.getBoundingClientRect();
  let banner=null;
  if(hero?.width){
    const viewport=root.querySelector("main article").getBoundingClientRect();
    const top=Math.max(viewport.top,hero.top+2),bottom=Math.min(viewport.bottom,hero.bottom-2);
    if(bottom>top){
      const x=hero.left-bounds.left+hero.width*.21;
      banner={view:[px(x),px(bounds.bottom-hero.bottom),px(hero.width*.805),px(hero.height)],
        clip:[px(x),px(bounds.bottom-bottom),px(hero.width*.79-2),px(bottom-top)]};
    }
  }
  return {width,height,w:Math.max(1,px(width)),h:Math.max(1,px(height)),origin:bounds,rail:surface("aside"),dock:surface(".capture-dock"),banner};
}
export function DesktopScene({ui,drawer}){
  const ref=useRef(null),refresh=useRef(null);
  const {animate,prefs,page}=ui;
  const moving=animate&&!prefs.pauseWave;
  const solid=ui.solid;
  useEffect(()=>{
    if(animate)return proximity(ref.current.parentElement);
  },[animate]);
  useLayoutEffect(()=>{
    if(solid)return;
    const canvas=ref.current,root=canvas.parentElement;
    let art,layout,frame=0,last=0,clock=0,active=0,dirty=true,lost=false,failed=false,visible=true;
    let x=.4,y=.6,tx=x,ty=y;
    const mayDraw=()=>!document.hidden&&visible&&!lost&&!failed;
    const wake=()=>{if(!frame&&mayDraw())frame=requestAnimationFrame(draw);};
    const reset=()=>{dirty=true;wake();};
    const stop=()=>{cancelAnimationFrame(frame);frame=0;last=0;};
    function draw(now){
      frame=0;
      if(!mayDraw())return;
      if(!dirty&&last&&now-last<(now-active<920?14:32)){wake();return;}
      try{
        art??=renderer(canvas);
        if(!art){failed=true;return;}
        if(!art.ready()){wake();return;}
        if(dirty){layout=geometry(canvas);art.resize(layout);dirty=false;}
        const dt=last?Math.min(.064,(now-last)/1000):0;
        last=now;clock+=dt;
        const blend=1-Math.exp(-dt*6.8);x+=(tx-x)*blend;y+=(ty-y)*blend;
        art.draw(x,y,clock,clock*.18+1.35);
        if(!root.hasAttribute("data-fabric"))root.setAttribute("data-fabric","");
        if(moving)wake();
      }catch{failed=true;root.removeAttribute("data-fabric");art?.dispose();art=null;}
    }
    function pointer(e){
      if(!layout||!moving||!mayDraw())return;
      tx=(e.clientX-layout.origin.left)/layout.width;
      ty=(layout.origin.bottom-e.clientY)/layout.height;
      active=performance.now();wake();
    }
    const change=()=>{if(!mayDraw())stop();else reset();};
    const fail=e=>{e.preventDefault();lost=true;stop();art=null;root.removeAttribute("data-fabric");};
    const restore=()=>{lost=false;failed=false;reset();};
    const intersection=new IntersectionObserver(([entry])=>{visible=entry.isIntersecting;change();});
    intersection.observe(canvas);
    const resize=new ResizeObserver(reset);
    for(const el of [canvas,...root.querySelectorAll("aside,.capture-dock,main article")])resize.observe(el);
    const scroll=()=>{if(root.dataset.section==="0")reset();};
    document.addEventListener("visibilitychange",change);
    window.addEventListener("resize",reset);
    root.addEventListener("pointermove",pointer,{passive:true});
    root.addEventListener("scroll",scroll,{capture:true,passive:true});
    canvas.addEventListener("webglcontextlost",fail);
    canvas.addEventListener("webglcontextrestored",restore);
    refresh.current=reset;
    wake();
    return ()=>{
      refresh.current=null;stop();resize.disconnect();intersection.disconnect();
      art?.dispose();root.removeAttribute("data-fabric");
      document.removeEventListener("visibilitychange",change);window.removeEventListener("resize",reset);
      root.removeEventListener("pointermove",pointer);root.removeEventListener("scroll",scroll,true);
      canvas.removeEventListener("webglcontextlost",fail);canvas.removeEventListener("webglcontextrestored",restore);
    };
  },[moving,solid]);
  useLayoutEffect(()=>{refresh.current?.();},[page,drawer,prefs.scale]);
  return <canvas aria-hidden="true" ref={ref} className="silk"/>;
}

export function ScreenTitle({ui,title}){
  const {page,go}=ui;
  return <div className="screen-title">
    <strong id="section-title" role="heading" aria-level="1">{title}</strong>
    {(page===0||page===9) && <button className="glass" onClick={()=>page===9?ui.openRecording("mixer"):go(7)}>
      {page===9?<Mic/>:<SlidersHorizontal/>}{page===9?recordText(ui.lang,"mixer"):ui.names[7]}
    </button>}
  </div>;
}
export function RecordingHero({ui}){
  const t=k=>recordText(ui.lang,k);
  const data=useRecording();
  const live=data?.active&&!data.lab;
  const locked=live||data?.pending||data?.photo||data?.lab;
  const status=live?t(data.stats.paused?"pause":data.replay&&!data.replay.also_record?"buffering":"recording"):"MP4 · H.264";
  return <div className="record-hero">
    <div className="light-orb" aria-hidden="true"/>
    <div className="banner-text">
      <small><AudioLines/>{status}</small>
      <h2>{t("title")}</h2>
      <div>
        <button className="record-primary" onClick={()=>live?ui.go(9):ui.openRecording("source")}><Circle fill="currentColor"/>{t(live?"source":"pick")}</button>
        <button className="glass" disabled={locked} title={t("quality")} aria-label={t("quality")} onClick={()=>ui.openRecording("quality")}><Settings2/></button>
      </div>
    </div>
    <div className="banner-tools">
      <button className="glass" disabled={locked} onClick={()=>ui.openRecording("keys")}><Keyboard/>{t("keys")}</button>
      <button className="glass" disabled={locked} onClick={()=>ui.openRecording("replay")}><History/>{t("replay")}</button>
    </div>
  </div>;
}
