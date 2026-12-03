const path = require('node:path');
const { build } = require('./package.json');

module.exports = {
  ...build,
  directories: { ...build.directories, output: path.resolve(__dirname, '../../dist/portable') },
  extraMetadata: { lifeafterDistribution: 'portable' },
  win: { ...build.win, target: ['portable'], artifactName: 'LifeAfter-Graphics-Launcher-${version}.${ext}' }
};
