'use strict';
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const http = require('node:http');
const os = require('node:os');
const path = require('node:path');
const { UpdateService } = require('./update-service');

async function exercise(fetchImpl = fetch) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'github-download-'));
  const block = 4 * 1024 * 1024;
  const data = Buffer.concat([1,2,3,4].map(n => Buffer.alloc(block, n)).concat(Buffer.from('tail')));
  const digest = crypto.createHash('sha256').update(data).digest('hex').toUpperCase();
  const calls = [];
  let active = 0, peak = 0;
  const server = http.createServer((req, res) => {
    if (req.url === '/redirect') return res.writeHead(302, { Location: '/file' }).end();
    const range = req.headers.range;
    calls.push(range);
    if (req.url === '/reject' && range) return res.writeHead(416).end();
    if (!range || req.url === '/ignore') return res.writeHead(200, { 'Content-Length': data.length }).end(data);
    const [, start, end] = range.match(/^bytes=(\d+)-(\d+)$/).map(Number);
    const wrong = req.url === '/wrong' && start === block;
    const part = data.subarray(start, end + 1);
    const truncate = start === block && calls.filter(v => v === range).length === 1;
    res.writeHead(206, { 'Content-Range': `bytes ${wrong ? 0 : start}-${end}/${data.length}` });
    active++;
    res.on('close', () => { active--; });
    peak = Math.max(peak, active);
    res.write(part.subarray(0, 1));
    setTimeout(() => res.end(truncate ? undefined : part.subarray(1)), start === 0 ? 150 : 40);
  });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  const version = '4.0.1';
  const name = 'LifeAfterLauncher-Setup-4.0.1.exe';
  const options = { installKind: 'installed', currentVersion: '4.0.0', repo: 'test/test', fetchImpl };
  try {
    for (const mode of ['redirect','ignore','reject','wrong']) {
      calls.length = 0;
      const service = new UpdateService({ ...options, dataDir: path.join(root, mode) });
      const asset = { source: 'github', name, size: data.length,
        browser_download_url: `http://127.0.0.1:${server.address().port}/${mode}` };
      const result = await service.download(asset, digest, version);
      assert.equal(result.ok, mode !== 'wrong', JSON.stringify(result));
      if (result.ok) assert.deepEqual(fs.readFileSync(result.path), data);
      else assert.deepEqual(fs.readdirSync(path.join(root, mode, 'updates', 'v'+version)), []);
      if (mode === 'redirect') {
        assert.equal(peak, 3);
        assert.equal(calls.length, 6);
        assert.equal(calls.filter(v => v === 'bytes=4194304-8388607').length, 2);
      }
      if (mode === 'ignore') assert.equal(calls.length, 1);
      if (mode === 'reject') assert.equal(calls.at(-1), undefined);
    }
  } finally {
    server.close();
    server.closeAllConnections();
  }
  const url = `https://github.com/chincika/lifeafter-graphics-launcher/releases/download/v${version}/${name}`;
  const proxy = 'https://gh-proxy.com/' + url;
  async function scenario(mode) {
    const requests = [];
    const mirrorUrl = 'https://gitee.com/test/test/releases/download/v4.0.1/' + name;
    const phases = [];
    const source = mode === 'manual' ? 'github' : 'auto';
    const asset = { name, size: data.length, digest: 'sha256:' + digest,
      browser_download_url: mode === 'private' ? url + '?token=test' : url };
    const service = new UpdateService({ ...options, source, giteeRepo: mode === 'mirror' ? 'test/test' : '', dataDir: path.join(root, mode),
      onStateChanged: state => phases.push(state.phase),
      fetchImpl: async (target, init) => {
        if (target.startsWith('https://api.github.com/')) {
          return Response.json({ tag_name: 'v'+version, assets: [asset] });
        }
        requests.push(target);
        if (target === mirrorUrl) return new Response(data);
        if (target === proxy) {
          if (mode === 'mirror') return new Response('', { status: 503 });
          assert.equal(init.credentials, 'omit');
          if (init.headers.Range) {
            assert.equal(init.headers.Range, 'bytes=0-524287');
            return new Response(data.subarray(0, 524288), { status: 206,
              headers: { 'Content-Range': 'bytes 0-524287/' + data.length } });
          }
          if (mode === 'recover') return new Response('', { status: 503 });
          return new Response(mode === 'corrupt' ? Buffer.alloc(data.length) : data);
        }
        if (mode === 'fast' || (mode === 'recover' && requests.length > 1)) return new Response(data);
        if (mode === 'slow' || mode === 'recover' || mode === 'mirror') {
          return new Response(new ReadableStream({ start(c) { c.enqueue(data.subarray(0, 64)); } }));
        }
        return new Response('', { status: 503 });
      } });
    if (mode === 'mirror') service.selectCompleteGiteeRelease = async () => ({
      release: { tag_name: 'v'+version }, expectedDigest: digest,
      asset: { name, source: 'gitee', size: data.length, parts: [{ browser_download_url: mirrorUrl }] }
    });
    const offer = await service.check();
    assert.equal(offer.ok, true);
    const result = await service.download(offer.asset, offer.expectedDigest, version);
    if (['fast', 'manual', 'private'].includes(mode)) assert.deepEqual(requests, [asset.browser_download_url]);
    else if (mode === 'mirror') assert.deepEqual(requests, [url, proxy, mirrorUrl, mirrorUrl]);
    else if (mode === 'slow') assert.deepEqual(requests, [url, proxy, proxy]);
    else if (mode === 'recover') assert.deepEqual(requests, [url, proxy, proxy, url]);
    else assert.deepEqual(requests, [url, proxy]);
    if (['manual', 'private', 'corrupt'].includes(mode)) {
      assert.equal(result.ok, false);
      assert.equal(service.publicState().phase, 'error');
      assert.deepEqual(fs.readdirSync(path.join(root, mode, 'updates', 'v'+version)), []);
      if (mode === 'corrupt') assert.match(result.error, /SHA-256/);
    } else {
      assert.equal(result.ok, true, JSON.stringify(result));
      assert.equal(phases.includes('error'), false);
      assert.equal(result.state.activeSource, mode === 'mirror' ? 'gitee' : ['slow','fail'].includes(mode) ? 'gh-proxy' : 'github');
    }
  }
  await Promise.all(['fast','manual','private','fail','corrupt','slow','recover','mirror'].map(scenario));
  return 'GitHub parallel download, range retry, redirect, fallback, proxy switching, recovery and rejection passed';
}
module.exports = exercise;
if (require.main === module) exercise().then(console.log).catch(error => { console.error(error); process.exitCode = 1; });
