'use strict';

const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { ComponentHotfix, UPDATER_FEED_URL, GITEE_UPDATER_FEED_URL } = require('./component-hotfix');
const { LiveUpdateService } = require('./live-update-service');
const { probeUpdater } = require('./updater-hotfix-probe');
const { UpdateService } = require('./update-service');
const { createEnvelope } = require('./component-publisher.cjs');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'launcher-updater-hotfix-'));
const { publicKey, privateKey } = crypto.generateKeyPairSync('ed25519');
const source = fs.readFileSync(path.join(__dirname, 'update-service.js'), 'utf8');
const sha = bytes => crypto.createHash('sha256').update(bytes).digest('hex').toUpperCase();
const ghRoot = 'https://github.com/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/';
const giteeRoot = 'https://gitee.com/byssfz04/lifeafter-graphics-launcher/releases/download/launcher-components/';
const assets = new Map();
let currentEnvelope;

function makePatch(revision, failAtRuntime = false) {
  let code = source.replace('return { ...this.state };', `return { ...this.state, hotfixMarker: ${revision} };`);
  if (failAtRuntime) code = code.replace('async check({ allowSameVersion = false, source = this.source } = {}) {',
    "async check({ allowSameVersion = false, source = this.source } = {}) { if (this.currentVersion === '3.3.7') throw new Error('fixture runtime failure');");
  assert.notEqual(code, source);
  const bytes = Buffer.from(code);
  const url = `${ghRoot}updater-r${revision}.js`;
  assets.set(`${giteeRoot}updater-r${revision}.js`, bytes);
  return { name: 'update-service.js', url, size: bytes.length, sha256: sha(bytes) };
}
function signed(sequence, component, key = privateKey) {
  const payload = Buffer.from(JSON.stringify({ kind: 'lifeafter-updater-feed', schema: 1, sequence, components: [component] }));
  return { payload: payload.toString('base64'), signature: crypto.sign(null, payload, key).toString('base64') };
}
function apply(sequence, file, extra = {}) {
  return signed(sequence, { id: 'updater', revision: sequence, action: 'apply', minVersion: '3.0.0', maxVersion: '9.9.9', files: [file], ...extra });
}
function createChannel() {
  return new ComponentHotfix({ dataDir: path.join(root, 'data'), currentVersion: '3.3.7', publicKey,
    profile: 'updater', base: { updater: { sourceDir: __dirname, assets: [] } },
    feedUrls: [UPDATER_FEED_URL, GITEE_UPDATER_FEED_URL], assetFallback: true,
    updaterHealthCheck: (file, digest) => probeUpdater(file, path.join(root, 'probe'), digest),
    fetchImpl: async url => {
      url = String(url);
      if (url === UPDATER_FEED_URL || url.startsWith(ghRoot)) return new Response('', { status: 403 });
      if (url === GITEE_UPDATER_FEED_URL) return new Response(JSON.stringify(currentEnvelope));
      return assets.has(url) ? new Response(assets.get(url)) : new Response('', { status: 404 });
    } });
}

