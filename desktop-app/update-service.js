const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { Readable } = require('node:stream');

const RANGE_SIZE = 4 * 1024 * 1024;
const SLOW_RATE = 512 * 1024;

// One meter per transfer attempt. Count network reads across all workers,
// independently of ordered writes, percentage changes and connection probes.
function createDownloadMeter(publish) {
  let bytes = 0;
  let previous = { time: performance.now(), bytes };
  let latest = previous;
  const timer = setInterval(() => {
    const now = performance.now();
    const rate = Math.round((bytes - previous.bytes) * 1000 / Math.max(1, now - previous.time));
    previous = latest;
    latest = { time: now, bytes };
    publish(rate);
  }, 500);
  return {
    add(count) { bytes += count; },
    stop() { clearInterval(timer); }
  };
}

function publicProxyAsset(asset, version, digest) {
  // Never forward API calls, signed redirect URLs, credentials or checksum files.
  const name = `LifeAfterLauncher-Setup-${version}.exe`;
  const url = `https://github.com/chincika/lifeafter-graphics-launcher/releases/download/v${version}/${name}`;
  if (!parseVersion(version) || asset.name !== name || asset.browser_download_url !== url ||
      !/^[a-f0-9]{64}$/i.test(digest) || asset.parts || !Number.isSafeInteger(asset.size) || asset.size <= 0) return null;
  return { source: 'gh-proxy', name, size: asset.size, browser_download_url: `https://gh-proxy.com/${url}` };
}

// Keep the updater self-contained: live patches can only import Node builtins.
async function* transfer(service, asset, signal, range, onBytes) {
  const controller = new AbortController();
  const requestSignal = AbortSignal.any([signal, controller.signal]);
  const timer = setTimeout(() => controller.abort(new Error('下载连接超时。')), 15000);
  try {
    const headers = { Accept: 'application/octet-stream', 'User-Agent': `lifeafter-graphics-launcher/${service.currentVersion}` };
    if (range) headers.Range = `bytes=${range.start}-${range.end}`;
    const response = await service.fetch(asset.browser_download_url, {
      headers, credentials: 'omit', redirect: 'follow', signal: requestSignal, cache: 'no-store'
    });
    timer.refresh();
    const partial = range && response.status === 206;
    if (!response.body || (!partial && (response.status !== 200 || range?.start > 0))) {
      throw Object.assign(new Error(`更新下载失败：HTTP ${response.status}`), { status: response.status });
    }
    if (partial && response.headers.get('content-range') !== `bytes ${range.start}-${range.end}/${asset.size}`) {
      throw new Error('下载分段位置不匹配。');
    }
    const total = partial ? range.end - range.start + 1 : Number(asset.size) || Number(response.headers.get('content-length')) || 0;
    let received = 0;
    for await (const bytes of Readable.fromWeb(response.body, { signal: requestSignal })) {
      timer.refresh();
      received += bytes.length;
      if (total && received > total) throw new Error('更新文件超出预期大小。');
      onBytes?.(bytes.length);
      yield { bytes, total, partial };
    }
    if (!received || (total && received !== total)) throw new Error('更新文件大小不完整。');
  } finally {
    clearTimeout(timer);
    controller.abort();
  }
}

// Write disjoint ranges directly to disk. A failed round is drained before
// resuming its unfinished ranges with fewer connections.
async function downloadCnb(service, asset, output, signal, onBytes) {
  const requested = service.router.threads();
  let count = [1, 2, 4, 8, 16].includes(requested) ? requested : 8;
  let size = Number(asset.size);
  if (count > 1 && !size) {
    const controller = new AbortController();
    try {
      const response = await service.fetch(asset.browser_download_url, {
        credentials: 'omit', cache: 'no-store', headers: { Range: 'bytes=0-0' },
        signal: AbortSignal.any([controller.signal, signal, AbortSignal.timeout(5000)])
      });
      if (response.status === 206) size = Number(response.headers.get('content-range')?.match(/^bytes 0-0\/(\d+)$/)?.[1]);
    } catch { /* A normal GET is still possible. */ } finally { controller.abort(); }
  }
  if (!Number.isSafeInteger(size) || size < count) count = 1;
  const ranges = Array.from({ length: count }, (_, i) => ({
    start: Math.floor(size * i / count), end: Math.floor(size * (i + 1) / count) - 1
  }));
  let received = 0;
  function report(total) {
    const progress = total ? Math.min(99, Math.floor(received * 100 / total)) : 0;
    if (service.state.progress !== progress || service.state.activeThreads !== count) {
      const mode = (count < requested ? '已降至 ' : '') + count + ' 线程';
      service.updateState({ progress, activeThreads: count, message: '正在下载 · CNB · ' + mode + ' · ' + progress + '%' });
    }
  }
  async function write(range, combined, worker) {
    let position = range?.start || 0;
    const client = range && service.router.worker ? { currentVersion: service.currentVersion,
      fetch: (...args) => service.router.worker(worker, ...args) } : service;
    for await (const { bytes, total, partial } of transfer(client, { ...asset, size }, combined, range, onBytes)) {
      if (range && !partial) throw Object.assign(Error('不支持分段下载'), { status: 200 });
      for (let offset = 0; offset < bytes.length;) {
        const { bytesWritten } = await output.write(bytes, offset, bytes.length - offset, position);
        if (!bytesWritten) throw Error('安装包写入失败');
        offset += bytesWritten;
        position += bytesWritten;
        received += bytesWritten;
        if (range) range.start = position;
      }
      report(size || total);
    }
  }
  while (count > 1) {
    signal.throwIfAborted();
    report(size);
    const queue = ranges.filter(r => r.start <= r.end);
    const controller = new AbortController();
    const combined = AbortSignal.any([controller.signal, signal]);
    const jobs = Array.from({ length: Math.min(queue.length, count) }, async (_, i) => {
      while (queue.length && !combined.aborted) await write(queue.shift(), combined, i);
    });
    try {
      await Promise.all(jobs);
      return received;
    } catch (error) {
      controller.abort();
      await Promise.allSettled(jobs);
      if (error.code === 'ENOSPC' || [401, 404, 410].includes(error.status)) throw error;
      count = [200, 416].includes(error.status) ? 1 : count / 2;
      if (error.status === 429) await new Promise(resolve => setTimeout(resolve, 1000));
    }
  }
  signal.throwIfAborted();
  received = 0;
  await output.truncate(0);
  report(size);
  await write(null, signal);
  return received;
}

