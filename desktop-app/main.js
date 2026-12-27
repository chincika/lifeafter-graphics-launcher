const {
  app,
  BrowserWindow,
  clipboard,
  dialog,
  ipcMain,
  Menu,
  nativeImage,
  net,
  session,
  shell,
  Tray,
  utilityProcess
} = require('electron');
const { execFile } = require('node:child_process');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { promisify } = require('node:util');
const {
  GameInstallationsStore,
  discoverInstallations,
  inspectInstallation
} = require('./game-installations-store');
const { HistoryStore } = require('./history-store');
const { InstanceIdentity } = require('./instance-identity');
const { prepareInstalledData } = require('./installed-data');
const { InstalledUpdateConsent } = require('./installed-update-consent');
const { ComponentHotfix, FEED_URL: COMPONENT_FEED_URL, GITEE_FEED_URL: COMPONENT_GITEE_FEED_URL,
  UPDATER_FEED_URL, GITEE_UPDATER_FEED_URL, INTERVAL: COMPONENT_CHECK_INTERVAL } = require('./component-hotfix');
const { LiveUpdateService } = require('./live-update-service');
const COMPONENT_PUBLIC_KEY = require('./component-public-key');
const { GameBackupMigration, gameBackupPaths } = require('./game-backup-migration');
const { scheduleInstalledUpdate, waitForInstalledUpdateWorker } = require('./installer-update');
const { LanStatusServer } = require('./lan-status-server');
const { MonitorService } = require('./monitor-service');
const { portableExecutablePath } = require('./portable-runtime');
const { ProcessSchedulingService } = require('./process-scheduling');
const { SettingsStore } = require('./settings-store');
const { RemoteNotices, NOTICE_CHECK_INTERVAL_MS } = require('./remote-notices');
const { startRequiredChecks, startHotfixChecks } = require('./startup-checks');
let remoteNotices = null;
const SECURITY_BUILD = 4;
let startupNoticeCheck = null;
let securityNoticePresented = false;
function effectiveSecurityBuild() { return Math.max(SECURITY_BUILD, componentHotfix?.securityBuild() || 0); }
function requiredSecurityUpdate() { return remoteNotices?.requiredUpdate(effectiveSecurityBuild()); }
function notifyActiveNotices() {
  if (!remoteNotices?.unpresented().length && !(requiredSecurityUpdate() && !securityNoticePresented)) return;
  const win = createWindow();
  if (win.webContents.isLoading()) {
    win.webContents.once('did-finish-load', () => {
      if (!win.isDestroyed()) win.webContents.send('launcher:notices-updated');
    });
  } else win.webContents.send('launcher:notices-updated');
}
async function refreshNotices({ force = false } = {}) {
  await remoteNotices.check({ force });
  notifyActiveNotices();
  broadcast('launcher:notices-updated');
  broadcastUpdateState();
}
async function checkSecurityPolicy() {
  await refreshNotices({ force: true });
  if (requiredSecurityUpdate()) {
    // A manual or periodic check may have started before this policy arrived.
    if (updateCheckInFlight) await updateCheckInFlight;
    if (!updateInstallationScheduled) await checkForUpdates({ mandatory: true });
  }
}
const NOTICE_PUBLIC_KEY = '-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEABxX0AGMCaJ/04WAA5l5m+yRYkf6fbfWLbGWrJb+sY2U=\n-----END PUBLIC KEY-----\n';
const { ensureRuntimeAssets } = require('./runtime-assets');
const {
  UpdateService,
  cleanupUpdateCache,
  schedulePortableReplacement,
  shouldCheckForUpdates
} = require('./update-service');

const execFileAsync = promisify(execFile);
const cpuHistory = new Map();
let gameInstallationsStore = null;
let instanceIdentity = null;
let historyStore = null;
let settingsStore = null;
let monitorService = null;
let processSchedulingService = null;
let lanServer = null;
const { DownloadRouter } = require('./download-router');
let downloadRouter;
let updateService = null;
let componentHotfix = null;
let updaterHotfix = null;
let gameBackupMigration = null;
const installedUpdateConsent = new InstalledUpdateConsent();
let updateCheckInFlight = null;
let updateConsentInFlight = null;
let pendingUpdate = null;
let updateInstallationScheduled = false;
let mainWindow = null;
let uiTheme = 'light';
const windowThemeColors = {
  light: { background: '#e9eff6', caption: '#26303d' },
  dark: { background: '#171e28', caption: '#f3f4f6' }
};
let tray = null;
let isQuitting = false;
let cachedQrUrl = '';
let cachedQrDataUrl = '';
let stableBackendDir = '';
const isTraySmoke = process.argv.includes('--tray-smoke');
const isRuntimeSmoke = process.argv.includes('--runtime-smoke') || isTraySmoke;
const isInstalledDataSmoke = isRuntimeSmoke && process.env.LAUNCHER_SMOKE_USE_INSTALL_DATA === '1';
const defaultUserDataPath = app.getPath('userData');
let installedDataState = null;
let startupDataError = null;
try {
  const testInstalledData = isInstalledDataSmoke;
  if (testInstalledData && (!app.isPackaged || installKind() !== 'installed' ||
      !process.env.LAUNCHER_SMOKE_LEGACY_DIR || !process.env.LAUNCHER_SMOKE_LOCAL_LEGACY_DIR || !process.env.LAUNCHER_SMOKE_REPORT)) {
    throw new Error('安装目录隔离测试缺少必要参数。');
  }
  if (testInstalledData || (!isRuntimeSmoke && installKind() === 'installed')) {
    installedDataState = prepareInstalledData({ installRoot: path.dirname(process.execPath),
      legacyDir: testInstalledData ? process.env.LAUNCHER_SMOKE_LEGACY_DIR : defaultUserDataPath,
      legacyLocalDir: testInstalledData ? process.env.LAUNCHER_SMOKE_LOCAL_LEGACY_DIR : path.join(process.env.LOCALAPPDATA || path.join(path.dirname(app.getPath('appData')), 'Local'), 'LifeAfterGraphicsLauncher') });
    const userData = installedDataState.dataDir;
    fs.mkdirSync(path.join(userData, 'logs'), { recursive: true });
    fs.mkdirSync(path.join(userData, 'crashDumps'), { recursive: true });
    app.setPath('userData', userData);
    app.setPath('sessionData', userData);
    app.setPath('logs', path.join(userData, 'logs'));
    app.setPath('crashDumps', path.join(userData, 'crashDumps'));
  } else if (isRuntimeSmoke && process.env.LAUNCHER_SMOKE_USER_DATA) {
    app.setPath('userData', path.resolve(process.env.LAUNCHER_SMOKE_USER_DATA));
  }
} catch (error) { startupDataError = error; }
app.disableHardwareAcceleration();
const hasSingleInstanceLock = !startupDataError && app.requestSingleInstanceLock();

if (startupDataError) {
  dialog.showErrorBox('无法准备安装目录中的数据', `${startupDataError.message || startupDataError}\n\n请确认安装目录可写，并关闭旧版启动器后重试。旧数据未删除。`);
  app.quit();
} else if (!hasSingleInstanceLock) {
  app.quit();
}

function bundledBackendDir() {
  return app.isPackaged
    ? path.join(process.resourcesPath, 'backend')
    : path.join(__dirname, 'backend');
}

function backendDir() {
  return componentHotfix?.resolve('backend') || stableBackendDir || bundledBackendDir();
}

function rendererDir() {
  return componentHotfix?.resolve('renderer') || path.join(__dirname, 'renderer');
}

function probeUpdaterHotfix(file, digest) {
  return new Promise(resolve => {
    let child;
    try {
      child = utilityProcess.fork(path.join(__dirname, 'updater-hotfix-probe.js'),
        [file, path.join(app.getPath('userData'), 'updater-probe'), digest], { stdio: 'ignore' });
    } catch { resolve(false); return; }
    let finished = false;
    const finish = ok => { if (finished) return; finished = true; clearTimeout(timer); resolve(ok); };
    const timer = setTimeout(() => { try { child.kill(); } catch {} finish(false); }, 15000);
    child.once('exit', code => finish(code === 0));
    child.once('error', () => finish(false));
  });
}

function updaterMaySwitch() {
  return !updateCheckInFlight && !updateConsentInFlight && !updateInstallationScheduled &&
    !pendingUpdate && !installedUpdateConsent.current();
}

function activatePendingUpdater() {
  if (updaterHotfix && updateService?.activatePending) void updateService.activatePending().catch(() => {});
}

