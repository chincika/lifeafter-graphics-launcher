'use strict';

const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const { verifyHotfixEnvelope } = require('../release-operations/hotfix-feed-verifier.cjs');
const { verifyEnvelope } = require('./component-hotfix');
const key = crypto.generateKeyPairSync('ed25519');
const feed = { kind: 'lifeafter-updater-feed', schema: 1, sequence: 1, components: [{
  id: 'updater', revision: 1, action: 'apply', minVersion: '3.3.7', maxVersion: '3.3.8', files: [{
    name: 'update-service.js', url: 'https://github.com/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/updater.js',
    size: 100, sha256: 'A'.repeat(64) }] }] };
function sign(value) {
  const data = Buffer.from(JSON.stringify(value));
  return { payload: data.toString('base64'), signature: crypto.sign(null, data, key.privateKey).toString('base64') };
}
assert.deepEqual(verifyHotfixEnvelope(sign(feed), key.publicKey, 'updater'), verifyEnvelope(sign(feed), key.publicKey, 'updater'));
const mutations = [
  value => { value.components[0].id = 'backend'; },
  value => { value.components[0].securityBuild = 5; },
  value => { value.components[0].files[0].name = '../update-service.js'; },
  value => { value.components[0].files[0].url = 'https://example.invalid/updater.js'; },
  value => { value.components[0].files[0].size = 8 * 1024 * 1024 + 1; },
  value => { value.components[0].minVersion = '9.0.0'; value.components[0].maxVersion = '3.0.0'; }
];
for (const mutate of mutations) {
  const value = structuredClone(feed); mutate(value); const envelope = sign(value);
  assert.throws(() => verifyHotfixEnvelope(envelope, key.publicKey, 'updater'));
  assert.throws(() => verifyEnvelope(envelope, key.publicKey, 'updater'));
}
console.log('standalone hotfix verifier matches client validation');