async function readRange(service, asset, signal, start, onBytes) {
  const range = { start, end: Math.min(start + RANGE_SIZE, asset.size) - 1 };
  for (let attempt = 0; ; attempt++) {
    const chunks = [];
    try {
      for await (const { bytes } of transfer(service, asset, signal, range, onBytes)) chunks.push(bytes);
      return Buffer.concat(chunks);
    } catch (error) {
      if (signal.aborted || attempt) throw error;
    }
  }
}

// A server ignoring Range can supply the entire file on the first request.
// Queue only two following ranges and always feed the existing hash in order.
async function* githubChunks(service, asset, signal, onBytes) {
  const controller = new AbortController();
  const combined = AbortSignal.any([signal, controller.signal]);
  const pending = [];
  let next = RANGE_SIZE;
  function fill() {
    while (pending.length < 2 && next < asset.size) {
      pending.push(readRange(service, asset, combined, next, onBytes)
        .then(bytes => ({ bytes }), error => ({ error })));
      next += RANGE_SIZE;
    }
  }
  try {
    const first = [];
    let ranged;
    try {
      for await (const chunk of transfer(service, asset, combined, { start: 0, end: RANGE_SIZE - 1 }, onBytes)) {
        if (!chunk.partial) ranged = false;
        if (chunk.partial && !ranged) {
          ranged = true;
          fill();
        }
        if (ranged) first.push(chunk.bytes);
        else yield chunk;
      }
    } catch (error) {
      if (combined.aborted || ranged === false || (error.status && ![400, 416, 501].includes(error.status))) throw error;
      if (ranged) {
        first.length = 0;
        first.push(await readRange(service, asset, combined, 0, onBytes));
      } else {
        // Some gateways reject Range outright.
        yield* transfer(service, asset, combined, null, onBytes);
        return;
      }
    }
    for (const bytes of first) yield { bytes, total: asset.size };
    first.length = 0;
    while (pending.length) {
      const current = pending.shift();
      fill();
      const result = await current;
      if (result.error) throw result.error;
      yield { bytes: result.bytes, total: asset.size };
    }
  } finally {
    controller.abort();
    await Promise.all(pending);
  }
}

const UPDATE_INTERVALS = Object.freeze({
  startup: 0,
  daily: 24 * 60 * 60 * 1000,
  weekly: 7 * 24 * 60 * 60 * 1000,
  monthly: 30 * 24 * 60 * 60 * 1000
});

function versionParts(value) {
  const match = String(value || '').trim().match(/v?(\d+)\.(\d+)\.(\d+)/i);
  return match ? match.slice(1).map(Number) : [0, 0, 0];
}

function parseVersion(value) {
  const match = String(value || '').trim().match(/^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?$/i);
  return match ? { numbers: match.slice(1, 4).map(Number), pre: match[4] ? match[4].split('.') : null } : null;
}

function isNewerVersion(candidate, current) {
  const a = parseVersion(candidate); const b = parseVersion(current);
  if (!a || !b) return false;
  const left = a.numbers; const right = b.numbers;
  for (let index = 0; index < 3; index += 1) {
    if (left[index] !== right[index]) return left[index] > right[index];
  }
  if (!a.pre || !b.pre) return !a.pre && Boolean(b.pre);
  for (let index = 0; index < Math.max(a.pre.length, b.pre.length); index += 1) {
    if (a.pre[index] === undefined) return false;
    if (b.pre[index] === undefined) return true;
    if (a.pre[index] === b.pre[index]) continue;
    const an = /^\d+$/.test(a.pre[index]); const bn = /^\d+$/.test(b.pre[index]);
    if (an && bn) return Number(a.pre[index]) > Number(b.pre[index]);
    if (an !== bn) return !an;
    return a.pre[index] > b.pre[index];
  }
  return false;
}

function shouldCheckForUpdates(frequency, lastCheckedAt, now = Date.now()) {
  const interval = UPDATE_INTERVALS[frequency] ?? UPDATE_INTERVALS.startup;
  if (interval === 0) return true;
  return now - Math.max(0, Number(lastCheckedAt) || 0) >= interval;
}

function selectPortableAsset(release) {
  const assets = Array.isArray(release?.assets) ? release.assets : [];
  const version = String(release?.tag_name || '').replace(/^v/i, '');
  const exact = assets.find(asset =>
    asset?.name === `LifeAfter-Graphics-Launcher-${version}.exe`);
  return exact || assets.find(asset =>
    /^LifeAfter-Graphics-Launcher-.*\.exe$/i.test(String(asset?.name || '')));
}

