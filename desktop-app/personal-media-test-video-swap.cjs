'use strict';
const fs = require('node:fs');
const fsp = require('node:fs/promises');
const path = require('node:path');
const assert = require('node:assert/strict');
const { VideoSwap } = require(require('node:path').resolve(__dirname,'./personal-video-swap.js'));

const base = require('node:fs').mkdtempSync(require('node:path').join(require('node:os').tmpdir(),'la-swap-'));
const game = path.join(base, 'game');
const docs = path.join(game, 'Documents', 'Record');
const link = path.join(docs, 'Record');
const swap = path.join(docs, 'swap4');
const lib = path.join(docs, 'data', 'recordlib.txt');
const src = path.join(base, 'src.mp4');
const dataDir = path.join(base, 'vault');

function linkState(p) {
  if (fs.existsSync(p) === false) return { exists: false, isDirectory: false, isReparsePoint: false };
  if (path.resolve(p) === path.resolve(link)) {
    let reparse = false;
    if (fs.existsSync(swap)) {
      const token = '.probe-' + Math.random();
      fs.writeFileSync(path.join(swap, token), 'x');
      reparse = fs.existsSync(path.join(link, token));
      try { fs.unlinkSync(path.join(swap, token)); } catch { }
    }
    return { exists: true, isDirectory: true, isReparsePoint: reparse };
  }
  return { exists: fs.existsSync(p), isDirectory: fs.existsSync(p), isReparsePoint: false };
}
const wait = ms => new Promise(r => setTimeout(r, ms));
async function waitFor(fn, ms = 5000) {
  const end = Date.now() + ms;
  while (Date.now() < end) { if (await fn()) return true; await wait(50); }
  return false;
}

async function reset() {

  for (const d of ['Documents/Record/Record', 'Documents/Record/data']) await fsp.mkdir(path.join(game, d), { recursive: true });
  await fsp.writeFile(path.join(link, 'mrzh-record-20260101-10-00-00.mp4'), Buffer.alloc(150000, 1));
  await fsp.writeFile(path.join(link, 'mrzh-record-20260101-10-00-00.jpg'), Buffer.alloc(2000, 2));
  await fsp.writeFile(lib, '');
  if(!fs.existsSync(src)){await fsp.writeFile(src, Buffer.alloc(180000, 9));await fsp.chmod(src,0o444);}
}

async function successFlow() {
  await reset();
  const controller = new AbortController();
  const svc = new VideoSwap({ game, dataDir, linkState });
  const promise = svc.run(src, controller.signal, 20000);
  await wait(400);
  assert.equal(linkState(link).isReparsePoint, true, 'link 应为联接');
  const name = 'mrzh-record-20261225-23-10-00.mp4';
  // game starts writing the recording via the junction path
  await fsp.writeFile(path.join(link, name), Buffer.alloc(80000, 3));
  // wait until the swap replaced the junction with a real dir holding our video
  const becameReal = await waitFor(async () => {
    try { return linkState(link).isReparsePoint === false && fs.existsSync(path.join(link, name)); }
    catch { return false; }
  }, 5000);
  assert.equal(becameReal, true, 'link 应被替换为真实目录并放入素材');
  assert.ok(fs.readFileSync(path.join(link, name)).equals(fs.readFileSync(src)), '放入的应为素材内容');
  // cover written by the game into swap (before junction removal in this sim)
  await fsp.writeFile(path.join(swap, name.replace(/\.mp4$/i, '.jpg')), Buffer.alloc(1000, 4));
  // notify file append
  const msg=JSON.stringify({duration:15,filePath:'E:/x/Documents/Record/Record/'+name});
  await fsp.appendFile(lib,msg.slice(0,-12));
  await wait(360);
  await fsp.appendFile(lib,msg.slice(-12)+'\n');
  const result = await promise;
  assert.equal(result.file, name);
  assert.equal(result.cover, name.replace(/\.mp4$/i, '.jpg'));
  // final state
  assert.ok(fs.existsSync(path.join(link, 'mrzh-record-20260101-10-00-00.mp4')), '旧录像应恢复');
  assert.ok(fs.readFileSync(path.join(link, name)).equals(fs.readFileSync(src)), '新录像应为素材');
  assert.ok(fs.existsSync(path.join(link, name.replace(/\.mp4$/i, '.jpg'))), '封面应已复制');
  assert.equal(fs.existsSync(swap), false, '临时目录应清理');
  assert.equal(linkState(link).isReparsePoint, false, '最终 link 应为普通目录');
  console.log('success flow PASS');
}

