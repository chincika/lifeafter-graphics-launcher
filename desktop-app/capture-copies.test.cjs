'use strict';
const fs=require('node:fs/promises'),path=require('node:path'),assert=require('node:assert/strict');
const {createMedia,captureFiles}=require('./personal-media');
(async()=>{
  const parent=process.env.TEMP;
  assert(/^E:[\\/]/i.test(parent));
  const base=await fs.mkdtemp(path.join(parent,'capture-'));
  const game=path.join(base,'game'),data=path.join(base,'vault');
  const open=()=>createMedia({root:()=>game,data});
  await fs.mkdir(path.join(game,'Documents','g66discrete'),{recursive:true});
  const files=captureFiles.map(f=>path.join(game,f));
  const jpeg=n=>Buffer.from([255,216,...Array(30).fill(n),255,217]);
  const source=jpeg(8);
  const a=await open().storeImage('photo',source);
  const apply=()=>open().apply(a.id,captureFiles[0],game,'photo');
  const same=async values=>{for(const [i,f] of files.entries())assert.deepEqual(await fs.readFile(f),values[i]);};
  const prior=[jpeg(2),jpeg(3),jpeg(3)];
  for(const [i,f] of files.entries())await fs.writeFile(f,prior[i]);
  if(process.env.OLD){
    const legacy=require(path.join(process.env.OLD,'personal-media')).createMedia({root:()=>game,data});
    const prev=await legacy.apply(a.id,captureFiles[0],game,'photo');
    await same([source,prior[1],prior[2]]);
    assert.equal((await open().list())[0].copies,1);
    await open().restore(prev.id);await same(prior);
    console.log('legacy stale files reproduced and v1 restore PASS');
  }
  const r=await apply();await same([source,source,source]);await open().restore(r.id);await same(prior);
  await fs.writeFile(files[0],source);
  const fix=await apply();await same([source,source,source]);await open().restore(fix.id);
  await same([source,prior[1],prior[2]]);
  const mixed=await apply();
  await fs.unlink(files[0]);
  await fs.writeFile(files[1],Buffer.alloc(0));
  await fs.writeFile(files[2],jpeg(12));
  await open().restore(mixed.id);await same([source,prior[1],prior[2]]);
  console.log('deleted, empty and replaced copies restored from three backups PASS');
  await fs.writeFile(files[0],prior[0]);
  const rename=fs.rename;
  fs.rename=async(from,to)=>{if(to===files[2])throw Error('busy');return rename(from,to);};
  try{await assert.rejects(apply(),/busy/);}finally{fs.rename=rename;}
  await same(prior);assert.equal((await open().list()).length,0);
  console.log('three copies, unchanged primary, restart restore and third write rollback PASS');
})().catch(e=>{console.error(e);process.exitCode=1});
