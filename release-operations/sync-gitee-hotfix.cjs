'use strict';

// Mirrors signed, immutable component assets first and mutable feed files last.
// It is run by GitHub Actions and never receives the offline signing key.
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const { GiteeReleaseSync } = require('./sync-gitee.cjs');
const { verifyHotfixEnvelope } = require('./hotfix-feed-verifier.cjs');
const trustedKey = require('../desktop-app/component-public-key');

const TAG = 'launcher-components';
const FEEDS = [{ name: 'components.json', profile: 'components' }, { name: 'updater.json', profile: 'updater' }];
const MAX_MANIFEST = 512 * 1024;
const MAX_ASSET = 80 * 1024 * 1024;

class GiteeHotfixSync {
  constructor({ transport, tempDir, publicKey = trustedKey }) {
    if (!transport || !tempDir) throw new Error('缺少热修复同步配置。');
    this.transport = transport;
    this.tempDir = tempDir;
    this.publicKey = publicKey;
  }
  async readAsset(asset, maxSize, expected) {
    const size = Number(asset?.size);
    if (!Number.isSafeInteger(size) || size < 1 || size > maxSize || (expected && size !== expected.size)) throw new Error('GitHub 热修复资产大小无效。');
    const url = this.transport.assetUrl(asset.browser_download_url, 'github', TAG);
    const response = await this.transport.request(url, {}, 'GitHub 热修复资产');
    if (!response.body) throw new Error('热修复资产为空。');
    const chunks = []; let total = 0;
    for await (const chunk of response.body) {
      const bytes = Buffer.from(chunk); total += bytes.length;
      if (total > size || total > maxSize) throw new Error('热修复资产超过声明大小。');
      chunks.push(bytes);
    }
    const bytes = Buffer.concat(chunks);
    if (total !== size) throw new Error('热修复资产大小不完整。');
    const digest = crypto.createHash('sha256').update(bytes).digest('hex').toUpperCase();
    if (expected && digest !== expected.sha256.toUpperCase()) throw new Error('热修复资产摘要不匹配。');
    return { bytes, digest };
  }
  async run() {
    const release = await this.transport.githubJson(`/releases/tags/${TAG}`);
    if (!release || release.tag_name !== TAG || release.draft || !release.prerelease || !Array.isArray(release.assets)) throw new Error('GitHub 热修复发行版无效。');
    const githubAssets = new Map();
    for (const item of release.assets) {
      if (githubAssets.has(item.name)) throw new Error('GitHub 热修复资产重名。');
      githubAssets.set(item.name, item);
    }
    const manifests = [], referenced = new Map();
    for (const { name, profile } of FEEDS) {
      const asset = githubAssets.get(name);
      if (!asset) continue;
      const downloaded = await this.readAsset(asset, MAX_MANIFEST);
      const envelope = JSON.parse(downloaded.bytes.toString('utf8'));
      const { feed } = verifyHotfixEnvelope(envelope, this.publicKey, profile);
      manifests.push({ name, profile, sequence: feed.sequence, bytes: downloaded.bytes, digest: downloaded.digest });
      for (const component of feed.components) for (const file of component.files || []) {
        const assetName = new URL(file.url).pathname.split('/').pop();
        if (!/^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/.test(assetName) || FEEDS.some(item => item.name === assetName) ||
            !assetName.toLowerCase().includes(file.sha256.slice(0, 16).toLowerCase())) throw new Error('热修复资产名必须包含摘要前 16 位。');
        const old = referenced.get(assetName);
        if (old && (old.sha256.toUpperCase() !== file.sha256.toUpperCase() || old.size !== file.size)) throw new Error('热修复资产名称冲突。');
        referenced.set(assetName, file);
      }
    }
    if (!manifests.length) throw new Error('GitHub 尚无签名热修复清单。');
    fs.mkdirSync(this.tempDir, { recursive: true });
    const output = path.join(this.tempDir, `sync-${crypto.randomBytes(8).toString('hex')}`);
    fs.mkdirSync(output);
    for (const [name, expected] of referenced) {
      const asset = githubAssets.get(name);
      if (!asset) throw new Error(`缺少热修复资产：${name}`);
      const downloaded = await this.readAsset(asset, MAX_ASSET, expected);
      fs.writeFileSync(path.join(output, name), downloaded.bytes, { flag: 'wx' });
    }
    for (const item of manifests) fs.writeFileSync(path.join(output, item.name), item.bytes, { flag: 'wx' });
    const releases = await this.transport.listReleases();
    let target = releases.find(item => item.tag_name === TAG);
    if (!target) target = await this.transport.createRelease({ tag_name: TAG, name: '启动器组件热修复', body: '签名组件和更新器热修复。' });
    if (!Number.isSafeInteger(Number(target?.id)) || Number(target.id) <= 0 || !target.prerelease) throw new Error('Gitee 热修复发行版无效。');
    for (const name of referenced.keys()) await this.transport.uploadFile(target, path.join(output, name), name);
    for (const item of manifests) {
      const archiveName = `${item.profile}-feed-${item.sequence}-${item.digest.slice(0, 16).toLowerCase()}.json`;
      const archive = path.join(output, archiveName);
      fs.writeFileSync(archive, item.bytes, { flag: 'wx' });
      await this.transport.uploadFile(target, archive, archiveName);
      const existing = (await this.transport.attachments(target.id)).get(item.name);
      if (existing) {
        if (!Number.isSafeInteger(Number(existing.id)) || Number(existing.id) <= 0) throw new Error('Gitee 清单附件 ID 无效。');
        await this.transport.giteeJson(`/releases/${target.id}/attach_files/${existing.id}`, 'DELETE', {});
      }
      await this.transport.uploadFile(target, path.join(output, item.name), item.name);
    }
    return { tag: TAG, feeds: manifests.map(item => ({ name: item.name, sequence: item.sequence })), assets: referenced.size };
  }
}

if (require.main === module) {
  (async () => {
    if (process.env.GITHUB_REPOSITORY !== 'chincika/lifeafter-graphics-launcher') throw new Error('当前 GitHub 仓库不匹配。');
    const tempDir = path.join(process.env.RUNNER_TEMP || process.env.TEMP || '', 'lifeafter-hotfix-sync');
    const transport = new GiteeReleaseSync({ githubToken: process.env.GITHUB_TOKEN, giteeToken: process.env.GITEE_TOKEN, tempDir });
    console.log(JSON.stringify(await new GiteeHotfixSync({ transport, tempDir }).run()));
  })().catch(error => { console.error(error?.message || String(error)); process.exitCode = 1; });
}

module.exports = { GiteeHotfixSync, FEEDS, TAG };
