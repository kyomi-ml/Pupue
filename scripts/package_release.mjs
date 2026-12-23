// Assemble the single portable exe and sign pupue.release.json with the pinned Ed25519 key.
// The default profile and firmware bundle are embedded into the exe from assets/.
// Usage: node scripts/package_release.mjs
// The private seed is read from PUPUE_RELEASE_SIGNING_KEY (64 hex chars) or
// %LOCALAPPDATA%\\Pupue\\release-signing-key.hex; it is never written to the repo.
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const root = process.cwd();
const dist = path.join(root, 'dist');
const release = path.join(root, 'target', 'release');
const assets = path.join(root, 'assets');
const keyId = 'pupue-release-1';
const seedHex = (process.env.PUPUE_RELEASE_SIGNING_KEY || fs.readFileSync(path.join(os.homedir(), 'AppData', 'Local', 'Pupue', 'release-signing-key.hex'), 'utf8')).trim();
if (!/^[0-9a-f]{64}$/i.test(seedHex)) throw new Error('bad signing seed');
const seed = Buffer.from(seedHex, 'hex');
// PKCS#8 prefix for a raw Ed25519 seed (RFC 8410).
const pkcs8 = Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), seed]);
const privateKey = crypto.createPrivateKey({ key: pkcs8, format: 'der', type: 'pkcs8' });
const publicRaw = crypto.createPublicKey(privateKey).export({ type: 'spki', format: 'der' }).subarray(-32).toString('hex');
const source = fs.readFileSync(path.join(root, 'src', 'release.rs'), 'utf8');
const m = source.match(/RELEASE_PUBLIC_KEY_HEX[\s\S]*?"([0-9a-f]{64})"/);
if (!m || m[1] !== publicRaw) throw new Error('signing seed does not match the public key pinned in src/release.rs');

const sha = (p) => crypto.createHash('sha256').update(fs.readFileSync(p)).digest('hex');
function canonical(v) {
  if (v === null) return 'null';
  if (Array.isArray(v)) return '[' + v.map(canonical).join(', ') + ']';
  if (typeof v === 'object') return '{' + Object.keys(v).sort().map(k => JSON.stringify(k) + ': ' + canonical(v[k])).join(', ') + '}';
  return JSON.stringify(v);
}

for (const f of ['app.ico', 'default-config.json', 'firmware_update/manifest.json', 'firmware_update/avrdude.exe', 'firmware_update/avrdude.conf', 'firmware_update/leonardo.hex', 'firmware_update/LICENSE.avrdude.txt', 'firmware_update/THIRD-PARTY-NOTICES.txt']) {
  if (!fs.existsSync(path.join(assets, f))) throw new Error('missing embedded asset: assets/' + f);
}
if (!fs.existsSync(path.join(release, 'pupue.exe'))) throw new Error('missing target/release/pupue.exe; run cargo build --release first');

// One portable executable only: metadata stays in dist, no second exe, no sidecar folders.
fs.mkdirSync(dist, { recursive: true });
for (const stale of ['pupue-tray.exe', 'pupue-tray.exe.sha256', 'config.json', 'firmware_update_notices.txt']) fs.rmSync(path.join(dist, stale), { force: true });
fs.rmSync(path.join(dist, 'firmware_update'), { recursive: true, force: true });
for (const stale of fs.readdirSync(dist)) {
  if (stale.endsWith('.exe') && stale !== 'pupue.exe') fs.rmSync(path.join(dist, stale), { force: true });
}
fs.copyFileSync(path.join(release, 'pupue.exe'), path.join(dist, 'pupue.exe'));
const exeSha = sha(path.join(dist, 'pupue.exe'));
fs.writeFileSync(path.join(dist, 'pupue.exe.sha256'), exeSha + '  pupue.exe\n');

// Minimal CycloneDX SBOM from the locked crate graph (no external tools).
const lock = fs.readFileSync(path.join(root, 'Cargo.lock'), 'utf8');
const components = [];
for (const block of lock.split('[[package]]').slice(1)) {
  const name = block.match(/^name = "([^"]+)"/m)?.[1];
  const version = block.match(/^version = "([^"]+)"/m)?.[1];
  if (!name || !version || name === 'pupue') continue;
  const checksum = block.match(/^checksum = "([0-9a-f]{64})"/m)?.[1];
  const c = { type: 'library', name, version };
  if (checksum) c.hashes = [{ alg: 'SHA-256', content: checksum }];
  components.push(c);
}
components.sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version));
const sbom = { bomFormat: 'CycloneDX', specVersion: '1.5', version: 1, metadata: { component: { type: 'application', name: 'Pupue', version: '4.0.0' } }, components };
fs.writeFileSync(path.join(dist, 'pupue.sbom.json'), JSON.stringify(sbom, null, 2) + '\n');

const files = {
  'pupue.exe': exeSha,
  'pupue.exe.sha256': sha(path.join(dist, 'pupue.exe.sha256')),
};
const buildInputs = {
  'pupue.sbom.json': sha(path.join(dist, 'pupue.sbom.json')),
  'app.ico': sha(path.join(assets, 'app.ico')),
  'default-config.json': sha(path.join(assets, 'default-config.json')),
  'firmware-manifest.json': sha(path.join(assets, 'firmware_update/manifest.json')),
  'firmware-assets': sha(path.join(assets, 'firmware_update/leonardo.hex')),
  'THIRD-PARTY-NOTICES.txt': sha(path.join(assets, 'firmware_update/THIRD-PARTY-NOTICES.txt')),
};
const manifest = { schema_version: 1, product: 'Pupue', platform: 'windows-x64', version: '4.0.0', variant: 'pupue', files, build_inputs: buildInputs };
const signature = crypto.sign(null, Buffer.from(canonical(manifest)), privateKey).toString('hex');
manifest.signature = { scheme: 'ed25519', key_id: keyId, value: signature };
fs.writeFileSync(path.join(dist, 'pupue.release.json'), JSON.stringify(manifest, null, 2) + '\n');
console.log(JSON.stringify({ exeSha, keyId, publicKey: publicRaw, distFiles: fs.readdirSync(dist) }, null, 2));