// The setup filename deliberately does not match legacy portable clients'
// broad LifeAfter-Graphics-Launcher-*.exe fallback.
function selectInstallerAsset(release) {
  const assets = Array.isArray(release?.assets) ? release.assets : [];
  const version = String(release?.tag_name || '').replace(/^v/i, '');
  if (!parseVersion(version)) return undefined;
  return assets.find(asset => asset?.name === `LifeAfterLauncher-Setup-${version}.exe`);
}

function selectGiteeInstallerAsset(release) {
  const version = String(release?.tag_name || '').replace(/^v/i, '');
  if (!parseVersion(version)) return undefined;
  const name = `LifeAfterLauncher-Setup-${version}.exe`;
  const assets = Array.isArray(release?.assets) ? release.assets : [];
  const single = assets.find(item => item?.name === name && item.browser_download_url);
  if (single) return { ...single, source: 'gitee' };
  const prefix = `${name}.part`;
  const parts = assets.filter(item => String(item?.name || '').startsWith(prefix))
    .sort((a, b) => a.name.localeCompare(b.name));
  if (!parts.length || parts.some((item, index) =>
    item.name !== `${prefix}${String(index + 1).padStart(3, '0')}` || !item.browser_download_url)) return undefined;
  return { name, source: 'gitee', parts, browser_download_url: parts[0].browser_download_url };
}

function isGiteeReleaseAsset(url, repo) {
  try {
    const value = new URL(url);
    return value.protocol === 'https:' && value.hostname === 'gitee.com' &&
      value.pathname.toLowerCase().startsWith(`/${repo.toLowerCase()}/releases/download/`);
  } catch { return false; }
}

// Gitee's public website exposes a different release representation from its
// OpenAPI. Only accept the expected release files and their canonical URLs.
function giteeWebRelease(item, repo) {
  const tag = String(item?.tag?.name || '');
  const info = item?.release;
  if (!parseVersion(tag) || typeof info?.is_prerelease !== 'boolean' || !Array.isArray(info.attach_files)) return null;
  const version = tag.replace(/^v/i, '');
  const installer = `LifeAfterLauncher-Setup-${version}.exe`;
  const names = new Set();
  const assets = [];
  const partPrefix = `${installer}.part`;
  for (const file of info.attach_files) {
    const name = String(file?.name || '');
    if (name !== installer && !(name.startsWith(partPrefix) && /^\d{3}$/.test(name.slice(partPrefix.length))) &&
        name !== 'PARTS.txt' && name !== 'SHA256SUMS.txt') continue;
    if (names.has(name) || file.censor_failed === true) return null;
    names.add(name);
    const expectedUrl = `https://gitee.com/${repo}/releases/download/${tag}/${name}`;
    if (file.cli_download_url !== expectedUrl) return null;
    assets.push({ name, browser_download_url: expectedUrl });
  }
  return { tag_name: tag, prerelease: info.is_prerelease, draft: false,
    html_url: `https://gitee.com/${repo}/releases/tag/${tag}`,
    body: typeof info.description === 'string' ? info.description : '', assets };
}

function digestFromText(text, assetName) {
  for (const line of String(text || '').split(/\r?\n/)) {
    const match = line.match(/^\s*([a-f0-9]{64})\s+[* ]?(.+?)\s*$/i);
    if (match && path.basename(match[2]) === path.basename(assetName)) {
      return match[1].toUpperCase();
    }
  }
  return '';
}

function splitIndexFromText(text, assetName) {
  const match = String(text || '').trim().match(/^(\S+)\s+(\d+)\s+(\d+)$/);
  if (!match || match[1] !== assetName) return null;
  const count = Number(match[2]); const size = Number(match[3]);
  return Number.isSafeInteger(count) && count >= 1 && count <= 999 &&
    Number.isSafeInteger(size) && size >= count ? { count, size } : null;
}

function sha256File(filePath) {
  return new Promise((resolve, reject) => {
    const hash = crypto.createHash('sha256');
    const input = fs.createReadStream(filePath);
    input.on('error', reject);
    input.on('data', chunk => hash.update(chunk));
    input.on('end', () => resolve(hash.digest('hex').toUpperCase()));
  });
}

function cleanupUpdateCache(dataDir, currentVersion, now = Date.now()) {
  const updatesDir = path.join(dataDir, 'updates');
  const removed = [];
  let entries = [];
  try {
    entries = fs.readdirSync(updatesDir, { withFileTypes: true });
  } catch {
    return { removed };
  }
  for (const entry of entries) {
    const target = path.join(updatesDir, entry.name);
    try {
      if (entry.isDirectory()) {
        const match = entry.name.match(/^v(\d+\.\d+\.\d+)$/i);
        if (match && !isNewerVersion(match[1], currentVersion)) {
          fs.rmSync(target, { recursive: true, force: true });
          removed.push(target);
        }
        continue;
      }
      const stat = fs.statSync(target);
      const staleScript = /^apply-update-\d+\.ps1$/i.test(entry.name) &&
        now - stat.mtimeMs >= 5 * 60 * 1000;
      const stalePartial = /\.partial$/i.test(entry.name) &&
        now - stat.mtimeMs >= 24 * 60 * 60 * 1000;
      if (staleScript || stalePartial) {
        fs.unlinkSync(target);
        removed.push(target);
      }
    } catch {
    }
  }
  return { removed };
}

function quotePowerShellLiteral(value) {
  return `'${String(value).replaceAll("'", "''")}'`;
}

function encodePowerShellCommand(command) {
  return Buffer.from(String(command), 'utf16le').toString('base64');
}

