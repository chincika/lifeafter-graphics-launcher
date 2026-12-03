'use strict';
const crypto = require('node:crypto');
const fs = require('node:fs');
const fsp = fs.promises;
const path = require('node:path');

function normalizeGameRoot(root) {
  const absolute = path.resolve(root), normalized = absolute === path.parse(absolute).root ? absolute : absolute.replace(/[\\/]+$/, '');
  return normalized.toLocaleLowerCase('en-US');
}
function gameBackupPaths(dataDir, root) {
  if (!root || !path.isAbsolute(root)) throw new Error('游戏目录无效，无法迁移备份。');
  const id = crypto.createHash('sha256').update(normalizeGameRoot(root)).digest('hex').slice(0, 24);
  const base = path.join(path.resolve(dataDir), 'game-backups', id);
  const fps = path.join(base, 'fps-backups');
  return { base, profile: path.join(base, 'profile_backups'), transactions: path.join(base, 'fps_unlock_backups'),
    fps, protected: path.join(fps, '接管模式'), native: path.join(fps, '游戏内档位') };
}
function within(parent, child) {
  const rel = path.relative(path.resolve(parent), path.resolve(child));
  return rel === '' || (!path.isAbsolute(rel) && rel !== '..' && !rel.startsWith(`..${path.sep}`));
}
async function sha256(file) {
  const hash = crypto.createHash('sha256');
  for await (const chunk of fs.createReadStream(file)) hash.update(chunk);
  return hash.digest('hex');
}
async function collect(root, relative = '') {
  const out = [];
  for (const entry of (await fsp.readdir(root, { withFileTypes: true })).sort((a, b) => a.name.localeCompare(b.name))) {
    const rel = relative ? path.join(relative, entry.name) : entry.name;
    const full = path.join(root, entry.name), stat = await fsp.lstat(full);
    if (stat.isSymbolicLink()) throw new Error('旧游戏备份包含链接，已停止迁移。');
    if (stat.isDirectory()) out.push(...await collect(full, rel));
    else if (stat.isFile()) out.push({ relative: rel, stat });
    else throw new Error('旧游戏备份包含特殊文件，已停止迁移。');
  }
  return out;
}
async function mkdirSafe(base, relative = '') {
  let current = base;
  for (const part of relative.split(path.sep).filter(Boolean)) {
    if (part === '.' || part === '..') throw new Error('备份路径无效。');
    current = path.join(current, part);
    try { await fsp.mkdir(current); } catch (error) { if (error.code !== 'EEXIST') throw error; }
    const stat = await fsp.lstat(current);
    if (!stat.isDirectory() || stat.isSymbolicLink()) throw new Error('备份目标包含链接或非目录。');
  }
}
const importFilePattern = /^\.legacy-import-file-(\d+)-[a-f0-9]{16}\.tmp$/;

async function removeInterruptedImports(base) {
  for (const entry of await fsp.readdir(base, { withFileTypes: true })) {
    const match = importFilePattern.exec(entry.name);
    if (!match || !entry.isFile()) continue;
    const pid = Number(match[1]);
    if (!Number.isSafeInteger(pid) || pid <= 0 || pid > 0x7fffffff) continue;
    try { process.kill(pid, 0); }
    catch (error) {
      if (error.code === 'ESRCH') {
        await fsp.unlink(path.join(base, entry.name)).catch(unlinkError => {
          if (unlinkError.code !== 'ENOENT') throw unlinkError;
        });
      }
    }
  }
}

async function existingBackup(file, item, digest) {
  let stat;
  try {
    stat = await fsp.lstat(file);
  } catch (error) {
    if (error.code === 'ENOENT') return false;
    throw error;
  }
  if (!stat.isFile() || stat.size !== item.stat.size || await sha256(file) !== digest)
    throw new Error('安装目录中已有不同的同名备份，未覆盖。');
  return true;
}

function sourceUnchanged(stat, item) {
  const before = item.stat;
  return stat.isFile() && stat.dev === before.dev && stat.ino === before.ino &&
    stat.size === before.size && stat.mtimeMs === before.mtimeMs && stat.ctimeMs === before.ctimeMs;
}

async function importFile(source, dest, base, item, digest) {
  const temp = path.join(base, `.legacy-import-file-${process.pid}-${crypto.randomBytes(8).toString('hex')}.tmp`);
  await fsp.copyFile(source, temp, fs.constants.COPYFILE_EXCL);
  try {
    if (await sha256(temp) !== digest || !sourceUnchanged(await fsp.lstat(source), item))
      throw new Error('旧游戏备份正在变化，已停止导入当前文件。');
    await fsp.utimes(temp, item.stat.atime, item.stat.mtime);
    try { await fsp.link(temp, dest); }
    catch (error) {
      if (error.code === 'EEXIST') {
        await existingBackup(dest, item, digest);
        return;
      }
      if (!['EPERM', 'ENOSYS', 'ENOTSUP', 'EOPNOTSUPP', 'EXDEV'].includes(error.code)) throw error;
      let copied = false;
      try {
        await fsp.copyFile(temp, dest, fs.constants.COPYFILE_EXCL);
        copied = true;
        if (await sha256(dest) !== digest) throw new Error('导入后的游戏备份校验失败。');
        await fsp.utimes(dest, item.stat.atime, item.stat.mtime);
      } catch (error) {
        if (copied) await fsp.unlink(dest);
        throw error;
      }
    }
  } finally {
    await fsp.unlink(temp);
  }
}

