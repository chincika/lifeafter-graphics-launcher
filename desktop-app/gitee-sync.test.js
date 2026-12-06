'use strict';
const assert = require('node:assert/strict');
const crypto = require('node:crypto');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { GiteeReleaseSync } = require('../release-operations/sync-gitee.cjs');

const work = fs.mkdtempSync(path.join(os.tmpdir(), 'launcher-gitee-sync-'));
const contents = Buffer.from('this is an installer split into several files');
const sha = crypto.createHash('sha256').update(contents).digest('hex').toUpperCase();
const githubRepo = 'chincika/lifeafter-graphics-launcher';
const giteeRepo = 'byssfz04/lifeafter-graphics-launcher';
const tag = 'v3.3.6';
const file = 'LifeAfterLauncher-Setup-3.3.6.exe';
const githubBase = `https://github.com/${githubRepo}/releases/download/${tag}`;
const checksum = `${sha}  ${file}\n`;

function oldRelease(version, id) {
  const oldTag = `v${version}`;
  const name = `LifeAfterLauncher-Setup-${version}.exe`;
  const base = `https://gitee.com/${giteeRepo}/releases/download/${oldTag}`;
  const data = Buffer.from(`old-${version}`);
  const oldHash = crypto.createHash('sha256').update(data).digest('hex').toUpperCase();
  const marker = Buffer.from(`${name} 1 ${data.length}\n`);
  const sum = Buffer.from(`${oldHash}  ${name}\n`);
  return { id, tag_name:oldTag, name:oldTag, body:'old', prerelease:false,
    files:[{name:`${name}.part001`,size:data.length,browser_download_url:`${base}/${name}.part001`,data},
      {name:'PARTS.txt',size:marker.length,browser_download_url:`${base}/PARTS.txt`,data:marker},
      {name:'SHA256SUMS.txt',size:sum.length,browser_download_url:`${base}/SHA256SUMS.txt`,data:sum}] };
}

function server(options = {}) {
  const state = { releases:options.releases || [], calls:[], deleted:[], uploads:[], failAccepted:options.failAccepted,
    corrupt:options.corrupt, failGithub:options.failGithub, ghBody:'更新说明', nextId:100, nextFileId:1000,
    activeUploads:0, maxActiveUploads:0 };
  const ghRelease = () => ({tag_name:tag, name:tag, body:state.ghBody, draft:false, prerelease:false,
    assets:[{name:file,size:contents.length,digest:`sha256:${sha}`,browser_download_url:`${githubBase}/${file}`},
      {name:'SHA256SUMS.txt',browser_download_url:`${githubBase}/SHA256SUMS.txt`}]});
  const snapshot = release => ({...release, files:undefined,
    assets:release.files.map(({data,...item})=>item)});
  const json = (value,status=200) => new Response(JSON.stringify(value),{status});
  const fetchImpl = async (value, request = {}) => {
    const url=String(value), method=request.method || 'GET';
    state.calls.push({url,method});
    if (url === `https://api.github.com/repos/${githubRepo}/releases/latest`) return json(ghRelease());
    if (url === `${githubBase}/SHA256SUMS.txt`) return new Response(checksum);
    if (url === `${githubBase}/${file}`) return state.failGithub ? new Response('',{status:503}) : new Response(contents);
    const api=`https://gitee.com/api/v5/repos/${giteeRepo}`;
    if (url.startsWith(`${api}/releases?`)) return json(state.releases.map(snapshot));
    if (url === `${api}/releases` && method === 'POST') {
      const body=JSON.parse(request.body); assert.equal(body.access_token,'test-secret');
      const release={id:state.nextId++,tag_name:body.tag_name,name:body.name,body:body.body,prerelease:body.prerelease,files:[]};
      state.releases.push(release); return json(snapshot(release),201);
    }
    const upload=url.match(new RegExp(`^${api}/releases/(\\d+)/attach_files(?:\\?per_page=100&page=(\\d+))?$`));
    if (upload) {
      const release=state.releases.find(x=>x.id===Number(upload[1]));
      if (!release) return new Response('',{status:404});
      if (method === 'GET') {
        const page=Number(upload[2] || 1);
        return json(release.files.slice((page-1)*100,page*100).map(({data,...item})=>item));
      }
      assert.equal(request.body.get('access_token'),'test-secret');
      const blob=request.body.get('file');
      state.activeUploads++; state.maxActiveUploads=Math.max(state.maxActiveUploads,state.activeUploads);
      try {
        if (options.uploadDelayMs) await new Promise(resolve=>setTimeout(resolve,options.uploadDelayMs));
        if (options.failUpload === blob.name) return new Response('',{status:400});
        const data=Buffer.from(await blob.arrayBuffer());
        const base=`https://gitee.com/${giteeRepo}/releases/download/${release.tag_name}`;
        release.files.push({id:state.nextFileId++,name:blob.name,size:data.length,browser_download_url:`${base}/${blob.name}`,data});
        state.uploads.push(blob.name);
        if (state.failAccepted) { state.failAccepted=false; throw new Error('connection interrupted after upload'); }
        return json({name:blob.name},201);
      } finally { state.activeUploads--; }
    }
    const attachment=url.match(new RegExp(`^${api}/releases/(\\d+)/attach_files/(\\d+)$`));
    if (attachment && method === 'DELETE') {
      const release=state.releases.find(x=>x.id===Number(attachment[1]));
      if (!release) return new Response('',{status:404});
      const body=JSON.parse(request.body); assert.equal(body.access_token,'test-secret');
      release.files=release.files.filter(x=>x.id!==Number(attachment[2]));
      return new Response(null,{status:204});
    }
    const endpoint=url.match(new RegExp(`^${api}/releases/(\\d+)$`));
    if (endpoint) {
      const release=state.releases.find(x=>x.id===Number(endpoint[1]));
      if (!release) return new Response('',{status:404});
      const body=JSON.parse(request.body); assert.equal(body.access_token,'test-secret');
      if (method === 'PATCH') { Object.assign(release,{name:body.name,body:body.body,prerelease:body.prerelease}); return json(snapshot(release)); }
      if (method === 'DELETE') { state.deleted.push(release.tag_name); state.releases=state.releases.filter(x=>x!==release); return new Response(null,{status:204}); }
    }
    const prefix=`https://gitee.com/${giteeRepo}/releases/download/`;
    if (url.startsWith(prefix)) {
      const item=state.releases.flatMap(release=>release.files).find(x=>x.browser_download_url===url);
      if (!item) return new Response('',{status:404});
      if (state.corrupt && item.name.endsWith('.part001')) return new Response(Buffer.alloc(item.size,0));
      return new Response(item.data);
    }
    throw new Error(`Unexpected ${method} ${url}`);
  };
  return {state,fetchImpl};
}

