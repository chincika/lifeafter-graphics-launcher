'use strict';

// Runs in GitHub Actions. Only release attachments are mirrored to Gitee.
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const { Readable } = require('node:stream');
const { splitInstaller } = require('./split-installer.cjs');
const { digestFromText, isNewerVersion, selectGiteeInstallerAsset, splitIndexFromText } = require('../desktop-app/update-service.js');

const GITHUB_REPO = 'chincika/lifeafter-graphics-launcher';
const GITEE_REPO = 'byssfz04/lifeafter-graphics-launcher';
const RETAIN = 5;
const MIN_RETAIN = 3;
const UPLOAD_CONCURRENCY = 4;
const SOFT_CAPACITY = 900000000;
const STABLE_TAG = /^v(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)\.(?:0|[1-9]\d*)$/;
const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
const normalizeNotes = value => String(value || '').replace(/\r\n/g, '\n').trim();

class HttpError extends Error {
  constructor(label, status) { super(`${label}: HTTP ${status}`); this.status = status; }
}

class GiteeReleaseSync {
  constructor(options) {
    this.fetch = options.fetchImpl || globalThis.fetch;
    this.githubToken = String(options.githubToken || '');
    this.giteeToken = String(options.giteeToken || '');
    this.tempDir = options.tempDir;
    this.partSize = options.partSize;
    this.capacityLimit = options.capacityLimit ?? SOFT_CAPACITY;
    this.requestTimeoutMs = options.requestTimeoutMs ?? 900000;
    this.maxAttempts = options.maxAttempts ?? 3;
    this.sleep = options.sleep || wait;
    this.log = options.log || console.log;
    if (!this.giteeToken) throw new Error('缺少 GITEE_TOKEN，请在 GitHub Actions Secrets 中配置。');
    if (!this.tempDir) throw new Error('缺少任务临时目录。');
    this.giteeBase = `https://gitee.com/api/v5/repos/${GITEE_REPO}`;
    this.githubBase = `https://api.github.com/repos/${GITHUB_REPO}`;
  }

  async retry(label, action) {
    let last;
    for (let attempt = 1; attempt <= this.maxAttempts; attempt++) {
      try { return await action(); }
      catch (error) {
        last = error;
        if (attempt === this.maxAttempts || (error.status && error.status !== 429 && error.status < 500)) break;
        const reason = error?.status ? `HTTP ${error.status}` : String(error?.name || 'Error');
        this.log(`${label}失败（${reason}），正在重试 (${attempt}/${this.maxAttempts})`);
        await this.sleep(attempt * 1500);
      }
    }
    throw last;
  }

  async request(url, options = {}, label = '请求') {
    const response = await this.fetch(url, { ...options, redirect: 'follow', signal: AbortSignal.timeout(this.requestTimeoutMs) });
    if (!response.ok) throw new HttpError(label, response.status);
    return response;
  }

  async githubJson(suffix) {
    const headers = { Accept: 'application/vnd.github+json', 'User-Agent': 'lifeafter-gitee-sync',
      'X-GitHub-Api-Version': '2022-11-28', ...(this.githubToken ? { Authorization: `Bearer ${this.githubToken}` } : {}) };
    return this.retry('读取 GitHub', async () => (await this.request(`${this.githubBase}${suffix}`, { headers }, 'GitHub')).json());
  }

  async giteeJson(suffix, method = 'GET', data) {
    const headers = { Accept: 'application/json', 'User-Agent': 'lifeafter-gitee-sync', Authorization: `Bearer ${this.giteeToken}` };
    let body;
    if (data) { headers['Content-Type'] = 'application/json'; body = JSON.stringify({ ...data, access_token: this.giteeToken }); }
    const response = await this.request(`${this.giteeBase}${suffix}`, { method, headers, body }, 'Gitee');
    if (response.status === 204) return null;
    const text = await response.text();
    return text ? JSON.parse(text) : null;
  }

  async listReleases() {
    const releases = [];
    for (let page = 1; page <= 100; page++) {
      const batch = await this.retry('读取 Gitee 发行列表', () => this.giteeJson(`/releases?per_page=100&page=${page}`));
      if (!Array.isArray(batch)) throw new Error('Gitee 发行列表无效。');
      releases.push(...batch);
      if (batch.length < 100) return releases;
    }
    throw new Error('Gitee 发行列表过长，停止同步。');
  }

