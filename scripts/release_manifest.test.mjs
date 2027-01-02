import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { artifactNames, assertDistributionBytes, assertEmbeddedCamera, canonical, readDistribution, readPackageVersion, repoRoot, sha256File, versionMetadata } from './release_manifest.mjs';

test('Windows upgrades advance across Preview and Stable', () => {
  const root = repoRoot(import.meta.url);
  for (const [product, windows] of [['0.8.0','8.0.0'],['0.8.6','8.0.6'],['0.9.9','8.1.9'],['1.0.0','8.2.0'],['1.0.1','8.2.1'],['1.0.2','8.2.2'],['1.0.3','8.2.3'],['1.0.4','8.2.4'],['1.0.5','8.2.5']]) {
    assert.deepEqual(versionMetadata(root, product), { windows_version: windows,
      release_channel: product.startsWith('0.') ? 'preview' : 'stable' });
  }
  for (const bad of ['7.1.0', '0.7.3', '0.8.00', '0.8.65536', '1.0.0-rc']) {
    assert.throws(() => versionMetadata(root, bad));
  }
});

test('The first stable upgrade uses the signed 0.8.6 MSI and EXE, independent of Pages', () => {
  const project = repoRoot(import.meta.url);
  const previous = JSON.parse(execFileSync(process.execPath, ['scripts/previous_studio.mjs', '1.0.0'], {
    cwd: project, windowsHide: true, encoding: 'utf8',
  }));
  assert.deepEqual(previous, {
    version: '0.8.6',
    msi: '4220845c35c1dac4bcc572f983af4ca90907b7fcda8e2a87796dc397efc53850',
    exe: 'eb320a6015354a6caeee768f0a0fa2d8afa94678f89539ebf6ce4779e8ebc1b3',
  });
});

test('Silune 1.0.1 upgrades the exact stable 1.0.0 artifact', () => {
  const prior = JSON.parse(execFileSync(process.execPath, ['scripts/previous_studio.mjs', '1.0.1'], {
    cwd: repoRoot(import.meta.url), windowsHide: true, encoding: 'utf8',
  }));
  assert.deepEqual(prior, {
    version: '1.0.0',
    msi: '8638e01a74807b757bdc5111540419ff9283d6a4571606e9d4d2eeb4c50dd530',
    exe: 'e290488b7765a846948452bd9f9b13b8cc4f2e2b47ee67e245462e0124fd38c4',
  });
});

test('Silune 1.0.2 upgrades the exact stable 1.0.1 artifact', () => {
  const prior = JSON.parse(execFileSync(process.execPath, ['scripts/previous_studio.mjs', '1.0.2'], {
    cwd: repoRoot(import.meta.url), windowsHide: true, encoding: 'utf8',
  }));
  assert.deepEqual(prior, {
    version: '1.0.1',
    msi: 'b1c39a782cd43bed907cc32ab2956294281d157dd42867eb58a5f64cb7cba4b4',
    exe: '5b56569c8f68a448326510babd53845096470d98f047a7e91bc2929f73fd257d',
  });
});

test('Silune 1.0.3 upgrades the exact stable 1.0.2 artifact', () => {
  const prior = JSON.parse(execFileSync(process.execPath, ['scripts/previous_studio.mjs', '1.0.3'], {
    cwd: repoRoot(import.meta.url), windowsHide: true, encoding: 'utf8',
  }));
  assert.deepEqual(prior, {
    version: '1.0.2',
    msi: 'acb7f55e5cbeca392644bca8412d700093b3470be6f784344d16f041bc19933a',
    exe: '7d45468a4ebc1dd0abd7fadbf5eb443f891b8cb56353b43d45b841b1ff198afd',
  });
});

test('Silune 1.0.4 upgrades the exact stable 1.0.3 artifact', () => {
  const prior = JSON.parse(execFileSync(process.execPath, ['scripts/previous_studio.mjs', '1.0.4'], {
    cwd: repoRoot(import.meta.url), windowsHide: true, encoding: 'utf8',
  }));
  assert.deepEqual(prior, {
    version: '1.0.3',
    msi: '148e4c8f4d249ecfd7535b6493234c5f7e8b6883160485ad570720e81d367b96',
    exe: '5b0074a85ff54f33b10535f1728e928df14c65f7b81ce504128f79fbfc492991',
  });
});

test('Silune 1.0.5 upgrades the exact stable 1.0.4 artifact', () => {
  const prior = JSON.parse(execFileSync(process.execPath, ['scripts/previous_studio.mjs', '1.0.5'], {
    cwd: repoRoot(import.meta.url), windowsHide: true, encoding: 'utf8',
  }));
  assert.deepEqual(prior, {
    version: '1.0.4',
    msi: '6439a4a3f9f3e42cb28933cb8f282cd76b8afd59c7a15bf25eecb78c0602f950',
    exe: 'f92134f78e1a4909fd90ec2a548fa317ca9aefb7e65d70fdafc22ecc2fc6ad99',
  });
});

