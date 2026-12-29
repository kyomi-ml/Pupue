// The menu uses the real embedded view. Inputs and encoder events here come
// from an in-memory bridge. The Windows test exercises the installed process.
import assert from "node:assert/strict";
import { readFile, mkdir } from "node:fs/promises";
import { createRequire } from "node:module";
import { join } from "node:path";
import { recordText, recordingPhrases, languages } from "./recording-strings.mjs";

for (const [key,row] of Object.entries(recordingPhrases)) {
  assert.equal(row.length,languages.length,key);
  assert(row.every(value=>value.trim()),key);
}
const {chromium} = createRequire(import.meta.url)(process.env.SILUNE_PLAYWRIGHT || "playwright");
const fixture = JSON.parse(await readFile(process.argv[2],"utf8"));
const asset = async (name,type) => "data:image/"+type+";base64,"+(await readFile(new URL("../assets/silune/"+name,import.meta.url))).toString("base64");
fixture.pictures = {logo:await asset("mark.svg","svg+xml"),mouse:await asset("ulx.png","png"),monitor:await asset("zowie.png","png")};
const shots = process.argv[3];
if (shots) await mkdir(shots,{recursive:true});
const browser=await chromium.launch({executablePath:process.env.SILUNE_CHROME || undefined});
try{
  for(const lang of ["ru","en"]){
    const t=key=>recordText(lang,key);
    const page=await browser.newPage({locale:lang,offline:true,viewport:{width:888,height:576},deviceScaleFactor:1.5,reducedMotion:"reduce"});
    const errors=[];
    page.setDefaultTimeout(10000);
    page.on("pageerror",error=>{errors.push(error.message);console.error("Recording view",error.message.slice(0,164));});
    page.on("popup",()=>errors.push("unexpected popup"));
    page.on("dialog",dialog=>{errors.push(dialog.type());void dialog.dismiss();});
    await page.addInitScript(({fixture,lang})=>{
      const state={standalone:true,page:9,paused:true,checked:false,connected:false,sound:false};
      const settings={revision:0,source:null,folder:"Videos  /  Silune",defaultFolder:true,cursor:false,
        video:{width:1920,height:1080,fps:60,kbps:20000,encoder:"hardware"},sound:"off",mic:false,tracks:[],
        replay:null,bindings:[],learning:false,savedClips:0,
        stats:{elapsed_ms:0,levels:[],paused:false,disconnected:[],missed:0,replay_ms:0,markers:0,pending_clips:0},pending:false,
        active:false,started:false,lab:false,error:false,detail:"",note:"",canSnapshot:false};
      const monitors=[{index:1,name:"1920 × 1080",width:1920,height:1080}];
      let receive;
      const mix={};let extras=[],headphones=null;
      const host=window.recorderFixture={ops:[],settings};
      (window.chrome ??= {}).webview={
        addEventListener(name,fn){if(name==="message")receive=fn;},
        postMessage({seq,action,request}){
          const send=(data,error)=>{const envelope=structuredClone({seq,data,error}); queueMicrotask(()=>receive({data:envelope}));};
          if(action==="init")return send({...fixture,firstRun:false,desktopOnly:true,profileName:"Silune",prefs:{lang,onboarded:true,still:true},state,monitors});
          if(action==="state")return send(state);
          if(action==="labLoad")return send([]);
          if(action==="devices" || action==="monitors")return send({monitors,mice:[]});
          if(action==="openStudio")throw Error("secondary panel");
          if(action!=="recording")return send(null);
          const {op}=request;host.ops.push(op);
          switch(op){
            case "inspect":break;
            case "sources":return send({items:[{token:1,kind:"monitor",label:"1 · 1920 × 1080"},{token:2,kind:"window",label:"Silune Lab · Motion test"}]});
            case "select":settings.source={label:"Silune Lab · Motion test",window:true,size:[1280,720],crop:null};settings.canSnapshot=true;break;
            case "microphone":settings.mic=request.enabled;break;
            case "sound":settings.sound=request.sound;break;
            case "audio_list":return send({items:[{token:1,kind:"application",label:"Team Voice"},{token:2,kind:"input",label:"Line"},{token:3,kind:"output",label:"Headphones"}]});
            case "add_audio":extras.push(request.voice?"Voice 1":"Mic 1");break;
            case "headphones":headphones=request.token?"Headphones":null;break;
            case "remove_audio":extras=[];break;
            case "channel":mix[request.settings.name]=request.settings;break;
            case "crop":settings.source.crop=request.region;break;
            case "video":settings.video=request.video;break;
            case "cursor":settings.cursor=request.enabled;break;
            case "bindings":settings.bindings=request.bindings;break;
            case "learn":settings.learning=request.enabled;break;
            case "replay":settings.replay=request.options;break;
            case "clip":settings.savedClips++;settings.detail=request.short?"Clip 15.mp4":"Clip 30.mp4";break;
            case "mark":settings.stats.markers++;break;
            case "snapshot":settings.detail="Silune.png";break;
            case "folder":if(request.path==="unavailable")return send(null,"Folder unavailable");settings.folder=request.path||"Videos / Silune";break;
            case "start":settings.active=settings.started=true;settings.stats.elapsed_ms=48800;settings.stats.replay_ms=settings.replay?30000:0;settings.stats.levels=[0.78,0.12,0.25];settings.detail="Silune.mp4";break;
            case "pause":settings.stats.paused=!settings.stats.paused;break;
            case "stop":settings.active=settings.started=false;settings.stats.paused=false;settings.detail="Silune.mp4";break;
            case "lab":settings.detail="Lab 001.mp4";break;
            default:throw Error(op);
          }
          settings.tracks=[...(settings.sound==="split"?["Application","Other"]:settings.sound==="app"?["Application"]:[]),...(settings.mic?["Microphone"]:[]),...extras];
          const routed=Array.from({length:5},(_,bus)=>settings.tracks.filter((name,i)=>((mix[name]?.routes??(settings.tracks.length>1?1|(2<<i):1))&(2<<bus))));
          const outputs=routed.map((list,i)=>list.length>1?"Bus "+"ABCDE"[i]:list[0]).filter(Boolean);
          settings.mixer={headphones,outputs:settings.tracks.length?["Mix",...outputs]:[],
            channels:settings.tracks.map(name=>({input:name==="Microphone"?"input":name==="Other"?"other":"application",extra:extras.includes(name),
            label:extras.includes(name)?"Team Voice":null,settings:mix[name]||{name,volume:1,mono:false,mute:false,delay_ms:0,ptt:null,monitor:false,routes:null}}))};
          settings.revision++;
          send(settings);
        }
      };
    },{fixture,lang});
    await page.goto(new URL("./silune.html",import.meta.url).href);
    const menu=page.locator("main .recording");
    const button=key=>page.getByRole("button",{name:t(key),exact:true});
    const picker=key=>menu.locator(".rec-expand").filter({hasText:t(key)}).first();
    const nav=n=>page.locator('nav [data-section="'+n+'"]');
    await menu.locator(".rec-console").waitFor().catch(async e=>{console.error("Loaded controls",(await page.locator("body").innerText()).slice(0,160));throw e;});
    await page.evaluate(()=>document.fonts.ready);
    const snap=async name=>{if(shots)await page.screenshot({path:join(shots,"menu-"+lang+"-"+name+".png")})};
    const fits=async()=>assert.deepEqual(await menu.evaluate(root=>Array.from(root.querySelectorAll(".rec-console,.rec-expand,.rec-transport,.row,.rec-fields,.rec-settings,.rec-list,.rec-binds,.rec-bind-grid,.mix-panel,.mix-checks,.mix-gain,.mix-source,.mix-fader,.mix-summary,.rec-key-list button,.rec-moment,.rec-line")).filter(el=>el.scrollWidth>el.clientWidth+2).map(el=>el.className)),[]);
    for (const [width,height] of [[1440,900],[390,740],[768,576],[888,576]]){
      await page.setViewportSize({width,height});
      await page.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));
      if(width===888 || width===390)await snap(width);
      await fits();
    }
    await nav(0).click();
    await page.locator("main .overview").waitFor();
    assert.equal(await nav(6).count(),0);
    for(const [width,height] of [[1330,875],[390,740],[888,576]]){
      await page.setViewportSize({width,height});
      await page.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));
      await snap("overview-"+width);
    }
    await page.locator(".record-hero .record-primary").click();
    await menu.getByRole("searchbox").fill("Motion");
    await menu.getByText("Silune Lab · Motion test",{exact:true}).click();
    await menu.locator("#record-audio").selectOption("split");
    await menu.getByRole("switch",{name:t("microphone")}).click();
    await menu.locator(".rec-tracks").getByText(/3$/).waitFor();
    await picker("mixer").click();
    await button("devices").click();
    await menu.locator("#rec-mix-role").selectOption("voice");
    await menu.locator("#rec-mix-device").selectOption("1");
    assert(await button("addSource").isDisabled());
    await menu.locator("#record-audio").selectOption("app");
    await button("addSource").click();
    const mixer=menu.locator(".mix-panel");
    await mixer.getByText(t("voice")+" · Team Voice",{exact:true}).waitFor();
    await mixer.locator(".mix-name").nth(1).click();
    await mixer.getByRole("switch",{name:t("ptt")}).click();
    await mixer.locator("#rec-ptt").selectOption("118");
    await mixer.getByRole("switch",{name:t("mono")}).click();
    await mixer.getByLabel(t("delay"),{exact:true}).fill("2001");
    assert(await button("apply").isDisabled());
    await mixer.getByLabel(t("delay"),{exact:true}).fill("150");
    await mixer.getByRole("switch",{name:t("automatic")}).click();
    await mixer.getByRole("button",{name:"D",exact:true}).click();
    await page.setViewportSize({width:390,height:740});await fits();
    await page.setViewportSize({width:888,height:576});
    await mixer.locator(".mix-fader").evaluate(e=>e.scrollIntoView({block:"center"}));
    await snap("mixer");
    await button("apply").click();
    await mixer.locator(".mix-name").nth(2).click();
    await button("remove").click();
    await menu.locator("#record-audio").selectOption("split");
    await picker("area").click();
    await menu.getByLabel(t("width"),{exact:true}).fill("1400");
    assert(await button("apply").isDisabled());
    await menu.getByLabel(t("width"),{exact:true}).fill("1000");
    await button("apply").click();
    await picker("quality").click();
    await menu.getByLabel("FPS",{exact:true}).fill("241");
    assert(await button("apply").isDisabled());
    await menu.getByLabel("FPS",{exact:true}).fill("144");
    await button("apply").click();
    await picker("folder").click();
    await menu.getByRole("textbox",{name:t("folder"),exact:true}).fill("unavailable");
    await button("apply").click();
    assert.equal(await menu.getByRole("alert").textContent(),"Folder unavailable");
    assert(await button("defaults").isVisible());
    await menu.getByRole("textbox",{name:t("folder"),exact:true}).fill("D:\\Clips");
    await button("apply").click();
    await picker("keys").click();
    await menu.getByRole("button",{name:"Ctrl + Alt · F5–F10"}).click();
    await menu.locator(".rec-key-list button").nth(1).click();
    await menu.locator("#rec-key").selectOption("116");
    assert(await button("apply").isDisabled());
    await menu.locator("#rec-gesture").selectOption("hold");
    await menu.getByLabel(t("threshold"),{exact:true}).fill("95");
    assert(await button("apply").isDisabled());
    await menu.getByLabel(t("threshold"),{exact:true}).fill("600");
    await menu.getByRole("switch",{name:t("fromBuffer")}).click();
    await menu.getByLabel(t("length"),{exact:true}).fill("30");
    await button("learn").click();
    await button("listening").waitFor();
    await page.keyboard.press("Control+Alt+F5");
    await button("learn").waitFor();
    assert(await button("apply").isEnabled());
    await page.setViewportSize({width:390,height:740});await fits();
    await page.setViewportSize({width:888,height:576});
    await menu.locator(".rec-bind-edit").evaluate(e=>e.scrollIntoView({block:"center"}));
    await snap("shortcuts");
    await button("apply").click();
    await picker("keys").click();
    await menu.locator(".rec-key-list button").nth(3).click();
    await menu.locator("#rec-gesture").selectOption("while_held");
    await button("apply").click();
    await picker("replay").click();
    const toggle=key=>menu.getByRole("switch",{name:t(key),exact:true});
    await toggle("history").click();
    const seconds=menu.getByLabel(t("seconds"),{exact:true});
    await seconds.fill("14");
    assert(await button("apply").isDisabled());
    await seconds.fill("29");
    assert(await button("apply").isDisabled());
    assert.equal(await menu.getByRole("alert").textContent(),t("shortBuffer"));
    await seconds.fill("1200");
    await menu.locator("#replay-storage").selectOption("ram");
    assert(await button("apply").isDisabled());
    await menu.getByRole("alert").getByText(t("limit"),{exact:true}).or(menu.locator(".rec-replay [role=alert]")).first().waitFor();
    await menu.locator(".rec-duration").getByText("00:30").click();
    assert(await button("apply").isEnabled());
    await page.setViewportSize({width:390,height:740});await fits();
    await page.setViewportSize({width:888,height:576});
    await menu.locator("#replay-storage").selectOption("ssd");
    await toggle("full").click();
    await button("apply").click();
    await button("screenshot").click();
    await button("start").click();
    await button("stop").waitFor();
    await fits();
    await menu.locator(".rec-console").evaluate(e=>{
      if(e.getBoundingClientRect().top + 1 < e.closest("main").getBoundingClientRect().top)throw Error("transport outside view");
    });
    await snap("active");
    assert(await picker("quality").isDisabled());
    assert(await picker("replay").isDisabled());
    await picker("mixer").click();
    await mixer.locator(".mix-mute").nth(1).click();
    await mixer.locator('.mix-mute[aria-pressed=true]').waitFor();
    assert.equal(await button("devices").count(),0);
    await picker("mixer").click();
    await button("marker").click();
    await button("clip").click();
    await menu.getByText("Clip 30.mp4").waitFor();
    await button("clip").evaluate(el=>el.scrollIntoView({block:"center"}));
    await menu.getByRole("button",{name:t("clip")+" · 00:15"}).click();
    await menu.getByText("Clip 15.mp4").waitFor();
    await page.setViewportSize({width:390,height:740});await fits();
    await page.setViewportSize({width:888,height:576});
    await nav(0).click();
    await page.locator("main .overview").waitFor();
    await nav(9).locator(".record-signal").waitFor();
    await nav(9).click();
    await button("pause").click();
    await button("resume").waitFor();
    assert(await picker("source").isEnabled());
    await button("resume").click();
    await button("stop").click();
    await button("start").waitFor();
    await picker("replay").click();
    await toggle("full").click();
    await button("apply").click();
    await button("buffer").waitFor();
    await nav(8).click();
    await button("test").click();
    await page.locator(".rec-lab").getByText("Lab 001.mp4").waitFor();
    const result=await page.evaluate(()=>window.recorderFixture);
    assert.equal(result.ops.filter(s=>s==="start").length,1);
    assert.equal(result.ops.filter(s=>s==="stop").length,1);
    assert.equal(result.settings.source.crop.width,1000);
    assert.equal(result.settings.video.fps,144);
    assert.equal(result.settings.folder,"D:\\Clips");
    assert.equal(result.settings.bindings.length,6);
    assert.deepEqual(result.settings.bindings[1],{key:116,modifiers:3,gesture:"hold",hold_ms:600,seconds:30,command:"clip"});
    assert.equal(result.settings.bindings[0].gesture,"press");
    assert.equal(result.settings.bindings[3].gesture,"while_held");
    assert.equal(result.settings.learning,false);
    assert(result.settings.mixer.channels[1].settings.mute);
    const mic=result.settings.mixer.channels[2].settings;
    assert.equal(mic.delay_ms,150);assert(mic.mono);assert.deepEqual(mic.ptt,[118,0]);assert.equal(mic.routes,21);
    assert.deepEqual(result.settings.replay,{storage:"ssd",seconds:30,also_record:false});
    assert.equal(result.settings.savedClips,2);
    assert.equal(result.settings.stats.markers,1);
    assert.equal(page.context().pages().length,1);
    assert.deepEqual(errors,[]);
    await page.close();
    console.log("PASS "+lang+" recording, regions, track split, save errors, pause, navigation and Lab in one menu");
  }
}finally{await browser.close()}
