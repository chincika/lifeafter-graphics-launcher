'use strict';

const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { HotfixPublisher } = require('../release-operations/publish-hotfix.cjs');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'launcher-hotfix-publisher-'));
const key = crypto.generateKeyPairSync('ed25519');
const assetRoot = 'https://github.com/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/';
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex').toUpperCase();
const bytes = Buffer.from('publisher fixture for updater');
const digest = sha(bytes);
const assetName = `updater-${digest.slice(0, 16).toLowerCase()}.js`;
const assetsDir = path.join(root, 'assets'); fs.mkdirSync(assetsDir);
fs.writeFileSync(path.join(assetsDir, assetName), bytes);
function manifest(sequence, keyToUse = key.privateKey) {
  const payload = Buffer.from(JSON.stringify({ kind: 'lifeafter-updater-feed', schema: 1, sequence, components: [{
    id: 'updater', revision: sequence, action: 'apply', minVersion: '3.0.0', maxVersion: '9.9.9',
    files: [{ name: 'update-service.js', url: `${assetRoot}${assetName}`, size: bytes.length, sha256: digest }] }] }));
  return Buffer.from(JSON.stringify({ payload: payload.toString('base64'), signature: crypto.sign(null, payload, keyToUse).toString('base64') }));
}
function fixture(existingFeed = null) {
  let release = existingFeed ? { tag_name: 'launcher-components', draft: false, prerelease: true, assets: [] } : null;
  const contents = new Map(); const events = [];
  if (existingFeed) {
    contents.set('updater.json', existingFeed);
    release.assets.push({ name: 'updater.json', size: existingFeed.length, digest: `sha256:${sha(existingFeed)}` });
  }
  const runner = args => {
    events.push(args.slice(0, 2).join(':'));
    if (args[0] === 'api') return release ? { status: 0, stdout: JSON.stringify(release) } : { status: 1, stderr: 'HTTP 404 not found' };
    if (args[0] === 'release' && args[1] === 'create') { release = { tag_name: 'launcher-components', draft: true, prerelease: true, assets: [] }; return { status: 0 }; }
    if (args[0] === 'release' && args[1] === 'download') {
      const name = args[args.indexOf('--pattern') + 1], dir = args[args.indexOf('--dir') + 1];
      fs.writeFileSync(path.join(dir, name), contents.get(name)); return { status: 0 };
    }
    if (args[0] === 'release' && args[1] === 'upload') {
      const file = args[3], name = path.basename(file), data = fs.readFileSync(file);
      events.push(`file:${name}`); contents.set(name, data);
      release.assets = release.assets.filter(item => item.name !== name);
      release.assets.push({ name, size: data.length, digest: `sha256:${sha(data)}` });
      return { status: 0 };
    }
    if (args[0] === 'release' && args[1] === 'edit') { release.draft = false; return { status: 0 }; }
    if (args[0] === 'workflow' && args[1] === 'run') return { status: 0 };
    throw new Error(`unexpected command ${args.join(' ')}`);
  };
  return { runner, events, getRelease: () => release };
}
function makePublisher(seq, runner, privateKey = key.privateKey) {
  const manifestFile = path.join(root, `signed-${seq}-${crypto.randomBytes(3).toString('hex')}.json`);
  fs.writeFileSync(manifestFile, manifest(seq, privateKey));
  return new HotfixPublisher({ profile: 'updater', manifestFile, assetsDir, workDir: path.join(root, 'work'), publicKey: key.publicKey, runner });
}

(async () => {
  const fresh = fixture();
  const published = await makePublisher(2, fresh.runner).run();
  assert.equal(published.sequence, 2);
  assert.equal(published.giteeSyncStarted, true);
  assert.equal(published.waitedForGitee, false);
  assert.equal(fresh.getRelease().draft, false);
  assert.ok(fresh.events.indexOf(`file:${assetName}`) < fresh.events.indexOf('file:updater.json'));
  assert.ok(fresh.events.some(item => /^file:updater-feed-2-/.test(item)));
  assert.equal(fresh.events.at(-1), 'workflow:run');

  const old = fixture(manifest(5));
  await assert.rejects(makePublisher(4, old.runner).run(), /序号回退/);
  assert.equal(old.events.some(item => item === 'release:upload' || item === 'workflow:run'), false);
  const otherKey = crypto.generateKeyPairSync('ed25519').privateKey;
  const invalid = fixture();
  await assert.rejects(makePublisher(6, invalid.runner, otherKey).run(), /签名/);
  assert.deepEqual(invalid.events, []);
  const dispatchFailure = fixture();
  const failingRunner = args => args[0] === 'workflow' ? { status: 1, stderr: 'dispatch unavailable' } : dispatchFailure.runner(args);
  await assert.rejects(makePublisher(8, failingRunner).run(), /GitHub 热修复已上传，但 Gitee 同步未发起/);
  console.log('signed hotfix publisher and no-wait Gitee dispatch tests passed');
})().catch(error => { console.error(error); process.exitCode = 1; });
