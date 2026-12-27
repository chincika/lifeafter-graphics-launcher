const fs = require('node:fs');
const path = require('node:path');
const { app, BrowserWindow, ipcMain } = require('electron');
if (process.env.LAUNCHER_SMOKE_USER_DATA) {
  app.setPath('userData', path.resolve(process.env.LAUNCHER_SMOKE_USER_DATA));
}

const output = path.resolve(
  process.env.LAUNCHER_UI_SCREENSHOT || path.join(__dirname, 'ui-smoke-fps.png')
);
const performanceOutput = path.resolve(
  process.env.LAUNCHER_PERFORMANCE_UI_SCREENSHOT ||
    path.join(__dirname, 'ui-smoke-performance.png')
);
const packageOutput = path.resolve(
  process.env.LAUNCHER_PACKAGE_UI_SCREENSHOT ||
    path.join(__dirname, 'ui-smoke-packages.png')
);
const supportOutput = path.resolve(
  process.env.LAUNCHER_SUPPORT_UI_SCREENSHOT ||
    path.join(__dirname, 'ui-smoke-support.png')
);
const historyOutput = path.resolve(
  process.env.LAUNCHER_HISTORY_UI_SCREENSHOT ||
    path.join(__dirname, 'ui-smoke-history.png')
);
const schedulingOutput = path.resolve(
  process.env.LAUNCHER_SCHEDULING_UI_SCREENSHOT ||
    path.join(__dirname, 'ui-smoke-scheduling.png')
);
const superExtremeOutput = path.resolve(
  process.env.LAUNCHER_SUPER_EXTREME_UI_SCREENSHOT || path.join(__dirname, 'ui-smoke-super-extreme.png')
);

const processScheduling = {
  topology: {
    ok: true,
    model: '13th Gen Intel(R) Core(TM) i7-13700HX',
    physicalCoreCount: 16,
    logicalProcessorCount: 24,
    processorGroupCount: 1,
    heterogeneous: true,
    cpuSets: Array.from({ length: 24 }, (_, logicalProcessorIndex) => ({
      id: 256 + logicalProcessorIndex,
      group: 0,
      logicalProcessorIndex,
      coreIndex: logicalProcessorIndex < 16
        ? Math.floor(logicalProcessorIndex / 2) * 2
        : logicalProcessorIndex,
      efficiencyClass: logicalProcessorIndex < 16 ? 1 : 0,
      schedulingClass: logicalProcessorIndex < 16 ? 1 : 0,
      parked: false,
      coreType: logicalProcessorIndex < 16 ? 'performance' : 'efficiency'
    }))
  },
  policies: {
    '超极致画质': { priority: 'high', cpuMode: 'all', cpuSetIds: [], excludeCpu0: false },
    '2K 120': { priority: 'high', cpuMode: 'all', cpuSetIds: [], excludeCpu0: false },
    '1080p 120': { priority: 'high', cpuMode: 'all', cpuSetIds: [], excludeCpu0: false },
    '1080p 60': { priority: 'normal', cpuMode: 'system', cpuSetIds: [], excludeCpu0: false },
    '900p 120': { priority: 'high', cpuMode: 'all', cpuSetIds: [], excludeCpu0: false },
    '900p 60': { priority: 'normal', cpuMode: 'system', cpuSetIds: [], excludeCpu0: false },
    '720p 60': { priority: 'normal', cpuMode: 'system', cpuSetIds: [], excludeCpu0: false },
    '540p 60': { priority: 'normal', cpuMode: 'system', cpuSetIds: [], excludeCpu0: false },
    '540p 25': { priority: 'idle', cpuMode: 'efficiency', cpuSetIds: [], excludeCpu0: false }
  }
};
const savedProcessPolicies = [];

const fpsStatus = {
  ok: true,
  compatible: true,
  writable: true,
  gameRunning: false,
  state: 'conditional-180',
  stateLabel: '120 → 180 FPS',
  target: 180,
  platformId: 'fever',
  platformLabel: '发烧平台包体',
  gameVersion: '20260724',
  compatibilityMode: 'known-profile',
  compatibilityLabel: '已验证档案',
  profileId: 'fever-BCACC8B1CFD4C4DB',
  knownProfile: true,
  packagePath: 'E:\\FeverGames\\mrzh\\Documents\\script.py314.lc.npk',
  packageHash: 'UI-SMOKE-PACKAGE-HASH',
  normalizedHash: 'UI-SMOKE-NORMALIZED-HASH',
  slotHash: 'UI-SMOKE-SLOT-HASH',
  rootPackagePath: 'E:\\FeverGames\\mrzh\\script.py314.lc.npk',
  rootPackagePresent: true,
  rootPackageReadOnly: true,
  rootPackageSize: 488582380,
  backupDir: 'E:\\FeverGames\\mrzh\\Documents\\fps_unlock_backups',
  protectedBackupDir: 'C:\\LauncherData\\protected-backups',
  backupCount: 2,
  transactionBackupCount: 1,
  baselineReady: true,
  packageSize: 97122752
};
let lastPresetPayload = null;
let savedPerformanceMode = true;
let historyEnabled = true;
let updateFrequency = 'startup';
let updateSource = 'auto';
const updateState = {
  phase: 'current', updateSource: 'auto',
    currentVersion: '3.1.0',
    latestVersion: '3.1.0',
  progress: 100,
    message: '当前已是最新版本 v3.1.0',
  releaseUrl: 'https://github.com/chincika/lifeafter-graphics-launcher/releases/tag/v2.2.0',
  downloadedPath: '',
  error: '',
  frequency: updateFrequency,
  lastCheckedAt: Date.now(),
  automaticInstallSupported: true
};
const installations = {
  activeRoot: 'D:\\Program Files (x86)\\LifeAfter',
  scan: {
    drives: ['C:\\', 'D:\\', 'E:\\'],
    checkedCount: 24,
    foundCount: 2,
    completedAt: Date.now()
  },
  installations: [
    {
      root: 'D:\\Program Files (x86)\\LifeAfter',
      valid: true,
      platformId: 'netease',
      platformLabel: '老PC包体',
      folderHint: '文件夹 LifeAfter',
      version: '20260724',
      performanceAvailable: true,
      fpsAvailable: true,
      sourceLabel: '手动添加',
      lastUsedAt: Date.now(),
      active: true
    },
    {
      root: 'E:\\FeverGames\\mrzh',
      valid: true,
      platformId: 'fever',
      platformLabel: '发烧平台包体',
      folderHint: '文件夹 mrzh',
      version: '20260724',
      performanceAvailable: true,
      fpsAvailable: true,
      sourceLabel: '自动发现',
      lastUsedAt: 0,
      active: false
    }
  ]
};

let consentAccepted = true;
let smokeNotices = [];
let smokeInstances = [];
let confirmedUpdates = 0;
let postponedUpdates = 0;
let lastNoticeAcknowledgement = null;
const presentedNotices = new Set();
ipcMain.handle('launcher:fps-consent-status', async () => ({ ok: true, data: { accepted: consentAccepted } }));
ipcMain.handle('launcher:fps-consent-accept', async () => { consentAccepted = true; return { ok: true }; });
ipcMain.handle('launcher:get-notices', async (_event, history) => ({ ok: true, messages: smokeNotices.filter(item => history || !presentedNotices.has(item.id)) }));
ipcMain.handle('launcher:get-notice-archive', async () => ({ ok: true, messages: smokeNotices.map(item => ({ ...item, active: item.active !== false })) }));
ipcMain.handle('launcher:set-primary-instance', async (_event, pid) => {
  smokeInstances = smokeInstances.map(item => ({ ...item, isPrimary: item.pid === pid }));
  return { ok: true, data: { capturedAt: Date.now(), instances: smokeInstances } };
});
ipcMain.on('launcher:notice-presented', (_event, item) => presentedNotices.add(item.id));
ipcMain.handle('launcher:ack-notice', async (_event, payload) => { lastNoticeAcknowledgement = payload; return { ok: true }; });
ipcMain.handle('launcher:init', async () => ({
  ok: true,
  root: 'D:\\LifeAfter',
  summary: '当前档位：2K 120',
  instances: { capturedAt: Date.now(), instances: [] },
  fpsTargetPreference: 180,
  performanceMode: true,
  launchMode: {
    standardAvailable: true,
    performanceAvailable: true,
    performanceRoute: 'Documents\\bin\\x64-3\\lifeafter.exe'
  },
  fpsStatus,
  installations,
  historyEnabled,
  update: updateState,
  processScheduling
}));
ipcMain.handle('launcher:choose-root', async () => ({ ok: false, canceled: true }));
ipcMain.handle('launcher:scan-roots', async () => ({ ok: true, data: installations }));
ipcMain.handle('launcher:switch-root', async () => ({ ok: false, error: 'UI smoke only' }));
ipcMain.handle('launcher:remove-root', async () => ({ ok: true, data: installations }));
ipcMain.handle('launcher:set-history-enabled', async (_event, enabled) => {
  historyEnabled = enabled === true;
  return { ok: true, value: historyEnabled };
});
ipcMain.handle('launcher:get-update-state', async () => ({
  ok: true,
  data: { ...updateState, frequency: updateFrequency, updateSource }
}));
ipcMain.handle('launcher:set-update-frequency', async (_event, frequency) => {
  updateFrequency = frequency;
  return { ok: true, data: { ...updateState, frequency: updateFrequency, updateSource } };
});
ipcMain.handle('launcher:personal-media', () => ({ ok: true, data: { gameRunning: false } }));
ipcMain.handle('launcher:hotfix-details', () => ({ checkedAt: Date.now(), items: [] }));
ipcMain.handle('launcher:hotfix-notices', () => []);
ipcMain.handle('launcher:detect-download', () => ({ ...updateState, updateSource, frequency: updateFrequency,
  downloadRoute: { source: 'cnb', detail: '中国大陆 · GitHub 直连 · CNB 不可用时尝试 Gitee' } }));
