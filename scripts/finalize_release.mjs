// Finalize the signed release manifest after MSI and ZIP exist.
// Covers: Silune.exe, Silune.exe.sha256, MSI, MSI.sha256, ZIP, ZIP.sha256, SBOM.
// The manifest embedded in the MSI/ZIP is the signed payload-stage manifest
// written by package_release.mjs; a container cannot carry the hash of itself.
// Usage: node scripts/finalize_release.mjs  (run after MSI signing/re-hash and ZIP)
import fs from 'node:fs';
import path from 'node:path';

import {
  SCHEMA_VERSION, versionMetadata, artifactNames, assertSidecar, buildInputs, loadSigningKey,
  assertDistributionBytes, canonical, readDistribution, readPackageVersion, repoRoot, sha256File, signManifest, writeManifest,
} from './release_manifest.mjs';

const root = repoRoot(import.meta.url);
const dist = path.join(root, 'dist');
const version = readPackageVersion(root);
const distribution = readDistribution(root);
const names = artifactNames(version);
const ordered = [names.exe, names.exeSha, names.msi, names.msiSha, names.zip, names.zipSha, names.sbom];

for (const name of ordered) {
  if (!fs.existsSync(path.join(dist, name))) throw new Error('missing release artifact in dist: ' + name + ' (build MSI, sign/re-hash it, then build ZIP first)');
}
const expected = new Set(ordered);
for (const name of fs.readdirSync(dist)) {
  if (/^(?:pupue|Silune)-.*-windows-x64\.(?:msi|zip)(?:\.sha256)?$/.test(name) && !expected.has(name)) {
    throw new Error('unexpected release container in dist: ' + name + '; prepare with scripts/package_release.mjs first');
  }
}

// Never sign sidecars that disagree with the bytes that will be published.
for (const name of [names.exe, names.msi, names.zip]) assertSidecar(path.join(dist, name));

assertDistributionBytes(root, path.join(dist, names.exe), distribution);
const sbom = JSON.parse(fs.readFileSync(path.join(dist, names.sbom), 'utf8')).metadata.component;
const channels = sbom.properties.filter(({name}) => name === 'silune:distribution');
if (sbom.version !== version || channels.length !== 1 || channels[0].value !== distribution) {
  throw new Error('SBOM version or distribution changed between packaging stages');
}
const key = loadSigningKey(root);
const files = {};
for (const name of ordered) files[name] = sha256File(path.join(dist, name));
const manifest = { schema_version: SCHEMA_VERSION, product: 'Pupue', platform: 'windows-x64', version, ...versionMetadata(root, version), variant: 'pupue', files, build_inputs: buildInputs(root, distribution) };
const payload = JSON.parse(fs.readFileSync(path.join(dist, 'pupue.release.json'), 'utf8'));
const embedded = Object.fromEntries([names.exe, names.exeSha, names.sbom].map(name => [name, files[name]]));
if (canonical(payload) !== canonical(signManifest(root, { ...manifest, files: embedded }, key))) {
  throw new Error('The signed payload changed after packaging. Rebuild both containers.');
}
const signed = signManifest(root, manifest, key);
writeManifest(dist, signed);
console.log(JSON.stringify({ stage: 'final', version, keyId: key.keyId, publicKey: key.publicRaw, manifestFiles: ordered, files, manifest: path.join(dist, 'pupue.release.json') }, null, 2));
