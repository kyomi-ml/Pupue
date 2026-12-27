// Prepare the portable payload: copy target/release/pupue.exe to dist, write its
// sidecar and the CycloneDX SBOM, and sign the payload-stage manifest.
// finalize_release.mjs later replaces dist/pupue.release.json with the final
// manifest that also covers the MSI/ZIP containers built from this payload.
// Usage: node scripts/package_release.mjs
// The private seed is read from PUPUE_RELEASE_SIGNING_KEY (64 hex chars) or
// %LOCALAPPDATA%\Pupue\release-signing-key.hex; it is never written to the repo.
import fs from 'node:fs';
import path from 'node:path';

import {
  EXE, EXE_SHA, SBOM, SCHEMA_VERSION, artifactNames, assertSidecar, buildInputs,
  loadSigningKey, readPackageVersion, repoRoot, sha256File, signManifest, writeManifest,
} from './release_manifest.mjs';

const root = repoRoot(import.meta.url);
const dist = path.join(root, 'dist');
const release = path.join(root, 'target', 'release');
const assets = path.join(root, 'assets');
const version = readPackageVersion(root);
const names = artifactNames(version);
const key = loadSigningKey(root);

for (const f of ['app.ico', 'default-config.json', 'firmware_update/manifest.json', 'firmware_update/avrdude.exe', 'firmware_update/avrdude.conf', 'firmware_update/leonardo.hex', 'firmware_update/LICENSE.avrdude.txt', 'firmware_update/THIRD-PARTY-NOTICES.txt']) {
  if (!fs.existsSync(path.join(assets, f))) throw new Error('missing embedded asset: assets/' + f);
}
if (!fs.existsSync(path.join(release, 'pupue.exe'))) throw new Error('missing target/release/pupue.exe; run cargo build --release first');

// One portable executable only: metadata stays in dist, no second exe, no sidecar folders.
fs.mkdirSync(dist, { recursive: true });
for (const stale of ['pupue-tray.exe', 'pupue-tray.exe.sha256', 'config.json', 'firmware_update_notices.txt']) fs.rmSync(path.join(dist, stale), { force: true });
fs.rmSync(path.join(dist, 'firmware_update'), { recursive: true, force: true });
for (const stale of fs.readdirSync(dist)) {
  if (stale === 'pupue.exe' || stale === 'pupue.exe.sha256') fs.rmSync(path.join(dist, stale), { force: true });
  // Containers are rebuilt from scratch after signing; never let a stale one be finalized.
  if (/^(?:pupue|Silune)-.*-windows-x64\.(?:msi|zip)(?:\.sha256)?$/.test(stale)) fs.rmSync(path.join(dist, stale), { force: true });
}
fs.copyFileSync(path.join(release, "pupue.exe"), path.join(dist, EXE));
const exeSha = sha256File(path.join(dist, EXE));
fs.writeFileSync(path.join(dist, EXE_SHA), exeSha + '  ' + EXE + '\n');
assertSidecar(path.join(dist, EXE));

// Minimal CycloneDX SBOM from the locked crate graph (no external tools).
const lock = fs.readFileSync(path.join(root, 'Cargo.lock'), 'utf8');
const components = [];
for (const block of lock.split('[[package]]').slice(1)) {
  const name = block.match(/^name = "([^"]+)"/m)?.[1];
  const componentVersion = block.match(/^version = "([^"]+)"/m)?.[1];
  if (!name || !componentVersion || name === 'pupue') continue;
  const checksum = block.match(/^checksum = "([0-9a-f]{64})"/m)?.[1];
  const c = { type: 'library', name, version: componentVersion };
  if (checksum) c.hashes = [{ alg: 'SHA-256', content: checksum }];
  components.push(c);
}
components.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
const sbom = { bomFormat: 'CycloneDX', specVersion: '1.5', version: 1, metadata: { component: { type: 'application', name: 'Silune', version } }, components };
fs.writeFileSync(path.join(dist, SBOM), JSON.stringify(sbom, null, 2) + '\n');

// Payload-stage manifest: covers everything that exists before MSI/ZIP build.
// It is what gets embedded in the MSI and ZIP. finalize_release.mjs adds the
// container hashes to the final dist/pupue.release.json after they are built.
const files = {};
for (const name of [EXE, EXE_SHA, SBOM]) files[name] = sha256File(path.join(dist, name));
const manifest = { schema_version: SCHEMA_VERSION, product: 'Pupue', platform: 'windows-x64', version, variant: 'pupue', files, build_inputs: buildInputs(root) };
const signed = signManifest(root, manifest, key);
writeManifest(dist, signed);
console.log(JSON.stringify({ stage: 'payload', version, exeSha, keyId: key.keyId, publicKey: key.publicRaw, manifestFiles: Object.keys(files), distFiles: fs.readdirSync(dist), msiName: names.msi, zipName: names.zip }, null, 2));
