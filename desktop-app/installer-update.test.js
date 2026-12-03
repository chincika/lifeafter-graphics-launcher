const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const { UpdateService, selectInstallerAsset, selectPortableAsset } = require('./update-service');
const { scheduleInstalledUpdate, waitForInstalledUpdateWorker } = require('./installer-update');

(async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'lifeafter-installed-update-'));
  try {
    const readyPath = path.join(root, 'worker.ready');
    setTimeout(() => fs.writeFileSync(readyPath, 'wrong'), 20);
    setTimeout(() => fs.writeFileSync(readyPath, 'expected'), 180);
    assert.equal(await waitForInstalledUpdateWorker(readyPath, 'expected', 1500), true);
    assert.equal(fs.existsSync(readyPath), false);
    assert.equal(await waitForInstalledUpdateWorker(readyPath, 'expected', 150), false);
    const digest = 'A'.repeat(64);
    const release = { tag_name: 'v3.1.0', body: '更新说明', assets: [
      { name: 'LifeAfterLauncher-Setup-3.1.0.exe', browser_download_url: 'https://example.invalid/setup.exe', digest: `sha256:${digest}` },
      { name: 'LifeAfter-Graphics-Launcher-3.1.0.exe', browser_download_url: 'https://example.invalid/portable.exe', digest: `sha256:${digest}` }
    ] };
    assert.equal(selectInstallerAsset(release).name, 'LifeAfterLauncher-Setup-3.1.0.exe');
    assert.equal(selectPortableAsset(release).name, 'LifeAfter-Graphics-Launcher-3.1.0.exe');
    assert.equal(selectInstallerAsset({ ...release, assets: [release.assets[1]] }), undefined);
    const service = new UpdateService({ currentVersion: '3.0.0', installKind: 'installed',
      repo: 'example/example', dataDir: root, fetchImpl: async () => new Response(JSON.stringify(release)) });
    const checked = await service.check();
    assert.equal(checked.ok, true);
    assert.equal(checked.asset.name, release.assets[0].name);
    assert.equal(checked.expectedDigest, digest);
    assert.equal(checked.state, undefined);
    assert.equal(service.publicState().releaseNotes, '更新说明');
    const missing = new UpdateService({ currentVersion: '3.0.0', installKind: 'installed',
      repo: 'example/example', dataDir: root,
      fetchImpl: async () => new Response(JSON.stringify({ ...release, assets: [release.assets[1]] })) });
    assert.match((await missing.check()).error, /安装包/);

    if (process.platform === 'win32') {
      const csc = path.join(process.env.WINDIR, 'Microsoft.NET', 'Framework64', 'v4.0.30319', 'csc.exe');
      const source = path.join(root, 'fixture.cs');
      const setup = path.join(root, 'LifeAfterLauncher-Setup-3.1.0.exe');
      const target = path.join(root, 'installed-launcher.exe');
      const marker = path.join(root, 'events.txt');
      fs.writeFileSync(source, 'using System; using System.IO; class P { static int Main(string[] args) { File.AppendAllText(Environment.GetEnvironmentVariable("LIFEAFTER_INSTALL_TEST_MARKER"), string.Join("|", args) + "\\n"); return 0; } }');
      const compiled = spawnSync(csc, ['/nologo', '/target:winexe', `/out:${setup}`, source], { encoding: 'utf8' });
      assert.equal(compiled.status, 0, compiled.stdout + compiled.stderr);
      fs.copyFileSync(setup, target);
      const fileHash = filename => crypto.createHash('sha256').update(fs.readFileSync(filename)).digest('hex').toUpperCase();
      const before = fileHash(target);
      let invocation;
      const schedule = expectedDigest => scheduleInstalledUpdate({ downloadedPath: setup, expectedDigest,
        installedPath: target, currentPid: 2147483000, scriptDir: root, useShellBroker: false,
        spawnImpl(command, args, options) { invocation = { command, args, options }; return { unref() {} }; } });
      const runWorker = () => spawnSync(invocation.command, invocation.args, { ...invocation.options,
        stdio: 'pipe', encoding: 'utf8', timeout: 30000,
        env: { ...process.env, LIFEAFTER_INSTALL_TEST_MARKER: marker } });

      let scheduled = schedule('0'.repeat(64));
      assert.equal(scheduled.ok, true);
      let worker = runWorker();
      assert.notEqual(worker.status, 0);
      assert.equal(JSON.parse(fs.readFileSync(scheduled.resultPath, 'utf8')).success, false);
      assert.equal(fs.existsSync(marker), false);
      assert.equal(fileHash(target), before);

      scheduled = schedule(fileHash(setup));
      assert.equal(scheduled.ok, true);
      worker = runWorker();
      assert.equal(worker.status, 0, [worker.stderr, worker.stdout,
        fs.existsSync(scheduled.resultPath) ? fs.readFileSync(scheduled.resultPath, 'utf8') : 'no result',
        fs.existsSync(scheduled.logPath) ? fs.readFileSync(scheduled.logPath, 'utf8') : 'no log'].join('\n'));
      assert.equal(JSON.parse(fs.readFileSync(scheduled.resultPath, 'utf8')).success, true);
      assert.equal(fileHash(target), before, 'setup must never replace the installed EXE');
      for (let retry = 0; retry < 40 && (!fs.existsSync(marker) || fs.readFileSync(marker, 'utf8').split('\n').length < 3); retry++) {
        await new Promise(resolve => setTimeout(resolve, 50));
      }
      assert.match(fs.readFileSync(marker, 'utf8'), /\/S\|--updated/);
      assert.equal(scheduleInstalledUpdate({ downloadedPath: target, expectedDigest: before,
        installedPath: target, currentPid: 1, scriptDir: root }).ok, false);
    }
    console.log('installed update selection and worker tests passed');
  } finally {
    await new Promise(resolve => setTimeout(resolve, 500));
    await fs.promises.rm(root, { recursive: true, force: true, maxRetries: 30, retryDelay: 250 });
  }
})().catch(error => { console.error(error); process.exitCode = 1; });
