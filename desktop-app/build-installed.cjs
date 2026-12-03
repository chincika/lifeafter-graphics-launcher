'use strict';

// Our updater downloads complete, verified installers itself. electron-builder's
// default NSIS template also caches a copy of every installer under LocalAppData;
// suppress that redundant copy so a chosen non-system install remains there.
// Patch only this isolated dependency during the build and restore it even on
// normal build failure. Refuse to build if the upstream template has changed.
const fs = require('node:fs');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const template = require.resolve('app-builder-lib/templates/nsis/include/installer.nsh');
const original = fs.readFileSync(template, 'utf8');
const statement = '      !insertmacro copyFile "$EXEPATH" "$LOCALAPPDATA\\${APP_INSTALLER_STORE_FILE}"';
const parts = original.split(statement);
if (parts.length !== 2) throw new Error('Unexpected NSIS template; review the installer cache suppression before building.');
const patched = parts.join('      # Full installer updates are managed by the launcher; do not cache a duplicate here.');
const section = require.resolve('app-builder-lib/templates/nsis/installSection.nsh');
const originalSection = fs.readFileSync(section, 'utf8');
const oldUninstall = '!insertmacro uninstallOldVersion SHELL_CONTEXT';
const sectionParts = originalSection.split(oldUninstall);
if (sectionParts.length !== 2) throw new Error('Unexpected NSIS template; review legacy data protection before building.');
const patchedSection = sectionParts.join('!ifmacrodef customBeforeOldUninstall\n  !insertmacro customBeforeOldUninstall\n!endif\n' + oldUninstall);
let exitCode = 1;
try {
  fs.writeFileSync(template, patched, 'utf8');
  fs.writeFileSync(section, patchedSection, 'utf8');
  const cli = require.resolve('electron-builder/cli.js');
  const result = spawnSync(process.execPath, [cli, '--config', path.join(__dirname, 'electron-builder.installed.cjs'), ...process.argv.slice(2)], {
    cwd: __dirname,
    env: process.env,
    stdio: 'inherit'
  });
  if (result.error) throw result.error;
  exitCode = result.status === null ? 1 : result.status;
} finally {
  fs.writeFileSync(template, original, 'utf8');
  fs.writeFileSync(section, originalSection, 'utf8');
}
process.exitCode = exitCode;
