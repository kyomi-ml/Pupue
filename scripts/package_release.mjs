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
  EXE, EXE_SHA, SBOM, SCHEMA_VERSION, versionMetadata, artifactNames, assertSidecar, buildInputs,
  assertDistributionBytes, assertEmbeddedCamera, loadSigningKey, readDistribution, readPackageVersion, repoRoot, sha256File, signManifest, writeManifest,
} from './release_manifest.mjs';

const root = repoRoot(import.meta.url);
const dist = path.join(root, 'dist');
const release = path.join(root, 'target', 'release');
const version = readPackageVersion(root);
const names = artifactNames(version);
const distribution = readDistribution(root);
if (!fs.existsSync(path.join(release, 'pupue.exe'))) throw new Error('missing target/release/pupue.exe; run cargo build --release first');
assertDistributionBytes(root, path.join(release, 'pupue.exe'), distribution);
assertEmbeddedCamera(path.join(release, 'pupue.exe'), process.env.SILUNE_CAMERA_MSI);
const key = loadSigningKey(root);

// Only write the current release. Preserve older builds, profiles and
// firmware directories if the chosen checkout was previously used for QA.
fs.mkdirSync(dist, { recursive: true });
const legacy = new Set(['pupue.exe', 'pupue.exe.sha256', 'pupue-tray.exe', 'pupue-tray.exe.sha256',
  'config.json', 'firmware_update_notices.txt', 'firmware_update']);
for (const stale of fs.readdirSync(dist)) {
  if (legacy.has(stale.toLowerCase()) || /^(?:pupue|Silune)-.*-windows-x64\.(?:msi|zip)(?:\.sha256)?$/i.test(stale)) {
    throw new Error('Use a clean checkout for release packaging. Preserving dist/' + stale);
  }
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
const properties = [{ name: 'silune:distribution', value: distribution }];
const sbom = { bomFormat: 'CycloneDX', specVersion: '1.5', version: 1, metadata: { component: { type: 'application', name: 'Silune', version, properties } }, components };
fs.writeFileSync(path.join(dist, SBOM), JSON.stringify(sbom, null, 2) + '\n');

// Payload-stage manifest: covers everything that exists before MSI/ZIP build.
// It is what gets embedded in the MSI and ZIP. finalize_release.mjs adds the
// container hashes to the final dist/pupue.release.json after they are built.
const files = {};
for (const name of [EXE, EXE_SHA, SBOM]) files[name] = sha256File(path.join(dist, name));
const manifest = { schema_version: SCHEMA_VERSION, product: 'Pupue', platform: 'windows-x64', version, ...versionMetadata(root, version), variant: 'pupue', files, build_inputs: buildInputs(root, distribution) };
const signed = signManifest(root, manifest, key);
writeManifest(dist, signed);
console.log(JSON.stringify({ stage: 'payload', version, exeSha, keyId: key.keyId, publicKey: key.publicRaw, manifestFiles: Object.keys(files), distFiles: fs.readdirSync(dist), msiName: names.msi, zipName: names.zip }, null, 2));
