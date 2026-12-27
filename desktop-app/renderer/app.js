const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];

const presets = {
  '超极致画质': { label: '2K', resolution: '2560 × 1440', fps: '360 FPS', tone: '超极致画质', superExtreme: true },
  '2K 120': { label: '2K', resolution: '2560 × 1440', fps: '120 FPS', tone: '极致画质' },
  '1080p 120': { label: '1080p', resolution: '1920 × 1080', fps: '120 FPS', tone: '高清画质' },
  '1080p 60': { label: '1080p', resolution: '1920 × 1080', fps: '60 FPS', tone: '高清画质' },
  '900p 120': { label: '900p', resolution: '1600 × 900', fps: '120 FPS', tone: '均衡画质' },
  '900p 60': { label: '900p', resolution: '1600 × 900', fps: '60 FPS', tone: '均衡画质' },
  '720p 60': { label: '720p', resolution: '1280 × 720', fps: '60 FPS', tone: '流畅画质' },
  '540p 60': { label: '540p', resolution: '960 × 540', fps: '60 FPS', tone: '流畅画质' },
  '540p 25': { label: '540p', name: '挂机画质', resolution: '960 × 540', fps: '5 FPS', tone: '最低负载', idle: true }
};

let lastDetail = '';
let busy = false;
let currentView = 'launch';
let currentHistoryRange = 'week';
let historyLoading = false;
let historyEnabled = true;
let lastHistoryRefresh = 0;
let fpsStatus = null;
let selectedFpsTarget = 180;
let busyButton = null;
let fpsStatusLoading = false;
let nativeFpsStatus = null;
let nativeFpsStatusLoading = false;
let backgroundState = null;
let backgroundLoading = false;
let updateState = null;
let lastUpdatePromptSerial = 0;
let updatePromptPreviousFocus = null;
let performanceModeAvailable = false;
let performanceModeLoading = false;
let gameInstallations = { activeRoot: '', installations: [], scan: null };
let latestInstances = [];
let latestNoticeArchive = [];
let instanceDialogPreviousFocus = null;
let packageMenuOpen = false;
let packageScanLoading = false;
let unsubscribeInstances = null;
let unsubscribeBackground = null;
let unsubscribeUpdate = null;
let unsubscribeBackupMigration = null;
let processSchedulingState = { topology: null, policies: {} };
let processSchedulingDraft = null;
let schedulingPreset = '';
let topologyDetailsOpen = false;
let processSchedulingSaving = false;
let processSchedulingSavePromise = null;

const processPriorityLabels = {
  idle: '低',
  belowNormal: '低于正常',
  normal: '正常',
  aboveNormal: '高于正常',
  high: '高'
};

const cpuModeLabels = {
  system: '系统管理',
  all: '全部核心',
  performance: '性能核心',
  efficiency: '能效核心',
  custom: '自定义'
};

const recommendedProcessPolicies = {
  '超极致画质': { priority: 'high', cpuMode: 'all', cpuSetIds: [], excludeCpu0: false },
  '2K 120': { priority: 'high', cpuMode: 'all', cpuSetIds: [], excludeCpu0: false },
  '1080p 120': { priority: 'high', cpuMode: 'all', cpuSetIds: [], excludeCpu0: false },
  '1080p 60': { priority: 'normal', cpuMode: 'system', cpuSetIds: [], excludeCpu0: false },
  '900p 120': { priority: 'high', cpuMode: 'all', cpuSetIds: [], excludeCpu0: false },
  '900p 60': { priority: 'normal', cpuMode: 'system', cpuSetIds: [], excludeCpu0: false },
  '720p 60': { priority: 'normal', cpuMode: 'system', cpuSetIds: [], excludeCpu0: false },
  '540p 60': { priority: 'normal', cpuMode: 'system', cpuSetIds: [], excludeCpu0: false },
  '540p 25': { priority: 'idle', cpuMode: 'efficiency', cpuSetIds: [], excludeCpu0: false }
};

function icon(name) {
  return `<svg aria-hidden="true"><use href="#i-${name}"></use></svg>`;
}

