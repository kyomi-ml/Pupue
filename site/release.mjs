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

  const files = {};
  for (const ext of ["msi", "zip", "exe"]) {
    const name = ext === "exe" ? "Silune.exe" : "Silune-" + version + "-windows-x64." + ext;
    const url = repo + "/releases/download/" + tag + "/" + name;
    const assets = data.assets.filter((item) => item.name === name);
    const item = assets[0];
    if (assets.length !== 1 || item.state !== "uploaded" || item.browser_download_url !== url ||
        !Number.isSafeInteger(item.size) || item.size <= 0 ||
        !/^sha256:[a-f0-9]{64}$/.test(item.digest) ||
        !data.assets.some((x) => x.name === name + ".sha256" && x.state === "uploaded" &&
          x.browser_download_url === url + ".sha256" && x.size > 0))
      throw Error("Missing or incomplete release artifact " + name);
    files[ext] = { name, size: item.size, sha256: item.digest.slice(7) };
  }
  return { version, publishedAt, authenticode, files };
}