async function cancelFlow() {
  await reset();
  const controller = new AbortController();
  const svc = new VideoSwap({ game, dataDir, linkState });
  const promise = svc.run(src, controller.signal, 20000);
  await wait(400);
  assert.equal(linkState(link).isReparsePoint, true);
  controller.abort();
  await assert.rejects(promise, e => e.name === 'AbortError');
  assert.ok(fs.existsSync(path.join(link, 'mrzh-record-20260101-10-00-00.mp4')), '取消后旧录像应恢复');
  assert.ok(fs.existsSync(path.join(link, 'mrzh-record-20260101-10-00-00.jpg')), '取消后旧封面应恢复');
  assert.equal(linkState(link).isReparsePoint, false, '取消后 link 应为普通目录');
  assert.equal(fs.existsSync(swap), false, '取消后临时目录应清理');
  console.log('cancel flow PASS');
}

async function refuseExtraFile() {
  await reset();
  await fsp.writeFile(path.join(link, 'notes.txt'), 'x');
  const svc = new VideoSwap({ game, dataDir, linkState });
  await assert.rejects(svc.run(src, new AbortController().signal, 5000), /其他文件/);
  console.log('refuse extra file PASS');
}

(async () => {
  await successFlow();
  assert.equal((await fsp.stat(src)).mode & 0o200,0);
  await cancelFlow();
  const make=()=>new VideoSwap({game,dataDir,linkState});
  const old=path.join(link,'mrzh-record-20260101-10-00-00.mp4');
  const same=()=>assert.deepEqual(fs.readFileSync(old),Buffer.alloc(150000,1));
  await reset();
  const real=fsp.symlink;
  try{
    fsp.symlink=async()=>{throw Error('simulated junction failure');};
    await assert.rejects(make().run(src,null,3000),/simulated junction failure/);
  }finally{fsp.symlink=real;}
  same();
  console.log('prepare rollback PASS');
  const interrupted=make();
  await interrupted.prepare();
  assert(linkState(link).isReparsePoint);
  const remove=fsp.rmdir;
  try{
    fsp.rmdir=async p=>{if(p===link) throw Error('busy');return remove(p);};
    await assert.rejects(make().recover(),/恢复未完成/);
    assert(fs.existsSync(interrupted.journal));
  }finally{fsp.rmdir=remove;}
  await make().recover();await make().recover();
  same();assert(!fs.existsSync(interrupted.journal));
  console.log('restart + blocked cleanup + retry PASS');
  const lost='mrzh-record-20261226-10-11-12.mp4';
  const missing=make().run(src,null,6000);
  assert(await waitFor(()=>linkState(link).isReparsePoint));
  await fsp.writeFile(path.join(link,lost),Buffer.alloc(85000,6));
  assert(await waitFor(()=>!linkState(link).isReparsePoint && fs.existsSync(path.join(link,lost))));
  await fsp.rename(path.join(link,lost),path.join(base,'moved.mp4'));
  await assert.rejects(missing,/消失|丢失/);
  same();assert.equal(fs.statSync(path.join(link,lost)).size,85000);
  console.log('missing destination fails, original kept PASS');
  const afterUpload=make();
  await afterUpload.prepare();
  await fsp.writeFile(afterUpload.journal,JSON.stringify({...afterUpload.tx,confirmed:true,
    name:'mrzh-record-20261226-11-22-33.mp4',digest:'removed-after-upload'}));
  await make().recover();
  same();assert(!fs.existsSync(afterUpload.journal));
  console.log('removed uploaded recording no longer blocks directory recovery PASS');
  await refuseExtraFile();
})().catch(e => { console.error(e); process.exitCode = 1; });
