const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const backendDir = path.join(__dirname, 'backend');
const snapshotDir = path.join(__dirname, '..', 'config-reference', '20261129-super-extreme');
const snapshot = JSON.parse(fs.readFileSync(path.join(snapshotDir, 'qualityconfig.json'), 'utf8'));
const optSnapshot = JSON.parse(fs.readFileSync(path.join(snapshotDir, 'optconfig-graphics.json'), 'utf8'));
const temporary = fs.mkdtempSync(path.join(os.tmpdir(), 'lifeafter-super-extreme-'));
const runtime = path.join(temporary, 'runtime');
const root = path.join(temporary, 'game');
const docs = path.join(root, 'Documents');
const configs = path.join(docs, 'configs');
const pc = path.join(configs, 'pcconfig');
const quality = path.join(configs, 'qualityconfig');
const opt = path.join(configs, 'optconfig');
const installedData = path.join(temporary, 'installed-data');
const testInstalledBackups = process.env.LIFEAFTER_TEST_INSTALLED_BACKUPS === '1';
const backups = testInstalledBackups ? path.join(installedData, 'profile_backups') : path.join(configs, 'profile_backups');
const exe = path.join(runtime, 'LifeAfterBackend.exe');

function run(args, success = true) {
  const env = testInstalledBackups ? { ...process.env, LIFEAFTER_PROFILE_BACKUP_DIR: backups,
    LIFEAFTER_SAVED_ROOT_FILE: path.join(installedData, 'game-root.txt'),
    LIFEAFTER_LAUNCHER_DATA_DIR: path.join(installedData, 'logs') } : process.env;
  const result = spawnSync(exe, args, { encoding: 'utf8', timeout: 120000, windowsHide: true, env });
  if (result.error) throw result.error;
  assert.equal(result.status === 0, success, `${args.join(' ')}: ${result.stdout}\n${result.stderr}`);
  return (success ? result.stdout : result.stderr).replace(/^\uFEFF/, '');
}

function sha(data) { return crypto.createHash('sha256').update(data).digest('hex').toUpperCase(); }
function fileSha(filename) {
  const hash = crypto.createHash('sha256');
  const fd = fs.openSync(filename, 'r');
  const block = Buffer.allocUnsafe(4 * 1024 * 1024);
  try {
    let count;
    while ((count = fs.readSync(fd, block, 0, block.length, null)) > 0) hash.update(block.subarray(0, count));
  } finally { fs.closeSync(fd); }
  return hash.digest('hex').toUpperCase();
}
function readJson(filename) { return JSON.parse(fs.readFileSync(filename, 'utf8')); }
function verifySnapshot(frame) {
  const actual = readJson(quality);
  for (const [key, value] of Object.entries(snapshot)) {
    assert.deepEqual(actual[key], key === 'frame' ? frame : value, `quality.${key}`);
  }
  assert.deepEqual(actual.future_graphics_setting, { frame: 7, text: 'a,b:}\\"', nested: [{ resolution: [9, 9] }] });
  assert.deepEqual(readJson(pc).keymap, { MOVE_RUN: [87, 1] });
  assert.deepEqual(readJson(pc).future_pc_setting.resolution, [5, 5]);
  assert.deepEqual(readJson(pc).resolution, [2560, 1440]);
  assert.equal(readJson(pc).full_screen, true);
  assert.equal(readJson(pc).vsync, 1);
  assert.deepEqual(readJson(opt), { ...optSnapshot, unrelated: { yingguang_sen: 0.3, mode: 'keep' } });
}

