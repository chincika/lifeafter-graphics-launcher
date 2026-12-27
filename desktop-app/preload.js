const { contextBridge, ipcRenderer } = require('electron');

contextBridge.exposeInMainWorld('launcher', {
  setUiTheme: (theme) => ipcRenderer.send('launcher:ui-theme', theme),
  media: (op, payload) => {
    if (!['image','info','list','exportAsset','videoTarget','apply','restore','cancelWait','closeForWrite','patchApply','patchRestore'].includes(op)) throw Error('未知的媒体操作');
    return ipcRenderer.invoke('launcher:personal-media', op, payload);
  },
  onMediaProgress: callback => { ipcRenderer.on('launcher:media-progress', (_,phase)=>callback(phase)); },
  mediaVideo: (file, options) => ipcRenderer.invoke('launcher:personal-media', 'video',
    { input: require('electron').webUtils.getPathForFile(file), options }),
  init: () => ipcRenderer.invoke('launcher:init'),
  chooseGameRoot: () => ipcRenderer.invoke('launcher:choose-root'),
  scanGameRoots: () => ipcRenderer.invoke('launcher:scan-roots'),
  switchGameRoot: (root) => ipcRenderer.invoke('launcher:switch-root', root),
  removeGameRoot: (root) => ipcRenderer.invoke('launcher:remove-root', root),
  applyPreset: (preset, launch, performanceMode = false, role = '') =>
    ipcRenderer.invoke('launcher:apply-preset', { preset, launch, performanceMode, role }),
  setPerformanceMode: (enabled) => ipcRenderer.invoke('launcher:set-performance-mode', enabled),
  getProcessScheduling: () => ipcRenderer.invoke('launcher:get-process-scheduling'),
  saveProcessPolicy: (preset, policy) =>
    ipcRenderer.invoke('launcher:save-process-policy', { preset, policy }),
  readSummary: () => ipcRenderer.invoke('launcher:read-summary'),
  getInstances: () => ipcRenderer.invoke('launcher:get-instances'),
  setPrimaryInstance: (pid) => ipcRenderer.invoke('launcher:set-primary-instance', pid),
  restoreLatest: () => ipcRenderer.invoke('launcher:restore-latest'),
  restoreFactory: () => ipcRenderer.invoke('launcher:restore-factory'),
  cleanBackups: () => ipcRenderer.invoke('launcher:clean-backups'),
  setTiaozi: (scale) => ipcRenderer.invoke('launcher:set-tiaozi', scale),
  getFpsStatus: () => ipcRenderer.invoke('launcher:get-fps-status'),
  getNativeFpsStatus: () => ipcRenderer.invoke('launcher:get-native-fps-status'),
  applyNativeFps: () => ipcRenderer.invoke('launcher:apply-native-fps'),
  restoreNativeFps: () => ipcRenderer.invoke('launcher:restore-native-fps'),
  repairNativeFpsStartup: () => ipcRenderer.invoke('launcher:repair-native-fps-startup'),
  openNativeFpsBackups: () => ipcRenderer.invoke('launcher:open-native-fps-backups'),
  getFpsConsent: () => ipcRenderer.invoke('launcher:fps-consent-status'),
  getNotices: (history = false, requireConsent = false) => ipcRenderer.invoke('launcher:get-notices', history, requireConsent),
  getNoticeArchive: () => ipcRenderer.invoke('launcher:get-notice-archive'),
  noticePresented: (item) => ipcRenderer.send('launcher:notice-presented', item),
  acknowledgeNotice: (payload) => ipcRenderer.invoke('launcher:ack-notice', payload),
  acceptFpsConsent: (version) => ipcRenderer.invoke('launcher:fps-consent-accept', version),
  saveFpsTarget: (target) => ipcRenderer.invoke('launcher:save-fps-target', target),
  applyFpsUnlock: (target) => ipcRenderer.invoke('launcher:apply-fps', target),
  restoreFpsUnlock: () => ipcRenderer.invoke('launcher:restore-fps'),
  cleanFpsBackups: () => ipcRenderer.invoke('launcher:clean-fps-backups'),
  openBackups: () => ipcRenderer.invoke('launcher:open-backups'),
  openFpsBackups: () => ipcRenderer.invoke('launcher:open-fps-backups'),
  openFpsProtectedBackups: () => ipcRenderer.invoke('launcher:open-fps-protected-backups'),
  openLog: () => ipcRenderer.invoke('launcher:open-log'),
  getHistory: (range) => ipcRenderer.invoke('launcher:get-history', range),
  setHistoryEnabled: (enabled) => ipcRenderer.invoke('launcher:set-history-enabled', enabled),
  getUpdateState: () => ipcRenderer.invoke('launcher:get-update-state'),
  setUpdateFrequency: (frequency) =>
    ipcRenderer.invoke('launcher:set-update-frequency', frequency),
  detectDownload: force => ipcRenderer.invoke('launcher:detect-download', force),
  setCnbThreads: count => ipcRenderer.invoke('launcher:set-cnb-threads', count),
  setUpdateSource: (source) => ipcRenderer.invoke('launcher:set-update-source', source),
  checkForUpdates: () => ipcRenderer.invoke('launcher:check-for-updates'),
  confirmInstalledUpdate: () => ipcRenderer.invoke('launcher:confirm-installed-update'),
  postponeInstalledUpdate: () => ipcRenderer.invoke('launcher:postpone-installed-update'),
  exportHistory: (range) => ipcRenderer.invoke('launcher:export-history', range),
  openHistoryFolder: () => ipcRenderer.invoke('launcher:open-history-folder'),
  getBackgroundState: () => ipcRenderer.invoke('launcher:get-background-state'),
  setBackgroundOption: (key, value) =>
    ipcRenderer.invoke('launcher:set-background-option', { key, value }),
  rotatePairingCode: () => ipcRenderer.invoke('launcher:rotate-pairing-code'),
  revokeRemoteDevice: (id) => ipcRenderer.invoke('launcher:revoke-remote-device', id),
  revokeAllRemoteDevices: () => ipcRenderer.invoke('launcher:revoke-all-remote-devices'),
  openRichLink: url => ipcRenderer.invoke('launcher:open-rich-link', url),
  openRemotePage: () => ipcRenderer.invoke('launcher:open-remote-page'),
  copyText: (value) => ipcRenderer.invoke('launcher:copy-text', value),
  onInstancesUpdated: (callback) => {
    const listener = (_event, payload) => callback(payload);
    ipcRenderer.on('launcher:instances-updated', listener);
    return () => ipcRenderer.removeListener('launcher:instances-updated', listener);
  },
  onBackgroundUpdated: (callback) => {
    const listener = (_event, payload) => callback(payload);
    ipcRenderer.on('launcher:background-updated', listener);
    return () => ipcRenderer.removeListener('launcher:background-updated', listener);
  },
  hotfixDetails: (force=false) => ipcRenderer.invoke('launcher:hotfix-details',force),
  hotfixNotices: () => ipcRenderer.invoke('launcher:hotfix-notices'),
  hotfixAction: (key, op) => ipcRenderer.send('launcher:hotfix-action', key, op),
  onHotfixProgress: callback => {
    const listener = (_, jobs) => callback(jobs);
    ipcRenderer.on('launcher:hotfix-progress', listener);
    ipcRenderer.send('launcher:hotfix-action', 0, 'sync');
    return () => ipcRenderer.removeListener('launcher:hotfix-progress', listener);
  },
  onUpdateState: (callback) => {
    const listener = (_event, payload) => callback(payload);
    ipcRenderer.on('launcher:update-state', listener);
    return () => ipcRenderer.removeListener('launcher:update-state', listener);
  },
  onBackupMigration: (callback) => {
    const listener = (_event, payload) => callback(payload);
    ipcRenderer.on('launcher:backup-migration', listener);
    return () => ipcRenderer.removeListener('launcher:backup-migration', listener);
  },
  onNoticesUpdated: (callback) => {
    const listener = () => callback();
    ipcRenderer.on('launcher:notices-updated', listener);
    return () => ipcRenderer.removeListener('launcher:notices-updated', listener);
  }
});
