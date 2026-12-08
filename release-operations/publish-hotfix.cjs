'use strict';

// Publishes an already signed feed; the private signing key is never read here.
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const { verifyEnvelope } = require('../desktop-app/component-hotfix');
const trustedKey = require('../desktop-app/component-public-key');

const REPO = 'chincika/lifeafter-graphics-launcher';
const TAG = 'launcher-components';
function sha(bytes) { return crypto.createHash('sha256').update(bytes).digest('hex').toUpperCase(); }
function defaultRunner(args) {
  const result = spawnSync('gh', args, { encoding: 'utf8', windowsHide: true, maxBuffer: 4 * 1024 * 1024 });
  if (result.error) throw result.error;
  return { status: result.status, stdout: result.stdout || '', stderr: result.stderr || '' };
}

class HotfixPublisher {
  constructor({ profile, manifestFile, assetsDir, workDir, publicKey = trustedKey, runner = defaultRunner }) {
    if (!['components', 'updater'].includes(profile)) throw new Error('热修复通道无效。');
    this.profile = profile;
    this.manifestFile = path.resolve(manifestFile);
    this.assetsDir = path.resolve(assetsDir);
    this.workDir = path.resolve(workDir);
    if (process.platform === 'win32' && [this.manifestFile, this.assetsDir, this.workDir].some(item => !/^E:\\/i.test(item))) {
      throw new Error('清单、资产与临时目录须位于 E 盘。');
    }
    this.publicKey = publicKey;
    this.runner = runner;
  }
  gh(args, { missing = false } = {}) {
    const result = this.runner(args);
    if (result.status === 0) return result.stdout;
    if (missing && /(?:HTTP 404|not found)/i.test(`${result.stderr}\n${result.stdout}`)) return null;
    throw new Error(`GitHub 命令失败：${String(result.stderr || result.stdout).trim().slice(0, 500)}`);
  }
  release() {
    const output = this.gh(['api', `repos/${REPO}/releases/tags/${TAG}`], { missing: true });
    return output === null ? null : JSON.parse(output);
  }
  async run() {
    const manifest = fs.readFileSync(this.manifestFile);
    const verified = verifyEnvelope(JSON.parse(manifest.toString('utf8')), this.publicKey, this.profile);
    const feed = verified.feed;
    const feedName = this.profile === 'updater' ? 'updater.json' : 'components.json';
    const localAssets = new Map();
    for (const component of feed.components) for (const item of component.files || []) {
      const name = new URL(item.url).pathname.split('/').pop();
      if (!/^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/.test(name) || !name.toLowerCase().includes(item.sha256.slice(0, 16).toLowerCase())) {
        throw new Error('热修复资产名必须包含摘要前 16 位。');
      }
      const file = path.join(this.assetsDir, name);
      const stat = fs.lstatSync(file);
      if (!stat.isFile() || stat.isSymbolicLink() || stat.size !== item.size || sha(fs.readFileSync(file)) !== item.sha256.toUpperCase()) {
        throw new Error(`热修复资产不匹配：${name}`);
      }
      const previous = localAssets.get(name);
      if (previous && previous.digest !== item.sha256.toUpperCase()) throw new Error('热修复资产名称冲突。');
      localAssets.set(name, { file, digest: item.sha256.toUpperCase(), size: item.size });
    }
    fs.mkdirSync(this.workDir, { recursive: true });
    const stage = fs.mkdtempSync(path.join(this.workDir, 'hotfix-publish-'));
    const stagedFeed = path.join(stage, feedName);
    fs.writeFileSync(stagedFeed, manifest, { flag: 'wx' });
    let remote = this.release();
    if (!remote) {
      this.gh(['release', 'create', TAG, '--repo', REPO, '--draft', '--prerelease', '--target', 'master',
        '--title', '启动器组件热修复', '--notes', '签名组件和更新器热修复。']);
      remote = this.release();
    }
    if (!remote || remote.tag_name !== TAG || !remote.prerelease || !Array.isArray(remote.assets)) throw new Error('GitHub 热修复发行版无效。');
    const remoteAssets = new Map(remote.assets.map(item => [item.name, item]));
    if (remoteAssets.size !== remote.assets.length) throw new Error('GitHub 热修复附件重名。');
    const old = remoteAssets.get(feedName);
    let unchanged = false;
    if (old) {
      const previousDir = path.join(stage, 'previous'); fs.mkdirSync(previousDir);
      this.gh(['release', 'download', TAG, '--repo', REPO, '--pattern', feedName, '--dir', previousDir]);
      const previous = verifyEnvelope(JSON.parse(fs.readFileSync(path.join(previousDir, feedName), 'utf8')), this.publicKey, this.profile);
      if (feed.sequence < previous.feed.sequence || (feed.sequence === previous.feed.sequence && verified.payloadHash !== previous.payloadHash)) {
        throw new Error('热修复清单序号回退或冲突。');
      }
      unchanged = feed.sequence === previous.feed.sequence;
    }
    for (const [name, item] of localAssets) {
      const existing = remoteAssets.get(name);
      if (existing) {
        if (Number(existing.size) !== item.size || String(existing.digest || '').toUpperCase() !== `SHA256:${item.digest}`) {
          throw new Error(`GitHub 已有同名但无法确认的资产：${name}`);
        }
      } else this.gh(['release', 'upload', TAG, item.file, '--repo', REPO]);
    }
    const archiveName = `${this.profile}-feed-${feed.sequence}-${sha(manifest).slice(0, 16).toLowerCase()}.json`;
    const archive = path.join(stage, archiveName);
    fs.writeFileSync(archive, manifest, { flag: 'wx' });
    const existingArchive = remoteAssets.get(archiveName);
    if (existingArchive) {
      if (String(existingArchive.digest || '').toUpperCase() !== `SHA256:${sha(manifest)}`) throw new Error('GitHub 已有同名但摘要不同的清单归档。');
    } else this.gh(['release', 'upload', TAG, archive, '--repo', REPO]);
    if (!unchanged) this.gh(['release', 'upload', TAG, stagedFeed, '--repo', REPO, '--clobber']);
    if (remote.draft) this.gh(['release', 'edit', TAG, '--repo', REPO, '--draft=false', '--prerelease', '--latest=false']);
    try { this.gh(['workflow', 'run', 'sync-gitee-hotfix.yml', '--repo', REPO, '--ref', 'master']); }
    catch (error) { throw new Error(`GitHub 热修复已上传，但 Gitee 同步未发起：${error.message}`); }
    return { github: `https://github.com/${REPO}/releases/tag/${TAG}`, profile: this.profile,
      sequence: feed.sequence, giteeSyncStarted: true, waitedForGitee: false };
  }
}

if (require.main === module) {
  const [profile, manifestFile, assetsDir, workDir] = process.argv.slice(2);
  if (!profile || !manifestFile || !assetsDir || !workDir) {
    console.error('用法：node publish-hotfix.cjs <components|updater> <签名清单.json> <资产目录> <E盘临时目录>');
    process.exitCode = 1;
  } else {
    new HotfixPublisher({ profile, manifestFile, assetsDir, workDir }).run()
      .then(result => console.log(JSON.stringify(result)))
      .catch(error => { console.error(error?.message || String(error)); process.exitCode = 1; });
  }
}

module.exports = { HotfixPublisher };