try {
  assert.equal(Object.keys(snapshot).length, 70);
  assert.deepEqual(
    [snapshot.shadow, snapshot.plant, snapshot.shadow_distance_scale, snapshot.hidden_specific_shrub,
      snapshot.plant_distance_scale, snapshot.anisotropic_filter, snapshot.shadow_distance],
    [4, 2, 1, 1, 1, 1, 4]);
  assert.deepEqual([snapshot.btn_preset_mode, snapshot.last_preset_mode, snapshot.dlss_quality,
    snapshot.TAA, snapshot.dlss_fg_mode], [3, 3, 2, null, 0]);
  fs.mkdirSync(runtime, { recursive: true });
  fs.mkdirSync(configs, { recursive: true });
  for (const name of ['LifeAfterBackend.exe', 'K4os.Compression.LZ4.dll', 'System.Buffers.dll', 'System.Memory.dll', 'System.Numerics.Vectors.dll', 'System.Runtime.CompilerServices.Unsafe.dll']) {
    fs.copyFileSync(path.join(backendDir, name), path.join(runtime, name));
  }
  fs.writeFileSync(path.join(root, 'mingrizhihou.exe'), 'fixture');
  fs.writeFileSync(path.join(runtime, 'LifeAfterLauncher.path'), root);
  if (testInstalledBackups) {
    fs.mkdirSync(installedData, { recursive: true });
    fs.writeFileSync(path.join(installedData, 'game-root.txt'), root);
  }
  const originalPc = '{"resolution":[1280,720],"full_screen":true,"vsync":1,"keymap":{"MOVE_RUN":[87,1]},"future_pc_setting":{"resolution":[5,5]}}';
  const changedQuality = Object.fromEntries(Object.entries(snapshot).map(([key, value]) => [key,
    value === null ? 'not null' : typeof value === 'number' ? value + 3 : typeof value === 'boolean' ? !value : 'different']));
  delete changedQuality.dlss_fg_mode; // Exercise both replacing existing fields and adding a missing one.
  const originalQuality = JSON.stringify({ ...changedQuality, frame: 2,
    future_graphics_setting: { frame: 7, text: 'a,b:}\\"', nested: [{ resolution: [9, 9] }] } });
  const originalOpt = JSON.stringify({ yingguang_sen: 0.5, illum_auto_switch: 1,
    unrelated: { yingguang_sen: 0.3, mode: 'keep' } });
  fs.writeFileSync(pc, originalPc);
  fs.writeFileSync(quality, originalQuality);
  fs.writeFileSync(opt, originalOpt);

  const fallback = run(['--apply', '超极致画质']);
  if (testInstalledBackups) assert(!fs.existsSync(path.join(configs, 'profile_backups')));
  assert.match(fallback, /帧率已回退至 120 FPS/);
  verifySnapshot(4);
  assert.match(run(['--read-summary']), /当前档位：超极致画质.*frame=4/);
  const journals = () => fs.readdirSync(backups).filter(name => /^super-extreme-.*\.json$/.test(name));
  const journal = readJson(path.join(backups, journals()[0]));
  assert.equal(journal.state, 'committed');
  assert.equal(journal.pcBeforeSha256, sha(Buffer.from(originalPc)));
  assert.equal(journal.qualityBeforeSha256, sha(Buffer.from(originalQuality)));
  assert.equal(journal.optBeforeSha256, sha(Buffer.from(originalOpt)));
  assert.equal(fileSha(journal.pcBackup), journal.pcBeforeSha256);
  assert.equal(fileSha(journal.qualityBackup), journal.qualityBeforeSha256);
  assert.equal(fileSha(journal.optBackup), journal.optBeforeSha256);
  assert.equal(fileSha(pc), journal.pcAfterSha256);
  assert.equal(fileSha(quality), journal.qualityAfterSha256);
  assert.equal(fileSha(opt), journal.optAfterSha256);

  const appliedOpt = fs.readFileSync(opt);
  fs.writeFileSync(opt, originalOpt);
  assert.doesNotMatch(run(['--read-summary']), /当前档位：超极致画质/);
  fs.writeFileSync(opt, appliedOpt);

  const invalid = '{"frame":4,"frame":2}';
  fs.writeFileSync(quality, invalid);
  const beforeInvalidPc = fs.readFileSync(pc);
  assert.match(run(['--apply', '超极致画质'], false), /重复字段/);
  assert.equal(fs.readFileSync(quality, 'utf8'), invalid);
  assert.deepEqual(fs.readFileSync(pc), beforeInvalidPc);
  assert.deepEqual(fs.readFileSync(opt), appliedOpt);

  fs.writeFileSync(quality, originalQuality);
  const beforeInvalidQuality = fs.readFileSync(quality);
  for (const invalidOpt of ['{"yingguang_sen":1}', '{"yingguang_sen":1,"illum_auto_switch":"unknown"}',
    '{"yingguang_sen":1,"yingguang_sen":2,"illum_auto_switch":0}']) {
    fs.writeFileSync(opt, invalidOpt);
    assert.match(run(['--apply', '超极致画质'], false), /荧光字段|重复字段/);
    assert.equal(fs.readFileSync(opt, 'utf8'), invalidOpt);
    assert.deepEqual(fs.readFileSync(pc), beforeInvalidPc);
    assert.deepEqual(fs.readFileSync(quality), beforeInvalidQuality);
  }
  fs.unlinkSync(opt);
  assert.match(run(['--apply', '超极致画质'], false), /缺少游戏荧光配置/);
  assert.deepEqual(fs.readFileSync(pc), beforeInvalidPc);
  assert.deepEqual(fs.readFileSync(quality), beforeInvalidQuality);
  fs.writeFileSync(opt, originalOpt);
  const pendingJournal = path.join(backups, 'super-extreme-test-pending.json');
  fs.writeFileSync(pendingJournal, '{"state":"prepared"}');
  assert.match(run(['--apply', '超极致画质'], false), /上次超极致画质操作未完成/);
  assert.equal(fs.readFileSync(quality, 'utf8'), originalQuality);
  assert.deepEqual(fs.readFileSync(pc), beforeInvalidPc);
  fs.unlinkSync(pendingJournal);

  // Optional integration: use read-only copies of an explicitly supplied,
  // already enabled native-FPS installation. No game files are modified.
  const source = process.env.LIFEAFTER_SUPER_EXTREME_NATIVE_SOURCE;
  if (source) {
    const names = ['script.py314.lc.npk', 'script.py3.npk'];
    const sourceHashes = new Map();
    for (const name of names) {
      const src = path.join(source, name);
      const dest = path.join(docs, name);
      sourceHashes.set(name, fileSha(src));
      fs.copyFileSync(src, dest);
      assert.equal(fileSha(dest), sourceHashes.get(name), `copy ${name}`);
    }
    fs.copyFileSync(path.join(source, 'update.ini'), path.join(docs, 'update.ini'));
    assert.equal(JSON.parse(run(['--native-fps-status', root])).state, 'native');
    assert.match(run(['--apply', '超极致画质']), /帧率配置：360 FPS/);
    verifySnapshot(10);
    assert.match(run(['--read-summary']), /当前档位：超极致画质.*frame=10/);

    const pending = path.join(docs, 'script.py314.lc.npk.part');
    fs.writeFileSync(pending, 'fixture');
    const future = new Date(Date.now() + 60000);
    fs.utimesSync(pending, future, future);
    assert.match(run(['--apply', '超极致画质']), /帧率已回退至 120 FPS/);
    verifySnapshot(4);
    fs.unlinkSync(pending);
    for (const name of names) assert.equal(fileSha(path.join(source, name)), sourceHashes.get(name), `source ${name}`);
  }
  console.log(`super-extreme tests passed (${Object.keys(snapshot).length} captured settings; native integration ${source ? 'passed' : 'not requested'})`);
} finally {
  const resolved = path.resolve(temporary);
  if (path.dirname(resolved) !== path.resolve(os.tmpdir()) || !path.basename(resolved).startsWith('lifeafter-super-extreme-')) {
    throw new Error(`Refusing to remove unexpected test path: ${resolved}`);
  }
  fs.rmSync(resolved, { recursive: true, force: true });
}