async function lastBackupFiles(source, dest, files) {
  const keep = new Set(files);
  const replaceOlder = (items, key) => {
    const latest = new Map();
    for (const item of items.sort((a, b) => b.relative.localeCompare(a.relative))) {
      const category = key(item);
      if (latest.has(category)) keep.delete(item);
      else latest.set(category, item);
    }
  };
  if (dest === 'profile_backups') {
    const journals = new Map();
    for (const item of files) {
      const journal = /^super-extreme-(\d{8}-\d{6}-\d{7}-[a-f0-9]{32})\.json$/i.exec(item.relative);
      if (!journal) continue;
      const record = JSON.parse(await fsp.readFile(path.join(source, item.relative), 'utf8'));
      journals.set(journal[1], { item, finished: ['committed', 'rolled-back'].includes(record.state) });
    }
    const configs = files.filter(item => {
      const match = /^(?:pcconfig|qualityconfig|optconfig)\.(\d{8}-\d{6}(?:-\d{7}-[a-f0-9]{32})?)\.bak$/i.exec(item.relative);
      return match && journals.get(match[1])?.finished !== false;
    });
    replaceOlder(configs, item => item.relative.split('.')[0].toLowerCase());
    for (const [id, journal] of journals)
      if (journal.finished && !configs.some(config => keep.has(config) && config.relative.endsWith('.' + id + '.bak')))
        keep.delete(journal.item);
  } else if (dest === 'fps_unlock_backups') {
    const transactions = files.filter(item =>
      /^script\.py314\.lc\.npk\.\d{8}-\d{6}-\d{3}\.[a-z0-9_-]+\.[a-f0-9]{16}\.bak$/i.test(item.relative));
    replaceOlder(transactions, item => item.relative.includes('.original.') ? 'original' : 'transaction');
  } else if (dest === 'fps-backups') {
    const journals = files.filter(item => {
      const [category, directory, name] = item.relative.split(path.sep);
      return category === '游戏内档位' &&
        /^\d{8}-\d{6}-(?:(?:adaptive(?:-restore)?|restore)-)?[a-f0-9]{8}$/i.test(directory || '') &&
        ['journal.json', 'adaptive-journal.json'].includes(name);
    });
    let newest;
    for (const journal of journals.sort((a, b) => b.relative.localeCompare(a.relative))) {
      const directory = path.dirname(journal.relative);
      const record = JSON.parse(await fsp.readFile(path.join(source, journal.relative), 'utf8'));
      if (!['installed', 'restored', 'prepared'].includes(record.state)) continue;
      if (!newest) newest = directory;
      else if (newest !== directory && record.state !== 'prepared')
        for (const file of files) if (path.dirname(file.relative) === directory) keep.delete(file);
    }
  }
  return files.filter(item => keep.has(item));
}