class UpdateService {
  constructor(options) {
    this.currentVersion = String(options.currentVersion || '0.0.0');
    this.repo = String(options.repo);
    this.giteeRepo = String(options.giteeRepo || '');
    this.router = options.router;
    this.source = ['auto', 'cnb', 'github', 'gitee'].includes(options.source) ? options.source : 'github';
    this.installKind = options.installKind === 'installed' ? 'installed' : 'portable';
    this.dataDir = options.dataDir;
    this.fetch = options.fetchImpl || globalThis.fetch;
    this.onStateChanged = options.onStateChanged || (() => {});
    this.state = {
      phase: 'idle',
      currentVersion: this.currentVersion,
      latestVersion: '',
      installKind: this.installKind,
      releaseNotes: '',
      progress: 0,
      message: '尚未检查更新',
      releaseUrl: '',
      downloadedPath: '',
      error: ''
    };
  }

  updateState(patch) {
    this.state = { ...this.state, ...patch };
    this.onStateChanged(this.publicState());
    return this.publicState();
  }

  publicState() {
    return { ...this.state };
  }

  async request(url, responseType = 'json', provider = 'github') {
    const response = await this.fetch(url, {
      headers: {
        Accept: provider === 'gitee' ? 'application/json' : 'application/vnd.github+json',
        'User-Agent': `lifeafter-graphics-launcher/${this.currentVersion}`,
        ...(provider === 'github' ? { 'X-GitHub-Api-Version': '2022-11-28' } : {})
      },
      redirect: 'follow',
      signal: AbortSignal.timeout(10000)
    });
    if (!response.ok) {
      throw new Error(`${provider === 'gitee' ? 'Gitee' : 'GitHub'} 请求失败：HTTP ${response.status}`);
    }
    return responseType === 'text' ? response.text() : response.json();
  }

  async expectedDigest(release, asset, provider = 'github') {
    const direct = String(asset?.digest || '').match(/^sha256:([a-f0-9]{64})$/i);
    if (direct) return direct[1].toUpperCase();
    const assets = Array.isArray(release?.assets) ? release.assets : [];
    const checksum = assets.find(item =>
      /^(SHA256SUMS\.txt|sha256sums\.txt)$/i.test(String(item?.name || '')) ||
      String(item?.name || '').toLocaleLowerCase('en-US') ===
        `${String(asset.name).toLocaleLowerCase('en-US')}.sha256`);
    if (!checksum?.browser_download_url) return '';
    const text = await this.request(checksum.browser_download_url, 'text', provider);
    return digestFromText(text, asset.name);
  }

  async listGiteeWebReleases() {
    const endpoint = `https://gitee.com/${this.giteeRepo}/releases.json`;
    const releases = [];
    const tags = new Set();
    let expectedCount;
    let received = 0;
    for (let page = 1; page <= 100; page++) {
      const result = await this.request(`${endpoint}?per_page=100&page=${page}`, 'json', 'gitee');
      if (!Array.isArray(result?.releases) || !Number.isSafeInteger(result.count) || result.count < 0 || result.count > 10000 ||
          (expectedCount !== undefined && result.count !== expectedCount)) throw new Error('Gitee 网页发行列表无效。');
      expectedCount = result.count;
      received += result.releases.length;
      if (received > expectedCount || (!result.releases.length && received < expectedCount)) throw new Error('Gitee 网页发行列表不完整。');
      for (const item of result.releases) {
        const release = giteeWebRelease(item, this.giteeRepo);
        if (!release) continue;
        if (tags.has(release.tag_name)) throw new Error('Gitee 网页发行列表包含重复版本。');
        tags.add(release.tag_name);
        releases.push(release);
      }
      if (received === expectedCount) return releases;
    }
    throw new Error('Gitee 网页发行列表过长。');
  }

  async listGiteeApiReleases() {
    const endpoint = `https://gitee.com/api/v5/repos/${this.giteeRepo}/releases`;
    const releases = [];
    for (let page = 1; page <= 100; page++) {
      const batch = await this.request(`${endpoint}?per_page=100&page=${page}`, 'json', 'gitee');
      if (!Array.isArray(batch)) throw new Error('Gitee 发行列表无效。');
      releases.push(...batch);
      if (batch.length < 100) break;
      if (page === 100) throw new Error('Gitee 发行列表过长。');
    }
    return releases;
  }

  async selectCompleteGiteeRelease() {
    let releases;
    try {
      releases = await this.listGiteeWebReleases();
    } catch (webError) {
      try {
        releases = await this.listGiteeApiReleases();
      } catch (apiError) {
        throw new Error(`Gitee 发行数据获取失败：${webError?.message || String(webError)}；${apiError?.message || String(apiError)}`);
      }
    }
    const candidates = releases.filter(item => !item?.draft && !item?.prerelease &&
      parseVersion(item?.tag_name) && !parseVersion(item.tag_name).pre)
      .sort((a, b) => isNewerVersion(a.tag_name, b.tag_name) ? -1 : isNewerVersion(b.tag_name, a.tag_name) ? 1 : 0);
    for (const release of candidates) {
      try {
        const selected = selectGiteeInstallerAsset(release);
        if (!selected) continue;
        const asset = { ...selected, source: 'gitee' };
        const checksum = (release.assets || []).find(item => /^SHA256SUMS\.txt$/i.test(String(item?.name || '')));
        const files = [...(asset.parts || [asset]), checksum];
        if (files.some(item => !item || !isGiteeReleaseAsset(item.browser_download_url, this.giteeRepo))) continue;
        if (asset.parts) {
          const index = (release.assets || []).find(item => item?.name === 'PARTS.txt');
          let expectedParts;
          if (index && isGiteeReleaseAsset(index.browser_download_url, this.giteeRepo)) {
            expectedParts = splitIndexFromText(await this.request(index.browser_download_url, 'text', 'gitee'), asset.name);
          } else if (!index && String(release.tag_name).replace(/^v/i, '') === '3.2.5') {
            // The first Gitee release predates PARTS.txt; its two uploaded pieces were verified at publication.
            expectedParts = { count: 2 };
          }
          if (!expectedParts || asset.parts.length !== expectedParts.count) continue;
          if (expectedParts.size) asset.size = expectedParts.size;
        }
        const expectedDigest = await this.expectedDigest(release, asset, 'gitee');
        if (expectedDigest) return { release, asset, expectedDigest };
      } catch {
        // A missing or unavailable file should not hide an older complete release.
      }
    }
    throw new Error('Gitee 未找到附件完整的正式发行版。');
  }