function prepareBackendRuntime() {
  if (!app.isPackaged) {
    stableBackendDir = bundledBackendDir();
    return stableBackendDir;
  }
  const manifest = require('./runtime-assets-manifest.json');
  const runtimeRoot = process.env.LIFEAFTER_RUNTIME_BACKEND_ROOT
    ? path.resolve(process.env.LIFEAFTER_RUNTIME_BACKEND_ROOT)
    : path.join(app.getPath('userData'), 'runtime');
  const targetDir = process.env.LIFEAFTER_USE_BUNDLED_BACKEND === '1'
    ? bundledBackendDir()
    : path.join(runtimeRoot, `v${app.getVersion()}`, 'backend');
  ensureRuntimeAssets({
    sourceDir: bundledBackendDir(),
    targetDir,
    assets: manifest.assets
  });
  stableBackendDir = targetDir;
  return stableBackendDir;
}

function backendPath() {
  return path.join(backendDir(), 'LifeAfterBackend.exe');
}

function savedRootPath() {
  return path.join(backendDir(), 'LifeAfterLauncher.path');
}

function persistentRootPath() {
  return path.join(app.getPath('userData'), 'game-root.txt');
}

function fpsPreferencePath() {
  return path.join(app.getPath('userData'), 'fps-unlock-preference.json');
}

function settingsPath() {
  return path.join(app.getPath('userData'), 'background-settings.json');
}

function installationsPath() {
  return path.join(app.getPath('userData'), 'game-installations.json');
}

function readFpsPreference() {
  try {
    const value = Number(JSON.parse(fs.readFileSync(fpsPreferencePath(), 'utf8')).target);
    if ([120, 180, 240, 300].includes(value)) return value;
  } catch {
  }
  return 180;
}

function saveFpsPreference(target) {
  const value = Number(target);
  if (![120, 180, 240, 300].includes(value)) return false;
  fs.mkdirSync(path.dirname(fpsPreferencePath()), { recursive: true });
  fs.writeFileSync(fpsPreferencePath(), JSON.stringify({ target: value }, null, 2), 'utf8');
  return true;
}

function readSavedRoot() {
  const activeRoot = gameInstallationsStore?.data?.activeRoot;
  if (activeRoot) return activeRoot;
  try {
    const persistent = fs.readFileSync(persistentRootPath(), 'utf8').trim();
    if (persistent) return persistent;
  } catch {
  }
  try {
    return fs.readFileSync(savedRootPath(), 'utf8').trim();
  } catch {
    return '';
  }
}

function launchModeState(root = readSavedRoot()) {
  const gameRoot = String(root || '').trim();
  const folderName = gameRoot ? path.basename(gameRoot).toLocaleLowerCase('en-US') : '';
  const fever = Boolean(gameRoot) &&
    fs.existsSync(path.join(gameRoot, 'mingrizhihou.exe')) &&
    (
      folderName === 'mrzh' ||
      fs.existsSync(path.join(gameRoot, 'FeverGamesLauncher.exe')) ||
      !fs.existsSync(path.join(gameRoot, 'lifeafter.exe'))
    );
  return {
    standardAvailable: Boolean(gameRoot) && (
      fs.existsSync(path.join(gameRoot, 'lifeafter.exe')) || fever
    ),
    performanceAvailable: Boolean(gameRoot) &&
      fs.existsSync(path.join(gameRoot, 'Documents', 'bin', 'x64-3', 'lifeafter.exe')),
    performanceRoute: 'Documents\\bin\\x64-3\\lifeafter.exe',
    platformId: fever ? 'fever' : 'netease',
    platformLabel: fever ? '发烧平台包体' : '老PC包体'
  };
}

function persistActiveRoot(root, source = 'manual') {
  const normalized = inspectInstallation(root).root;
  fs.mkdirSync(path.dirname(persistentRootPath()), { recursive: true });
  fs.writeFileSync(persistentRootPath(), normalized, 'utf8');
  gameInstallationsStore?.setActive(normalized, source);
  return normalized;
}

function installationSnapshot(scan = null) {
  return gameInstallationsStore?.snapshot(scan) || {
    activeRoot: readSavedRoot(),
    installations: [],
    scan
  };
}

function publicUpdateState() {
  const settings = settingsStore?.get() || {};
  let lastInstallResult = null;
  if (installKind() === 'installed') {
    try { lastInstallResult = JSON.parse(fs.readFileSync(path.join(app.getPath('userData'), 'updates', 'last-installed-update-result.json'), 'utf8')); } catch {}
  }
  return {
    ...(updateService?.publicState() || {
      phase: 'idle',
      currentVersion: app.getVersion(),
      latestVersion: '',
      progress: 0,
      message: '尚未检查更新',
      releaseUrl: '',
      downloadedPath: '',
      error: ''
    }),
    frequency: settings.updateFrequency || 'startup',
    cnbThreads: settings.cnbThreads || 8,
    updateSource: settings.updateSource || 'auto',
    ...(installKind() === 'installed' ? installedUpdateConsent.publicState() : { awaitingConsent: false }),
    mandatory: Boolean(requiredSecurityUpdate()),
    securityBuild: effectiveSecurityBuild(),
    lastInstallResult,
    components: componentHotfix?.publicState() || null,
    updaterHotfixRevision: updateService?.active?.revision || 0,
    lastCheckedAt: Number(settings.lastUpdateCheckAt) || 0,
    automaticInstallSupported: Boolean(app.isPackaged && (installKind() === 'installed' || portableExecutablePath()))
  };
}

function installKind() {
  return app.isPackaged && require('./package.json').lifeafterDistribution === 'installed'
    ? 'installed' : 'portable';
}

function broadcastUpdateState() {
  broadcast('launcher:update-state', publicUpdateState());
}

async function installPendingUpdate() {
  if (!pendingUpdate || isRuntimeSmoke) return { ok: false, deferred: true };
  if (updateInstallationScheduled) return { ok: true, scheduled: true };
  const common = { downloadedPath: pendingUpdate.downloadedPath,
    expectedDigest: pendingUpdate.expectedDigest, currentPid: process.pid,
    scriptDir: path.join(app.getPath('userData'), 'updates') };
  let scheduled;
  try {
    scheduled = installKind() === 'installed'
      ? scheduleInstalledUpdate({ ...common, installedPath: process.execPath })
      : schedulePortableReplacement({ ...common, portablePath: portableExecutablePath() });
  } catch (error) { scheduled = { ok: false, error: error?.message || String(error) }; }
  if (!scheduled.ok) {
    updateService.updateState({
      phase: 'error',
      message: '无法启动自动更新',
      error: scheduled.error
    });
    return scheduled;
  }
  updateInstallationScheduled = true;
  if (installKind() === 'installed') {
    updateService.updateState({ phase: 'installing', progress: 100, message: '正在准备安装更新…' });
    const ready = await waitForInstalledUpdateWorker(scheduled.readyPath, scheduled.readyToken);
    if (!ready) {
      updateInstallationScheduled = false;
      const error = '更新程序未能启动，启动器仍在运行。请重试或手动下载安装包。';
      updateService.updateState({ phase: 'error', message: '无法启动自动更新', error });
      return { ok: false, error };
    }
  }
  updateService.updateState({
    phase: 'installing',
    progress: 100,
    message: `正在安装 v${pendingUpdate.latestVersion}，启动器即将重启…`
  });
  pendingUpdate = null;
  setTimeout(() => {
    quitApplication().catch(() => {
      isQuitting = true;
      app.quit();
    });
  }, 2000);
  return { ok: true, scheduled: true };
}

async function checkForUpdates({ manual = false, mandatory = false } = {}) {
  if (updateInstallationScheduled) return { ok: true, scheduled: true, data: publicUpdateState() };
  if (updateCheckInFlight) return updateCheckInFlight;
  updateCheckInFlight = (async () => {
    const source = settingsStore.get().updateSource;
    let checked = await updateService.check({ allowSameVersion: mandatory && Boolean(requiredSecurityUpdate()), source });
    if (startupNoticeCheck) await startupNoticeCheck;
    const required = requiredSecurityUpdate();
    // The signed policy can arrive after the parallel ordinary release request.
    if (required && checked.ok && !checked.updateAvailable &&
        String(checked.release?.tag_name || '').replace(/^v/i, '') === app.getVersion()) {
      checked = await updateService.check({ allowSameVersion: true, source });
    }
    if (required && checked.ok && (!checked.updateAvailable || require('./update-service').isNewerVersion(required.minimumVersion, String(checked.release.tag_name).replace(/^v/i, '')))) {
      updateService.updateState({ phase: 'error', message: '必须安装安全更新；发行文件尚不可用，请稍后重试', error: '' });
      return { ok: false, error: '安全更新尚不可用', data: publicUpdateState() };
    }
    if (checked.ok) settingsStore.update({ lastUpdateCheckAt: Date.now() });
    broadcastUpdateState();
    if (!checked.ok || !checked.updateAvailable) {
      return { ...checked, data: publicUpdateState() };
    }
    if (!app.isPackaged || (installKind() === 'portable' && !portableExecutablePath())) {
      updateService.updateState({
        phase: 'available',
        message: `发现 v${String(checked.release.tag_name).replace(/^v/i, '')}；便携版打包后可自动安装`
      });
      return { ok: true, updateAvailable: true, data: publicUpdateState() };
    }
    if (installKind() === 'installed') {
      installedUpdateConsent.offer(checked, manual);
      broadcastUpdateState();
      return { ok: true, updateAvailable: true, awaitingConsent: true, data: publicUpdateState() };
    }
    const latestVersion = String(checked.release.tag_name).replace(/^v/i, '');
    const downloaded = await updateService.download(
      checked.asset,
      checked.expectedDigest,
      latestVersion
    );
    if (!downloaded.ok) return { ...downloaded, data: publicUpdateState() };
    pendingUpdate = {
      latestVersion,
      downloadedPath: downloaded.path,
      expectedDigest: downloaded.digest
    };
    const install = await installPendingUpdate();
    return {
      ok: install.ok,
      updateAvailable: true,
      scheduled: install.scheduled === true,
      deferred: install.deferred === true,
      error: install.error,
      data: publicUpdateState()
    };
  })();
  try {
    return await updateCheckInFlight;
  } finally {
    updateCheckInFlight = null;
    activatePendingUpdater();
  }
}

