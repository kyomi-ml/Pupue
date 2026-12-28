import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { artifactNames, assertDistributionBytes, canonical, readDistribution, readPackageVersion, repoRoot, sha256File, versionMetadata } from './release_manifest.mjs';

test('Windows upgrades advance across Preview and Stable', () => {
  const root = repoRoot(import.meta.url);
  for (const [product, windows] of [['0.8.0','8.0.0'],['0.9.9','8.1.9'],['1.0.0','8.2.0'],['1.0.1','8.2.1']]) {
    assert.deepEqual(versionMetadata(root, product), { windows_version: windows,
      release_channel: product.startsWith('0.') ? 'preview' : 'stable' });
  }
  for (const bad of ['7.1.0', '0.7.3', '0.8.00', '0.8.65536', '1.0.0-rc']) {
    assert.throws(() => versionMetadata(root, bad));
  }
});

test('Separate bundled and desktop-only EXEs, signed inputs, SBOM, sidecars and both Ed25519 stages', t => {
  const project = repoRoot(import.meta.url);
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'silune-manifest-'));
  t.after(() => {
    assert.equal(path.dirname(root), path.resolve(os.tmpdir()));
    assert.match(path.basename(root), /^silune-manifest-[a-zA-Z0-9]+$/);
    fs.rmSync(root, { recursive: true, force: true });
  });
  const file = name => path.join(root, name);
  const write = (name, data) => {
    fs.mkdirSync(path.dirname(file(name)), { recursive: true });
    fs.writeFileSync(file(name), data);
  };
  for (const name of ['Cargo.toml', 'Cargo.lock', 'packaging/version-map.txt', 'scripts/release_manifest.mjs', 'scripts/package_release.mjs', 'scripts/finalize_release.mjs']) {
    write(name, fs.readFileSync(path.join(project, name)));
  }
  const version = readPackageVersion(root);
  const names = artifactNames(version);
  const resources = ['leonardo.hex', 'avrdude.conf', 'avrdude.exe', 'manifest.json', 'THIRD-PARTY-NOTICES.txt'];
  for (const name of resources) write('assets/firmware_update/' + name, 'fixture-' + name);
  for (const name of ['app.ico', 'default-config.json']) write('assets/' + name, 'fixture-' + name);
  const { privateKey, publicKey } = crypto.generateKeyPairSync('ed25519');
  const key = privateKey.export({ type: 'pkcs8', format: 'der' }).subarray(-32).toString('hex');
  const pub = publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('hex');
  write('src/release.rs', 'const RELEASE_PUBLIC_KEY_HEX: &str = "' + pub + '";');
  const execute = name => execFileSync(process.execPath, [file('scripts/' + name + '.mjs')], {
    cwd: root, windowsHide: true, stdio: 'pipe', env: { LOCALAPPDATA: root, PUPUE_RELEASE_SIGNING_KEY: key },
  });
  const read = name => JSON.parse(fs.readFileSync(file('dist/' + name), 'utf8'));
  function verify(count, desktop) {
    const { signature, ...manifest } = read('pupue.release.json');
    assert.ok(crypto.verify(null, Buffer.from(canonical(manifest)), publicKey, Buffer.from(signature.value, 'hex')));
    assert.equal(manifest.version, version);
    assert.equal(manifest.schema_version, 3);
    const meta = versionMetadata(root, version);
    assert.equal(manifest.windows_version, meta.windows_version);
    assert.equal(manifest.release_channel, meta.release_channel);
    assert.equal(Object.keys(manifest.files).length, count);
    assert.equal(Object.hasOwn(manifest.build_inputs, 'firmware-assets'), !desktop);
    for (const [name, hash] of Object.entries(manifest.files)) assert.equal(hash, sha256File(file('dist/' + name)));
  }
  write('packaging/distribution.txt', 'typo');
  assert.throws(() => readDistribution(root));
  for (const channel of ['bundled', 'desktop-only']) {
    write('packaging/distribution.txt', channel);
    const desktop = channel === 'desktop-only';
    const executable = 'target/release/pupue.exe';
    const bundled = resources.map(name => 'fixture-' + name).join('\n');
    write(executable, desktop ? bundled : 'desktop');
    assert.throws(() => assertDistributionBytes(root, file(executable)), /resource state/);
    write(executable, desktop ? 'desktop' : bundled);
    write('dist/config.json', 'synthetic');
    assert.throws(() => execute('package_release'), /Preserving dist\/config.json/);
    assert.equal(fs.readFileSync(file('dist/config.json'), 'utf8'), 'synthetic');
    fs.unlinkSync(file('dist/config.json'));
    execute('package_release');
    verify(3, desktop);
    assert.equal(read(names.sbom).metadata.component.properties[0].value, channel);
    for (const name of [names.msi, names.zip]) {
      write('dist/' + name, 'container-' + name);
      write('dist/' + name + '.sha256', sha256File(file('dist/' + name)) + '  ' + name + '\n');
    }
    const saved = read('pupue.release.json');
    write('dist/pupue.release.json', JSON.stringify({ ...saved, version: '0.0.0' }));
    assert.throws(() => execute('finalize_release'), /signed payload changed/);
    write('dist/pupue.release.json', JSON.stringify(saved));
    execute('finalize_release');
    verify(7, desktop);
    assert.throws(() => execute('package_release'), /Use a clean checkout/);
    for (const name of [names.msi, names.msiSha, names.zip, names.zipSha]) fs.unlinkSync(file('dist/' + name));
  }
});
