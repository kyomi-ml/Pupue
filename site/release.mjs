import { repo } from "./catalog.mjs";

export function releaseFromGitHub(data, version, authenticode = false) {
  const tag = "v" + version;
  const publishedAt = data.published_at;
  if (!/^\d+\.\d+\.\d+$/.test(version) || data.tag_name !== tag ||
      typeof publishedAt !== "string" || !/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/.test(publishedAt) ||
      !Number.isFinite(Date.parse(publishedAt)) ||
      data.html_url !== repo + "/releases/tag/" + tag ||
      data.draft !== false || data.prerelease !== false || !Array.isArray(data.assets))
    throw Error("Expected the public Silune release " + tag);

  const name = "Silune-" + version + "-windows-x64.msi";
  const url = repo + "/releases/download/" + tag + "/" + name;
  const [item] = data.assets;
  if (data.assets.length !== 1 || item?.name !== name || item.state !== "uploaded" ||
      item.browser_download_url !== url || !Number.isSafeInteger(item.size) || item.size <= 0 ||
      typeof item.digest !== "string" || !/^sha256:[a-f0-9]{64}$/.test(item.digest))
    throw Error("Expected a single uploaded release asset with a SHA-256 digest: " + name);
  const msi = { name, size: item.size, sha256: item.digest.slice(7) };
  return { version, publishedAt, authenticode, files: { msi } };
}