async function confirmInstalledUpdate() {
  if (installKind() !== 'installed') return { ok: false, error: '当前不是安装版。' };
  if (updateConsentInFlight) return updateConsentInFlight;
  const offer = installedUpdateConsent.current();
  if (!offer) return { ok: false, error: '请先检查可用更新。' };
  const required = requiredSecurityUpdate();
  if (required && require('./update-service').isNewerVersion(required.minimumVersion, offer.version)) {
    return { ok: false, error: '当前更新不满足安全策略，请重新检查更新。' };
  }
  updateConsentInFlight = (async () => {
    const downloaded = await updateService.download(offer.asset, offer.expectedDigest, offer.version);
    if (!downloaded.ok) return { ...downloaded, data: publicUpdateState() };
    pendingUpdate = { latestVersion: offer.version, downloadedPath: downloaded.path, expectedDigest: downloaded.digest };
    installedUpdateConsent.clear();
    const result = await installPendingUpdate();
    return { ...result, data: publicUpdateState() };
  })();
  try { return await updateConsentInFlight; } finally { updateConsentInFlight = null; activatePendingUpdater(); }
}

async function activateGameRoot(root, source = 'manual') {
  const info = inspectInstallation(root);
  if (!info.valid) {
    return {
      ok: false,
      error: '所选目录不是有效的游戏包体。请选择包含游戏程序和 Documents\\configs 的目录。'
    };
  }
  const result = await runBackend(['--set-root', info.root], 10000);
  if (!result.ok) return result;
  const normalized = persistActiveRoot(info.root, source);
  const [summary, fpsStatus] = await Promise.all([
    runBackend(['--read-summary'], 10000),
    getFpsStatus()
  ]);
  return {
    ok: true,
    root: normalized,
    installation: inspectInstallation(normalized),
    installations: installationSnapshot(),
    launchMode: launchModeState(normalized),
    summary: summary.ok ? summary.text : '',
    fpsStatus: fpsStatus.ok ? fpsStatus.data : { ok: false, error: fpsStatus.error }
  };
}

async function runBackend(args, timeout = 30000) {
  try {
    const root = args[0] === '--set-root' ? String(args[1] || '') : readSavedRoot();
    let backupPaths = null;
    if (installKind() === 'installed' && gameBackupMigration) {
      const needsBackups = new Set(['--set-root', '--apply', '--restore-latest', '--restore-factory', '--clean-backups',
        '--set-tiaozi', '--fps-status', '--fps-apply', '--fps-restore', '--fps-clean-backups']);
      const requiresBackup = needsBackups.has(args[0]) || String(args[0]).startsWith('--native-fps-');
      if (requiresBackup && !root) return { ok: false, error: '请先选择游戏目录并完成备份迁移。' };
      if (root) backupPaths = requiresBackup ? await gameBackupMigration.ensure(root) : gameBackupPaths(app.getPath('userData'), root);
    }
    const { stdout, stderr } = await execFileAsync(backendPath(), args, {
      windowsHide: true,
      timeout,
      encoding: 'utf8',
      maxBuffer: 1024 * 1024 * 4,
      env: {
        ...process.env,
        ...(installKind() === 'installed' ? {
          LIFEAFTER_SAVED_ROOT_FILE: persistentRootPath(),
          LIFEAFTER_LAUNCHER_DATA_DIR: path.join(app.getPath('userData'), 'logs'),
          LIFEAFTER_FPS_CONSENT_FILE: path.join(app.getPath('userData'), 'legacy-local', 'fps-consent.txt'),
          LIFEAFTER_ADDITIONAL_FPS_PROFILE_ROOT: path.join(app.getPath('userData'), 'legacy-local', 'auto-fps-profiles'),
          ...(backupPaths ? { LIFEAFTER_PROFILE_BACKUP_DIR: backupPaths.profile,
            LIFEAFTER_FPS_BACKUP_DIR: backupPaths.transactions,
            LIFEAFTER_NATIVE_FPS_BACKUP_DIR: backupPaths.native } : {})
        } : {}),
        LIFEAFTER_PROTECTED_BACKUP_ROOT: backupPaths ? backupPaths.protected : root
          ? path.join(root, '帧率解锁备份', '接管模式') : '',
        LIFEAFTER_LEGACY_FPS_PROFILE_ROOT: path.join(app.getPath('userData'), 'auto-fps-profiles')
      }
    });
    return { ok: true, text: (stdout || '').trim(), stderr: (stderr || '').trim() };
  } catch (error) {
    const detail = [
      error.stdout,
      error.stderr,
      error.message
    ].filter(Boolean).join('\n').trim();
    return { ok: false, error: detail || '后台操作失败' };
  }
}

function computeCpu(payload) {
  const capturedAt = Number(payload.capturedAt) || Date.now();
  const active = new Set();
  const cpuCount = Math.max(1, os.cpus().length);
  for (const item of payload.instances || []) {
    active.add(item.pid);
    const previous = cpuHistory.get(item.pid);
    let cpu = 0;
    if (previous) {
      const elapsed = capturedAt - previous.capturedAt;
      const used = Number(item.totalCpuMs) - previous.totalCpuMs;
      if (elapsed > 0 && used >= 0) {
        cpu = Math.min(100, Math.max(0, used / elapsed / cpuCount * 100));
      }
    }
    item.cpuPercent = cpu;
    cpuHistory.set(item.pid, {
      totalCpuMs: Number(item.totalCpuMs) || 0,
      capturedAt
    });
  }
  for (const pid of cpuHistory.keys()) {
    if (!active.has(pid)) cpuHistory.delete(pid);
  }
  return payload;
}

async function captureInstances() {
  const result = await runBackend(['--instances-json'], 10000);
  if (!result.ok) return result;
  try {
    const data = computeCpu(JSON.parse(result.text));
    return { ok: true, data };
  } catch (error) {
    return { ok: false, error: `实例数据解析失败：${error.message}` };
  }
}

function decorateInstances(snapshot) {
  const scheduled = processSchedulingService ? processSchedulingService.decorateSnapshot(snapshot) : snapshot;
  return instanceIdentity ? instanceIdentity.observe(scheduled) : scheduled;
}

function publicSnapshot(snapshot = monitorService?.getSnapshot()) {
  const source = decorateInstances(snapshot || { capturedAt: Date.now(), instances: [] });
  return {
    appVersion: app.getVersion(),
    generatedAt: Date.now(),
    capturedAt: Number(source.capturedAt) || Date.now(),
    fpsTakeoverTarget: readFpsPreference(),
    instances: (source.instances || []).map(item => ({
      pid: Number(item.pid) || 0,
      isPrimary: item.isPrimary === true,
      name: String(item.name || ''),
      width: Number(item.width) || 0,
      height: Number(item.height) || 0,
      cpuPercent: Math.max(0, Number(item.cpuPercent) || 0),
      workingSetBytes: Math.max(0, Number(item.workingSetBytes) || 0),
      runningSeconds: Math.max(0, Number(item.runningSeconds) || 0),
      scheduling: item.scheduling ? {
        ok: item.scheduling.ok !== false,
        preset: String(item.scheduling.preset || ''),
        priority: String(item.scheduling.priority || ''),
        priorityLabel: String(item.scheduling.priorityLabel || ''),
        cpuMode: String(item.scheduling.cpuMode || ''),
        cpuModeLabel: String(item.scheduling.cpuModeLabel || '')
      } : null
    }))
  };
}

function publicHistory(range) {
  const data = historyStore?.aggregate(range) || {
    range,
    generatedAt: Date.now(),
    totalDurationMs: 0,
    launchCount: 0,
    averageDurationMs: 0,
    mostUsedAccount: '暂无',
    mostUsedShare: 0,
    accounts: [],
    recent: []
  };
  const { dataDir: _dataDir, ...safe } = data;
  return safe;
}

