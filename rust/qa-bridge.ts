// Exercise the release tool in a disposable directory with a fixture key only.
import { strict as assert } from 'node:assert';
import { execFileSync } from 'node:child_process';
import { createHash, generateKeyPairSync } from 'node:crypto';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { manifest } from '../src/main/preview';
const work = mkdtempSync(join(tmpdir(), 'zoop-bridge-'));
try {
  const { privateKey, publicKey } = generateKeyPairSync('ed25519');
  const pem = publicKey.export({ format: 'pem', type: 'spki' }).toString();
  const key = join(work, 'test.pem');
  writeFileSync(key, privateKey.export({ format: 'pem', type: 'pkcs8' }), { mode: 0o600 });
  mkdirSync(join(work, 'src/main'), { recursive: true });
  writeFileSync(join(work, 'src/main/updatePublicKey.json'), JSON.stringify({ pem }));
  const version = '0.7.0';
  cpSync('release/zoop-lab/Zoop-arm64.zip', join(work, 'Pairkite-0.7.0-arm64-mac.zip'));
  cpSync('release/zoop-lab/Zoop-Setup-x64.exe', join(work, 'Pairkite-Setup-0.7.0-x64.exe'));
  const sign = (args: string[]) =>
    execFileSync(process.execPath, [resolve('scripts/updates/sign.mjs'), version, work, ...args], {
      cwd: work,
      env: { HOME: work, PAIRKITE_SIGNING_FILE: key },
      stdio: 'pipe',
    });
  assert.throws(() => sign([]), /Unexpected package size/);
  sign(['--zoop-transition']);
  const envelope = readFileSync(join(work, 'pairkite-update.json'), 'utf8');
  for (const target of ['win32-x64', 'darwin-arm64']) {
    const info = manifest(envelope, version, target, pem);
    const bytes = readFileSync(join(work, info.file));
    assert.equal(info.transition,true);
    assert.equal(info.size, bytes.length);
    assert.equal(info.sha256, createHash('sha256').update(bytes).digest('hex'));
    assert.throws(() => manifest(envelope, version, target));
    console.log(target, 'fixture signature, size, digest and production key rejection passed');
  }
} finally {
  rmSync(work, { recursive: true, force: true });
}