(async () => {
  const patch1 = makePatch(1);
  currentEnvelope = apply(1, patch1);
  const signedByPublisher = createEnvelope(Buffer.from(currentEnvelope.payload, 'base64'),
    privateKey.export({ type: 'pkcs8', format: 'pem' }), publicKey.export({ type: 'spki', format: 'pem' }), 'updater');
  assert.equal(signedByPublisher.payload, currentEnvelope.payload);
  let channel = createChannel();
  let allowSwitch = true, holdRequest = false, releaseRequest;
  const gate = new Promise(resolve => { releaseRequest = resolve; });
  const options = { currentVersion: '3.3.7', repo: 'example/repo', installKind: 'installed', source: 'github',
    dataDir: path.join(root, 'launcher'), fetchImpl: async () => {
      if (holdRequest) await gate;
      return new Response(JSON.stringify({ tag_name: 'v3.3.7', assets: [] }));
    } };
  const manager = new LiveUpdateService({ UpdateService, options, canSwitch: () => allowSwitch,
    probe: (file, digest) => probeUpdater(file, path.join(root, 'probe'), digest),
    beginTrial: value => channel.beginUpdaterTrial(value), finishTrial: value => channel.finishUpdaterTrial(value),
    reject: value => { if (channel.state.active?.updater?.sequence === value.sequence) channel.rejectUpdater(); } });
  assert.equal(manager.publicState().hotfixMarker, undefined);
  holdRequest = true;
  const ongoing = manager.check();
  allowSwitch = false;
  assert.equal((await channel.check({ force: true })).ok, true);
  const staged = channel.updaterCandidate();
  assert.equal(staged.revision, 1);
  assert.equal((await manager.schedule(staged)).deferred, true);
  assert.equal(manager.publicState().hotfixMarker, undefined);
  releaseRequest();
  assert.equal((await ongoing).ok, true);
  allowSwitch = true;
  assert.equal((await manager.activatePending()).changed, true);
  assert.equal(manager.publicState().currentVersion, '3.3.7');
  assert.equal(manager.publicState().hotfixMarker, 1);
  assert.equal((await manager.check()).ok, true);

  const patch2 = makePatch(2, true);
  currentEnvelope = apply(2, patch2);
  assert.equal((await channel.check({ force: true })).ok, true);
  assert.equal((await manager.schedule(channel.updaterCandidate())).changed, true);
  assert.equal(manager.publicState().hotfixMarker, 2);
  assert.equal((await manager.check()).ok, true, 'a throwing hotfix must retry with the previous implementation');
  assert.equal(manager.publicState().hotfixMarker, 1);
  assert.equal(channel.updaterCandidate().revision, 1);
  assert.equal(channel.state.blocked.updater, 2);
  assert.equal((await channel.check({ force: true })).ok, true);
  assert.equal(channel.updaterCandidate().revision, 1, 'a rejected revision must not be reapplied');

  const patch3 = makePatch(3);
  currentEnvelope = apply(3, patch3);
  assert.equal((await channel.check({ force: true })).ok, true);
  channel.beginUpdaterTrial(channel.updaterCandidate());
  channel = createChannel();
  assert.equal(channel.updaterCandidate().revision, 1, 'an interrupted activation must roll back on restart');
  assert.equal(channel.state.blocked.updater, 3);

  const patch4 = makePatch(4);
  currentEnvelope = apply(4, patch4);
  assert.equal((await channel.check({ force: true })).ok, true);
  const changedOnDisk = channel.updaterCandidate();
  const marker = path.join(root, 'untrusted-code-ran');
  fs.appendFileSync(changedOnDisk.file, `\nrequire('node:fs').writeFileSync(${JSON.stringify(marker)}, 'bad');\n`);
  assert.equal((await manager.schedule(changedOnDisk)).ok, false);
  assert.equal(fs.existsSync(marker), false, 'changed bytes must never be executed by the probe');
  assert.equal(manager.publicState().hotfixMarker, 1);
  assert.equal(channel.updaterCandidate().revision, 1);

  const wrongKey = crypto.generateKeyPairSync('ed25519').privateKey;
  currentEnvelope = signed(5, { id: 'updater', revision: 5, action: 'apply', minVersion: '3.0.0', maxVersion: '9.9.9', files: [patch3] }, wrongKey);
  assert.equal((await channel.check({ force: true })).ok, false);
  assert.equal(channel.updaterCandidate().revision, 1);
  currentEnvelope = signed(5, { id: 'updater', revision: 5, action: 'disable', minVersion: '3.0.0', maxVersion: '9.9.9' });
  assert.equal((await channel.check({ force: true })).ok, true);
  assert.equal(channel.updaterCandidate(), null);
  assert.equal((await manager.schedule(null)).changed, true);
  assert.equal(manager.publicState().hotfixMarker, undefined);
  console.log('signed live updater hotfix, fallback and rollback tests passed');
})().catch(error => { console.error(error); process.exitCode = 1; });