async function getFpsStatus() {
  const result = await runBackend(['--fps-status'], 120000);
  if (!result.ok) return result;
  try {
    const data = JSON.parse(result.text);
    return data.ok ? { ok: true, data } : { ok: false, error: data.error || '帧率包体状态不可用' };
  } catch (error) {
    return { ok: false, error: `帧率状态解析失败：${error.message}` };
  }
}

async function nativeFpsOperation(operation) {
  const result = await runBackend([`--native-fps-${operation}`], operation === 'status' ? 120000 : 300000);
  if (!result.ok) return result;
  try {
    const data = JSON.parse(result.text);
    data.followAvailable = installKind() === 'installed' && data.followAvailable === true;
    return data.ok ? { ok: true, data } : { ok: false, error: data.error || '游戏内帧率状态不可用' };
  } catch (error) { return { ok: false, error: `帧率状态解析失败：${error.message}` }; }
}

const hotfixProgress = require('./hotfix-progress').createHotfixProgress({
  visible: () => !!mainWindow && !mainWindow.isDestroyed() &&
    (mainWindow.isVisible() || mainWindow.webContents.isLoadingMainFrame()),
  send: jobs => broadcast('launcher:hotfix-progress', jobs),
  notify: job => {
    try {
      createTray().displayBalloon({
        title: job.phase === 'done' ? '后台热更新已完成' : '后台热更新未完成',
        content: '打开画质启动器查看本次组件热更新详情。',
        noSound: true
      });
    } catch {} // A disabled Windows notification must not consume the in-app receipt.
  }
});
const channelChecks = new Map();
function checkChannel(channel,force=false) {
  if (channelChecks.has(channel)) return channelChecks.get(channel);
  const task = channel.check({force}).then(async result => {
    if (!result.ok) return result;
    if (channel===updaterHotfix) {
      const outcome=await updateService.schedule(updaterHotfix.updaterCandidate());
      if (result.changed?.includes('updater')) hotfixProgress.finishUpdater(outcome);
      if (!outcome.ok) return outcome;
    } else {
      if (result.changed?.includes('renderer')) channel.status.message+=' 界面修复将在下次启动时生效。';
      if (result.changed?.includes('backend')) {
        if (!requiredSecurityUpdate() && installedUpdateConsent.current()?.version===app.getVersion()) installedUpdateConsent.clear();
        notifyActiveNotices();
      }
    }
    if (result.changed?.length) broadcast('launcher:notices-updated');
    broadcastUpdateState();
    return result;
  }).catch(error=>{
    if (channel===updaterHotfix) hotfixProgress.finishUpdater({ok:false,error:error.message});
    return {ok:false,error:error.message};
  }).finally(()=>channelChecks.delete(channel));
  channelChecks.set(channel,task);
  return task;
}
ipcMain.handle('launcher:hotfix-notices',()=>[...(componentHotfix?.announcements()||[]),
  ...(updaterHotfix?.announcements()||[])].sort((a,b)=>Date.parse(b.startsAt)-Date.parse(a.startsAt)));
ipcMain.handle('launcher:hotfix-details',async (event,force)=>{
  if (!mainWindow || mainWindow.isDestroyed() || event.sender!==mainWindow.webContents || event.senderFrame!==event.sender.mainFrame ||
      !componentHotfix || !updaterHotfix) return {error:'当前环境未启用组件热更新。'};
  const channels=[componentHotfix,updaterHotfix];
  const results=force===true?await Promise.all(channels.map(c=>checkChannel(c,true))):[];
  const items=['backend','renderer','updater'].map(id=>{
    const c=id==='updater'?updaterHotfix:componentHotfix;
    const dir=c.resolve(id);
    const record=dir?c.state.active[id]:null;
    const revision=record?.revision||c.bundledRevision(id);
    const pending=id==='renderer' && mainWindow?.loadedRenderer!== (dir||path.join(__dirname,'renderer'));
    return {id,revision,sequence:record?.sequence||0,builtin:!record,
      state:pending?'下次启动生效':id==='updater' && updateService.pending?'空闲时生效':'已生效'};
  });
  const checkedAt=componentHotfix.status.lastCheckedAt;
  const latest=componentHotfix.state.highestSequence;
  const applied=Math.max(...items.filter(entry=>entry.id!=='updater').map(entry=>entry.sequence));
  const error=results.find(r=>!r.ok)?.error || channels.find(c=>['error','rollback'].includes(c.status.state))?.status.message;
  return {version:app.getVersion(),items,checkedAt,source:componentHotfix.source,
    sequence:applied,latest,updaterSequence:updaterHotfix.state.highestSequence,
    checking:channelChecks.size>0,error,changed:results.some(r=>r.changed?.length)};
});

ipcMain.on('launcher:hotfix-action', (event, key, op) => {
  if (event.sender !== mainWindow?.webContents || event.senderFrame !== event.sender.mainFrame) return;
  if (op === 'sync') hotfixProgress.publish();
  else hotfixProgress.action(key, op);
});

function broadcast(channel, payload) {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  mainWindow.webContents.send(channel, payload);
}

function formatTrayDuration(totalSeconds) {
  const totalMinutes = Math.max(0, Math.floor((Number(totalSeconds) || 0) / 60));
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  return hours ? `${hours}小时${minutes}分` : `${minutes}分钟`;
}

async function setLanEnabled(enabled) {
  const value = Boolean(enabled);
  if (!value) {
    settingsStore.update({ lanEnabled: false });
    await lanServer.stop();
    updateTrayMenu();
    return { ok: true, data: await backgroundState() };
  }
  settingsStore.update({ lanEnabled: true });
  const result = await lanServer.start();
  if (!result.ok) {
    settingsStore.update({ lanEnabled: false });
    return result;
  }
  updateTrayMenu();
  return { ok: true, data: await backgroundState() };
}

async function backgroundState() {
  const settings = settingsStore?.get() || {};
  const server = lanServer?.publicState() || {
    enabled: false,
    running: false,
    devices: [],
    clientCount: 0
  };
  let qrDataUrl = '';
  if (server.url) {
    if (cachedQrUrl === server.url && cachedQrDataUrl) {
      qrDataUrl = cachedQrDataUrl;
    } else {
      try {
        const QRCode = require('qrcode');
        qrDataUrl = await QRCode.toDataURL(server.url, {
          errorCorrectionLevel: 'M',
          margin: 1,
          width: 280,
          color: { dark: '#14343d', light: '#e7f4f3' }
        });
        cachedQrUrl = server.url;
        cachedQrDataUrl = qrDataUrl;
      } catch {
      }
    }
  }
  return {
    minimizeToTray: settings.minimizeToTray !== false,
    autoStart: settings.autoStart === true,
    monitor: {
      visible: Boolean(monitorService?.visible),
      remoteClientCount: Number(monitorService?.remoteClientCount) || 0,
      intervalMs: monitorService?.intervalMs() || 15000,
      instanceCount: monitorService?.getSnapshot().instances.length || 0
    },
    server,
    qrDataUrl
  };
}

function updateTrayMenu() {
  if (!tray || tray.isDestroyed()) return;
  const snapshot = monitorService?.getSnapshot() || { instances: [] };
  const instances = snapshot.instances || [];
  const status = instances.length
    ? `${instances.length} 个游戏实例运行中`
    : '当前没有运行中的游戏';
  const detail = instances.length
    ? instances.slice(0, 2).map(item =>
      `${item.name || `PID ${item.pid}`} ${formatTrayDuration(item.runningSeconds)}`).join(' · ')
    : '后台守护正在等待游戏';
  tray.setToolTip(`明日之后画质启动器\n${status}`);
  tray.setContextMenu(Menu.buildFromTemplate([
    {
      label: status,
      enabled: false
    },
    {
      label: detail,
      enabled: false
    },
    { type: 'separator' },
    {
      label: '打开控制中心',
      click: () => createWindow()
    },
    {
      label: '打开远端状态页',
      enabled: Boolean(lanServer?.publicState().running),
      click: () => {
        const url = lanServer?.publicState().url;
        if (url) shell.openExternal(url);
      }
    },
    {
      label: '局域网只读访问',
      type: 'checkbox',
      checked: Boolean(settingsStore?.get().lanEnabled),
      click: item => {
        setLanEnabled(item.checked).then(result => {
          if (!result.ok) {
            tray.displayBalloon?.({
              iconType: 'error',
              title: '局域网访问启动失败',
              content: result.error
            });
          }
          updateTrayMenu();
        });
      }
    },
    { type: 'separator' },
    {
      label: '退出并停止记录',
      click: () => quitApplication()
    }
  ]));
}

function createTray() {
  if (tray && !tray.isDestroyed()) return tray;
  const iconPath = path.join(__dirname, 'renderer', 'assets', 'app-icon.png');
  let icon = nativeImage.createFromPath(iconPath);
  if (!icon.isEmpty()) icon = icon.resize({ width: 20, height: 20, quality: 'best' });
  tray = new Tray(icon);
  tray.on('click', () => createWindow());
  tray.on('balloon-click', () => createWindow());
  tray.on('double-click', () => createWindow());
  updateTrayMenu();
  return tray;
}