  async attachments(id) {
    const map = new Map();
    for (let page = 1; page <= 100; page++) {
      const list = await this.retry('读取 Gitee 附件', () => this.giteeJson(`/releases/${id}/attach_files?per_page=100&page=${page}`));
      if (!Array.isArray(list)) throw new Error('Gitee 附件列表无效。');
      for (const item of list) {
        if (map.has(item.name)) throw new Error(`Gitee 发行附件重名：${item.name}`);
        map.set(item.name, item);
      }
      if (list.length < 100) return map;
    }
    throw new Error('Gitee 附件列表过长。');
  }

  assetUrl(url, provider, tag) {
    try {
      const value = new URL(url);
      const repo = provider === 'gitee' ? GITEE_REPO : GITHUB_REPO;
      const host = provider === 'gitee' ? 'gitee.com' : 'github.com';
      if (value.protocol !== 'https:' || value.hostname !== host ||
          !value.pathname.toLowerCase().startsWith(`/${repo.toLowerCase()}/releases/download/${tag.toLowerCase()}/`)) throw new Error();
      return value.toString();
    } catch { throw new Error(`${provider} 发行附件地址无效。`); }
  }

  async textAsset(asset, provider, tag) {
    const url = this.assetUrl(asset?.browser_download_url, provider, tag);
    return this.retry(`读取 ${provider} 附件`, async () => (await this.request(url, {}, provider)).text());
  }

  async downloadFile(asset, tag, file) {
    const url = this.assetUrl(asset.browser_download_url, 'github', tag);
    return this.retry('下载 GitHub 安装包', async () => {
      const response = await this.request(url, {}, 'GitHub 下载');
      if (!response.body) throw new Error('GitHub 安装包下载内容为空。');
      const out = await fs.promises.open(file, 'w');
      const hash = crypto.createHash('sha256'); let bytes = 0;
      try {
        for await (const value of Readable.fromWeb(response.body)) {
          const chunk = Buffer.from(value); bytes += chunk.length; hash.update(chunk);
          let offset = 0;
          while (offset < chunk.length) {
            const written = await out.write(chunk, offset, chunk.length - offset);
            if (!written.bytesWritten) throw new Error('安装包写入失败。');
            offset += written.bytesWritten;
          }
        }
      } finally { await out.close(); }
      return { bytes, sha256: hash.digest('hex').toUpperCase() };
    });
  }

  async remoteComplete(release, info) {
    if (!release?.id) return false;
    const files = await this.attachments(release.id);
    const asset = selectGiteeInstallerAsset({ ...release, assets: Array.from(files.values()) });
    const checksum = files.get('SHA256SUMS.txt');
    if (!asset || !checksum) return false;
    let parts = asset.parts || [asset];
    if (asset.parts) {
      const marker = files.get('PARTS.txt');
      let index;
      if (marker) index = splitIndexFromText(await this.textAsset(marker, 'gitee', info.tag), info.name);
      else if (info.tag === 'v3.2.5') index = { count: 2, size: info.size };
      if (!index || index.count !== parts.length || index.size !== info.size) return false;
    }
    if (parts.reduce((total, item) => total + (Number(item.size) || 0), 0) !== info.size) return false;
    const text = await this.textAsset(checksum, 'gitee', info.tag);
    return digestFromText(text, info.name) === info.digest;
  }

  async historicalComplete(release, files) {
    const selected = selectGiteeInstallerAsset({ ...release, assets: Array.from(files.values()) });
    const checksum = files.get('SHA256SUMS.txt');
    if (!selected || !checksum) return false;
    const digest = digestFromText(await this.textAsset(checksum, 'gitee', release.tag_name), selected.name);
    const parts = selected.parts || [selected];
    const size = parts.reduce((total, part) => total + (Number(part.size) || 0), 0);
    return Boolean(digest && size && await this.remoteComplete(release, { tag:release.tag_name, name:selected.name, size, digest }));
  }

  async createRelease(github) {
    const payload = { tag_name: github.tag_name, name: github.name || github.tag_name,
      body: github.body || '', target_commitish: 'master', prerelease: true };
    return this.retry('创建 Gitee 发行版', async () => {
      try { return await this.giteeJson('/releases', 'POST', payload); }
      catch (error) {
        const found = (await this.listReleases()).find(item => item.tag_name === github.tag_name);
        if (found) return found;
        throw error;
      }
    });
  }

