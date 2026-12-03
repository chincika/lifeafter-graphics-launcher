'use strict';

const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');

// These are regenerated runtime/browser caches or files that can be held open
// by the old process. User settings, history, backup and profile folders are
// retained, including unknown non-cache files for forward compatibility.
const CACHE_DIRS = new Set(['cache', 'code cache', 'gpucache', 'dawngraphitecache',
  'dawnwebgpucache', 'grshadercache', 'shadercache', 'blob_storage', 'crashpad',
  'runtime', 'updates']);
const TRANSIENT_FILES = new Set(['lockfile', 'lock', 'dips', 'dips-wal', 'dips-shm',
  'sharedstorage', 'sharedstorage-wal', 'sharedstorage-shm']);
const MARKER = '.installed-data-migration.json';

function inside(parent, child) {
  const relative = path.relative(path.resolve(parent), path.resolve(child));
  return relative === '' || (!relative.startsWith(`..${path.sep}`) && relative !== '..' && !path.isAbsolute(relative));
}

function digestFile(file) {
  const hash = crypto.createHash('sha256');
  const fd = fs.openSync(file, 'r');
  const buffer = Buffer.allocUnsafe(1024 * 1024);
  try {
    let count;
    while ((count = fs.readSync(fd, buffer, 0, buffer.length, null)) > 0) hash.update(buffer.subarray(0, count));
  } finally { fs.closeSync(fd); }
  return hash.digest('hex');
}

function shouldSkip(relative, entry) {
  const name = entry.name.toLowerCase();
  if (entry.isDirectory() && CACHE_DIRS.has(name)) return true;
  return entry.isFile() && (TRANSIENT_FILES.has(name) || /^singleton/i.test(name) || /\.tmp$/i.test(name));
}

function collectFiles(root) {
  const files = [];
  function walk(dir, relative = '') {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const childRelative = relative ? path.join(relative, entry.name) : entry.name;
      if (shouldSkip(childRelative, entry)) continue;
      const child = path.join(dir, entry.name);
      const stat = fs.lstatSync(child);
      if (stat.isSymbolicLink()) throw new Error('旧数据包含链接目录或文件，无法安全自动迁移。');
      if (stat.isDirectory()) walk(child, childRelative);
      else if (stat.isFile()) files.push({ relative: childRelative, size: stat.size, mtimeMs: stat.mtimeMs });
      else throw new Error('旧数据包含无法安全迁移的特殊文件。');
    }
  }
  walk(root);
  return files;
}

function safeRemoveStage(stage, installRoot) {
  if (!inside(installRoot, stage) || path.dirname(stage) !== path.resolve(installRoot) ||
      !path.basename(stage).startsWith('.data-migration-')) throw new Error('迁移临时目录无效。');
  try {
    const stat = fs.lstatSync(stage);
    if (!stat.isDirectory() || stat.isSymbolicLink() || !inside(fs.realpathSync(installRoot), fs.realpathSync(stage))) {
      throw new Error('迁移临时目录已改变，未自动清理。');
    }
    fs.rmSync(stage, { recursive: true, force: true });
  } catch (error) { if (error.code !== 'ENOENT') throw error; }
}

function prepareInstalledData({ installRoot, legacyDir, legacyLocalDir = '' }) {
  const root = path.resolve(installRoot);
  const target = path.join(root, 'data');
  const legacy = path.resolve(legacyDir);
  if (inside(legacy, target) || inside(target, legacy)) throw new Error('旧数据目录与安装数据目录重叠。');
  const localLegacy = legacyLocalDir ? path.resolve(legacyLocalDir) : '';
  if (localLegacy && (inside(localLegacy, target) || inside(target, localLegacy) || inside(legacy, localLegacy) || inside(localLegacy, legacy))) {
    throw new Error('旧数据目录与安装数据目录重叠。');
  }
  const rootStat = fs.lstatSync(root);
  if (!rootStat.isDirectory() || rootStat.isSymbolicLink()) throw new Error('安装目录不可用。');
  try {
    const current = fs.lstatSync(target);
    if (!current.isDirectory() || current.isSymbolicLink()) throw new Error('安装目录中的 data 不是安全的数据文件夹。');
    if (fs.readdirSync(target).length) return { dataDir: target, state: 'existing' };
  } catch (error) { if (error.code !== 'ENOENT') throw error; }

  const stage = path.join(root, `.data-migration-${crypto.randomBytes(12).toString('hex')}`);
  fs.mkdirSync(stage);
  let committed = false;
  try {
    const snapshots = [];
    for (const [sourceRoot, prefix] of [[legacy, ''], [localLegacy, 'legacy-local']]) {
      if (!sourceRoot || !fs.existsSync(sourceRoot)) continue;
      const legacyStat = fs.lstatSync(sourceRoot);
      if (!legacyStat.isDirectory() || legacyStat.isSymbolicLink()) throw new Error('旧数据目录不可安全读取。');
      const snapshot = collectFiles(sourceRoot);
      for (const item of snapshot) {
        const source = path.join(sourceRoot, item.relative), destination = path.join(stage, prefix, item.relative);
        fs.mkdirSync(path.dirname(destination), { recursive: true });
        item.digest = digestFile(source);
        fs.copyFileSync(source, destination, fs.constants.COPYFILE_EXCL);
        if (digestFile(destination) !== item.digest) throw new Error('旧数据复制校验失败。');
      }
      snapshots.push({ sourceRoot, snapshot });
    }
    for (const { sourceRoot, snapshot } of snapshots) {
      const after = collectFiles(sourceRoot);
      if (after.length !== snapshot.length) throw new Error('旧数据正在变化，请关闭旧启动器后重试。');
      for (let index = 0; index < snapshot.length; index += 1) {
        const item = snapshot[index], now = after[index];
        if (item.relative !== now.relative || item.size !== now.size || item.mtimeMs !== now.mtimeMs ||
            digestFile(path.join(sourceRoot, item.relative)) !== item.digest) {
          throw new Error('旧数据正在变化，请关闭旧启动器后重试。');
        }
      }
    }
    const fileCount = snapshots.reduce((sum, group) => sum + group.snapshot.length, 0);
    fs.writeFileSync(path.join(stage, MARKER), JSON.stringify({ schema: 1,
      source: fileCount ? 'legacy-copy' : 'new', files: fileCount, completedAt: new Date().toISOString() }), { flag: 'wx' });
    if (fs.existsSync(target)) {
      const current = fs.lstatSync(target);
      if (!current.isDirectory() || current.isSymbolicLink() || fs.readdirSync(target).length) {
        throw new Error('安装数据目录在迁移期间发生变化，未覆盖已有文件。');
      }
      fs.rmdirSync(target);
    }
    fs.renameSync(stage, target);
    committed = true;
    return { dataDir: target, state: fileCount ? 'migrated' : 'new', files: fileCount };
  } finally {
    if (!committed) safeRemoveStage(stage, root);
  }
}

module.exports = { prepareInstalledData, collectFiles, MARKER };
