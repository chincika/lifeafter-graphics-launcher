'use strict';
// Only local media are writable. Never hand an archive, FPS journal or game directory to the encoder.
const fs = require('node:fs/promises');
const path = require('node:path');
const {randomUUID} = require('node:crypto');
const {execFile} = require('node:child_process');
const {promisify} = require('node:util');
const run = promisify(execFile);
const sizes = {avatar:[272,272], photo:[1600,900], camp:[1920,1080], video:[1280,720]};
const captureFiles=Object.freeze(['Documents/capture_ovr1.jpg','capture_ovr1.jpg','Documents/g66discrete/capture_ovr1.jpg']);
const idPattern = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/;
const limit = 512*1024*1024;
function check(ok, msg='媒体参数无效') { if (!ok) throw new Error(msg); }
function kindOf(kind) { check(typeof kind==='string' && Object.hasOwn(sizes,kind)); return kind; }
const extension = kind => kind==='video' ? '.mp4' : '.jpg';
function mediaPath(kind, file) {
  kindOf(kind);
  check(typeof file==='string' && !file.includes('\\') && !/[<>:"|?*\x00-\x1f]/.test(file));
  const good = kind==='video' ? /^Documents\/Record\/Record\/[\w.-]+\.mp4$/i :
    kind==='avatar' ? /^Documents\/g66discrete\/(?:g66discrete_)?mrzh_[\w.-]+\.jpg$/i :
    /^(?:Documents\/(?:g66discrete\/)?)?capture_ovr1\.jpg$/i;
  check(good.test(file),'只允许当前安装的指定媒体文件');
  return file;
}
async function stat(p) {
  try { return await fs.lstat(p); } catch(e) { if (e.code!=='ENOENT') throw e; }
}
async function dir(p) {
  check(path.isAbsolute(p) && !p.startsWith('\\\\'),'仅支持本地目录');
  let cur=path.parse(p).root;
  for(const part of path.relative(cur,p).split(path.sep)) {
    cur=path.join(cur,part);
    const s=await fs.lstat(cur);
    check(s.isDirectory() && !s.isSymbolicLink(),'目录含联接或链接，已停止');
  }
  return fs.realpath(p);
}
async function regular(p) {
  const s=await stat(p);
  check(s?.isFile() && !s.isSymbolicLink() && s.nlink===1 && s.size>0 && s.size<=limit,
        '媒体文件缺失、被链接、为空或超过 512 MiB');
  return s;
}
async function validate(p,kind) {
  await regular(p);
  const h=await fs.open(p,'r');
  try {
    const b=Buffer.alloc(12);
    await h.read(b,0,12,0);
    check(kind==='video' ? b.toString('ascii',4,8)==='ftyp' : b.readUInt16BE(0)===0xffd8,'文件格式不匹配');
  } finally { await h.close(); }
}
async function equal(a,b) {
  const [x,y]=await Promise.all([regular(a),regular(b)]);
  if(x.size!==y.size) return false;
  const l=await fs.open(a,'r');
  try {
    const r=await fs.open(b,'r');
    try {
      const u=Buffer.alloc(262144),v=Buffer.alloc(262144);
      for(let i=0;i<x.size;i+=u.length) {
        const n=Math.min(x.size-i,u.length);
        if((await l.read(u,0,n,i)).bytesRead!==n || (await r.read(v,0,n,i)).bytesRead!==n ||
           !u.subarray(0,n).equals(v.subarray(0,n))) return false;
      }
      return true;
    } finally { await r.close(); }
  } finally { await l.close(); }
}
async function checksum(p) {
  await regular(p);
  let value=0;
  for await(const bytes of require('node:fs').createReadStream(p)) value=require('node:zlib').crc32(bytes,value);
  return value;
}
async function durable(file,data) {
  const h=await fs.open(file,'wx');
  try { await h.writeFile(JSON.stringify(data)); await h.sync(); } finally { await h.close(); }
}
const readOnly=s=>!!s && !(s.mode & 0o200);
// CopyFile on Windows carries the source's read-only attribute to the new file.
async function copyWritable(a,b){
  await fs.copyFile(a,b,fs.constants.COPYFILE_EXCL);
  const s=await fs.lstat(b);
  check(s.isFile() && !s.isSymbolicLink() && s.nlink===1,'副本路径异常');
  if(readOnly(s)) await fs.chmod(b,s.mode|0o200);
}
// Only the validated game target may need temporary write access for replacement.
async function commitMedia(p,stage,restoreReadOnly=false){
  const old=await stat(p);
  check(!old || (old.isFile() && !old.isSymbolicLink() && old.nlink===1),'拒绝替换链接或非普通文件');
  if(stage && restoreReadOnly) await fs.chmod(stage,0o444);
  if(readOnly(old)) await fs.chmod(p,old.mode|0o200);
  try{
    if(stage) await fs.rename(stage,p);
    else await fs.unlink(p);
  }catch(error){
    if(readOnly(old)){
      const current=await stat(p);
      if(current?.isFile() && current.ino===old.ino && current.dev===old.dev) await fs.chmod(p,old.mode);
    }
    throw error;
  }
}
async function duplicate(a,b) {
  await copyWritable(a,b);
  const h=await fs.open(b,'r+');
  try { await h.sync(); } finally { await h.close(); }
  check(await equal(a,b),'副本与源文件不一致');
}
function number(value, fallback, min, max) {
  if(value===undefined) return fallback;
  check(Number.isFinite(value) && value>=min && value<=max);
  return value;
}
// Use display aspect ratio after rotation, including non-square pixels.
function fitVideo(w,h) {
  return `scale='max(2,round(min(${w},${h}*dar)/2)*2)':'max(2,round(min(${h},${w}/dar)/2)*2)':flags=lanczos,setsar=1`;
}
function encodeArgs(kind,input,out,opts={}) {
  const [w,h]=sizes[kindOf(kind)];
  const video=kind==='video';
  const x=number(opts.x,0.5,0,1), y=number(opts.y,0.5,0,1);
  const zoom=number(opts.zoom,1,1,4);
  const a=['-nostdin','-hide_banner','-loglevel','error','-n','-protocol_whitelist','file',
    '-f',video?'mov':path.extname(input).toLowerCase()==='.png'?'png_pipe':'jpeg_pipe'];
  if(video) a.push('-ss',String(number(opts.start,0,0,86400)));
  a.push('-i',input,'-map',video?'0:V:0':'0:v:0','-map_metadata','-1','-map_chapters','-1');
  if(video) {
    a.push('-vf',fitVideo(w,h)+`,pad=${w}:${h}:(ow-iw)/2:(oh-ih)/2:black`);
  } else {
    const left=kind==='camp' && opts.wide!==true && opts.left!==false;
    const width=left?Math.round(h*0.9735577):w;
    const fit=(opts.fit===undefined?left:opts.fit===true);
    const sw=Math.ceil(width*zoom), sh=Math.ceil(h*zoom);
    let vf='scale='+sw+':'+sh+':force_original_aspect_ratio='+(fit?'decrease':'increase')+':flags=lanczos';
    vf+=',format=yuvj444p';
    vf+=",crop='min(iw,"+width+")':'min(ih,"+h+")':(iw-ow)*"+x+':(ih-oh)*'+y;
    if(left||fit) vf+=',pad='+w+':'+h+':('+width+'-iw)*'+x+':('+h+'-ih)*'+y+':color=0x152739';
    a.push('-vf',vf+',setsar=1');
  }
  if(video) a.push('-t',String(number(opts.duration,15,0.1,300)),'-map','0:a:0?','-c:v','libx264',
    '-pix_fmt','yuv420p','-crf','19','-c:a','aac','-movflags','+faststart');
  else a.push('-frames:v','1','-q:v','2','-pix_fmt','yuvj444p');
  return [...a,out];
}
function createMedia({data,root,encoder}) {
  let tail=Promise.resolve();
  const serial=fn=>{const task=tail.then(fn);tail=task.catch(()=>{});return task;};
  async function vault() {
    await fs.mkdir(data,{recursive:true});
    return dir(data);
  }
  async function game() {
    const p=root();
    check(p && path.isAbsolute(p),'请先选择游戏安装');
    const g=await dir(p);
    await dir(path.join(g,'Documents'));
    const v=await vault();
    for(const [a,b] of [[g,v],[v,g]]) check(path.relative(a,b).startsWith('..'+path.sep) ||
      path.isAbsolute(path.relative(a,b)),'媒体备份目录必须独立于游戏目录');
    return g;
  }
  // Diagnostic only. Never use a matching layout to authorize an archive write.
  async function inspectLayout() {
    const profile=require('./media-profile.json');
    const root=await game();
    const docs=path.join(root,'Documents');
    const config=path.join(docs,'update.ini');
    if(!(await stat(config)) || (await regular(config)).size>65536) return 'unknown';
    if(!/^version\s*=\s*0\.261215214\.7\s*$/im.test(await fs.readFile(config,'utf8'))) return 'unknown';
    const name='script.py314.lc.npk';
    if((await regular(path.join(docs,name))).size!==profile.overlay.length) return 'changed';
    const base=path.join(root,name);
    if((await regular(base)).size!==profile.base.length) return 'changed';
    const h=await fs.open(base,'r');
    try {
      for(const {length,position,crc} of Object.values(profile.base.entries)) {
        const buf=Buffer.alloc(length);
        if((await h.read(buf,0,length,position)).bytesRead!==length || require('node:zlib').crc32(buf)!==crc) return 'changed';
      }
      return 'sample';
    } finally { await h.close(); }
  }
  async function storeImage(kind,bytes) {
    check(kindOf(kind)!=='video' && bytes.length>0 && bytes.length<=16*1024*1024);
    const id=randomUUID(), folder=path.join(await vault(),id);
    await fs.mkdir(folder);
    const output=path.join(folder,'asset.jpg');
    await fs.writeFile(output,bytes,{flag:'wx'});
    await validate(output,kind);
    await durable(path.join(folder,'asset.json'),{kind});
    return {id,kind,size:sizes[kind]};
  }
  async function probeVideo(input){
    check(path.isAbsolute(input) && /\.(mp4|mov|m4v)$/i.test(input),'请选择 MP4、MOV 或 M4V 视频');
    await regular(input);
    const args=['-nostdin','-hide_banner','-protocol_whitelist','file,pipe','-f','mov','-i',input,
      '-map','0:V:0','-frames:v','1','-an','-vf',fitVideo(960,960),'-c:v','mjpeg','-f','image2pipe','pipe:1'];
    let report,image;
    try{
      const r=await run(encoder,args,{encoding:'buffer',timeout:25000,maxBuffer:4194304,windowsHide:true});
      image=r.stdout;report=r.stderr.toString();
    }catch(e){
      const log=String(e.stderr||'');
      if(/moov atom not found/i.test(log))throw Error('缺少视频索引，请确认文件已下载或录制完成。');
      if(/matches no streams/.test(log))throw Error('文件中没有可解码的视频画面。');
      throw Error('备用解码器无法读取视频，请尝试 H.264 编码的 MP4。');
    }
    check(image.length>2 && image[0]===255 && image[1]===216,'未解码到视频画面');
    const time=report.match(/Duration:\s*(\d+):(\d+):([\d.]+)/);
    const dims=report.match(/Video:[^\r\n]*?\b(\d{2,5})x(\d{2,5})\b/);
    return {image,duration:time?Number(time[1])*3600+Number(time[2])*60+Number(time[3]):null,
      dimensions:dims?dims[1]+' × '+dims[2]:null};
  }
  async function prepare(kind,input,opts) {
    kindOf(kind);
    check(path.isAbsolute(input) && (kind==='video'?/\.(mp4|mov|m4v)$/i:/\.(jpe?g|png)$/i).test(input));
    await regular(input);
    const original=kind==='video' && opts?.original===true;
    if(original) {check(/\.mp4$/i.test(input),'原片模式仅支持 MP4');await validate(input,'video');}
    else check(path.isAbsolute(encoder) && (await stat(encoder))?.isFile(),'尚未安装独立视频与图片处理组件');
    const id=randomUUID(), folder=path.join(await vault(),id);
    await fs.mkdir(folder);
    const output=path.join(folder,'asset'+extension(kind));
    if(original) await duplicate(input,output);
    else await run(encoder,encodeArgs(kind,input,output,opts),{windowsHide:true,timeout:180000,maxBuffer:65536});
    await validate(output,kind);
    await durable(path.join(folder,'asset.json'),{kind});
    return {id,kind,output,size:sizes[kind]};
  }
  async function assetPath(id,kind) {
    check(typeof id==='string' && idPattern.test(id)); kindOf(kind);
    const v=await vault(),folder=await dir(path.join(v,id));
    const meta=JSON.parse(await fs.readFile(path.join(folder,'asset.json'),'utf8'));
    check(meta.kind===kind,'素材类型已变化');
    const p=path.join(folder,'asset'+extension(kind));
    await validate(p,kind);
    return p;
  }
  async function exportAsset(id,kind,out) {
    check(typeof id==='string' && idPattern.test(id));
    check(path.isAbsolute(out) && path.extname(out).toLowerCase()===extension(kindOf(kind)));
    const v=await vault(),folder=await dir(path.join(v,id));
    const p=path.join(folder,'asset'+extension(kind));
    const dest=await dir(path.dirname(out));
    for(const protectedPath of [v,await game()]) {
      const rel=path.relative(protectedPath,dest);
      check(rel==='..' || rel.startsWith('..'+path.sep) || path.isAbsolute(rel),'请另存到游戏和备份目录之外');
    }
    check(!await stat(out),'请为导出副本选择新文件名');
    await validate(p,kind);
    await duplicate(p,out);
    return {output:out};
  }
  async function target(g,kind,file) {
    const p=path.join(g,mediaPath(kind,file));
    await dir(path.dirname(p));
    return p;
  }
  async function records(g) {
    const v=await vault(), rows=[];
    for(const name of await fs.readdir(v)) {
      if(!idPattern.test(name)) continue;
      const d=path.join(v,name);
      await dir(d);
      const rec=path.join(d,'intent.json');
      if(!await stat(rec)) continue;
      await regular(rec);
      const j=JSON.parse(await fs.readFile(rec,'utf8'));
      check((j.version===1 || j.version===2) && j.id===name && typeof j.original==='boolean' && typeof j.game==='string');
      mediaPath(j.kind,j.file);
      if(j.game!==g || await stat(path.join(d,'closed'))) continue;
      rows.push({...j,folder:d});
    }
    return rows;
  }
  async function status(j) {
    const p=await target(j.game,j.kind,j.file);
    if(!await stat(p)) return j.original?'changed':'original';
    if(await equal(p,path.join(j.folder,'after'))) {
      check(await checksum(p)===j.afterCRC,'替换文件已变化');
      return 'applied';
    }
    if(j.original && await equal(p,path.join(j.folder,'before'))) return 'original';
    return 'changed';
  }
  async function members(j) {
    // Version 1 records describe only the original target (and optional avatar pair).
    if(j.version===2){
      check(['photo','camp'].includes(j.kind) && Array.isArray(j.copies) && j.copies.length===3 &&
        j.file===captureFiles[0] && !j.pair,'照片恢复记录异常');
      const parts=[];
      for(const [i,meta] of j.copies.entries()){
        check(meta.file===captureFiles[i] && typeof meta.original==='boolean' &&
          typeof meta.unchanged==='boolean' && (!meta.unchanged || meta.original),'照片副本记录异常');
        const folder=i?await dir(path.join(j.folder,'copy-'+i)):j.folder;
        parts.push({...j,folder,file:meta.file,original:meta.original,readOnly:meta.readOnly,beforeCRC:meta.beforeCRC,unchanged:meta.unchanged});
      }
      return parts;
    }
    if(!j.pair) return [j];
    const expected='Documents/g66discrete/g66discrete_'+path.posix.basename(j.file);
    check(j.kind==='avatar' && j.pair===expected,'关联照片记录异常');
    const folder=await dir(path.join(j.folder,'paired'));
    return [j,{...j,pair:null,folder,file:expected,readOnly:j.pairReadOnly,beforeCRC:j.pairCRC}];
  }
  async function groupStatus(j) {
    const all=await members(j);
    const result=await Promise.all(all.filter(part=>!part.unchanged).map(status));
    if(result.includes('changed'))return 'changed';
    return result.includes('applied')?'applied':'original';
  }
  async function list() {
    const rows=await records(await game());
    return Promise.all(rows.map(async j=>({id:j.id,kind:j.kind,file:j.file,time:j.time,state:await groupStatus(j).catch(()=>'changed'),copies:j.copies?.length||1,paired:!!j.pair})));
  }
  async function swap(j,restore) {
    const {folder,kind,file}=j;
    const p=await target(j.game,kind,file);
    const from=path.join(folder,restore?'before':'after');
    const removing=restore && !j.original;
    const stage=p+'.'+randomUUID()+'.media-stage';
    if(!removing) {
      await validate(from,kind);
      check(await checksum(from)===(restore?j.beforeCRC:j.afterCRC),'备份或素材已损坏');
      await duplicate(from,stage);
    }
    check(await game()===j.game,'游戏目录已切换');
    check(await status(j)===(restore?'applied':'original'),'目标已被外部修改，停止写入');
    if(removing) {
      // Only an unchanged file created by this transaction is removable. A copy is retained in after.
      await commitMedia(p,null);
    } else if(!restore && !j.original) {
      await fs.link(stage,p);
      await fs.unlink(stage);
    } else {
      await commitMedia(p,stage,restore && j.readOnly);
    }
    check(await status(j)===(restore?'original':'applied'),'写入结果异常，请保留媒体恢复记录');
  }
  // Snapshot existing names before inviting the user to take a new photo.
  async function nextFile(kind,signal,timeout=90000,onReady) {
    check(kind==='video'||kind==='avatar');
    const g=await game(), video=kind==='video';
    const relative=video?'Documents/Record/Record':'Documents/g66discrete';
    const folder=path.join(g,relative);
    await dir(folder);
    const names=async()=>(await fs.readdir(folder)).filter(n=>video?/^[\w.-]+\.mp4$/i.test(n):/^mrzh_[\w.-]+\.jpg$/i.test(n));
    const prior=new Set((await fs.readdir(folder)).map(n=>n.toLowerCase()));
    onReady?.();
    const end=Date.now()+timeout;
    let previous='',stable=0;
    while(Date.now()<end) {
      await require('node:timers/promises').setTimeout(250,null,{signal});
      check(await game()===g,'游戏目录已切换');
      await dir(folder);
      const files=(await names()).filter(n=>!prior.has(n.toLowerCase()));
      check(files.length<=1,'同时出现多份新媒体，请手动选择');
      if(!files.length){previous='';stable=0;continue;}
      const file=mediaPath(kind,relative+'/'+files[0]);
      const p=await target(g,kind,file),s=await stat(p);
      if(!s || !s.size){previous='';stable=0;continue;}
      const key=[file,s.ino,s.size,s.mtimeMs].join('|');
      stable=key===previous?stable+1:0;
      previous=key;
      if(stable>=(video?6:2)) {
        await validate(p,kind);
        const pairName='g66discrete_'+files[0];
        return {file,game:g,identity:key,includePair:!video&&!prior.has(pairName.toLowerCase())};
      }
    }
    throw Error('等待新媒体超时，未写入文件');
  }
  async function applyCapture(g,v,kind,source){
    const id=randomUUID(),folder=path.join(v,id),copies=[];
    const subdir=path.join(g,'Documents','g66discrete');
    if(!await stat(subdir)) await fs.mkdir(subdir);
    await dir(subdir);
    await fs.mkdir(folder);
    // Back up every distinct original before changing any of the three lookup paths.
    for(const [i,file] of captureFiles.entries()){
      const dest=await target(g,kind,file);
      const home=i?path.join(folder,'copy-'+i):folder;
      if(i) await fs.mkdir(home);
      const prior=await stat(dest),original=!!prior,before=path.join(home,'before');
      if(original){
        await validate(dest,kind);
        await duplicate(dest,before);
      }
      await duplicate(source,path.join(home,'after'));
      copies.push({file,original,readOnly:readOnly(prior),unchanged:original && await equal(before,source),
        beforeCRC:original?await checksum(before):null});
    }
    check(copies.some(c=>!c.unchanged),'三处照片已一致，无需替换');
    const j={version:2,id,game:g,kind,file:copies[0].file,original:copies[0].original,
      time:Date.now(),copies,afterCRC:await checksum(source)};
    await durable(path.join(folder,'intent.json'),j);
    const parts=await members({...j,folder});
    const attempted=[];
    try{
      for(const part of parts){
        if(part.unchanged) continue;
        attempted.push(part);
        await swap(part,false);
      }
      for(const part of parts) check(await status(part)==='applied','照片副本已变化');
    }catch(error){
      const failures=[];
      for(const part of attempted.reverse()){
        try{if(await status(part)==='applied') await swap(part,true);}
        catch(e){failures.push(e.message);}
      }
      if(!failures.length && await groupStatus({...j,folder})==='original')
        await durable(path.join(folder,'closed'),{at:Date.now(),rolledBack:true});
      else throw Error(error.message+'，已保留照片备份，请检查恢复记录。');
      throw error;
    }
    return {id,kind,file:j.file,copies:copies.length};
  }
  async function apply(asset,file,expectedGame,expectedKind,identity,includePair=false) {
    check(idPattern.test(asset) && typeof asset==='string');
    const g=await game();
    check(expectedGame===g,'请重新确认当前游戏目录');
    const v=await vault(), a=path.join(v,asset);
    await dir(a);
    const {kind}=JSON.parse(await fs.readFile(path.join(a,'asset.json'),'utf8'));
    check(!expectedKind || kind===expectedKind,'素材类型已变化');
    const p=await target(g,kind,file);
    const source=path.join(a,'asset'+extension(kind));
    await validate(source,kind);
    const group=k=>k==='photo'||k==='camp'?'capture':k;
    check(!(await records(g)).some(j=>group(j.kind)===group(kind)),'请先恢复已有媒体任务');
    if(group(kind)==='capture') return applyCapture(g,v,kind,source);
    const info=await stat(p),original=Boolean(info);
    if(identity) check(info && [file,info.ino,info.size,info.mtimeMs].join('|')===identity,'选中的媒体已经变化');
    check(original || group(kind)==='capture','请选择游戏生成的照片或录像');
    if(original) {
      await validate(p,kind);
      check(!await equal(p,source),'内容相同，无需替换');
    }
    const id=randomUUID(),folder=path.join(v,id);
    await fs.mkdir(folder);
    const before=path.join(folder,'before'),after=path.join(folder,'after');
    if(original) await duplicate(p,before);
    await duplicate(source,after);
    const j={version:1,id,game:g,kind,file,original,readOnly:readOnly(info),time:Date.now(),
      beforeCRC:original?await checksum(before):null,afterCRC:await checksum(after)};
    if(includePair && identity && kind==='avatar' && /^mrzh_/i.test(path.posix.basename(file))){
      const companion='Documents/g66discrete/g66discrete_'+path.posix.basename(file);
      const candidate=await target(g,kind,companion);
      const pairInfo=await stat(candidate);
      if(pairInfo && Math.abs(pairInfo.mtimeMs-info.mtimeMs)<3000 && !(await equal(candidate,source))){
        await validate(candidate,kind);
        const destination=path.join(folder,'paired');
        await fs.mkdir(destination);
        const backup=path.join(destination,'before');
        await duplicate(candidate,backup);
        await duplicate(after,path.join(destination,'after'));
        j.pair=companion;
        j.pairReadOnly=readOnly(pairInfo);
        j.pairCRC=await checksum(backup);
      }
    }
    await durable(path.join(folder,'intent.json'),j);
    const parts=await members({...j,folder});
    try {
      for(const part of parts)await swap(part,false);
    } catch(error) {
      for(const part of parts.reverse()) {
        if(await status(part)==='applied') await swap(part,true);
      }
      throw error;
    }
    return {id,file,kind};
  }
  // Explicit restoration trusts the original backup, not the game's upload cache.
  // Automatic rollback still uses swap() and only undoes our exact writes.
  async function restoreTarget(part,create=false){
    check(await game()===part.game,'游戏目录已切换');
    const file=mediaPath(part.kind,part.file);
    let parent=part.game;
    for(const name of file.split('/').slice(0,-1)){
      parent=path.join(parent,name);
      if(!await stat(parent)){
        if(!create) return null;
        await fs.mkdir(parent);
      }
      await dir(parent);
    }
    const p=path.join(part.game,file),s=await stat(p);
    check(!s || (s.isFile() && !s.isSymbolicLink() && s.nlink===1),'恢复目标不是独立普通文件');
    return {p,s};
  }
  async function restore(id) {
    const j=(await records(await game())).find(r=>r.id===id);
    check(j,'当前目录无此恢复记录');
    const parts=await members(j);
    // Check every original before touching any member, including the paired avatar.
    for(const part of parts){
      await restoreTarget(part);
      if(!part.original) continue;
      const before=path.join(part.folder,'before');
      await validate(before,part.kind);
      check(await checksum(before)===part.beforeCRC,'备份或素材已损坏');
    }
    for(const part of parts){
      const dest=await restoreTarget(part,part.original);
      if(!dest) continue;
      const {p,s}=dest;
      if(part.original){
        const before=path.join(part.folder,'before');
        if(s && s.size && s.size<=limit && await equal(p,before)){
          if(typeof part.readOnly==='boolean' && readOnly(s)!==part.readOnly)
            await fs.chmod(p,part.readOnly?0o444:0o644);
          continue;
        }
        const stage=p+'.'+randomUUID()+'.media-stage';
        await duplicate(before,stage);
        check(await checksum(stage)===part.beforeCRC,'原始备份已变化');
        await restoreTarget(part,true);
        await commitMedia(p,stage,part.readOnly);
      }else if(s){
        // No file existed before application. Retain later game-generated content.
        const after=path.join(part.folder,'after');
        if(!s.size || s.size>limit || !await equal(p,after).catch(()=>false)){
          const saved=path.join(part.folder,'post-upload-'+randomUUID());
          await copyWritable(p,saved);
          const current=await restoreTarget(part);
          check(current?.s?.ino===s.ino && current.s.size===s.size && current.s.mtimeMs===s.mtimeMs &&
            (await fs.stat(saved)).size===s.size,'文件仍在写入，请稍后恢复');
        }
        await restoreTarget(part);
        await commitMedia(p,null);
      }
    }
    for(const part of parts){
      const dest=await restoreTarget(part);
      check(part.original ? dest?.s && await equal(dest.p,path.join(part.folder,'before')) &&
        await checksum(dest.p)===part.beforeCRC : !dest?.s,'恢复未完成，请重试，备份已保留');
    }
    await durable(path.join(j.folder,'closed'),{at:Date.now()});
    return {id,restored:true};
  }
  return {prepare,probeVideo,inspectLayout,storeImage,assetPath,exportAsset,game,nextFile,list:()=>serial(list),apply:(...args)=>serial(()=>apply(...args)),
    restore:id=>serial(()=>restore(id))};
}
module.exports={copyWritable,captureFiles,createMedia,mediaPath,encodeArgs,sizes};