  async updateRelease(release, github, prerelease) {
    return this.giteeJson(`/releases/${release.id}`, 'PATCH', { tag_name: github.tag_name,
      name: github.name || github.tag_name, body: github.body || '', prerelease });
  }

  async uploadFile(release, file, name) {
    const expectedSize = fs.statSync(file).size;
    return this.retry(`上传 ${name}`, async () => {
      const existing = (await this.attachments(release.id)).get(name);
      if (existing) {
        if (Number(existing.size) !== expectedSize) throw new Error(`已存在大小不一致的附件：${name}`);
        return;
      }
      this.log(`开始上传 ${name} (${expectedSize} 字节)`);
      const form = new FormData();
      form.set('access_token', this.giteeToken);
      form.set('file', new Blob([await fs.promises.readFile(file)]), name);
      await this.request(`${this.giteeBase}/releases/${release.id}/attach_files`, {
        method: 'POST', headers: { Authorization: `Bearer ${this.giteeToken}`, 'User-Agent': 'lifeafter-gitee-sync' }, body: form
      }, 'Gitee 上传');
      this.log(`上传完成 ${name}`);
    });
  }

  async uploadParts(release, output, parts) {
    let next = 0; let failure;
    const worker = async () => {
      while (!failure && next < parts.length) {
        const part = parts[next++];
        try { await this.uploadFile(release, path.join(output, part.name), part.name); }
        catch (error) { failure ||= error; }
      }
    };
    await Promise.all(Array.from({ length: Math.min(UPLOAD_CONCURRENCY, parts.length) }, worker));
    if (failure) throw failure;
  }

  async verifyParts(release, info) {
    const files = await this.attachments(release.id);
    const selected = selectGiteeInstallerAsset({ ...release, assets: Array.from(files.values()) });
    if (!selected?.parts || !files.has('PARTS.txt') || !files.has('SHA256SUMS.txt')) throw new Error('Gitee 分卷尚未上传完整。');
    const index = splitIndexFromText(await this.textAsset(files.get('PARTS.txt'), 'gitee', info.tag), info.name);
    const sum = digestFromText(await this.textAsset(files.get('SHA256SUMS.txt'), 'gitee', info.tag), info.name);
    if (!index || index.count !== selected.parts.length || index.size !== info.size || sum !== info.digest) throw new Error('Gitee 分卷信息不一致。');
    await this.retry('回读 Gitee 分卷', async () => {
      const hash = crypto.createHash('sha256'); let bytes = 0;
      this.log(`开始回读 Gitee 安装包（${selected.parts.length} 卷）`);
      for (const [index, part] of selected.parts.entries()) {
        const url = this.assetUrl(part.browser_download_url, 'gitee', info.tag);
        const response = await this.request(url, {}, 'Gitee 下载');
        if (!response.body) throw new Error('Gitee 分卷内容为空。');
        for await (const value of Readable.fromWeb(response.body)) { const chunk = Buffer.from(value); hash.update(chunk); bytes += chunk.length; }
        if ((index + 1) % 10 === 0 || index + 1 === selected.parts.length) this.log(`已回读 ${index + 1}/${selected.parts.length} 卷`);
      }
      if (bytes !== info.size || hash.digest('hex').toUpperCase() !== info.digest) throw new Error('Gitee 回读安装包与 GitHub 不一致。');
      this.log('Gitee 安装包回读完成');
    });
  }

  async prune(latestTag) {
    const releases = await this.listReleases();
    const managed = releases.filter(item => !item?.draft && !item?.prerelease && STABLE_TAG.test(String(item?.tag_name || '')) &&
      selectGiteeInstallerAsset(item) && (item.assets || []).some(asset => asset.name === 'SHA256SUMS.txt'))
      .sort((a, b) => isNewerVersion(a.tag_name, b.tag_name) ? -1 : isNewerVersion(b.tag_name, a.tag_name) ? 1 : 0);
    if (!managed.slice(0, RETAIN).some(item => item.tag_name === latestTag)) throw new Error('Gitee 最新发行版不在保留列表内，未清理旧版。');
    if (managed.length > RETAIN) {
      const verified = [];
      for (const release of managed) {
        if (await this.historicalComplete(release, await this.attachments(release.id))) verified.push(release);
      }
      const after = verified.filter(item => managed.slice(0, RETAIN).some(keep => keep.id === item.id));
      if (after.length < Math.min(MIN_RETAIN, verified.length)) throw new Error('清理后完整正式版不足三个，未清理旧版。');
    }
    const removed = [];
    for (const release of managed.slice(RETAIN)) {
      if (release.tag_name === latestTag || !Number.isSafeInteger(Number(release.id)) || Number(release.id) <= 0) throw new Error('Gitee 保留版本检查失败。');
      await this.giteeJson(`/releases/${release.id}`, 'DELETE', {});
      if ((await this.listReleases()).some(item => Number(item.id) === Number(release.id))) throw new Error(`Gitee 旧发行版未移除：${release.tag_name}`);
      removed.push(release.tag_name);
    }
    return removed;
  }

