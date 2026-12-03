'use strict';
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync, spawnSync } = require('node:child_process');
const { ComponentHotfix, FEED_URL } = require('./component-hotfix');
const work = fs.mkdtempSync(path.join(os.tmpdir(), 'launcher-live-hotfix-test-'));
const sha = data => crypto.createHash('sha256').update(data).digest('hex').toUpperCase();
const { publicKey, privateKey } = crypto.generateKeyPairSync('ed25519');
function buildProbe(revision) {
  const source = path.join(work, `probe${revision}.cs`), target = path.join(work, `probe${revision}.exe`);
  fs.writeFileSync(source, `using System; class Probe { static void Main(string[] a) { Console.WriteLine(a.Length>0 && a[0]=="--component-self-test" ? "LIFEAFTER_COMPONENT_API=1" : "fixture-hotfix-${revision}"); } }`);
  const compiler = path.join(process.env.WINDIR || 'C:\\Windows', 'Microsoft.NET', 'Framework64', 'v4.0.30319', 'csc.exe');
  const result = spawnSync(compiler, ['/nologo', '/target:exe', `/out:${target}`, source], { encoding: 'utf8', windowsHide: true });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
  return fs.readFileSync(target);
}
function signed(sequence, bytes) {
  const file = { name: 'LifeAfterBackend.exe', url: 'https://github.com/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/backend.exe', size: bytes.length, sha256: sha(bytes) };
  const payload = Buffer.from(JSON.stringify({ kind: 'lifeafter-component-feed', schema: 1, sequence,
    components: [{ id: 'backend', revision: sequence, action: 'apply', minVersion: '3.1.0', maxVersion: '3.1.99', files: [file] }] }));
  return { payload: payload.toString('base64'), signature: crypto.sign(null, payload, privateKey).toString('base64') };
}
(async () => {
  try {
    const backendDir = path.join(__dirname, 'backend');
    const base = { backend: { sourceDir: backendDir, assets: require('./runtime-assets-manifest.json').assets } };
    let bytes = buildProbe(1), feed = signed(1, bytes);
    const service = new ComponentHotfix({ dataDir: path.join(work, 'data'), currentVersion: '3.1.0', publicKey, base,
      fetchImpl: async url => url === FEED_URL ? new Response(JSON.stringify(feed)) : new Response(bytes) });
    assert.equal((await service.check({ force: true })).ok, true);
    const first = service.resolve('backend');
    assert.equal(execFileSync(path.join(first, 'LifeAfterBackend.exe'), ['--probe'], { encoding: 'utf8', windowsHide: true }).trim(), 'fixture-hotfix-1');
    bytes = buildProbe(2); feed = signed(2, bytes);
    assert.equal((await service.check({ force: true })).ok, true);
    const second = service.resolve('backend'); assert.notEqual(second, first);
    assert.equal(execFileSync(path.join(second, 'LifeAfterBackend.exe'), ['--probe'], { encoding: 'utf8', windowsHide: true }).trim(), 'fixture-hotfix-2');
    fs.writeFileSync(path.join(second, 'LifeAfterBackend.exe'), 'corrupt');
    assert.equal(service.resolve('backend'), first);
    assert.equal(execFileSync(path.join(first, 'LifeAfterBackend.exe'), ['--probe'], { encoding: 'utf8', windowsHide: true }).trim(), 'fixture-hotfix-1');
    console.log('live signed backend component switching and rollback passed');
  } finally { fs.rmSync(work, { recursive: true, force: true }); }
})().catch(error => { console.error(error); process.exitCode = 1; });
