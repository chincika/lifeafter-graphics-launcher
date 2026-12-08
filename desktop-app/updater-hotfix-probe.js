'use strict';

// Runs in a disposable utility process, without the real user's data or network.
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const { loadVerifiedUpdater } = require('./live-update-service');

async function probeUpdater(file, root, expectedDigest) {
  const UpdateService = loadVerifiedUpdater({ file, sha256: expectedDigest });
  assert.equal(typeof UpdateService, 'function');
  fs.mkdirSync(root, { recursive: true });
  const dataDir = fs.mkdtempSync(path.join(root, 'probe-'));
  try {
    const bytes = Buffer.from('isolated updater hotfix probe');
    const digest = crypto.createHash('sha256').update(bytes).digest('hex').toUpperCase();
    const name = 'LifeAfterLauncher-Setup-99.0.1.exe';
    const assetUrl = `https://github.com/example/release/${name}`;
    const fetchImpl = async url => String(url).startsWith('https://api.github.com/')
      ? new Response(JSON.stringify({ tag_name: 'v99.0.1', assets: [{ name, size: bytes.length,
        digest: `sha256:${digest}`, browser_download_url: assetUrl }] }))
      : String(url) === assetUrl ? new Response(bytes) : new Response('', { status: 404 });
    const service = new UpdateService({ currentVersion: '99.0.0', repo: 'example/repo',
      giteeRepo: 'example/repo', installKind: 'installed', source: 'github', dataDir, fetchImpl });
    for (const name of ['check', 'download', 'publicState', 'updateState']) assert.equal(typeof service[name], 'function', name);
    assert.equal(service.publicState().currentVersion, '99.0.0');
    const checked = await service.check();
    assert.equal(checked.ok, true);
    assert.equal(checked.updateAvailable, true);
    assert.equal(checked.asset.name, name);
    assert.equal(String(checked.expectedDigest).toUpperCase(), digest);
    const result = await service.download(checked.asset, checked.expectedDigest, '99.0.1');
    assert.equal(result.ok, true);
    assert.equal(result.digest, digest);
    assert.deepEqual(fs.readFileSync(result.path), bytes);
    return true;
  } finally {
    fs.rmSync(dataDir, { recursive: true, force: true });
  }
}

if (require.main === module) {
  probeUpdater(process.argv[2], process.argv[3], process.argv[4]).then(() => process.exit(0), () => process.exit(1));
}
module.exports = { probeUpdater };