  async ensureCapacity(tag, existing, pendingFiles) {
    const releases = await this.listReleases();
    const filesById = new Map(); let used = 0;
    for (const release of releases) {
      if (!Number.isSafeInteger(Number(release.id)) || Number(release.id) <= 0) throw new Error('Gitee 发行版 ID 无效，无法核对容量。');
      const files = await this.attachments(release.id);
      filesById.set(String(release.id), files);
      for (const file of files.values()) {
        const size = Number(file.size);
        if (file.size == null || !Number.isSafeInteger(size) || size < 0) throw new Error('Gitee 附件大小不可用，无法核对容量。');
        used += size;
      }
    }
    const existingFiles = existing ? filesById.get(String(existing.id)) : new Map();
    if (!existingFiles) throw new Error('Gitee 当前发行版未出现在容量清单中。');
    let additional = 0;
    for (const file of pendingFiles) {
      const previous = existingFiles.get(file.name);
      if (previous && Number(previous.size) !== file.size) throw new Error(`已存在大小不一致的附件：${file.name}`);
      if (!previous) additional += file.size;
    }
    if (used + additional <= this.capacityLimit) return [];

    const complete = [];
    for (const release of releases) {
      if (release.prerelease || !STABLE_TAG.test(String(release.tag_name || ''))) continue;
      const files = filesById.get(String(release.id));
      if (await this.historicalComplete(release, files)) {
        complete.push({ release, bytes:Array.from(files.values()).reduce((total, file) => total + Number(file.size), 0) });
      }
    }
    complete.sort((a, b) => isNewerVersion(a.release.tag_name, b.release.tag_name) ? 1 : isNewerVersion(b.release.tag_name, a.release.tag_name) ? -1 : 0);
    const removed = [];
    while (used + additional > this.capacityLimit && complete.length > MIN_RETAIN) {
      const index = complete.findIndex(item => item.release.tag_name !== tag);
      if (index < 0) break;
      const [old] = complete.splice(index, 1);
      await this.giteeJson(`/releases/${old.release.id}`, 'DELETE', {});
      const remains = (await this.listReleases()).some(item => Number(item.id) === Number(old.release.id));
      if (remains) throw new Error(`Gitee 旧发行版未移除：${old.release.tag_name}`);
      used -= old.bytes; removed.push(old.release.tag_name);
      this.log(`Gitee 容量整理：移除旧版 ${old.release.tag_name}`);
    }
    if (used + additional > this.capacityLimit) throw new Error('Gitee 容量不足；保留三个正式版本后仍无法上传。');
    return removed;
  }

  async probePermissions(sampleSize = 0) {
    if (!Number.isSafeInteger(sampleSize) || sampleSize < 0 || sampleSize > 2097152) throw new Error('Gitee 测试附件大小无效。');
    const github = await this.githubJson('/releases/latest');
    const release = (await this.listReleases()).find(item => item.tag_name === github?.tag_name);
    if (!release?.id) throw new Error('Gitee 尚无可用于验证权限的对应发行版。');
    fs.mkdirSync(this.tempDir, { recursive: true });
    const name = `sync-permission-probe-${crypto.randomBytes(8).toString('hex')}.txt`;
    const file = path.join(this.tempDir, name);
    const sample = sampleSize ? 'x'.repeat(sampleSize) : 'Gitee Actions permission probe\n';
    fs.writeFileSync(file, sample, { flag: 'wx' });
    const started = Date.now();
    let failure;
    try {
      await this.uploadFile(release, file, name);
      const uploaded = (await this.attachments(release.id)).get(name);
      if (!uploaded || await this.textAsset(uploaded, 'gitee', release.tag_name) !== sample) {
        throw new Error('Gitee 权限验证附件回读失败。');
      }
    } catch (error) { failure = error; }
    try {
      const uploaded = (await this.attachments(release.id)).get(name);
      if (uploaded) {
        if (!Number.isSafeInteger(Number(uploaded.id)) || Number(uploaded.id) <= 0) throw new Error('验证附件 ID 无效。');
        await this.giteeJson(`/releases/${release.id}/attach_files/${uploaded.id}`, 'DELETE', {});
        if ((await this.attachments(release.id)).has(name)) throw new Error('验证附件尚未移除。');
      }
    } catch (error) { throw new Error(`Gitee 权限验证附件清理失败：${error.message}`); }
    if (failure) throw failure;
    return { tag: release.tag_name, bytes: Buffer.byteLength(sample), milliseconds: Date.now() - started,
      permissions: 'attachment upload and removal verified' };
  }

