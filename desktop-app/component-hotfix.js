'use strict';

const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const { execFile } = require('node:child_process');
const { promisify } = require('node:util');
const { isNewerVersion } = require('./update-service');

const run = promisify(execFile);
const FEED_URL = 'https://github.com/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/components.json';
const ASSET_PREFIX = '/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/';
const MAX_FEED = 256 * 1024;
const MAX_ASSET = 80 * 1024 * 1024;
const MAX_TOTAL = 180 * 1024 * 1024;
const INTERVAL = 6 * 60 * 60 * 1000;

function digest(bytes) { return crypto.createHash('sha256').update(bytes).digest('hex').toUpperCase(); }
function fileDigest(file) { return digest(fs.readFileSync(file)); }
function safeName(name) {
  if (typeof name !== 'string' || name.length > 180 || name.includes('\\') ||
      !/^[A-Za-z0-9._/-]+$/.test(name) || name.split('/').some(part => !part || part === '.' || part === '..')) {
    throw new Error('组件路径无效。');
  }
  return name;
}
function allowedName(kind, name) {
  return kind === 'backend'
    ? /^(LifeAfterBackend\.exe|[A-Za-z0-9._-]+\.dll|fps-patches\/[A-Za-z0-9._-]+\.(?:bin|json))$/i.test(name)
    : /^(?:[A-Za-z0-9._-]+\.(?:html|js|css)|assets\/[A-Za-z0-9._-]+\.(?:png|jpg|jpeg|webp|svg|ico)|remote\/[A-Za-z0-9._-]+\.(?:html|js|css))$/i.test(name);
}
function validAssetUrl(value) {
  try {
    const url = new URL(value);
    return url.origin === 'https://github.com' && url.pathname.startsWith(ASSET_PREFIX) &&
      /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/.test(url.pathname.slice(ASSET_PREFIX.length)) &&
      !url.search && !url.hash && !url.username && !url.password;
  } catch { return false; }
}
function decodeBase64(value, max) {
  if (typeof value !== 'string' || !/^[A-Za-z0-9+/]*={0,2}$/.test(value) || value.length > max * 2) throw new Error('组件签名格式无效。');
  const bytes = Buffer.from(value, 'base64');
  if (bytes.length > max || bytes.toString('base64').replace(/=+$/, '') !== value.replace(/=+$/, '')) throw new Error('组件签名格式无效。');
  return bytes;
}
function verifyEnvelope(envelope, publicKey) {
  const payload = decodeBase64(envelope?.payload, MAX_FEED);
  const signature = decodeBase64(envelope?.signature, 64);
  if (signature.length !== 64 || !crypto.verify(null, payload, publicKey, signature)) throw new Error('组件签名无效。');
  const feed = JSON.parse(payload.toString('utf8'));
  if (feed.kind !== 'lifeafter-component-feed' || feed.schema !== 1 || !Number.isSafeInteger(feed.sequence) || feed.sequence < 1 ||
      !Array.isArray(feed.components) || feed.components.length < 1 || feed.components.length > 2) throw new Error('组件清单无效。');
  const ids = new Set(); let total = 0;
  for (const component of feed.components) {
    if (!['backend', 'renderer'].includes(component.id) || ids.has(component.id) ||
        !Number.isSafeInteger(component.revision) || component.revision < 1 ||
        !/^\d+\.\d+\.\d+$/.test(component.minVersion || '') || !/^\d+\.\d+\.\d+$/.test(component.maxVersion || '') ||
        isNewerVersion(component.minVersion, component.maxVersion) || !['apply', 'disable'].includes(component.action)) throw new Error('组件版本信息无效。');
    if (component.securityBuild !== undefined && (component.id !== 'backend' || component.action !== 'apply' ||
        !Number.isSafeInteger(component.securityBuild) || component.securityBuild < 0 || component.securityBuild > 2147483647)) {
      throw new Error('组件安全修复等级无效。');
    }
    ids.add(component.id);
    if (component.action === 'disable') {
      if (component.files !== undefined && (!Array.isArray(component.files) || component.files.length)) throw new Error('停用组件不应包含文件。');
      continue;
    }
    if (!Array.isArray(component.files) || component.files.length < 1 || component.files.length > 40) throw new Error('组件文件清单无效。');
    const names = new Set();
    for (const item of component.files) {
      const name = safeName(item.name), lower = name.toLowerCase();
      if (!allowedName(component.id, name) || names.has(lower) || !/^[a-f0-9]{64}$/i.test(String(item.sha256 || '')) ||
          !Number.isSafeInteger(item.size) || item.size < 1 || item.size > MAX_ASSET || !validAssetUrl(item.url)) throw new Error('组件文件信息无效。');
      names.add(lower); total += item.size;
      if (total > MAX_TOTAL) throw new Error('组件文件总量超过限制。');
    }
  }
  return { feed, payloadHash: digest(payload) };
}
function compatible(component, version) {
  return !isNewerVersion(component.minVersion, version) && !isNewerVersion(version, component.maxVersion);
}
function expectedFiles(base, component) {
  const map = new Map();
  for (const item of base.assets) {
    const name = safeName(item.name);
    if (!/^[A-F0-9]{64}$/i.test(item.sha256 || '') || map.has(name.toLowerCase())) throw new Error('内置组件清单无效。');
    map.set(name.toLowerCase(), { name, sha256: item.sha256.toUpperCase() });
  }
  for (const item of component.files) map.set(item.name.toLowerCase(), { name: item.name, sha256: item.sha256.toUpperCase() });
  return [...map.values()];
}
function walkFiles(dir, prefix = '') {
  const files = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const name = prefix ? `${prefix}/${entry.name}` : entry.name;
    const full = path.join(dir, entry.name), stat = fs.lstatSync(full);
    if (stat.isSymbolicLink()) throw new Error('组件目录包含链接。');
    if (stat.isDirectory()) files.push(...walkFiles(full, name));
    else if (stat.isFile()) files.push(name);
    else throw new Error('组件目录包含特殊文件。');
  }
  return files;
}
async function defaultHealthCheck(dir) {
  const result = await run(path.join(dir, 'LifeAfterBackend.exe'), ['--component-self-test'], {
    windowsHide: true, timeout: 8000, encoding: 'utf8', maxBuffer: 32 * 1024
  });
  return String(result.stdout || '').trim() === 'LIFEAFTER_COMPONENT_API=1';
}