function hideWindowToTray() {
  if (!mainWindow || mainWindow.isDestroyed()) return;
  const win = mainWindow;
  if (!tray || tray.isDestroyed()) createTray();
  win.setSkipTaskbar(true);
  win.hide();
  monitorService?.setVisible(false);
  const settings = settingsStore.get();
  if (!settings.trayTipShown && tray && !tray.isDestroyed()) {
    tray.displayBalloon?.({
      iconType: 'info',
      title: '启动器已在后台运行',
      content: '游戏时长会继续记录。点击托盘图标可重新打开控制中心。'
    });
    settingsStore.update({ trayTipShown: true });
  }
  updateTrayMenu();
}

function applyAutoStart(enabled) {
  const portablePath = portableExecutablePath();
  if (enabled && process.env.LIFEAFTER_OUTER_PORTABLE_FILE && !portablePath) {
    throw new Error('找不到原来的单文件启动器，请重新打开后再设置开机启动。');
  }
  const executablePath = portablePath || process.execPath;
  app.setLoginItemSettings({
    openAtLogin: Boolean(enabled),
    path: executablePath,
    args: ['--background']
  });
}

async function quitApplication() {
  if (isQuitting) return;
  isQuitting = true;
  historyStore?.syncInstances([], Date.now());
  try {
    historyStore?.flush();
  } catch {
  }
  await monitorService?.stop();
  await lanServer?.stop();
  tray?.destroy();
  app.quit();
}

function createWindow() {
  if (mainWindow && !mainWindow.isDestroyed()) {
    mainWindow.setSkipTaskbar(false);
    if (mainWindow.isMinimized()) mainWindow.restore();
    mainWindow.show();
    mainWindow.focus();
    monitorService?.setVisible(true);
    return mainWindow;
  }
  const win = new BrowserWindow({
    width: 1280,
    height: 820,
    minWidth: 1120,
    minHeight: 720,
    show: false,
    backgroundColor: windowThemeColors[uiTheme].background,
    backgroundMaterial: 'mica',
    titleBarStyle: 'hidden',
    titleBarOverlay: {
      color: windowThemeColors[uiTheme].background,
      symbolColor: windowThemeColors[uiTheme].caption,
      height: 52
    },
    icon: path.join(__dirname, 'renderer', 'assets', 'app-icon.png'),
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      sandbox: true
    }
  });

  mainWindow = win;
  require('./window-layout').attachLayout(win);
  win.on('show', hotfixProgress.publish);
  win.on('hide', hotfixProgress.hide);
  win.on('closed', hotfixProgress.hide);
  win.setMenu(null);
  win.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
  win.webContents.on('will-navigate', event => event.preventDefault());
  win.loadedRenderer=rendererDir();
  win.loadFile(path.join(win.loadedRenderer, 'index.html'));
  win.once('ready-to-show', () => {
    if (win.isDestroyed()) return;
    if (isRuntimeSmoke && !isTraySmoke) return;
    win.show();
    monitorService?.setVisible(true);
    if (isTraySmoke) setTimeout(() => win.minimize(), 250);
  });
  win.on('minimize', event => {
    event.preventDefault();
    hideWindowToTray();
  });
  win.on('close', event => {
    if (isQuitting) return;
    if (settingsStore.get().minimizeToTray) {
      event.preventDefault();
      hideWindowToTray();
      return;
    }
    event.preventDefault();
    quitApplication();
  });
  win.on('closed', () => {
    if (mainWindow === win) mainWindow = null;
    monitorService?.setVisible(false);
  });
  return win;
}

ipcMain.on('launcher:ui-theme', (event, theme) => {
  if (!['light', 'dark'].includes(theme) || event.sender !== mainWindow?.webContents) return;
  uiTheme = theme;
  mainWindow.setBackgroundColor(windowThemeColors[theme].background);
  mainWindow.setTitleBarOverlay({
    color: windowThemeColors[theme].background,
    symbolColor: windowThemeColors[theme].caption,
    height: Math.round(52*mainWindow.webContents.getZoomFactor())
  });
});

const mediaController=require('./personal-media-ipc').registerMedia({app,dialog,ipcMain,window:()=>mainWindow,root:readSavedRoot,runBackend});

ipcMain.handle('launcher:init', async () => {
  const persistedRoot = readSavedRoot();
  const startupScan = discoverInstallations({
    knownRoots: [persistedRoot],
    maxDepth: 2
  });
  gameInstallationsStore.merge(startupScan.installations);
  let selectedRoot = persistedRoot;
  if (!inspectInstallation(selectedRoot).valid) {
    selectedRoot = gameInstallationsStore.list().find(item => item.valid)?.root || '';
  }
  if (selectedRoot) {
    const selectedRecord = gameInstallationsStore.list()
      .find(item => item.root.toLocaleLowerCase('en-US') === selectedRoot.toLocaleLowerCase('en-US'));
    const selected = await runBackend(['--set-root', selectedRoot], 10000);
    if (selected.ok) persistActiveRoot(selectedRoot, selectedRecord?.source || 'auto');
  }
  const [rootResult, summary, instances, fpsStatus, background, processScheduling] = await Promise.all([
    runBackend(['--get-root'], 10000),
    runBackend(['--read-summary'], 10000),
    monitorService.refreshNow(),
    getFpsStatus(),
    backgroundState(),
    processSchedulingService.getState()
  ]);
  const detectedRoot = rootResult.ok ? rootResult.text : persistedRoot;
  if (detectedRoot) {
    persistActiveRoot(detectedRoot, 'auto');
  }
  return {
    ok: true,
    root: detectedRoot,
    summary: summary.ok ? summary.text : '未找到游戏目录',
    instances: instances.ok ? decorateInstances(instances.data) : { instances: [] },
    fpsStatus: fpsStatus.ok ? fpsStatus.data : { ok: false, error: fpsStatus.error },
    fpsTargetPreference: readFpsPreference(),
    performanceMode: settingsStore.get().performanceMode,
    historyEnabled: settingsStore.get().historyEnabled,
    launchMode: launchModeState(detectedRoot),
    installations: installationSnapshot({
      drives: startupScan.drives,
      checkedCount: startupScan.checkedCount,
      foundCount: startupScan.installations.length,
      completedAt: Date.now()
    }),
    update: publicUpdateState(),
    background,
    processScheduling
  };
});

ipcMain.handle('launcher:choose-root', async () => {
  const selected = await dialog.showOpenDialog({
    title: '添加明日之后游戏目录',
    properties: ['openDirectory']
  });
  if (selected.canceled || !selected.filePaths[0]) return { ok: false, canceled: true };
  return activateGameRoot(selected.filePaths[0], 'manual');
});

ipcMain.handle('launcher:scan-roots', async () => {
  const knownRoots = gameInstallationsStore.list().map(item => item.root);
  const scan = discoverInstallations({ knownRoots, maxDepth: 3 });
  gameInstallationsStore.merge(scan.installations);
  return {
    ok: true,
    data: installationSnapshot({
      drives: scan.drives,
      checkedCount: scan.checkedCount,
      foundCount: scan.installations.length,
      completedAt: Date.now()
    })
  };
});

ipcMain.handle('launcher:switch-root', (_event, root) =>
  activateGameRoot(root, 'auto'));

ipcMain.handle('launcher:remove-root', (_event, root) => {
  if (!gameInstallationsStore.remove(root)) {
    return { ok: false, error: '当前正在使用的包体不能从列表中移除。' };
  }
  return { ok: true, data: installationSnapshot() };
});

ipcMain.handle('launcher:apply-preset', async (_event, payload) => {
  const preset = String(payload.preset || '');
  const args = ['--apply', preset];
  let beforeLaunch = monitorService.getSnapshot();
  let canIdentifyMain = false;
  if (payload.launch && payload.role === 'main') {
    const fresh = await monitorService.refreshNow();
    if (fresh.ok) { beforeLaunch = fresh.data; canIdentifyMain = true; }
  }
  const existingPids = payload.launch ? beforeLaunch.instances.map(item => Number(item.pid)) : [];
  const launchStartedAt = Date.now();
  if (payload.launch) {
    args.push('--launch');
    if (installKind() === 'installed' && !requiredSecurityUpdate() &&
        !remoteNotices?.pending().some(item => item.type === 'disclaimer')) args.push('--auto-native-fps');
    if (payload.performanceMode === true) {
      const mode = launchModeState();
      if (!mode.performanceAvailable) {
        return {
          ok: false,
          error: `性能启动文件不存在：${mode.performanceRoute}。请修复游戏文件或关闭“性能优先”。`
        };
      }
      args.push('--performance');
    }
  }
  const result = await runBackend(args, args.includes('--auto-native-fps') ? 300000 : 60000);
  if (result.ok && payload.launch) {
    processSchedulingService.queueLaunch(preset, existingPids);
    if (canIdentifyMain) instanceIdentity?.queueMainLaunch(existingPids, launchStartedAt);
    for (const delay of [500, 1800, 4000, 8000]) {
      const timer = setTimeout(() => monitorService.refreshNow(), delay);
      timer.unref?.();
    }
  }
  return result;
});

