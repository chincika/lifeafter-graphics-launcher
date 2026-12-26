'use strict';
const fs=require('node:fs/promises'),path=require('node:path'),assert=require('node:assert/strict');
const run=require('node:util').promisify(require('node:child_process').execFile);
const {createMedia}=require(path.join(__dirname,'personal-media'));
async function test() {
  const [encoder,parent,lab]=process.argv.slice(2);
  assert(/^E:[\\/]/i.test(parent)&&/^E:[\\/]/i.test(lab));
  const base=await fs.mkdtemp(path.join(parent,'fps-media-'));
  const game=path.join(base,'game'),doc=path.join(game,'Documents'),config=path.join(doc,'configs','qualityconfig');
  for(const p of ['configs','g66discrete','Record/Record']) await fs.mkdir(path.join(doc,p),{recursive:true});
  const cp=(f,out)=>fs.copyFile(path.join(lab,f),out,fs.constants.COPYFILE_EXCL);
  const npk='script.py314.lc.npk';
  await cp('clean.npk',path.join(game,npk));
  await cp('stock.npk',path.join(doc,npk));
  await cp('fixture/game/Documents/update.ini',path.join(doc,'update.ini'));
  await cp('consent.txt',path.join(base,'consent.txt'));
  await fs.writeFile(path.join(game,'mingrizhihou.exe'),'fixture only');
  await fs.writeFile(path.join(base,'root.txt'),game);
  const q=JSON.parse((await fs.readFile(path.join(lab,'frame.before'),'utf8')).replace(/^\uFEFF/,''));
  const frame=n=>fs.writeFile(config,JSON.stringify({...q,frame:n}));
  await frame(4);
  const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!k.startsWith('LIFEAFTER_')));
  env.LIFEAFTER_NO_STATS='1';
  for(const [key,value] of Object.entries({FPS_CONSENT_FILE:'consent.txt',LAUNCHER_DATA_DIR:'logs',SAVED_ROOT_FILE:'root.txt',PROFILE_BACKUP_DIR:'profiles',FPS_BACKUP_DIR:'legacy',NATIVE_FPS_BACKUP_DIR:'fps'})) env['LIFEAFTER_'+key]=path.join(base,value);
  const fps=async action=>{
    const {stdout}=await run(path.join(__dirname,'backend','LifeAfterBackend.exe'),['--native-fps-'+action,game],{cwd:base,env,windowsHide:true});
    const s=JSON.parse(stdout.replace(/^\uFEFF/,''));
    console.log(action,s.state,'restore',s.restoreAvailable);
    return s;
  };
  const cmp=async (p,stock)=>{
    const f=await fs.open(p),b=await fs.open(path.join(lab,stock));
    try {
      const n=(await f.stat()).size;
      assert.equal(n,(await b.stat()).size);
      const x=Buffer.alloc(1048576),y=Buffer.alloc(1048576);
      for(let i=0;i<n;i+=x.length){
        const len=Math.min(n-i,x.length);
        assert.equal((await f.read(x,0,len,i)).bytesRead,len);
        assert.equal((await b.read(y,0,len,i)).bytesRead,len);
        assert(x.equals(y));
      }
    } finally {await f.close();await b.close();}
  };
  const service=()=>createMedia({root:()=>game,data:path.join(base,'media'),encoder});
  const m=service(),g=await m.game();
  const delta=process.argv[5]==='delta8';
  if(!delta) assert.equal(await m.inspectLayout(),'sample');
  const image=path.join(base,'src.png'),movie=path.join(base,'src.mp4');
  const gen=(...args)=>run(encoder,['-hide_banner','-loglevel','error','-f','lavfi','-i','testsrc=size=640x360:rate=10',...args]);
  await gen('-frames:v','1',image);await gen('-t','1','-c:v','libx264',movie);
  const avatar='Documents/g66discrete/mrzh_01.jpg',photo='Documents/capture_ovr1.jpg',video='Documents/Record/Record/01.mp4';
  const assets={};
  for(const k of ['avatar','photo','camp','video']) assets[k]=await m.prepare(k,k==='video'?movie:image);
  await fs.copyFile(assets.photo.output,path.join(g,avatar));
  await fs.copyFile(movie,path.join(g,video));
  const put=(k,file)=>m.apply(assets[k].id,file,g,k);
  if(process.argv[5]==='legacy5') {
    const old=path.join(base,'fps','apply');
    await fs.cp(path.join(lab,'fixture/backups/apply'),old,{recursive:true});
    const f=path.join(old,'adaptive-journal.json');
    const j=JSON.parse((await fs.readFile(f,'utf8')).replace(/^\uFEFF/,''));
    j.root=game;
    await fs.writeFile(f,JSON.stringify(j));
    await fs.copyFile(path.join(lab,'patched.npk'),path.join(doc,npk));
    await frame(10);
    const task=await put('camp',photo);
    const s=await fps('status');
    assert(s.state==='partial' && s.restoreAvailable && !s.applyAvailable);
    assert.equal((await fps('restore')).state,'official');
    assert.equal((await m.list())[0].state,'applied');
    await service().restore(task.id);
    await cmp(path.join(game,npk),'clean.npk');
    await cmp(path.join(doc,npk),'fixture/backups/apply/original-delta.npk');
    assert.equal(JSON.parse(await fs.readFile(config,'utf8')).frame,4);
    console.log('Revision 5 recovery with camp PASS');
    return;
  }
  assert((await fps('status')).applyAvailable);
  const patch=async(action,group)=>{
    const {stdout}=await run(path.join(__dirname,'backend','LifeAfterBackend.exe'),['--personal-media-'+action,game,group,path.join(base,'scripts')],{cwd:base,env,windowsHide:true});
    const r=JSON.parse(stdout.replace(/^\uFEFF/,''));
    console.log(group,action,r.state,path.relative(game,r.package||game));assert.equal(r.state,action==='apply'?'patched':'original');
  };
  for(const first of [true,false]){
    if(first) await fps('enable-follow');
    await patch('apply','avatar');await patch('apply','capture'); const tasks=[await put('avatar',avatar),await put(first?'photo':'camp',photo),await put('video',video)];
    if(!first) await fps('enable-follow');
    await frame(11);
    if(!delta) assert.equal(await m.inspectLayout(),'changed');
    if(first){
      const file=await fs.open(path.join(delta?doc:game,npk),'r+');
      const byte=Buffer.alloc(1);
      await file.read(byte,0,1,128);
      try{
        await file.write(Buffer.from([byte[0]^1]),0,1,128);
        await file.close();
        assert.equal((await fps('status')).restoreAvailable,false);
        console.log('unknown change blocked PASS');
      } finally {
        await file.close();
        const reset=await fs.open(path.join(delta?doc:game,npk),'r+');
        await reset.write(byte,0,1,128);await reset.close();
      }
    }
    const state=await fps('status');
    assert(state.state==='native' && state.restoreAvailable);
    const undo=async()=>{for(const j of tasks) await service().restore(j.id);};
    if(!first){await patch('restore','avatar');await patch('restore','capture');await undo();assert((await fps('status')).restoreAvailable);}
    assert.equal((await fps(first?'restore':'repair-startup')).state,'official');
    if(first){await patch('restore','capture');await patch('restore','avatar');assert((await service().list()).every(x=>x.state==='applied')); await undo();}
    assert.equal(JSON.parse(await fs.readFile(config,'utf8')).frame,4);
    await cmp(path.join(game,npk),'clean.npk');await cmp(path.join(doc,npk),'stock.npk');
    assert.equal((await m.list()).length,0);
    console.log(first?'FPS first PASS':'media first PASS');
  }
}
test().catch(e=>{console.error(e);process.exitCode=1;});