ipcMain.handle('launcher:set-cnb-threads', (_event, count) => {
  updateState.cnbThreads = count;
  return { ok: true, data: { ...updateState, updateSource, frequency: updateFrequency } };
});
ipcMain.handle('launcher:set-update-source', async (_event, source) => {
  updateSource = source;
  return { ok: true, data: { ...updateState, frequency: updateFrequency, updateSource } };
});
ipcMain.handle('launcher:check-for-updates', async () => ({
  ok: true,
  updateAvailable: false,
  data: { ...updateState, frequency: updateFrequency }
}));
ipcMain.handle('launcher:confirm-installed-update', async () => {
  confirmedUpdates += 1;
  return { ok: true, scheduled: true, data: { ...updateState, installKind: 'installed', awaitingConsent: false } };
});
ipcMain.handle('launcher:postpone-installed-update', async () => {
  postponedUpdates += 1;
  return { ok: true, data: { ...updateState, installKind: 'installed', awaitingConsent: true, updatePostponed: true, updatePromptSerial: 1 } };
});
ipcMain.handle('launcher:get-history', async (_event, range) => ({
  ok: true,
  data: {
    range,
    totalDurationMs: (35 * 60 + 42) * 60 * 1000,
    launchCount: 2,
    averageDurationMs: (17 * 60 + 51) * 60 * 1000,
    mostUsedAccount: '白月光',
    mostUsedShare: 0.95,
    durationDeltaMs: (29 * 60 + 15) * 60 * 1000,
    launchDelta: 1,
    accounts: [
      { account: '白月光', durationMs: (34 * 60 + 10) * 60 * 1000, launches: 2 }
    ],
    recent: [
      { account: '白月光', startedAt: Date.now() - 90 * 60 * 1000, endedAt: Date.now(), durationMs: 90 * 60 * 1000 }
    ]
  }
}));
ipcMain.handle('launcher:apply-preset', async (_event, payload) => {
  lastPresetPayload = payload;
  return { ok: true, text: payload.preset === '超极致画质' ? '帧率已回退至 120 FPS' : '启动模式：性能优先' };
});
ipcMain.handle('launcher:set-performance-mode', async (_event, enabled) => {
  savedPerformanceMode = enabled === true;
  return { ok: true, value: savedPerformanceMode };
});
ipcMain.handle('launcher:get-process-scheduling', async () => ({
  ok: true,
  data: processScheduling
}));
ipcMain.handle('launcher:save-process-policy', async (_event, payload) => {
  processScheduling.policies[payload.preset] = payload.policy;
  savedProcessPolicies.push(JSON.parse(JSON.stringify(payload)));
  return { ok: true, preset: payload.preset, policy: payload.policy };
});
ipcMain.handle('launcher:get-instances', async () => ({
  ok: true,
  data: { capturedAt: Date.now(), instances: [] }
}));
ipcMain.handle('launcher:get-fps-status', async () => ({ ok: true, data: fpsStatus }));
const nativeStatus = {
  ok: true, state: 'official', gameRunning: false, message: '当前为原始包体。',
  backupDirectory: 'E:\\FeverGames\\mrzh\\帧率解锁备份\\游戏内档位'
};
ipcMain.handle('launcher:get-native-fps-status', async () => ({ ok: true, data: { ...nativeStatus } }));
ipcMain.handle('launcher:apply-native-fps', async () => {
  nativeStatus.state = 'native'; nativeStatus.message = '游戏内四档已启用';
  return { ok: true, data: { ...nativeStatus } };
});
ipcMain.handle('launcher:restore-native-fps', async () => {
  nativeStatus.state = 'official'; nativeStatus.message = '官方帧率已恢复';
  return { ok: true, data: { ...nativeStatus } };
});
let nativeRepairCalls = 0;
ipcMain.handle('launcher:repair-native-fps-startup', async () => {
  nativeRepairCalls += 1;
  return { ok: true, data: { message: '已备份并恢复官方帧率。' } };
});
ipcMain.handle('launcher:open-native-fps-backups', async () => ({ ok: true }));
ipcMain.handle('launcher:save-fps-target', async () => ({ ok: true }));
ipcMain.handle('launcher:apply-fps', async () => {
  throw new Error('UI smoke simulated IPC failure');
});
ipcMain.handle('launcher:clean-fps-backups', async () => {
  fpsStatus.transactionBackupCount = 0;
  fpsStatus.backupCount = 1;
  return {
    ok: true,
    text: '已清理 1 份事务备份；官方初始还原点已永久保留。'
  };
});
ipcMain.handle('launcher:open-fps-backups', async () => ({ ok: true }));
ipcMain.handle('launcher:open-fps-protected-backups', async () => ({ ok: true }));

