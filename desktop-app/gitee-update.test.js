'use strict';

const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { UpdateService } = require('./update-service');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'lifeafter-gitee-update-'));
const version = '3.2.6';
const name = `LifeAfterLauncher-Setup-${version}.exe`;
const data = Buffer.from('a complete installer represented by two chunks');
const digest = crypto.createHash('sha256').update(data).digest('hex').toUpperCase();
const partData = [data.subarray(0, 24), data.subarray(24)];
const base = 'https://gitee.com/byssfz04/lifeafter-graphics-launcher/releases/download/v3.2.6';
const release = {
  tag_name: `v${version}`, html_url: 'https://gitee.com/byssfz04/lifeafter-graphics-launcher/releases/tag/v3.2.6',
  body: '测试更新说明', assets: [
    { name: `${name}.part002`, browser_download_url: `${base}/${name}.part002` },
    { name: 'SHA256SUMS.txt', browser_download_url: `${base}/SHA256SUMS.txt` },
    { name: 'PARTS.txt', browser_download_url: `${base}/PARTS.txt` },
    { name: `${name}.part001`, browser_download_url: `${base}/${name}.part001` }
  ]
};
const binary = bytes => new Response(bytes, { headers: { 'content-length': String(bytes.length) } });
function fakeFetch({ githubStatus = 403, githubDownloadStatus = 200, giteeStatus = 200, giteeRelease = release, giteeDigest = digest, corrupt = false } = {}) {
  const requests = [];
  const fetchImpl = async url => {
    url = String(url); requests.push(url);
    if (url.includes('api.github.com/')) {
      if (githubStatus !== 200) return new Response('', { status: githubStatus });
      return new Response(JSON.stringify({ tag_name: `v${version}`, body: '测试更新说明', assets: [
        { name, size: data.length, digest: `sha256:${digest}`, browser_download_url: `https://github.com/example/release/${name}` }
      ] }));
    }
    if (url.startsWith('https://github.com/')) {
      if (githubDownloadStatus !== 200) return new Response('', { status: githubDownloadStatus });
      return binary(data);
    }
    if (url.startsWith('https://gitee.com/api/v5/')) return giteeStatus === 200
      ? new Response(JSON.stringify(Array.isArray(giteeRelease) ? giteeRelease : [giteeRelease])) : new Response('', { status: giteeStatus });
    if (url.endsWith('/SHA256SUMS.txt')) return new Response(`${giteeDigest}  ${name}\n`);
    if (url.endsWith('/PARTS.txt')) return new Response(`${name} 2 ${data.length}\n`);
    if (url.endsWith('.part001')) return binary(partData[0]);
    if (url.endsWith('.part002')) return binary(corrupt ? Buffer.from('wrong bytes') : partData[1]);
    throw new Error(`Unexpected request ${url}`);
  };
  return { fetchImpl, requests };
}
function service(source, mock, subdir) {
  return new UpdateService({ currentVersion: '3.2.5', repo: 'chincika/lifeafter-graphics-launcher',
    giteeRepo: 'byssfz04/lifeafter-graphics-launcher', installKind: 'installed', source,
    dataDir: path.join(root, subdir), fetchImpl: mock.fetchImpl });
}

