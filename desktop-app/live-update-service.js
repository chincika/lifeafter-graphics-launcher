'use strict';

const crypto = require('node:crypto');
const fs = require('node:fs');
const Module = require('node:module');

function loadVerifiedUpdater(candidate) {
  if (!candidate || !/^[a-f0-9]{64}$/i.test(String(candidate.sha256 || ''))) throw new Error('更新器热修复摘要无效。');
  const stat = fs.lstatSync(candidate.file);
  if (!stat.isFile() || stat.isSymbolicLink() || stat.size < 1 || stat.size > 8 * 1024 * 1024) throw new Error('更新器热修复文件无效。');
  const bytes = fs.readFileSync(candidate.file);
  if (crypto.createHash('sha256').update(bytes).digest('hex').toUpperCase() !== candidate.sha256.toUpperCase()) throw new Error('更新器热修复文件已改变。');
  // Compile exactly the verified bytes rather than reopening an unchecked path.
  const loaded = new Module(candidate.file, module);
  loaded.filename = candidate.file;
  loaded.paths = [];
  loaded.require = request => {
    if (typeof request !== 'string' || !request.startsWith('node:') || !Module.isBuiltin(request)) throw new Error('更新器热修复只能使用内置模块。');
    return Module.prototype.require.call(loaded, request);
  };
  loaded._compile(bytes.toString('utf8'), candidate.file);
  if (typeof loaded.exports?.UpdateService !== 'function') throw new Error('更新器热修复接口无效。');
  return loaded.exports.UpdateService;
}

function validateService(service, version) {
  for (const name of ['check', 'download', 'publicState', 'updateState']) {
    if (typeof service?.[name] !== 'function') throw new Error('更新器热修复接口无效。');
  }
  if (service.publicState()?.currentVersion !== version) throw new Error('更新器热修复版本不匹配。');
}

function transferableState(state, service, version) {
  const allowed = new Set(Object.keys(service.publicState()));
  const result = Object.fromEntries(Object.entries(state || {}).filter(([name]) => allowed.has(name)));
  result.currentVersion = version;
  return result;
}

class LiveUpdateService {
  constructor({ UpdateService, options, canSwitch = () => true, probe, beginTrial, finishTrial, reject }) {
    this.UpdateService = UpdateService;
    this.options = options;
    this.canSwitch = canSwitch;
    this.probe = probe;
    this.beginTrial = beginTrial;
    this.finishTrial = finishTrial;
    this.reject = reject;
    this.builtin = new UpdateService(options);
    validateService(this.builtin, options.currentVersion);
    this.current = this.builtin;
    this.previous = this.builtin;
    this.previousActive = null;
    this.active = null;
    this.pending = null;
    this.serial = 0;
    this.inFlight = 0;
    this.activating = false;
  }
  publicState() { return this.current.publicState(); }
  updateState(patch) { return this.current.updateState(patch); }
  async schedule(candidate) {
    if (candidate && this.active?.sequence === candidate.sequence && this.active?.directory === candidate.directory) return { ok: true, unchanged: true };
    if (!candidate && !this.active && !this.pending) return { ok: true, unchanged: true };
    this.pending = { candidate, serial: ++this.serial };
    return this.activatePending();
  }
  async activatePending() {
    if (!this.pending || this.activating || this.inFlight || !this.canSwitch()) return { ok: true, deferred: true };
    const pending = this.pending;
    this.activating = true;
    let trialStarted = false;
    try {
      if (pending.candidate && !await this.probe(pending.candidate.file, pending.candidate.sha256)) throw new Error('更新器热修复自检失败。');
      if (this.pending?.serial !== pending.serial || this.inFlight || !this.canSwitch()) return { ok: true, deferred: true };
      const previous = this.current;
      const state = previous.publicState();
      let next = this.builtin;
      if (pending.candidate) {
        this.beginTrial(pending.candidate); trialStarted = true;
        const Candidate = loadVerifiedUpdater(pending.candidate);
        next = new Candidate(this.options);
        validateService(next, this.options.currentVersion);
      }
      this.current = next;
      try {
        next.updateState(transferableState(state, next, this.options.currentVersion));
        if (trialStarted) this.finishTrial(pending.candidate);
      } catch (error) { this.current = previous; throw error; }
      this.previous = previous;
      this.previousActive = this.active;
      this.active = pending.candidate;
      if (this.pending?.serial === pending.serial) this.pending = null;
      return { ok: true, changed: true };
    } catch (error) {
      if (this.pending?.serial === pending.serial) this.pending = null;
      if (pending.candidate) try { this.reject(pending.candidate); } catch {}
      return { ok: false, error: error?.message || String(error) };
    } finally {
      this.activating = false;
      if (this.pending && this.pending.serial !== pending.serial && !this.inFlight && this.canSwitch()) {
        queueMicrotask(() => { void this.activatePending(); });
      }
    }
  }
  async invoke(method, args) {
    const service = this.current;
    const candidate = this.active;
    const oldState = service.publicState();
    this.inFlight++;
    try {
      const result = await service[method](...args);
      if (!result || typeof result.ok !== 'boolean') throw new Error('更新器返回结果无效。');
      return result;
    } catch (error) {
      if (!candidate || this.current !== service) throw error;
      this.current = this.previous || this.builtin;
      this.active = this.previousActive;
      this.current.updateState(transferableState(oldState, this.current, this.options.currentVersion));
      try { this.reject(candidate); } catch {}
      if (method === 'check') return await this.current.check(...args);
      return { ok: false, error: '更新器热修复出现异常，已回退，请重试。', state: this.publicState() };
    } finally {
      this.inFlight--;
      if (this.pending) void this.activatePending();
    }
  }
  check(...args) { return this.invoke('check', args); }
  download(...args) { return this.invoke('download', args); }
}

module.exports = { LiveUpdateService, loadVerifiedUpdater };
