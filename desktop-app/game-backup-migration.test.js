'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { GameBackupMigration, gameBackupPaths } = require('./game-backup-migration');
const temp = fs.mkdtempSync(path.join(os.tmpdir(), 'launcher-game-backups-test-'));
const mkdir = name => { const dir = path.join(temp, name); fs.mkdirSync(dir, { recursive: true }); return dir; };
const write = (dir, name, text) => { const file = path.join(dir, name); fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, text); return file; };
(async () => {
  try {
    const data = mkdir('data'), game = mkdir('game');
    const legacyId = '0123456789ABCDEF', conflictId = 'FEDCBA9876543210';
    const resolveLegacyProtectionId = async root => root === game ? legacyId : root.endsWith('game4') ? conflictId : 'AAAAAAAAAAAAAAAA';
    const config = write(game, 'Documents/configs/qualityconfig', 'game config');
    const profile = write(game, 'Documents/configs/profile_backups/qualityconfig.old.bak', 'profile backup');
    write(game, 'Documents/configs/launcher_data/LifeAfterLauncher.log', 'legacy log');
    const transaction = write(game, 'Documents/fps_unlock_backups/transaction.bak', 'transaction backup');
    const native = write(game, '帧率解锁备份/游戏内档位/one/adaptive-journal.json', '{"state":"installed"}');
    write(game, '帧率解锁备份/接管模式/restore.bak', 'protected backup');
    write(game, '帧率解锁备份/auto-fps-profiles/auto-one/profile.txt', 'profile');
    const legacyProtected = write(data, `protected-backups/${legacyId}/netease-profile/official.bak`, 'old official baseline');
    write(data, `legacy-local/protected-backups/${legacyId}/netease-profile/official.bak`, 'old official baseline');
    write(data, `legacy-local/protected-backups/${legacyId}/netease-profile/local-only.bak`, 'local baseline');
    write(data, 'protected-backups/FFFFFFFFFFFFFFFF/other-game/official.bak', 'another game');
    const oldTime = new Date('2025-01-01T00:00:00Z'); fs.utimesSync(profile, oldTime, oldTime);
    const migration = new GameBackupMigration({ dataDir: data, resolveLegacyProtectionId });
    const one = migration.ensure(game), two = migration.ensure(game); assert.equal(one, two);
    const paths = await one;
    assert.equal(fs.readFileSync(path.join(paths.profile, 'qualityconfig.old.bak'), 'utf8'), 'profile backup');
    assert.equal(fs.readFileSync(path.join(paths.base, 'legacy-logs/LifeAfterLauncher.log'), 'utf8'), 'legacy log');
    assert.equal(fs.readFileSync(path.join(paths.transactions, 'transaction.bak'), 'utf8'), 'transaction backup');
    assert.equal(fs.readFileSync(path.join(paths.native, 'one/adaptive-journal.json'), 'utf8'), '{"state":"installed"}');
    assert.equal(fs.readFileSync(path.join(paths.protected, 'restore.bak'), 'utf8'), 'protected backup');
    assert.equal(fs.readFileSync(path.join(paths.protected, legacyId, 'netease-profile/official.bak'), 'utf8'), 'old official baseline');
    assert.equal(fs.readFileSync(path.join(paths.protected, legacyId, 'netease-profile/local-only.bak'), 'utf8'), 'local baseline');
    assert(!fs.existsSync(path.join(paths.protected, 'FFFFFFFFFFFFFFFF')));
    assert(fs.existsSync(legacyProtected), 'original protected backup must be retained');
    assert.equal(fs.readFileSync(path.join(paths.fps, 'auto-fps-profiles/auto-one/profile.txt'), 'utf8'), 'profile');
    assert(Math.abs(fs.statSync(path.join(paths.profile, 'qualityconfig.old.bak')).mtimeMs - oldTime.getTime()) < 2000);
    for (const file of [config, profile, transaction, native]) assert(fs.existsSync(file));
    assert.equal(fs.readFileSync(config, 'utf8'), 'game config');
    assert.equal((await new GameBackupMigration({ dataDir: data, resolveLegacyProtectionId }).ensure(game)).base, paths.base);

    const marker = path.join(paths.base, '.legacy-backups-migrated.json');
    const priorMarker = JSON.parse(fs.readFileSync(marker, 'utf8')); priorMarker.schema = 1;
    fs.writeFileSync(marker, JSON.stringify(priorMarker));
    write(data, `protected-backups/${legacyId}/netease-profile/late.bak`, 'older schema upgrade');
    await new GameBackupMigration({ dataDir: data, resolveLegacyProtectionId }).ensure(game);
    assert.equal(fs.readFileSync(path.join(paths.protected, legacyId, 'netease-profile/late.bak'), 'utf8'), 'older schema upgrade');
    assert.equal(JSON.parse(fs.readFileSync(marker, 'utf8')).schema, 2);

    const game2 = mkdir('game2'), paths2 = gameBackupPaths(data, game2);
    write(game2, 'Documents/configs/profile_backups/one.bak', 'old backup');
    write(paths2.base, 'profile_backups/one.bak', 'different backup');
    await assert.rejects(new GameBackupMigration({ dataDir: data, resolveLegacyProtectionId }).ensure(game2), /未覆盖/);
    assert.equal(fs.readFileSync(path.join(paths2.profile, 'one.bak'), 'utf8'), 'different backup');
    assert.equal(fs.readFileSync(path.join(game2, 'Documents/configs/profile_backups/one.bak'), 'utf8'), 'old backup');

    const game3 = mkdir('game3'), changed = write(game3, 'Documents/configs/profile_backups/one.bak', 'first');
    const racing = new GameBackupMigration({ dataDir: data, resolveLegacyProtectionId, onStateChanged: event => { if (event.state === 'migrating') fs.writeFileSync(changed, 'changed'); } });
    await assert.rejects(racing.ensure(game3), /正在变化/);
    assert(!fs.existsSync(path.join(gameBackupPaths(data, game3).base, '.legacy-backups-migrated.json')));

    const game4 = mkdir('game4');
    write(data, `protected-backups/${conflictId}/profile/same.bak`, 'first');
    write(data, `legacy-local/protected-backups/${conflictId}/profile/same.bak`, 'different');
    await assert.rejects(new GameBackupMigration({ dataDir: data, resolveLegacyProtectionId }).ensure(game4), /同名备份内容不一致/);
    assert.equal(fs.readFileSync(path.join(data, 'protected-backups', conflictId, 'profile/same.bak'), 'utf8'), 'first');
    assert(!fs.existsSync(path.join(gameBackupPaths(data, game4).base, '.legacy-backups-migrated.json')));

    const game5 = mkdir('game5'), data5 = mkdir('data5'), paths5 = gameBackupPaths(data5, game5);
    const resume = () => new GameBackupMigration({ dataDir: data5 }).ensure(game5);
    write(game5, 'Documents/configs/profile_backups/a.bak', 'first');
    write(game5, 'Documents/configs/profile_backups/b.bak', 'second');
    const copyFile = fs.promises.copyFile;
    const copies = [];
    let interrupt = true;
    fs.promises.copyFile = async (source, destination, flags) => {
      if (path.basename(destination).startsWith('.legacy-import-file-')) {
        const name = path.basename(source);
        if (interrupt && name === 'b.bak') throw new Error('simulated interruption');
        assert(!fs.readdirSync(paths5.base).some(name => name.startsWith('.legacy-stage-') ||
          name.startsWith('.legacy-import-file-')), 'only one file is staged');
        copies.push(name);
      }
      return copyFile(source, destination, flags);
    };
    try {
      await assert.rejects(resume(), /simulated interruption/);
      assert.equal(fs.readFileSync(path.join(paths5.profile, 'a.bak'), 'utf8'), 'first');
      assert(!fs.existsSync(path.join(paths5.base, '.legacy-backups-migrated.json')));
      interrupt = false;
      await resume();
      assert.equal(fs.readFileSync(path.join(paths5.profile, 'b.bak'), 'utf8'), 'second');
      write(game5, 'Documents/configs/profile_backups/c.bak', 'added after import');
      await resume();
      assert(!fs.existsSync(path.join(paths5.profile, 'c.bak')));
      assert.deepEqual(copies, ['a.bak', 'b.bak']);
      assert(!fs.readdirSync(paths5.base).some(name => name.startsWith('.legacy-import-file-')));
    } finally {
      fs.promises.copyFile = copyFile;
    }

    const game6 = mkdir('game6'), data6 = mkdir('data6');
    const older = '20261119-050831-adaptive-00000001';
    const latest = '20261203-110000-adaptive-00000002';
    for (const id of [older, latest]) {
      const base = `帧率解锁备份/游戏内档位/${id}`;
      write(game6, `${base}/adaptive-journal.json`, '{"state":"installed"}');
      write(game6, `${base}/script.py314.lc.npk.before`, id);
    }
    write(game6, 'Documents/configs/profile_backups/pcconfig.20261119-050831.bak', 'older');
    write(game6, 'Documents/configs/profile_backups/pcconfig.20261203-110000.bak', 'latest');
    write(game6, 'Documents/fps_unlock_backups/script.py314.lc.npk.20261119-050831-001.conditional-240.AAAAABBBBBCCCCCD.bak', 'old legacy');
    write(game6, 'Documents/fps_unlock_backups/script.py314.lc.npk.20261203-110000-001.conditional-240.AAAAABBBBBCCCCCE.bak', 'latest legacy');
    const retained6 = await new GameBackupMigration({ dataDir: data6 }).ensure(game6);
    assert.deepEqual(fs.readdirSync(retained6.native), [latest]);
    assert.deepEqual(fs.readdirSync(retained6.profile), ['pcconfig.20261203-110000.bak']);
    assert.deepEqual(fs.readdirSync(retained6.transactions), ['script.py314.lc.npk.20261203-110000-001.conditional-240.AAAAABBBBBCCCCCE.bak']);
    console.log('game backup migration tests passed');
  } finally { fs.rmSync(temp, { recursive: true, force: true }); }
})().catch(error => { console.error(error); process.exitCode = 1; });
