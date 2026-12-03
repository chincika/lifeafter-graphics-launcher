'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { prepareInstalledData, MARKER } = require('./installed-data');

const work = fs.mkdtempSync(path.join(os.tmpdir(), 'launcher-data-test-'));
const mkdir = name => { const dir = path.join(work, name); fs.mkdirSync(dir, { recursive: true }); return dir; };
const write = (dir, name, content) => { const file = path.join(dir, name); fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, content); };
try {
  const legacy = mkdir('legacy'), localLegacy = mkdir('legacy-local'), install = mkdir('installed');
  write(localLegacy, 'fps-consent.txt', 'existing consent');
  write(localLegacy, 'auto-fps-profiles/old.json', 'old profile');
  for (const [name, content] of Object.entries({
    'game-root.txt': 'fixture game path', 'background-settings.json': '{"primaryAccount":"fixture"}',
    'history/launch-history.json': '{"sessions":[1]}', 'auto-fps-profiles/profile.json': '{"safe":true}',
    'protected-backups/backup.bin': 'backup', 'Local Storage/leveldb/000001.log': 'theme-state',
    'Cache/large.tmp': 'cache', 'runtime/backend.exe': 'generated', 'updates/setup.exe': 'temporary', 'lockfile': ''
  })) write(legacy, name, content);
  const result = prepareInstalledData({ installRoot: install, legacyDir: legacy, legacyLocalDir: localLegacy });
  assert.equal(result.state, 'migrated');
  assert.equal(result.dataDir, path.join(install, 'data'));
  for (const name of ['game-root.txt', 'background-settings.json', 'history/launch-history.json',
    'auto-fps-profiles/profile.json', 'protected-backups/backup.bin', 'Local Storage/leveldb/000001.log']) {
    assert.deepEqual(fs.readFileSync(path.join(result.dataDir, name)), fs.readFileSync(path.join(legacy, name)));
  }
  assert(!fs.existsSync(path.join(result.dataDir, 'Cache')));
  assert(!fs.existsSync(path.join(result.dataDir, 'runtime')));
  assert(!fs.existsSync(path.join(result.dataDir, 'updates')));
  assert(fs.existsSync(path.join(result.dataDir, MARKER)));
  assert.equal(fs.readFileSync(path.join(result.dataDir, 'legacy-local/fps-consent.txt'), 'utf8'), 'existing consent');
  assert.equal(fs.readFileSync(path.join(result.dataDir, 'legacy-local/auto-fps-profiles/old.json'), 'utf8'), 'old profile');
  assert(fs.existsSync(path.join(legacy, 'protected-backups/backup.bin')));
  write(result.dataDir, 'game-root.txt', 'newer install data');
  assert.equal(prepareInstalledData({ installRoot: install, legacyDir: legacy }).state, 'existing');
  assert.equal(fs.readFileSync(path.join(result.dataDir, 'game-root.txt'), 'utf8'), 'newer install data');

  const cleanInstall = mkdir('clean-install');
  assert.equal(prepareInstalledData({ installRoot: cleanInstall, legacyDir: path.join(work, 'missing') }).state, 'new');
  const existingInstall = mkdir('existing-install');
  write(existingInstall, 'data/keep.txt', 'do not overwrite');
  assert.equal(prepareInstalledData({ installRoot: existingInstall, legacyDir: legacy }).state, 'existing');
  assert.equal(fs.readFileSync(path.join(existingInstall, 'data/keep.txt'), 'utf8'), 'do not overwrite');

  const changing = mkdir('changing'), interrupted = mkdir('interrupted');
  write(changing, 'settings.json', 'first');
  const copyFile = fs.copyFileSync;
  fs.copyFileSync = function (...args) { const value = copyFile.apply(this, args); fs.writeFileSync(args[0], 'changed'); return value; };
  try { assert.throws(() => prepareInstalledData({ installRoot: interrupted, legacyDir: changing }), /正在变化/); }
  finally { fs.copyFileSync = copyFile; }
  assert(!fs.existsSync(path.join(interrupted, 'data')));
  assert.deepEqual(fs.readdirSync(interrupted), []);
  assert.throws(() => prepareInstalledData({ installRoot: legacy, legacyDir: legacy }), /重叠/);
  console.log('installed data migration tests passed');
} finally { fs.rmSync(work, { recursive: true, force: true }); }
