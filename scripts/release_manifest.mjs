// Shared, dependency-free helpers for Pupue release manifests (schema 2).
// Used by package_release.mjs (payload stage) and finalize_release.mjs (final stage).
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

export const KEY_ID = 'pupue-release-1';
export const SCHEMA_VERSION = 2;
export const EXE = 'pupue.exe';
export const EXE_SHA = 'pupue.exe.sha256';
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
  const base = `pupue-${version}-windows-x64`;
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

// Assets embedded in the executable, all covered by the signed manifest.
export function buildInputs(root) {
  const assets = path.join(root, 'assets');
  for (const file of ['app.ico', 'default-config.json', 'firmware_update/manifest.json', 'firmware_update/leonardo.hex', 'firmware_update/THIRD-PARTY-NOTICES.txt']) {
    if (!fs.existsSync(path.join(assets, file))) throw new Error('missing embedded asset: assets/' + file);
  }
  return {
    'app.ico': sha256File(path.join(assets, 'app.ico')),
    'default-config.json': sha256File(path.join(assets, 'default-config.json')),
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
