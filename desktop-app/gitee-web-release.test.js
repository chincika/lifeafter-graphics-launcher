'use strict';

const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { UpdateService } = require('./update-service');

const repo = 'byssfz04/lifeafter-graphics-launcher';
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'lifeafter-gitee-web-'));
const bytes = Buffer.from('verified Gitee installer in two pieces');
const digest = crypto.createHash('sha256').update(bytes).digest('hex').toUpperCase();
const parts = [bytes.subarray(0, 17), bytes.subarray(17)];

function fixture(version, { preview = false, missingTail = false } = {}) {
  const tag = `v${version}`;
  const installer = `LifeAfterLauncher-Setup-${version}.exe`;
  const base = `https://gitee.com/${repo}/releases/download/${tag}`;
  const names = [`${installer}.part001`, ...(missingTail ? [] : [`${installer}.part002`]), 'PARTS.txt', 'SHA256SUMS.txt'];
  return { tag: { name: tag }, release: { is_prerelease: preview, description: `Notes ${tag}`,
    attach_files: names.map(name => ({ name, cli_download_url: `${base}/${name}`, censor_failed: false })) } };
}

function createService(pages, { api = null, corrupt = false } = {}) {
  const requests = [];
  const fetchImpl = async input => {
    const url = String(input); requests.push(url);
    if (url.startsWith(`https://gitee.com/${repo}/releases.json`)) {
      const page = Number(new URL(url).searchParams.get('page'));
      const body = pages[page - 1];
      return body === null ? new Response('', { status: 503 }) : new Response(JSON.stringify(body || { releases: [], count: 0 }));
    }
    if (url.startsWith('https://gitee.com/api/v5/')) return api === null
      ? new Response('403 Forbidden (Rate Limit Exceeded)', { status: 403 }) : new Response(JSON.stringify(api));
    if (url.endsWith('/PARTS.txt')) return new Response(`LifeAfterLauncher-Setup-3.3.7.exe 2 ${bytes.length}\n`);
    if (url.endsWith('/SHA256SUMS.txt')) return new Response(`${digest}  LifeAfterLauncher-Setup-3.3.7.exe\n`);
    if (url.endsWith('.part001')) return new Response(parts[0]);
    if (url.endsWith('.part002')) return new Response(corrupt ? Buffer.from('corrupt') : parts[1]);
    throw new Error(`Unexpected request ${url}`);
  };
  return { requests, service: new UpdateService({ currentVersion: '3.2.5', repo: 'chincika/lifeafter-graphics-launcher',
    giteeRepo: repo, installKind: 'installed', source: 'gitee', dataDir: path.join(root, crypto.randomUUID()), fetchImpl }) };
}

(async () => {
  const preview = fixture('3.4.0', { preview: true });
  const incomplete = fixture('3.3.8', { missingTail: true });
  const complete = fixture('3.3.7');
  const pages = [{ releases: [preview, incomplete], count: 3 }, { releases: [complete], count: 3 }];
  const direct = createService(pages);
  const checked = await direct.service.check();
  assert.equal(checked.ok, true, JSON.stringify(checked));
  assert.equal(checked.release.tag_name, 'v3.3.7');
  assert.equal(checked.expectedDigest, digest);
  assert.equal(checked.asset.parts.length, 2);
  assert.ok(direct.requests.some(url => url.includes('page=2')));
  assert.equal(direct.requests.some(url => url.includes('/api/v5/') || url.includes('github.com')), false);
  const downloaded = await direct.service.download(checked.asset, checked.expectedDigest, '3.3.7');
  assert.equal(downloaded.ok, true, JSON.stringify(downloaded));
  assert.deepEqual(fs.readFileSync(downloaded.path), bytes);

  const bad = createService(pages, { corrupt: true });
  const badCheck = await bad.service.check();
  assert.equal((await bad.service.download(badCheck.asset, badCheck.expectedDigest, '3.3.7')).ok, false);

  const wrongUrl = fixture('3.3.7');
  wrongUrl.release.attach_files[0].cli_download_url = `https://gitee.com/${repo}/releases/download/v3.3.6/other.exe`;
  const untrusted = createService([{ releases: [wrongUrl], count: 1 }]);
  assert.equal((await untrusted.service.check()).ok, false);
  assert.equal(untrusted.requests.some(url => url.endsWith('/other.exe')), false);

  const missingPreviewFlag = fixture('3.3.7');
  delete missingPreviewFlag.release.is_prerelease;
  assert.equal((await createService([{ releases: [missingPreviewFlag], count: 1 }]).service.check()).ok, false);
  const blocked = fixture('3.3.7');
  blocked.release.attach_files[0].censor_failed = true;
  assert.equal((await createService([{ releases: [blocked], count: 1 }]).service.check()).ok, false);

  const incompleteList = createService([{ releases: [complete], count: 2 }, { releases: [], count: 2 }]);
  const listResult = await incompleteList.service.check();
  assert.equal(listResult.ok, false);
  assert.match(listResult.error, /不完整.*403/);

  const apiRelease = { tag_name: 'v3.3.7', prerelease: false, assets: complete.release.attach_files.map(file =>
    ({ name: file.name, browser_download_url: file.cli_download_url })) };
  const apiFallback = createService([null], { api: [apiRelease] });
  assert.equal((await apiFallback.service.check()).ok, true);
  assert.ok(apiFallback.requests.some(url => url.includes('/api/v5/')));
  console.log('Gitee public website release fallback tests passed');
})().catch(error => { console.error(error); process.exitCode = 1; });