app.whenReady().then(async () => {
  const win = new BrowserWindow({
    width: 1920,
    height: 1230,
    show: false,
    webPreferences: {
      preload: path.join(__dirname, 'preload.js'),
      contextIsolation: true,
      nodeIntegration: false,
      offscreen: true,
      backgroundThrottling: false
    }
  });

  await win.loadFile(path.join(__dirname, 'renderer', 'index.html'));
  const deadline = Date.now() + 30000;
  while (Date.now() < deadline) {
    const ready = await win.webContents.executeJavaScript(
      "document.querySelector('#fpsCurrentState')?.textContent === '120 → 180 FPS'"
    );
    if (ready) break;
    await new Promise(resolve => setTimeout(resolve, 100));
  }

  await win.webContents.executeJavaScript(
    "document.querySelectorAll('.view').forEach(view => { view.style.animation = 'none'; })"
  );
  win.setPosition(-32000, -32000);
  win.showInactive();
  win.webContents.invalidate();
  await new Promise(resolve => setTimeout(resolve, 500));
  const performanceImage = await win.webContents.capturePage();
  fs.writeFileSync(performanceOutput, performanceImage.toPNG());

  smokeInstances = Array.from({ length: 5 }, (_, index) => ({
    pid: 1001 + index, name: `测试账号${index + 1}`, isPrimary: index === 0,
    width: index === 0 ? 2560 : 960, height: index === 0 ? 1440 : 540,
    cpuPercent: 5 + index, workingSetBytes: 2 * 1024 ** 3, runningSeconds: 3600 - index * 60
  }));
  smokeNotices = Array.from({ length: 9 }, (_, index) => ({ id: `sample-${index}`, version: '1', digest: `sample-${index}`, type: 'notice',
    title: `示例公告 ${index + 1}`, body: '仅用于界面验证', expiresAt: '2099-01-01T00:00:00Z' }));
  win.setSize(1280, 820);
  await win.webContents.executeJavaScript(`renderInstances(${JSON.stringify({ capturedAt: Date.now(), instances: smokeInstances })}); updatePreset('超极致画质')`);
  await win.webContents.executeJavaScript('refreshNoticeLists()');
  await new Promise(resolve => setTimeout(resolve, 250));
  const homeVisual = await win.webContents.executeJavaScript(`(() => {
    const rect = selector => document.querySelector(selector).getBoundingClientRect();
    return { primary: document.querySelector('#instanceList').textContent,
      count: document.querySelectorAll('#instanceList .instance-card').length,
      presetBottom: rect('.preset-card').bottom, instanceTop: rect('.monitor-card').top,
      pathRight: rect('#chooseRootButton').right, noticeLeft: rect('.home-notices').left,
      noticeCount: document.querySelectorAll('#homeNoticeList .notice-row').length,
      firstPreset: document.querySelector('.quality-tabs button').dataset.preset,
      planOnHome: Boolean(document.querySelector('#launchView #plansCard')) };
  })()`);
  if (homeVisual.count !== 1 || !homeVisual.primary.includes('测试账号1') || homeVisual.primary.includes('测试账号2') ||
      homeVisual.instanceTop < homeVisual.presetBottom || homeVisual.pathRight > homeVisual.noticeLeft ||
      homeVisual.firstPreset !== '超极致画质' || homeVisual.planOnHome || homeVisual.noticeCount !== 9) {
    throw Error(`Installed home layout mismatch: ${JSON.stringify(homeVisual)}`);
  }
  const homeScroll = await win.webContents.executeJavaScript(`(() => {
    const list = document.querySelector('#homeNoticeList'), main = document.querySelector('.main');
    const left = document.querySelector('.left-stack').getBoundingClientRect(), right = document.querySelector('.home-notices').getBoundingClientRect();
    const before = main.scrollTop; list.scrollTop = list.scrollHeight;
    const result = list.scrollHeight > list.clientHeight && list.scrollTop > 0 && main.scrollTop === before && Math.abs(left.bottom - right.bottom) < 2;
    list.scrollTop = 0; return result;
  })()`);
  if (!homeScroll) throw Error('Home notice list did not scroll independently or align with the left column');
  const homeOutput = path.resolve(process.env.LAUNCHER_INSTALLED_HOME_SCREENSHOT || path.join(__dirname, 'ui-smoke-installed-home.png'));
  fs.writeFileSync(homeOutput, (await win.webContents.capturePage()).toPNG());
  const offered = { ...updateState, installKind: 'installed', phase: 'available', latestVersion: '3.2.0',
    awaitingConsent: true, updatePromptSerial: 1, releaseNotes: '测试更新说明' };
  await win.webContents.executeJavaScript(`renderUpdateState(${JSON.stringify(offered)})`);
  if (!await win.webContents.executeJavaScript("!document.querySelector('#updatePromptModal').hidden") || confirmedUpdates) throw Error('Update prompt did not wait for consent');
  if (process.env.LAUNCHER_UPDATE_PROMPT_SCREENSHOT) {
    await new Promise(resolve => setTimeout(resolve, 150));
    fs.writeFileSync(path.resolve(process.env.LAUNCHER_UPDATE_PROMPT_SCREENSHOT), (await win.webContents.capturePage()).toPNG());
  }
  await win.webContents.executeJavaScript("document.querySelector('#postponeUpdate').click()");
  if (!await win.webContents.executeJavaScript("!document.querySelector('#updateDeclinedModal').hidden && document.querySelector('#updateDeclinedModal').textContent.includes('部分功能')") || confirmedUpdates) throw Error('Postponing did not show the warning');
  if (process.env.LAUNCHER_UPDATE_DECLINED_SCREENSHOT) {
    await new Promise(resolve => setTimeout(resolve, 150));
    fs.writeFileSync(path.resolve(process.env.LAUNCHER_UPDATE_DECLINED_SCREENSHOT), (await win.webContents.capturePage()).toPNG());
  }
  await win.webContents.executeJavaScript("document.querySelector('#acknowledgePostpone').click()");
  await new Promise(resolve => setTimeout(resolve, 100));
  if (postponedUpdates !== 1 || confirmedUpdates !== 0 || !await win.webContents.executeJavaScript("document.querySelector('#updateDeclinedModal').hidden")) throw Error('Postponed update was not recorded correctly');
  await win.webContents.executeJavaScript(`renderUpdateState(${JSON.stringify({ ...offered, updatePromptSerial: 2 })})`);
  await win.webContents.executeJavaScript("document.querySelector('#confirmUpdate').click()");
  await new Promise(resolve => setTimeout(resolve, 100));
  if (confirmedUpdates !== 1) throw Error('Confirming did not start the update');
  await win.webContents.executeJavaScript(`renderUpdateState(${JSON.stringify(updateState)})`);
  if (process.env.LAUNCHER_GLASS_COMPARE_DIR) {
    for (const [label, blur, alpha] of [['clear', '8px', '.25'], ['soft', '12px', '.28']]) {
      await win.webContents.executeJavaScript(`document.documentElement.style.setProperty('--glass-blur', '${blur}'); document.documentElement.style.setProperty('--color-glass-panel', 'rgb(233 244 253 / ${alpha})')`);
      await new Promise(resolve => setTimeout(resolve, 200));
      fs.writeFileSync(path.join(process.env.LAUNCHER_GLASS_COMPARE_DIR, `${label}.png`), (await win.webContents.capturePage()).toPNG());
    }
    await win.webContents.executeJavaScript("document.documentElement.style.removeProperty('--glass-blur'); document.documentElement.style.removeProperty('--color-glass-panel')");
  }
  await win.webContents.executeJavaScript("document.querySelector('#viewAllInstances').click()");
  win.hide();
  win.showInactive();
  win.webContents.invalidate();
  await new Promise(resolve => setTimeout(resolve, 500));
  const instanceVisual = await win.webContents.executeJavaScript(`(() => ({
    visible: !document.querySelector('#instancesModal').hidden,
    count: document.querySelectorAll('#allInstancesList .all-instance').length,
    primaryCount: document.querySelectorAll('#allInstancesList .all-instance.primary').length,
    primaryNameFits: (() => { const e = document.querySelector('.all-instance.primary .all-instance-name b'); return e && e.scrollWidth <= e.clientWidth; })(),
    primaryLabelSingleLine: (() => { const e = document.querySelector('.all-instance.primary .primary-label'); return e && e.getBoundingClientRect().height < 30; })(),
    listFits: (() => { const e = document.querySelector('#allInstancesList'); return e.scrollWidth <= e.clientWidth; })(),
    display: getComputedStyle(document.querySelector('#instancesModal')).display,
    dialogWidth: document.querySelector('.instances-dialog').getBoundingClientRect().width,
    centerHit: document.elementFromPoint(innerWidth / 2, innerHeight / 2)?.closest('#instancesModal')?.id || '',
    ancestors: (() => { const a=[]; let p=document.querySelector('#instancesModal').parentElement; while(p) { a.push([p.id,p.hidden,getComputedStyle(p).display]); p=p.parentElement; } return a; })(),
    dialogBottom: document.querySelector('.instances-dialog').getBoundingClientRect().bottom,
    height: innerHeight
  }))()`);
  if (!instanceVisual.visible || instanceVisual.display === 'none' || instanceVisual.centerHit !== 'instancesModal' || instanceVisual.dialogWidth < 100 || instanceVisual.count !== 5 || instanceVisual.primaryCount !== 1 || !instanceVisual.primaryNameFits || !instanceVisual.primaryLabelSingleLine || !instanceVisual.listFits || instanceVisual.dialogBottom > instanceVisual.height) {
    throw Error(`Instance dialog mismatch: ${JSON.stringify(instanceVisual)}`);
  }
  const instanceOutput = path.resolve(process.env.LAUNCHER_INSTANCES_UI_SCREENSHOT || path.join(__dirname, 'ui-smoke-instances.png'));
  const instancePng = (await win.webContents.capturePage()).toPNG();
  if (instancePng.equals(fs.readFileSync(homeOutput))) throw Error('Instance dialog was not painted in the screenshot');
  fs.writeFileSync(instanceOutput, instancePng);
  win.setSize(1120, 720);
  await new Promise(resolve => setTimeout(resolve, 200));
  const compactDialog = await win.webContents.executeJavaScript(`(() => {
    const list = document.querySelector('#allInstancesList');
    const dialog = document.querySelector('.instances-dialog').getBoundingClientRect();
    return list.scrollWidth <= list.clientWidth && dialog.top >= 0 && dialog.bottom <= innerHeight;
  })()`);
  if (!compactDialog) throw Error('Instance dialog overflows at the minimum window size');
  win.setSize(1280, 820);
  await new Promise(resolve => setTimeout(resolve, 200));
  await win.webContents.executeJavaScript("document.querySelector('[data-primary-pid=\"1002\"]').click()");
  await new Promise(resolve => setTimeout(resolve, 100));
  const primaryChanged = await win.webContents.executeJavaScript("document.querySelector('#instanceList').textContent.includes('测试账号2')");
  if (!primaryChanged) throw Error('Selecting the main instance did not update the home view');
  await win.webContents.executeJavaScript("document.querySelector('#closeInstances').click(); switchView('multi')");
  const multiVisible = await win.webContents.executeJavaScript("document.querySelector('#multiView').classList.contains('active') && document.querySelector('#multiView').contains(document.querySelector('#plansCard'))");
  if (!multiVisible) throw Error('Multi-launch controls are not in their own view');
  smokeNotices = [...smokeNotices, ...smokeNotices.map(n => ({...n, id:n.id + '-more'}))];
  await win.webContents.executeJavaScript("switchView('messages')");
  const messagesVisible = await win.webContents.executeJavaScript("document.querySelector('#messagesView').classList.contains('active') && document.querySelector('#messagesView').contains(document.querySelector('#updatePanel'))");
  if (!messagesVisible) throw Error('Update panel is not in the messages view');
  await win.webContents.executeJavaScript("document.querySelector('#releaseNotes').textContent = '很长的版本说明。'.repeat(600)");
  for (const [width, height] of [[1280,820],[1920,1080],[1120,720]]) {
  win.setSize(width,height);
  await new Promise(resolve => setTimeout(resolve, 200));
  await win.webContents.executeJavaScript("document.querySelector('#updateSource').showPicker()", true);
  await new Promise(resolve => setTimeout(resolve, 150));
  const anchored = await win.webContents.executeJavaScript(`(() => {
    const select = document.querySelector('#updateSource');
    const field = select.getBoundingClientRect();
    const first = select.options[0].getBoundingClientRect();
    const last = select.options[select.options.length - 1].getBoundingClientRect();
    return select.matches(':open') && first.width > 0 && Math.abs(first.right - field.right) <= 10 &&
      Math.min(Math.abs(first.top - field.bottom), Math.abs(field.top - last.bottom)) <= 15;
  })()`);
  if (!anchored) throw Error('Download menu detached from selector at ' + width);
  win.webContents.sendInputEvent({ type: 'keyDown', keyCode: 'Escape' });
  win.webContents.sendInputEvent({ type: 'keyUp', keyCode: 'Escape' });
  await new Promise(resolve => setTimeout(resolve, 100));
  const messagesScroll = await win.webContents.executeJavaScript(`(() => {
    const left = document.querySelector('#releaseNotes'), right = document.querySelector('#noticeArchiveList');
    const a = document.querySelector('.messages-updates').getBoundingClientRect(), b = document.querySelector('.messages-archive').getBoundingClientRect();
    left.scrollTop = left.scrollHeight; const leftOnly = left.scrollTop > 0 && right.scrollTop === 0;
    left.scrollTop = 0; right.scrollTop = right.scrollHeight; const rightOnly = right.scrollTop > 0 && left.scrollTop === 0;
    right.scrollTop = 0; return {leftOnly,rightOnly,lh:left.clientHeight,ls:left.scrollHeight,rh:right.clientHeight,rs:right.scrollHeight,aligned:Math.abs(a.bottom - b.bottom) < 2 && Math.abs(a.top - b.top) < 2};
  })()`);
  if (!messagesScroll.leftOnly || !messagesScroll.rightOnly || messagesScroll.lh < 60 || !messagesScroll.aligned) throw Error('Message panels did not scroll independently at equal height ' + width + JSON.stringify(messagesScroll));
  if (process.env.LAUNCHER_SOURCE_COMPACT_SCREENSHOT) {
    fs.writeFileSync(path.join(path.dirname(process.env.LAUNCHER_SOURCE_COMPACT_SCREENSHOT), 'notes-'+width+'.png'), (await win.webContents.capturePage()).toPNG());
  }
  }
  win.setSize(1120, 720);
  await new Promise(resolve => setTimeout(resolve, 200));
  const updateSourceLayout = await win.webContents.executeJavaScript(`(() => {
    const input = document.querySelector('#updateSource'), frequency = document.querySelector('#updateFrequency');
    const parent = document.querySelector('#updatePanel');
    const r = input.getBoundingClientRect(), p = parent.getBoundingClientRect();
    const controls = [frequency, input, document.querySelector('#checkForUpdates')];
    const rectangles = controls.map(element => element.getBoundingClientRect());
    const aligned = rectangles.every(a => rectangles.every(b => Math.abs(a.top - b.top) > 10 || Math.abs(a.bottom - b.bottom) <= 2));
    const compactRows = Math.abs(rectangles[0].top - rectangles[1].top) <= 2 &&
      rectangles[2].bottom <= rectangles[0].top;
    const canvas = document.createElement('canvas'), context = canvas.getContext('2d');
    context.font = getComputedStyle(input).font;
    const selectedTextFits = context.measureText(input.selectedOptions[0].firstElementChild.firstChild.textContent).width + 40 <= input.clientWidth;
    return { label: input.closest('label').textContent.includes('下载源'), value: input.value,
      options: [...input.options].map(option => option.value), fits: r.left >= p.left && r.right <= p.right && r.width >= 100,
      scrollFits: parent.scrollWidth <= parent.clientWidth + 1, aligned, compactRows, selectedTextFits };
  })()`);
  if (!updateSourceLayout.label || updateSourceLayout.value !== 'auto' || !updateSourceLayout.fits || !updateSourceLayout.scrollFits ||
      !updateSourceLayout.aligned || !updateSourceLayout.compactRows || !updateSourceLayout.selectedTextFits ||
      updateSourceLayout.options.join(',') !== 'auto,cnb,github,gitee') throw Error(`Update source control mismatch: ${JSON.stringify(updateSourceLayout)}`);
  if (process.env.LAUNCHER_SOURCE_COMPACT_SCREENSHOT) {
    win.webContents.invalidate(); await new Promise(resolve => setTimeout(resolve, 100));
    fs.writeFileSync(path.resolve(process.env.LAUNCHER_SOURCE_COMPACT_SCREENSHOT), (await win.webContents.capturePage()).toPNG());
  }
  await win.webContents.executeJavaScript("document.querySelector('#updateSource').value = 'cnb'; document.querySelector('#updateSource').dispatchEvent(new Event('change', {bubbles:true}))");
  await new Promise(resolve => setTimeout(resolve, 100));
  if (updateSource !== 'cnb' || !await win.webContents.executeJavaScript("document.querySelector('#routeName').textContent.includes('已指定 CNB')")) throw Error('CNB selection failed');
  await win.webContents.executeJavaScript("document.querySelector('#updateSource').value = 'gitee'; document.querySelector('#updateSource').dispatchEvent(new Event('change', {bubbles: true}))");
  await new Promise(resolve => setTimeout(resolve, 100));
  if (updateSource !== 'gitee' || !await win.webContents.executeJavaScript("document.querySelector('#updateSource').value === 'gitee'")) throw Error('Update source selection did not persist');
  await win.webContents.executeJavaScript("document.querySelector('#updateSource').value = 'auto'; document.querySelector('#updateSource').dispatchEvent(new Event('change', {bubbles: true}))");
  await new Promise(resolve => setTimeout(resolve, 100));
  win.setSize(1280, 820);
  await new Promise(resolve => setTimeout(resolve, 150));
  win.webContents.invalidate();
  await new Promise(resolve => setTimeout(resolve, 250));
  fs.writeFileSync(path.resolve(process.env.LAUNCHER_MESSAGES_UI_SCREENSHOT || path.join(__dirname, 'ui-smoke-messages.png')), (await win.webContents.capturePage()).toPNG());

  await win.webContents.executeJavaScript("document.querySelector('[data-threads=\\\"16\\\"]').click()");
  await new Promise(resolve => setTimeout(resolve, 100));
  if (updateState.cnbThreads !== 16) throw Error('CNB thread control failed');
  const checkSpeed = async (width,height) => {
    win.setSize(width,height);
    await new Promise(resolve => setTimeout(resolve, 200));
    const fits = await win.webContents.executeJavaScript(`(() => {
      renderUpdateState({...updateState, currentVersion:'4.0.0', updateSource:'auto', phase:'downloading',
        activeSource:'cnb', bytesPerSecond:42402956, progress:67, message:'正在下载 · CNB · 8 线程 · 67%',
        downloadRoute:{source:'cnb',detail:'中国大陆 · GitHub 直连 · CNB 不可用时尝试 Gitee'}});
      const speed = document.querySelector('#downloadSpeed');
      const track = document.querySelector('.update-progress').getBoundingClientRect();
      const panel = document.querySelector('#updatePanel');
      return speed.textContent === '40.44 MiB/s' && track.width > 64 && track.right < speed.getBoundingClientRect().left &&
        panel.scrollWidth <= panel.clientWidth + 1 && formatDownloadSpeed(2048) === '2.0 KiB/s' && formatDownloadSpeed(0) === '0 B/s';
    })()`);
    if (!fits) throw Error('Download speed layout mismatch at ' + width);
    if (process.env.LAUNCHER_SOURCE_COMPACT_SCREENSHOT) {
      await new Promise(resolve => setTimeout(resolve, 150));
      const img = await win.webContents.capturePage();
      fs.writeFileSync(path.join(path.dirname(process.env.LAUNCHER_SOURCE_COMPACT_SCREENSHOT),'speed-'+width+'.png'), img.toPNG());
    }
  };
  await checkSpeed(1120,720);
  await checkSpeed(1280,820);
  await checkSpeed(1920,1080);
  await win.webContents.executeJavaScript('renderUpdateState({...updateState,phase:"current",progress:100})');
  if (!await win.webContents.executeJavaScript("document.querySelector('.download-reading').hidden && !document.querySelector('#downloadSpeed').textContent")) throw Error('Download speed did not clear');
  win.webContents.send('launcher:hotfix-progress', [{ key: 20, profile: 'components', sequence: 1,
    items: [{ id: 'backend' }], index: 0, phase: 'download', total: 1000, bytes: 245, bytesPerSecond: 512000 }]);
  await new Promise(resolve => setTimeout(resolve, 160));
  if (!await win.webContents.executeJavaScript("!document.querySelector('#hfModal').hidden && document.querySelector('#hfPercent').textContent === '500.0 KiB/s · 24%'")) throw Error('Hotfix speed not visible');
  win.webContents.send('launcher:hotfix-progress', []);
  await new Promise(resolve => setTimeout(resolve, 100));
  // Exercise the real archive-row click paths with the maximum supported body
  // length. Both expired and active notices must be readable in a compact window.
  const noticeTail = '\n公告末尾 END-TAIL';
  const longBody = ('第一段保留换行。\n' + 'https://example.invalid/' + 'a'.repeat(300) + '\n' +
    '这是一条用于检查滚动和完整显示的公告。'.repeat(800)).slice(0, 12000 - noticeTail.length) + noticeTail;
  const longNotice = {
    id: 'long-archived', version: '1', digest: 'long-archived', type: 'notice', active: false,
    title: '长标题'.repeat(40), body: longBody,
    expiresAt: '2026-01-01T00:00:00Z'
  };
  if (longNotice.title.length !== 120 || longNotice.body.length !== 12000) throw Error('Notice boundary fixture is incorrect');
  smokeNotices = [longNotice, { ...longNotice, id: 'long-active', digest: 'long-active', active: true },
    { ...longNotice, id: 'long-disclaimer', digest: 'long-disclaimer', active: true, type: 'disclaimer' },
    { ...longNotice, id: 'short-archived', digest: 'short-archived', title: '短公告', body: '完整的短公告正文。' }];
  await win.webContents.executeJavaScript('refreshNoticeLists()');
  win.setSize(1120, 720);
  await new Promise(resolve => setTimeout(resolve, 200));
  const inspectNotice = async modalId => win.webContents.executeJavaScript(`(() => {
    const modal = document.getElementById(${JSON.stringify(modalId)});
    const dialog = modal.querySelector('.dialog');
    const content = modal.querySelector('.notice-dialog-content');
    const title = content?.querySelector('h3');
    const body = content?.querySelector('.rt-body');
    const button = modal.querySelector('.modal-actions button');
    const rect = element => element?.getBoundingClientRect().toJSON();
    return { visible: !modal.hidden, dialog: rect(dialog), content: rect(content), title: rect(title), button: rect(button),
      viewport: { width: innerWidth, height: innerHeight }, scrollTop: content?.scrollTop,
      clientHeight: content?.clientHeight, scrollHeight: content?.scrollHeight,
      clientWidth: content?.clientWidth, scrollWidth: content?.scrollWidth,
      contentTabIndex: content?.tabIndex, bodyText: body?.textContent };
  })()`);
  const checkNoticeStart = (state, expectedBody, label) => {
    if (!state.visible || !state.content || state.dialog.top < 0 || state.dialog.bottom > state.viewport.height ||
        state.dialog.left < 0 || state.dialog.right > state.viewport.width || state.title.top < state.content.top ||
        state.button.bottom > state.dialog.bottom || state.scrollTop !== 0 || state.contentTabIndex !== 0 ||
        state.bodyText !== expectedBody || state.scrollWidth > state.clientWidth + 1) {
      throw Error(`${label} notice cannot be read from the beginning: ${JSON.stringify({ ...state, bodyText: state.bodyText?.slice(0, 50) })}`);
    }
  };
  for (const [id, modalId] of [['long-archived', 'archiveNoticeModal'], ['long-active', 'noticeModal']]) {
    await win.webContents.executeJavaScript(`document.querySelector('#noticeArchiveList [data-notice-key="${id}:1:${id}"]').focus(); document.querySelector('#noticeArchiveList [data-notice-key="${id}:1:${id}"]').click()`);
    await new Promise(resolve => setTimeout(resolve, 150));
    const start = await inspectNotice(modalId);
    checkNoticeStart(start, longNotice.body, id);
    if (start.scrollHeight <= start.clientHeight) throw Error(`${id} did not expose its long text for scrolling`);
    win.webContents.sendInputEvent({ type: 'keyDown', keyCode: 'Tab' });
    win.webContents.sendInputEvent({ type: 'keyUp', keyCode: 'Tab' });
    await new Promise(resolve => setTimeout(resolve, 100));
    const activeAfterTab = await win.webContents.executeJavaScript(`({ isContent: document.activeElement === document.querySelector('#${modalId} .notice-dialog-content'), tag: document.activeElement?.outerHTML.slice(0, 180) })`);
    if (!activeAfterTab.isContent) {
      throw Error(`${id} notice content is not reachable by keyboard: ${JSON.stringify(activeAfterTab)}`);
    }
    win.webContents.sendInputEvent({ type: 'keyDown', keyCode: 'PageDown' });
    win.webContents.sendInputEvent({ type: 'keyUp', keyCode: 'PageDown' });
    await new Promise(resolve => setTimeout(resolve, 300));
    if ((await inspectNotice(modalId)).scrollTop <= 0) throw Error(`${id} notice did not scroll by keyboard`);
    const scrolled = await win.webContents.executeJavaScript(`(() => {
      const content = document.querySelector('#${modalId} .notice-dialog-content');
      content.scrollTop = content.scrollHeight;
      const p = content.querySelector('.rt-body'), range = document.createRange();
      range.setStart(p.lastChild, p.lastChild.length - 8); range.setEnd(p.lastChild, p.lastChild.length);
      const tail = range.getBoundingClientRect(), box = content.getBoundingClientRect();
      return { top: content.scrollTop, tailVisible: tail.top >= box.top && tail.bottom <= box.bottom + 1 };
    })()`);
    if (scrolled.top <= 0 || !scrolled.tailVisible) throw Error(`${id} notice tail is inaccessible: ${JSON.stringify(scrolled)}`);
    if (process.env.LAUNCHER_NOTICE_UI_SCREENSHOT && id === 'long-archived') {
      await win.webContents.executeJavaScript(`document.querySelector('#${modalId} .notice-dialog-content').scrollTop = 0`);
      win.webContents.invalidate(); await new Promise(resolve => setTimeout(resolve, 100));
      fs.writeFileSync(path.resolve(process.env.LAUNCHER_NOTICE_UI_SCREENSHOT), (await win.webContents.capturePage()).toPNG());
      await win.webContents.executeJavaScript(`document.querySelector('#${modalId} .notice-dialog-content').scrollTop = document.querySelector('#${modalId} .notice-dialog-content').scrollHeight`);
    }
    if (id === 'long-archived') {
      win.webContents.sendInputEvent({ type: 'keyDown', keyCode: 'Escape' });
      win.webContents.sendInputEvent({ type: 'keyUp', keyCode: 'Escape' });
    } else {
      await win.webContents.executeJavaScript("document.querySelector('#noticeLater').click()");
    }
    await new Promise(resolve => setTimeout(resolve, 100));
    if (!await win.webContents.executeJavaScript(`document.querySelector('#${modalId}').hidden && document.activeElement?.dataset.noticeKey === '${id}:1:${id}'`)) {
      throw Error(`${id} notice did not close or restore focus`);
    }
  }
  await win.webContents.executeJavaScript(`document.querySelector('#noticeArchiveList [data-notice-key="long-disclaimer:1:long-disclaimer"]').click()`);
  await new Promise(resolve => setTimeout(resolve, 150));
  checkNoticeStart(await inspectNotice('noticeModal'), longNotice.body, 'disclaimer');
  const consentBefore = await win.webContents.executeJavaScript(`(() => {
    const modal = document.querySelector('#noticeModal'), agreement = document.querySelector('#noticeAgreement').getBoundingClientRect();
    return { disabled: document.querySelector('#noticeConfirm').disabled, agreementTop: agreement.top,
      agreementBottom: agreement.bottom, dialog: modal.querySelector('.dialog').getBoundingClientRect().toJSON() };
  })()`);
  if (!consentBefore.disabled || consentBefore.agreementTop < consentBefore.dialog.top || consentBefore.agreementBottom > consentBefore.dialog.bottom) {
    throw Error(`Disclaimer agreement is unavailable: ${JSON.stringify(consentBefore)}`);
  }
  await win.webContents.executeJavaScript("document.querySelector('#noticeCheck').click(); document.querySelector('#noticeConfirm').click()");
  await new Promise(resolve => setTimeout(resolve, 150));
  if (!lastNoticeAcknowledgement?.agreed || lastNoticeAcknowledgement.id !== 'long-disclaimer' ||
      !await win.webContents.executeJavaScript("document.querySelector('#noticeModal').hidden")) throw Error('Disclaimer agreement did not complete');
  await win.webContents.executeJavaScript("document.querySelector('#themeToggle').click()");
  win.webContents.setZoomFactor(1.25);
  await new Promise(resolve => setTimeout(resolve, 150));
  await win.webContents.executeJavaScript(`document.querySelector('#noticeArchiveList [data-notice-key="long-archived:1:long-archived"]').click()`);
  checkNoticeStart(await inspectNotice('archiveNoticeModal'), longNotice.body, 'dark zoomed reopened');
  if (process.env.LAUNCHER_NOTICE_DARK_SCREENSHOT) {
    win.webContents.invalidate(); await new Promise(resolve => setTimeout(resolve, 100));
    fs.writeFileSync(path.resolve(process.env.LAUNCHER_NOTICE_DARK_SCREENSHOT), (await win.webContents.capturePage()).toPNG());
  }
  await win.webContents.executeJavaScript("document.querySelector('#closeArchiveNotice').click(); document.querySelector('#themeToggle').click()");
  win.webContents.setZoomFactor(1);
  await new Promise(resolve => setTimeout(resolve, 150));
  await win.webContents.executeJavaScript(`document.querySelector('#noticeArchiveList [data-notice-key="short-archived:1:short-archived"]').click()`);
  checkNoticeStart(await inspectNotice('archiveNoticeModal'), '完整的短公告正文。', 'short');
  await win.webContents.executeJavaScript("document.querySelector('#closeArchiveNotice').click()");
  if (process.env.LAUNCHER_NOTICE_DIALOG_ONLY === '1') { process.stdout.write('Notice dialog smoke passed.\n'); app.quit(); return; }
  win.setSize(1280, 820);
  await new Promise(resolve => setTimeout(resolve, 150));
  await win.webContents.executeJavaScript("switchView('launch'); document.querySelector('#themeToggle').click()");
  await new Promise(resolve => setTimeout(resolve, 200));
  const darkTheme = await win.webContents.executeJavaScript("document.documentElement.dataset.theme");
  if (darkTheme !== 'dark') throw Error('Dark theme did not activate');
  fs.writeFileSync(path.resolve(process.env.LAUNCHER_DARK_UI_SCREENSHOT || path.join(__dirname, 'ui-smoke-dark.png')), (await win.webContents.capturePage()).toPNG());
  await win.webContents.executeJavaScript("document.querySelector('#themeToggle').click(); renderInstances({instances:[]})");
  smokeNotices = [];
  presentedNotices.clear();

  win.setSize(1120, 720);
  await new Promise(resolve => setTimeout(resolve, 300));
  const superExtremeVisual = await win.webContents.executeJavaScript(`(async () => {
    document.querySelector('[data-preset="超极致画质"]').click();
    const button = document.querySelector('[data-preset="超极致画质"]');
    const span = button.querySelector('span');
    const buttonRect = button.getBoundingClientRect();
    const textRect = span.getBoundingClientRect();
    const fallbackFps = document.querySelector('#fpsValue').textContent;
    const selected = document.querySelector('#presetSelect').value;
    const mainOption = [...document.querySelector('#mainPreset').options].some(option => option.value === '超极致画质');
    await applyPreset('超极致画质', false, document.querySelector('#applyButton'));
    const activity = document.querySelector('#activityMessage').textContent;
    renderNativeFpsStatus({ ok: true, state: 'native', gameRunning: false, updatePending: false, message: '测试' });
    const nativeFps = document.querySelector('#fpsValue').textContent;
    return { selected, mainOption, fallbackFps, nativeFps, activity, active: button.classList.contains('active'),
      textFits: textRect.left >= buttonRect.left && textRect.right <= buttonRect.right && textRect.bottom <= buttonRect.bottom };
  })()`);
  if (superExtremeVisual.selected !== '超极致画质' || !superExtremeVisual.mainOption || !superExtremeVisual.active ||
      !superExtremeVisual.textFits || !superExtremeVisual.fallbackFps.includes('120 FPS') ||
      !superExtremeVisual.nativeFps.includes('360 FPS') || !superExtremeVisual.activity.includes('回退至 120 FPS') ||
      lastPresetPayload?.preset !== '超极致画质' || lastPresetPayload?.launch !== false) {
    throw new Error(`Super extreme preset UI mismatch: ${JSON.stringify(superExtremeVisual)}`);
  }
  fs.writeFileSync(superExtremeOutput, (await win.webContents.capturePage()).toPNG());
  win.setSize(1920, 1230);
  await win.webContents.executeJavaScript(`renderNativeFpsStatus({ ok: true, state: 'official', gameRunning: false, updatePending: false, message: '当前为原始包体。' }); updatePreset('2K 120');`);
  await new Promise(resolve => setTimeout(resolve, 300));

  const highFrameSchedulingVisual = await win.webContents.executeJavaScript(`(() => {
    updatePreset('2K 120');
    openProcessScheduling();
    return {
      entry: document.querySelector('#schedulingSummary').textContent,
      selectedPriority: document.querySelector('#priorityOptions .active')?.dataset.priority,
      selectedMode: document.querySelector('#cpuModeOptions .active')?.dataset.cpuMode
    };
  })()`);
  if (
    !highFrameSchedulingVisual.entry.includes('全核心') ||
    highFrameSchedulingVisual.selectedPriority !== 'high' ||
    highFrameSchedulingVisual.selectedMode !== 'all'
  ) {
    throw new Error(`High frame scheduling UI mismatch: ${JSON.stringify(highFrameSchedulingVisual)}`);
  }

  const cpu0ExclusionVisual = await win.webContents.executeJavaScript(`(async () => {
    const toggle = document.querySelector('#excludeCpu0');
    const initiallyVisible = !document.querySelector('#cpu0Reservation').hidden;
    toggle.click();
    const deadline = Date.now() + 3000;
    while (Date.now() < deadline && processSchedulingState.policies['2K 120'].excludeCpu0 !== true) {
      await new Promise(resolve => setTimeout(resolve, 25));
    }
    return {
      initiallyVisible,
      checked: toggle.checked,
      summary: document.querySelector('#schedulingSummary').textContent,
      saved: processSchedulingState.policies['2K 120'].excludeCpu0,
      selectedLogicalProcessors: selectedCpuSetIds().size
    };
  })()`);
  if (
    !cpu0ExclusionVisual.initiallyVisible ||
    !cpu0ExclusionVisual.checked ||
    !cpu0ExclusionVisual.summary.includes('CPU0') ||
    !cpu0ExclusionVisual.saved ||
    cpu0ExclusionVisual.selectedLogicalProcessors !== 23
  ) {
    throw new Error(`CPU 0 exclusion UI mismatch: ${JSON.stringify(cpu0ExclusionVisual)}`);
  }

  const customCpu0Visual = await win.webContents.executeJavaScript(`(async () => {
    updatePreset('1080p 60');
    openProcessScheduling();
    document.querySelector('#cpuModeOptions [data-cpu-mode="custom"]').click();
    document.querySelector('#excludeCpu0').click();
    const deadline = Date.now() + 3000;
    while (Date.now() < deadline && processSchedulingState.policies['1080p 60'].excludeCpu0 !== true) {
      await new Promise(resolve => setTimeout(resolve, 25));
    }
    const policy = processSchedulingState.policies['1080p 60'];
    return {
      mode: policy.cpuMode,
      excludeCpu0: policy.excludeCpu0,
      containsCpu0: policy.cpuSetIds.includes(256),
      summary: document.querySelector('#schedulingSummary').textContent
    };
  })()`);
  if (
    customCpu0Visual.mode !== 'custom' ||
    !customCpu0Visual.excludeCpu0 ||
    customCpu0Visual.containsCpu0 ||
    !customCpu0Visual.summary.includes('CPU0')
  ) {
    throw new Error(`Custom CPU 0 exclusion UI mismatch: ${JSON.stringify(customCpu0Visual)}`);
  }

  const schedulingVisual = await win.webContents.executeJavaScript(`(() => {
    updatePreset('540p 25');
    openProcessScheduling();
    const drawer = document.querySelector('#processSchedulingDrawer');
    const entry = document.querySelector('#schedulingSummary');
    return {
      drawerVisible: !drawer.hidden,
      instancesHidden: document.querySelector('#instancesPanel').hidden,
      entry: entry.textContent,
      cpu: document.querySelector('#cpuModel').textContent,
      summary: document.querySelector('#cpuTopologySummary').textContent,
      selectedPriority: document.querySelector('#priorityOptions .active')?.dataset.priority,
      selectedMode: document.querySelector('#cpuModeOptions .active')?.dataset.cpuMode,
      topologyGroups: document.querySelectorAll('.topology-group').length
    };
  })()`);
  if (
    !schedulingVisual.drawerVisible ||
    !schedulingVisual.instancesHidden ||
    !schedulingVisual.entry.includes('低') ||
    schedulingVisual.selectedPriority !== 'idle' ||
    schedulingVisual.selectedMode !== 'efficiency' ||
    schedulingVisual.topologyGroups !== 2
  ) {
    throw new Error(`Process scheduling UI mismatch: ${JSON.stringify(schedulingVisual)}`);
  }

  const systemManagedVisual = await win.webContents.executeJavaScript(`(async () => {
    document.querySelector('#cpuModeOptions [data-cpu-mode="system"]').click();
    const deadline = Date.now() + 3000;
    while (Date.now() < deadline && processSchedulingState.policies['540p 25'].cpuMode !== 'system') {
      await new Promise(resolve => setTimeout(resolve, 25));
    }
    return {
      entry: document.querySelector('#schedulingSummary').textContent,
      selectedMode: document.querySelector('#cpuModeOptions .active')?.dataset.cpuMode,
      savedMode: processSchedulingState.policies['540p 25'].cpuMode
    };
  })()`);
  if (
    !systemManagedVisual.entry.includes('系统管理') ||
    systemManagedVisual.selectedMode !== 'system' ||
    systemManagedVisual.savedMode !== 'system' ||
    savedProcessPolicies.at(-1)?.policy?.cpuMode !== 'system'
  ) {
    throw new Error(`System managed scheduling save mismatch: ${JSON.stringify({
      systemManagedVisual,
      savedProcessPolicies
    })}`);
  }
  const finalCpu0Visual = await win.webContents.executeJavaScript(`(() => {
    updatePreset('2K 120');
    openProcessScheduling();
    return {
      rowVisible: !document.querySelector('#cpu0Reservation').hidden,
      active: document.querySelector('#cpu0Reservation').classList.contains('active'),
      summary: document.querySelector('#schedulingSummary').textContent
    };
  })()`);
  if (!finalCpu0Visual.rowVisible || !finalCpu0Visual.active || !finalCpu0Visual.summary.includes('CPU0')) {
    throw new Error(`Final CPU 0 visual mismatch: ${JSON.stringify(finalCpu0Visual)}`);
  }
  win.hide();
  win.setPosition(-32000, -32000);
  win.showInactive();
  win.webContents.invalidate();
  await new Promise(resolve => setTimeout(resolve, 700));
  const schedulingImage = await win.webContents.capturePage();
  fs.writeFileSync(schedulingOutput, schedulingImage.toPNG());
  await win.webContents.executeJavaScript('closeProcessScheduling()');

  const performance = await win.webContents.executeJavaScript(`(async () => {
    const checkbox = document.querySelector('#performanceMode');
    const button = document.querySelector('#applyLaunchButton');
    const initial = {
      checked: checkbox.checked,
      disabled: checkbox.disabled,
      status: document.querySelector('#performanceModeStatus').textContent
    };
    await applyPreset('2K 120', true, button);
    checkbox.checked = false;
    checkbox.dispatchEvent(new Event('change', { bubbles: true }));
    await new Promise(resolve => setTimeout(resolve, 20));
    return {
      initial,
      finalChecked: checkbox.checked,
      finalStatus: document.querySelector('#performanceModeStatus').textContent
    };
  })()`);
  if (
    !performance.initial.checked ||
    performance.initial.disabled ||
    !performance.initial.status.includes('x64-3') ||
    performance.finalChecked ||
    !lastPresetPayload?.performanceMode ||
    savedPerformanceMode
  ) {
    throw new Error(`Performance mode UI mismatch: ${JSON.stringify({ performance, lastPresetPayload, savedPerformanceMode })}`);
  }

  await win.webContents.executeJavaScript(`(() => {
    document.querySelectorAll('.view').forEach(view => {
      view.style.animation = 'none';
    });
    switchView('legacyFps');
  })()`);
  await new Promise(resolve => setTimeout(resolve, 250));

  const initial = await win.webContents.executeJavaScript(`(() => ({
    applyDisabled: document.querySelector('#applyFpsUnlock').disabled,
    restoreDisabled: document.querySelector('#restoreFpsUnlock').disabled,
    cleanDisabled: document.querySelector('#cleanFpsBackups').disabled
  }))()`);
  if (initial.applyDisabled || initial.restoreDisabled || initial.cleanDisabled) {
    throw new Error(`FPS actions did not start enabled: ${JSON.stringify(initial)}`);
  }

  const recovered = await win.webContents.executeJavaScript(`(async () => {
    const button = document.querySelector('#applyFpsUnlock');
    const operation = applySelectedFpsTarget(button);
    await new Promise(resolve => setTimeout(resolve, 20));
    document.querySelector('#confirmModal [data-result="confirm"]').click();
    await operation;
    return {
      applyDisabled: document.querySelector('#applyFpsUnlock').disabled,
      restoreDisabled: document.querySelector('#restoreFpsUnlock').disabled,
      loading: button.classList.contains('loading'),
      activity: document.querySelector('#activityMessage').textContent,
      modalHidden: document.querySelector('#confirmModal').hidden,
      activeView: document.querySelector('.view.active')?.id
    };
  })()`);
  if (
    recovered.applyDisabled ||
    recovered.restoreDisabled ||
    recovered.loading ||
    !recovered.modalHidden
  ) {
    throw new Error(`FPS actions stayed locked after IPC rejection: ${JSON.stringify(recovered)}`);
  }

  const cleaned = await win.webContents.executeJavaScript(`(async () => {
    const button = document.querySelector('#cleanFpsBackups');
    const operation = cleanFpsTransactionBackups(button);
    await new Promise(resolve => setTimeout(resolve, 20));
    document.querySelector('#confirmModal [data-result="confirm"]').click();
    await operation;
    return {
      cleanDisabled: button.disabled,
      backupText: document.querySelector('#fpsBackupCount').textContent,
      baselineText: document.querySelector('#fpsBaselineState').textContent
    };
  })()`);
  if (
    cleaned.cleanDisabled ||
    cleaned.backupText !== '0 份事务 + 1 份永久' ||
    !cleaned.baselineText.includes('永久保留')
  ) {
    throw new Error(`FPS backup cleanup UI mismatch: ${JSON.stringify(cleaned)}`);
  }

  await win.webContents.executeJavaScript("switchView('fps')");
  win.setPosition(-32000, -32000);
  win.showInactive();
  win.webContents.invalidate();
  await new Promise(resolve => setTimeout(resolve, 800));
  const visual = await win.webContents.executeJavaScript(`(() => {
    const view = document.querySelector('#fpsView');
    const layout = document.querySelector('.fps-layout');
    return {
      activeView: document.querySelector('.view.active')?.id,
      viewDisplay: getComputedStyle(view).display,
      viewOpacity: getComputedStyle(view).opacity,
      viewHeight: Math.round(view.getBoundingClientRect().height),
      layoutHeight: Math.round(layout.getBoundingClientRect().height),
      rootDisplay: getComputedStyle(document.querySelector('#chooseRootButton')).display,
      takeoverDisplay: getComputedStyle(document.querySelector('#fpsTakeoverPill')).display,
      rates: [...view.querySelectorAll('.native-fps-rates b')].map(el => el.textContent.trim()),
      legacyEntryInDeveloperOptions: Boolean(document.querySelector('.developer-options #openLegacyFps'))
    };
  })()`);
  if (visual.rootDisplay !== 'none' || visual.takeoverDisplay !== 'none' ||
      visual.rates.join(',') !== '180 FPS,240 FPS,300 FPS,360 FPS' || !visual.legacyEntryInDeveloperOptions) {
    throw new Error(`FPS hero controls overlap regression: ${JSON.stringify(visual)}`);
  }
  const image = await win.webContents.capturePage();
  fs.writeFileSync(output, image.toPNG());

  const nativeFlow = await win.webContents.executeJavaScript(`(async () => {
    const oldHasFocus = document.hasFocus;
    document.hasFocus = () => true; // This off-screen smoke window uses showInactive().
    await applyNativeFps(document.querySelector('#applyNativeFps'));
    const afterApply = { state: nativeFpsStatus.state, restoreDisabled: document.querySelector('#restoreNativeFps').disabled, activity: document.querySelector('#activityMessage').textContent };
    const enabled = afterApply.state === 'native' && !afterApply.restoreDisabled;
    const installedStatus = nativeFpsStatus;
    renderNativeFpsStatus({ ...installedStatus, restoreAvailable: false });
    const blockedWithoutRecovery = document.querySelector('#restoreNativeFps').disabled;
    renderNativeFpsStatus({ ...installedStatus, state: 'prototype', applyAvailable: false, restoreAvailable: true });
    const prototypeRequiresRestore = document.querySelector('#applyNativeFps').disabled && !document.querySelector('#restoreNativeFps').disabled;
    renderNativeFpsStatus({ ...installedStatus, state: 'official', updatePending: true });
    const pendingUpdateBlocksWrite = document.querySelector('#applyNativeFps').disabled &&
      document.querySelector('#nativeFpsState strong').textContent === '请先处理游戏更新';
    renderNativeFpsStatus(installedStatus);
    const restored = applyNativeFps(document.querySelector('#restoreNativeFps'), true);
    await new Promise(resolve => setTimeout(resolve, 20));
    document.querySelector('#confirmModal [data-result="confirm"]').click();
    await restored;
    document.hasFocus = oldHasFocus;
    return { enabled, blockedWithoutRecovery, prototypeRequiresRestore, pendingUpdateBlocksWrite, afterApply, finalState: nativeFpsStatus.state, applyEnabled: !document.querySelector('#applyNativeFps').disabled };
  })()`);
  if (!nativeFlow.enabled || !nativeFlow.blockedWithoutRecovery || !nativeFlow.prototypeRequiresRestore || !nativeFlow.pendingUpdateBlocksWrite || nativeFlow.finalState !== 'official' || !nativeFlow.applyEnabled) {
    throw new Error(`Native FPS enable/restore UI mismatch: ${JSON.stringify(nativeFlow)}`);
  }
  const recoveryFlow = await win.webContents.executeJavaScript(`(async () => {
    renderNativeFpsStatus({ ok: false, error: '待审查的新版模块' });
    const availableWhenUnknown = !document.querySelector('#repairNativeFpsStartup').disabled;
    await repairNativeFpsStartup(document.querySelector('#repairNativeFpsStartup'));
    return { availableWhenUnknown, activity: document.querySelector('#activityMessage').textContent };
  })()`);
  if (!recoveryFlow.availableWhenUnknown || nativeRepairCalls !== 1 || !recoveryFlow.activity.includes('黑屏修复检查完成')) {
    throw new Error(`Native FPS startup recovery UI mismatch: ${JSON.stringify(recoveryFlow)}`);
  }

  const developerFlow = await win.webContents.executeJavaScript(`(() => {
    switchView('tools');
    document.querySelector('.developer-options').open = true;
    document.querySelector('#openLegacyFps').click();
    return { activeView: document.querySelector('.view.active')?.id, mainHidden: !document.querySelector('#fpsView').classList.contains('active') };
  })()`);
  if (developerFlow.activeView !== 'legacyFpsView' || !developerFlow.mainHidden) {
    throw new Error(`Developer mode navigation mismatch: ${JSON.stringify(developerFlow)}`);
  }

  await win.webContents.executeJavaScript(`(() => {
    switchView('launch');
    document.querySelector('#chooseRootButton').click();
  })()`);
  await new Promise(resolve => setTimeout(resolve, 250));
  const packageVisual = await win.webContents.executeJavaScript(`(() => ({
    open: !document.querySelector('#packageMenu').hidden,
    items: document.querySelectorAll('.package-installation').length,
    current: document.querySelector('#gamePlatformLabel').textContent
  }))()`);
  if (!packageVisual.open || packageVisual.items !== 2 || packageVisual.current !== '老PC包体') {
    throw new Error(`Package menu UI mismatch: ${JSON.stringify(packageVisual)}`);
  }
  const packageImage = await win.webContents.capturePage();
  fs.writeFileSync(packageOutput, packageImage.toPNG());

  await win.webContents.executeJavaScript("switchView('tools')");
  await new Promise(resolve => setTimeout(resolve, 250));
  const supportVisual = await win.webContents.executeJavaScript(`(() => {
    const image = document.querySelector('.support-code img');
    return {
      activeView: document.querySelector('.view.active')?.id,
      complete: image.complete,
      naturalWidth: image.naturalWidth,
      cardHeight: Math.round(document.querySelector('.support-card').getBoundingClientRect().height),
      updateStatus: document.querySelector('#updateStatus').textContent
    };
  })()`);
  if (
    supportVisual.activeView !== 'toolsView' ||
    !supportVisual.complete ||
    supportVisual.naturalWidth < 500 ||
    supportVisual.cardHeight < 330 ||
    !supportVisual.updateStatus.includes('最新版本')
  ) {
    throw new Error(`Support UI mismatch: ${JSON.stringify(supportVisual)}`);
  }
  const supportImage = await win.webContents.capturePage();
  fs.writeFileSync(supportOutput, supportImage.toPNG());

  await win.webContents.executeJavaScript("switchView('history')");
  await new Promise(resolve => setTimeout(resolve, 250));
  const historyVisual = await win.webContents.executeJavaScript(`(async () => {
    const toggle = document.querySelector('#historyEnabled');
    const title = document.querySelector('.history-title-row h1').getBoundingClientRect();
    const control = document.querySelector('.history-record-toggle').getBoundingClientRect();
    toggle.checked = false;
    toggle.dispatchEvent(new Event('change', { bubbles: true }));
    await new Promise(resolve => setTimeout(resolve, 30));
    return {
      titleRight: Math.round(title.right),
      controlLeft: Math.round(control.left),
      checked: toggle.checked,
      label: document.querySelector('#historyEnabledLabel').textContent,
      badge: document.querySelector('#historyRecordingBadge').textContent,
      total: document.querySelector('#historyTotal').textContent,
      ranking: document.querySelector('.ranking-time')?.textContent,
      delta: document.querySelector('#historyDurationDelta').textContent
    };
  })()`);
  if (
    historyVisual.controlLeft <= historyVisual.titleRight ||
    historyVisual.checked ||
    !historyVisual.label.includes('暂停') ||
    !historyVisual.badge.includes('暂停') ||
    historyVisual.total !== '35小时42分' ||
    historyVisual.ranking !== '34小时10分' ||
    historyVisual.delta.includes('天')
  ) {
    throw new Error(`History toggle UI mismatch: ${JSON.stringify(historyVisual)}`);
  }
  const historyImage = await win.webContents.capturePage();
  fs.writeFileSync(historyOutput, historyImage.toPNG());

  consentAccepted = false;
  await win.webContents.executeJavaScript("switchView('legacyFps')");
  await new Promise(resolve => setTimeout(resolve, 200));
  const consentVisual = await win.webContents.executeJavaScript(`(() => {
    const modal = document.querySelector('#fpsConsentModal');
    const accept = document.querySelector('#fpsConsentAccept');
    if (modal.hidden || !accept.disabled) throw Error('Consent must require explicit checkbox');
    const rect = modal.querySelector('.modal').getBoundingClientRect();
    return { top: rect.top, bottom: rect.bottom, height: innerHeight };
  })()`);
  if (consentVisual.top < 0 || consentVisual.bottom > consentVisual.height) throw Error('Consent modal is clipped');
  fs.writeFileSync(path.resolve(process.env.LAUNCHER_CONSENT_UI_SCREENSHOT || path.join(__dirname, 'ui-smoke-consent.png')), (await win.webContents.capturePage()).toPNG());
  await win.webContents.executeJavaScript("document.querySelector('#fpsConsentDecline').click()");
  await win.webContents.executeJavaScript("switchView('legacyFps')");
  await new Promise(resolve => setTimeout(resolve, 100));
  await win.webContents.executeJavaScript("document.querySelector('#fpsConsentCheck').click(); document.querySelector('#fpsConsentAccept').click()");
  await new Promise(resolve => setTimeout(resolve, 100));
  if (!consentAccepted) throw Error('Consent acceptance not persisted');

  // A push must display immediately even while another modal is open and the
  // test window is hidden; dismissing one notice must not hide the next one.
  smokeNotices = [
    { id: 'smoke-one', version: '1', digest: 'a', type: 'notice', title: '启动公告一', body: '第一条' },
    { id: 'smoke-two', version: '1', digest: 'b', type: 'notice', title: '启动公告二', body: '第二条' }
  ];
  await win.webContents.executeJavaScript("document.querySelector('#fpsConsentModal').hidden = false");
  win.webContents.send('launcher:notices-updated');
  await new Promise(resolve => setTimeout(resolve, 250));
  const noticeVisual = await win.webContents.executeJavaScript(`(() => ({
    visible: !document.querySelector('#noticeModal').hidden,
    title: document.querySelector('#noticeTitle').textContent,
    aboveConsent: Number.parseInt(getComputedStyle(document.querySelector('#noticeModal')).zIndex) > Number.parseInt(getComputedStyle(document.querySelector('#fpsConsentModal')).zIndex)
  }))()`);
  if (!noticeVisual.visible || noticeVisual.title !== '启动公告一' || !noticeVisual.aboveConsent) throw Error(`Notice popup mismatch: ${JSON.stringify(noticeVisual)}`);
  await win.webContents.executeJavaScript("document.querySelector('#noticeLater').click()");
  await new Promise(resolve => setTimeout(resolve, 100));
  const secondTitle = await win.webContents.executeJavaScript("document.querySelector('#noticeTitle').textContent");
  if (secondTitle !== '启动公告二') throw Error('Dismissing the first notice suppressed the next one');
  await win.webContents.executeJavaScript("document.querySelector('#noticeConfirm').click(); document.querySelector('#fpsConsentModal').hidden = true");
  await new Promise(resolve => setTimeout(resolve, 100));
  if (presentedNotices.size !== 2) throw Error('Presented notices were not recorded');

  process.stdout.write(`${JSON.stringify({
    consentVisual,
    noticeVisual,
    performance,
    schedulingVisual,
    systemManagedVisual,
    cpu0ExclusionVisual,
    customCpu0Visual,
    finalCpu0Visual,
    superExtremeVisual,
    lastPresetPayload,
    initial,
    recovered,
    cleaned,
    visual,
    packageVisual,
    supportVisual,
    historyVisual,
    performanceOutput,
    schedulingOutput,
    superExtremeOutput,
    output,
    packageOutput,
    supportOutput,
    historyOutput
  }, null, 2)}\n`);
  app.quit();
}).catch(error => {
  process.stderr.write(`${error.stack || error}\n`);
  app.exit(1);
});