ipcMain.handle('launcher:set-performance-mode', (_event, enabled) => {
  const value = enabled === true;
  if (value && !launchModeState().performanceAvailable) {
    return { ok: false, error: '当前游戏包体未检测到 x64-3 性能启动通道' };
  }
  settingsStore.update({ performanceMode: value });
  return { ok: true, value, launchMode: launchModeState() };
});

ipcMain.handle('launcher:get-process-scheduling', async () => ({
  ok: true,
  data: await processSchedulingService.getState()
}));

ipcMain.handle('launcher:save-process-policy', (_event, payload) =>
  processSchedulingService.savePolicy(
    String(payload?.preset || ''),
    payload?.policy
  ));

ipcMain.handle('launcher:read-summary', () => runBackend(['--read-summary'], 10000));
ipcMain.handle('launcher:get-instances', async () => {
  const result = await monitorService.refreshNow();
  return result.ok ? { ...result, data: decorateInstances(result.data) } : result;
});
ipcMain.handle('launcher:set-primary-instance', (_event, selectedPid) => {
  const snapshot = monitorService.getSnapshot();
  const instance = snapshot.instances.find(item => Number(item.pid) === Number(selectedPid));
  if (!instance) return { ok: false, error: '该实例已退出，请刷新后重试。' };
  try {
    if (!instanceIdentity.select(instance, snapshot.capturedAt)) return { ok: false, error: '实例标识无效。' };
    const data = decorateInstances(snapshot);
    broadcast('launcher:instances-updated', data);
    return { ok: true, data };
  } catch (error) { return { ok: false, error: error?.message || String(error) }; }
});
ipcMain.handle('launcher:restore-latest', () => runBackend(['--restore-latest'], 20000));
ipcMain.handle('launcher:restore-factory', () => runBackend(['--restore-factory'], 20000));
ipcMain.handle('launcher:clean-backups', () => runBackend(['--clean-backups'], 20000));
ipcMain.handle('launcher:set-tiaozi', (_event, scale) =>
  runBackend(['--set-tiaozi', String(scale)], 20000));
ipcMain.handle('launcher:get-fps-status', () => getFpsStatus());
ipcMain.handle('launcher:get-native-fps-status', () => nativeFpsOperation('status'));
ipcMain.handle('launcher:apply-native-fps', async () => {
  if (requiredSecurityUpdate()) return { ok: false, error: '必须更新安全版本后才能继续应用帧率解锁；恢复官方帧率不受限制。' };
  if (remoteNotices?.pending().some(item => item.type === 'disclaimer')) return { ok: false, error: '请先阅读并同意新的远程免责声明' };
  return nativeFpsOperation(installKind() === 'installed' ? 'enable-follow' : 'apply');
});
ipcMain.handle('launcher:restore-native-fps', () => nativeFpsOperation('restore'));
ipcMain.handle('launcher:repair-native-fps-startup', () => nativeFpsOperation('repair-startup'));
ipcMain.handle('launcher:fps-consent-status', async () => {
  const result = await runBackend(['--fps-consent-status'], 10000);
  if (!result.ok) return result;
  try { return { ...result, data: JSON.parse(result.text) }; }
  catch { return { ok: false, error: '免责声明状态格式无效' }; }
});
ipcMain.handle('launcher:fps-consent-accept', (_event, version) => runBackend(['--fps-consent-accept', String(version)], 10000));
ipcMain.handle('launcher:save-fps-target', (_event, target) => ({
  ok: saveFpsPreference(target)
}));
ipcMain.handle('launcher:apply-fps', async (_event, target) => {
  if (requiredSecurityUpdate()) return { ok: false, error: '必须更新安全版本后才能继续应用帧率解锁；恢复官方帧率不受限制。' };
  if (remoteNotices?.pending().some(item => item.type === 'disclaimer')) return { ok: false, error: '请先阅读并同意新的远程免责声明' };
  const value = Number(target);
  if (![180, 240, 300].includes(value)) return { ok: false, error: '不支持的帧率目标' };
  const result = await runBackend(['--fps-apply', String(value)], 300000);
  if (result.ok) saveFpsPreference(value);
  return result;
});
ipcMain.handle('launcher:restore-fps', async () => {
  const result = await runBackend(['--fps-restore'], 300000);
  if (result.ok) saveFpsPreference(120);
  return result;
});
ipcMain.handle('launcher:get-notices', (_event, history, requireConsent) => ({
  ok: true, messages: [
    ...(!requireConsent && requiredSecurityUpdate() && (history || !securityNoticePresented) ? [{ id: '__security_update', version: String(requiredSecurityUpdate().minimumBuild), digest: 'security-policy', type: 'notice', title: '必须安装安全更新', body: installKind() === 'installed' ? '请确认安装安全更新。更新完成前不能新增或切换帧率解锁；仍可恢复官方帧率。' : '启动器将自动下载并安装安全更新。更新完成前不能新增或切换帧率解锁；仍可恢复官方帧率。' }] : []),
    ...(remoteNotices ? (history ? remoteNotices.messages() : requireConsent ? remoteNotices.pending() : remoteNotices.unpresented()) : [])
  ]
}));
ipcMain.handle('launcher:get-notice-archive', () => ({
  ok: true,
  messages: remoteNotices?.historyMessages() || []
}));
ipcMain.on('launcher:notice-presented', (event, payload) => {
  if (event.sender !== mainWindow?.webContents || !payload) return;
  if (payload.id === '__security_update' && requiredSecurityUpdate()) securityNoticePresented = true;
  else remoteNotices?.markPresented(payload.id, payload.version, payload.digest);
});
ipcMain.handle('launcher:ack-notice', async (_event, payload) => {
  if (payload.id === '__security_update') { await checkForUpdates({ mandatory: true }); return { ok: true }; }
  try { remoteNotices.acknowledge(payload.id, payload.version, payload.digest, payload.agreed); return { ok: true }; }
  catch (error) { return { ok: false, error: error.message }; }
});
ipcMain.handle('launcher:clean-fps-backups', () =>
  runBackend(['--fps-clean-backups'], 300000));

ipcMain.handle('launcher:open-backups', async () => {
  const root = readSavedRoot();
  if (!root) return { ok: false, error: '请先选择游戏目录' };
  let target;
  try { target = gameBackupMigration ? (await gameBackupMigration.ensure(root)).profile : path.join(root, 'Documents', 'configs', 'profile_backups'); }
  catch (error) { return { ok: false, error: error.message }; }
  fs.mkdirSync(target, { recursive: true });
  const error = await shell.openPath(target);
  return error ? { ok: false, error } : { ok: true };
});

ipcMain.handle('launcher:open-log', async () => {
  const root = readSavedRoot();
  if (!root && installKind() !== 'installed') return { ok: false, error: '请先选择游戏目录' };
  const target = installKind() === 'installed' ? path.join(app.getPath('userData'), 'logs', 'LifeAfterLauncher.log')
    : path.join(root, 'Documents', 'configs', 'launcher_data', 'LifeAfterLauncher.log');
  if (!fs.existsSync(target)) return { ok: false, error: '日志文件尚未生成' };
  const error = await shell.openPath(target);
  return error ? { ok: false, error } : { ok: true };
});

ipcMain.handle('launcher:get-history', (_event, range) => {
  if (!historyStore) return { ok: false, error: '启动记录尚未就绪' };
  return { ok: true, data: historyStore.aggregate(range) };
});

ipcMain.handle('launcher:export-history', async (_event, range) => {
  if (!historyStore) return { ok: false, error: '启动记录尚未就绪' };
  const labels = { day: '日', week: '周', month: '月', total: '总' };
  const date = new Date().toISOString().slice(0, 10);
  const selected = await dialog.showSaveDialog({
    title: '导出启动记录',
    defaultPath: `启动记录-${labels[range] || '总'}-${date}.csv`,
    filters: [{ name: 'CSV 表格', extensions: ['csv'] }]
  });
  if (selected.canceled || !selected.filePath) return { ok: false, canceled: true };
  fs.writeFileSync(selected.filePath, historyStore.exportCsv(range), 'utf8');
  return { ok: true, path: selected.filePath };
});

ipcMain.handle('launcher:open-history-folder', async () => {
  if (!historyStore) return { ok: false, error: '启动记录尚未就绪' };
  fs.mkdirSync(historyStore.dataDir, { recursive: true });
  const error = await shell.openPath(historyStore.dataDir);
  return error ? { ok: false, error } : { ok: true };
});