  async probeAssetListing(count) {
    if (!Number.isSafeInteger(count) || count < 1 || count > 60) throw new Error('Gitee 附件列表测试数量无效。');
    const github = await this.githubJson('/releases/latest');
    const release = (await this.listReleases()).find(item => item.tag_name === github?.tag_name);
    if (!release?.id || !release.prerelease) throw new Error('附件列表测试只允许使用对应的预览发行版。');
    fs.mkdirSync(this.tempDir, { recursive: true });
    const prefix = `sync-list-probe-${crypto.randomBytes(8).toString('hex')}-`;
    const parts = Array.from({ length: count }, (_, index) => ({ name: `${prefix}${String(index + 1).padStart(2, '0')}.txt` }));
    for (const part of parts) fs.writeFileSync(path.join(this.tempDir, part.name), 'list probe\n', { flag: 'wx' });
    let failure; let result;
    try {
      await this.uploadParts(release, this.tempDir, parts);
      const attachments = await this.attachments(release.id);
      const listed = (await this.listReleases()).find(item => item.id === release.id);
      const assetNames = new Set((listed?.assets || []).map(item => item.name));
      const publicList = await this.request(`${this.giteeBase}/releases?per_page=100&page=1`, {}, 'Gitee 公开发行列表');
      const publicRelease = (await publicList.json()).find(item => item.id === release.id);
      const publicNames = new Set((publicRelease?.assets || []).map(item => item.name));
      const missing = parts.filter(part => !attachments.has(part.name) || !assetNames.has(part.name) || !publicNames.has(part.name));
      if (missing.length) throw new Error(`Gitee 附件列表缺少 ${missing.length} 个测试文件。`);
      result = { tag: release.tag_name, uploaded: count, listed: count, publicListed: count };
    } catch (error) { failure = error; }
    try {
      const uploaded = await this.attachments(release.id);
      for (const part of parts) {
        const item = uploaded.get(part.name);
        if (!item) continue;
        if (!Number.isSafeInteger(Number(item.id)) || Number(item.id) <= 0) throw new Error('测试附件 ID 无效。');
        await this.giteeJson(`/releases/${release.id}/attach_files/${item.id}`, 'DELETE', {});
      }
      if (Array.from((await this.attachments(release.id)).keys()).some(name => name.startsWith(prefix))) throw new Error('测试附件尚未全部移除。');
    } catch (error) { throw new Error(`Gitee 附件列表测试清理失败：${error.message}`); }
    if (failure) throw failure;
    return result;
  }