class ComponentHotfix {
  constructor({ dataDir, currentVersion, publicKey, base, fetchImpl = fetch, healthCheck = defaultHealthCheck, now = Date.now }) {
    this.root = path.resolve(dataDir, 'components');
    this.versions = path.join(this.root, 'versions');
    this.stateFile = path.join(this.root, 'state.json');
    this.currentVersion = currentVersion; this.publicKey = publicKey; this.base = base;
    this.fetch = fetchImpl; this.healthCheck = healthCheck; this.now = now;
    this.inFlight = null; this.lastCheck = -Infinity;
    this.status = { state: 'idle', message: '', lastCheckedAt: 0 };
    this.state = { schema: 1, highestSequence: 0, payloadHash: '', active: {}, previous: {} };
    try {
      const saved = JSON.parse(fs.readFileSync(this.stateFile, 'utf8'));
      if (saved.schema === 1 && Number.isSafeInteger(saved.highestSequence) && saved.highestSequence >= 0 &&
          typeof saved.active === 'object' && typeof saved.previous === 'object') this.state = saved;
    } catch {}
  }
  save(state) {
    fs.mkdirSync(this.root, { recursive: true });
    const temp = path.join(this.root, `state-${crypto.randomBytes(8).toString('hex')}.tmp`);
    try { fs.writeFileSync(temp, JSON.stringify(state), { flag: 'wx' }); fs.renameSync(temp, this.stateFile); }
    finally { try { fs.unlinkSync(temp); } catch {} }
    this.state = state;
  }
  publicState() {
    return { ...this.status, backendRevision: this.state.active?.backend?.revision || 0,
      rendererRevision: this.state.active?.renderer?.revision || 0 };
  }
  validateRecord(kind, record) {
    if (!record || record.action !== 'apply' || record.baseVersion !== this.currentVersion ||
        !new RegExp(`^${kind}-[0-9]+-[a-f0-9]{16}$`).test(String(record.directory || ''))) throw new Error('组件记录无效。');
    const { feed } = verifyEnvelope(record.envelope, this.publicKey);
    const component = feed.components.find(item => item.id === kind && item.revision === record.revision && item.action === 'apply');
    if (!component || feed.sequence !== record.sequence || !compatible(component, this.currentVersion)) throw new Error('组件不适用于当前版本。');
    for (const parent of [this.root, this.versions]) {
      const parentStat = fs.lstatSync(parent);
      if (!parentStat.isDirectory() || parentStat.isSymbolicLink()) throw new Error('组件存储目录不安全。');
    }
    const dir = path.join(this.versions, record.directory);
    const stat = fs.lstatSync(dir);
    if (!stat.isDirectory() || stat.isSymbolicLink()) throw new Error('组件目录无效。');
    const expected = expectedFiles(this.base[kind], component);
    const actual = walkFiles(dir).sort();
    if (actual.length !== expected.length || actual.some(name => !expected.some(item => item.name === name))) throw new Error('组件文件清单不匹配。');
    for (const item of expected) if (fileDigest(path.join(dir, ...item.name.split('/'))) !== item.sha256) throw new Error('组件文件校验失败。');
    return dir;
  }
  resolve(kind) {
    const record = this.state.active?.[kind];
    if (!record || record.action === 'disable') return null;
    try { return this.validateRecord(kind, record); }
    catch {
      const previous = this.state.previous?.[kind];
      let fallback = null;
      try { if (previous?.action === 'apply') fallback = this.validateRecord(kind, previous); } catch {}
      const active = { ...this.state.active }; const prior = { ...this.state.previous };
      if (fallback) active[kind] = previous; else delete active[kind];
      delete prior[kind];
      try { this.save({ ...this.state, active, previous: prior }); } catch {}
      this.status = { state: 'rollback', message: '组件校验失败，已回退到上一个可用版本。', lastCheckedAt: this.now() };
      return fallback;
    }
  }
  securityBuild() {
    // A local record cannot grant a policy exception on its own: the active
    // component must still pass its signature, compatibility and file checks.
    if (!this.resolve('backend')) return 0;
    const record = this.state.active?.backend;
    try {
      const { feed } = verifyEnvelope(record.envelope, this.publicKey);
      const component = feed.components.find(item => item.id === 'backend' && item.revision === record.revision && item.action === 'apply');
      return component?.securityBuild || 0;
    } catch { return 0; }
  }
  removeOwnedDirectory(dir) {
    const root = path.resolve(this.versions), target = path.resolve(dir);
    if (path.dirname(target) !== root || !/^(?:\.stage-[a-f0-9]{16}|(?:backend|renderer)-[0-9]+-[a-f0-9]{16})$/.test(path.basename(target))) throw new Error('组件临时目录无效。');
    try {
      const stat = fs.lstatSync(target);
      const relative = path.relative(fs.realpathSync(root), fs.realpathSync(target));
      if (!stat.isDirectory() || stat.isSymbolicLink() || relative.startsWith('..') || path.isAbsolute(relative)) throw new Error('组件临时目录已改变。');
      fs.rmSync(target, { recursive: true, force: true });
    } catch (error) { if (error.code !== 'ENOENT') throw error; }
  }
  async download(item, dest) {
    const response = await this.fetch(item.url, { redirect: 'follow', signal: AbortSignal.timeout(120000), cache: 'no-store' });
    if (!response.ok || !response.body) throw new Error(`组件下载失败：HTTP ${response.status}`);
    const temp = `${dest}.download`;
    fs.mkdirSync(path.dirname(dest), { recursive: true });
    const fd = fs.openSync(temp, 'wx'); let size = 0; const hash = crypto.createHash('sha256');
    try {
      for await (const chunk of response.body) {
        const bytes = Buffer.from(chunk); size += bytes.length;
        if (size > item.size || size > MAX_ASSET) throw new Error('组件文件长度不符。');
        hash.update(bytes);
        let offset = 0;
        while (offset < bytes.length) offset += fs.writeSync(fd, bytes, offset, bytes.length - offset);
      }
    } finally { fs.closeSync(fd); }
    if (size !== item.size || hash.digest('hex').toUpperCase() !== item.sha256.toUpperCase()) throw new Error('组件文件摘要不匹配。');
    fs.renameSync(temp, dest);
  }
  async stage(component, envelope, sequence) {
    fs.mkdirSync(this.versions, { recursive: true });
    for (const directory of [this.root, this.versions]) {
      const stat = fs.lstatSync(directory);
      if (!stat.isDirectory() || stat.isSymbolicLink()) throw new Error('组件存储目录不安全。');
    }
    const suffix = crypto.randomBytes(8).toString('hex');
    const stage = path.join(this.versions, `.stage-${suffix}`);
    const directory = `${component.id}-${sequence}-${suffix}`;
    const finalDir = path.join(this.versions, directory);
    fs.mkdirSync(stage);
    let moved = false, accepted = false;
    try {
      const base = this.base[component.id];
      for (const item of base.assets) {
        const name = safeName(item.name), source = path.join(base.sourceDir, ...name.split('/'));
        const dest = path.join(stage, ...name.split('/'));
        if (fileDigest(source) !== String(item.sha256).toUpperCase()) throw new Error('内置组件校验失败。');
        fs.mkdirSync(path.dirname(dest), { recursive: true });
        fs.copyFileSync(source, dest, fs.constants.COPYFILE_EXCL);
      }
      for (const item of component.files) await this.download(item, path.join(stage, ...item.name.split('/')));
      const record = { action: 'apply', revision: component.revision, sequence, directory, baseVersion: this.currentVersion, envelope };
      fs.renameSync(stage, finalDir); moved = true;
      this.validateRecord(component.id, record);
      if (component.id === 'backend' && !await this.healthCheck(finalDir)) throw new Error('后台组件自检失败。');
      accepted = true;
      return record;
    } finally { if (!accepted) this.removeOwnedDirectory(moved ? finalDir : stage); }
  }
  async check({ force = false } = {}) {
    if (this.inFlight) return this.inFlight;
    if (!force && this.now() - this.lastCheck < INTERVAL) return { ok: true, skipped: true };
    this.lastCheck = this.now();
    this.inFlight = (async () => {
      const staged = []; let saved = false;
      try {
        const response = await this.fetch(FEED_URL, { signal: AbortSignal.timeout(12000), cache: 'no-store' });
        if (response.status === 404) { this.status = { state: 'current', message: '暂无组件修复。', lastCheckedAt: this.now() }; return { ok: true, noFeed: true }; }
        if (!response.ok || !response.body) throw new Error(`组件检查失败：HTTP ${response.status}`);
        const chunks = []; let size = 0;
        for await (const chunk of response.body) { size += chunk.length; if (size > MAX_FEED * 2) throw new Error('组件清单过大。'); chunks.push(Buffer.from(chunk)); }
        const envelope = JSON.parse(Buffer.concat(chunks).toString('utf8'));
        const { feed, payloadHash } = verifyEnvelope(envelope, this.publicKey);
        if (feed.sequence < this.state.highestSequence || (feed.sequence === this.state.highestSequence && this.state.payloadHash !== payloadHash)) throw new Error('组件清单序号回退或冲突。');
        const active = { ...this.state.active }, previous = { ...this.state.previous }; const changed = [];
        for (const component of feed.components) {
          if (!compatible(component, this.currentVersion)) continue;
          const prior = active[component.id];
          if (prior && component.revision < prior.revision) throw new Error('组件修订号回退。');
          if (prior && component.revision === prior.revision && prior.baseVersion === this.currentVersion) {
            if (prior.action === 'disable') continue;
            try { this.validateRecord(component.id, prior); continue; } catch {}
          }
          previous[component.id] = prior || null;
          if (component.action === 'disable') active[component.id] = { action: 'disable', revision: component.revision, sequence: feed.sequence, baseVersion: this.currentVersion, envelope };
          else { active[component.id] = await this.stage(component, envelope, feed.sequence); staged.push(active[component.id].directory); }
          changed.push(component.id);
        }
        this.save({ schema: 1, highestSequence: feed.sequence, payloadHash, active, previous });
        saved = true;
        this.status = { state: changed.length ? 'updated' : 'current', message: changed.length ? '组件修复已验证并应用。' : '组件已是最新。', lastCheckedAt: this.now(), changed };
        return { ok: true, changed };
      } catch (error) {
        if (!saved) for (const directory of staged) { try { this.removeOwnedDirectory(path.join(this.versions, directory)); } catch {} }
        this.status = { state: 'error', message: error?.message || String(error), lastCheckedAt: this.now() };
        return { ok: false, error: this.status.message };
      }
    })();
    try { return await this.inFlight; } finally { this.inFlight = null; }
  }
}

module.exports = { ComponentHotfix, verifyEnvelope, FEED_URL, INTERVAL };
