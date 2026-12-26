'use strict';
const fs=require('node:fs/promises'),path=require('node:path'),assert=require('node:assert/strict');
const run=require('node:util').promisify(require('node:child_process').execFile);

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

  const exe=path.join(process.env.RES||__dirname,'backend','LifeAfterBackend.exe');
  const patch=async(action,group='capture')=>{
    const {stdout}=await run(exe,['--personal-media-'+action,game,group,path.join(base,'scripts')],{cwd:base,env,windowsHide:true});
    return JSON.parse(stdout.replace(/^\uFEFF/,''));
  };
  const overlay=path.join(doc,npk),ini=path.join(doc,'update.ini');
  const original=await fs.readFile(ini);
  const part=overlay+'.part';
  await fs.writeFile(part,'updating',{flag:'wx'});
  await assert.rejects(patch('apply'),/正在运行或更新/);
  await cmp(overlay,'stock.npk');
  await fs.rename(part,path.join(base,'part-retained'));
  console.log('blocked commit left original unchanged PASS');
  await fs.rename(overlay,overlay+'.held');
  await patch('apply');
  await fs.rename(overlay+'.held',overlay);
  assert.equal((await patch('status')).capture.state,'shadowed');
  await assert.rejects(patch('apply'),/旧版/);
  await patch('restore');
  await cmp(path.join(game,npk),'clean.npk');
  console.log('shadowed base recovery PASS');
  const applied=await patch('apply');
  assert.equal(applied.package,overlay);
  await fs.writeFile(ini,'[Setting]\nversion=0.261223233.1\n');
  await assert.rejects(patch('restore'),/备份/);
  await fs.writeFile(ini,original);
  const entry=applied.modules[0];
  const file=await fs.open(overlay,'r+');
  const byte=Buffer.alloc(1);
  await file.read(byte,0,1,entry.offset);
  await file.write(Buffer.from([byte[0]^1]),0,1,entry.offset);await file.close();
  await assert.rejects(patch('restore'),/修改|异常|脚本/);
  const reset=await fs.open(overlay,'r+');
  const changed=Buffer.alloc(1);
  await reset.read(changed,0,1,entry.offset);
  assert.equal(changed[0],byte[0]^1);
  await reset.write(byte,0,1,entry.offset);await reset.close();
  await patch('restore');
  await cmp(overlay,'stock.npk');
  console.log('stale backup + external edit rejected, exact restore PASS');
}
test().catch(e=>{console.error(e);process.exitCode=1;});
