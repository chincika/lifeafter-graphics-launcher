'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'launcher-backend-path-test-'));
try {
  const exe = path.join(__dirname, 'backend', 'LifeAfterBackend.exe');
  const env = { ...process.env, LIFEAFTER_FPS_CONSENT_FILE: path.join(dir, 'data', 'fps-consent.txt'),
    LIFEAFTER_SAVED_ROOT_FILE: path.join(dir, 'data', 'game-root.txt'), LIFEAFTER_LAUNCHER_DATA_DIR: path.join(dir, 'data', 'logs') };
  const run = args => {
    const result = spawnSync(exe, args, { env, windowsHide: true, encoding: 'utf8', timeout: 30000 });
    if (result.error) throw result.error;
    assert.equal(result.status, 0, result.stderr);
    return result.stdout.replace(/^\uFEFF/, '').trim();
  };
  assert.equal(JSON.parse(run(['--fps-consent-status'])).accepted, false);
  assert.equal(JSON.parse(run(['--fps-consent-accept', '2026-10-06-v1'])).ok, true);
  assert.equal(JSON.parse(run(['--fps-consent-status'])).accepted, true);
  assert(fs.existsSync(env.LIFEAFTER_FPS_CONSENT_FILE));
  const protectedId = run(['--fps-install-id', path.join(dir, '游戏\u00df')]);
  assert.match(protectedId, /^[A-F0-9]{16}$/);
  assert.equal(run(['--fps-install-id', path.join(dir, '游戏\u00df')]), protectedId);
  const invalidId = spawnSync(exe, ['--fps-install-id', 'relative-path'], { env, windowsHide: true, encoding: 'utf8', timeout: 30000 });
  assert.notEqual(invalidId.status, 0);
  const graphics = spawnSync(process.execPath, [path.join(__dirname, 'super-extreme.test.js')], {
    env: { ...process.env, LIFEAFTER_TEST_INSTALLED_BACKUPS: '1' }, encoding: 'utf8', timeout: 120000, windowsHide: true
  });
  if (graphics.error) throw graphics.error;
  assert.equal(graphics.status, 0, `${graphics.stdout}\n${graphics.stderr}`);
  console.log('installed backend data and backup path tests passed');
} finally { fs.rmSync(dir, { recursive: true, force: true }); }
