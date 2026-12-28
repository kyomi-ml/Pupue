// After verifying the release and its publisher signatures, pipe the GitHub
// release API response here. This local command does not publish anything.
import { readFileSync, renameSync, writeFileSync } from "node:fs";
import { checkRecord, releaseFromGitHub } from "./release.mjs";

const [, , version, signature] = process.argv;
if (signature && signature !== "--authenticode")
  throw Error("Expected an optional --authenticode after the release version");
const data = JSON.parse(readFileSync(0, "utf8").replace(/^\uFEFF/, ""));
const release = releaseFromGitHub(data, version, signature === "--authenticode");
checkRecord(release, JSON.parse(readFileSync(new URL("../docs/releases/v" + version + "/pupue.release.json", import.meta.url), "utf8")));
const destination = new URL("release.json", import.meta.url);
const staged = new URL("release." + process.pid + ".tmp", import.meta.url);
writeFileSync(staged, JSON.stringify(release, null, 2) + "\n", { flag: "wx" });
renameSync(staged, destination);
console.log("Prepared Silune " + release.version + " site metadata");
