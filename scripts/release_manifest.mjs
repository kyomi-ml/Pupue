// Shared, dependency-free helpers for Silune release manifests (schema 3).
// Used by package_release.mjs (payload stage) and finalize_release.mjs (final stage).
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const KEY_ID = 'pupue-release-1';
export const SCHEMA_VERSION = 3;
export const EXE = 'Silune.exe';
export const EXE_SHA = EXE + '.sha256';
export const SBOM = 'pupue.sbom.json';

export function repoRoot(metaUrl) {
  return path.resolve(path.dirname(fileURLToPath(metaUrl)), '..');
}

// Version is owned by Cargo.toml; never hard-code it in the release scripts.
export function readPackageVersion(root) {
  const cargo = fs.readFileSync(path.join(root, 'Cargo.toml'), 'utf8');
  const packageSection = cargo.match(/^\s*\[package\]\s*$[\s\S]*?(?=^\s*\[)/m)?.[0] ?? cargo;
  const m = packageSection.match(/^\s*version\s*=\s*"([^"]+)"/m);
  if (!m || !/^\d+\.\d+\.\d+$/.test(m[1])) throw new Error('Cannot read an x.y.z version from the [package] section of Cargo.toml');
  return m[1];
}

export function artifactNames(version) {
  const base = `Silune-${version}-windows-x64`;
  return {
    exe: EXE,
    exeSha: EXE_SHA,
    sbom: SBOM,
    msi: `${base}.msi`,
    msiSha: `${base}.msi.sha256`,
    zip: `${base}.zip`,
    zipSha: `${base}.zip.sha256`,
  };
}

export function versionMetadata(root, version) {
  const parsed = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.exec(version);
  if (!parsed || Number(parsed[3]) > 65535) throw new Error('Invalid Studio version');
  const map = new Map(fs.readFileSync(path.join(root, 'packaging', 'version-map.txt'), 'utf8')
    .trim().split(/\r?\n/).map(line => line.split('=')));
  const line = map.get(parsed[1] + '.' + parsed[2]);
  if (!line) throw new Error('Unregistered Studio product line');
  return { windows_version: line + '.' + parsed[3], release_channel: parsed[1] === '0' ? 'preview' : 'stable' };
}

export function sha256File(file) {
  return crypto.createHash('sha256').update(fs.readFileSync(file)).digest('hex');
}

function pyString(value) {
  return JSON.stringify(value).replace(/[\u007f-\uffff]/g, (ch) => '\\u' + ch.charCodeAt(0).toString(16).padStart(4, '0'));
}

// Must match integrity::canonical_json in src/integrity.rs: sorted object keys,
// Python-style separators and ensure_ascii=True.
export function canonical(value) {
  if (value === null) return 'null';
  if (Array.isArray(value)) return '[' + value.map(canonical).join(', ') + ']';
  if (typeof value === 'object') {
    return '{' + Object.keys(value).sort().map((key) => pyString(key) + ': ' + canonical(value[key])).join(', ') + '}';
  }
  if (typeof value === 'string') return pyString(value);
  return JSON.stringify(value);
}

export function loadSigningKey(root) {
  const localAppData = process.env.LOCALAPPDATA || path.join(os.homedir(), 'AppData', 'Local');
  const keyFile = path.join(localAppData, 'Pupue', 'release-signing-key.hex');
  let seedHex = process.env.PUPUE_RELEASE_SIGNING_KEY;
  if (!seedHex) {
    if (process.env.GITHUB_ACTIONS === 'true') throw new Error('Release signing secret missing in GitHub Actions');
    if (!fs.existsSync(keyFile)) throw new Error('Signing seed is missing: set PUPUE_RELEASE_SIGNING_KEY or create ' + keyFile);
    seedHex = fs.readFileSync(keyFile, 'utf8');
  }
  seedHex = seedHex.trim();
  if (!/^[0-9a-f]{64}$/i.test(seedHex)) throw new Error('bad signing seed (expected 64 hex characters)');
  const seed = Buffer.from(seedHex, 'hex');
  // PKCS#8 prefix for a raw Ed25519 seed (RFC 8410).
  const pkcs8 = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), seed]);
  const privateKey = crypto.createPrivateKey({ key: pkcs8, format: 'der', type: 'pkcs8' });
  const publicRaw = crypto.createPublicKey(privateKey).export({ type: 'spki', format: 'der' }).subarray(-32).toString('hex');
  const source = fs.readFileSync(path.join(root, 'src', 'release.rs'), 'utf8');
  const m = source.match(/RELEASE_PUBLIC_KEY_HEX[\s\S]*?"([0-9a-f]{64})"/);
  if (!m || m[1] !== publicRaw) throw new Error('signing seed does not match the public key pinned in src/release.rs');
  return { privateKey, publicRaw, keyId: KEY_ID };
}