function sync(mock, name, extra = {}) {
  return new GiteeReleaseSync({githubToken:'test-gh',giteeToken:'test-secret',tempDir:path.join(work,name),
    partSize:8,fetchImpl:mock.fetchImpl,sleep:async()=>{},log:()=>{},...extra});
}

(async()=>{
  assert.throws(()=>new GiteeReleaseSync({tempDir:work}),/GITEE_TOKEN/);
  const old=Array.from({length:6},(_,i)=>oldRelease(`3.1.${i+1}`,i+1));
  const notice={id:50,tag_name:'launcher-notices',name:'notices',body:'',prerelease:false,files:[]};
  const beta={id:51,tag_name:'v9.0.0-beta',name:'beta',body:'',prerelease:true,files:[]};
  const first=server({releases:[...old,notice,beta],failAccepted:true});
  const publisher=sync(first,'success');
  const published=await publisher.run(tag);
  assert.equal(published.reused,false);
  assert.deepEqual(published.removed,['v3.1.2','v3.1.1']);
  const current=first.state.releases.find(x=>x.tag_name===tag);
  assert.equal(current.prerelease,false);
  assert.equal(current.body,first.state.ghBody);
  assert.equal(current.files.filter(x=>x.name.endsWith('.part001')).length,1);
  assert.ok(current.files.some(x=>x.name==='PARTS.txt'));
  assert.ok(current.files.some(x=>x.name==='SHA256SUMS.txt'));
  assert.equal(first.state.releases.some(x=>x.tag_name==='launcher-notices'),true);
  assert.equal(first.state.releases.some(x=>x.tag_name==='v9.0.0-beta'),true);
  assert.equal(first.state.calls.filter(x=>x.url.includes('api.github.com') && x.method!=='GET').length,0);

  const uploadCount=first.state.uploads.length;
  const again=await publisher.run(tag);
  assert.equal(again.reused,true);
  assert.equal(first.state.uploads.length,uploadCount);

  first.state.ghBody='修订的更新说明';
  assert.equal((await publisher.run(tag)).reused,true);
  assert.equal(current.body,'修订的更新说明');
  assert.equal(first.state.uploads.length,uploadCount);
  const probe=await sync(first,'probe').probePermissions();
  assert.equal(probe.tag,tag);
  assert.equal(current.files.some(x=>x.name.startsWith('sync-permission-probe-')),false);
  current.prerelease=true;
  const largeProbe=await sync(first,'large-probe').probePermissions(1048576);
  assert.equal(largeProbe.bytes,1048576);
  assert.equal(current.files.some(x=>x.name.startsWith('sync-permission-probe-')),false);
  const probeSync=sync(first,'parallel-probes');
  const parallelProbes=await Promise.all(Array.from({length:4},()=>probeSync.probePermissions(1024)));
  assert.equal(parallelProbes.length,4);
  assert.equal(current.files.some(x=>x.name.startsWith('sync-permission-probe-')),false);
  const listingProbe=await sync(first,'listing-probe').probeAssetListing(25);
  assert.equal(listingProbe.publicListed,25);
  assert.equal(current.files.some(x=>x.name.startsWith('sync-list-probe-')),false);
  current.prerelease=false;

  const many=oldRelease('3.0.0',99);
  many.files=Array.from({length:137},(_,index)=>({name:`file-${index}`,size:1}));
  const pages=server({releases:[many]});
  assert.equal((await sync(pages,'attachment-pages').attachments(many.id)).size,137);

  const parallel=server({uploadDelayMs:5});
  assert.equal((await sync(parallel,'parallel').run(tag)).reused,false);
  assert.ok(parallel.state.maxActiveUploads > 1 && parallel.state.maxActiveUploads <= 4);
  const failedPart=server({uploadDelayMs:5,failUpload:`${file}.part002`});
  await assert.rejects(()=>sync(failedPart,'failed-part').run(tag),/HTTP 400/);
  assert.equal(failedPart.state.releases.find(x=>x.tag_name===tag).prerelease,true);
  assert.equal(failedPart.state.deleted.length,0);

  const failedDownload=server({releases:old.map(x=>({...x,files:[...x.files]})),failGithub:true});
  await assert.rejects(()=>sync(failedDownload,'download-fail').run(tag),/HTTP 503/);
  assert.equal(failedDownload.state.deleted.length,0);
  assert.equal(failedDownload.state.releases.some(x=>x.tag_name===tag),false);

  const badRemote=server({releases:old.map(x=>({...x,files:[...x.files]})),corrupt:true});
  await assert.rejects(()=>sync(badRemote,'corrupt').run(tag),/不一致/);
  assert.equal(badRemote.state.deleted.length,0);
  assert.equal(badRemote.state.releases.find(x=>x.tag_name===tag).prerelease,true);

  const capacityOld=Array.from({length:5},(_,i)=>oldRelease(`3.0.${i+1}`,i+20));
  const usage=capacityOld.reduce((total,release)=>total+release.files.reduce((sum,item)=>sum+item.size,0),0);
  const needed=contents.length+Buffer.byteLength(checksum)+Buffer.byteLength(`${file} ${Math.ceil(contents.length/8)} ${contents.length}\n`);
  const firstSize=capacityOld[0].files.reduce((sum,item)=>sum+item.size,0);
  const secondSize=capacityOld[1].files.reduce((sum,item)=>sum+item.size,0);
  const capacity=server({releases:capacityOld});
  const compact=await sync(capacity,'capacity',{capacityLimit:usage+needed-firstSize-secondSize+1}).run(tag);
  assert.deepEqual(compact.removedForCapacity,['v3.0.1','v3.0.2']);
  assert.equal(capacity.state.releases.filter(x=>!x.prerelease).length,4);

  const minimum=server({releases:Array.from({length:3},(_,i)=>oldRelease(`3.0.${i+1}`,i+30))});
  await assert.rejects(()=>sync(minimum,'minimum',{capacityLimit:1}).run(tag),/容量不足/);
  assert.equal(minimum.state.deleted.length,0);
  assert.equal(minimum.state.releases.some(x=>x.tag_name===tag),false);

  const missingSize=oldRelease('3.0.1',39);
  missingSize.files[0].size=null;
  const unknownCapacity=server({releases:[missingSize]});
  await assert.rejects(()=>sync(unknownCapacity,'unknown-capacity').run(tag),/附件大小不可用/);
  assert.equal(unknownCapacity.state.deleted.length,0);
  assert.equal(unknownCapacity.state.releases.some(x=>x.tag_name===tag),false);

  const protectedOld=Array.from({length:3},(_,i)=>oldRelease(`3.0.${i+1}`,i+40));
  const incompleteNewer=Array.from({length:4},(_,i)=>oldRelease(`3.2.${i+1}`,i+60));
  for (const release of incompleteNewer) {
    const marker=release.files.find(item=>item.name==='PARTS.txt');
    marker.data=Buffer.from(marker.data.toString().replace(' 1 ',' 2 ')); marker.size=marker.data.length;
  }
  const protectedServer=server({releases:[...protectedOld,...incompleteNewer]});
  await assert.rejects(()=>sync(protectedServer,'protected').run(tag),/完整正式版不足三个/);
  assert.equal(protectedServer.state.deleted.length,0);

  const skipped=server();
  assert.equal((await sync(skipped,'skipped').run('launcher-notices')).skipped,'不是正式程序版本');
  assert.equal(skipped.state.calls.length,0);
  assert.equal((await sync(skipped,'skipped2').run('v3.2.5')).skipped,'不是 GitHub 最新正式版');
  assert.equal(skipped.state.calls.some(x=>x.url.includes('gitee.com')),false);
  console.log('Gitee release synchronization and retention tests passed');
})().catch(error=>{console.error(error);process.exitCode=1;});
