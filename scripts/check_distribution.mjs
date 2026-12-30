// Run before providing signing credentials to any step.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { assertDistributionBytes, assertEmbeddedCamera, readDistribution, readPackageVersion, repoRoot, versionMetadata } from './release_manifest.mjs';

const root = repoRoot(import.meta.url);
const exe = path.resolve(process.argv[2] ?? path.join(root, 'target', 'release', 'pupue.exe'));
const channel = readDistribution(root);
const desktop = channel === 'desktop-only';
assertDistributionBytes(root, exe, channel);
assertEmbeddedCamera(exe, process.env.SILUNE_CAMERA_MSI);
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'silune-distribution-'));
const env = { SystemRoot: process.env.SystemRoot, PATH: process.env.PATH, TEMP: work, TMP: work,
  LOCALAPPDATA: work, APPDATA: work, PUPUE_DATA_DIR: work, PUPUE_APP_DIR: work, PUPUE_BUNDLE_DIR: work };
function run(flag) {
  return execFileSync(exe, [flag], { env, cwd: work, windowsHide: true, timeout: 15000, maxBuffer: 8192, encoding: 'utf8' }).trim();
}
const version = readPackageVersion(root);
if (run('--version') !== 'Silune ' + version) throw new Error('Silune version does not match Cargo.toml');
const info = JSON.parse(run('--distribution-info'));
const expected = versionMetadata(root, version);
if (info.release_channel !== expected.release_channel || info.windows_version !== expected.windows_version) {
  throw new Error('Public product channel or Windows version mismatch');
}
if (info.version !== version || info.desktop_only !== desktop || info.embedded_firmware !== !desktop || info.firmware_writer !== !desktop) {
  throw new Error('Silune build flags disagree with the distribution decision');
}
console.log('Verified Silune ' + version + ', ' + channel + ', embedded resources and version');
