'use strict';

const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const { execFile } = require('node:child_process');
const { promisify } = require('node:util');
const { isNewerVersion, createDownloadMeter } = require('./update-service');

const run = promisify(execFile);
const FEED_URL = 'https://github.com/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/components.json';
const UPDATER_FEED_URL = 'https://github.com/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/updater.json';
const GITEE_FEED_URL = 'https://gitee.com/byssfz04/lifeafter-graphics-launcher/releases/download/launcher-components/components.json';
const GITEE_UPDATER_FEED_URL = 'https://gitee.com/byssfz04/lifeafter-graphics-launcher/releases/download/launcher-components/updater.json';
const GITEE_ASSET_ROOT = 'https://gitee.com/byssfz04/lifeafter-graphics-launcher/releases/download/launcher-components/';
const ASSET_PREFIX = '/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/';
const MAX_FEED = 256 * 1024;
const MAX_ASSET = 80 * 1024 * 1024;
const MAX_TOTAL = 180 * 1024 * 1024;
const INTERVAL = 15 * 60 * 1000;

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
  if (kind === 'updater') return name === 'update-service.js';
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
function verifyEnvelope(envelope, publicKey, profile = 'components') {
  if (!['components', 'updater'].includes(profile)) throw new Error('组件通道无效。');
  const payload = decodeBase64(envelope?.payload, MAX_FEED);
  const signature = decodeBase64(envelope?.signature, 64);
  if (signature.length !== 64 || !crypto.verify(null, payload, publicKey, signature)) throw new Error('组件签名无效。');
  const feed = JSON.parse(payload.toString('utf8'));
  const kind = profile === 'updater' ? 'lifeafter-updater-feed' : 'lifeafter-component-feed';
  const allowedIds = profile === 'updater' ? ['updater'] : ['backend', 'renderer'];
  if (feed.kind !== kind || feed.schema !== 1 || !Number.isSafeInteger(feed.sequence) || feed.sequence < 1 ||
      !Array.isArray(feed.components) || feed.components.length < 1 || feed.components.length > allowedIds.length) throw new Error('组件清单无效。');
  const ids = new Set(); let total = 0;
  for (const component of feed.components) {
    if (!allowedIds.includes(component.id) || ids.has(component.id) ||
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
    if (component.id === 'updater' && (component.files.length !== 1 || component.files[0]?.name !== 'update-service.js')) throw new Error('更新器组件清单无效。');
    const names = new Set();
    for (const item of component.files) {
      const name = safeName(item.name), lower = name.toLowerCase();
      if (!allowedName(component.id, name) || names.has(lower) || !/^[a-f0-9]{64}$/i.test(String(item.sha256 || '')) ||
          !Number.isSafeInteger(item.size) || item.size < 1 || item.size > MAX_ASSET || !validAssetUrl(item.url)) throw new Error('组件文件信息无效。');
      if (component.id === 'updater' && item.size > 8 * 1024 * 1024) throw new Error('更新器组件过大。');
      names.add(lower); total += item.size;
      if (total > MAX_TOTAL) throw new Error('组件文件总量超过限制。');
    }
  }
  if (feed.announcement !== undefined) {
    const a = feed.announcement;
    if (!a || typeof a.title !== 'string' || !a.title.trim() || a.title.length > 100 ||
        typeof a.body !== 'string' || !a.body.trim() || a.body.length > 12000)
      throw new Error('热更新公告标题或正文无效。');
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
  constructor({ dataDir, currentVersion, publicKey, base, fetchImpl = fetch, healthCheck = defaultHealthCheck,
    updaterHealthCheck = async () => false, profile = 'components', onProgress, feedUrls, assetFallback = false, now = Date.now }) {
    if (!['components', 'updater'].includes(profile)) throw new Error('组件通道无效。');
    this.profile = profile;
    this.report = data => { try { onProgress?.(data); } catch {} };
    this.feedUrls = feedUrls || [profile === 'updater' ? UPDATER_FEED_URL : FEED_URL];
    this.assetFallback = assetFallback;
    this.updaterHealthCheck = updaterHealthCheck;
    this.root = path.resolve(dataDir, profile === 'updater' ? 'updater-hotfix' : 'components');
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
          saved.active && typeof saved.active === 'object' && saved.previous && typeof saved.previous === 'object') this.state = saved;
    } catch {}
    if (this.profile === 'updater' && this.state.trial) {
      const record = this.state.active?.updater;
      if (record && record.sequence === this.state.trial.sequence && record.directory === this.state.trial.directory) {
        try { this.rejectUpdater(); } catch { this.state.active = { ...this.state.active }; delete this.state.active.updater; }
      } else {
        const next = { ...this.state }; delete next.trial;
        try { this.save(next); } catch { this.state = next; }
      }
    }
  }
  save(state) {
    fs.mkdirSync(this.root, { recursive: true });
    const temp = path.join(this.root, `state-${crypto.randomBytes(8).toString('hex')}.tmp`);
    try { fs.writeFileSync(temp, JSON.stringify(state), { flag: 'wx' }); fs.renameSync(temp, this.stateFile); }
    finally { try { fs.unlinkSync(temp); } catch {} }
    this.state = state;
  }
  bundledRevision(kind) {
    return this.base[kind]?.bundledRevision || 0;
  }
  publicState() {
    return { ...this.status, backendRevision: this.state.active?.backend?.revision || 0,
      rendererRevision: this.state.active?.renderer?.revision || 0 };
  }
  announcements() {
    const entries = Array.isArray(this.state.announcements) ? this.state.announcements.slice(0,20) : [];
    return entries.flatMap(entry => {
      try {
        const {envelope,at}=entry;
        const {feed,payloadHash} = verifyEnvelope(envelope,this.publicKey,this.profile);
        if (!feed.announcement || this.state.blocked?.[this.profile==='updater'?'updater':'backend']===feed.sequence || feed.sequence > this.state.highestSequence ||
            !feed.components.some(c=>compatible(c,this.currentVersion))) return [];
        return [{id:'hotfix-'+this.profile,version:feed.sequence,digest:payloadHash,
          type:'notice',hotfix:this.profile,startsAt:at,active:true,
          title:feed.announcement.title,body:feed.announcement.body}];
      } catch { return []; }
    });
  }
  validateRecord(kind, record) {
    if (!record || record.action !== 'apply' || record.baseVersion !== this.currentVersion ||
        !new RegExp(`^${kind}-[0-9]+-[a-f0-9]{16}$`).test(String(record.directory || ''))) throw new Error('组件记录无效。');
    const { feed } = verifyEnvelope(record.envelope, this.publicKey, this.profile);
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
    if (!record || record.action === 'disable' || record.revision <= this.bundledRevision(kind)) return null;
    try { return this.validateRecord(kind, record); }
    catch {
      const previous = this.state.previous?.[kind];
      let fallback = null;
      try { if (previous?.action === 'apply' && previous.revision > this.bundledRevision(kind)) fallback = this.validateRecord(kind, previous); } catch {}
      const active = { ...this.state.active }; const prior = { ...this.state.previous };
      if (fallback) active[kind] = previous; else delete active[kind];
      delete prior[kind];
      try { this.save({ ...this.state, active, previous: prior }); } catch {}
      this.status = { state: 'rollback', message: '组件校验失败，已回退到上一个可用版本。', lastCheckedAt: this.now() };
      return fallback;
    }
  }
  rejectUpdater() {
    if (this.profile !== 'updater') throw new Error('只有更新器通道支持运行时回退。');
    const record = this.state.active?.updater;
    if (!record) return false;
    const previous = this.state.previous?.updater;
    let fallback = null;
    try { if (previous?.action === 'apply') { this.validateRecord('updater', previous); fallback = previous; } } catch {}
    const active = { ...this.state.active }, prior = { ...this.state.previous };
    if (fallback) active.updater = fallback; else delete active.updater;
    delete prior.updater;
    const next = { ...this.state, active, previous: prior,
      blocked: { ...this.state.blocked, updater: record.sequence } };
    delete next.trial;
    this.save(next);
    this.status = { state: 'rollback', message: '更新器热修复未通过运行检查，已回退。', lastCheckedAt: this.now() };
    return true;
  }
  updaterCandidate() {
    if (this.profile !== 'updater') throw new Error('组件通道无效。');
    const dir = this.resolve('updater');
    if (!dir) return null;
    const record = this.state.active.updater;
    const { feed } = verifyEnvelope(record.envelope, this.publicKey, this.profile);
    const component = feed.components.find(item => item.id === 'updater' && item.revision === record.revision && item.action === 'apply');
    if (!component) throw new Error('更新器组件记录无效。');
    return { file: path.join(dir, 'update-service.js'), sha256: component.files[0].sha256.toUpperCase(),
      revision: record.revision, sequence: record.sequence, directory: record.directory };
  }
  beginUpdaterTrial(candidate) {
    const record = this.state.active?.updater;
    if (this.profile !== 'updater' || !record || record.sequence !== candidate?.sequence || record.directory !== candidate.directory) throw new Error('更新器组件已改变。');
    this.save({ ...this.state, trial: { sequence: record.sequence, directory: record.directory } });
  }
  finishUpdaterTrial(candidate) {
    const trial = this.state.trial;
    if (!trial || trial.sequence !== candidate?.sequence || trial.directory !== candidate.directory) throw new Error('更新器试运行状态已改变。');
    const next = { ...this.state }; delete next.trial;
    this.save(next);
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
    if (path.dirname(target) !== root || !/^(?:\.stage-[a-f0-9]{16}|(?:backend|renderer|updater)-[0-9]+-[a-f0-9]{16})$/.test(path.basename(target))) throw new Error('组件临时目录无效。');
    try {
      const stat = fs.lstatSync(target);
      const relative = path.relative(fs.realpathSync(root), fs.realpathSync(target));
      if (!stat.isDirectory() || stat.isSymbolicLink() || relative.startsWith('..') || path.isAbsolute(relative)) throw new Error('组件临时目录已改变。');
      fs.rmSync(target, { recursive: true, force: true });
    } catch (error) { if (error.code !== 'ENOENT') throw error; }
  }
  async download(item, dest, progress) {
    const urls = [item.url];
    if (this.assetFallback) urls.push(`${GITEE_ASSET_ROOT}${new URL(item.url).pathname.slice(ASSET_PREFIX.length)}`);
    let lastError;
    for (const url of urls) {
      progress?.(0, null);
      let size = 0;
      const meter = createDownloadMeter(rate => progress?.(size, rate));
      const temp = `${dest}.download`; let opened = false;
      try {
        const response = await this.fetch(url, { redirect: 'follow', signal: AbortSignal.timeout(120000), cache: 'no-store' });
        if (!response.ok || !response.body) throw new Error(`组件下载失败：HTTP ${response.status}`);
        fs.mkdirSync(path.dirname(dest), { recursive: true });
        const fd = fs.openSync(temp, 'wx'); opened = true;
        const hash = crypto.createHash('sha256');
        try {
          for await (const chunk of response.body) {
            const bytes = Buffer.from(chunk); size += bytes.length;
            if (size > item.size || size > MAX_ASSET) throw new Error('组件文件长度不符。');
            hash.update(bytes);
            progress?.(size);
            let offset = 0;
            while (offset < bytes.length) {
              const written = fs.writeSync(fd, bytes, offset, bytes.length - offset);
              if (!written) throw new Error('组件文件写入失败。');
              offset += written;
            }
          }
        } finally { fs.closeSync(fd); }
        if (size !== item.size || hash.digest('hex').toUpperCase() !== item.sha256.toUpperCase()) throw new Error('组件文件摘要不匹配。');
        fs.renameSync(temp, dest);
        return;
      } catch (error) {
        lastError = error;
        if (opened) try { fs.unlinkSync(temp); } catch {}
      } finally { meter.stop(); }
    }
    throw lastError || new Error('组件下载失败。');
  }
  async stage(component, envelope, sequence, progress) {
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
      for (const item of component.files) {
        await this.download(item, path.join(stage, ...item.name.split('/')), (size, rate) => progress?.('download', size, rate));
        progress?.('received', item.size);
      }
      progress?.('verify');
      const record = { action: 'apply', revision: component.revision, sequence, directory, baseVersion: this.currentVersion, envelope };
      fs.renameSync(stage, finalDir); moved = true;
      this.validateRecord(component.id, record);
      if (component.id === 'backend' && !await this.healthCheck(finalDir)) throw new Error('后台组件自检失败。');
      if (component.id === 'updater' && !await this.updaterHealthCheck(path.join(finalDir, 'update-service.js'), component.files[0].sha256)) throw new Error('更新器组件自检失败。');
      accepted = true;
      return record;
    } finally { if (!accepted) this.removeOwnedDirectory(moved ? finalDir : stage); }
  }
  async check({ force = false } = {}) {
    if (this.inFlight) return this.inFlight;
    if (!force && this.now() - this.lastCheck < INTERVAL) return { ok: true, skipped: true };
    this.lastCheck = this.now();
    this.inFlight = (async () => {
      const staged = []; let saved = false, snapshot;
      const emit = patch => {
        snapshot = { ...snapshot, ...patch };
        this.report(snapshot);
      };
      try {
        let envelope, feed, payloadHash, lastError, missing = 0;
        for (const url of this.feedUrls) {
          try {
            const response = await this.fetch(url, { signal: AbortSignal.timeout(12000), cache: 'no-store' });
            if (response.status === 404) { missing++; continue; }
            if (!response.ok || !response.body) throw new Error(`组件检查失败：HTTP ${response.status}`);
            const chunks = []; let size = 0;
            for await (const chunk of response.body) { size += chunk.length; if (size > MAX_FEED * 2) throw new Error('组件清单过大。'); chunks.push(Buffer.from(chunk)); }
            const candidate = JSON.parse(Buffer.concat(chunks).toString('utf8'));
            const verified = verifyEnvelope(candidate, this.publicKey, this.profile);
            if (verified.feed.sequence < this.state.highestSequence || (verified.feed.sequence === this.state.highestSequence && this.state.payloadHash !== verified.payloadHash)) throw new Error('组件清单序号回退或冲突。');
            this.source = url === GITEE_FEED_URL || url === GITEE_UPDATER_FEED_URL ? 'Gitee' : 'GitHub';
            envelope = candidate; feed = verified.feed; payloadHash = verified.payloadHash;
            break;
          } catch (error) { lastError = error; }
        }
        if (!feed) {
          if (missing === this.feedUrls.length) { this.status = { state: 'current', message: '暂无组件修复。', lastCheckedAt: this.now() }; return { ok: true, noFeed: true }; }
          throw lastError || new Error('组件检查失败。');
        }
        const active = { ...this.state.active }, previous = { ...this.state.previous }; const changed = [];
        const blocked = { ...this.state.blocked };
        const plan = [];
        for (const component of feed.components) {
          if (!compatible(component, this.currentVersion)) continue;
          if (component.action === 'apply' && component.revision <= this.bundledRevision(component.id)) continue;
          if (blocked[component.id] === feed.sequence) continue;
          const prior = active[component.id];
          if (prior && component.revision < prior.revision) throw new Error('组件修订号回退。');
          if (prior && component.revision === prior.revision && prior.baseVersion === this.currentVersion) {
            if (prior.action === 'disable') continue;
            try { this.validateRecord(component.id, prior); continue; } catch {}
          }
          plan.push(component);
        }
        const items = plan.map(({id,revision,action,files}) => ({
          id, revision, action, size: (files || []).reduce((n,f) => n + f.size, 0)
        }));
        const total = items.reduce((n,item) => n + item.size, 0);
        let received = 0;
        for (const [index,component] of plan.entries()) {
          const prior = active[component.id];
          emit({profile:this.profile, sequence:feed.sequence, items, index, total, bytes:received, phase:'prepare'});
          const progress = (phase, size = 0, rate) => {
            if (phase === 'received') { received += size; return; }
            const bytes = received + size;
            const bytesPerSecond = phase !== 'download' ? null : rate === undefined ? snapshot.bytesPerSecond : rate;
            if (bytesPerSecond !== snapshot.bytesPerSecond || phase !== snapshot.phase || Math.floor(bytes * 100 / total) !== Math.floor(snapshot.bytes * 100 / total))
              emit({phase, bytes, bytesPerSecond});
          };
          previous[component.id] = prior || null;
          if (component.action === 'disable') active[component.id] = { action: 'disable', revision: component.revision, sequence: feed.sequence, baseVersion: this.currentVersion, envelope };
          else { active[component.id] = await this.stage(component, envelope, feed.sequence, progress); staged.push(active[component.id].directory); }
          delete blocked[component.id];
          changed.push(component.id);
        }
        if (snapshot) emit({phase:"apply", bytes:received});
        let announcements = Array.isArray(this.state.announcements) ? this.state.announcements.filter(a=>a?.envelope) : [];
        if (changed.length && feed.announcement) {
          announcements = [{envelope,at:new Date(this.now()).toISOString()},
            ...announcements.filter(a=>a.envelope.payload!==envelope.payload)].slice(0,20);
        }
        this.save({ schema: 1, highestSequence: feed.sequence, payloadHash, active, previous, blocked, announcements });
        saved = true;
        this.status = { state: changed.length ? 'updated' : 'current', message: changed.length ? '组件修复已验证并应用。' : '组件已是最新。', lastCheckedAt: this.now(), changed };
        if (snapshot) emit({phase:'saved'});
        return { ok: true, changed };
      } catch (error) {
        if (!saved) for (const directory of staged) { try { this.removeOwnedDirectory(path.join(this.versions, directory)); } catch {} }
        this.status = { state: 'error', message: error?.message || String(error), lastCheckedAt: this.now() };
        if (snapshot) emit({phase:'failed', error:this.status.message});
        return { ok: false, error: this.status.message };
      }
    })();
    try { return await this.inFlight; } finally { this.inFlight = null; }
  }
}

module.exports = { ComponentHotfix, verifyEnvelope, FEED_URL, GITEE_FEED_URL, UPDATER_FEED_URL, GITEE_UPDATER_FEED_URL, INTERVAL };
