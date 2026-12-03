'use strict';
const assert = require('node:assert/strict');
const { InstalledUpdateConsent } = require('./installed-update-consent');
const gate = new InstalledUpdateConsent();
const release = version => ({ ok: true, updateAvailable: true, release: { tag_name: `v${version}` },
  asset: { name: `LifeAfterLauncher-Setup-${version}.exe` }, expectedDigest: 'A'.repeat(64) });
assert.throws(() => gate.offer({ ok: true, updateAvailable: true }), /不完整/);
assert.equal(gate.offer(release('3.1.0')).updatePromptSerial, 1);
assert.equal(gate.current().version, '3.1.0');
assert(gate.postpone());
assert(gate.publicState().updatePostponed);
assert.equal(gate.offer(release('3.1.0')).updatePromptSerial, 1);
assert.equal(gate.offer(release('3.1.0'), true).updatePromptSerial, 2);
assert.equal(gate.offer(release('4.0.0')).updatePromptSerial, 3);
gate.clear();
assert.equal(gate.current(), null);
assert.equal(gate.postpone(), false);
console.log('installed update consent tests passed');
