'use strict';

const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { GiteeHotfixSync } = require('../release-operations/sync-gitee-hotfix.cjs');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'launcher-hotfix-mirror-'));
const key = crypto.generateKeyPairSync('ed25519');
const gh = 'https://github.com/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/';
const sha = data => crypto.createHash('sha256').update(data).digest('hex').toUpperCase();
const bytes = Buffer.from('signed update service fixture');
const digest = sha(bytes);
const assetName = `updater-${digest.slice(0, 16).toLowerCase()}.js`;
const payload = Buffer.from(JSON.stringify({ kind: 'lifeafter-updater-feed', schema: 1, sequence: 7, components: [{
  id: 'updater', revision: 7, action: 'apply', minVersion: '3.0.0', maxVersion: '9.9.9',
  files: [{ name: 'update-service.js', url: `${gh}${assetName}`, size: bytes.length, sha256: digest }] }] }));
const envelope = Buffer.from(JSON.stringify({ payload: payload.toString('base64'), signature: crypto.sign(null, payload, key.privateKey).toString('base64') }));

function fixture({ feed = envelope, binary = bytes, existingRelease = true } = {}) {
  const bodies = new Map([[`${gh}updater.json`, feed], [`${gh}${assetName}`, binary]]);
  const events = [];
  const remote = new Map([['updater.json', { id: 9, name: 'updater.json', size: 10 }]]);
  const assets = [{ name: 'updater.json', size: feed.length, browser_download_url: `${gh}updater.json` },
    { name: assetName, size: bytes.length, browser_download_url: `${gh}${assetName}` }];
  const transport = {
    githubJson: async () => ({ tag_name: 'launcher-components', draft: false, prerelease: true, assets }),
    assetUrl: url => url,
    request: async url => new Response(bodies.get(url) || '', { status: bodies.has(url) ? 200 : 404 }),
    listReleases: async () => existingRelease ? [{ id: 42, tag_name: 'launcher-components', prerelease: true }] : [],
    createRelease: async () => { events.push('create'); return { id: 42, tag_name: 'launcher-components', prerelease: true }; },
    attachments: async () => new Map(remote),
    uploadFile: async (_release, file, name) => { events.push(`upload:${name}`); remote.set(name, { id: 100 + remote.size, name, size: fs.statSync(file).size }); },
    giteeJson: async (_url, method) => { assert.equal(method, 'DELETE'); events.push('delete:updater.json'); remote.delete('updater.json'); }
  };
  return { transport, events, remote };
}

(async () => {
  const valid = fixture({ existingRelease: false });
  const result = await new GiteeHotfixSync({ transport: valid.transport, tempDir: path.join(root, 'valid'), publicKey: key.publicKey }).run();
  assert.equal(result.assets, 1);
  assert.deepEqual(result.feeds, [{ name: 'updater.json', sequence: 7 }]);
  assert.equal(valid.events[0], 'create');
  assert.ok(valid.events.indexOf(`upload:${assetName}`) < valid.events.indexOf('delete:updater.json'));
  assert.ok(valid.events.some(event => /^upload:updater-feed-7-/.test(event)));
  assert.equal(valid.events.at(-1), 'upload:updater.json');

  const badSignature = JSON.parse(envelope.toString('utf8'));
  badSignature.signature = crypto.sign(null, payload, crypto.generateKeyPairSync('ed25519').privateKey).toString('base64');
  const invalid = fixture({ feed: Buffer.from(JSON.stringify(badSignature)) });
  await assert.rejects(new GiteeHotfixSync({ transport: invalid.transport, tempDir: path.join(root, 'bad-signature'), publicKey: key.publicKey }).run());
  assert.deepEqual(invalid.events, []);
  const changed = Buffer.from(bytes); changed[0] ^= 1;
  const corrupt = fixture({ binary: changed });
  await assert.rejects(new GiteeHotfixSync({ transport: corrupt.transport, tempDir: path.join(root, 'bad-content'), publicKey: key.publicKey }).run(), /摘要/);
  assert.deepEqual(corrupt.events, []);
  console.log('signed hotfix Gitee mirror tests passed');
})().catch(error => { console.error(error); process.exitCode = 1; });
