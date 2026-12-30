// Pin the upgrade fixture to the preceding authenticated Studio record, even
// if Pages has since changed the current download. No live "latest" lookup.
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { checkRecord } from "../site/release.mjs";
import { artifactNames, repoRoot, sha256File, versionMetadata } from "./release_manifest.mjs";

const root = repoRoot(import.meta.url);
const target = process.argv[2];
const build = (version) => {
  const [a, b, c] = versionMetadata(root, version).windows_version.split(".").map(Number);
  return ((a * 256) + b) * 65536 + c;
};
const folder = join(root, "docs", "releases");
const targetBuild = build(target);
const versions = readdirSync(folder, { withFileTypes: true })
  .filter(entry => entry.isDirectory() && /^v(?:0\.[89]|1\.0)\.\d+$/.test(entry.name))
  .map(entry => entry.name.slice(1))
  .filter(version => build(version) < targetBuild)
  .sort((a, b) => build(b) - build(a));
const version = versions[0];
if (version) {
  const { release_channel: channel, windows_version: windowsVersion } = versionMetadata(root, version);
  const record = join(folder, "v" + version);
  const manifest = JSON.parse(readFileSync(join(record, "pupue.release.json"), "utf8"));
  const names = artifactNames(version);
  const exe = manifest.files[names.exe];
  const msi = manifest.files[names.msi];
  checkRecord({ version, channel, windowsVersion, files: { msi: { name: names.msi, sha256: msi } } }, manifest);
  if (!/^[a-f0-9]{64}$/.test(exe)) throw Error("Missing signed executable hash");
  for (const name of [names.msiSha, names.sbom]) {
    if (sha256File(join(record, name)) !== manifest.files[name])
      throw Error("Incorrect signed release record for " + version + ": " + name);
  }
  if (readFileSync(join(record, names.msiSha), "utf8").trim() !== msi + "  " + names.msi)
    throw Error("The recorded checksum does not match the previous installer");
  console.log(JSON.stringify({ version, msi, exe }));
} else if (target !== "0.8.0") {
  throw Error("No earlier Studio release record for the upgrade test");
} else {
  console.log("null");
}