function escapeHtml(value) {
  return String(value ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#039;');
}

function cloneProcessPolicy(policy) {
  const source = policy || recommendedProcessPolicies['540p 60'];
  return {
    priority: source.priority,
    cpuMode: source.cpuMode,
    cpuSetIds: [...(source.cpuSetIds || [])],
    excludeCpu0: source.excludeCpu0 === true &&
      (source.cpuMode === 'all' || source.cpuMode === 'custom')
  };
}

function processPolicyForPreset(preset) {
  const policy = processSchedulingState.policies?.[preset] ||
    recommendedProcessPolicies[preset] ||
    recommendedProcessPolicies['540p 60'];
  if (
    processSchedulingState.topology &&
    !processSchedulingState.topology.heterogeneous &&
    (policy.cpuMode === 'performance' || policy.cpuMode === 'efficiency')
  ) {
    return { ...policy, cpuMode: 'system' };
  }
  return policy;
}

function compactCpuModeLabel(mode) {
  if (mode === 'performance') return '性能核';
  if (mode === 'efficiency') return '能效核';
  if (mode === 'all') return '全核心';
  return cpuModeLabels[mode] || '系统管理';
}

function processPolicySummary(policy) {
  const cpu0Suffix = policy.excludeCpu0 &&
    (policy.cpuMode === 'all' || policy.cpuMode === 'custom')
    ? ' − CPU0'
    : '';
  return `${processPriorityLabels[policy.priority] || '正常'} · ${compactCpuModeLabel(policy.cpuMode)}${cpu0Suffix}`;
}

function renderProcessSchedulingSummary() {
  const preset = $('#presetSelect')?.value || '2K 120';
  const summary = $('#schedulingSummary');
  if (summary) summary.textContent = `调度：${processPolicySummary(processPolicyForPreset(preset))}`;
}

function cpuSetsByType(type) {
  return (processSchedulingState.topology?.cpuSets || [])
    .filter(item => item.coreType === type);
}

function cpu0SetIds() {
  return new Set((processSchedulingState.topology?.cpuSets || [])
    .filter(item => Number(item.group || 0) === 0 && Number(item.logicalProcessorIndex) === 0)
    .map(item => Number(item.id)));
}

function withoutCpu0(ids) {
  const excluded = cpu0SetIds();
  return [...ids].filter(id => !excluded.has(Number(id)));
}

function selectedCpuSetIds() {
  if (!processSchedulingDraft) return new Set();
  if (processSchedulingDraft.cpuMode === 'performance') {
    return new Set(cpuSetsByType('performance').map(item => Number(item.id)));
  }
  if (processSchedulingDraft.cpuMode === 'efficiency') {
    return new Set(cpuSetsByType('efficiency').map(item => Number(item.id)));
  }
  if (processSchedulingDraft.cpuMode === 'all') {
    const ids = (processSchedulingState.topology?.cpuSets || []).map(item => Number(item.id));
    return new Set(processSchedulingDraft.excludeCpu0 ? withoutCpu0(ids) : ids);
  }
  if (processSchedulingDraft.cpuMode === 'custom') {
    const ids = (processSchedulingDraft.cpuSetIds || []).map(Number);
    return new Set(processSchedulingDraft.excludeCpu0 ? withoutCpu0(ids) : ids);
  }
  return new Set();
}

function coreCount(items) {
  return new Set(items.map(item => `${item.group}:${item.coreIndex}`)).size;
}

function logicalRange(items) {
  const values = items.map(item => Number(item.logicalProcessorIndex)).sort((a, b) => a - b);
  if (!values.length) return '无';
  const contiguous = values.every((value, index) => index === 0 || value === values[index - 1] + 1);
  return contiguous ? `CPU ${values[0]}–${values.at(-1)}` : `CPU ${values.join('、')}`;
}

function renderTopologyGroups() {
  const topology = processSchedulingState.topology;
  const container = $('#topologyGroups');
  const grid = $('#logicalProcessorGrid');
  if (!container || !grid) return;
  const cpuSets = topology?.cpuSets || [];
  const selected = selectedCpuSetIds();
  const groups = topology?.heterogeneous
    ? [
        { type: 'performance', label: '性能核心', code: 'P' },
        { type: 'efficiency', label: '能效核心', code: 'E' }
      ]
    : [{ type: 'uniform', label: '同构核心', code: 'C' }];

  container.innerHTML = groups.map(group => {
    const items = cpuSetsByType(group.type);
    if (!items.length) return '';
    const isSelected = items.some(item => selected.has(Number(item.id)));
    return `<div class="topology-group ${isSelected ? 'selected' : ''}">
      <i>${isSelected ? '✓' : ''}</i>
      <span><b>${group.label}</b><small>${group.code}0–${group.code}${Math.max(0, coreCount(items) - 1)} · ${logicalRange(items)}</small></span>
      <em>${coreCount(items)} 核心 · ${items.length} 线程</em>
    </div>`;
  }).join('');

  grid.hidden = !topologyDetailsOpen;
  grid.innerHTML = cpuSets.map(item => {
    const checked = selected.has(Number(item.id));
    const custom = processSchedulingDraft?.cpuMode === 'custom';
    const cpu0Excluded = processSchedulingDraft?.excludeCpu0 === true &&
      Number(item.group || 0) === 0 && Number(item.logicalProcessorIndex) === 0;
    return `<label class="logical-processor ${custom ? 'custom' : ''} ${checked ? 'selected' : ''} ${cpu0Excluded ? 'cpu0-excluded' : ''}">
      ${custom ? `<input type="checkbox" data-cpu-set-id="${item.id}" ${checked ? 'checked' : ''} ${cpu0Excluded ? 'disabled' : ''}>` : ''}
      <span>G${item.group} · CPU ${item.logicalProcessorIndex}</span>
    </label>`;
  }).join('');

  $$('[data-cpu-set-id]', grid).forEach(input => {
    input.addEventListener('change', () => {
      const chosen = new Set(processSchedulingDraft.cpuSetIds.map(Number));
      const id = Number(input.dataset.cpuSetId);
      input.checked ? chosen.add(id) : chosen.delete(id);
      processSchedulingDraft.cpuSetIds = [...chosen].sort((a, b) => a - b);
      renderTopologyGroups();
    });
  });
}

function renderProcessSchedulingDrawer() {
  const topology = processSchedulingState.topology || {};
  const draft = processSchedulingDraft;
  if (!draft) return;
  $('#cpuModel').textContent = topology.model || '未能读取 CPU 型号';
  $('#cpuTopologySummary').textContent = topology.ok === false
    ? topology.error || 'CPU 拓扑识别失败'
    : `${topology.physicalCoreCount || 0} 核心 · ${topology.logicalProcessorCount || 0} 逻辑处理器 · ${topology.heterogeneous ? '混合架构' : '同构架构'}`;
  $$('#priorityOptions button').forEach(button => {
    button.classList.toggle('active', button.dataset.priority === draft.priority);
    button.disabled = processSchedulingSaving;
  });
  $$('#cpuModeOptions button').forEach(button => {
    const mode = button.dataset.cpuMode;
    button.classList.toggle('active', mode === draft.cpuMode);
    button.disabled = processSchedulingSaving || (
      (mode === 'performance' || mode === 'efficiency') &&
      (!topology.heterogeneous || !cpuSetsByType(mode).length)
    );
  });
  const cpu0Reservation = $('#cpu0Reservation');
  const excludeCpu0 = $('#excludeCpu0');
  const cpu0Eligible = draft.cpuMode === 'all' || draft.cpuMode === 'custom';
  const hasCpu0 = cpu0SetIds().size > 0;
  const canExcludeCpu0 = hasCpu0 &&
    (topology.cpuSets || []).length > cpu0SetIds().size;
  cpu0Reservation.hidden = !cpu0Eligible;
  cpu0Reservation.classList.toggle('active', cpu0Eligible && draft.excludeCpu0 === true);
  excludeCpu0.checked = draft.excludeCpu0 === true;
  excludeCpu0.disabled = processSchedulingSaving || !canExcludeCpu0;
  $('#cpu0ReservationDetail').textContent = !canExcludeCpu0
    ? '当前拓扑无法安全排除逻辑处理器 CPU 0'
    : draft.cpuMode === 'custom'
      ? '开启后从自定义列表排除 CPU 0，其余选择保持不变'
      : `游戏使用其余 ${Math.max(0, Number(topology.logicalProcessorCount || 0) - 1)} 个逻辑处理器`;
  $('#saveProcessPolicy').disabled = processSchedulingSaving;
  $('#resetProcessPolicy').disabled = processSchedulingSaving;
  $('#saveProcessPolicy').textContent = processSchedulingSaving
    ? '正在保存…'
    : `保存到 ${schedulingPreset}`;
  $('#resetProcessPolicy').textContent = schedulingPreset === '540p 25'
    ? '恢复挂机推荐'
    : '恢复推荐';
  renderTopologyGroups();
}

function openProcessScheduling() {
  schedulingPreset = $('#presetSelect').value;
  processSchedulingDraft = cloneProcessPolicy(processPolicyForPreset(schedulingPreset));
  topologyDetailsOpen = false;
  $('#instancesPanel').hidden = true;
  $('#processSchedulingDrawer').hidden = false;
  $('#toggleTopologyDetails').classList.remove('open');
  renderProcessSchedulingDrawer();
}

function closeProcessScheduling() {
  $('#processSchedulingDrawer').hidden = true;
  $('#instancesPanel').hidden = false;
  processSchedulingDraft = null;
}

async function persistProcessPolicy({ closeDrawer = true, announce = true } = {}) {
  if (processSchedulingSaving) return processSchedulingSavePromise || false;
  if (!processSchedulingDraft || !schedulingPreset) return false;
  if (processSchedulingDraft.cpuMode === 'custom' && !processSchedulingDraft.cpuSetIds.length) {
    setActivity('请至少选择一个逻辑处理器', '自定义核心列表不能为空', 'error');
    return false;
  }
  const preset = schedulingPreset;
  const policy = cloneProcessPolicy(processSchedulingDraft);
  processSchedulingSaving = true;
  let resolvePendingSave;
  let saved = false;
  processSchedulingSavePromise = new Promise(resolve => { resolvePendingSave = resolve; });
  renderProcessSchedulingDrawer();
  try {
    const result = await window.launcher.saveProcessPolicy(preset, policy);
    if (!result.ok) {
      setActivity('进程调度保存失败', result.error, 'error');
      return false;
    }
    processSchedulingState.policies[preset] = cloneProcessPolicy(result.policy);
    if (schedulingPreset === preset) {
      processSchedulingDraft = cloneProcessPolicy(result.policy);
    }
    renderProcessSchedulingSummary();
    renderPlanRows();
    if (closeDrawer) closeProcessScheduling();
    if (announce) {
      setActivity(`${preset} 的进程调度已保存`, processPolicySummary(result.policy));
    }
    saved = true;
    return true;
  } catch (error) {
    setActivity('进程调度保存失败', error?.message || String(error), 'error');
    return false;
  } finally {
    processSchedulingSaving = false;
    resolvePendingSave(saved);
    processSchedulingSavePromise = null;
    if (!$('#processSchedulingDrawer').hidden && processSchedulingDraft) {
      renderProcessSchedulingDrawer();
    }
  }
}

async function saveProcessPolicy() {
  return persistProcessPolicy();
}

function setActivity(message, detail = '', kind = 'success') {
  if (kind === 'error' && typeof detail === 'string') {
    // execFile includes stderr a second time after the full backend command.
    const first = detail.split(/\r?\n/, 1)[0].trim();
    if (/^InvalidDataException[：:]/.test(first) && /帧率|高帧/.test(first)) {
      detail = first.replace(/^InvalidDataException[：:]\s*/, '');
      if (detail.includes('官方客户端修复游戏文件')) message = '请使用官方客户端修复游戏文件';
      else if (detail.includes('点击“恢复官方帧率”')) message = '请先在“帧率解锁”中恢复官方帧率';
    }
  }
  const now = new Date();
  $('#activityTime').textContent = now.toLocaleTimeString('zh-CN', { hour12: false });
  $('#activityMessage').textContent = message;
  lastDetail = detail || message;
  const iconBox = $('.activity-icon');
  iconBox.innerHTML = kind === 'error' ? icon('info') : icon('check');
  iconBox.style.color = kind === 'error' ? 'var(--danger)' : '#a8f1cf';
  iconBox.style.background = kind === 'error' ? 'rgba(239,107,114,.12)' : 'rgba(67,208,138,.12)';
}

function syncFpsActionAvailability() {
  const applyButton = $('#applyFpsUnlock');
  const restoreButton = $('#restoreFpsUnlock');
  const cleanButton = $('#cleanFpsBackups');
  const refreshButton = $('#refreshFpsStatus');
  const state = String(fpsStatus?.state || '');
  const recoveryAvailable = Boolean(fpsStatus?.recoveryAvailable);
  const safe = Boolean(
    fpsStatus &&
    fpsStatus.compatible &&
    state !== 'unknown' &&
    !fpsStatus.gameRunning
  );

  if (applyButton) applyButton.disabled = busy || !safe;
  if (restoreButton) {
    restoreButton.disabled = busy || fpsStatus?.gameRunning ||
      (state === 'original') || (!safe && !recoveryAvailable) ||
      (recoveryAvailable && fpsStatus?.restoreAvailable === false);
  }
  if (cleanButton) {
    cleanButton.disabled = busy || !fpsStatus?.baselineReady;
  }
  if (refreshButton) refreshButton.disabled = busy || fpsStatusLoading;
  $$('.fps-target').forEach(button => {
    button.disabled = busy;
  });
}

function renderHistoryRecordingState(enabled = historyEnabled) {
  historyEnabled = enabled !== false;
  const input = $('#historyEnabled');
  const label = $('#historyEnabledLabel');
  const badge = $('#historyRecordingBadge');
  if (input) input.checked = historyEnabled;
  if (label) label.textContent = historyEnabled ? '自动记录已开启' : '自动记录已暂停';
  if (badge) {
    badge.classList.toggle('paused', !historyEnabled);
    badge.lastChild.textContent = historyEnabled ? '自动记录' : '记录已暂停';
  }
}

const sourceNames = { auto: '自动选择', cnb: 'CNB 国内 CDN 加速', github: 'GitHub', gitee: 'Gitee' };
let detecting = false;
async function detectDownload(force = false) {
  if (!window.launcher.detectDownload || detecting || !updateState || ['checking', 'downloading', 'installing'].includes(updateState.phase) || (!force && (updateState.updateSource || 'auto') !== 'auto')) return;
  detecting = true;
  const button = $('#detectDownload');
  button.disabled = true;
  button.textContent = '检测中…';
  try {
    const result = await window.launcher.detectDownload(force);
    if (result && result.updateSource === updateState.updateSource) renderUpdateState(result);
  } catch {
    setActivity('网络检测未完成', '请稍后重试', 'error');
  } finally {
    detecting = false;
    button.disabled = ['checking', 'downloading', 'installing'].includes(updateState.phase);
    button.textContent = updateState.updateSource === 'auto' ? '重新检测' : '测试连接';
  }
}

function formatDownloadSpeed(rate) {
  if (!Number.isFinite(rate) || rate < 0) return '';
  if (rate < 1024) return Math.round(rate) + ' B/s';
  if (rate < 1048576) return (rate / 1024).toFixed(1) + ' KiB/s';
  return (rate / 1048576).toFixed(2) + ' MiB/s';
}

function renderUpdateState(state) {
  if (!state) return;
  updateState = state;
  const busyPhases = new Set(['checking', 'downloading', 'installing']);
  const button = $('#checkForUpdates');
  const frequency = $('#updateFrequency');
  const source = $('#updateSource');
  const currentVersion = state.currentVersion || '2.8.0';
  $('#aboutVersion').textContent = `v${currentVersion}`;
  $('#sidebarVersion').textContent = `v${currentVersion}`;
  const status = state.phase === 'current' ? '已是最新版本' : state.message || '尚未检查更新';
  $('#updateStatus').textContent = state.phase === 'downloading' ? status.replace(/ · \d+%$/, '') : status;
  $('#updateProgress').style.width = `${Math.max(0, Math.min(100, Number(state.progress) || 0))}%`;
  frequency.value = state.frequency || 'startup';
  frequency.disabled = busyPhases.has(state.phase);
  source.value = state.updateSource || 'auto';
  const auto = source.value === 'auto';
  const downloading = ['downloading', 'downloaded', 'installing'].includes(state.phase);
  const route = state.downloadRoute;
  const active = downloading && sourceNames[state.activeSource] && state.activeSource || (auto ? route?.source : source.value);
  $('#routeName').textContent = active ? (auto ? '已自动选择 ' : '已指定 ') + sourceNames[active] : '自动选择下载源';
  $('#routeDetail').textContent = downloading && route && route.source !== active
    ? '原线路不可用，已切换下载源' : route?.detail || (auto ? '根据地区、系统代理和实测速度选择' : '仅使用所选下载源，不自动切换');
  $('#detectDownload').disabled = detecting || busyPhases.has(state.phase);
  if (!detecting) $('#detectDownload').textContent = auto ? '重新检测' : '测试连接';
  for (const control of document.querySelectorAll('[data-threads]')) {
    control.setAttribute('aria-pressed', String(Number(control.dataset.threads) === (state.cnbThreads || 8)));
    control.disabled = state.phase === 'downloading';
  }
  $('#updatePanel .circle use').setAttribute('href', state.phase === 'current' ? '#i-check' : '#i-refresh');
  const receiving = state.phase === 'downloading';
  $('#updatePanel .download-reading').hidden = !receiving;
  $('#updateDetail').hidden = receiving;
  $('#downloadSpeed').textContent = receiving ? formatDownloadSpeed(state.bytesPerSecond) : '';
  source.disabled = busyPhases.has(state.phase);
  button.disabled = busyPhases.has(state.phase);
  button.classList.toggle('loading', busyPhases.has(state.phase));
  button.lastChild.textContent = state.phase === 'checking'
    ? '正在检查'
    : state.phase === 'downloading'
      ? `${Number(state.progress) || 0}%`
      : state.phase === 'installing'
        ? '正在重启'
        : '立即检查';
  const details = [];
  if (state.error) details.push(state.error);
  else if (state.lastCheckedAt) {
    details.push(`上次检查 ${new Date(state.lastCheckedAt).toLocaleString('zh-CN', { hour12: false })}`);
  } else {
    details.push(state.installKind === 'installed' ? '从所选更新源获取并校验安装包' : '从所选更新源获取并校验便携版');
  }
  if (!state.error) details.unshift('当前版本 v' + currentVersion);
  if (!state.automaticInstallSupported && state.phase === 'available') {
    details.push('当前运行方式不支持自动安装');
  }
  if (state.lastInstallResult?.success === false) details.push('上次更新未完成，可重试或手动安装');
  if (state.components?.state === 'updated' || state.components?.state === 'rollback') details.push(state.components.message);
  $('#updateDetail').title = $('#updateDetail').textContent = details.join(' · ');
  renderReleaseNotes($('#releaseNotes'), state.releaseNotes || '暂无版本说明。');
  maybeShowInstalledUpdate(state);
}

function maybeShowInstalledUpdate(state) {
  const serial = Number(state?.updatePromptSerial) || 0;
  if (state?.installKind !== 'installed' || !state.awaitingConsent || serial <= lastUpdatePromptSerial ||
      noticeShowing || !$('#noticeModal').hidden) return;
  lastUpdatePromptSerial = serial;
  $('#updatePromptCurrent').textContent = `v${state.currentVersion || '—'}`;
  $('#updatePromptNext').textContent = `v${state.latestVersion || '—'}`;
  renderReleaseNotes($('#updatePromptNotes'), state.releaseNotes || '本次更新的详细说明暂不可用。');
  updatePromptPreviousFocus = document.activeElement;
  $('#updateDeclinedModal').hidden = true;
  $('#updatePromptModal').hidden = false;
  $('#confirmUpdate').focus();
}

function showUpdateDeclinedWarning() {
  $('#updatePromptModal').hidden = true;
  $('#updateDeclinedModal').hidden = false;
  $('#acknowledgePostpone').focus();
}

function returnToUpdatePrompt() {
  $('#updateDeclinedModal').hidden = true;
  $('#updatePromptModal').hidden = false;
  $('#confirmUpdate').focus();
}

function closeUpdatePrompts() {
  $('#updatePromptModal').hidden = true;
  $('#updateDeclinedModal').hidden = true;
  updatePromptPreviousFocus?.focus();
  updatePromptPreviousFocus = null;
}

async function acknowledgePostponedUpdate() {
  const button = $('#acknowledgePostpone');
  button.disabled = true;
  try {
    const result = await window.launcher.postponeInstalledUpdate();
    if (!result.ok) { setActivity('无法暂缓更新', result.error || '请重新检查更新。', 'error'); return; }
    closeUpdatePrompts();
    if (result.data) renderUpdateState(result.data);
    setActivity('已暂不更新', '部分功能可能受限，可在消息与更新中重新检查。');
  } catch (error) { setActivity('无法暂缓更新', error?.message || String(error), 'error'); }
  finally { button.disabled = false; }
}

async function acceptInstalledUpdate() {
  const button = $('#confirmUpdate');
  button.disabled = true;
  closeUpdatePrompts();
  try {
    const result = await window.launcher.confirmInstalledUpdate();
    if (result.data) renderUpdateState(result.data);
    if (!result.ok) setActivity('更新未能开始', result.error || '请重新检查更新。', 'error');
    else if (result.scheduled) setActivity('更新即将安装', '启动器将自动重启。');
  } catch (error) { setActivity('更新未能开始', error?.message || String(error), 'error'); }
  finally { button.disabled = false; }
}

async function setUpdateFrequency(frequency) {
  const result = await window.launcher.setUpdateFrequency(frequency);
  if (result.ok) {
    renderUpdateState(result.data);
    const labels = {
      startup: '每次启动',
      daily: '每天一次',
      weekly: '每周一次',
      monthly: '每月一次'
    };
    setActivity('更新检查频率已调整', labels[frequency]);
  } else {
    renderUpdateState(updateState);
    setActivity('无法更新检查频率', result.error, 'error');
  }
}

async function setUpdateSource(source) {
  try {
    const result = await window.launcher.setUpdateSource(source);
    if (!result.ok) {
      renderUpdateState(updateState);
      setActivity('无法切换下载源', result.error, 'error');
      return;
    }
    renderUpdateState(result.data);
    setActivity('下载源已调整', sourceNames[source]);
    if (source === 'auto') detectDownload();
  } catch (error) {
    renderUpdateState(updateState);
    setActivity('无法切换下载源', error?.message || String(error), 'error');
  }
}

async function checkForUpdatesNow() {
  renderUpdateState({
    ...(updateState || {}),
    phase: 'checking',
    progress: 0,
    message: '正在检查更新…',
    error: ''
  });
  try {
    const result = await window.launcher.checkForUpdates();
    if (result.data) renderUpdateState(result.data);
    if (!result.ok) {
      setActivity('检查更新失败', result.error, 'error');
    } else if (!result.updateAvailable) {
      setActivity('当前已是最新版本', result.data?.message || '');
    } else if (result.deferred) {
      setActivity('新版本已下载', '更新已准备，等待安装条件满足。');
    } else {
      setActivity('发现新版本', result.data?.message || '正在准备更新');
    }
  } catch (error) {
    setActivity('检查更新失败', error?.message || String(error), 'error');
    const refreshed = await window.launcher.getUpdateState();
    if (refreshed.ok) renderUpdateState(refreshed.data);
  }
}

async function updateHistoryRecording(enabled) {
  const input = $('#historyEnabled');
  input.disabled = true;
  try {
    const result = await window.launcher.setHistoryEnabled(enabled);
    if (!result.ok) {
      renderHistoryRecordingState(!enabled);
      setActivity('无法更新启动记录设置', result.error, 'error');
      return;
    }
    renderHistoryRecordingState(result.value);
    setActivity(
      result.value ? '启动记录已开启' : '启动记录已暂停',
      result.value
        ? '之后检测到的游戏会话将继续保存在本机。'
        : '暂停期间仍会显示实例状态，但不会累计启动记录。'
    );
    await loadHistory(currentHistoryRange, true);
  } catch (error) {
    renderHistoryRecordingState(!enabled);
    setActivity('无法更新启动记录设置', error?.message || String(error), 'error');
  } finally {
    input.disabled = false;
  }
}

function formatLastUsed(timestamp) {
  const value = Number(timestamp || 0);
  if (!value) return '尚未使用';
  return new Date(value).toLocaleString('zh-CN', {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false
  });
}

function setPackageMenuOpen(open) {
  packageMenuOpen = Boolean(open);
  $('#packageMenu').hidden = !packageMenuOpen;
  $('#packageMenuBackdrop').hidden = !packageMenuOpen;
  $('#chooseRootButton').setAttribute('aria-expanded', String(packageMenuOpen));
}

function renderPackageScanState(scan = gameInstallations.scan) {
  const state = $('#packageScanState');
  state.classList.toggle('scanning', packageScanLoading);
  if (packageScanLoading) {
    state.querySelector('b').textContent = '正在扫描全部磁盘';
    state.querySelector('small').textContent = '只读取目录结构，不会修改任何游戏文件。';
    state.querySelector('time').textContent = '请稍候';
    return;
  }
  const drives = Array.isArray(scan?.drives)
    ? scan.drives.map(item => String(item).replace('\\', '')).join('、')
    : '';
  const count = gameInstallations.installations.filter(item => item.valid).length;
  state.querySelector('b').textContent = '自动检测已完成';
  state.querySelector('small').textContent = drives
    ? `已检查 ${drives}，当前记录 ${count} 个有效游戏包体`
    : `当前记录 ${count} 个有效游戏包体`;
  state.querySelector('time').textContent = scan?.completedAt ? '刚刚' : '已就绪';
}

function renderGameInstallations(payload = gameInstallations) {
  gameInstallations = payload || { activeRoot: '', installations: [], scan: null };
  const records = Array.isArray(gameInstallations.installations)
    ? gameInstallations.installations
    : [];
  const active = records.find(item => item.active) ||
    records.find(item => item.root === gameInstallations.activeRoot);
  $('#gameRoot').textContent = active?.root || gameInstallations.activeRoot || '点击添加游戏目录';
  $('#gamePlatformLabel').textContent = active?.platformLabel || '尚未选择';

  const list = $('#packageList');
  if (!records.length) {
    list.innerHTML = '<div class="package-empty">没有发现游戏包体<br><small>可以扫描磁盘或手动添加游戏目录</small></div>';
  } else {
    list.innerHTML = records.map((item, index) => {
      const caps = [
        item.valid ? '画质配置' : '目录已失效',
        item.performanceAvailable ? '性能 x64-3' : '标准启动',
        item.fpsAvailable ? '帧率可用' : '帧率待检测'
      ];
      const action = item.active
        ? '<button class="package-switch on" disabled>正在使用</button>'
        : item.valid
          ? `<button class="package-switch" data-switch-installation="${index}">切换到此包体</button>`
          : '<button class="package-switch" disabled>无法使用</button>';
      const remove = item.active
        ? ''
        : `<button class="package-remove" data-remove-installation="${index}">移除记录</button>`;
      return `
        <article class="package-installation ${item.platformId === 'fever' ? 'fever' : ''} ${item.active ? 'active' : ''} ${item.valid ? '' : 'invalid'}">
          <span class="package-installation-icon">${icon('folder')}</span>
          <div class="package-installation-info">
            <div class="package-installation-title">
              <b>${escapeHtml(item.platformLabel)}</b>
              <span class="package-badge">${item.platformId === 'fever' ? 'MRZH' : 'LIFEAFTER'}</span>
              ${item.active ? '<span class="package-current">当前使用</span>' : ''}
            </div>
            <p title="${escapeHtml(item.root)}">${escapeHtml(item.root)}</p>
            <div class="package-meta">
              <span>版本 <strong>${escapeHtml(item.version)}</strong></span>
              <span>${escapeHtml(item.sourceLabel)} · ${escapeHtml(item.folderHint)}</span>
              <span>最后使用 ${escapeHtml(formatLastUsed(item.lastUsedAt))}</span>
            </div>
            <div class="package-caps">${caps.map(value => `<span>${escapeHtml(value)}</span>`).join('')}</div>
          </div>
          <div class="package-installation-actions">${action}${remove}</div>
        </article>`;
    }).join('');
  }

  $$('[data-switch-installation]', list).forEach(button => {
    button.addEventListener('click', () =>
      switchGameInstallation(records[Number(button.dataset.switchInstallation)], button));
  });
  $$('[data-remove-installation]', list).forEach(button => {
    button.addEventListener('click', () =>
      removeGameInstallation(records[Number(button.dataset.removeInstallation)]));
  });
  renderPackageScanState();
}

function applyGameRootResult(result) {
  renderGameInstallations(result.installations);
  $('#gameRoot').textContent = result.root;
  $('#gamePlatformLabel').textContent =
    result.installation?.platformLabel || result.launchMode?.platformLabel || '游戏包体';
  $('#topStatus').textContent = '游戏已就绪';
  performanceModeAvailable = result.launchMode?.performanceAvailable === true;
  renderPerformanceMode();
  if (result.fpsStatus) renderFpsStatus(result.fpsStatus);
  nativeFpsStatus = null;
  loadNativeFpsStatus(true);
  const match = String(result.summary || '').match(/当前档位：([^/]+)/);
  const savedPreset = match?.[1].trim();
  const presetId = savedPreset === '挂机画质' ? '540p 25' : savedPreset;
  if (presets[presetId]) updatePreset(presetId);
}

async function addGameInstallation() {
  const result = await window.launcher.chooseGameRoot();
  if (result.ok) {
    applyGameRootResult(result);
    setPackageMenuOpen(false);
    setActivity(`已切换到${result.installation?.platformLabel || '游戏包体'}`, result.root);
  } else if (!result.canceled) {
    setActivity('目录添加失败', result.error, 'error');
  }
}

async function scanGameInstallations() {
  if (packageScanLoading) return;
  packageScanLoading = true;
  $('#scanGameRoots').disabled = true;
  renderPackageScanState();
  try {
    const result = await window.launcher.scanGameRoots();
    if (result.ok) {
      renderGameInstallations(result.data);
      const count = result.data.installations.filter(item => item.valid).length;
      setActivity('游戏包体扫描完成', `共记录 ${count} 个有效游戏包体`);
    } else {
      setActivity('游戏包体扫描失败', result.error, 'error');
    }
  } catch (error) {
    setActivity('游戏包体扫描失败', error?.message || String(error), 'error');
  } finally {
    packageScanLoading = false;
    $('#scanGameRoots').disabled = false;
    renderPackageScanState();
  }
}

async function switchGameInstallation(item, button) {
  if (!item?.valid || item.active) return;
  if (fpsStatus?.gameRunning) {
    setActivity('游戏运行中，暂时不能切换包体', '请完全退出游戏后再切换目录。', 'error');
    return;
  }
  button.disabled = true;
  button.textContent = '正在切换…';
  try {
    const result = await window.launcher.switchGameRoot(item.root);
    if (result.ok) {
      applyGameRootResult(result);
      setPackageMenuOpen(false);
      setActivity(`已切换到${result.installation.platformLabel}`, result.root);
    } else {
      setActivity('包体切换失败', result.error, 'error');
      renderGameInstallations(gameInstallations);
    }
  } catch (error) {
    setActivity('包体切换失败', error?.message || String(error), 'error');
    renderGameInstallations(gameInstallations);
  }
}

async function removeGameInstallation(item) {
  if (!item || item.active) return;
  const accepted = await confirmDialog(
    '移除目录记录？',
    `只会从启动器列表移除该记录，不会删除任何游戏文件。\n${item.root}`,
    '移除记录'
  );
  if (!accepted) return;
  const result = await window.launcher.removeGameRoot(item.root);
  if (result.ok) {
    renderGameInstallations(result.data);
    setActivity('目录记录已移除', item.root);
  } else {
    setActivity('无法移除目录记录', result.error, 'error');
  }
}

function formatPackageSize(bytes) {
  const value = Number(bytes || 0);
  if (!Number.isFinite(value) || value <= 0) return '未检测到';
  return value >= 1024 ** 3
    ? `${(value / 1024 ** 3).toFixed(2)} GB`
    : `${(value / 1024 ** 2).toFixed(1)} MB`;
}

function setBusy(value, activeButton) {
  if (busyButton && (!value || busyButton !== activeButton)) {
    busyButton.classList.remove('loading');
  }
  busy = value;
  $$('.button, .tool-tile, .row-run').forEach(button => button.disabled = value);
  if (value && activeButton) {
    busyButton = activeButton;
    busyButton.classList.add('loading');
  } else if (!value) {
    busyButton = null;
  }
  syncFpsActionAvailability();
  syncNativeFpsActionAvailability();
}

function fpsPresentation(preset) {
  if (preset.idle) {
    if (nativeFpsStatus?.state === 'native' && nativeFpsStatus.idleFrameAvailable && !nativeFpsStatus.updatePending) {
      return { title: '5 FPS', detail: '游戏内 5 FPS' };
    }
    return { title: '25 FPS', detail: '启用游戏内 5 FPS 后切换' };
  }
  if (preset.superExtreme) {
    if (!nativeFpsStatus) return { title: '最高 360 FPS', detail: '未启用游戏内四档时为 120 FPS' };
    if (nativeFpsStatus.state === 'native' && !nativeFpsStatus.updatePending) {
      return { title: '360 FPS', detail: '配置 360 FPS' };
    }
    if (nativeFpsStatus.state === 'partial') {
      if (nativeFpsNeedsOfficialRepair(nativeFpsStatus)) return { title: '需要修复', detail: '请用官方客户端修复游戏文件' };
      return { title: '需先恢复', detail: '请先恢复官方帧率' };
    }
    return { title: '120 FPS', detail: '未启用四档，配置 120 FPS' };
  }
  const native120 = preset.fps === '120 FPS';
  if (native120 && ['native', 'prototype'].includes(nativeFpsStatus?.state)) {
    return { title: '游戏内帧率', detail: '120 预设 · 优先保留游戏内高帧选择' };
  }
  if (!fpsStatus) return { title: preset.fps, detail: preset.fps };
  if (String(fpsStatus.state).startsWith('conditional-') && native120) {
    return {
      title: `实际 ${fpsStatus.target} FPS`,
      detail: `配置 120 · 实际 ${fpsStatus.target} FPS`
    };
  }
  if (String(fpsStatus.state).startsWith('legacy-')) {
    return {
      title: `实际 ${fpsStatus.target} FPS`,
      detail: `旧补丁全局强制 ${fpsStatus.target} FPS`
    };
  }
  return { title: preset.fps, detail: preset.fps };
}

function updatePreset(value) {
  const preset = presets[value] || presets['2K 120'];
  const fps = fpsPresentation(preset);
  $('#presetSelect').value = value;
  $('#resolutionLabel').textContent = preset.superExtreme ? '超极致画质' : preset.label;
  $('#fpsLabel').textContent = fps.title;
  $('#fpsLabel').hidden = preset.superExtreme === true;
  $('#presetSeparator').hidden = preset.superExtreme === true;
  $('#presetEmblem').hidden = preset.superExtreme !== true;
  $('#presetRecommendation').hidden = preset.superExtreme !== true;
  $('#resolutionValue').textContent = preset.resolution;
  $('#fpsValue').textContent = fps.detail;
  $$('.quality-tabs button').forEach(button => {
    button.classList.toggle('active', button.dataset.preset === value);
  });
  renderProcessSchedulingSummary();
  if (!$('#processSchedulingDrawer')?.hidden) {
    schedulingPreset = value;
    processSchedulingDraft = cloneProcessPolicy(processPolicyForPreset(value));
    renderProcessSchedulingDrawer();
  }
}

function presetForResolution(width, height, index) {
  const configured = index === 0 ? $('#mainPreset').value : $('#idlePreset').value;
  if (width && height) {
    const match = Object.entries(presets).find(([, value]) =>
      value.resolution.replaceAll(' ', '') === `${width}×${height}`);
    if (match) return presets[configured] || match[1];
  }
  return presets[configured] || presets['540p 25'];
}

function renderPlanRows() {
  const count = Number($('#idleCount').value);
  const mainPreset = $('#mainPreset').value;
  const idlePreset = $('#idlePreset').value;
  const rows = [{ name: '主号方案', preset: mainPreset, main: true }];
  for (let index = 0; index < count; index++) {
    rows.push({ name: `小号方案 ${index + 1}`, preset: idlePreset, main: false });
  }
  $('#planRows').innerHTML = rows.map((row, index) => {
    const info = presets[row.preset];
    const scheduling = processPolicySummary(processPolicyForPreset(row.preset));
    return `<div class="plan-row">
      <span class="row-icon">${icon('monitor')}</span>
      <span class="plan-name"><b>${row.name}</b><small>${escapeHtml(info.name || row.preset)} · ${info.tone} · ${escapeHtml(scheduling)}</small></span>
      <span class="plan-meta">${info.resolution}</span>
      <span class="plan-meta">${escapeHtml(fpsPresentation(info).detail)}</span>
      <button class="row-run" data-run-index="${index}" aria-label="启动${row.name}">${icon('play')}</button>
    </div>`;
  }).join('');

  $$('.row-run').forEach(button => {
    button.addEventListener('click', async () => {
      const index = Number(button.dataset.runIndex);
      const preset = index === 0 ? $('#mainPreset').value : $('#idlePreset').value;
      await applyPreset(preset, true, button, index === 0 ? 'main' : '');
    });
  });
}

function formatDuration(totalSeconds) {
  const total = Math.max(0, Number(totalSeconds) || 0);
  const hours = Math.floor(total / 3600);
  const minutes = Math.floor(total % 3600 / 60);
  const seconds = Math.floor(total % 60);
  return [hours, minutes, seconds].map(value => String(value).padStart(2, '0')).join(':');
}

function formatHistoryDuration(durationMs, compact = false) {
  const totalMinutes = Math.max(0, Math.floor((Number(durationMs) || 0) / 60000));
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  if (hours) return `${hours}小时${minutes}分`;
  if (minutes) return `${minutes}分钟`;
  return '不足1分钟';
}

function formatSessionTime(timestamp, active = false) {
  if (active) return '运行中';
  if (!timestamp) return '—';
  const date = new Date(timestamp);
  return date.toLocaleString('zh-CN', {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false
  });
}

function renderHistory(data) {
  const total = Number(data.totalDurationMs) || 0;
  const launches = Number(data.launchCount) || 0;
  $('#historyTotal').textContent = total ? formatHistoryDuration(total) : '0小时0分';
  $('#historyLaunches').textContent = `${launches}次`;
  $('#historyMostUsed').textContent = data.mostUsedAccount || '暂无';
  $('#historyAverage').textContent = data.averageDurationMs
    ? formatHistoryDuration(data.averageDurationMs)
    : '0分钟';

  const comparison = currentHistoryRange === 'total' ? '全部已记录会话' : '较上一周期';
  const durationDelta = Number(data.durationDeltaMs) || 0;
  const launchDelta = Number(data.launchDelta) || 0;
  $('#historyDurationDelta').textContent = total
    ? `${comparison}${currentHistoryRange === 'total' ? '' : ` ${durationDelta >= 0 ? '+' : '-'}${formatHistoryDuration(Math.abs(durationDelta), true)}`}`
    : '本周期暂无记录';
  $('#historyLaunchDelta').textContent = launches
    ? `${comparison}${currentHistoryRange === 'total' ? '' : ` ${launchDelta >= 0 ? '+' : ''}${launchDelta} 次`}`
    : '本周期暂无启动';
  $('#historyMostUsedShare').textContent = launches
    ? `占总时长 ${Math.round((Number(data.mostUsedShare) || 0) * 100)}%`
    : '等待首次检测';

  const accounts = data.accounts || [];
  $('#historyAccountCount').textContent = `${accounts.length} 个账号`;
  const maxDuration = Math.max(1, ...accounts.map(item => Number(item.durationMs) || 0));
  $('#accountRanking').innerHTML = accounts.length
    ? accounts.slice(0, 8).map((item, index) => `<div class="ranking-row">
        <span class="ranking-number">${index + 1}</span>
        <span class="ranking-account"><b>${escapeHtml(item.account)}</b><small>${item.launches} 次启动</small></span>
        <span class="ranking-track"><i style="width:${Math.max(3, item.durationMs / maxDuration * 100)}%"></i></span>
        <span class="ranking-time">${formatHistoryDuration(item.durationMs, true)}</span>
      </div>`).join('')
    : `<div class="history-empty">${icon('clock')}<b>还没有启动记录</b><span>检测到游戏进程后会自动开始统计</span></div>`;

  const recent = data.recent || [];
  $('#sessionRows').innerHTML = recent.length
    ? recent.map(session => `<div class="session-row">
        <span class="session-account"><i class="${session.active ? 'active' : ''}"></i><b>${escapeHtml(session.account || `实例_${session.pid}`)}</b></span>
        <span>${formatSessionTime(session.startedAt)}</span>
        <span>${formatSessionTime(session.endedAt, session.active)}</span>
        <span class="session-duration">${formatHistoryDuration(session.durationMs, true)}</span>
      </div>`).join('')
    : `<div class="history-empty">${icon('list')}<b>暂无会话</b><span>这里会列出最近 12 次启动</span></div>`;
}

async function loadHistory(range = currentHistoryRange, silent = false) {
  if (historyLoading) return;
  historyLoading = true;
  const result = await window.launcher.getHistory(range);
  historyLoading = false;
  if (result.ok) {
    lastHistoryRefresh = Date.now();
    renderHistory(result.data);
    if (!silent) setActivity(`已载入${({ day: '今日', week: '本周', month: '本月', total: '全部' })[range]}启动记录`);
  } else if (!silent) {
    setActivity('无法读取启动记录', result.error, 'error');
  }
}

function instanceName(item) {
  const name = String(item.name || '').trim();
  return !name || name === '主号' || /^小号\s*\d*$/u.test(name)
    ? `实例 ${Number(item.pid) || '—'}` : name;
}

function instanceMetrics(item) {
  const cpu = Math.max(0, Math.min(100, Number(item.cpuPercent) || 0));
  const memory = Math.max(0, Number(item.workingSetBytes) || 0) / 1073741824;
  const resolution = item.width && item.height ? `${Number(item.width)} × ${Number(item.height)}` : '等待窗口';
  return `<div class="instance-metrics">
    <div class="instance-metric"><small>窗口</small><strong>${escapeHtml(resolution)}</strong></div>
    <div class="instance-metric"><small>CPU</small><strong>${cpu.toFixed(0)}%</strong></div>
    <div class="instance-metric"><small>内存</small><strong>${memory.toFixed(1)} GB</strong></div>
    <div class="instance-metric"><small>运行时长</small><strong>${formatDuration(item.runningSeconds)}</strong></div>
  </div>`;
}

function renderAllInstances() {
  const focusPid = document.activeElement?.dataset?.primaryPid;
  $('#instancesDialogCount').textContent = `共 ${latestInstances.length} 个实例`;
  $('#allInstancesList').innerHTML = latestInstances.length ? latestInstances.map(item => {
    const pid = Number(item.pid) || 0;
    return `<article class="all-instance${item.isPrimary ? ' primary' : ''}">
      <div class="all-instance-identity">
        <span class="instance-avatar" aria-hidden="true"><svg viewBox="0 0 40 40"><circle cx="20" cy="14" r="6"/><path d="M8 37c0-8 4-13 12-13s12 5 12 13z"/></svg></span>
        <div class="all-instance-name"><div><b title="${escapeHtml(instanceName(item))}">${escapeHtml(instanceName(item))}</b>${item.isPrimary ? '<span class="primary-label">主号</span>' : ''}</div><small>PID ${pid}</small></div>
      </div>${instanceMetrics(item)}
      <div class="instance-action-slot">${item.isPrimary ? '' : `<button class="button secondary standard-button" data-primary-pid="${pid}" type="button">设为主号</button>`}</div></article>`;
  }).join('') : '<p class="notice-empty">当前没有运行中的游戏实例。</p>';
  $$('[data-primary-pid]', $('#allInstancesList')).forEach(button => button.addEventListener('click', async () => {
    button.disabled = true;
    try {
      const result = await window.launcher.setPrimaryInstance(Number(button.dataset.primaryPid));
      if (result.ok) { renderInstances(result.data); setActivity('主号已更新'); }
      else setActivity('无法设置主号', result.error, 'error');
    } catch (error) { setActivity('无法设置主号', error?.message || String(error), 'error'); }
    finally { if (button.isConnected) button.disabled = false; }
  }));
  if (focusPid) $(`[data-primary-pid="${Number(focusPid)}"]`, $('#allInstancesList'))?.focus();
}

function openInstancesDialog() {
  instanceDialogPreviousFocus = document.activeElement;
  renderAllInstances();
  $('#instancesModal').hidden = false;
  $('#dismissInstances').focus();
}

function closeInstancesDialog() {
  $('#instancesModal').hidden = true;
  instanceDialogPreviousFocus?.focus();
  instanceDialogPreviousFocus = null;
}

function renderInstances(payload) {
  latestInstances = Array.isArray(payload?.instances) ? payload.instances : [];
  $('#runningCount').textContent = latestInstances.length;
  $('#viewAllInstances').hidden = latestInstances.length === 0;
  const list = $('#instanceList');
  const primary = latestInstances.find(item => item.isPrimary);
  const visible = primary || (latestInstances.length === 1 ? latestInstances[0] : null);
  if (!latestInstances.length) {
    list.innerHTML = `<div class="empty-state">${icon('monitor')}<b>启动游戏后将自动显示</b><span>检测到的实例会显示在这里</span></div>`;
  } else if (!visible) {
    list.innerHTML = '<div class="empty-state"><b>尚未指定主号</b><span>选择“查看更多”，从当前实例中指定主号。</span></div>';
  } else {
    const scheduling = visible.scheduling;
    const policy = scheduling ? `<span class="instance-scheduling">${escapeHtml(scheduling.ok === false ? '调度失败' : processPolicySummary(scheduling))}</span>` : '';
    list.innerHTML = `<article class="instance-card"><div class="instance-head"><i></i><b>${escapeHtml(instanceName(visible))}</b><span>${primary ? '主号' : '当前实例'}</span>${policy}<code>PID ${Number(visible.pid) || 0}</code></div>${instanceMetrics(visible)}</article>`;
  }
  if (!$('#instancesModal').hidden) renderAllInstances();
}

async function refreshInstances(silent = true) {
  const result = await window.launcher.getInstances();
  if (result.ok) {
    renderInstances(result.data);
    if (currentView === 'history' && Date.now() - lastHistoryRefresh > 10000) {
      loadHistory(currentHistoryRange, true);
    }
    if (!silent) setActivity(`实例状态已刷新，共 ${result.data.instances.length} 个窗口`);
  } else if (!silent) {
    setActivity('无法读取实例状态', result.error, 'error');
  }
}

function setSwitchState(button, active, disabled = false) {
  if (!button) return;
  button.classList.toggle('active', Boolean(active));
  button.setAttribute('aria-pressed', String(Boolean(active)));
  button.disabled = disabled;
}

function formatPairingExpiry(timestamp) {
  if (!timestamp) return '服务开启后可配对';
  const remaining = Number(timestamp) - Date.now();
  if (remaining <= 0) return '配对码已过期，请刷新';
  return `有效至 ${new Date(timestamp).toLocaleTimeString('zh-CN', { hour12: false })}`;
}

function formatDeviceSeen(timestamp) {
  const elapsed = Date.now() - Number(timestamp || 0);
  if (elapsed < 60 * 1000) return '刚刚访问';
  if (elapsed < 60 * 60 * 1000) return `${Math.floor(elapsed / 60000)} 分钟前访问`;
  return new Date(timestamp).toLocaleString('zh-CN', {
    month: '2-digit',
    day: '2-digit',
    hour: '2-digit',
    minute: '2-digit',
    hour12: false
  });
}

function renderBackgroundState(state) {
  if (!state) return;
  backgroundState = state;
  const monitor = state.monitor || {};
  const server = state.server || {};
  setSwitchState($('#minimizeToTrayToggle'), state.minimizeToTray, backgroundLoading);
  setSwitchState($('#autoStartToggle'), state.autoStart, backgroundLoading);
  setSwitchState($('#lanEnabledToggle'), server.enabled, backgroundLoading);

  const intervalSeconds = Math.max(1, Math.round(Number(monitor.intervalMs || 15000) / 1000));
  $('#remoteGuardState').textContent = monitor.instanceCount
    ? `正在记录 ${monitor.instanceCount} 个实例`
    : '低功耗等待游戏';
  $('#remotePollMode').textContent = monitor.instanceCount
    ? `游戏运行 · 每 ${intervalSeconds} 秒`
    : `空闲等待 · 每 ${intervalSeconds} 秒`;
  $('#remoteRendererState').textContent = monitor.visible ? '前台使用中' : '已释放';
  $('#remoteClientCount').textContent = `${Number(server.clientCount || 0)} 个实时连接`;

  $('#remoteServerState').classList.toggle('online', Boolean(server.running));
  $('#remoteServerTitle').textContent = server.running ? '服务已开启' : '服务未开启';
  $('#remoteServerDetail').textContent = server.running
    ? `专用网络 · 端口 ${server.port} · 只读`
    : '开启后生成本机访问地址与临时配对码';
  $('#remoteUrl').textContent = server.url || '等待开启局域网服务';
  $('#copyRemoteUrl').disabled = !server.url;
  $('#openRemotePage').disabled = !server.running;
  $('#rotatePairingCode').disabled = !server.running;

  const code = String(server.pairingCode || '');
  $('#remotePairCode').textContent = code.length === 6
    ? `${code.slice(0, 3)} ${code.slice(3)}`
    : '--- ---';
  $('#remotePairCode').disabled = !server.running || code.length !== 6;
  $('#remotePairExpiry').textContent = formatPairingExpiry(server.pairingExpiresAt);
  $('#remoteQrCode').hidden = !state.qrDataUrl;
  $('#remoteQrPlaceholder').hidden = Boolean(state.qrDataUrl);
  if (state.qrDataUrl) $('#remoteQrCode').src = state.qrDataUrl;

  const devices = server.devices || [];
  $('#remoteDeviceCount').textContent = `${devices.length} 台`;
  $('#revokeAllDevices').disabled = !devices.length;
  $('#remoteDeviceList').innerHTML = devices.length
    ? devices.map(device => `<div class="remote-device">
      ${icon('phone')}
      <span><b>${escapeHtml(device.name)}</b><small>${escapeHtml(device.address || '局域网设备')} · ${formatDeviceSeen(device.lastSeenAt)}</small></span>
      <button data-revoke-device="${escapeHtml(device.id)}">撤销</button>
    </div>`).join('')
    : '<div class="remote-device-empty">还没有已授权设备</div>';
}

async function loadBackgroundState(silent = true) {
  if (backgroundLoading) return;
  backgroundLoading = true;
  try {
    const result = await window.launcher.getBackgroundState();
    renderBackgroundState(result);
    if (!silent) setActivity('后台与局域网状态已刷新');
  } catch (error) {
    if (!silent) setActivity('无法读取后台状态', error?.message || String(error), 'error');
  } finally {
    backgroundLoading = false;
    if (backgroundState) renderBackgroundState(backgroundState);
  }
}

async function updateBackgroundOption(key, value, label) {
  if (backgroundLoading) return;
  backgroundLoading = true;
  if (backgroundState) renderBackgroundState(backgroundState);
  try {
    const result = await window.launcher.setBackgroundOption(key, value);
    if (!result.ok) {
      setActivity(`${label}失败`, result.error, 'error');
      backgroundLoading = false;
      await loadBackgroundState(true);
      return;
    }
    renderBackgroundState(result.data);
    setActivity(`${label}已${value ? '开启' : '关闭'}`);
  } catch (error) {
    setActivity(`${label}失败`, error?.message || String(error), 'error');
  } finally {
    backgroundLoading = false;
    if (backgroundState) renderBackgroundState(backgroundState);
  }
}

async function applyPreset(preset, launch, button, role = '') {
  if (busy) return false;
  if (
    launch &&
    processSchedulingDraft &&
    schedulingPreset === preset &&
    !$('#processSchedulingDrawer')?.hidden
  ) {
    const saved = await persistProcessPolicy({ closeDrawer: false, announce: false });
    if (!saved) return false;
  }
  setBusy(true, button);
  const performanceMode = launch && isPerformanceModeActive();
  setActivity(
    launch
      ? `正在应用 ${preset} 并以${performanceMode ? '性能' : '标准'}模式启动…`
      : `正在应用 ${preset}…`
  );
  try {
    const result = await window.launcher.applyPreset(preset, launch, performanceMode, role);
    if (result.ok) {
      const fallback = preset === '超极致画质' && String(result.text || '').includes('帧率已回退至 120 FPS');
      setActivity(
        fallback ? `超极致画质已应用${launch ? '并启动' : ''}，帧率回退至 120 FPS` : launch
          ? `${preset} 已应用，游戏正以${performanceMode ? '性能' : '标准'}模式启动`
          : `${preset} 已应用`,
        result.text
      );
      setTimeout(() => refreshInstances(), 1600);
      return true;
    }
    setActivity('操作失败', result.error, 'error');
    return false;
  } catch (error) {
    setActivity('操作失败', error?.message || String(error), 'error');
    return false;
  } finally {
    setBusy(false, button);
  }
}

function isPerformanceModeActive() {
  return performanceModeAvailable && $('#performanceMode').checked;
}

function renderPerformanceMode() {
  const checkbox = $('#performanceMode');
  const status = $('#performanceModeStatus');
  checkbox.disabled = performanceModeLoading || !performanceModeAvailable;
  if (!performanceModeAvailable) {
    status.textContent = '未找到 x64-3 性能通道';
    status.dataset.state = 'unavailable';
  } else if (checkbox.checked) {
    status.textContent = '性能通道 · x64-3';
    status.dataset.state = 'performance';
  } else {
    status.textContent = '标准通道 · 根目录';
    status.dataset.state = 'standard';
  }
}

async function updatePerformanceMode(enabled) {
  if (performanceModeLoading) return;
  performanceModeLoading = true;
  renderPerformanceMode();
  try {
    const result = await window.launcher.setPerformanceMode(enabled);
    if (!result.ok) {
      $('#performanceMode').checked = !enabled;
      setActivity('性能启动模式切换失败', result.error, 'error');
      return;
    }
    setActivity(
      enabled ? '性能启动模式已开启' : '已切换为标准启动模式',
      enabled
        ? '启动游戏时将使用官方 Documents\\bin\\x64-3\\lifeafter.exe 通道'
        : '启动游戏时将使用游戏根目录 lifeafter.exe'
    );
  } catch (error) {
    $('#performanceMode').checked = !enabled;
    setActivity('性能启动模式切换失败', error?.message || String(error), 'error');
  } finally {
    performanceModeLoading = false;
    renderPerformanceMode();
  }
}

function confirmDialog(title, message, confirmText = '继续', formatted = false) {
  return new Promise(resolve => {
    const modal = $('#confirmModal');
    $('#modalTitle').textContent = title;
    window.dialogText.render($('#modalMessage'),message,formatted);
    $('[data-result="confirm"]', modal).textContent = confirmText;
    modal.hidden = false;
    const close = value => {
      modal.hidden = true;
      buttons.forEach(button => button.removeEventListener('click', handler));
      resolve(value);
    };
    const handler = event => close(event.currentTarget.dataset.result === 'confirm');
    const buttons = $$('[data-result]', modal);
    buttons.forEach(button => button.addEventListener('click', handler));
  });
}

async function runMultiLaunch() {
  if (busy) return;
  const count = Number($('#idleCount').value);
  const mainPreset = $('#mainPreset').value;
  const idlePreset = $('#idlePreset').value;
  const waitSeconds = Number($('#waitSeconds').value);
  const mode = $('#multiMode').value;
  const accepted = await confirmDialog(
    '启动多开方案',
    `将启动 1 个主号（${mainPreset}）和 ${count} 个小号（${presets[idlePreset]?.name || idlePreset}）。\n每个窗口之间将${mode === 'manual' ? '等待你确认' : `等待 ${waitSeconds} 秒`}。`,
    '开始启动'
  );
  if (!accepted) return;

  setBusy(true, $('#multiLaunchButton'));
  const sequence = [mainPreset, ...Array(count).fill(idlePreset)];
  for (let index = 0; index < sequence.length; index++) {
    setActivity(`正在启动窗口 ${index + 1}/${sequence.length} · ${presets[sequence[index]]?.name || sequence[index]}`);
    const result = await window.launcher.applyPreset(
      sequence[index],
      true,
      isPerformanceModeActive(),
      index === 0 ? 'main' : ''
    );
    if (!result.ok) {
      setBusy(false);
      setActivity(`窗口 ${index + 1} 启动失败`, result.error, 'error');
      return;
    }
    if (index < sequence.length - 1) {
      if (mode === 'manual') {
        const next = await confirmDialog(
          `窗口 ${index + 1} 已启动`,
          `请确认当前窗口画质显示正确，再继续写入 ${sequence[index + 1]} 并启动下一个窗口。`
        );
        if (!next) {
          setBusy(false);
          setActivity('已停止后续多开', `已完成 ${index + 1}/${sequence.length} 个窗口`);
          return;
        }
      } else {
        for (let remaining = waitSeconds; remaining > 0; remaining--) {
          setActivity(`窗口 ${index + 1} 已启动，${remaining} 秒后继续`);
          await new Promise(resolve => setTimeout(resolve, 1000));
        }
      }
    }
  }
  setBusy(false);
  setActivity(`多开完成，共启动 ${sequence.length} 个窗口`);
  setTimeout(() => refreshInstances(), 1800);
}

async function runTool(action, button) {
  const actions = {
    restoreLatest: ['正在恢复最近备份…', () => window.launcher.restoreLatest()],
    restoreFactory: ['正在恢复默认配置…', () => window.launcher.restoreFactory()],
    cleanBackups: ['正在清理普通备份…', () => window.launcher.cleanBackups()],
    openBackups: ['正在打开备份目录…', () => window.launcher.openBackups()],
    openLog: ['正在打开运行日志…', () => window.launcher.openLog()]
  };
  const config = actions[action];
  if (!config || busy) return;
  if (action.startsWith('restore') || action === 'cleanBackups') {
    const accepted = await confirmDialog(
      action === 'cleanBackups' ? '清理普通备份' : '恢复配置',
      action === 'cleanBackups' ? '将清理自动生成的普通备份，并保留默认恢复点。' : '配置文件将被替换，当前文件会先自动备份。',
      '确认执行'
    );
    if (!accepted) return;
  }
  setBusy(true, button);
  setActivity(config[0]);
  try {
    const result = await config[1]();
    result.ok ? setActivity('操作已完成', result.text || config[0]) : setActivity('操作失败', result.error, 'error');
  } catch (error) {
    setActivity('操作失败', error?.message || String(error), 'error');
  } finally {
    setBusy(false, button);
  }
}

function renderFpsTargetSelection() {
  $$('.fps-target').forEach(button => {
    const active = Number(button.dataset.fpsTarget) === selectedFpsTarget;
    button.classList.toggle('active', active);
    button.setAttribute('aria-checked', String(active));
  });
  const route = selectedFpsTarget === 120 ? '120 · 官方原版' : `120 → ${selectedFpsTarget}`;
  $('#fpsRouteTarget').textContent = route;
  $('#fpsHeroRule').textContent = selectedFpsTarget === 120
    ? '配置选择 120 FPS → 游戏官方原始 120 FPS'
    : `配置选择 120 FPS → 游戏实际 ${selectedFpsTarget} FPS`;
  $('#fpsLaunchHint').textContent = selectedFpsTarget === 120
    ? '恢复后，“2K 120”等预设继续使用官方 120 FPS；25/60 FPS 预设保持原标签。'
    : `选择“2K 120”等预设时，将显示“配置 120 · 实际 ${selectedFpsTarget}”；25/60 FPS 预设保持原标签。`;
  $('#applyFpsUnlock').textContent = selectedFpsTarget === 120
    ? '恢复官方原版帧率逻辑'
    : `应用 ${selectedFpsTarget} FPS 接管并备份`;
}

function renderFpsStatus(status) {
  fpsStatus = status?.ok === false ? null : status;
  const stateBadge = $('#fpsStateBadge');
  const packageState = $('#fpsPackageState');
  stateBadge.className = 'fps-state-badge';
  packageState.className = 'fps-package-state';

  if (!fpsStatus) {
    const error = status?.error || '无法读取帧率包体状态';
    stateBadge.classList.add('error');
    stateBadge.querySelector('b').textContent = '包体不可用';
    packageState.classList.add('error');
    packageState.querySelector('strong').textContent = '当前包体无法安全修改';
    packageState.querySelector('p').textContent = error;
    $('#fpsCurrentState').textContent = '不可用';
    $('#fpsPlatformLabel').textContent = '未识别';
    $('#fpsPlatformChip span').textContent = '游戏平台未识别';
    $('#fpsPlatformChip small').textContent = '写入已锁定';
    $('#fpsTargetPackageMeta').textContent = error;
    if ($('#fpsTargetPackageRole')) $('#fpsTargetPackageRole').textContent = '写入已锁定';
    if ($('#fpsRootPackageRole')) $('#fpsRootPackageRole').textContent = '只读保护';
    $('#fpsRootPackageMeta').textContent = '未执行根目录包体检测';
    $('#fpsCompatibilitySummary').textContent = '安全检查未通过，不会写入任何 NPK 文件。';
    $('#fpsBaselineState').textContent = '未检测';
    $('#fpsBackupCount').textContent = '未检测';
    $('#fpsPackagePath').textContent = error;
    syncFpsActionAvailability();
    renderFpsTargetSelection();
    updatePreset($('#presetSelect').value);
    renderPlanRows();
    return;
  }

  const legacy = String(fpsStatus.state).startsWith('legacy-');
  const nativeMode = fpsStatus.state === 'native-mode-active';
  const unknown = fpsStatus.state === 'unknown';
  const recoveryOnly = Boolean(fpsStatus.recoveryAvailable) && !fpsStatus.compatible;
  const safe = fpsStatus.compatible && !unknown;
  if (!safe || fpsStatus.gameRunning || legacy) {
    stateBadge.classList.add(safe ? 'warning' : 'error');
  }
  stateBadge.querySelector('b').textContent = recoveryOnly
    ? (fpsStatus.gameRunning ? '游戏运行中 · 恢复已锁定' : '已有接管状态 · 可用官方备份恢复')
    : fpsStatus.gameRunning
    ? '游戏运行中 · 已锁定写入'
    : legacy
      ? '检测到旧版全局强制补丁'
      : safe
        ? `当前已识别 · ${fpsStatus.stateLabel}`
        : nativeMode ? '游戏内档位已启用' : '包体版本或槽位不兼容';

  if (!safe) packageState.classList.add(recoveryOnly ? 'warning' : 'error');
  packageState.querySelector('strong').textContent = safe
    ? '当前包体已识别'
    : recoveryOnly
      ? '当前包体已锁定，仅可恢复'
    : nativeMode ? '请先恢复游戏内档位' : '当前包体拒绝写入';
  packageState.querySelector('p').textContent = recoveryOnly
    ? (fpsStatus.error || '安全校验已锁定写入；检测到可验证的官方原始 NPK 备份，可安全恢复。')
    : safe
    ? `NXPK v3 · SettingManager 安全校验通过 · ${fpsStatus.compatibilityLabel || '兼容档案已建立'}`
    : nativeMode ? fpsStatus.error : '版本锁、目标槽或槽外整包哈希未通过';
  const platformLabel = fpsStatus.platformLabel || '老PC包体';
  const gameVersion = fpsStatus.gameVersion || '版本号未知';
  $('#fpsPlatformLabel').textContent = `${platformLabel} · ${gameVersion}`;
  $('#fpsPlatformChip span').textContent = platformLabel;
  $('#fpsPlatformChip small').textContent = fpsStatus.knownProfile ? '已验证档案' : '自动兼容档案';
  $('#fpsTargetPackageMeta').textContent = recoveryOnly
    ? `${gameVersion} · ${formatPackageSize(fpsStatus.packageSize)} · 仅允许官方备份恢复`
    : `${gameVersion} · ${formatPackageSize(fpsStatus.packageSize)} · 仅此文件可写`;
  if ($('#fpsTargetPackageRole')) {
    $('#fpsTargetPackageRole').textContent = recoveryOnly ? '仅可恢复' : safe ? '可修改' : '写入已锁定';
  }
  if ($('#fpsRootPackageRole')) $('#fpsRootPackageRole').textContent = '只读保护';
  $('#fpsRootPackageMeta').textContent = fpsStatus.rootPackagePresent
    ? `${formatPackageSize(fpsStatus.rootPackageSize)} · 已识别并保持只读`
    : '当前安装未检测到根目录完整包 · 无写入行为';
  $('#fpsCompatibilitySummary').textContent = recoveryOnly
    ? `当前包体的新版结构暂不允许写入；已验证官方原始备份，可恢复至官方 120 FPS。${fpsStatus.recoveryPath ? `\n备份：${fpsStatus.recoveryPath}` : ''}`
    : fpsStatus.knownProfile
    ? `已命中 ${platformLabel} 的审核档案 ${String(fpsStatus.normalizedHash || '').slice(0, 16)}；更新后仍会重新校验。`
    : `新包体已通过 set_frame_rate 函数语义指纹、常量布局与返回逻辑校验，本机已自动生成隔离档案 ${fpsStatus.profileId || ''}。`;
  $('#fpsCurrentState').textContent = fpsStatus.stateLabel;
  $('#fpsBaselineState').textContent = recoveryOnly
    ? '官方原始备份已验证 · 允许恢复'
    : fpsStatus.baselineReady
    ? `永久保留 · ${platformLabel} 当前版本`
    : '首次应用时在游戏目录内创建';
  $('#fpsBaselineState').className = (fpsStatus.baselineReady || recoveryOnly) ? 'ok' : '';
  const transactionBackupCount = Number(
    fpsStatus.transactionBackupCount ??
    Math.max(0, Number(fpsStatus.backupCount || 0) - (fpsStatus.baselineReady ? 1 : 0))
  );
  $('#fpsBackupCount').textContent = fpsStatus.baselineReady
    ? transactionBackupCount === 1
      ? '1 份最新 + 1 份永久'
      : `${transactionBackupCount} 份事务 + 1 份永久`
    : `${transactionBackupCount} 份事务备份`;
  $('#fpsPackagePath').textContent = fpsStatus.packagePath;
  syncFpsActionAvailability();
  renderFpsTargetSelection();
  updatePreset($('#presetSelect').value);
  renderPlanRows();
}

async function loadFpsStatus(silent = false) {
  if (fpsStatusLoading) return;
  fpsStatusLoading = true;
  const refreshButton = $('#refreshFpsStatus');
  refreshButton?.classList.add('loading');
  syncFpsActionAvailability();
  try {
    const result = await window.launcher.getFpsStatus();
    renderFpsStatus(result.ok ? result.data : { ok: false, error: result.error });
    if (!silent) {
      result.ok
        ? setActivity('帧率包体状态已刷新', result.data.stateLabel)
        : setActivity('帧率包体状态不可用', result.error, 'error');
    }
  } catch (error) {
    const message = error?.message || String(error);
    renderFpsStatus({ ok: false, error: message });
    if (!silent) setActivity('帧率包体状态不可用', message, 'error');
  } finally {
    fpsStatusLoading = false;
    refreshButton?.classList.remove('loading');
    syncFpsActionAvailability();
  }
}

const nativeFpsRestoreStates = ['native', 'prototype', 'partial'];

function nativeFpsNeedsOfficialRepair(status) {
  // Official packages can still need a settings-only repair without a backup.
  return status?.restoreAvailable === false && nativeFpsRestoreStates.includes(status.state);
}

function nativeFpsStatusDetail(status) {
  if (status.updatePending) return '请先完成游戏更新并退出更新器，然后刷新状态。';
  if (status.relocatedRecovery && status.gameRunning) return '已找到匹配备份。请退出游戏和官方启动器，刷新后恢复官方帧率。';
  if (nativeFpsNeedsOfficialRepair(status)) {
    return status.gameRunning
      ? '请退出游戏，再用官方客户端修复游戏文件。'
      : '请用官方客户端修复游戏文件，然后刷新状态。';
  }
  return status.gameRunning ? '请先退出游戏和官方启动器，再安装或恢复。' : status.message;
}

function syncNativeFpsActionAvailability() {
  const state = nativeFpsStatus?.state;
  const stopped = nativeFpsStatus && !nativeFpsStatus.gameRunning && !nativeFpsStatus.updatePending;
  const canFollow = state === 'native' && nativeFpsStatus?.followAvailable === true;
  const canUpgradeIdle = state === 'native' && nativeFpsStatus?.idleFrameUpgradeAvailable === true;
  $('#applyNativeFps').textContent = canUpgradeIdle ? '启用游戏内 5 FPS'
    : canFollow ? '开启游戏更新提醒' : '启用 / 重新适配';
  $('#applyNativeFps').disabled = busy || nativeFpsStatusLoading || !stopped ||
    (!canFollow && !canUpgradeIdle && !['official', 'prototype'].includes(state)) || nativeFpsStatus?.applyAvailable === false;
  $('#restoreNativeFps').disabled = busy || nativeFpsStatusLoading || !stopped ||
    !nativeFpsRestoreStates.includes(state) || nativeFpsStatus?.restoreAvailable === false;
  $('#repairNativeFpsStartup').disabled = busy || nativeFpsStatusLoading ||
    nativeFpsStatus?.gameRunning === true || nativeFpsStatus?.updatePending === true ||
    nativeFpsNeedsOfficialRepair(nativeFpsStatus);
  $('#refreshNativeFps').disabled = busy || nativeFpsStatusLoading;
}

function renderNativeFpsStatus(status) {
  nativeFpsStatus = status?.ok === false ? null : status;
  const badge = $('#nativeFpsBadge');
  const panel = $('#nativeFpsState');
  badge.className = 'fps-state-badge';
  panel.className = 'fps-package-state';
  if (!nativeFpsStatus) {
    badge.classList.add('error'); panel.classList.add('error');
    badge.querySelector('b').textContent = '当前包体不可用';
    panel.querySelector('strong').textContent = '无法启用游戏内档位';
    panel.querySelector('p').textContent = status?.error || '请选择兼容的游戏目录。';
    $('#nativeFpsBackupPath').textContent = '备份路径以当前安装模式为准。';
  } else {
    const state = nativeFpsStatus.state;
    const labels = { official: '可启用', prototype: '检测到实验版', native: nativeFpsStatus.idleFrameAvailable ? '5 FPS 与高帧已启用' : '四档已启用', partial: '需要恢复', legacy: '请先恢复接管模式' };
    const needsRepair = nativeFpsNeedsOfficialRepair(nativeFpsStatus);
    const label = needsRepair ? '无匹配备份' : (labels[state] || '状态未知');
    badge.querySelector('b').textContent = nativeFpsStatus.gameRunning ? '游戏运行中'
      : nativeFpsStatus.updatePending ? '更新待处理' : label;
    if (needsRepair || state === 'partial' || state === 'legacy' || nativeFpsStatus.gameRunning || nativeFpsStatus.updatePending) badge.classList.add('warning');
    panel.querySelector('strong').textContent = nativeFpsStatus.updatePending ? '请先处理游戏更新' : label;
    panel.querySelector('p').textContent = nativeFpsStatusDetail(nativeFpsStatus);
    $('#nativeFpsBackupPath').textContent = nativeFpsStatus.backupDirectory || '备份路径以当前安装模式为准。';
  }
  syncNativeFpsActionAvailability();
  updatePreset($('#presetSelect').value);
  renderPlanRows();
}

async function loadNativeFpsStatus(silent = false) {
  if (nativeFpsStatusLoading) return;
  nativeFpsStatusLoading = true;
  $('#refreshNativeFps').classList.add('loading');
  syncNativeFpsActionAvailability();
  try {
    const result = await window.launcher.getNativeFpsStatus();
    renderNativeFpsStatus(result.ok ? result.data : { ok: false, error: result.error });
    if (!silent) result.ok ? setActivity('游戏内帧率状态已刷新', nativeFpsStatusDetail(result.data))
      : setActivity('游戏内帧率状态不可用', result.error, 'error');
  } catch (error) {
    const message = error?.message || String(error);
    renderNativeFpsStatus({ ok: false, error: message });
    if (!silent) setActivity('游戏内帧率状态不可用', message, 'error');
  } finally {
    nativeFpsStatusLoading = false;
    $('#refreshNativeFps').classList.remove('loading');
    syncNativeFpsActionAvailability();
  }
}

async function applyNativeFps(button, restoring = false) {
  if (busy || !nativeFpsStatus) return;
  if (!restoring && !(await ensureFpsConsent())) return;
  if (!restoring && !(await presentNotices(false, true))) return;
  if (restoring && !(await confirmDialog('恢复官方帧率', '将先备份当前包体，再恢复官方帧率。\n> info 已选的新增档位会切回 **120 帧**。', '备份并恢复', true))) return;
  setBusy(true, button);
  setActivity(restoring ? '正在备份并恢复官方帧率…' : '正在检测并适配游戏内帧率…', '正在校验游戏文件并备份，请保持启动器开启');
  try {
    const result = restoring ? await window.launcher.restoreNativeFps() : await window.launcher.applyNativeFps();
    result.ok ? setActivity(restoring ? '官方帧率已恢复' : '游戏内帧率已更新', result.data.message)
      : setActivity('帧率操作失败', result.error, 'error');
    await loadNativeFpsStatus(true);
    await loadFpsStatus(true);
  } catch (error) {
    setActivity('帧率操作失败', error?.message || String(error), 'error');
    await loadNativeFpsStatus(true);
  } finally { setBusy(false, button); }
}

async function repairNativeFpsStartup(button) {
  if (busy) return;
  setBusy(true, button);
  setActivity('正在修复高帧黑屏…', '将备份当前状态，并在校验通过后恢复官方帧率');
  try {
    const result = await window.launcher.repairNativeFpsStartup();
    result.ok ? setActivity('黑屏修复检查完成', result.data.message)
      : setActivity('无法自动修复黑屏', result.error, 'error');
    await loadNativeFpsStatus(true);
  } catch (error) {
    setActivity('无法自动修复黑屏', error?.message || String(error), 'error');
  } finally { setBusy(false, button); }
}

async function chooseFpsTarget(target) {
  selectedFpsTarget = target;
  renderFpsTargetSelection();
  await window.launcher.saveFpsTarget(target);
}

async function applySelectedFpsTarget(button) {
  if (busy || !fpsStatus) return;
  const restoring = selectedFpsTarget === 120;
  if (!restoring && !(await ensureFpsConsent())) return;
  if (!restoring && !(await presentNotices(false, true))) return;
  const accepted = await confirmDialog(
    restoring ? '恢复官方帧率逻辑' : `接管 120 FPS 档为 ${selectedFpsTarget} FPS`,
    restoring
      ? '启动器会先完整备份当前 NPK，再恢复官方原始槽位并校验整包 SHA-256。成功后只保留最新事务备份，官方初始还原点永久保留。请确认游戏已经完全退出。'
      : `只有原生 120 FPS 档会被替换为 ${selectedFpsTarget} FPS，25/30/40/50/60/90 保持原样。\n启动器会先创建完整 NPK 事务备份；成功后自动清理更早备份，官方初始还原点永久保留。`,
    restoring ? '备份并恢复' : '备份并应用'
  );
  if (!accepted) return;
  setBusy(true, button);
  setActivity(
    restoring ? '正在创建完整备份并恢复官方帧率…' : `正在创建完整备份并应用 ${selectedFpsTarget} FPS 接管…`,
    '正在处理约 323 MB 的游戏包，请保持启动器开启'
  );
  try {
    const result = restoring
      ? await window.launcher.restoreFpsUnlock()
      : await window.launcher.applyFpsUnlock(selectedFpsTarget);
    if (result.ok) {
      setActivity(restoring ? '官方帧率逻辑已恢复' : `120 FPS 档已接管为 ${selectedFpsTarget} FPS`, result.text);
    } else {
      setActivity('帧率补丁操作失败', result.error, 'error');
    }
    await loadFpsStatus(true);
  } catch (error) {
    setActivity('帧率补丁操作失败', error?.message || String(error), 'error');
    await loadFpsStatus(true);
  } finally {
    setBusy(false, button);
  }
}

async function cleanFpsTransactionBackups(button) {
  if (busy || !fpsStatus?.baselineReady) return;
  const transactionBackupCount = Number(fpsStatus.transactionBackupCount || 0);

  const accepted = await confirmDialog(
    '清理冗余帧率备份',
    transactionBackupCount > 0
      ? `将删除 ${transactionBackupCount} 份事务备份，仅保留经过 SHA-256 验证的官方初始还原点。\n该官方还原点不会被删除。`
      : '当前没有事务备份。启动器仍会重新验证官方初始还原点，且不会删除该还原点。',
    '确认清理'
  );
  if (!accepted) return;

  setBusy(true, button);
  setActivity('正在验证官方还原点并清理事务备份…');
  try {
    const result = await window.launcher.cleanFpsBackups();
    result.ok
      ? setActivity('冗余帧率备份已清理', result.text)
      : setActivity('帧率备份清理失败', result.error, 'error');
    await loadFpsStatus(true);
  } catch (error) {
    setActivity('帧率备份清理失败', error?.message || String(error), 'error');
    await loadFpsStatus(true);
  } finally {
    setBusy(false, button);
  }
}

let noticeShowing = false;
let noticeRefreshRequested = false;
document.addEventListener('keydown', event => {
  const modal = [$('#noticeModal'), $('#fpsConsentModal'), $('#updateDeclinedModal'), $('#updatePromptModal'), $('#archiveNoticeModal'), $('#instancesModal')].find(element => !element.hidden);
  if (!modal) return;
  if (event.key === 'Escape') {
    const close = { fpsConsentModal: '#fpsConsentDecline', noticeModal: '#noticeLater',
      updatePromptModal: '#postponeUpdate', updateDeclinedModal: '#returnToUpdate',
      archiveNoticeModal: '#closeArchiveNotice', instancesModal: '#closeInstances' }[modal.id];
    event.preventDefault(); modal.querySelector(close).click();
  }
  if (event.key === 'Tab') {
    const controls = [...modal.querySelectorAll('button:not(:disabled), input, [tabindex="0"]')].filter(element => element.getClientRects().length);
    const first = controls[0]; const last = controls.at(-1);
    if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
    else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
  }
});
async function presentNotices(history = false, requireConsent = false, selectedKey = '') {
  if (noticeShowing) { if (!history && !requireConsent) noticeRefreshRequested = true; return false; }
  noticeShowing = true;
  try {
    const response = await window.launcher.getNotices(history, requireConsent);
    if (!response.ok) return false;
    if (history && !response.messages.length) { setActivity('暂无有效公告', '已过期公告不会展示'); return true; }
    const messages = selectedKey ? response.messages.filter(item => `${item.id}:${item.version}:${item.digest}` === selectedKey) : response.messages;
    if (selectedKey && !messages.length) { setActivity('公告已更新，请重新查看'); return false; }
    for (const item of messages) {
      if (requireConsent && item.type !== 'disclaimer') continue;
      const accepted = await new Promise(resolve => {
        const modal = $('#noticeModal'); const check = $('#noticeCheck'); const confirm = $('#noticeConfirm');
        const consent = item.type === 'disclaimer'; const previous = document.activeElement;
        $('#noticeTitle').textContent = item.title; window.dialogText.notice($('#noticeBody'),item.body);
        $('#noticeAgreement').hidden = !consent; check.checked = false; confirm.disabled = consent;
        confirm.textContent = consent ? '同意并继续' : '我知道了'; modal.hidden = false;
        modal.querySelector('.notice-dialog-content').scrollTop = 0;
        window.launcher.noticePresented(item);
        (consent ? check : confirm).focus();
        const finish = result => { modal.hidden = true; check.onchange = confirm.onclick = $('#noticeLater').onclick = null; previous?.focus(); resolve(result); };
        check.onchange = () => { confirm.disabled = consent && !check.checked; };
        $('#noticeLater').onclick = () => finish(false);
        confirm.onclick = async () => {
          confirm.disabled = true;
          try {
            const result = await window.launcher.acknowledgeNotice({ id: item.id, version: item.version, digest: item.digest, agreed: consent && check.checked });
            if (result.ok) finish(true); else { setActivity('公告确认失败', result.error, 'error'); confirm.disabled = false; }
          } catch (error) { setActivity('公告确认失败', error.message, 'error'); confirm.disabled = false; }
        };
      });
      if (!accepted && requireConsent) return false;
    }
    return true;
  } finally {
    noticeShowing = false;
    if (noticeRefreshRequested) { noticeRefreshRequested = false; queueMicrotask(() => presentNotices().catch(() => {})); }
    else maybeShowInstalledUpdate(updateState);
  }
}
function noticeKey(item) { return `${item.id}:${item.version}:${item.digest}`; }

function noticeRow(item, archived = false) {
  const date = item.startsAt ? new Date(item.startsAt).toLocaleDateString('zh-CN') :
    item.expiresAt ? `有效至 ${new Date(item.expiresAt).toLocaleDateString('zh-CN')}` : '';
  const badge = item.hotfix ? '<span class="dev-tag">'+(item.hotfix==='updater'?'更新器':'热更新')+' #'+Number(item.version)+'</span> ' : '';
  const marker = archived && !item.active ? ' · 已结束' : '';
  return `<button class="notice-row" type="button" data-notice-key="${escapeHtml(noticeKey(item))}" data-archived="${archived ? '1' : '0'}">
    <span class="notice-row-icon">${icon(item.hotfix?'refresh':item.type === 'notice' ? 'bell' : 'shield')}</span>
    <span class="notice-row-copy"><b>${badge}${escapeHtml(item.title)}${marker}</b><small>${escapeHtml(window.dialogText.preview(item.body))}</small></span>
    <time>${escapeHtml(date)}</time></button>`;
}

function openArchivedNotice(item) {
  const modal = $('#archiveNoticeModal');
  const previous = document.activeElement;
  $('#archiveNoticeTitle').textContent = (item.hotfix ? (item.hotfix==='updater'?'更新器':'热更新')+' #'+item.version+' · ':'')+item.title;
  window.dialogText.notice($('#archiveNoticeBody'),item.body);
  modal.hidden = false;
  modal.querySelector('.notice-dialog-content').scrollTop = 0;
  $('#closeArchiveNotice').focus();
  $('#closeArchiveNotice').onclick = () => { modal.hidden = true; previous?.focus(); };
}

async function refreshNoticeLists() {
  const current = await window.launcher.getNotices(true);
  const history = window.launcher.getNoticeArchive ? await window.launcher.getNoticeArchive() : { ok: true, messages: current.messages || [] };
  const hotfix=await window.launcher.hotfixNotices?.().catch(()=>[])||[];
  const active = [...hotfix.slice(0,3),...(current.ok && Array.isArray(current.messages) ? current.messages : [])];
  latestNoticeArchive = [...hotfix,...(history.ok && Array.isArray(history.messages) ? history.messages : [])];
  $('#homeNoticeList').innerHTML = active.length ? active.map(item => noticeRow(item)).join('') :
    '<p class="notice-empty">暂无有效公告。离线时会显示上次验证通过的内容。</p>';
  $('#noticeArchiveList').innerHTML = latestNoticeArchive.length ? latestNoticeArchive.map(item => noticeRow(item, true)).join('') :
    '<p class="notice-empty">暂无公告记录。收到并验证公告后会保存在本机。</p>';
  $$('[data-notice-key]', $('#homeNoticeList')).forEach(button => button.addEventListener('click', () => { const entry=active.find(a=>a.hotfix && noticeKey(a)===button.dataset.noticeKey); if(entry)openArchivedNotice(entry);else presentNotices(true,false,button.dataset.noticeKey); }));
  $$('[data-notice-key]', $('#noticeArchiveList')).forEach(button => button.addEventListener('click', () => {
    const item = latestNoticeArchive.find(entry => noticeKey(entry) === button.dataset.noticeKey);
    if (!item) return;
    if (item.active && !item.hotfix) presentNotices(true, false, noticeKey(item));
    else openArchivedNotice(item);
  }));
}

$('#noticeHistory').addEventListener('click', () => presentNotices(true));
window.addEventListener('focus', () => presentNotices().catch(() => {}));
const unsubscribeNotices = window.launcher.onNoticesUpdated(() => {
  refreshNoticeLists().catch(() => {});
  presentNotices().catch(() => {});
});
queueMicrotask(() => { refreshNoticeLists().catch(() => {}); presentNotices().catch(() => {}); });

let fpsConsentRequest = null;
async function ensureFpsConsent() {
  if (fpsConsentRequest) return fpsConsentRequest;
  fpsConsentRequest = (async () => {
    const status = await window.launcher.getFpsConsent();
    if (!status.ok) { setActivity('无法读取免责声明确认状态', status.error, 'error'); return false; }
    if (status.data?.accepted) return true;
    return new Promise(resolve => {
      const modal = $('#fpsConsentModal');
      const check = $('#fpsConsentCheck');
      const accept = $('#fpsConsentAccept');
      const decline = $('#fpsConsentDecline');
      const previous = document.activeElement;
      check.checked = false; accept.disabled = true; modal.hidden = false; check.focus();
      const finish = value => {
        modal.hidden = true; check.onchange = accept.onclick = decline.onclick = null;
        previous?.focus(); resolve(value);
      };
      check.onchange = () => { accept.disabled = !check.checked; };
      decline.onclick = () => finish(false);
      accept.onclick = async () => {
        accept.disabled = true;
        try {
          const result = await window.launcher.acceptFpsConsent('2026-10-06-v1');
          if (result.ok) finish(true);
          else { setActivity('确认未保存', result.error, 'error'); accept.disabled = false; }
        } catch (error) { setActivity('确认未保存', error.message, 'error'); accept.disabled = false; }
      };
    });
  })();
  try { return await fpsConsentRequest; } finally { fpsConsentRequest = null; }
}

function switchView(view) {
  setPackageMenuOpen(false);
  currentView = view;
  $('.main').dataset.page=view;
  $('#mediaView').classList.toggle('active', view === 'media');
  $('.main').classList.toggle('media-mode', view === 'media');
  window.mediaViewChanged(view === 'media');
  $$('.nav-item').forEach(item => item.classList.toggle('active', item.dataset.view === view));
  $('#launchView').classList.toggle('active', view === 'launch');
  $('#multiView').classList.toggle('active', view === 'multi');
  $('#messagesView').classList.toggle('active', view === 'messages');
  $('#historyView').classList.toggle('active', view === 'history');
  $('#fpsView').classList.toggle('active', view === 'fps');
  $('#legacyFpsView').classList.toggle('active', view === 'legacyFps');
  $('#remoteView').classList.toggle('active', view === 'remote');
  $('#toolsView').classList.toggle('active', view === 'tools');
  $('.main').classList.toggle('history-mode', view === 'history');
  $('.main').classList.toggle('remote-mode', view === 'remote');
  const fpsMode = view === 'fps' || view === 'legacyFps';
  $('#heroEyebrow').textContent = fpsMode ? 'LIFEAFTER · FRAME ROUTING' : 'LIFEAFTER · GRAPHICS';
  const viewCopy = {
    launch: ['启动', '选择画质预设，准备好后进入明日之后。'],
    multi: ['多开', '为主号与挂机账号分别选择画质和调度策略。'],
    media: ['个性化', '自定义头像、主页和营地名片。'],
    fps: ['帧率解锁', '保留原有低帧与中帧配置，独立选择高帧目标。'],
    legacyFps: ['接管解锁模式', '开发者兼容模式：修改原有 120 FPS 档的实际目标。'],
    tools: ['工具', '配置备份、运行日志与恢复工具。'],
    messages: ['消息与更新', '查看公告、版本状态与更新内容。']
  };
  const [title, description] = viewCopy[view] || viewCopy.launch;
  $('#heroTitle').textContent = title;
  $('#heroDescription').textContent = description;
  const location = $('#chooseRootButton');
  (view === 'launch' ? $('#homeGamePathSlot') : $('#heroPathSlot')).append(location);
  location.hidden = fpsMode || view === 'messages';
  $('#fpsTakeoverPill').hidden = view !== 'legacyFps';
  $('.main').scrollTo({ top: 0, behavior: 'instant' });
  if (view === 'messages') {
    refreshNoticeLists().catch(() => {});
    detectDownload();
  }
  if (view === 'history') loadHistory(currentHistoryRange, true);
  if (view === 'fps') loadNativeFpsStatus(true);
  if (view === 'legacyFps') { loadFpsStatus(true); ensureFpsConsent().catch(error => setActivity('免责声明加载失败', error.message, 'error')); }
  if (view === 'remote') loadBackgroundState(true);
}

async function initialize() {
  unsubscribeBackupMigration = window.launcher.onBackupMigration?.(state => {
    if (state.state === 'migrating' && state.files) setActivity('正在迁移游戏备份', `正在校验 ${state.files} 个备份文件，请稍候。`);
    else if (state.state === 'error') setActivity('游戏备份迁移未完成', state.error, 'error');
    else if (state.state === 'complete' && state.files) setActivity('游戏备份迁移完成', '原备份已保留。');
  });
  updatePreset('2K 120');
  renderPlanRows();
  const result = await window.launcher.init();
  if (!result.ok) {
    setActivity('本地后台连接失败', result.error, 'error');
    return;
  }
  processSchedulingState = result.processScheduling || processSchedulingState;
  renderProcessSchedulingSummary();
  renderPlanRows();
  $('#gameRoot').textContent = result.root || '点击选择游戏目录';
  renderGameInstallations(result.installations);
  $('#topStatus').textContent = result.root ? '游戏已就绪' : '等待配置';
  renderInstances(result.instances);
  renderHistoryRecordingState(result.historyEnabled);
  renderUpdateState(result.update);
  renderBackgroundState(result.background);
  performanceModeAvailable = result.launchMode?.performanceAvailable === true;
  $('#performanceMode').checked = result.performanceMode !== false;
  renderPerformanceMode();
  selectedFpsTarget = [120, 180, 240, 300].includes(Number(result.fpsTargetPreference))
    ? Number(result.fpsTargetPreference)
    : 180;
  renderFpsStatus(result.fpsStatus || { ok: false, error: '未返回帧率包体状态' });
  if (result.root) loadNativeFpsStatus(true);
  const match = String(result.summary || '').match(/当前档位：([^/]+)/);
  const savedPreset = match?.[1].trim();
  const presetId = savedPreset === '挂机画质' ? '540p 25' : savedPreset;
  if (presets[presetId]) updatePreset(presetId);
  setActivity(result.root ? '游戏环境检测通过，可以启动' : '请先选择游戏目录', result.summary);
  unsubscribeInstances = window.launcher.onInstancesUpdated?.(payload => {
    renderInstances(payload);
    const count = payload?.instances?.length || 0;
    $('#topStatus').textContent = count ? `后台记录中 · ${count} 个实例` : '游戏已就绪';
    if (currentView === 'history' && Date.now() - lastHistoryRefresh > 10000) {
      loadHistory(currentHistoryRange, true);
    }
    if (currentView === 'remote') loadBackgroundState(true);
  });
  unsubscribeBackground = window.launcher.onBackgroundUpdated?.(state => {
    renderBackgroundState(state);
  });
  unsubscribeUpdate = window.launcher.onUpdateState?.(state => {
    const checked = updateState?.phase === 'checking' && state.phase !== 'checking';
    renderUpdateState(state);
    if (checked && $('#messagesView').classList.contains('active')) detectDownload();
  });
}

$$('.nav-item').forEach(item => item.addEventListener('click', () => switchView(item.dataset.view)));
$('#presetSelect').addEventListener('change', event => updatePreset(event.target.value));
$$('.quality-tabs button').forEach(button => button.addEventListener('click', () => updatePreset(button.dataset.preset)));
$('#openProcessScheduling').addEventListener('click', openProcessScheduling);
$('#closeProcessScheduling').addEventListener('click', closeProcessScheduling);
$('#saveProcessPolicy').addEventListener('click', saveProcessPolicy);
$('#resetProcessPolicy').addEventListener('click', async () => {
  processSchedulingDraft = cloneProcessPolicy(
    recommendedProcessPolicies[schedulingPreset] || recommendedProcessPolicies['540p 60']
  );
  renderProcessSchedulingDrawer();
  await persistProcessPolicy({ closeDrawer: false });
});
$$('#priorityOptions button').forEach(button => {
  button.addEventListener('click', async () => {
    if (!processSchedulingDraft) return;
    processSchedulingDraft.priority = button.dataset.priority;
    renderProcessSchedulingDrawer();
    await persistProcessPolicy({ closeDrawer: false });
  });
});
$$('#cpuModeOptions button').forEach(button => {
  button.addEventListener('click', async () => {
    if (!processSchedulingDraft || button.disabled) return;
    const previouslySelected = [...selectedCpuSetIds()];
    processSchedulingDraft.cpuMode = button.dataset.cpuMode;
    if (processSchedulingDraft.cpuMode === 'custom' && !processSchedulingDraft.cpuSetIds.length) {
      processSchedulingDraft.cpuSetIds = previouslySelected.length
        ? previouslySelected
        : (processSchedulingState.topology?.cpuSets || []).map(item => Number(item.id));
    }
    renderProcessSchedulingDrawer();
    if (processSchedulingDraft.cpuMode !== 'custom') {
      await persistProcessPolicy({ closeDrawer: false });
    }
  });
});
$('#excludeCpu0').addEventListener('change', async event => {
  if (!processSchedulingDraft || processSchedulingSaving) return;
  const enabled = event.currentTarget.checked;
  if (enabled && processSchedulingDraft.cpuMode === 'custom') {
    const remaining = withoutCpu0(processSchedulingDraft.cpuSetIds || []);
    if (!remaining.length) {
      event.currentTarget.checked = false;
      setActivity('无法排除 CPU 0', '自定义核心列表至少需要保留一个其他逻辑处理器', 'error');
      renderProcessSchedulingDrawer();
      return;
    }
    processSchedulingDraft.cpuSetIds = remaining;
  }
  processSchedulingDraft.excludeCpu0 = enabled;
  renderProcessSchedulingDrawer();
  await persistProcessPolicy({ closeDrawer: false });
});
$('#toggleTopologyDetails').addEventListener('click', event => {
  topologyDetailsOpen = !topologyDetailsOpen;
  event.currentTarget.classList.toggle('open', topologyDetailsOpen);
  renderTopologyGroups();
});
$('#mainPreset').addEventListener('change', renderPlanRows);
$('#idlePreset').addEventListener('change', renderPlanRows);
$('#idleCount').addEventListener('change', renderPlanRows);
$('#historyEnabled').addEventListener('change', event =>
  updateHistoryRecording(event.currentTarget.checked));
$('#updateFrequency').addEventListener('change', event =>
  setUpdateFrequency(event.currentTarget.value));
$('#updateSource').addEventListener('change', event =>
  setUpdateSource(event.currentTarget.value));
$('#detectDownload').addEventListener('click', () => detectDownload(true));
$('.thread-options').addEventListener('click', async event => {
  const count = Number(event.target.dataset.threads);
  if (!count) return;
  try {
    const result = await window.launcher.setCnbThreads(count);
    if (!result.ok) throw Error(result.error);
    renderUpdateState(result.data);
    setActivity('CNB 下载线程已调整', count + ' 线程，下次下载生效');
  } catch (error) { setActivity('无法修改线程数', error.message, 'error'); }
});
$('#checkForUpdates').addEventListener('click', checkForUpdatesNow);
$('#postponeUpdate').addEventListener('click', showUpdateDeclinedWarning);
$('#returnToUpdate').addEventListener('click', returnToUpdatePrompt);
$('#acknowledgePostpone').addEventListener('click', acknowledgePostponedUpdate);
$('#confirmUpdate').addEventListener('click', acceptInstalledUpdate);

$('#chooseRootButton').addEventListener('click', () => setPackageMenuOpen(!packageMenuOpen));
$('#packageMenuBackdrop').addEventListener('click', () => setPackageMenuOpen(false));
$('#addGameRoot').addEventListener('click', addGameInstallation);
$('#scanGameRoots').addEventListener('click', scanGameInstallations);
document.addEventListener('keydown', event => {
  if (event.key === 'Escape' && packageMenuOpen) setPackageMenuOpen(false);
  if (event.key === 'Escape' && !$('#processSchedulingDrawer').hidden) {
    closeProcessScheduling();
  }
});

$('#applyButton').addEventListener('click', event => applyPreset($('#presetSelect').value, false, event.currentTarget));
$('#applyLaunchButton').addEventListener('click', event => applyPreset($('#presetSelect').value, true, event.currentTarget, latestInstances.length ? '' : 'main'));
$('#performanceMode').addEventListener('change', event => updatePerformanceMode(event.currentTarget.checked));
$('#multiLaunchButton').addEventListener('click', runMultiLaunch);
$('#refreshInstances').addEventListener('click', () => refreshInstances(false));
$('#viewAllInstances').addEventListener('click', openInstancesDialog);
$('#dismissInstances').addEventListener('click', closeInstancesDialog);
$('#closeInstances').addEventListener('click', closeInstancesDialog);
$('#instancesModal').addEventListener('click', event => { if (event.target.id === 'instancesModal') closeInstancesDialog(); });
$('#openMessages').addEventListener('click', () => switchView('messages'));
$$('.range-tabs button').forEach(button => button.addEventListener('click', () => {
  currentHistoryRange = button.dataset.range;
  $$('.range-tabs button').forEach(item => item.classList.toggle('active', item === button));
  loadHistory(currentHistoryRange);
}));
$('#exportHistory').addEventListener('click', async () => {
  const result = await window.launcher.exportHistory(currentHistoryRange);
  if (result.ok) setActivity('启动记录已导出', result.path);
  else if (!result.canceled) setActivity('导出失败', result.error, 'error');
});
$('#openHistoryFolder').addEventListener('click', async () => {
  const result = await window.launcher.openHistoryFolder();
  result.ok ? setActivity('已打开记录目录') : setActivity('无法打开记录目录', result.error, 'error');
});

$('#minimizeToTrayToggle').addEventListener('click', () => {
  updateBackgroundOption(
    'minimizeToTray',
    !backgroundState?.minimizeToTray,
    '关闭窗口时收至托盘'
  );
});
$('#autoStartToggle').addEventListener('click', () => {
  updateBackgroundOption('autoStart', !backgroundState?.autoStart, '随系统静默启动');
});
$('#lanEnabledToggle').addEventListener('click', () => {
  updateBackgroundOption(
    'lanEnabled',
    !backgroundState?.server?.enabled,
    '局域网只读访问'
  );
});
$('#copyRemoteUrl').addEventListener('click', async () => {
  const url = backgroundState?.server?.url;
  if (!url) return;
  await window.launcher.copyText(url);
  setActivity('局域网访问地址已复制', url);
});
$('#remotePairCode').addEventListener('click', async () => {
  const code = String(backgroundState?.server?.pairingCode || '');
  if (!code) return;
  await window.launcher.copyText(code);
  setActivity('设备配对码已复制');
});
$('#rotatePairingCode').addEventListener('click', async () => {
  const result = await window.launcher.rotatePairingCode();
  if (result.ok) {
    renderBackgroundState(result.data);
    setActivity('已生成新的五分钟配对码');
  } else {
    setActivity('无法刷新配对码', result.error, 'error');
  }
});
$('#openRemotePage').addEventListener('click', async () => {
  const result = await window.launcher.openRemotePage();
  result.ok
    ? setActivity('已在默认浏览器打开远端状态页', result.url)
    : setActivity('无法打开远端状态页', result.error, 'error');
});
$('#remoteDeviceList').addEventListener('click', async event => {
  const button = event.target.closest('[data-revoke-device]');
  if (!button) return;
  const result = await window.launcher.revokeRemoteDevice(button.dataset.revokeDevice);
  if (result.ok) {
    renderBackgroundState(result.data);
    setActivity('远端设备授权已撤销');
  } else {
    setActivity('无法撤销设备授权', result.error, 'error');
  }
});
$('#revokeAllDevices').addEventListener('click', async () => {
  const accepted = await confirmDialog(
    '撤销全部远端设备？',
    '所有已配对浏览器都会立即断开。之后需要使用新的六位配对码重新连接。',
    '全部撤销'
  );
  if (!accepted) return;
  const result = await window.launcher.revokeAllRemoteDevices();
  if (result.ok) {
    renderBackgroundState(result.data);
    setActivity('所有远端设备授权已撤销');
  } else {
    setActivity('无法撤销设备授权', result.error, 'error');
  }
});

$('#readConfigButton').addEventListener('click', async () => {
  const result = await window.launcher.readSummary();
  result.ok ? setActivity('已读取当前配置', result.text) : setActivity('读取失败', result.error, 'error');
});

$$('.fps-target').forEach(button =>
  button.addEventListener('click', () => chooseFpsTarget(Number(button.dataset.fpsTarget))));
$('#openLegacyFps').addEventListener('click', () => switchView('legacyFps'));
$('#refreshNativeFps').addEventListener('click', () => loadNativeFpsStatus(false));
$('#applyNativeFps').addEventListener('click', event => applyNativeFps(event.currentTarget));
$('#restoreNativeFps').addEventListener('click', event => applyNativeFps(event.currentTarget, true));
$('#repairNativeFpsStartup').addEventListener('click', event => repairNativeFpsStartup(event.currentTarget));
$('#openNativeFpsBackups').addEventListener('click', async () => {
  const result = await window.launcher.openNativeFpsBackups();
  result.ok ? setActivity('已打开游戏目录内的帧率备份') : setActivity('无法打开帧率备份', result.error, 'error');
});
$('#refreshFpsStatus').addEventListener('click', () => loadFpsStatus(false));
$('#applyFpsUnlock').addEventListener('click', event => applySelectedFpsTarget(event.currentTarget));
$('#restoreFpsUnlock').addEventListener('click', async event => {
  if (!fpsStatus || fpsStatus.state === 'original') return;
  selectedFpsTarget = 120;
  renderFpsTargetSelection();
  await applySelectedFpsTarget(event.currentTarget);
});
$('#cleanFpsBackups').addEventListener('click', event =>
  cleanFpsTransactionBackups(event.currentTarget));
$('#openFpsBackups').addEventListener('click', async () => {
  const result = await window.launcher.openFpsBackups();
  result.ok
    ? setActivity('已打开帧率事务备份目录')
    : setActivity('无法打开帧率备份目录', result.error, 'error');
});
$('#openFpsProtectedBackups').addEventListener('click', async () => {
  const result = await window.launcher.openFpsProtectedBackups();
  result.ok
    ? setActivity('已打开永久还原点目录')
    : setActivity('无法打开永久还原点目录', result.error, 'error');
});

$$('.tool-tile[data-action]').forEach(button =>
  button.addEventListener('click', () => runTool(button.dataset.action, button)));

$('#applyTiaozi').addEventListener('click', async event => {
  if (busy) return;
  setBusy(true, event.currentTarget);
  try {
    const result = await window.launcher.setTiaozi(Number($('#tiaoziScale').value));
    result.ok ? setActivity('跳字缩放已更新', result.text) : setActivity('修改失败', result.error, 'error');
  } catch (error) {
    setActivity('修改失败', error?.message || String(error), 'error');
  } finally {
    setBusy(false, event.currentTarget);
  }
});

$('#activityDetails').addEventListener('click', () => confirmDialog('操作详情', lastDetail || '暂无详情', '知道了'));
$('#aboutButton').addEventListener('click', () => switchView('tools'));

window.addEventListener('beforeunload', () => {
  unsubscribeInstances?.();
  unsubscribeBackground?.();
  unsubscribeUpdate?.();
  unsubscribeBackupMigration?.();
  unsubscribeNotices?.();
});

$('#multiPlanContainer').append($('#plansCard'));
$('#updatesPanelSlot').append($('#updatePanel'));
$('#homeGamePathSlot').append($('#chooseRootButton'));
initialize();

// Release bodies use the Markdown subset shared with GitHub and Gitee.
function renderReleaseNotes(target,text){
  if(target._renderedNotes===text)return;
  window.dialogText.render(target,text.replace(/^\[rich\]\r?\n/,''),true);
  target._renderedNotes=text;
  target.scrollTop=0;
}
