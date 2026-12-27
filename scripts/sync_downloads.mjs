// Run after site/sync-release.mjs. Only the public download blocks change.
import fs from "node:fs";
import path from "node:path";
import {fileURLToPath} from "node:url";
const root = fileURLToPath(new URL("../", import.meta.url));
const release = JSON.parse(fs.readFileSync(path.join(root,"site","release.json"),"utf8"));
const checking = process.argv[2] === "--check";
if (!checking && process.argv[2] !== "--write") throw Error("Use --check or --write");
const {version,files} = release;
if (!/^\d+\.\d+\.\d+$/.test(version)) throw Error("Invalid release version");
const base = "https://github.com/kyomi-ml/Silune/releases/download/v"+version+"/";
for (const name of ["README.md","README.en.md"]) {
  const file=path.join(root,name), original=fs.readFileSync(file,"utf8");
  const marker="<!-- stable-buttons -->";
  const start=original.indexOf(marker);
  const end=original.indexOf("<!-- /downloads -->");
  if(start<0 || end<start || original.indexOf("<!-- downloads -->")<start)
    throw Error("Missing download blocks in "+name);
  const blocks=original.slice(start,end).replace(/(<!-- stable-buttons -->\r?\n[^\n]+|<!-- downloads -->[\s\S]*$)/g,
    region=>region.replace(/\b\d+\.\d+\.\d+\b/g,version).replace(/\/v\d+\.\d+\.\d+\b/g,"/v"+version));
  for (const ext of ["msi","zip","exe"]) {
    const expected=ext==="exe" ? "Silune.exe" : "Silune-"+version+"-windows-x64."+ext;
    if(files[ext]?.name!==expected || !blocks.includes("("+base+expected+")") ||
      !blocks.includes("("+base+expected+".sha256)")) throw Error(name+" does not link to the expected "+ext+" and checksum");
  }
  const next=original.slice(0,start)+blocks+original.slice(end);
  if(checking && next!==original) throw Error(name+" needs node scripts/sync_downloads.mjs --write");
  if(next!==original) fs.writeFileSync(file,next);
  console.log(name+": "+version+" Windows downloads checked");
}