  async checkProvider(provider, allowSameVersion = false) {
      if (provider === 'gitee' && (this.installKind !== 'installed' || !/^[a-z\d][a-z\d_.-]*\/[a-z\d][a-z\d_.-]*$/i.test(this.giteeRepo))) {
        throw new Error('Gitee 发行仓库尚未配置。');
      }
      const preview = Boolean(parseVersion(this.currentVersion)?.pre);
      const selectAsset = provider === 'gitee' ? selectGiteeInstallerAsset :
        this.installKind === 'installed' ? selectInstallerAsset : selectPortableAsset;
      const endpoint = provider === 'gitee' ? `https://gitee.com/api/v5/repos/${this.giteeRepo}/releases` :
        `https://api.github.com/repos/${this.repo}/releases`;
      const completeGitee = provider === 'gitee' ? await this.selectCompleteGiteeRelease() : null;
      const response = completeGitee ? null : await this.request(`${endpoint}${preview ? '?per_page=100' : '/latest'}`, 'json', provider);
      const release = completeGitee ? completeGitee.release : preview ? (Array.isArray(response) ? response : [])
        .filter(item => !item.draft && parseVersion(item.tag_name) && selectAsset(item))
        .reduce((best, item) => !best || isNewerVersion(item.tag_name, best.tag_name) ? item : best, null) : response;
      const label = provider === 'gitee' ? 'Gitee' : 'GitHub';
      if (!release || (!preview && (release.draft || release.prerelease))) throw new Error(`${label} Release 未提供有效版本。`);
      const latestVersion = String(release.tag_name || release.name || '').replace(/^v/i, '');
      const releaseUrl = String(release.html_url || '');
      if (!parseVersion(latestVersion)) throw new Error(`${label} Release 未提供有效版本号。`);
      if (!isNewerVersion(latestVersion, this.currentVersion) && !(allowSameVersion && latestVersion === this.currentVersion)) {
        return {
          ok: true,
          updateAvailable: false,
          release,
          state: this.updateState({
            phase: 'current',
            latestVersion,
            releaseUrl,
            releaseNotes: String(release.body || '').slice(0, 20000),
            progress: 100,
            message: `当前已是最新版本 v${this.currentVersion}`,
            activeSource: provider
          })
        };
      }
      const selected = completeGitee?.asset || selectAsset(release);
      const asset = selected ? { ...selected, source: provider } : null;
      if (!asset?.browser_download_url) {
        throw new Error(this.installKind === 'installed'
          ? '最新 Release 中没有找到与版本匹配的 Windows 安装包。'
          : '最新 Release 中没有找到 Windows 便携版 EXE。');
      }
      if (provider === 'gitee') {
        const checksum = (release.assets || []).find(item => /^SHA256SUMS\.txt$/i.test(String(item?.name || '')));
        const files = [...(asset.parts || [asset]), checksum];
        if (files.some(item => !item || !isGiteeReleaseAsset(item.browser_download_url, this.giteeRepo))) {
          throw new Error('Gitee 发行文件地址不匹配。');
        }
      }
      const expectedDigest = completeGitee?.expectedDigest || await this.expectedDigest(release, asset, provider);
      if (!expectedDigest) {
        throw new Error('最新 Release 缺少 SHA-256 校验信息，已拒绝自动下载。');
      }
      this.updateState({
        phase: 'available',
        latestVersion,
        releaseUrl,
        releaseNotes: String(release.body || '').slice(0, 20000),
        message: `发现新版本 v${latestVersion}`,
        activeSource: provider
      });
      return { ok: true, updateAvailable: true, release, asset, expectedDigest };
  }

  async check({ allowSameVersion = false, source = this.source } = {}) {
    const selected = ['auto', 'cnb', 'github', 'gitee'].includes(source) ? source : 'github';
    const automaticMetadata = selected === 'auto' || selected === 'cnb';
    const providers = automaticMetadata && this.installKind === 'installed' && this.giteeRepo
      ? ['github', 'gitee'] : [automaticMetadata ? 'github' : selected];
    const errors = [];
    this.updateState({ phase: 'checking', progress: 0, message: '正在检查更新…', error: '', activeSource: '', activeThreads: 0 });
    for (const provider of providers) {
      try {
        const result = await this.checkProvider(provider, allowSameVersion);
        if (result.asset && this.router && automaticMetadata && this.installKind === 'installed') result.asset.preference = selected;
        else if (result.asset && selected === 'auto' && provider === 'github') result.asset.autoFallback = true;
        return result;
      } catch (error) {
        errors.push(error?.message || String(error));
      }
    }
    const error = errors.join('；');
    return { ok: false, error, state: this.updateState({ phase: 'error', message: '检查更新失败', error }) };
  }

  async matchingMirror(expectedDigest, version) {
    const mirror = await this.selectCompleteGiteeRelease();
    if (String(mirror.release.tag_name).replace(/^v/i, '') !== version ||
        mirror.expectedDigest !== String(expectedDigest).toUpperCase()) {
      throw new Error('Gitee 版本或安装包校验值与当前更新不一致。');
    }
    return mirror.asset;
  }

