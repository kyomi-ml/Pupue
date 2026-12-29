// Exercise the embedded UI offline. The Rust suite validates the file operations.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { vaultText } from "./vault-copy.mjs";

for (const lang of ["ru","en","de","fr","es","pt","tr","ja","ko","zh"]) {
  const page = vaultText(lang);
  assert.deepEqual(Object.keys(page), Object.keys(vaultText("ru")));
  assert.ok(Object.values(page).every(Boolean));
}
const { chromium } = createRequire(import.meta.url)(process.env.SILUNE_PLAYWRIGHT || "playwright");
const fixture = JSON.parse(await readFile(process.argv[2], "utf8"));
const browser = await chromium.launch({executablePath:process.env.SILUNE_CHROME || undefined});
try {
  const page = await browser.newPage({locale:"ru-RU", offline:true, viewport:{width:888,height:575}});
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  page.setDefaultTimeout(5000);
  await page.addInitScript((fixture)=>{
    const state={paused:true,checked:false,connected:false,sound:false,autostart:false,connection:1,revision:1};
    HTMLMediaElement.prototype.play=()=>Promise.resolve();
    let listen;
    (window.chrome ??= {}).webview={
      addEventListener(type, cb){if(type==="message")listen=cb;},
      postMessage(req){
        const reply=(data,error)=>queueMicrotask(()=>listen({data:{seq:req.seq,data,error}}));
        switch(req.action){
          case "init":return reply({...fixture,firstRun:false,desktopOnly:true,prefs:{onboarded:true,showTrigger:true},state,monitors:[],pictures:{logo:"",mouse:"",monitor:""}});
          case "state":return reply({...state,revision:++state.revision});
          case "labLoad":return reply([]);
          case "workspaceLoad":return reply(null);
          case "profiles":return reply({presets:["Desk"],revisions:[],limit:9});
          case "vault":
            switch(req.operation){
              case "list":return reply({copies:[]});
              case "create":return reply({copies:[{id:"manual-1",time:"2026-04-04T12:00:00Z",bytes:2431,status:"verified",files:["presets.json"],presets:1}]});
              case "restore":return reply({folder:"restored-1",edits:{zone_width:88,zone_height:79}});
              case "preview":return req.content==="{}"
                ? reply(null,"invalid")
                : reply({names:["Travel"],conflicts:["Desk"],room:8,fields:{Travel:{zone_height:77},Desk:{zone_width:15}}});
              case "import":
                if (!window.retried){window.retried=true;return reply(null,"changed");}
                window.chosen=req.names;
                return reply({imported:1});
              case "export":return reply({names:["Desk"],content:"{}"});
            }
            break;
          default:return reply({});
        }
      }
    };
  },fixture);
  await page.goto(new URL("./silune.html", import.meta.url).href);
  await page.locator('nav [data-section="1"]').click();
  await page.locator('[data-control="4"]').click();
  await page.locator("#vault-new-backup").click();
  await page.locator(".vaultList summary").click();
  await page.locator(".vaultList .button").click();
  const dialog=page.locator("dialog.vaultDialog[open]");
  await dialog.getByText("upgrade-backups/restored-1").waitFor();
  assert.equal(await dialog.getByRole("checkbox").count(),2);
  await dialog.getByRole("checkbox").first().uncheck();
  await page.keyboard.press("Escape");
  await dialog.waitFor({state:"hidden"});
  await page.locator("#vault-export").click();
  const [download]=await Promise.all([
    page.waitForEvent("download", {timeout: 15000}),
    dialog.locator(".primary").click(),
  ]);
  assert.equal(download.suggestedFilename(),"Silune.presets.json");
  const input=page.locator('.vault input[type=file]');
  for(const payload of ["{}","valid"]){
    await input.setInputFiles({name:"presets.json",mimeType:"application/json",buffer:Buffer.from(payload)});
    if(payload==="{}")await page.locator('.vault [role=alert]').waitFor();
  }
  await dialog.getByRole("checkbox", { name: "Travel", exact: true }).waitFor();
  assert.ok(await dialog.getByRole("checkbox", { name: "Desk", exact: true }).isDisabled());
  await dialog.locator(".primary").click();
  await dialog.locator("[role=alert]").waitFor();
  await dialog.locator(".primary").click();
  await dialog.waitFor({state:"hidden"});
  assert.deepEqual(await page.evaluate(()=>window.chosen),["Travel"]);
  assert.deepEqual(errors,[]);
  console.log("Desktop backup, diff, file download, invalid import, conflicts, atomic retry and 10 languages passed.");
} finally { await browser.close(); }