ipcMain.handle('launcher:set-history-enabled', async (_event, enabled) => {
  const value = enabled === true;
  settingsStore.update({ historyEnabled: value });
  monitorService.setHistoryEnabled(value);
  if (value) await monitorService.refreshNow();
  return { ok: true, value };
});

ipcMain.handle('launcher:get-update-state', () => ({
  ok: true,
  data: publicUpdateState()
}));

ipcMain.handle('launcher:set-update-frequency', (_event, frequency) => {
  const value = String(frequency || '');
  if (!['startup', 'daily', 'weekly', 'monthly'].includes(value)) {
    return { ok: false, error: '不支持的更新检查频率。' };
  }
  settingsStore.update({ updateFrequency: value });
  broadcastUpdateState();
  return { ok: true, data: publicUpdateState() };
});

ipcMain.handle('launcher:set-cnb-threads', (_event, count) => {
  if (![1, 2, 4, 8, 16].includes(count) || updateConsentInFlight || updateService?.publicState().phase === 'downloading') {
    return { ok: false, error: '当前无法修改下载线程。' };
  }
  settingsStore.update({ cnbThreads: count });
  broadcastUpdateState();
  return { ok: true, data: publicUpdateState() };
});

ipcMain.handle('launcher:detect-download', async (_event, force) => {
  const source = settingsStore.get().updateSource;
  if (!downloadRouter || (!force && source !== 'auto')) return null;
  const version = updateService.publicState().latestVersion || app.getVersion();
  const route = await downloadRouter.detect(source, version, force === true);
  if (source === settingsStore.get().updateSource && !updateConsentInFlight &&
      version === (updateService.publicState().latestVersion || app.getVersion())) {
    updateService.updateState({ downloadRoute: route });
  }
  return publicUpdateState();
});

ipcMain.handle('launcher:set-update-source', (_event, source) => {
  const value = String(source || '');
  if (!['auto', 'cnb', 'github', 'gitee'].includes(value)) return { ok: false, error: '不支持的更新源。' };
  if (updateCheckInFlight || updateConsentInFlight || updateInstallationScheduled ||
      ['checking', 'downloading', 'installing'].includes(updateService?.publicState().phase)) {
    return { ok: false, error: '更新正在进行，请稍后切换更新源。' };
  }
  settingsStore.update({ updateSource: value });
  installedUpdateConsent.clear();
  updateService.updateState({ phase: 'idle', latestVersion: '', releaseUrl: '', releaseNotes: '', downloadRoute: null,
    progress: 0, message: '尚未检查更新', error: '', activeSource: '' });
  broadcastUpdateState();
  activatePendingUpdater();
  return { ok: true, data: publicUpdateState() };
});

ipcMain.handle('launcher:check-for-updates', () =>
  checkForUpdates({ manual: true }));
ipcMain.handle('launcher:confirm-installed-update', () => confirmInstalledUpdate());
ipcMain.handle('launcher:postpone-installed-update', () => {
  const ok = installedUpdateConsent.postpone();
  if (ok) broadcastUpdateState();
  return { ok, data: publicUpdateState() };
});

ipcMain.handle('launcher:get-background-state', () => backgroundState());

ipcMain.handle('launcher:set-background-option', async (_event, payload) => {
  const key = String(payload?.key || '');
  const value = Boolean(payload?.value);
  if (key === 'minimizeToTray') {
    settingsStore.update({ minimizeToTray: value });
    return { ok: true, data: await backgroundState() };
  }
  if (key === 'autoStart') {
    try {
      applyAutoStart(value);
      settingsStore.update({ autoStart: value });
      return { ok: true, data: await backgroundState() };
    } catch (error) {
      return { ok: false, error: `无法更新开机启动：${error.message}` };
    }
  }
  if (key === 'lanEnabled') return setLanEnabled(value);
  return { ok: false, error: '不支持的后台设置' };
});

ipcMain.handle('launcher:rotate-pairing-code', async () => {
  if (!lanServer?.publicState().running) return { ok: false, error: '局域网服务尚未开启' };
  lanServer.rotatePairingCode();
  return { ok: true, data: await backgroundState() };
});

ipcMain.handle('launcher:revoke-remote-device', async (_event, id) => {
  if (!lanServer?.revokeDevice(String(id || ''))) {
    return { ok: false, error: '没有找到该授权设备' };
  }
  return { ok: true, data: await backgroundState() };
});

ipcMain.handle('launcher:revoke-all-remote-devices', async () => {
  lanServer?.revokeAllDevices();
  return { ok: true, data: await backgroundState() };
});

ipcMain.handle('launcher:open-rich-link', async (event, value) => {
  if (!mainWindow || event.sender !== mainWindow.webContents || event.senderFrame !== event.sender.mainFrame ||
      typeof value !== 'string' || value.length > 2048) return false;
  try {
    const dest = new URL(value);
    if (dest.protocol !== 'https:' || dest.username || dest.password) return false;
    await shell.openExternal(dest.href);
    return true;
  } catch { return false; }
});

ipcMain.handle('launcher:open-remote-page', async () => {
  const url = lanServer?.publicState().url;
  if (!url) return { ok: false, error: '局域网服务尚未开启' };
  await shell.openExternal(url);
  return { ok: true, url };
});

ipcMain.handle('launcher:copy-text', (_event, value) => {
  clipboard.writeText(String(value || ''));
  return { ok: true };
});

ipcMain.handle('launcher:open-fps-backups', async () => {
  const root = readSavedRoot();
  if (!root) return { ok: false, error: '请先选择游戏目录' };
  let target;
  try { target = gameBackupMigration ? (await gameBackupMigration.ensure(root)).transactions : path.join(root, 'Documents', 'fps_unlock_backups'); }
  catch (error) { return { ok: false, error: error.message }; }
  fs.mkdirSync(target, { recursive: true });
  const error = await shell.openPath(target);
  return error ? { ok: false, error } : { ok: true };
});

ipcMain.handle('launcher:open-fps-protected-backups', async () => {
  const root = readSavedRoot();
  if (!root) return { ok: false, error: '请先选择游戏目录' };
  let target;
  try { target = gameBackupMigration ? (await gameBackupMigration.ensure(root)).protected : path.join(root, '帧率解锁备份', '接管模式'); }
  catch (error) { return { ok: false, error: error.message }; }
  fs.mkdirSync(target, { recursive: true });
  const error = await shell.openPath(target);
  return error ? { ok: false, error } : { ok: true };
});

ipcMain.handle('launcher:open-native-fps-backups', async () => {
  const root = readSavedRoot();
  if (!root) return { ok: false, error: '请先选择游戏目录' };
  let target;
  try { target = gameBackupMigration ? (await gameBackupMigration.ensure(root)).native : path.join(root, '帧率解锁备份', '游戏内档位'); }
  catch (error) { return { ok: false, error: error.message }; }
  fs.mkdirSync(target, { recursive: true });
  const error = await shell.openPath(target);
  return error ? { ok: false, error } : { ok: true };
});

