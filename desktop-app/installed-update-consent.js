'use strict';

// Checking a release is deliberately separate from downloading or installing it.
class InstalledUpdateConsent {
  constructor() { this.pending = null; this.declinedVersion = ''; this.promptSerial = 0; }
  offer(checked, manual = false) {
    if (!checked?.ok || !checked.updateAvailable || !checked.asset || !/^[a-f0-9]{64}$/i.test(String(checked.expectedDigest || ''))) {
      throw new Error('更新信息不完整，不能请求安装。');
    }
    const version = String(checked.release?.tag_name || '').replace(/^v/i, '');
    if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(version)) throw new Error('更新版本号无效。');
    const changed = this.pending?.version !== version;
    this.pending = { version, asset: checked.asset, expectedDigest: checked.expectedDigest };
    if (manual || (changed && this.declinedVersion !== version)) this.promptSerial += 1;
    return this.publicState();
  }
  postpone() {
    if (!this.pending) return false;
    this.declinedVersion = this.pending.version;
    return true;
  }
  current() { return this.pending; }
  clear() { this.pending = null; }
  publicState() {
    return { awaitingConsent: Boolean(this.pending), updatePromptSerial: this.promptSerial,
      updatePostponed: Boolean(this.pending && this.declinedVersion === this.pending.version) };
  }
}

module.exports = { InstalledUpdateConsent };
