'use strict';

// A window's visual size or position in a process list does not identify the
// user's main account. Track an explicit selection, or a uniquely observed
// main launch, and never silently promote another running account.
function accountName(instance) {
  const name = String(instance?.name || '').trim();
  if (!name || name.length > 80 || name === '主号' || /^小号\s*\d*$/u.test(name) ||
      /^实例_\d+$/u.test(name)) return '';
  return name;
}

function processStart(instance, capturedAt) {
  if (instance?.runningSeconds === null || instance?.runningSeconds === undefined) return null;
  const elapsed = Number(instance?.runningSeconds);
  if (!Number.isFinite(elapsed) || elapsed < 0) return null;
  return capturedAt - elapsed * 1000;
}

class InstanceIdentity {
  constructor({ settingsStore, now = Date.now }) {
    this.settingsStore = settingsStore;
    this.now = now;
    this.current = null;
    this.pending = null;
  }

  queueMainLaunch(existingPids, startedAt = this.now()) {
    this.pending = {
      existing: new Set((existingPids || []).map(Number)),
      startedAt: Number(startedAt),
      expiresAt: Number(startedAt) + 120000
    };
  }

  select(instance, capturedAt, remember = true) {
    const pid = Number(instance?.pid);
    if (!Number.isSafeInteger(pid) || pid <= 0) return false;
    const name = accountName(instance);
    if (remember) this.settingsStore.update({ primaryAccount: name });
    this.current = { pid, startedAt: processStart(instance, capturedAt) };
    this.pending = null;
    return true;
  }

  observe(snapshot) {
    const capturedAt = Number(snapshot?.capturedAt) || this.now();
    const instances = Array.isArray(snapshot?.instances) ? snapshot.instances : [];
    const current = this.current && instances.find(item => {
      if (Number(item.pid) !== this.current.pid) return false;
      const startedAt = processStart(item, capturedAt);
      return this.current.startedAt === null || startedAt === null ||
        Math.abs(startedAt - this.current.startedAt) < 5000;
    });
    if (!current) this.current = null;

    if (this.pending) {
      if (capturedAt > this.pending.expiresAt) {
        this.pending = null;
      } else {
        const candidates = instances.filter(item => {
          const start = processStart(item, capturedAt);
          return Number.isSafeInteger(Number(item.pid)) && Number(item.pid) > 0 &&
            !this.pending.existing.has(Number(item.pid)) && start !== null &&
            start >= this.pending.startedAt - 5000 && start <= capturedAt + 1000;
        });
        // Multiple new processes are ambiguous; wait for an explicit choice.
        if (candidates.length === 1) {
          try { this.select(candidates[0], capturedAt); }
          catch { this.current = { pid: Number(candidates[0].pid), startedAt: processStart(candidates[0], capturedAt) }; this.pending = null; }
        }
      }
    }

    if (!this.current) {
      const preferred = String(this.settingsStore.get().primaryAccount || '');
      const matches = preferred ? instances.filter(item => accountName(item) === preferred) : [];
      if (matches.length === 1) this.select(matches[0], capturedAt, false);
    }

    // A game ID can appear after its process is initially detected. Remember
    // it only for a process whose main role was already established.
    const selected = this.current && instances.find(item => Number(item.pid) === this.current.pid);
    const name = accountName(selected);
    if (name && this.settingsStore.get().primaryAccount !== name) {
      try { this.settingsStore.update({ primaryAccount: name }); } catch { /* Keep monitoring if settings are read-only. */ }
    }
    return {
      ...snapshot,
      instances: instances.map(item => ({
        ...item,
        isPrimary: Boolean(this.current && Number(item.pid) === this.current.pid)
      }))
    };
  }
}

module.exports = { InstanceIdentity, accountName, processStart };