(async () => {
  const gitee = fakeFetch();
  const direct = service('gitee', gitee, 'direct');
  const checked = await direct.check();
  assert.equal(checked.ok, true, JSON.stringify(checked));
  assert.equal(checked.updateAvailable, true);
  assert.equal(checked.release.tag_name, `v${version}`);
  assert.equal(checked.asset.name, name);
  assert.equal(checked.expectedDigest, digest);
  assert.equal(gitee.requests.some(url => url.includes('github.com')), false);
  const result = await direct.download(checked.asset, checked.expectedDigest, version);
  assert.equal(result.ok, true, JSON.stringify(result));
  assert.deepEqual(fs.readFileSync(result.path), data);
  assert.ok(gitee.requests.indexOf(`${base}/${name}.part001`) < gitee.requests.indexOf(`${base}/${name}.part002`));

  const autoCheckMock = fakeFetch();
  const autoCheck = service('auto', autoCheckMock, 'auto-check');
  const fallbackCheck = await autoCheck.check();
  assert.equal(fallbackCheck.ok, true, JSON.stringify(fallbackCheck));
  assert.equal((await autoCheck.download(fallbackCheck.asset, fallbackCheck.expectedDigest, version)).ok, true);
  assert.equal(autoCheckMock.requests.some(url => url.includes('api.github.com')), true);
  assert.equal(autoCheckMock.requests.some(url => url.includes('gitee.com/api/')), true);

  const autoDownloadMock = fakeFetch({ githubStatus: 200, githubDownloadStatus: 503 });
  const autoDownload = service('auto', autoDownloadMock, 'auto-download');
  const fromGithub = await autoDownload.check();
  assert.equal(fromGithub.ok, true);
  const fallbackDownload = await autoDownload.download(fromGithub.asset, fromGithub.expectedDigest, version);
  assert.equal(fallbackDownload.ok, true, JSON.stringify(fallbackDownload));
  assert.deepEqual(fs.readFileSync(fallbackDownload.path), data);
  assert.equal(autoDownloadMock.requests.some(url => url.includes('gitee.com/api/')), true);

  const explicitGithubMock = fakeFetch();
  const explicitGithub = service('github', explicitGithubMock, 'github-only');
  assert.equal((await explicitGithub.check()).ok, false);
  assert.equal(explicitGithubMock.requests.some(url => url.includes('gitee.com')), false);

  const explicitGiteeMock = fakeFetch({ giteeStatus: 503 });
  const explicitGitee = service('gitee', explicitGiteeMock, 'gitee-only-failure');
  const explicitGiteeResult = await explicitGitee.check();
  assert.equal(explicitGiteeResult.ok, false);
  assert.match(explicitGiteeResult.error, /Gitee.*503/);
  assert.equal(explicitGiteeMock.requests.some(url => url.includes('github.com')), false);

  const damagedMock = fakeFetch({ corrupt: true });
  const damaged = service('gitee', damagedMock, 'damaged');
  const damagedCheck = await damaged.check();
  const damagedDownload = await damaged.download(damagedCheck.asset, damagedCheck.expectedDigest, version);
  assert.equal(damagedDownload.ok, false);
  assert.equal(fs.existsSync(path.join(root, 'damaged', 'updates', `v${version}`, name)), false);

  const missing = { ...release, assets: release.assets.filter(item => !item.name.endsWith('.part001')) };
  const missingService = service('gitee', fakeFetch({ giteeRelease: missing }), 'missing');
  assert.equal((await missingService.check()).ok, false);

  const missingTail = { ...release, assets: release.assets.filter(item => !item.name.endsWith('.part002')) };
  const tailService = service('gitee', fakeFetch({ giteeRelease: missingTail }), 'missing-tail');
  const tailCheck = await tailService.check();
  assert.equal(tailCheck.ok, false);
  assert.equal(fs.existsSync(path.join(root, 'missing-tail', 'updates', `v${version}`, name)), false);

  const wrongHost = { ...release, assets: release.assets.map(item => item.name.endsWith('.part001')
    ? { ...item, browser_download_url: 'https://example.invalid/not-a-gitee-asset' } : item) };
  const wrongHostService = service('gitee', fakeFetch({ giteeRelease: wrongHost }), 'wrong-host');
  assert.match((await wrongHostService.check()).error, /附件完整/);

  const mismatchMock = fakeFetch({ githubStatus: 200, githubDownloadStatus: 503, giteeDigest: '0'.repeat(64) });
  const mismatch = service('auto', mismatchMock, 'mismatch');
  const mismatchCheck = await mismatch.check();
  assert.equal((await mismatch.download(mismatchCheck.asset, mismatchCheck.expectedDigest, version)).ok, false);
  assert.equal(mismatchMock.requests.some(url => url.endsWith('.part001')), false);
  console.log('Gitee source selection and multipart update tests passed');
})().catch(error => { console.error(error); process.exitCode = 1; });