  async sampleRate(candidate, parent) {
    const signal = AbortSignal.any([parent, AbortSignal.timeout(6000)]);
    const file = candidate.parts?.[0] || candidate;
    const sample = 512 * 1024;
    const range = ['gh-proxy', 'cnb'].includes(candidate.source) ? { start: 0, end: sample - 1 } : null;
    const before = Date.now();
    let sampled = 0;
    for await (const { bytes } of transfer(this, file, signal, range)) {
      sampled += bytes.length;
      if (sampled >= sample) break;
    }
    return sampled * 1000 / Math.max(1, Date.now() - before);
  }

  async monitoredDownload(asset, digest, version, alternatives) {
    const controller = new AbortController();
    let received = 0;
    let faster;
    const started = Date.now();
    const rate = () => received * 1000 / Math.max(1, Date.now() - started);
    const slow = () => !controller.signal.aborted && received < asset.size / 5 && rate() < SLOW_RATE;
    const probe = async resolveAsset => {
      if (!slow()) return;
      const candidate = await resolveAsset();
      if (!slow()) return;
      const speed = await this.sampleRate(candidate, controller.signal);
      if (slow() && speed > 1.5 * rate()) {
        faster = { candidate, resolveAsset };
        controller.abort();
      }
    };
    const timer = asset.size >= 2 * RANGE_SIZE && setTimeout(() => {
      // Keep downloading while each alternative independently proves usable.
      for (const resolveAsset of alternatives) probe(resolveAsset).catch(() => {});
    }, 12000);
    try {
      const result = await this.downloadAsset(asset, digest, version, {
        signal: controller.signal, onBytes: n => { received += n; }, retrying: true
      });
      return { result, faster };
    } finally {
      clearTimeout(timer);
      controller.abort();
    }
  }

  async download(asset, expectedDigest, latestVersion) {
    if (this.router && asset.preference && this.installKind === 'installed') {
      return this.router.download(this, asset, expectedDigest, latestVersion);
    }
    if (asset.source !== 'github' || !asset.autoFallback || this.installKind !== 'installed') {
      return this.downloadAsset(asset, expectedDigest, latestVersion);
    }
    const proxy = publicProxyAsset(asset, latestVersion, expectedDigest);
    const routes = [() => asset];
    if (proxy) routes.push(() => proxy);
    if (this.giteeRepo) routes.push(() => this.matchingMirror(expectedDigest, latestVersion));
    let result;
    while (routes.length) {
      const resolveAsset = routes.shift();
      try {
        const current = await resolveAsset();
        if (!routes.length) return await this.downloadAsset(current, expectedDigest, latestVersion);
        const attempt = await this.monitoredDownload(current, expectedDigest, latestVersion, routes.slice());
        result = attempt.result;
        if (result.ok) return result;
        if (attempt.faster) {
          routes.splice(routes.indexOf(attempt.faster.resolveAsset), 1);
          const switched = await this.downloadAsset(attempt.faster.candidate, expectedDigest, latestVersion, { retrying: true });
          if (switched.ok) return switched;
          // If a fast sample led to an unusable download, recover the original route once.
          result = await this.downloadAsset(current, expectedDigest, latestVersion, { retrying: routes.length > 0 });
          if (result.ok || !routes.length) return result;
        }
      } catch (error) {
        const message = [result?.error, error?.message || String(error)].filter(Boolean).join('；');
        return { ok: false, error: message, state: this.updateState({ phase: 'error', message: '更新下载失败', error: message }) };
      }
    }
    return result;
  }

