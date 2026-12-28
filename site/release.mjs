import { repo } from "./catalog.mjs";
import { createPublicKey, verify } from "node:crypto";
import { readFileSync } from "node:fs";
import { canonical, KEY_ID, repoRoot, SCHEMA_VERSION, versionMetadata } from "../scripts/release_manifest.mjs";

const root = repoRoot(import.meta.url);

export function releaseFromGitHub(data, version, authenticode = false) {
  const tag = "v" + version;
  const { release_channel: channel, windows_version: windowsVersion } = versionMetadata(root, version);
  const publishedAt = data.published_at;
  if (!/^\d+\.\d+\.\d+$/.test(version) || data.tag_name !== tag ||
      typeof publishedAt !== "string" || !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/.test(publishedAt) ||
      !Number.isFinite(Date.parse(publishedAt)) ||
      data.html_url !== repo + "/releases/tag/" + tag ||
      data.draft !== false || data.prerelease !== (channel === "preview") || !Array.isArray(data.assets))
    throw Error("Expected the public Silune release " + tag);

  const name = "Silune-" + version + "-windows-x64.msi";
  const url = repo + "/releases/download/" + tag + "/" + name;
  const [item] = data.assets;
  if (data.assets.length !== 1 || item?.name !== name || item.state !== "uploaded" ||
      item.browser_download_url !== url || !Number.isSafeInteger(item.size) || item.size <= 0 ||
      typeof item.digest !== "string" || !/^sha256:[a-f0-9]{64}$/.test(item.digest))
    throw Error("Expected a single uploaded release asset with a SHA-256 digest: " + name);
  const msi = { name, size: item.size, sha256: item.digest.slice(7) };
  return { version, channel, windowsVersion, publishedAt, authenticode, files: { msi } };
}

// Keep the command that prepares Pages independent of any signing credentials.
export function checkRecord(release, record) {
  const { signature, ...payload } = record;
  const { version, files: { msi } } = release;
  const archived = release.archiveTag === "v0.7.3" && version === "7.1.0";
  if (payload.version !== version || payload.product !== "Pupue" ||
      payload.platform !== "windows-x64" || payload.variant !== "pupue" ||
      payload.schema_version !== (archived ? 2 : SCHEMA_VERSION) ||
      payload.files?.[msi.name] !== msi.sha256 || !/^[a-f0-9]{64}$/.test(msi.sha256) ||
      signature?.scheme !== "ed25519" || signature.key_id !== KEY_ID || !/^[a-f0-9]{128}$/.test(signature.value))
    throw Error("The release record does not describe this download");
  if (!archived) {
    const meta = versionMetadata(root, version);
    if (release.channel !== meta.release_channel || release.windowsVersion !== meta.windows_version ||
        payload.release_channel !== release.channel || payload.windows_version !== release.windowsVersion)
      throw Error("Release channel or Windows version mismatch");
  }
  const source = readFileSync(new URL("../src/release.rs", import.meta.url), "utf8");
  const pin = source.match(/RELEASE_PUBLIC_KEY_HEX[\s\S]*?"([0-9a-f]{64})"/)?.[1];
  if (!pin) throw Error("Missing public release key");
  const key = createPublicKey({ format: "der", type: "spki",
    key: Buffer.from("302a300506032b6570032100" + pin, "hex") });
  if (!verify(null, Buffer.from(canonical(payload)), key, Buffer.from(signature.value, "hex")))
    throw Error("Invalid release signature");
}
