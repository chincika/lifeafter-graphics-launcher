'use strict';
const {createMedia,captureFiles}=require('./personal-media');
const fs=require('node:fs/promises'),path=require('node:path'),assert=require('node:assert/strict');
(async()=>{
  assert(/^E:[\\/]/i.test(process.env.TEMP));
  const base=await fs.mkdtemp(path.join(process.env.TEMP,'readonly-'));
  const root=path.join(base,'game'),data=path.join(base,'vault');
  const service=()=>createMedia({root:()=>root,data});
  const ro=async p=>!((await fs.stat(p)).mode&0o200);
  for(const dir of ['Documents/g66discrete','Documents/Record/Record'])await fs.mkdir(path.join(root,dir),{recursive:true});
  const jpg=n=>Buffer.from([255,216,...Array(48).fill(n),255,217]);
  const mp4=n=>Buffer.concat([Buffer.from('0000ftyp'),Buffer.alloc(100,n)]);
  const input=process.argv[2]||path.join(base,'src.mp4');
  if(!process.argv[2]){await fs.writeFile(input,mp4(7));await fs.chmod(input,0o444);}
  assert(await ro(input));
  const original=await fs.readFile(input);
  const movie=await service().prepare('video',input,{original:true});
  assert(!(await ro(movie.output)));assert.deepEqual(await fs.readFile(movie.output),original);
  await fs.chmod(movie.output,0o444);
  const exported=path.join(base,'export.mp4');
  await service().exportAsset(movie.id,'video',exported);
  assert(!(await ro(exported)));assert.deepEqual(await fs.readFile(exported),original);
  assert(await ro(input));assert.deepEqual(await fs.readFile(input),original);
  console.log('readonly MP4 import + export PASS',original.length);
  for(const kind of ['video','avatar','photo','camp']){
    const files=kind==='video'?['Documents/Record/Record/1.mp4']:kind==='avatar'?
      ['Documents/g66discrete/mrzh_1.jpg','Documents/g66discrete/g66discrete_mrzh_1.jpg']:captureFiles;
    const before=i=>kind==='video'?mp4(i):jpg(i);
    const paths=files.map(f=>path.join(root,f));
    for(const [i,p] of paths.entries()){
      await fs.writeFile(p,before(i));await fs.chmod(p,0o444);
    }
    const item=kind==='video'?movie:await service().storeImage(kind,jpg(40));
    const st=await fs.stat(paths[0]);
    const apply=()=>service().apply(item.id,files[0],root,kind,[files[0],st.ino,st.size,st.mtimeMs].join('|'),true);
    if(kind==='video'){
      const rename=fs.rename;
      try{
        fs.rename=async(a,b)=>{if(b===paths[0])throw Error('locked');return rename(a,b);};
        await assert.rejects(apply(),/locked/);
        assert(await ro(paths[0]));
      }finally{fs.rename=rename;}
      for(const row of await service().list())await service().restore(row.id);
    }
    const rec=await apply();
    for(const p of paths){assert(!(await ro(p)));await fs.chmod(p,0o444);}
    await service().restore(rec.id);
    for(const [i,p] of paths.entries()){
      assert(await ro(p));assert.deepEqual(await fs.readFile(p),before(i));
      await fs.chmod(p,0o644);
    }
    console.log(kind,'read-only target and restore PASS');
  }
})().catch(e=>{console.error(e);process.exitCode=1;});