  async downloadAsset(asset, expectedDigest, latestVersion, options = {}) {
    const { signal = new AbortController().signal, retrying } = options;
    const updateDir = path.join(this.dataDir, 'updates', `v${latestVersion}`);
    fs.mkdirSync(updateDir, { recursive: true });
    const partialPath = path.join(updateDir, `${path.basename(asset.name)}.partial`);
    const finalPath = path.join(updateDir, path.basename(asset.name));
    const normalizedDigest = String(expectedDigest || '').toUpperCase();
    try {
      const existing = fs.statSync(finalPath);
      const expectedSize = Math.max(0, Number(asset.size) || 0);
      if ((!expectedSize || existing.size === expectedSize) &&
          await sha256File(finalPath) === normalizedDigest) {
        return {
          ok: true,
          path: finalPath,
          digest: normalizedDigest,
          reused: true,
          state: this.updateState({
            phase: 'downloaded',
            progress: 100,
            downloadedPath: finalPath,
            message: `v${latestVersion} 已下载并通过校验，直接继续安装`
          })
        };
      }
    } catch {
    }
    const route = asset.source === 'gh-proxy' ? '（GH-Proxy 加速）' : '';
    this.updateState({
      phase: 'downloading',
      bytesPerSecond: null,
      activeThreads: 0,
      activeSource: asset.source || this.state.activeSource,
      progress: 0,
      message: `正在下载${route} v${latestVersion}…`,
      error: ''
    });
    try {
      const hash = crypto.createHash('sha256');
      const segments = Array.isArray(asset.parts) ? asset.parts : [asset];
      let receivedTotal = 0;
      const output = await fs.promises.open(partialPath, 'w');
      const meter = createDownloadMeter(bytesPerSecond => {
        if (this.state.bytesPerSecond !== bytesPerSecond) this.updateState({ bytesPerSecond });
      });
      const onBytes = count => {
        meter.add(count);
        options.onBytes?.(count);
      };
      try {
        if (asset.source === 'cnb') {
          receivedTotal = await downloadCnb(this, asset, output, signal, onBytes);
        } else for (let index = 0; index < segments.length; index++) {
          const parallel = asset.source === 'github' && this.installKind === 'installed' &&
            !asset.parts && Number.isSafeInteger(asset.size) && asset.size >= 2 * RANGE_SIZE;
          const stream = parallel ? githubChunks(this, asset, signal, onBytes)
            : transfer(this, segments[index], signal, null, onBytes);
          let received = 0;
          for await (const { bytes: chunk, total } of stream) {
            received += chunk.length; receivedTotal += chunk.length; hash.update(chunk);
            let offset = 0;
            while (offset < chunk.length) {
              const { bytesWritten } = await output.write(chunk, offset, chunk.length - offset);
              if (!bytesWritten) throw new Error('更新文件写入失败。');
              offset += bytesWritten;
            }
            const fraction = total ? Math.min(1, received / total) : 0;
            const progress = Math.min(99, Math.floor((index + fraction) / segments.length * 100));
            if (progress !== this.state.progress) this.updateState({ progress, message: `正在下载${route} v${latestVersion} · ${progress}%` });
          }
        }
      } finally {
        meter.stop();
        await output.close();
        this.updateState({ bytesPerSecond: null });
      }
      if (Number(asset.size) > 0 && receivedTotal !== Number(asset.size)) throw new Error('更新文件总大小不完整。');
      this.updateState({ message: '正在校验安装包…', progress: 99 });
      const actualDigest = asset.source === 'cnb' ? await sha256File(partialPath) : hash.digest('hex').toUpperCase();
      if (actualDigest !== normalizedDigest) {
        throw new Error('更新文件 SHA-256 校验失败，已拒绝安装。');
      }
      if (fs.existsSync(finalPath)) fs.unlinkSync(finalPath);
      fs.renameSync(partialPath, finalPath);
      return {
        ok: true,
        path: finalPath,
        digest: actualDigest,
        state: this.updateState({
          phase: 'downloaded',
          progress: 100,
          downloadedPath: finalPath,
          message: `v${latestVersion} 下载完成并通过校验`
        })
      };
    } catch (error) {
      try {
        if (fs.existsSync(partialPath)) fs.unlinkSync(partialPath);
      } catch {
      }
      if (retrying) return { ok: false, error: error?.message || String(error) };
      return {
        ok: false,
        error: error?.message || String(error),
        state: this.updateState({
          phase: 'error',
          message: '更新下载失败',
          error: error?.message || String(error)
        })
      };
    }
  }
}

