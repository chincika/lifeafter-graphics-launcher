'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const { createHash } = require('node:crypto');
const { UpdateService } = require('./update-service');
const { DownloadRouter, installer, choose } = require('./download-router');
const { SettingsStore } = require('./settings-store');

async function run() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'cnb-'));
  const bytes = Buffer.alloc(65539);
  for (let i = 0; i < bytes.length; i++) bytes[i] = i % 251;
  const digest = createHash('sha256').update(bytes).digest('hex');
  const version = '4.0.0';
  const file = installer('github', version, bytes.length);
  const settings = new SettingsStore(path.join(root, 'settings.json'));
  assert.equal(settings.get().cnbThreads, 8);
  settings.update({ updateSource: 'cnb', cnbThreads: 16 });
  assert.equal(new SettingsStore(settings.filePath).get().cnbThreads, 16);
  assert.equal(settings.get().updateSource, 'cnb');
  assert.equal(settings.normalize({ cnbThreads: 128 }).cnbThreads, 8);
  assert.equal(choose('CN', 1e7, 1e7), 'cnb');
  assert.equal(choose('CN', 1e7, 2e6), 'github');
  assert.equal(choose('DE', 4e6, 5e6), 'github');
  assert.equal(choose(undefined, 0, 0), 'cnb');
  for (const [threads, mode, levels] of [
    [8, 'normal', [8]], [16, 'limit', [16, 8, 4]], [8, 'ignored', [8, 1]],
    [8, 'single', [8, 4, 2, 1]], [1, 'normal', [1]], [2, 'unknown', [2]], [4, 'corrupt', [4]]
  ]) {
    const dataDir = fs.mkdtempSync(path.join(root, 'case-'));
    const seen = [];
    let requests = 0;
    const router = new DownloadRouter({ threads: () => threads });
    const service = new UpdateService({ dataDir, installKind: 'installed', router,
      onStateChanged: state => {
        if (state.activeThreads && !seen.includes(state.activeThreads)) seen.push(state.activeThreads);
      },
      fetchImpl: async (url, { headers }) => {
        requests++;
        assert(url.startsWith('https://cnb.cool/'));
        if (!headers.Range || mode === 'ignored') return new Response(bytes);
        if (mode === 'single' || (mode === 'limit' && seen.at(-1) > 4)) return new Response('', { status: 503 });
        const [start, end] = headers.Range.slice(6).split('-').map(Number);
        const part = Buffer.from(bytes.subarray(start, end + 1));
        if (mode === 'corrupt') part[0] ^= 1;
        return new Response(part, { status: 206, headers: { 'content-range': 'bytes ' + start + '-' + end + '/' + bytes.length } });
      }
    });
    const result = await service.download({ ...file, size: mode === 'unknown' ? 0 : bytes.length, preference: 'cnb' }, digest, version);
    assert.deepEqual(seen, levels);
    if (mode === 'normal') assert.equal(requests, threads);
    if (mode === 'corrupt') assert.match(result.error, /SHA-256/);
    else {
      assert(result.ok, result.error);
      assert.deepEqual(fs.readFileSync(result.path), bytes);
    }
  }
  // Simulate a burst across all eight ranges followed by a network stall.
  const rates = [];
  const burst = new UpdateService({
    dataDir: path.join(root, 'meter'), installKind: 'installed',
    router: new DownloadRouter({ threads: () => 8 }),
    onStateChanged: state => {
      if (state.bytesPerSecond !== rates.at(-1)) rates.push(state.bytesPerSecond);
    },
    fetchImpl: async (_, { headers }) => {
      const [start, end] = headers.Range.slice(6).split('-').map(Number);
      return new Response(new ReadableStream({
        start(controller) {
          controller.enqueue(bytes.subarray(start, end));
          setTimeout(() => { controller.enqueue(bytes.subarray(end, end + 1)); controller.close(); }, 1750);
        }
      }), { status: 206, headers: { 'content-range': 'bytes ' + start + '-' + end + '/' + bytes.length } });
    }
  });
  const measured = await burst.download({ ...file, preference: 'cnb' }, digest, version);
  assert(measured.ok, measured.error);
  assert(rates.some(rate => rate > bytes.length), 'meter must count all concurrent responses');
  assert(rates.includes(0), 'a stopped transfer should not retain its previous rate');
  assert.equal(rates.at(-1), null);

  const router = new DownloadRouter();
  router.detect = async () => ({ source: 'cnb' });
  const attempts = [];
  const stub = {
    updateState() {},
    matchingMirror: async () => ({ source: 'gitee' }),
    downloadAsset: async asset => { attempts.push(asset.source); return { ok: asset.source === 'gitee' }; }
  };
  assert((await router.download(stub, { ...file, preference: 'auto' }, digest, version)).ok);
  assert.deepEqual(attempts, ['cnb', 'gitee']);
  attempts.length = 0;
  assert(!(await router.download(stub, { ...file, preference: 'cnb' }, digest, version)).ok);
  assert.deepEqual(attempts, ['cnb']);
  console.log('CNB download tests passed');
}
run().catch(error => { console.error(error); process.exitCode = 1; });
