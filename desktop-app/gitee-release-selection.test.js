'use strict';
const assert = require('node:assert/strict');
const os = require('node:os');
const { UpdateService } = require('./update-service');

const repo = 'byssfz04/lifeafter-graphics-launcher';
const digest = 'A'.repeat(64);

function fixture(version, options = {}) {
  const name = `LifeAfterLauncher-Setup-${version}.exe`;
  const base = `https://gitee.com/${repo}/releases/download/v${version}`;
  const parts = options.parts || [1, 2];
  const assets = parts.map(n => ({ name: `${name}.part${String(n).padStart(3, '0')}`,
    browser_download_url: `${base}/${name}.part${String(n).padStart(3, '0')}` }));
  if (options.checksum !== false) assets.push({ name: 'SHA256SUMS.txt', browser_download_url: `${base}/SHA256SUMS.txt` });
  if (options.index !== false) assets.push({ name: 'PARTS.txt', browser_download_url: `${base}/PARTS.txt` });
  return { release: { tag_name: `v${version}`, prerelease: Boolean(options.prerelease), assets },
    index: `${name} ${options.count || 2} 80\n`, checksum: `${digest}  ${name}\n`, base };
}

function createService(fixtures, options = {}) {
  const requests = [];
  const fetchImpl = async url => {
    url = String(url); requests.push(url);
    if (url.startsWith('https://gitee.com/api/v5/')) {
      const page = Number(new URL(url).searchParams.get('page') || '1');
      return new Response(JSON.stringify(options.pages ? (options.pages[page - 1] || []) : fixtures.map(f => f.release)));
    }
    const item = fixtures.find(f => url.startsWith(`${f.base}/`));
    if (!item) throw new Error(`unexpected ${url}`);
    if (options.failUrl === url) return new Response('', { status: 503 });
    if (url.endsWith('/PARTS.txt')) return new Response(item.index);
    if (url.endsWith('/SHA256SUMS.txt')) return new Response(item.checksum);
    throw new Error(`unexpected ${url}`);
  };
  const service = new UpdateService({currentVersion:options.currentVersion || '3.2.0', repo:'chincika/lifeafter-graphics-launcher',
    giteeRepo:repo, source:'gitee', installKind:'installed', dataDir:os.tmpdir(), fetchImpl});
  return {service, requests};
}

(async () => {
  const preview = fixture('3.5.0-beta.1',{prerelease:true});
  const incomplete = fixture('3.4.0',{parts:[1]});
  const complete = fixture('3.3.9');
  const legacy = fixture('3.2.5',{index:false});
  const mixed = createService([legacy, incomplete, preview, complete]);
  const found = await mixed.service.check();
  assert.equal(found.ok,true,JSON.stringify(found));
  assert.equal(found.release.tag_name,'v3.3.9');
  assert.equal(found.asset.size,80);
  assert.equal(found.expectedDigest,digest);
  assert.equal(mixed.requests.some(url => url.startsWith(preview.base)),false);

  const failedIndex = createService([incomplete, complete, legacy], {failUrl:`${complete.base}/PARTS.txt`});
  assert.equal((await failedIndex.service.check()).release.tag_name,'v3.2.5');
  const noMarker = fixture('3.4.1',{index:false});
  assert.equal((await createService([noMarker,legacy]).service.check()).release.tag_name,'v3.2.5');
  const malformed = fixture('3.4.2'); malformed.index = 'not a valid parts index';
  assert.equal((await createService([malformed,legacy]).service.check()).release.tag_name,'v3.2.5');
  const missingChecksum = fixture('3.4.3',{checksum:false});
  assert.equal((await createService([missingChecksum,legacy]).service.check()).release.tag_name,'v3.2.5');
  const missingLegacyTail = fixture('3.2.5',{index:false,parts:[1]});
  assert.equal((await createService([missingLegacyTail]).service.check()).ok,false);

  const ignored = Array.from({length:100},(_, i) => ({tag_name:`v1.0.${i}-beta`,prerelease:true,assets:[]}));
  const paged = createService([legacy], {pages:[ignored,[legacy.release]]});
  assert.equal((await paged.service.check()).release.tag_name,'v3.2.5');
  assert.equal(paged.requests.some(url => url.includes('page=2')),true);
  const current = createService([legacy],{currentVersion:'3.3.6'});
  const currentResult = await current.service.check();
  assert.equal(currentResult.ok,true);
  assert.equal(currentResult.updateAvailable,false);
  console.log('Gitee complete stable release selection tests passed');
})().catch(error => { console.error(error); process.exitCode = 1; });
