// Real bundled UI with a bounded in-memory bridge and silent in-page video.
// The Windows package test separately opens the Lab MP4 through the native stream.
import assert from "node:assert/strict";
import { readFile,mkdir } from "node:fs/promises";
import { createRequire } from "node:module";
import { join } from "node:path";
import { clipPhrases,clipText } from "./clip-strings.mjs";
import { languages } from "./recording-strings.mjs";

for(const [k,row] of Object.entries(clipPhrases)){
  assert.equal(row.length,languages.length,k);
  assert(row.every(value=>value.trim()),k);
}
const {chromium}=createRequire(import.meta.url)(process.env.SILUNE_PLAYWRIGHT||"playwright");
const fixture=JSON.parse(await readFile(process.argv[2],"utf8"));
fixture.pictures={logo:"data:image/svg+xml;base64,"+(await readFile(new URL("../assets/silune/mark.svg",import.meta.url))).toString("base64")};
const shots=process.argv[3];
if(shots)await mkdir(shots,{recursive:true});
const browser=await chromium.launch({executablePath:process.env.SILUNE_CHROME||undefined,args:["--mute-audio"]});
async function install({fixture,lang}){
  const adapter=window.clipsFixture={
    calls:[],bad:[],running:0,max:0,grants:[],progress:{},delay:false,fail:false,
    folders:[{id:1,root:"D:\\Videos",bytes:982341000,trash:0,quota:0}],
    names:["Canyon","Orbit","Voyage"],changes:{}
  };
  const state={standalone:true,page:10,paused:true,checked:false,connected:false,sound:false};
  const item=id=>({id,revision:1,folder:1,file:"Clip "+id+".mp4",title:"Clip "+id,changed:1767200000000-id*200000,
    bytes:4902400+id,game:adapter.names[(id-1)%3],duration:13000,markers:0,favorite:false,available:true,
    origin:id===2?"import":"replay",protected:id===2,trash:false,tags:["test"],albums:["2026"],...adapter.changes[id]});
  const list=q=>{
    const ids=Array.from({length:10000},(_,i)=>i+1).filter(id=>{
      if(!q.text&&!q.favorites&&!q.game&&!q.tag&&!q.day&&!q.album&&!q.folder&&!adapter.changes[id])return !q.trash;
      const i=item(id);
      return !i.gone&&!!q.trash===i.trash&&(!q.favorites||i.favorite)&&(!q.text||i.title.includes(q.text))
        &&(!q.game||i.game===q.game)&&(!q.tag||i.tags.includes(q.tag))&&(!q.album||i.albums.includes(q.album));
    });
    const offset=Math.min(q.offset||0,Math.max(0,Math.floor((ids.length-1)/24)*24));
    return {limit:24,total:ids.length,offset,items:ids.slice(offset,offset+24).map(item),
      folders:adapter.folders,progress:adapter.progress,games:adapter.names,tags:["test"],albums:["2026"]};
  };
  function picture(id){
    const c=document.createElement("canvas");
    c.width=256;c.height=144;
    const ctx=c.getContext("2d");
    const gradient=ctx.createLinearGradient(0,0,256,144);
    gradient.addColorStop(0,["#3f5149","#524151","#4b5067"][id%3]);
    gradient.addColorStop(1,"#14171e");ctx.fillStyle=gradient;ctx.fillRect(0,0,256,144);
    ctx.strokeStyle="#ffffff55";
    for(let i=0;i<17;i++){ctx.beginPath();ctx.ellipse(170,62,20+i*7,20+i*4,id*0.86,0,Math.PI*2);ctx.stroke();}
    return c.toDataURL("image/jpeg");
  }
  let receive;
  (window.chrome??={}).webview={
    addEventListener(name,fn){if(name==="message")receive=fn;},
    postMessage({seq,action,request:r}){
      const send=(data,error)=>{const copy=structuredClone({seq,data,error});queueMicrotask(()=>receive({data:copy}));};
      if(action==="init")return send({...fixture,prefs:{lang,still:true,onboarded:true,showTrigger:false},firstRun:false,desktopOnly:true,monitors:[],state});
      if(action==="state")return send(state);
      if(action!=="clips"){
        if(["devices","probe","vault","save","flash","openStudio","escape"].includes(action))adapter.bad.push(action);
        return send(null);
      }
      adapter.calls.push(r);
      const current=item(r.id);
      switch(r.op){
        case "list": return send(list(r.query));
        case "thumbnail":
          adapter.max=Math.max(adapter.max,++adapter.running);
          return setTimeout(()=>{adapter.running--;send({image:picture(r.id)});},5);
        case "edit":case "trash":
          if(current.revision!==r.revision||adapter.fail){
            adapter.fail=false;return send(null,"Revision changed");
          }
          adapter.changes[r.id]={...current,revision:current.revision+1,...(r.changes||{trash:r.removed})};return send({ok:true});
        case "import": case "rescan": case "relocate":
          if(r.op==="import")adapter.folders.push({...adapter.folders[0],root:r.path,id:2});
          if(r.op==="relocate")adapter.folders.find(f=>f.id===r.folder).root=r.path;
          adapter.progress={scanned:40,indexed:39,skipped:1,running:true};return send({folder:2,progress:adapter.progress});
        case "budget":adapter.folders.find(f=>f.id===r.folder).quota=r.mib;return send({moved:1});
        case "cancel":adapter.progress={...adapter.progress,running:false,stopped:true};return send(adapter.progress);
        case "progress":return send(adapter.progress);
        case "prepare_erase":return send({ticket:"proof-"+r.id,file:current.file,bytes:current.bytes});
        case "confirm_erase":
          if(r.ticket!=="proof-1")adapter.bad.push("wrong grant");
          adapter.changes[1]={gone:true,trash:true};return send({ok:true});
        case "play":{
          const url=URL.createObjectURL(adapter.movie);
          adapter.grants.push(url);
          if(adapter.delay)return setTimeout(()=>send({url}),400);
          return send({url});
        }
        case "close":
          URL.revokeObjectURL(r.url);adapter.grants=adapter.grants.filter(g=>g!==r.url);return send({ok:true});
        default:adapter.bad.push(r.op);return send(null,"Unexpected request");
      }
    }
  };
}
async function silentMovie(){
  const c=document.createElement("canvas");c.width=320;c.height=180;
  const g=c.getContext("2d");
  const frames=c.captureStream(20);
  const rec=new MediaRecorder(frames,{mimeType:"video/webm;codecs=vp8"});
  const data=[];
  const file=new Promise((resolve,reject)=>{
    rec.onstop=()=>resolve(new Blob(data,{type:"video/webm"}));
    rec.onerror=e=>reject(e.error);
    rec.ondataavailable=e=>data.push(e.data);
  });
  rec.start();
  for(let n=0;n<32;n++){
    g.fillStyle="#333";g.fillRect(0,0,320,180);g.fillStyle="silver";g.fillRect(n*8,40,28,100);
    await new Promise(resolve=>setTimeout(resolve,45));
  }
  rec.stop();
  window.clipsFixture.movie=await file;
  frames.getTracks().forEach(t=>t.stop());
}
try{
  for(const lang of languages){
    const t=k=>clipText(lang,k);
    const page=await browser.newPage({locale:lang,offline:true,viewport:{width:888,height:576},deviceScaleFactor:1.5,reducedMotion:"reduce"});
    const errors=[];
    page.setDefaultTimeout(10000);
    page.on("pageerror",error=>{errors.push(error.message);console.error("Clip page",error.message.slice(0,164));});
    page.on("popup",()=>errors.push("unexpected popup"));
    page.on("dialog",dialog=>{errors.push(dialog.type());void dialog.dismiss();});
    await page.addInitScript(install,{fixture,lang});
    await page.goto(new URL("./silune.html",import.meta.url).href);
    const panel=page.locator("main .clips");
    const nav=n=>page.locator('nav [data-section="'+n+'"]');
    const tiles=panel.locator(".clip-tile");
    const btn=(key,where=panel)=>where.getByRole("button",{name:t(key),exact:true});
    const first=tiles.first();
    const ready=async()=>panel.locator("[aria-busy=false]").first().waitFor({state:"attached"});
    const snapshot=async name=>{if(shots&&["ru","en"].includes(lang))await page.screenshot({path:join(shots,"clips-"+lang+"-"+name+".png")})};
    const fits=async()=>assert.deepEqual(await panel.evaluate(root=>Array.from(root.querySelectorAll(".clip-grid,.clip-row,.clip-fields,.clip-tile,.clip-edit,.clip-sources,.clip-usage,.clip-tabs")).filter(el=>el.clientWidth>0&&el.scrollWidth>el.clientWidth+3).map(el=>[el.className,el.scrollWidth,el.clientWidth]).slice(0,3)),[],lang);
    await first.waitFor();
    await page.evaluate(()=>document.fonts.ready);
    assert.equal(await tiles.count(),24);
    assert.equal(await panel.locator(".pagination span").innerText(),"1–24 / 10000");
    await first.locator("img").waitFor();
    assert((await page.evaluate(()=>clipsFixture.calls.filter(r=>r.op==="thumbnail").length))<24);
    assert.equal(await page.evaluate(()=>clipsFixture.max),1);
    await snapshot(888);
    for(const [width,height] of [[1330,875],[390,740],[888,576]]){
      await page.setViewportSize({width,height});
      await fits();
      if(width===1330)await snapshot(width);
      await btn("filters").click();await fits();
      await btn("new").click();await fits();
      await btn("new").click();
    }
    await btn("change",first).click();
    const edit=panel.locator(".clip-edit");
    const name=edit.locator("input").first();
    await name.waitFor();
    assert.equal(await name.evaluate(el=>el===document.activeElement),true);
    await fits();
    await page.setViewportSize({width:390,height:740});await fits();
    await page.setViewportSize({width:888,height:576});
    await page.keyboard.press("Escape");
    await first.waitFor();
    assert.equal(await btn("change",first).evaluate(el=>el===document.activeElement),true);
    if(lang==="ru"){
      await btn("next").click();await panel.getByText("25–48 / 10000").waitFor();
      assert.equal(await first.getAttribute("aria-label"),"Clip 25");
      await btn("back").click();await panel.getByText("1–24 / 10000").waitFor();
      const search=panel.locator("input[type=search]");
      await search.fill("Clip 10000");await panel.getByText("1–1 / 1").waitFor();
      assert.equal(await first.getAttribute("aria-label"),"Clip 10000");
      await search.fill("zzz");await panel.getByText(t("noResults")).waitFor();
      await btn("reset").click();await first.waitFor();
      await btn("filters").click();
      const choices=panel.locator(".clip-fields select");
      for(const [i,opt] of ["Canyon","test","2026","1"].entries())await choices.nth(i).selectOption(opt);
      await panel.locator('input[type="date"]').fill("2026-02-28");
      await page.waitForFunction(()=>window.clipsFixture.calls.some(r=>r.query?.day==="2026-02-28"&&r.query?.tag==="test"&&r.query?.game==="Canyon"&&r.query.album==="2026"&&r.query.folder===1));
      await btn("reset").click();await btn("filters").click();
      await panel.getByText("1–24 / 10000").waitFor();
      await btn("favorites",first).click();
      await first.locator("[aria-pressed=true]").waitFor();
      await btn("favorites",panel.locator(".clip-tabs")).click();
      await panel.getByText("1–1 / 1").waitFor();
      await btn("favorites",first).click();await panel.getByText(t("noResults")).waitFor();
      await btn("all",panel.locator(".clip-tabs")).click();await first.waitFor();
      await btn("change",tiles.nth(1)).click();assert(await btn("protected",edit).isDisabled());
      await btn("cancel",edit).click();
      await page.evaluate(silentMovie);
      await btn("change",first).click();
      await name.fill("Момент 1");
      await nav(0).click();
      await page.locator(".latest-row").first().click();
      const player=panel.locator(".clip-player");
      const video=player.locator("video");
      await video.waitFor();
      await page.waitForFunction(()=>document.querySelector("video")?.readyState>=1);
      assert(await video.evaluate(v=>!v.controls&&v.muted&&v.disablePictureInPicture&&v.disableRemotePlayback));
      await btn("play",player).click();
      await page.waitForFunction(()=>document.querySelector("video")?.currentTime>0.01);
      await btn("pause",player).click();
      await page.keyboard.press("Escape");
      await name.waitFor();
      assert.equal(await name.inputValue(),"Момент 1");
      await page.waitForFunction(()=>clipsFixture.grants.length===0);
      await edit.locator("input").nth(2).fill("a, b");
      await edit.locator("input").nth(3).fill("2026, Games");
      await btn("protected",edit).click();
      await page.evaluate(()=>{clipsFixture.fail=true;});
      await btn("apply",edit).click();
      await panel.getByText("Revision changed").waitFor();
      assert.equal(await name.inputValue(),"Момент 1");
      await btn("refresh").click();
      await btn("apply",edit).click();
      await first.getByText("Момент 1").waitFor();
      assert.deepEqual(await page.evaluate(()=>clipsFixture.changes[1].albums),["2026","Games"]);
      assert.deepEqual(await page.evaluate(()=>clipsFixture.changes[1].tags),["a","b"]);
      await btn("change",first).click();
      await btn("hide",edit).click();
      await btn("trash",panel.locator(".clip-tabs")).click();
      await btn("restore",first).waitFor();
      assert.equal(await btn("deleteFile",first).count(),0);
      await btn("restore",first).click();
      await panel.getByText(t("noResults")).waitFor();
      await btn("all",panel.locator(".clip-tabs")).click();
      await btn("change",first).click();
      await btn("protected",edit).click();await btn("apply",edit).click();
      await btn("change",first).click();
      await btn("hide",edit).click();
      await btn("trash",panel.locator(".clip-tabs")).click();
      await btn("deleteFile",first).click();
      await btn("cancel",panel.locator(".clip-confirm")).click();
      assert(!await page.evaluate(()=>clipsFixture.calls.some(r=>r.op==="confirm_erase")));
      await btn("deleteFile",first).click();
      await btn("deleteFile",panel.locator(".clip-confirm")).click();
      await panel.getByText(t("noResults")).waitFor();
      await btn("all",panel.locator(".clip-tabs")).click();await ready();
      await btn("new").click();
      const sources=panel.locator(".clip-sources");
      await sources.locator('input[type=text]').first().fill('"D:\\Test Videos"');
      await btn("import",sources).click();
      await btn("stop").waitFor();
      await page.waitForFunction(()=>clipsFixture.calls.some(r=>r.op==="progress"));
      await btn("stop").click();
      await sources.locator("option[value='2']").waitFor({state:"attached"});
      assert.equal(await sources.locator("select").inputValue(),"2");
      await sources.locator("input[type=number]").fill("1024");
      await btn("apply",sources).click();
      await sources.locator("[role=status]").waitFor();
      await btn("rescan",sources).click();await btn("stop").click();
      await btn("relocate",sources).click();
      await sources.locator("section input[type=text]").fill("E:\\Moved");
      await sources.locator("section form").first().locator("button").click();
      await btn("stop").click();
      assert.deepEqual(await page.evaluate(()=>clipsFixture.folders[1]),{id:2,root:"E:\\Moved",bytes:982341000,trash:0,quota:1024});
      await btn("new").click();
      await page.evaluate(()=>{clipsFixture.delay=true;});
      await first.locator(".clip-entry").click();
      await page.waitForFunction(()=>clipsFixture.grants.length>0);
      await nav(7).click();await page.waitForFunction(()=>clipsFixture.grants.length===0);
      assert.equal(await page.locator("video").count(),0);
    }
    assert.deepEqual(await page.evaluate(()=>clipsFixture.bad),[]);
    assert.deepEqual(errors,[]);
    await page.close();
    console.log("PASS clips",lang);
  }
}finally{await browser.close();}
