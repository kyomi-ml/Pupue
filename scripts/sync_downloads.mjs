// Run after site/sync-release.mjs. Only the public download blocks change.
import fs from "node:fs";
import path from "node:path";
import {fileURLToPath} from "node:url";
import {verificationSource} from "../site/catalog.mjs";
const root = fileURLToPath(new URL("../", import.meta.url));
const release = JSON.parse(fs.readFileSync(path.join(root,"site","release.json"),"utf8"));
const checking = process.argv[2] === "--check";
const packaging = process.argv[2] === "--package";
if (!checking && !packaging && process.argv[2] !== "--write") throw Error("Use --check, --package or --write");
// Only inside the isolated release checkout. The installed guides must link to
// this tag even while Pages still advertises the previous verified download.
const version = packaging ? process.env.RELEASE_TAG?.replace(/^v/, "") : release.version;
if (packaging && (!version || process.env.RELEASE_TAG !== "v"+version ||
  !fs.readFileSync(path.join(root,"Cargo.toml"),"utf8").includes('version = "' + version + '"')))
  throw Error("Expected the checked-out release version");
const files=release.files;
if (!/^\d+\.\d+\.\d+$/.test(version)) throw Error("Invalid release version");
// Renaming the release preserves the existing MSI version and attested source ref.
const archiveTag = packaging ? undefined : release.archiveTag;
if (archiveTag !== undefined && (archiveTag !== "v0.7.3" || version !== "7.1.0"))
  throw Error("Unexpected archive tag or binary version");
const tag = archiveTag ?? "v"+version;
const base = "https://github.com/kyomi-ml/Silune/releases/download/"+tag+"/";
const msi = "Silune-"+version+"-windows-x64.msi";
// At package time release.yml substitutes the invoking SHA for a manual build.
const provenance = packaging ? "--source-ref refs/tags/v"+version : verificationSource(version);
if (!packaging && (Object.keys(files).length!==1 || files.msi?.name!==msi || !/^[a-f0-9]{64}$/.test(files.msi.sha256)))
  throw Error("Expected one verified MSI download");
// An installer cannot embed its own final checksum. Installed copies read the
// digest for their exact tag. Public READMEs include it for offline checks.
const checksum = packaging
  ? `$expected = ((Invoke-RestMethod 'https://api.github.com/repos/kyomi-ml/Silune/releases/tags/v${version}').assets | Where-Object name -eq '${msi}').digest -replace '^sha256:', ''`
  : `$expected = '${files.msi.sha256}'`;
for (const name of ["README.md","README.en.md"]) {
  const file=path.join(root,name), original=fs.readFileSync(file,"utf8");
  const marker="<!-- stable-buttons -->";
  const start=original.indexOf(marker);
  const end=original.indexOf("<!-- /downloads -->");
  if(start<0 || end<start || original.indexOf("<!-- downloads -->")<start)
    throw Error("Missing download blocks in "+name);
  const blocks=original.slice(start,end).replace(/(<!-- stable-buttons -->\r?\n[^\n]+|<!-- downloads -->[\s\S]*$)/g,
    region=>region.replace(/\b\d+\.\d+\.\d+\b/g,version).replace(/\/v\d+\.\d+\.\d+\b/g,"/v"+version)
      .replaceAll("/releases/download/v"+version+"/","/releases/download/"+tag+"/")
      .replace(/--source-ref refs\/(?:tags\/v\d+\.\d+\.\d+|heads\/master --source-digest [a-f0-9]{40})/g,provenance)
      .replace(/^\$expected = [^\r\n]+/m,()=>checksum));
  const links=blocks.match(/https:\/\/github\.com\/kyomi-ml\/Silune\/releases\/download\/v[\d.]+\/[^"\s)]+/g) ?? [];
  if (!blocks.includes("("+base+msi+")") || !blocks.includes('href="'+base+msi+'"') ||
      !blocks.includes(checksum) || !blocks.includes(provenance) || links.some(url=>url!==base+msi))
    throw Error(name+" must link to the verified MSI only");
  const next=original.slice(0,start)+blocks+original.slice(end);
  if(checking && next!==original) throw Error(name+" needs node scripts/sync_downloads.mjs --write");
  if(next!==original) fs.writeFileSync(file,next);
  console.log(name+": "+version+" Windows downloads checked");
}