  async run(requestedTag = '') {
    if (requestedTag && !STABLE_TAG.test(requestedTag)) return { skipped: '不是正式程序版本' };
    const github = await this.githubJson('/releases/latest');
    if (!github || github.draft || github.prerelease || !STABLE_TAG.test(String(github.tag_name || ''))) throw new Error('GitHub 最新正式发行版无效。');
    if (requestedTag && requestedTag !== github.tag_name) return { skipped: '不是 GitHub 最新正式版' };
    const tag = github.tag_name; const version = tag.slice(1);
    const name = `LifeAfterLauncher-Setup-${version}.exe`;
    const installer = (github.assets || []).find(item => item.name === name);
    const checksum = (github.assets || []).find(item => item.name === 'SHA256SUMS.txt');
    if (!installer || !checksum || !Number.isSafeInteger(Number(installer.size)) || Number(installer.size) < 1) throw new Error('GitHub 正式发行缺少安装包或校验文件。');
    const checksumText = await this.textAsset(checksum, 'github', tag);
    const digest = digestFromText(checksumText, name);
    const direct = String(installer.digest || '').match(/^sha256:([a-f0-9]{64})$/i);
    if (!digest || (direct && direct[1].toUpperCase() !== digest)) throw new Error('GitHub 安装包校验信息不一致。');
    const info = { tag, name, size: Number(installer.size), digest };
    const releases = await this.listReleases();
    if (releases.some(item => !item?.prerelease && STABLE_TAG.test(String(item?.tag_name || '')) && isNewerVersion(item.tag_name, tag))) {
      throw new Error('Gitee 存在比 GitHub 更新的正式版，停止同步和清理。');
    }
    let existing = releases.find(item => item.tag_name === tag);
    if (existing && !existing.prerelease && await this.remoteComplete(existing, info)) {
      if (existing.name !== (github.name || tag) || normalizeNotes(existing.body) !== normalizeNotes(github.body)) await this.updateRelease(existing, github, false);
      const removed = await this.prune(tag);
      return { tag, reused: true, removed };
    }

    fs.mkdirSync(this.tempDir, { recursive: true });
    const installerPath = path.join(this.tempDir, name);
    const readback = await this.downloadFile(installer, tag, installerPath);
    if (readback.bytes !== info.size || readback.sha256 !== info.digest) throw new Error('GitHub 安装包下载校验失败。');
    const output = path.join(this.tempDir, 'parts');
    const split = splitInstaller(installerPath, output, this.partSize);
    if (split.sha256 !== info.digest || split.size !== info.size) throw new Error('安装包分卷失败。');
    const originalSum = path.join(this.tempDir, 'github-SHA256SUMS.txt');
    fs.writeFileSync(originalSum, checksumText, 'utf8');
    const pending = [...split.parts, { name:'PARTS.txt', size:fs.statSync(split.partsIndex).size },
      { name:'SHA256SUMS.txt', size:fs.statSync(originalSum).size }];
    const removedForCapacity = await this.ensureCapacity(tag, existing, pending);
    if (!existing) existing = await this.createRelease(github);
    if (!existing?.id) throw new Error('Gitee 未返回发行版 ID。');
    await this.uploadParts(existing, output, split.parts);
    await this.uploadFile(existing, split.partsIndex, 'PARTS.txt');
    await this.uploadFile(existing, originalSum, 'SHA256SUMS.txt');
    await this.verifyParts(existing, info);
    await this.updateRelease(existing, github, false);
    const complete = (await this.listReleases()).find(item => item.tag_name === tag);
    if (!complete || complete.prerelease || !await this.remoteComplete(complete, info)) throw new Error('Gitee 正式发行回读失败。');
    const removed = await this.prune(tag);
    return { tag, reused: false, removedForCapacity, removed };
  }
}

if (require.main === module) {
  (async () => {
    if (process.env.GITHUB_REPOSITORY !== GITHUB_REPO) throw new Error('当前 GitHub 仓库与发布仓库不匹配。');
    const isProbe = process.env.SYNC_PROBE === 'true';
    const sync = new GiteeReleaseSync({ githubToken: process.env.GITHUB_TOKEN, giteeToken: process.env.GITEE_TOKEN,
      tempDir: path.join(process.env.RUNNER_TEMP || process.env.TEMP || '', 'lifeafter-gitee-sync'),
      ...(isProbe ? { requestTimeoutMs: 120000, maxAttempts: 1 } : {}) });
    let result;
    if (isProbe) {
      const listingCount = Number(process.env.GITEE_PROBE_LISTING || 0);
      const count = Number(process.env.GITEE_PROBE_PARALLEL || 1);
      if (!Number.isSafeInteger(count) || count < 1 || count > 4) throw new Error('Gitee 并行测试数量无效。');
      const started = Date.now();
      if (listingCount) result = await sync.probeAssetListing(listingCount);
      else {
        const outcomes = await Promise.allSettled(Array.from({ length: count },
          () => sync.probePermissions(Number(process.env.GITEE_PROBE_BYTES || 0))));
        const failure = outcomes.find(item => item.status === 'rejected');
        if (failure) throw failure.reason;
        result = { milliseconds: Date.now() - started, tests: outcomes.map(item => item.value) };
      }
    } else result = await sync.run(String(process.env.RELEASE_TAG || ''));
    console.log(JSON.stringify(result));
  })().catch(error => { console.error(error?.message || String(error)); process.exitCode = 1; });
}

module.exports = { GiteeReleaseSync, GITHUB_REPO, GITEE_REPO, RETAIN, MIN_RETAIN, STABLE_TAG };
