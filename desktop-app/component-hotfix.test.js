'use strict';
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { ComponentHotfix, FEED_URL } = require('./component-hotfix');
const { createEnvelope } = require('./component-publisher.cjs');
const { RemoteNotices } = require('./remote-notices');

const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'launcher-components-test-'));
const { publicKey, privateKey } = crypto.generateKeyPairSync('ed25519');
const sha = data => crypto.createHash('sha256').update(data).digest('hex').toUpperCase();
const assetRoot = 'https://github.com/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/';
const binary = (text, name) => ({ name, data: Buffer.from(text), url: `${assetRoot}${name.replaceAll('/', '-')}` });
const item = value => ({ name: value.name, url: value.url, size: value.data.length, sha256: sha(value.data) });
const component = (id, revision, values) => ({ id, revision, action: 'apply', minVersion: '3.1.0', maxVersion: '3.1.99', files: values.map(item) });
const envelope = (sequence, components, key = privateKey) => {
  const payload = Buffer.from(JSON.stringify({ kind: 'lifeafter-component-feed', schema: 1, sequence, components }));
  return { payload: payload.toString('base64'), signature: crypto.sign(null, payload, key).toString('base64') };
};
function base(name, files) {
  const dir = path.join(temp, name); fs.mkdirSync(dir, { recursive: true });
  return { sourceDir: dir, assets: Object.entries(files).map(([file, contents]) => {
    const target = path.join(dir, ...file.split('/')); fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, contents); return { name: file, sha256: sha(Buffer.from(contents)) };
  }) };
}
(async () => {
  try {
    const bases = { backend: base('base-backend', { 'LifeAfterBackend.exe': 'stock', 'fps-patches/base.bin': 'safe' }),
      renderer: base('base-renderer', { 'index.html': '<html></html>', 'app.js': 'stock-ui' }) };
    const data = path.join(temp, 'data'); fs.mkdirSync(data);
    const policy = new RemoteNotices({ dataDir: path.join(temp, 'policy'), currentVersion: '3.1.0', publicKey });
    const policyBytes = Buffer.from(JSON.stringify({ schema: 1, sequence: 1, messages: [],
      updatePolicy: { minimumVersion: '3.1.0', minimumBuild: 6 } }));
    policy.state.envelope = { payload: policyBytes.toString('base64'), signature: crypto.sign(null, policyBytes, privateKey).toString('base64') };
    const backend1 = binary('backend-v1', 'LifeAfterBackend.exe');
    const renderer1 = binary('renderer-v1', 'app.js');
    let currentEnvelope = envelope(1, [{ ...component('backend', 1, [backend1]), securityBuild: 5 }, component('renderer', 1, [renderer1])]);
    const created = createEnvelope(Buffer.from(currentEnvelope.payload, 'base64'),
      privateKey.export({ type: 'pkcs8', format: 'pem' }), publicKey.export({ type: 'spki', format: 'pem' }));
    assert.equal(created.payload, currentEnvelope.payload);
    const downloads = new Map([[backend1.url, backend1.data], [renderer1.url, renderer1.data]]);
    let requested = 0, healthy = true;
    const service = new ComponentHotfix({ dataDir: data, currentVersion: '3.1.0', publicKey, base: bases,
      healthCheck: async () => healthy,
      fetchImpl: async url => {
        if (url === FEED_URL) return new Response(JSON.stringify(currentEnvelope), { status: 200 });
        requested += 1;
        return downloads.has(url) ? new Response(downloads.get(url), { status: 200 }) : new Response('', { status: 404 });
      } });
    let result = await service.check({ force: true });
    assert.equal(result.ok, true); assert.deepEqual(result.changed, ['backend', 'renderer']);
    assert.equal(fs.readFileSync(path.join(service.resolve('backend'), 'LifeAfterBackend.exe'), 'utf8'), 'backend-v1');
    assert.equal(fs.readFileSync(path.join(service.resolve('renderer'), 'app.js'), 'utf8'), 'renderer-v1');
    assert.equal(service.securityBuild(), 5);
    assert.equal(policy.requiredUpdate(Math.max(4, service.securityBuild())).minimumBuild, 6);
    assert.equal(requested, 2);

    const backend2 = binary('backend-v2', 'LifeAfterBackend.exe'); downloads.set(backend2.url, backend2.data);
    currentEnvelope = envelope(2, [{ ...component('backend', 2, [backend2]), securityBuild: 6 }]);
    result = await service.check({ force: true }); assert.equal(result.ok, true);
    assert.equal(service.securityBuild(), 6);
    assert.equal(policy.requiredUpdate(Math.max(4, service.securityBuild())), null, 'verified hotfix must satisfy same-version security policy');
    const active2 = service.resolve('backend'); assert.equal(fs.readFileSync(path.join(active2, 'LifeAfterBackend.exe'), 'utf8'), 'backend-v2');
    fs.writeFileSync(path.join(active2, 'LifeAfterBackend.exe'), 'tampered');
    const fallback = service.resolve('backend');
    assert.equal(fs.readFileSync(path.join(fallback, 'LifeAfterBackend.exe'), 'utf8'), 'backend-v1');
    assert.equal(service.publicState().state, 'rollback');
    assert.equal(service.securityBuild(), 5, 'security policy must follow the verified rollback');
    assert.equal(policy.requiredUpdate(Math.max(4, service.securityBuild())).minimumBuild, 6, 'rollback must reapply the security gate');

    const otherKey = crypto.generateKeyPairSync('ed25519').privateKey;
    assert.throws(() => createEnvelope(Buffer.from('{}'), otherKey.export({ type: 'pkcs8', format: 'pem' }), publicKey.export({ type: 'spki', format: 'pem' })), /不匹配/);
    const count = requested;
    currentEnvelope = envelope(3, [component('backend', 3, [backend2])], otherKey);
    assert.equal((await service.check({ force: true })).ok, false); assert.equal(requested, count);
    currentEnvelope = envelope(1, [component('backend', 1, [backend1])]);
    assert.equal((await service.check({ force: true })).ok, false);
    const bad = component('backend', 3, [backend2]); bad.files[0].name = '../escape.exe';
    currentEnvelope = envelope(3, [bad]);
    assert.equal((await service.check({ force: true })).ok, false); assert.equal(requested, count);
    currentEnvelope = envelope(3, [{ ...component('renderer', 2, [renderer1]), securityBuild: 99 }]);
    assert.equal((await service.check({ force: true })).ok, false, 'renderer must not grant a security policy level');
    currentEnvelope = envelope(3, [{ ...component('backend', 3, [backend2]), securityBuild: -1 }]);
    assert.equal((await service.check({ force: true })).ok, false, 'invalid policy levels must be rejected');
    assert.equal(service.securityBuild(), 5);
    const wrong = component('backend', 3, [backend2]); wrong.files[0].sha256 = '0'.repeat(64);
    currentEnvelope = envelope(3, [wrong]);
    assert.equal((await service.check({ force: true })).ok, false);
    assert.equal(fs.readFileSync(path.join(service.resolve('backend'), 'LifeAfterBackend.exe'), 'utf8'), 'backend-v1');
    healthy = false;
    currentEnvelope = envelope(3, [component('backend', 3, [backend2])]);
    assert.equal((await service.check({ force: true })).ok, false);
    assert.equal(fs.readFileSync(path.join(service.resolve('backend'), 'LifeAfterBackend.exe'), 'utf8'), 'backend-v1');
    currentEnvelope = envelope(3, [{ id: 'renderer', revision: 2, action: 'disable', minVersion: '3.1.0', maxVersion: '3.1.99' }]);
    assert.equal((await service.check({ force: true })).ok, true); assert.equal(service.resolve('renderer'), null);
    console.log('signed component hotfix tests passed');
  } finally { fs.rmSync(temp, { recursive: true, force: true }); }
})().catch(error => { console.error(error); process.exitCode = 1; });