export function readDistribution(root) {
  const channel = fs.readFileSync(path.join(root, 'packaging', 'distribution.txt'), 'utf8').trim();
  if (!['desktop-only', 'bundled'].includes(channel)) throw new Error('Unexpected distribution channel');
  return channel;
}

// Inspect the exact binary that will be signed. A build flag or the size of
// the executable alone cannot show whether a particular resource is present.
export function assertDistributionBytes(root, exe, channel = readDistribution(root)) {
  const bytes = fs.readFileSync(exe);
  for (const name of ['leonardo.hex', 'avrdude.exe', 'avrdude.conf', 'manifest.json']) {
    const resource = fs.readFileSync(path.join(root, 'assets', 'firmware_update', name));
    if (!resource.length || bytes.includes(resource) !== (channel === 'bundled')) {
      throw new Error('Unexpected embedded resource state for ' + channel + ': ' + name);
    }
  }
}

// Check the exact component compiled by build_camera.ps1 before signing the
// outer application. The embedded installer is not a public release asset.
export function assertEmbeddedCamera(exe, camera) {
  if (!camera || !path.isAbsolute(camera) || path.basename(camera) !== 'SiluneCamera.msi')
    throw new Error('Run scripts/build_camera.ps1 in the release build step');
  const component = fs.readFileSync(camera);
  if (component.length < 32768 || component.length > 16 * 1024 * 1024 ||
      !component.subarray(0, 8).equals(Buffer.from('d0cf11e0a1b11ae1', 'hex')) ||
      !fs.readFileSync(exe).includes(component)) {
    throw new Error('Missing or inconsistent embedded camera installer');
  }
}

// Assets embedded in the executable, all covered by the signed manifest.
export function buildInputs(root, channel = readDistribution(root)) {
  const assets = path.join(root, 'assets');
  const inputs = {
    'app.ico': sha256File(path.join(assets, 'app.ico')),
    'default-config.json': sha256File(path.join(assets, 'default-config.json')),
  };
  if (channel === 'desktop-only') return inputs;
  return {
    ...inputs,
    'firmware-manifest.json': sha256File(path.join(assets, 'firmware_update/manifest.json')),
    'firmware-assets': sha256File(path.join(assets, 'firmware_update/leonardo.hex')),
    'THIRD-PARTY-NOTICES.txt': sha256File(path.join(assets, 'firmware_update/THIRD-PARTY-NOTICES.txt')),
  };
}

// A sidecar must be exactly '<sha256>  <artifact filename>'; fail before signing
// a manifest that would bless an inconsistent pair.
export function assertSidecar(artifactPath) {
  const name = path.basename(artifactPath);
  const sidecar = artifactPath + '.sha256';
  if (!fs.existsSync(sidecar)) throw new Error('missing checksum sidecar: ' + sidecar);
  const text = fs.readFileSync(sidecar, 'utf8');
  const m = text.trim().match(/^([0-9a-f]{64})  (.+)$/);
  if (!m) throw new Error('malformed checksum sidecar: ' + sidecar);
  if (m[2] !== name) throw new Error('checksum sidecar names ' + m[2] + ', expected ' + name);
  const actual = sha256File(artifactPath);
  if (m[1] !== actual) throw new Error('checksum sidecar does not match ' + name);
  return actual;
}

export function signManifest(root, manifest, key = loadSigningKey(root)) {
  const signature = crypto.sign(null, Buffer.from(canonical(manifest)), key.privateKey).toString('hex');
  return { ...manifest, signature: { scheme: 'ed25519', key_id: key.keyId, value: signature } };
}

export function writeManifest(dist, manifest) {
  const target = path.join(dist, 'pupue.release.json');
  fs.writeFileSync(target, JSON.stringify(manifest, null, 2) + '\n');
  return target;
}
