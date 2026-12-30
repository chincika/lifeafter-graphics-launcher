#!/usr/bin/env node
'use strict';
// Offline publisher for the V5 native hotfix feed. CLI uses the pinned public key only.
// No network calls, key generation, shell execution, upload, or private-key access.
const fs=require('node:fs'), p=require('node:path'), crypto=require('node:crypto');
const decoder=new TextDecoder('utf-8',{fatal:true});
const ORIGIN='https://github.com/chincika/lifeafter-graphics-launcher/releases/download/launcher-components/';
const PIN=crypto.createPublicKey({key:Buffer.from('MCowBQYDK2VwAyEAyLA7Dl2HW1h/otkg1SvmuZuyCXBeG8K/WKKtn1KlvI8=','base64'),format:'der',type:'spki'});
const CHANNEL={components:['lifeafter-component-feed','components-v5.json'],updater:['lifeafter-updater-feed','updater-v5.json']};
const DATA='native-v5-data-1', RUNTIME='native-win32-v5', PE='native-v5-pe-1', NEW='native-win32-v5-hf12';
const MiB=1024**2, PAYLOAD=256*1024, ver=/^5\.(0|[1-9]\d{0,8})\.(0|[1-9]\d{0,8})$/;
const slots={backend:{'network-policy.json':4096},renderer:{'app-icon.png':2*MiB,'installed-background.png':8*MiB,'support-coffee.png':2*MiB,'cover.png':8*MiB,'lifeafter-logo.png':2*MiB,'app.ico':MiB,'remote-index.html':512*1024,'remote-app.js':512*1024,'remote-styles.css':512*1024},updater:{'download-policy.json':4096},'native-runtime':{'launcher-runtime.exe':64*MiB},'native-updater':{'launcher-updater.exe':64*MiB}};
function need(x,msg){if(!x)throw Error(msg)}
const sha=b=>crypto.createHash('sha256').update(b).digest('hex');
const own=(o,k)=>Object.prototype.hasOwnProperty.call(o,k);
const validInt=(n,lo=1,hi=Number.MAX_SAFE_INTEGER)=>Number.isSafeInteger(n)&&n>=lo&&n<=hi;
function obj(v){return v!==null&&typeof v==='object'&&!Array.isArray(v)}
function keys(v,req,opt=[]){need(obj(v)&&req.every(k=>own(v,k))&&Object.keys(v).every(k=>req.includes(k)||opt.includes(k)),'Invalid or unexpected fields; expected '+req.join(','))}
function channel(c){need(own(CHANNEL,c),'Bad channel');return CHANNEL[c]}
function checkParents(path){
 const abs=p.resolve(path); let cur=p.parse(abs).root;
 for(const part of abs.slice(cur.length).split(p.sep).filter(Boolean)){cur=p.join(cur,part);const s=fs.lstatSync(cur);need(!s.isSymbolicLink(),'Refusing linked path '+cur)}
 return abs
}
function root(dir){dir=checkParents(dir);need(fs.statSync(dir).isDirectory(),'Not a directory');return dir}
function read(file,limit){file=checkParents(file);const fd=fs.openSync(file,'r');try{const stat=fs.fstatSync(fd);need(stat.isFile()&&stat.size>0&&stat.size<=limit,'Missing, empty or oversized file: '+p.basename(file));const buf=Buffer.alloc(stat.size);let n=0;while(n<buf.length){const m=fs.readSync(fd,buf,n,buf.length-n,null);need(m>0,'Short input');n+=m}need(fs.fstatSync(fd).size===buf.length,'File changed during read');return buf}finally{fs.closeSync(fd)}}
function json(b){return JSON.parse(decoder.decode(b))}
function sourcePath(dir,name){
 need(typeof name==='string'&&name.length>0&&name.length<=240&&!name.includes('\\')&&!name.includes(':')&&name.split('/').every(x=>/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(x)&&!x.endsWith('.')&&!/^(?:CON|PRN|AUX|NUL|(?:COM|LPT)[0-9])(?:\.|$)/i.test(x)),'Unsafe relative source file');
 return p.join(dir,...name.split('/'))
}
function makeNew(d){d=p.resolve(d);root(p.dirname(d));fs.mkdirSync(d);return root(d)}
function output(d,n,b){fs.writeFileSync(p.join(d,n),b,{flag:'wx'})}
function pack(v){return Buffer.from(JSON.stringify(v),'utf8')}
function token(c,f){return 'v5-'+c.id+'-'+f.sha256+'-'+f.name}
function idKey(c){return c.id+'@'+c.minVersion}
function isPe(c){return c.id==='native-runtime'||c.id==='native-updater'}
function component(c,profile) {
 const binary=isPe(c);keys(c,['id','format','runtime','revision','action','minVersion','maxVersion','files',...(binary?['abi','baseVersion','securityBuild']:[])],binary?['minimumFallbackRevision']:[]);
 need(own(slots,c.id)&&(profile==='updater'?['updater','native-updater']:['backend','renderer','native-runtime']).includes(c.id),'Wrong slot/channel');
 need(typeof c.minVersion==='string'&&ver.test(c.minVersion)&&c.minVersion===c.maxVersion,'Tools require exact official 5.x.y target');
 need(validInt(c.revision),'Invalid component revision');need(Array.isArray(c.files),'Missing files');
 if(binary){
  need(c.runtime===NEW&&c.format===PE&&c.abi==='win64-1'&&c.baseVersion===c.minVersion&&['apply','disable'].includes(c.action)&&validInt(c.securityBuild,0,2147483647)&&(c.id==='native-runtime'||c.securityBuild===0),'Invalid target/role/security build or PE action')
 }else need(c.runtime===RUNTIME&&c.format===DATA&&['apply','disable'].includes(c.action),'Invalid data target/action');
 if(binary) need((!own(c,'minimumFallbackRevision')||validInt(c.minimumFallbackRevision,0,c.revision)),'Invalid minimumFallbackRevision');
 if(c.action==='disable'){need(!c.files.length,'Disable cannot carry files');return}
 need(c.files.length>0&&c.files.length<=Object.keys(slots[c.id]).length,'Invalid file count');
 const names=new Set();
 for(const f of c.files){
  keys(f,['name','size','sha256','url']);need(own(slots[c.id],f.name)&&!names.has(f.name),'Unknown or duplicate asset');names.add(f.name);
  need(validInt(f.size,binary?1024:1,slots[c.id][f.name])&&/^[a-f0-9]{64}$/.test(f.sha256),'Bad asset hash/size');need(f.url===ORIGIN+token(c,f)&&token(c,f).length<=128,'Asset URL must be immutable V5 release slug')
 }
}
function validateFeed(feed,profile){
 keys(feed,['schema','kind','sequence','components'],['announcement']);
 need(feed.schema===1&&feed.kind===channel(profile)[0]&&validInt(feed.sequence)&&Array.isArray(feed.components)&&feed.components.length>0&&feed.components.length<=64,'Invalid feed header');
 const ids=new Set();for(const c of feed.components){component(c,profile);need(!ids.has(idKey(c)),'Duplicate slot and base');ids.add(idKey(c))}
 if(own(feed,'announcement')){const a=feed.announcement;keys(a,['title','body']);need(typeof a.title==='string'&&typeof a.body==='string'&&a.title.trim()&&a.body.trim()&&[...a.title].length<=100&&[...a.body].length<=12000,'Invalid announcement')}
}
function utf8data(b){const str=decoder.decode(b);need(!str.includes('\x00'),'NUL not accepted in text assets');return str}
function validBytes(c,f,b){
 need(b.length===f.size&&sha(b)===f.sha256,'Asset size/hash mismatch: '+f.name);
 if(isPe(c)){
  need(b.length>=1024&&b.readUInt16LE(0)===0x5a4d,'Not a PE');const o=b.readUInt32LE(60);need(o>=64&&o<=b.length-88&&b.readUInt32LE(o)===0x4550&&b.readUInt16LE(o+4)===0x8664&&b.readUInt16LE(o+24)===0x20b,'Not AMD64 PE32+');
  const flags=b.readUInt16LE(o+22);need((flags&2)!==0&&(flags&0x2000)===0,'Not executable or is DLL');
  const role=c.id==='native-runtime'?'runtime':'updater';const mark=Buffer.from('LA5-HF12|org.lifeafter.graphicslauncher|win64-1|'+role+'|'+c.baseVersion+'|'+c.securityBuild+'|END12','ascii');need(b.includes(mark),'PE product/base/role/security-build marker mismatch');
 }else if(f.name.endsWith('.json')){
  const o=json(b);if(c.id==='backend'){keys(o,['schema','requestTimeoutSeconds']);need(o.schema===1&&validInt(o.requestTimeoutSeconds,4,20),'Invalid network policy')}
  else{keys(o,['schema','maxParallelDownloads','maxChunkKiB']);need(o.schema===1&&validInt(o.maxParallelDownloads,1,16)&&validInt(o.maxChunkKiB,256,4096),'Invalid download policy')}
 }else if(f.name.endsWith('.png')){
   need(b.length>=33&&b.subarray(0,16).equals(Buffer.from('89504e470d0a1a0a0000000d49484452','hex')),'Invalid PNG');const w=b.readUInt32BE(16),h=b.readUInt32BE(20);need(w>0&&h>0&&w<=4096&&h<=4096&&w*h<=8000000,'Invalid PNG dimensions')
 }else if(f.name.endsWith('.ico')){
   need(b.length>=22&&b.readUInt16LE(0)===0&&b.readUInt16LE(2)===1,'Invalid ICO');const n=b.readUInt16LE(4);need(n>0&&n<=64&&6+16*n<=b.length,'Bad ICO entries');for(let j=0;j<n;j++){const o=6+16*j,s=b.readUInt32LE(o+8),start=b.readUInt32LE(o+12);need(s>0&&start>=6+16*n&&start+s<=b.length,'Bad ICO image bounds')}
 }else need(utf8data(b).trim().length>0,'Empty text asset')
}
function b64(s,max){need(typeof s==='string'&&s.length>0&&s.length<=4*Math.ceil(max/3),'Invalid base64 length');const b=Buffer.from(s,'base64');need(b.toString('base64')===s&&b.length<=max,'Noncanonical base64');return b}
function envelope(raw,profile,key=PIN){
 const e=json(raw);keys(e,['payload','signature']);const b=b64(e.payload,PAYLOAD),sig=b64(e.signature,64);need(sig.length===64&&key.asymmetricKeyType==='ed25519'&&crypto.verify(null,b,key,sig),'Signature verification failed');const feed=json(b);validateFeed(feed,profile);return {feed,b}
}
function inventory(feed){const ret=new Map();for(const c of feed.components)for(const f of c.files)ret.set(token(c,f),[c,f]);return ret}
function checkAssets(feed,dir){root(dir);for(const [slug,[c,f]] of inventory(feed)){validBytes(c,f,read(p.join(dir,slug),f.size))}}
function loadBundle(dir,profile,key=PIN){dir=root(dir);const result=envelope(read(p.join(dir,channel(profile)[1]),PAYLOAD*2),profile,key);checkAssets(result.feed,dir);return result}
function predecessor(prev,feed){if(!prev)return;need(feed.sequence>prev.sequence,'Feed sequence not increased');const map=new Map(feed.components.map(c=>[idKey(c),c]));for(const before of prev.components){
 const after=map.get(idKey(before));need(after,'Previous active slot missing; explicitly disable data / roll-forward PE');
 if(JSON.stringify(before)===JSON.stringify(after))continue;need(after.revision>before.revision,'Changed slot must increase revision');
 if(isPe(before)){
   need(after.securityBuild>=before.securityBuild,'Security build cannot decrease');const min=before.minimumFallbackRevision??0;
   need((after.minimumFallbackRevision??0)>=min,'Minimum fallback revision cannot decrease');
   if(before.action==='disable'&&after.action==='apply')need((after.minimumFallbackRevision??0)>before.revision,'Reapply must exclude pre-withdrawal revisions from fallback');
 }
}}
function change(spec,dir,copies,profile,before){
 keys(spec,['id','baseVersion','revision','action','files'],['securityBuild','minimumFallbackRevision']);const {id,baseVersion:base,revision,action}=spec;need(typeof id==='string'&&own(slots,id)&&Array.isArray(spec.files)&&spec.files.length<=9,'Invalid input slot');
 const binary=id.startsWith('native-');need(binary===own(spec,'securityBuild')&&(binary||!own(spec,'minimumFallbackRevision')),'PE requires explicit security build; data cannot supply PE-only fields');
 const c={id,format:binary?PE:DATA,runtime:binary?NEW:RUNTIME,minVersion:base,maxVersion:base,revision,action,files:[]};if(binary)Object.assign(c,{abi:'win64-1',baseVersion:base,securityBuild:spec.securityBuild});
 if(binary){const floor=Math.max(before?.minimumFallbackRevision??0,before?.action==='disable'&&action==='apply'?before.revision+1:0);need(!own(spec,'minimumFallbackRevision')||validInt(spec.minimumFallbackRevision,floor,revision),'Explicit fallback floor conflicts with previous withdrawal');const bound=spec.minimumFallbackRevision??floor;if(bound>0||own(spec,'minimumFallbackRevision'))c.minimumFallbackRevision=bound;}
 for(const i of spec.files){keys(i,['name','source']);need(own(slots[id],i.name),'Unknown slot file');const b=read(sourcePath(dir,i.source),slots[id][i.name]),f={name:i.name,size:b.length,sha256:sha(b)};f.url=ORIGIN+token(c,f);c.files.push(f);validBytes(c,f,b);copies.set(token(c,f),b)}
 c.files.sort((a,b)=>a.name<b.name?-1:a.name>b.name?1:0);component(c,profile);return c
}
function prepare(specFile,work,prevDir,key=PIN){
 const spec=json(read(specFile,PAYLOAD));keys(spec,['profile','sequence','changes'],['announcement']);const profile=spec.profile;channel(profile);need(Array.isArray(spec.changes)&&spec.changes.length>0&&spec.changes.length<=64,'No changes or too many changes');
 const dir=root(p.dirname(p.resolve(specFile))),prev=prevDir&&loadBundle(prevDir,profile,key).feed,copies=new Map(),entries=new Map((prev?.components||[]).map(c=>[idKey(c),c])),changed=new Set();
 for(const i of spec.changes){const c=change(i,dir,copies,profile,entries.get(i.id+'@'+i.baseVersion));const k=idKey(c);need(!changed.has(k),'Duplicate change');changed.add(k);entries.set(k,c)}
 const feed={schema:1,kind:channel(profile)[0],sequence:spec.sequence,components:[...entries].sort((a,b)=>a[0]<b[0]?-1:a[0]>b[0]?1:0).map(v=>v[1])};if(own(spec,'announcement'))feed.announcement=spec.announcement;
 validateFeed(feed,profile);predecessor(prev,feed);const b=pack(feed);need(b.length<=PAYLOAD,'Payload too large');work=makeNew(work);
 for(const [slug,[c,f]] of inventory(feed)){const bytes=copies.get(slug)||read(p.join(prevDir,slug),f.size);validBytes(c,f,bytes);output(work,slug,bytes)}
 output(work,'payload.bin',b);return {profile,sequence:feed.sequence,payloadSHA256:sha(b),touched:[...changed],files:inventory(feed).size}
}
function seal(work,sigFile,profile,outputDir,prevDir,key=PIN){
 root(work);const b=read(p.join(work,'payload.bin'),PAYLOAD),sig=read(sigFile,64);need(sig.length===64,'Detached signature must be 64 raw bytes');const env=pack({payload:b.toString('base64'),signature:sig.toString('base64')});const {feed}=envelope(env,profile,key);const prev=prevDir&&loadBundle(prevDir,profile,key).feed;predecessor(prev,feed);checkAssets(feed,work);const known=prev?inventory(prev):new Map(),delta=[];
 outputDir=makeNew(outputDir);for(const [slug,[c,f]] of inventory(feed)){const blob=read(p.join(work,slug),f.size);validBytes(c,f,blob);output(outputDir,slug,blob);if(!known.has(slug))delta.push(slug)}
 const list={profile,sequence:feed.sequence,previousSequence:prev?.sequence||null,immutableAssetsFirst:delta,manifestLast:channel(profile)[1],payloadSHA256:sha(b)};
 output(outputDir,'upload-order.json',pack(list));output(outputDir,channel(profile)[1],env);loadBundle(outputDir,profile,key);return list
}
function prior(x,y){if(x==='--first'&&y===undefined)return null;need(x==='--previous'&&typeof y==='string','Explicitly specify --first or --previous BUNDLE');return y}
function cli(args){const [cmd,...v]=args;if(cmd==='prepare'&&[3,4].includes(v.length))return prepare(v[0],v[1],prior(v[2],v[3]));if(cmd==='seal'&&[5,6].includes(v.length))return seal(v[0],v[1],v[2],v[3],prior(v[4],v[5]));if(cmd==='verify'&&[3,4].includes(v.length)){const f=loadBundle(v[1],v[0]).feed,q=prior(v[2],v[3]);if(q)predecessor(loadBundle(q,v[0]).feed,f);return {profile:v[0],sequence:f.sequence,files:inventory(f).size,verified:true}}throw Error('Usage: prepare SPEC NEW_WORK (--first|--previous BUNDLE); seal WORK DETACHED_RAW_SIG PROFILE NEW_BUNDLE (--first|--previous BUNDLE); verify PROFILE BUNDLE (--first|--previous BUNDLE)')}
if(require.main===module){try{console.log(JSON.stringify(cli(process.argv.slice(2)),null,2))}catch(e){console.error(String(e.message));process.exitCode=1}}
module.exports={prepare,seal,loadBundle,envelope,predecessor,validateFeed,inventory,cli,sha,PIN,CHANNEL,ORIGIN};
