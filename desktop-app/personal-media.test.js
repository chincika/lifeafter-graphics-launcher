'use strict';
const fs=require('node:fs/promises'),path=require('node:path'),assert=require('node:assert/strict');
const run=require('node:util').promisify(require('node:child_process').execFile);
const {createMedia,mediaPath}=require('./personal-media');
async function test() {
  const encoder=process.argv[2],parent=process.argv[3];
  assert(path.isAbsolute(encoder)&&/^E:[\\/]/i.test(parent));
  const base=await fs.mkdtemp(path.join(parent,'media-'));
  const a=path.join(base,'A'),b=path.join(base,'B'),data=path.join(base,'vault');
  for(const root of [a,b]) {
    for(const dir of ['Documents/Record/Record','Documents/g66discrete','fps-backups']) await fs.mkdir(path.join(root,dir),{recursive:true});
  }
  let active=a;
  const fresh=()=>createMedia({root:()=>active,encoder,data});
  const svc=fresh();
  const picture=path.join(base,'in.png'),movie=path.join(base,'in.mp4');
  const gen=(...args)=>run(encoder,['-hide_banner','-loglevel','error','-f','lavfi','-i','testsrc=size=640x360:rate=10',...args]);
  await gen('-frames:v','1',picture);
  await gen('-t','1','-c:v','libx264','-pix_fmt','yuv420p',movie);
  const fps=['script.py314.lc.npk','Documents/script.py314.lc.npk','Documents/local_finfo_314_lc','Documents/update.ini','fps-backups/adaptive-journal.json','fps-backups/original-delta.npk'];
  for(const p of fps) await fs.writeFile(path.join(a,p),'unchanged '+p);
  const asset={};
  for(const [kind,w,h] of [['avatar',272,272],['photo',1600,900],['camp',1920,1080],['video',1280,720]]) {
    const it=asset[kind]=await svc.prepare(kind,kind==='video'?movie:picture,{left:true,zoom:1.2,x:0.3});
    const {stderr}=await run(encoder,['-hide_banner','-i',it.output,'-frames:v','1','-f','null','-']);
    assert(stderr.includes(w+'x'+h),stderr);
    console.log(kind,w,h);
  }
  const g=await svc.game(),photo='Documents/capture_ovr1.jpg',avatar='Documents/g66discrete/mrzh_123.jpg',video='Documents/Record/Record/123.mp4';
  const apply=(k,f)=>svc.apply(asset[k].id,f,g,k);
  for(const f of [...fps,'../x.jpg','Documents/../capture_ovr1.jpg','Documents/g66discrete/mrzh_01.jpg:payload','Documents/Record/Record/../x.mp4']) {
    for(const k of Object.keys(asset)) assert.throws(()=>mediaPath(k,f));
  }
  await fs.copyFile(movie,path.join(a,video));
  await fs.copyFile(asset.photo.output,path.join(a,avatar));
  for(const [kind,folder,name,src] of [['avatar','Documents/g66discrete','mrzh_999.jpg',asset.photo.output],['video','Documents/Record/Record','999.mp4',movie]]) {
    const p=path.join(a,folder,name);
    const watch=svc.nextFile(kind,undefined,5000);
    await new Promise(resolve=>setTimeout(resolve,350));
    await fs.copyFile(src,p);
    const result=await watch;
    assert.equal(result.file,folder+'/'+name);
    await fs.appendFile(p,'modified');
    await assert.rejects(svc.apply(asset[kind].id,result.file,g,kind,result.identity),/变化/);
  }
  const cancel=new AbortController();
  const waiting=svc.nextFile('avatar',cancel.signal);
  cancel.abort();
  await assert.rejects(waiting,{name:'AbortError'});
  const copy=path.join(base,'export.jpg');
  await svc.exportAsset(asset.avatar.id,'avatar',copy);
  await assert.rejects(svc.exportAsset(asset.avatar.id,'avatar',copy),/新文件名/);
  await assert.rejects(svc.exportAsset(asset.avatar.id,'avatar',path.join(a,photo)),/目录之外/);
  const pairWatch=svc.nextFile('avatar',undefined,5000);
  await new Promise(resolve=>setTimeout(resolve,350));
  const mainFile=path.join(a,'Documents/g66discrete/mrzh_pair.jpg');
  const other=path.join(a,'Documents/g66discrete/g66discrete_mrzh_pair.jpg');
  await fs.copyFile(asset.photo.output,mainFile);
  await fs.copyFile(asset.camp.output,other);
  const next=await pairWatch;
  assert(next.includePair);
  const paired=await svc.apply(asset.avatar.id,next.file,g,'avatar',next.identity,next.includePair);
  assert((await fs.readFile(other)).equals(await fs.readFile(asset.avatar.output)));
  await fs.unlink(mainFile);
  assert.equal((await fresh().list())[0].state,'changed');
  await fresh().restore(paired.id);
  assert((await fs.readFile(other)).equals(await fs.readFile(asset.camp.output)));
  assert((await fs.readFile(mainFile)).equals(await fs.readFile(asset.photo.output)));
  console.log('paired avatar restore PASS');
  const tasks=await Promise.all([apply('photo',photo),apply('avatar',avatar),apply('video',video)]);
  await assert.rejects(apply('camp',photo),/先恢复/);
  active=b;
  await assert.rejects(svc.restore(tasks[1].id));
  await assert.rejects(apply('camp',photo));
  active=a;
  assert.equal((await fresh().list()).length,3);
  await fs.unlink(path.join(a,avatar));
  await fs.unlink(path.join(a,video));
  await fs.unlink(path.join(a,photo));
  await fs.writeFile(path.join(a,'capture_ovr1.jpg'),'new game photo');
  for(const i of [1,0,2]) await fresh().restore(tasks[i].id);
  await assert.rejects(fs.stat(path.join(a,photo)),{code:'ENOENT'});
  const same=async(p,q)=>assert((await fs.readFile(p)).equals(await fs.readFile(q)));
  await same(path.join(a,video),movie);
  await same(path.join(a,avatar),asset.photo.output);
  await fs.copyFile(asset.avatar.output,path.join(a,photo));
  const camp=await apply('camp',photo);
  await fs.writeFile(path.join(a,photo),'external modification');
  assert.equal(await fs.readFile(path.join(a,photo),'utf8'),'external modification');
  await fs.unlink(path.join(a,'Documents/g66discrete/capture_ovr1.jpg'));
  await svc.restore(camp.id);
  await same(path.join(a,photo),asset.avatar.output);
  const bad=await apply('video',video);
  await fs.appendFile(path.join(data,bad.id,'before'),'broken');
  await assert.rejects(svc.restore(bad.id),/损坏/);
  await same(path.join(a,video),asset.video.output);
  await fs.rename(path.join(a,'Documents/g66discrete'),path.join(a,'old'));
  await fs.symlink(path.join(a,'old'),path.join(a,'Documents/g66discrete'),'junction');
  await assert.rejects(apply('avatar',avatar),/联接/);
  for(const f of fps) assert.equal(await fs.readFile(path.join(a,f),'utf8'),'unchanged '+f);
  console.log('PASS independent media restore, restart, root switch, conflict, corruption, path guards and FPS sentinels');
}
test().catch(e=>{console.error(e);process.exitCode=1;});
