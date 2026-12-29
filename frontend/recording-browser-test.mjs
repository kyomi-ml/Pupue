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
    page.on("pageerror",error=>errors.push(error.message));
    page.on("popup",()=>errors.push("unexpected popup"));
    page.on("dialog",dialog=>{errors.push(dialog.type());void dialog.dismiss();});
    await page.addInitScript(({fixture,lang})=>{
      const state={standalone:true,page:9,paused:true,checked:false,connected:false,sound:false};
      const settings={revision:0,source:null,folder:"Videos  /  Silune",defaultFolder:true,cursor:false,
        video:{width:1920,height:1080,fps:60,kbps:20000,encoder:"hardware"},sound:"off",mic:false,tracks:[],
        stats:{elapsed_ms:0,levels:[],paused:false,disconnected:[],missed:0},shortcuts:"off",pending:false,
        active:false,started:false,lab:false,error:false,detail:"",note:"",canSnapshot:false};
      const monitors=[{index:1,name:"1920 × 1080",width:1920,height:1080}];
      let receive;
      const host=window.recorderFixture={ops:[],settings};
      window.chrome.webview={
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
            case "crop":settings.source.crop=request.region;break;
            case "video":settings.video=request.video;break;
            case "cursor":settings.cursor=request.enabled;break;
            case "shortcuts":settings.shortcuts=request.set;break;
            case "snapshot":settings.detail="Silune.png";break;
            case "folder":if(request.path==="unavailable")return send(null,"Folder unavailable");settings.folder=request.path||"Videos / Silune";break;
            case "start":settings.active=settings.started=true;settings.stats.elapsed_ms=48800;settings.stats.levels=[0.78,0.12,0.25];settings.detail="Silune.mp4";break;
            case "pause":settings.stats.paused=!settings.stats.paused;break;
            case "stop":settings.active=settings.started=false;settings.stats.paused=false;settings.detail="Silune.mp4";break;
            case "lab":settings.detail="Lab 001.mp4";break;
            default:throw Error(op);
          }
          settings.tracks=[...(settings.sound==="split"?["Application","Other"]:[]),...(settings.mic?["Microphone"]:[])];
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
    await menu.locator(".rec-console").waitFor();
    await page.evaluate(()=>document.fonts.ready);
    const snap=async name=>{if(shots)await page.screenshot({path:join(shots,"menu-"+lang+"-"+name+".png")})};
    const fits=async()=>assert.deepEqual(await menu.evaluate(root=>Array.from(root.querySelectorAll(".rec-console,.rec-expand,.rec-transport,.row,.rec-fields,.rec-settings,.rec-list")).filter(el=>el.scrollWidth>el.clientWidth+2).map(el=>el.className)),[]);
    for (const [width,height] of [[1440,900],[390,740],[768,576],[888,576]]){
      await page.setViewportSize({width,height});
      await page.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));
      if(width===888 || width===390)await snap(width);
      await fits();
    }
    await button("pick").click();
    await menu.getByRole("searchbox").fill("Motion");
    await menu.getByText("Silune Lab · Motion test",{exact:true}).click();
    await menu.locator("#record-audio").selectOption("split");
    await menu.getByRole("switch",{name:t("microphone")}).click();
    await menu.locator(".rec-tracks").getByText(/3$/).waitFor();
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
    await menu.getByLabel(t("folder"),{exact:true}).fill("unavailable");
    await button("apply").click();
    assert.equal(await menu.getByRole("alert").textContent(),"Folder unavailable");
    assert(await button("defaults").isVisible());
    await menu.getByLabel(t("folder"),{exact:true}).fill("D:\\Clips");
    await button("apply").click();
    await picker("keys").click();
    await menu.locator("#record-keys").selectOption("control_alt");
    await picker("keys").click();
    await button("screenshot").click();
    await button("start").click();
    await button("stop").waitFor();
    await fits();
    await menu.locator(".rec-console").evaluate(e=>{
      if(e.getBoundingClientRect().top + 1 < e.closest("main").getBoundingClientRect().top)throw Error("transport outside view");
    });
    await snap("active");
    assert(await picker("quality").isDisabled());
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
    await nav(8).click();
    await button("test").click();
    await page.locator(".rec-lab").getByText("Lab 001.mp4").waitFor();
    const result=await page.evaluate(()=>window.recorderFixture);
    assert.equal(result.ops.filter(s=>s==="start").length,1);
    assert.equal(result.ops.filter(s=>s==="stop").length,1);
    assert.equal(result.settings.source.crop.width,1000);
    assert.equal(result.settings.video.fps,144);
    assert.equal(result.settings.folder,"D:\\Clips");
    assert.equal(result.settings.shortcuts,"control_alt");
    assert.equal(page.context().pages().length,1);
    assert.deepEqual(errors,[]);
    await page.close();
    console.log("PASS "+lang+" recording, regions, track split, save errors, pause, navigation and Lab in one menu");
  }
}finally{await browser.close()}
