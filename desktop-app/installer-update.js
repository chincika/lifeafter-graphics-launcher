'use strict';

const fs = require('node:fs');
const crypto = require('node:crypto');
const path = require('node:path');
const { spawn } = require('node:child_process');
const { encodePowerShellCommand } = require('./update-service');

function quote(value) { return `'${String(value).replaceAll("'", "''")}'`; }

// The installed app must run the verified installer, never replace its own
// executable with that installer. The worker survives launcher shutdown.
function scheduleInstalledUpdate({ downloadedPath, expectedDigest, installedPath,
  currentPid, scriptDir, spawnImpl = spawn, useShellBroker = true, restartArgs = [] }) {
  if (process.platform !== 'win32') return { ok: false, error: '安装版更新目前只支持 Windows。' };
  if (!downloadedPath || !installedPath || !scriptDir ||
      !/^[A-F0-9]{64}$/i.test(String(expectedDigest || ''))) {
    return { ok: false, error: '安装包路径或校验信息无效。' };
  }
  const source = path.resolve(downloadedPath);
  const target = path.resolve(installedPath);
  if (!Array.isArray(restartArgs) || (restartArgs.length &&
      (restartArgs.length !== 1 || restartArgs[0] !== '--runtime-smoke'))) {
    return { ok: false, error: '更新后的启动参数无效。' };
  }
  const smokeKeys = ['LAUNCHER_SMOKE_USER_DATA', 'LAUNCHER_SMOKE_REPORT', 'LAUNCHER_SMOKE_USE_INSTALL_DATA', 'LAUNCHER_SMOKE_LEGACY_DIR', 'LAUNCHER_SMOKE_LOCAL_LEGACY_DIR', 'LAUNCHER_SMOKE_UPDATE_SCENARIO', 'LIFEAFTER_RUNTIME_BACKEND_ROOT', 'TEMP', 'TMP'];
  if (restartArgs.length && (!process.env.LAUNCHER_SMOKE_REPORT ||
      (!process.env.LAUNCHER_SMOKE_USER_DATA && !(process.env.LAUNCHER_SMOKE_USE_INSTALL_DATA === '1' && process.env.LAUNCHER_SMOKE_LEGACY_DIR && process.env.LAUNCHER_SMOKE_LOCAL_LEGACY_DIR)))) {
    return { ok: false, error: '隔离测试缺少数据目录或报告路径。' };
  }
  const smokeEnvironment = restartArgs.length
    ? smokeKeys.filter(key => process.env[key]).map(key => `$env:${key} = ${quote(process.env[key])}`)
    : [];
  const isFile = file => { try { return fs.statSync(file).isFile(); } catch { return false; } };
  if (!/^LifeAfterLauncher-Setup-\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?\.exe$/i.test(path.basename(source)) ||
      !isFile(source) || !isFile(target) || source.toLowerCase() === target.toLowerCase()) {
    return { ok: false, error: '找不到有效安装包或当前安装程序。' };
  }
  const pid = Number(currentPid);
  if (!Number.isSafeInteger(pid) || pid <= 0) return { ok: false, error: '启动器进程无效。' };
  fs.mkdirSync(scriptDir, { recursive: true });
  const scriptPath = path.join(scriptDir, `apply-installed-update-${Date.now()}.ps1`);
  const resultPath = path.join(scriptDir, 'last-installed-update-result.json');
  const logPath = path.join(scriptDir, 'installed-update.log');
  const readyToken = crypto.randomBytes(16).toString('hex');
  const readyPath = path.join(scriptDir, `installed-update-${readyToken}.ready`);
  const script = [
    'param([int]$ProcessId,[string]$Source,[string]$Target,[string]$ExpectedDigest,[string]$ResultPath,[string]$LogPath,[string]$ReadyPath,[string]$ReadyToken)',
    ...smokeEnvironment,
    '$ErrorActionPreference = "Stop"',
    'function Write-Result([bool]$Success,[string]$Message) {',
    '  $json = @{ success = $Success; message = $Message; timestamp = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds() } | ConvertTo-Json -Compress',
    '  [IO.File]::WriteAllText($ResultPath,$json,[Text.UTF8Encoding]::new($false))',
    '}',
    'function Write-Log([string]$Message) { Add-Content -LiteralPath $LogPath -Encoding UTF8 -Value ("[{0:O}] {1}" -f [DateTime]::UtcNow,$Message) }',
    'function Get-UpdateDigest([string]$Path) {',
    '  $stream = [IO.File]::OpenRead($Path); $sha = [Security.Cryptography.SHA256]::Create()',
    '  try { return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace("-", "") } finally { $stream.Dispose(); $sha.Dispose() }',
    '}',
    'try {',
    '  Write-Log "Waiting for launcher process $ProcessId."',
    '  [IO.File]::WriteAllText($ReadyPath,$ReadyToken,[Text.UTF8Encoding]::new($false))',
    '  try { Wait-Process -Id $ProcessId -Timeout 90 -ErrorAction Stop } catch {',
    '    if (Get-Process -Id $ProcessId -ErrorAction SilentlyContinue) { throw "Launcher did not exit; update cancelled." }',
    '  }',
    '  if ((Get-UpdateDigest $Source) -ne $ExpectedDigest) { throw "Installer SHA-256 verification failed." }',
    '  Write-Log "Starting verified installer."',
    '  $setup = Start-Process -FilePath $Source -ArgumentList @("/S", "--updated") -Wait -PassThru',
    '  if ($setup.ExitCode -ne 0) { throw "Installer exited with code $($setup.ExitCode)." }',
    '  if (-not (Test-Path -LiteralPath $Target -PathType Leaf)) { throw "Installed launcher is missing after setup." }',
    '  Write-Result $true "Installer completed successfully."',
    '  Write-Log "Installer completed. Starting launcher."',
    `  Start-Process -FilePath $Target${restartArgs.length ? ' -ArgumentList "--runtime-smoke"' : ''} | Out-Null`,
    '} catch {',
    '  $message = $_.Exception.Message',
    '  try { Write-Result $false $message; Write-Log "Update failed: $message" } catch {}',
    '  exit 1',
    '} finally {',
    '  Remove-Item -LiteralPath $ReadyPath -Force -ErrorAction SilentlyContinue',
    '  Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue',
    '}'
  ].join('\r\n');
  // Windows PowerShell 5.1 requires a BOM to read non-ASCII test paths as UTF-8.
  fs.writeFileSync(scriptPath, `\uFEFF${script}`, 'utf8');
  const powershell = path.join(process.env.SystemRoot || process.env.WINDIR || 'C:\\Windows',
    'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe');
  const command = [`& ${quote(scriptPath)}`, `-ProcessId ${pid}`, `-Source ${quote(source)}`,
    `-Target ${quote(target)}`, `-ExpectedDigest ${quote(String(expectedDigest).toUpperCase())}`,
    `-ResultPath ${quote(resultPath)}`, `-LogPath ${quote(logPath)}`,
    `-ReadyPath ${quote(readyPath)}`, `-ReadyToken ${quote(readyToken)}`].join(' ');
  const workerArgs = ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
    '-EncodedCommand', encodePowerShellCommand(command)];
  let launchArgs = workerArgs;
  if (useShellBroker) {
    const args = workerArgs.map(arg => String(arg).includes(' ') ? `"${String(arg).replaceAll('"', '`"')}"` : String(arg)).join(' ');
    const broker = [
      '$ErrorActionPreference = "Stop"',
      '$shell = New-Object -ComObject Shell.Application',
      `$shell.ShellExecute(${quote(powershell)},${quote(args)},"","open",0)`
    ].join('\r\n');
    launchArgs = ['-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass',
      '-EncodedCommand', encodePowerShellCommand(broker)];
  }
  try {
    const child = spawnImpl(powershell, launchArgs, { detached: false, windowsHide: true, stdio: 'ignore' });
    child.on?.('error', error => { try { fs.appendFileSync(logPath, `Worker dispatch failed: ${error.message}\n`); } catch {} });
    child.unref();
    return { ok: true, scriptPath, resultPath, logPath, target, readyPath, readyToken };
  } catch (error) {
    try { fs.unlinkSync(scriptPath); } catch {}
    return { ok: false, error: error?.message || String(error) };
  }
}

async function waitForInstalledUpdateWorker(readyPath, readyToken, timeoutMs = 10000) {
  const deadline = Date.now() + Math.max(0, timeoutMs);
  do {
    try {
      if (fs.readFileSync(readyPath, 'utf8') === readyToken) {
        try { fs.unlinkSync(readyPath); } catch {}
        return true;
      }
    } catch {}
    await new Promise(resolve => setTimeout(resolve, 100));
  } while (Date.now() < deadline);
  return false;
}

module.exports = { scheduleInstalledUpdate, waitForInstalledUpdateWorker };