test('A tagged installer replaces the previous manual workflow pin in both guides', t => {
  const project = repoRoot(import.meta.url);
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'silune-guides-'));
  t.after(() => {
    assert.equal(path.dirname(root), path.resolve(os.tmpdir()));
    assert.match(path.basename(root), /^silune-guides-[a-zA-Z0-9]+$/);
    fs.rmSync(root, { recursive: true, force: true });
  });
  for (const dir of ['scripts', 'site']) fs.mkdirSync(path.join(root, dir));
  for (const file of ['Cargo.toml', 'scripts/sync_downloads.mjs', 'site/catalog.mjs', 'site/release.json']) {
    fs.copyFileSync(path.join(project, file), path.join(root, file));
  }
  const guides = ['README.md', 'README.en.md'];
  for (const name of guides) {
    const guide = fs.readFileSync(path.join(project, name), 'utf8');
    fs.writeFileSync(path.join(root, name), guide.replace(/--source-ref refs\/tags\/v[\d.]+/g,
      '--source-ref refs/heads/master --source-digest ' + 'a'.repeat(40)));
  }
  const version = readPackageVersion(root);
  const msi = artifactNames(version).msi;
  execFileSync(process.execPath, ['scripts/sync_downloads.mjs', '--package'], {
    cwd: root, windowsHide: true, env: { RELEASE_TAG: 'v' + version },
  });
  for (const name of guides) {
    const guide = fs.readFileSync(path.join(root, name), 'utf8');
    assert.ok(guide.includes('/releases/download/v' + version + '/' + msi));
    assert.ok(guide.includes('--source-ref refs/tags/v' + version));
    assert.ok(!guide.includes('--source-ref refs/heads/master'));
    assert.ok(guide.includes('api.github.com/repos/kyomi-ml/Silune/releases/tags/v' + version));
  }
});

test('All registry packages have a matching notice and license text', () => {
  const project = repoRoot(import.meta.url);
  const lock = fs.readFileSync(path.join(project, 'Cargo.lock'), 'utf8');
  const notices = fs.readFileSync(path.join(project, 'THIRD_PARTY_NOTICES.md'), 'utf8');
  const registry = lock.split('[[package]]').slice(1)
    .filter(block => /^source = "registry\+/m.test(block))
    .map(block => block.match(/^name = "([^"]+)"/m)[1] + ' ' + block.match(/^version = "([^"]+)"/m)[1]);
  const table = [...notices.matchAll(/^\| `([^`]+)` \| (\S+) \| `[^`]+` \| `[^`]+` \|/gm)]
    .map(([, name, version]) => name + ' ' + version);
  assert.ok(registry.length > 0);
  assert.deepEqual(table.sort(), registry.sort());
  const grants = new Set([...notices.matchAll(/^Applies to: (.+)/gm)]
    .flatMap(([, line]) => [...line.matchAll(/`([^`]+)`/g)].map(([, crate]) => crate)));
  for (const crate of registry) assert.ok(grants.has(crate), 'Missing license text for ' + crate);
});

test('The camera setup code and installation tests use the MSI product identifier', () => {
  const project = repoRoot(import.meta.url);
  const read = name => fs.readFileSync(path.join(project, name), 'utf8');
  const id = read('packaging/msi/SiluneCamera.wxs').match(/<Product Id="([A-F0-9-]{36})"/)[1];
  for (const name of ['studio/src/virtual_camera/setup.rs','scripts/test_camera.ps1'])
    assert.ok(read(name).includes('{' + id + '}'), name);
});

test('Only the exact optional camera installer passes the pre-signing check', t => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'silune-camera-check-'));
  const exe = path.join(dir, 'Silune.exe');
  const msi = path.join(dir, 'SiluneCamera.msi');
  t.after(() => {
    fs.rmSync(exe, { force: true });
    fs.rmSync(msi, { force: true });
    fs.rmdirSync(dir);
  });
  const blob = Buffer.alloc(32768);
  Buffer.from('d0cf11e0a1b11ae1', 'hex').copy(blob);
  fs.writeFileSync(msi, blob);
  fs.writeFileSync(exe, 'without camera');
  assert.throws(() => assertEmbeddedCamera(exe), /build_camera/);
  assert.throws(() => assertEmbeddedCamera(exe, msi), /embedded camera/);
  fs.appendFileSync(exe, blob);
  assertEmbeddedCamera(exe, msi);
  blob[blob.length - 1] = 1;
  fs.writeFileSync(msi, blob);
  assert.throws(() => assertEmbeddedCamera(exe, msi), /embedded camera/);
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
  const component = Buffer.alloc(32768);
  Buffer.from('d0cf11e0a1b11ae1', 'hex').copy(component);
  const camera = 'target/camera-package/SiluneCamera.msi';
  write(camera, component);
  const execute = (name, embedded = true) => execFileSync(process.execPath, [file('scripts/' + name + '.mjs')], {
    cwd: root, windowsHide: true, stdio: 'pipe', env: { LOCALAPPDATA: root, PUPUE_RELEASE_SIGNING_KEY: key, SILUNE_CAMERA_MSI: embedded ? file(camera) : '' },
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
    assert.throws(() => execute('package_release', false), /build_camera/);
    assert.throws(() => execute('package_release'), /embedded camera/);
    fs.appendFileSync(file(executable), component);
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