function schedulePortableReplacement({
  downloadedPath,
  expectedDigest,
  portablePath,
  currentPid,
  scriptDir,
  spawnImpl = spawn,
  useShellBroker = true
}) {
  if (process.platform !== 'win32') {
    return { ok: false, error: '自动替换目前只支持 Windows 便携版。' };
  }
  if (!downloadedPath || !portablePath ||
      !/^[A-F0-9]{64}$/i.test(String(expectedDigest || ''))) {
    return { ok: false, error: '当前不是可自动替换的 Windows 便携版。' };
  }
  const source = path.resolve(downloadedPath);
  const target = path.resolve(portablePath);
  const sourceIsFile = (() => {
    try { return fs.statSync(source).isFile(); } catch { return false; }
  })();
  const targetIsFile = (() => {
    try { return fs.statSync(target).isFile(); } catch { return false; }
  })();
  if (!sourceIsFile || !targetIsFile || path.extname(target).toLocaleLowerCase('en-US') !== '.exe') {
    return { ok: false, error: '找不到已下载更新或当前便携版路径。' };
  }
  fs.mkdirSync(scriptDir, { recursive: true });
  const scriptPath = path.join(scriptDir, `apply-update-${Date.now()}.ps1`);
  const resultPath = path.join(scriptDir, 'last-update-result.json');
  const logPath = path.join(scriptDir, 'update-install.log');
  const script = [
    'param([int]$ProcessId,[string]$Source,[string]$Target,[string]$ExpectedDigest,[string]$ResultPath,[string]$LogPath)',
    '$ErrorActionPreference = "Stop"',
    '$newFile = "$Target.update-new"',
    '$backup = "$Target.previous"',
    '$replaced = $false',
    '$succeeded = $false',
    'function Get-UpdateDigest([string]$Path) {',
    '  $stream = [System.IO.File]::OpenRead($Path)',
    '  $sha = [System.Security.Cryptography.SHA256]::Create()',
    '  try { return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace("-", "") } finally { $stream.Dispose(); $sha.Dispose() }',
    '}',
    'function Write-InstallResult([bool]$Success,[string]$Message) {',
    '  $json = @{ success = $Success; message = $Message; timestamp = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() } | ConvertTo-Json -Compress',
    '  [System.IO.File]::WriteAllText($ResultPath,$json,[System.Text.UTF8Encoding]::new($false))',
    '}',
    'function Write-InstallLog([string]$Message) {',
    '  Add-Content -LiteralPath $LogPath -Encoding UTF8 -Value ("[{0:O}] {1}" -f [DateTime]::UtcNow,$Message)',
    '}',
    'try {',
    '  Write-InstallLog "Updater worker started. PID=$PID Target=$Target"',
    '  try { Wait-Process -Id $ProcessId -Timeout 90 -ErrorAction SilentlyContinue } catch {}',
    '  if ((Get-UpdateDigest $Source) -ne $ExpectedDigest) { throw "Downloaded update digest changed before installation." }',
    '  Copy-Item -LiteralPath $Source -Destination $newFile -Force',
    '  if ((Get-UpdateDigest $newFile) -ne $ExpectedDigest) { throw "Copied update digest verification failed." }',
    '  $deadline = [DateTime]::UtcNow.AddSeconds(120)',
    '  while ($true) {',
    '    try {',
    '      if (Test-Path -LiteralPath $backup) { Remove-Item -LiteralPath $backup -Force }',
    '      Move-Item -LiteralPath $Target -Destination $backup -Force',
    '      break',
    '    } catch {',
    '      if ([DateTime]::UtcNow -ge $deadline) { throw }',
    '      Start-Sleep -Milliseconds 500',
    '    }',
    '  }',
    '  Move-Item -LiteralPath $newFile -Destination $Target -Force',
    '  $replaced = $true',
    '  $newProcess = Start-Process -FilePath $Target -PassThru',
    '  Start-Sleep -Seconds 5',
    '  if ($newProcess.HasExited -and $newProcess.ExitCode -ne 0) { throw "Updated launcher exited with code $($newProcess.ExitCode)." }',
    '  Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue',
    '  $succeeded = $true',
    '  Write-InstallResult $true "Update installed successfully."',
    '  Write-InstallLog "Update installed successfully: $Target"',
    '} catch {',
    '  $message = $_.Exception.Message',
    '  if ($replaced -and (Test-Path -LiteralPath $backup)) {',
    '    Remove-Item -LiteralPath $Target -Force -ErrorAction SilentlyContinue',
    '    Move-Item -LiteralPath $backup -Destination $Target -Force',
    '  } elseif (-not (Test-Path -LiteralPath $Target) -and (Test-Path -LiteralPath $backup)) {',
    '    Move-Item -LiteralPath $backup -Destination $Target -Force',
    '  }',
    '  Write-InstallResult $false $message',
    '  Write-InstallLog "Update failed: $message"',
    '  exit 1',
    '} finally {',
    '  Remove-Item -LiteralPath $newFile -Force -ErrorAction SilentlyContinue',
    '  if ($succeeded) {',
    '    Remove-Item -LiteralPath $Source -Force -ErrorAction SilentlyContinue',
    '    Get-ChildItem -LiteralPath (Split-Path -Parent $PSCommandPath) -Filter "apply-update-*.ps1" -File -ErrorAction SilentlyContinue |',
    '      Remove-Item -Force -ErrorAction SilentlyContinue',
    '  }',
    '  Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue',
    '}'
  ].join('\r\n');
  fs.writeFileSync(scriptPath, script, 'utf8');
  const powershellPath = path.join(
    process.env.SystemRoot || process.env.WINDIR || 'C:\\Windows',
    'System32',
    'WindowsPowerShell',
    'v1.0',
    'powershell.exe'
  );
  const workerCommand = [
    `& ${quotePowerShellLiteral(scriptPath)}`,
    `-ProcessId ${Math.max(0, Number(currentPid) || 0)}`,
    `-Source ${quotePowerShellLiteral(source)}`,
    `-Target ${quotePowerShellLiteral(target)}`,
    `-ExpectedDigest ${quotePowerShellLiteral(String(expectedDigest).toUpperCase())}`,
    `-ResultPath ${quotePowerShellLiteral(resultPath)}`,
    `-LogPath ${quotePowerShellLiteral(logPath)}`
  ].join(' ');
  const workerArguments = [
    '-NoProfile',
    '-NonInteractive',
    '-ExecutionPolicy', 'Bypass',
    '-EncodedCommand', encodePowerShellCommand(workerCommand)
  ];
  let launchArguments = workerArguments;
  if (useShellBroker) {
    const workerArgumentLine = workerArguments
      .map(argument => String(argument).includes(' ')
        ? `"${String(argument).replaceAll('"', '`"')}"`
        : String(argument))
      .join(' ');
    const bootstrapCommand = [
      '$ErrorActionPreference = "Stop"',
      'try {',
      '  $shell = New-Object -ComObject Shell.Application',
      `  $shell.ShellExecute(${quotePowerShellLiteral(powershellPath)},${quotePowerShellLiteral(workerArgumentLine)},"","open",0)`,
      `  Add-Content -LiteralPath ${quotePowerShellLiteral(logPath)} -Encoding UTF8 -Value ("[{0:O}] Update worker dispatched through Windows Shell." -f [DateTime]::UtcNow)`,
      '} catch {',
      `  Add-Content -LiteralPath ${quotePowerShellLiteral(logPath)} -Encoding UTF8 -Value ("[{0:O}] Shell dispatch failed: {1}" -f [DateTime]::UtcNow,$_.Exception.Message)`,
      '  exit 1',
      '}'
    ].join('\r\n');
    launchArguments = [
      '-NoProfile',
      '-NonInteractive',
      '-ExecutionPolicy', 'Bypass',
      '-EncodedCommand', encodePowerShellCommand(bootstrapCommand)
    ];
  }
  const child = spawnImpl(powershellPath, launchArguments, {
    detached: false,
    windowsHide: true,
    stdio: 'ignore'
  });
  child.unref();
  return {
    ok: true,
    brokered: useShellBroker,
    scriptPath,
    resultPath,
    logPath,
    target
  };
}

module.exports = {
  createDownloadMeter,
  UPDATE_INTERVALS,
  UpdateService,
  cleanupUpdateCache,
  digestFromText,
  encodePowerShellCommand,
  isNewerVersion,
  schedulePortableReplacement,
  selectGiteeInstallerAsset,
  selectPortableAsset,
  selectInstallerAsset,
  sha256File,
  shouldCheckForUpdates,
  splitIndexFromText,
  versionParts
};
