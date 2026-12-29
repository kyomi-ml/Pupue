// Silune's main-window geometry and renderer, exercised on an offline demo profile.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { pathToFileURL } from "node:url";
const {chromium}=createRequire(import.meta.url)(process.env.SILUNE_PLAYWRIGHT||"playwright");
const browser=await chromium.launch({executablePath:process.env.SILUNE_CHROME||undefined,args:["--mute-audio"]});
const sizes=[[888,576,20,59.4,548,289],[1330,875,99.4,65.6,737,380]];
const selectors=[".topline","nav",".source-view",".capture-controls",".recent-clips",".audio-overview"];
try{
  for(const fallback of [false,true]){
    const page=await browser.newPage({offline:true,viewport:{width:888,height:576},reducedMotion:fallback?"reduce":"no-preference"});
    const errors=[];
    page.on("pageerror",e=>errors.push(e.message));
    page.on("popup",()=>errors.push("unexpected popup"));
    page.setDefaultTimeout(7500);
    await page.addInitScript(fallback=>{
      const get=HTMLCanvasElement.prototype.getContext;
      const draw=WebGL2RenderingContext.prototype.drawArrays;
      window.fabricDraws=0;
      WebGL2RenderingContext.prototype.drawArrays=function(...args){
        if(this.canvas.matches?.(".silk"))window.fabricDraws++;
        return draw.apply(this,args);
      };
      if(fallback)HTMLCanvasElement.prototype.getContext=function(name,...args){
        if(name==="webgl2"&&this.matches(".silk"))return null;
        return get.call(this,name,...args);
      };
    },fallback);
    await page.goto(pathToFileURL(process.argv[2]).href);
    await page.locator("body.preview nav").waitFor();
    await page.evaluate(async()=>{
      document.body.classList.remove("preview");
      dispatchEvent(new Event("resize"));
      await document.fonts.ready;
    });
    for(const [width,height,left,top,frameWidth,toolsWidth] of sizes){
      await page.setViewportSize({width,height});
      await page.evaluate(()=>new Promise(r=>requestAnimationFrame(()=>requestAnimationFrame(r))));
      const actual=await page.evaluate(selectors=>selectors.map(sel=>{
        const b=document.querySelector(sel).getBoundingClientRect();
        return [b.x,b.y,b.width,b.height];
      }),selectors);
      const [header,tabs,frame,tools,clips,audio]=actual;
      const near=(got,want,label)=>assert(Math.abs(got-want)<1.6,width+" "+label+" got "+got+", expected "+want+" · "+JSON.stringify(actual));
      assert.equal(await page.locator(".capture-dock,aside,.record-hero,.hub-summary").count(),0);
      assert.equal(await page.locator("nav [data-section='1']").count(),0);
      assert.equal(await page.locator("nav button").count(),5);
      near(header[2],width,"header width");near(header[3],top,"header height");
      near(tabs[0]+tabs[2]/2,width/2,"navigation center");
      assert(tabs[1]>=0&&tabs[1]+tabs[3]<=top);
      near(frame[0],left,"frame left");near(frame[1],top,"frame top");near(frame[2],frameWidth,"frame width");
      near(tools[1],top,"actions top");near(tools[2],toolsWidth,"actions width");near(tools[3],frame[3],"first row");
      near(tools[0]+tools[2],width-left,"actions right");
      near(clips[0],left,"clips left");near(clips[2],frameWidth,"clips width");
      near(audio[0],tools[0],"audio left");near(audio[1],clips[1],"audio top");near(audio[3],clips[3],"second row");
      assert(tools[0]>frame[0]+frame[2]&&clips[1]>frame[1]+frame[3]&&clips[1]+clips[3]<height,JSON.stringify(actual));
      const discs=await page.locator(".traffic button").evaluateAll(list=>list.map(el=>{
        const dot=getComputedStyle(el,"::before");
        return {width:parseFloat(dot.width)*parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--scale")),bg:dot.backgroundColor,hit:el.getBoundingClientRect().width};
      }));
      assert.deepEqual(discs.map(d=>d.bg),["rgb(255, 95, 87)","rgb(255, 189, 46)","rgb(40, 200, 64)"]);
      assert(discs.every(d=>Math.abs(d.width-12)<.2&&Math.abs(d.hit-20)<.2),JSON.stringify(discs));
    }
    const dots=page.locator(".traffic button");
    const dot=await dots.first().boundingBox();
    await page.mouse.move(dot.x+dot.width/2,dot.y+dot.height/2);
    await page.waitForTimeout(170);
    const scale=await dots.evaluateAll(nodes=>nodes.map(el=>Number(el.style.getPropertyValue("--dot-scale")||1)));
    if(fallback)assert.deepEqual(scale,[1,1,1]);
    else assert(scale[0]>=1.39&&scale[0]>scale[1]&&scale[1]>scale[2],JSON.stringify(scale));
    assert.deepEqual(await dots.first().boundingBox(),dot);
    await page.mouse.move(840,600);
    assert.deepEqual(await dots.evaluateAll(nodes=>nodes.map(el=>el.style.getPropertyValue("--dot-scale"))),["","",""]);
    const real=await page.evaluate(()=>document.querySelector(".shell").hasAttribute("data-fabric"));
    if(fallback)assert(!real);
    if(real){
      const size=await page.locator(".silk").evaluate(e=>e.width*e.height);
      assert(size<=1052000,size);
      await page.emulateMedia({reducedMotion:"reduce"});
      await page.locator(".shell.still[data-fabric]").waitFor();
      await page.waitForTimeout(300);
      const n=await page.evaluate(()=>window.fabricDraws);
      await page.waitForTimeout(220);
      assert.equal(await page.evaluate(()=>window.fabricDraws),n);
      await page.emulateMedia({reducedMotion:"no-preference"});
      await page.waitForFunction(n=>window.fabricDraws>n+6,n);
      const lost=await page.evaluate(()=>{
        const gl=document.querySelector(".silk").getContext("webgl2");
        window.recover=gl.getExtension("WEBGL_lose_context");
        window.recover?.loseContext();return !!window.recover;
      });
      if(lost){
        await page.locator(".shell:not([data-fabric]) .frame-action").waitFor();
        await page.evaluate(()=>window.recover.restoreContext());
        await page.locator(".shell[data-fabric]").waitFor();
      }
    }
    await page.keyboard.press("Control+k");
    await page.locator(".command-bar input:focus").waitFor();
    await page.keyboard.press("Escape");
    assert.equal(await page.locator(".command-bar [role=listbox]").count(),0);
    assert.deepEqual(errors,[]);
    console.log("PASS geometry, hover with stable hit boxes, navigation and "+(real?"GPU render, pause, restore":"readable fallback")+(fallback?" with reduced motion":""));
    await page.close();
  }
}finally{await browser.close()}
