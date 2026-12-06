'use strict';

// Isolated end-to-end exercise using a real installer and local response fixtures.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { Readable } = require('node:stream');
const { UpdateService } = require('./update-service');
const { splitInstaller } = require('../release-operations/split-installer.cjs');

(async () => {
  const installer = process.argv[2];
  const output = process.argv[3];
  if (!installer || !output) throw new Error('用法：node gitee-large-file-smoke.js <安装包.exe> <隔离测试目录>');
  const partsDir = path.join(output, 'parts');
  const split = splitInstaller(installer, partsDir);
  const version = split.name.match(/^LifeAfterLauncher-Setup-(.+)\.exe$/i)[1];
  const repo = 'byssfz04/lifeafter-graphics-launcher';
  const assetBase = `https://gitee.com/${repo}/releases/download/v${version}`;
  const assets = [...split.parts.map(part => ({ name: part.name, browser_download_url: `${assetBase}/${part.name}` })),
    { name: 'SHA256SUMS.txt', browser_download_url: `${assetBase}/SHA256SUMS.txt` },
    { name: 'PARTS.txt', browser_download_url: `${assetBase}/PARTS.txt` }];
  const fetchImpl = async url => {
    url = String(url);
    if (url.startsWith('https://gitee.com/api/v5/')) return new Response(JSON.stringify([{ tag_name: `v${version}`, assets }]));
    const name = decodeURIComponent(new URL(url).pathname.split('/').at(-1));
    const file = path.join(partsDir, name);
    const stat = fs.statSync(file);
    return new Response(Readable.toWeb(fs.createReadStream(file)), { headers: { 'content-length': String(stat.size) } });
  };
  const service = new UpdateService({ currentVersion: '0.0.0', repo: 'chincika/lifeafter-graphics-launcher',
    giteeRepo: repo, source: 'gitee', installKind: 'installed', dataDir: path.join(output, 'data'), fetchImpl });
  const release = await service.check();
  assert.equal(release.ok, true, JSON.stringify(release));
  assert.equal(release.expectedDigest, split.sha256);
  const result = await service.download(release.asset, release.expectedDigest, version);
  assert.equal(result.ok, true, JSON.stringify(result));
  assert.equal(fs.statSync(result.path).size, split.size);
  assert.equal(result.digest, split.sha256);
  const report = { version, bytes: split.size, parts: split.parts, sha256: split.sha256, assembled: result.path, ok: true };
  fs.writeFileSync(path.join(output, 'result.json'), `${JSON.stringify(report, null, 2)}\n`);
  console.log(JSON.stringify(report, null, 2));
})().catch(error => { console.error(error); process.exitCode = 1; });