app.whenReady().then(async () => {
  if (!hasSingleInstanceLock) return;
  try {
    prepareBackendRuntime();
  } catch (error) {
    dialog.showErrorBox(
      '启动器组件准备失败',
      `${error?.message || error}\n\n请从官方发布页重新下载启动器。`
    );
    app.quit();
    return;
  }
  gameInstallationsStore = new GameInstallationsStore(installationsPath());
  settingsStore = new SettingsStore(settingsPath());
  instanceIdentity = new InstanceIdentity({ settingsStore });
  if (installKind() === 'installed') {
    gameBackupMigration = new GameBackupMigration({ dataDir: app.getPath('userData'),
      resolveLegacyProtectionId: async root => {
        // Use the bundled backend's exact .NET path normalization, including
        // Unicode case handling, matching the identifier used by old builds.
        const result = await execFileAsync(path.join(bundledBackendDir(), 'LifeAfterBackend.exe'),
          ['--fps-install-id', root], { windowsHide: true, timeout: 10000, encoding: 'utf8', maxBuffer: 4096 });
        const id = String(result.stdout || '').replace(/^\uFEFF/, '').trim();
        if (!/^[A-F0-9]{16}$/.test(id)) throw new Error('无法确认旧版安全备份所属的游戏目录。');
        return id;
      },
      onStateChanged: state => broadcast('launcher:backup-migration', state) });
    componentHotfix = new ComponentHotfix({ onProgress: hotfixProgress.report, dataDir: app.getPath('userData'), currentVersion: app.getVersion(),
      publicKey: COMPONENT_PUBLIC_KEY,
      base: { backend: { bundledRevision: 8, sourceDir: bundledBackendDir(), assets: require('./runtime-assets-manifest.json').assets },
        renderer: { bundledRevision: 1, sourceDir: path.join(__dirname, 'renderer'), assets: require('./renderer-assets-manifest.json').assets } },
      feedUrls: [COMPONENT_FEED_URL, COMPONENT_GITEE_FEED_URL], assetFallback: true,
      fetchImpl: (...args) => net.fetch(...args) });
    updaterHotfix = new ComponentHotfix({ onProgress: hotfixProgress.report, dataDir: app.getPath('userData'), currentVersion: app.getVersion(),
      publicKey: COMPONENT_PUBLIC_KEY, profile: 'updater', base: { updater: { sourceDir: __dirname, assets: [] } },
      feedUrls: [UPDATER_FEED_URL, GITEE_UPDATER_FEED_URL], assetFallback: true,
      updaterHealthCheck: probeUpdaterHotfix, fetchImpl: (...args) => net.fetch(...args) });
  }
  if(!isRuntimeSmoke){
    try { await mediaController.recover([readSavedRoot(),...gameInstallationsStore.data.installations.map(i=>i.root)]); }
    catch(e){dialog.showErrorBox('个性化恢复未完成',e.message);}
  }
  remoteNotices = new RemoteNotices({ dataDir: app.getPath('userData'), publicKey: NOTICE_PUBLIC_KEY, currentVersion: app.getVersion(), fetchImpl: (...args) => net.fetch(...args) });
  cleanupUpdateCache(app.getPath('userData'), app.getVersion());
  const smokeUpdateBytes = Buffer.from('isolated update fixture');
  let smokeUpdateDownloads = 0;
  const smokeUpdateScenario = isRuntimeSmoke && isInstalledDataSmoke && process.env.LAUNCHER_SMOKE_UPDATE_SCENARIO === '1';
  const updateFetch = smokeUpdateScenario ? async url => {
    if (String(url).includes('api.github.com/repos/')) {
      const name = 'LifeAfterLauncher-Setup-9.0.0.exe';
      const release = { tag_name: 'v9.0.0', html_url: 'https://example.invalid/release', body: 'isolated fixture',
        assets: [{ name, size: smokeUpdateBytes.length, digest: `sha256:${crypto.createHash('sha256').update(smokeUpdateBytes).digest('hex')}`,
          browser_download_url: `https://fixture.invalid/${name}` }] };
      // Prerelease clients query the release list instead of the latest endpoint.
      return new Response(JSON.stringify(String(url).includes('?') ? [release] : release), { status: 200 });
    }
    smokeUpdateDownloads += 1;
    return new Response(smokeUpdateBytes, { status: 200 });
  } : (...args) => net.fetch(...args);
  if (!isRuntimeSmoke && installKind() === 'installed') {
    downloadRouter = new DownloadRouter({
      fetch: updateFetch,
      threads: () => settingsStore.get().cnbThreads,
      proxy: url => session.defaultSession.resolveProxy(url),
      worker: (index, url, init) => session.fromPartition('cnb-' + index, { cache: false }).fetch(url, init),
      getMirror: async () => (await new UpdateService(updateOptions).selectCompleteGiteeRelease()).asset
    });
  }
  const updateOptions = {
    router: downloadRouter,
    currentVersion: app.getVersion(),
    installKind: installKind(),
    repo: 'chincika/lifeafter-graphics-launcher',
    giteeRepo: 'byssfz04/lifeafter-graphics-launcher',
    dataDir: app.getPath('userData'),
    fetchImpl: updateFetch,
    onStateChanged: broadcastUpdateState
  };
  updateService = updaterHotfix ? new LiveUpdateService({ UpdateService, options: updateOptions,
    canSwitch: updaterMaySwitch, probe: probeUpdaterHotfix,
    beginTrial: candidate => updaterHotfix.beginUpdaterTrial(candidate),
    finishTrial: candidate => updaterHotfix.finishUpdaterTrial(candidate),
    reject: candidate => {
      const record = updaterHotfix.state.active?.updater;
      if (record?.sequence === candidate.sequence && record.directory === candidate.directory) updaterHotfix.rejectUpdater();
    } }) : new UpdateService(updateOptions);
  if (updaterHotfix) {
    try { void updateService.schedule(updaterHotfix.updaterCandidate()).catch(() => {}); } catch {}
  }
  historyStore = new HistoryStore(path.join(app.getPath('userData'), 'history'));
  monitorService = new MonitorService({
    capture: captureInstances,
    historyStore,
    historyEnabled: settingsStore.get().historyEnabled
  });
  processSchedulingService = new ProcessSchedulingService({
    runBackend,
    settingsStore
  });
  lanServer = new LanStatusServer({
    settingsStore,
    staticDir: path.join(rendererDir(), 'remote'),
    statusProvider: publicSnapshot,
    historyProvider: publicHistory,
    onClientCountChanged: count => monitorService.setRemoteClientCount(count),
    onStateChanged: () => {
      backgroundState().then(state => broadcast('launcher:background-updated', state));
      updateTrayMenu();
    }
  });
  monitorService.on('snapshot', snapshot => {
    const decorated = decorateInstances(snapshot);
    broadcast('launcher:instances-updated', decorated);
    lanServer.pushSnapshot(decorated);
    updateTrayMenu();
    processSchedulingService.handleSnapshot(snapshot).then(changed => {
      if (!changed) return;
      const updated = decorateInstances(
        monitorService.getSnapshot()
      );
      broadcast('launcher:instances-updated', updated);
      lanServer.pushSnapshot(updated);
    }).catch(() => {});
  });
  monitorService.start();
  if (!isRuntimeSmoke || isTraySmoke) {
    createTray();
  }
  if (!isRuntimeSmoke) {
    applyAutoStart(settingsStore.get().autoStart);
  }

  if (!isRuntimeSmoke && settingsStore.get().lanEnabled) {
    const result = await lanServer.start();
    if (!result.ok) settingsStore.update({ lanEnabled: false });
  }

  if (!process.argv.includes('--background') || isRuntimeSmoke) createWindow();
  if (!isRuntimeSmoke) {
    if (componentHotfix) startHotfixChecks({check:()=>checkChannel(componentHotfix),intervalMs:COMPONENT_CHECK_INTERVAL});
    if (updaterHotfix) startHotfixChecks({check:()=>checkChannel(updaterHotfix),intervalMs:COMPONENT_CHECK_INTERVAL});
    startRequiredChecks({
      showCached: notifyActiveNotices,
      checkNotices: refreshNotices,
      checkUpdates: noticeCheck => { startupNoticeCheck = noticeCheck; return checkForUpdates({ manual: false }); },
      pollPolicy: checkSecurityPolicy,
      getSettings: () => settingsStore.get(),
      shouldCheck: shouldCheckForUpdates,
      intervalMs: NOTICE_CHECK_INTERVAL_MS
    });
  }
  if (isRuntimeSmoke) {
    let updateConsentSmoke = null;
    if (smokeUpdateScenario) {
      const offer = await checkForUpdates({ manual: true });
      const before = smokeUpdateDownloads;
      const postponed = installedUpdateConsent.postpone();
      const afterPostpone = smokeUpdateDownloads;
      const accepted = await confirmInstalledUpdate();
      updateConsentSmoke = { offered: offer.ok && offer.awaitingConsent === true, before, postponed,
        afterPostpone, afterAccept: smokeUpdateDownloads, deferred: accepted.deferred === true };
    }
    if ((process.env.LAUNCHER_SMOKE_USER_DATA || isInstalledDataSmoke) && process.env.LAUNCHER_SMOKE_REPORT) {
      const report = {
        appVersion: app.getVersion(),
        installKind: installKind(),
        defaultUserDataPath,
        userDataPath: app.getPath('userData'),
        installedDataState: installedDataState?.state || '',
        updateConsentSmoke,
        historySessions: historyStore.sessions.length,
        noticeSequence: remoteNotices.state.sequence,
        settings: { historyEnabled: settingsStore.get().historyEnabled,
          autoStart: settingsStore.get().autoStart, primaryAccount: settingsStore.get().primaryAccount }
      };
      fs.writeFileSync(path.resolve(process.env.LAUNCHER_SMOKE_REPORT), JSON.stringify(report, null, 2), 'utf8');
    }
    setTimeout(() => {
      if (isTraySmoke) {
        const trayHealthy = Boolean(tray && !tray.isDestroyed());
        const windowHidden = Boolean(
          mainWindow &&
          !mainWindow.isDestroyed() &&
          !mainWindow.isVisible()
        );
        if (!trayHealthy || !windowHidden) {
          app.exit(2);
          return;
        }
      }
      isQuitting = true;
      app.quit();
    }, isTraySmoke ? 3000 : 7000);
  }
  app.on('activate', () => createWindow());
});

app.on('second-instance', () => {
  createWindow();
});

app.on('before-quit', () => {
  isQuitting = true;
  historyStore?.syncInstances([], Date.now());
  try {
    historyStore?.flush();
  } catch {
  }
});

app.on('window-all-closed', () => {
  monitorService?.setVisible(false);
});
