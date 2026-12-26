const path = require('node:path');
const { build } = require('./package.json');
const qaFixture = process.env.LIFEAFTER_QA_INSTALLER === '1';
const qaLegacy = qaFixture && process.env.LIFEAFTER_QA_LEGACY_INSTALLER === '1';

module.exports = {
  ...build,
  extraResources: [
    ...build.extraResources,
    ...(process.env.LIFEAFTER_MEDIA_TOOLS ? [{
      from: path.resolve(process.env.LIFEAFTER_MEDIA_TOOLS), to: 'media-tools',
      filter: ['ffmpeg.exe','*.txt']
    }] : [])
  ],
  ...(qaFixture ? { appId: 'org.lifeafter.graphicslauncher.fixture', productName: 'LifeAfter QA Fixture' } : {}),
  directories: { ...build.directories, output: path.resolve(__dirname, '../../dist/installed') },
  extraMetadata: { lifeafterDistribution: 'installed' },
  win: { ...build.win, target: ['nsis'], artifactName: 'LifeAfterLauncher-Setup-${version}.${ext}' },
  nsis: {
    ...(qaLegacy ? {} : { include: 'installer-keep-data.nsh' }),
    oneClick: false,
    perMachine: false,
    allowToChangeInstallationDirectory: true,
    deleteAppDataOnUninstall: false,
    createDesktopShortcut: !qaFixture,
    createStartMenuShortcut: !qaFixture
  }
};