class GameBackupMigration {
  constructor({ dataDir, resolveLegacyProtectionId, onStateChanged = () => {} }) {
    this.dataDir = path.resolve(dataDir); this.resolveLegacyProtectionId = resolveLegacyProtectionId;
    this.onStateChanged = onStateChanged; this.pending = new Map();
  }
  ensure(root) {
    const key = normalizeGameRoot(root);
    if (this.pending.has(key)) return this.pending.get(key);
    const promise = this.migrate(root).catch(error => { this.pending.delete(key); throw error; });
    this.pending.set(key, promise);
    return promise;
  }
  async migrate(root) {
    const gameRoot = path.resolve(root), paths = gameBackupPaths(this.dataDir, gameRoot);
    const gameStat = await fsp.stat(gameRoot);
    if (!gameStat.isDirectory()) throw new Error('游戏目录不可用，无法迁移备份。');
    await fsp.mkdir(this.dataDir, { recursive: true });
    const dataStat = await fsp.lstat(this.dataDir);
    if (!dataStat.isDirectory() || dataStat.isSymbolicLink()) throw new Error('安装数据目录不安全。');
    const realGameRoot = await fsp.realpath(gameRoot), realDataRoot = await fsp.realpath(this.dataDir);
    await mkdirSafe(this.dataDir, path.join('game-backups', path.basename(paths.base)));
    await removeInterruptedImports(paths.base);
    const marker = path.join(paths.base, '.legacy-backups-migrated.json');
    try {
      const saved = JSON.parse(await fsp.readFile(marker, 'utf8'));
      if (![1, 2].includes(saved.schema) || saved.root !== normalizeGameRoot(gameRoot)) throw new Error('游戏备份迁移标记无效。');
      if (saved.schema === 2) return paths;
    } catch (error) { if (error.code !== 'ENOENT') throw error; }
    const sources = [
      { source: path.join(gameRoot, 'Documents', 'configs', 'profile_backups'), dest: 'profile_backups', boundary: realGameRoot },
      { source: path.join(gameRoot, 'Documents', 'configs', 'launcher_data'), dest: 'legacy-logs', boundary: realGameRoot },
      { source: path.join(gameRoot, 'Documents', 'fps_unlock_backups'), dest: 'fps_unlock_backups', boundary: realGameRoot },
      { source: path.join(gameRoot, '帧率解锁备份'), dest: 'fps-backups', boundary: realGameRoot }
    ];
    const legacyRoots = [];
    for (const legacyRoot of [path.join(this.dataDir, 'protected-backups'), path.join(this.dataDir, 'legacy-local', 'protected-backups')]) {
      try {
        const stat = await fsp.lstat(legacyRoot);
        if (!stat.isDirectory() || stat.isSymbolicLink() || !within(realDataRoot, await fsp.realpath(legacyRoot))) {
          throw new Error('旧版保护备份目录不可安全读取。');
        }
        legacyRoots.push(legacyRoot);
      } catch (error) { if (error.code !== 'ENOENT') throw error; }
    }
    if (legacyRoots.length) {
      if (typeof this.resolveLegacyProtectionId !== 'function') throw new Error('无法确定旧版保护备份所属的游戏目录。');
      const legacyId = await this.resolveLegacyProtectionId(gameRoot);
      if (!/^[A-F0-9]{16}$/.test(legacyId)) throw new Error('旧版保护备份目录标识无效。');
      for (const legacyRoot of legacyRoots) sources.push({ source: path.join(legacyRoot, legacyId),
        dest: path.join('fps-backups', '接管模式', legacyId), boundary: realDataRoot });
    }
    const snapshots = [];
    for (const entry of sources) {
      if (within(entry.source, paths.base) || within(paths.base, entry.source)) throw new Error('游戏备份目录与安装数据目录重叠。');
      try {
        const stat = await fsp.lstat(entry.source);
        if (!stat.isDirectory() || stat.isSymbolicLink()) throw new Error('旧游戏备份目录不可安全读取。');
        if (!within(entry.boundary, await fsp.realpath(entry.source))) throw new Error('旧游戏备份指向允许的目录之外，已停止迁移。');
        const files = await collect(entry.source);
        snapshots.push({ ...entry, files, selected: await lastBackupFiles(entry.source, entry.dest, files) });
      } catch (error) { if (error.code !== 'ENOENT') throw error; }
    }
    const count = snapshots.reduce((sum, group) => sum + group.selected.length, 0);
    try { this.onStateChanged({ state: 'migrating', files: count }); } catch {}
    try {
      const candidates = new Map();
      for (const group of snapshots) for (const item of group.selected) {
        const source = path.join(group.source, item.relative), relative = path.join(group.dest, item.relative);
        const key = process.platform === 'win32' ? relative.toLocaleLowerCase('en-US') : relative;
        if (!sourceUnchanged(await fsp.lstat(source), item))
          throw new Error('旧游戏备份正在变化，请关闭旧版启动器后重试。');
        item.digest = await sha256(source);
        const candidate = candidates.get(key);
        if (candidate) {
          if (candidate.item.digest !== item.digest) throw new Error('旧版同名备份内容不一致，未覆盖。');
          continue;
        }
        await mkdirSafe(paths.base, path.dirname(relative));
        const dest = path.join(paths.base, relative);
        if (!await existingBackup(dest, item, item.digest)) candidates.set(key, { source, dest, item });
        else candidates.set(key, { item });
      }
      for (const { source, dest, item } of candidates.values()) {
        if (source) await importFile(source, dest, paths.base, item, item.digest);
      }
      for (const group of snapshots) {
        const current = await collect(group.source);
        if (current.length !== group.files.length) throw new Error('旧游戏备份正在变化，请关闭旧版启动器后重试。');
        for (let index = 0; index < current.length; index += 1) {
          const before = group.files[index], after = current[index];
          if (before.relative !== after.relative || !sourceUnchanged(after.stat, before)) {
            throw new Error('旧游戏备份正在变化，请关闭旧版启动器后重试。');
          }
        }
      }
      const markerTemp = path.join(paths.base, `.legacy-marker-${crypto.randomBytes(8).toString('hex')}.tmp`);
      try {
        await fsp.writeFile(markerTemp, JSON.stringify({ schema: 2, root: normalizeGameRoot(gameRoot), files: count, completedAt: new Date().toISOString() }), { flag: 'wx' });
        await fsp.rename(markerTemp, marker);
      } finally { await fsp.unlink(markerTemp).catch(() => {}); }
      try { this.onStateChanged({ state: 'complete', files: count }); } catch {}
      return paths;
    } catch (error) {
      try { this.onStateChanged({ state: 'error', error: error?.message || String(error) }); } catch {}
      throw error;
    }
  }
}
module.exports = { GameBackupMigration, gameBackupPaths };
