'use strict';

// Read-only end-to-end check from a clean server, using no Gitee credentials.
const fs = require('node:fs');
const path = require('node:path');
const { UpdateService } = require('../desktop-app/update-service');

const githubRepo = 'chincika/lifeafter-graphics-launcher';
const giteeRepo = 'byssfz04/lifeafter-graphics-launcher';
const temp = path.join(process.env.RUNNER_TEMP || process.env.TEMP || '', 'lifeafter-public-update-check');

async function githubJson(suffix) {
  const response = await fetch(`https://api.github.com/repos/${githubRepo}${suffix}`, {
    headers: { Accept:'application/vnd.github+json', 'User-Agent':'lifeafter-public-update-check',
      ...(process.env.GITHUB_TOKEN ? { Authorization:`Bearer ${process.env.GITHUB_TOKEN}` } : {}) },
    signal:AbortSignal.timeout(30000)
  });
  if (!response.ok) throw new Error(`GitHub 请求失败：HTTP ${response.status}`);
  return response.json();
}

(async () => {
  if (!process.env.RUNNER_TEMP && !process.env.TEMP) throw new Error('缺少隔离的临时目录。');
  fs.mkdirSync(temp, { recursive:true });
  const latest = await githubJson('/releases/latest');
  if (!latest || latest.draft || latest.prerelease || !/^v\d+\.\d+\.\d+$/.test(latest.tag_name)) {
    throw new Error('GitHub 最新正式版本无效。');
  }
  const installerName = `LifeAfterLauncher-Setup-${latest.tag_name.slice(1)}.exe`;
  const githubAsset = (latest.assets || []).find(item => item.name === installerName);
  const githubDigest = String(githubAsset?.digest || '').match(/^sha256:([a-f0-9]{64})$/i)?.[1]?.toUpperCase();
  if (!githubDigest) throw new Error('GitHub 安装包缺少校验值。');
  const oldSource = await githubJson('/contents/desktop-app/update-service.js?ref=v3.2.5');
  if (oldSource.encoding !== 'base64' || !oldSource.content) throw new Error('无法读取 3.2.5 更新器。');
  const oldFile = path.join(temp, 'update-service-v3.2.5.js');
  fs.writeFileSync(oldFile, Buffer.from(oldSource.content.replace(/\s/g, ''), 'base64'));
  const OldUpdateService = require(oldFile).UpdateService;
  const checks = {};
  let service; let release;
  for (const [name, Type] of [['3.2.5', OldUpdateService], ['3.3.6', UpdateService]]) {
    let next = 10;
    const instance = new Type({ currentVersion:'3.2.5', repo:githubRepo, giteeRepo,
      source:'gitee', installKind:'installed', dataDir:path.join(temp, name), fetchImpl:globalThis.fetch,
      onStateChanged:state => {
        if (state.phase === 'downloading' && state.progress >= next) {
          console.log(`Gitee 下载进度 ${state.progress}%`); next += 10;
        }
      } });
    const result = await instance.check();
    if (!result.ok || !result.updateAvailable || result.release?.tag_name !== latest.tag_name ||
        result.expectedDigest !== githubDigest || !result.asset?.parts?.length) {
      throw new Error(`${name} 更新器未找到完整的 Gitee 最新版：${result.error || result.state?.message || '内容不匹配'}`);
    }
    checks[name] = { tag:result.release.tag_name, parts:result.asset.parts.length };
    if (name === '3.3.6') { service = instance; release = result; }
  }
  const download = await service.download(release.asset, release.expectedDigest, latest.tag_name.slice(1));
  if (!download.ok || download.digest !== githubDigest || fs.statSync(download.path).size !== Number(githubAsset.size)) {
    throw new Error(`Gitee 安装包下载失败：${download.error || '大小或校验值不一致'}`);
  }
  console.log(JSON.stringify({ ok:true, checks, bytes:fs.statSync(download.path).size, sha256:download.digest }));
})().catch(error => { console.error(error?.message || String(error)); process.exitCode = 1; });
