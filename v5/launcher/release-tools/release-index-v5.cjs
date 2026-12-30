#!/usr/bin/env node
'use strict';
// Offline-only V5 release index for signed fallback metadata. No signing key or network access.
const fs=require('node:fs'),p=require('node:path'),crypto=require('node:crypto');
const {PIN}=require('./hotfix-v5.cjs');
const NAME='releases-v5.json',KIND='lifeafter-release-index-v5',MAX=32768,MAX_NOTE=8192,MAX_SETUP=512*1024*1024,DAY=86400;
const dec=new TextDecoder('utf-8',{fatal:true}),ver=/^5\.(0|[1-9]\d{0,8})\.(0|[1-9]\d{0,8})$/,hashRE=/^[a-f0-9]{64}$/;const now=()=>Math.floor(Date.now()/1000);
function need(ok,error){if(!ok)throw Error(error)}
const own=(o,k)=>Object.prototype.hasOwnProperty.call(o,k);
function keys(o,required){need(o&&typeof o==='object'&&!Array.isArray(o)&&Object.keys(o).length===required.length&&required.every(k=>own(o,k)),'Unexpected index fields')}
function realpath(file){const v=p.resolve(file);let cur=p.parse(v).root;for(const x of v.slice(cur.length).split(p.sep).filter(Boolean)){cur=p.join(cur,x);need(!fs.lstatSync(cur).isSymbolicLink(),'Refusing linked path')}return v}
function regular(f){f=realpath(f);need(fs.lstatSync(f).isFile(),'Expected ordinary file');return f}
function read(f,limit){f=regular(f);const fd=fs.openSync(f,'r');try{const st=fs.fstatSync(fd);need(st.isFile()&&st.size>0&&st.size<=limit,'Input exceeds limit');const b=Buffer.alloc(st.size);let n=0;while(n<b.length){const r=fs.readSync(fd,b,n,b.length-n,null);need(r>0,'Truncated input');n+=r}need(fs.fstatSync(fd).size===b.length,'Input changed during read');return b}finally{fs.closeSync(fd)}}
function json(b){return JSON.parse(dec.decode(b))}
function writeNew(f,b){realpath(p.dirname(p.resolve(f)));fs.writeFileSync(f,b,{flag:'wx'})}
function mkdir(out){out=p.resolve(out);need(fs.statSync(realpath(p.dirname(out))).isDirectory(),'Parent not directory');fs.mkdirSync(out);return out}
function integer(v,lo,hi){return Number.isSafeInteger(v)&&v>=lo&&v<=hi}
function versionGE(v,installed){need(ver.test(installed),'Invalid installed version');const a=v.split('.').map(Number),b=installed.split('.').map(Number);return a[1]!==b[1]?a[1]>b[1]:a[2]>=b[2]}
const setupName=v=>'LifeAfterLauncher-Setup-'+v+'.exe';
function validate(o,t=now(),installed='5.0.0'){
 keys(o,['schema','kind','version','name','size','sha256','notes','publishedAt','expiresAt']);
 need(o.schema===1&&o.kind===KIND&&typeof o.version==='string'&&ver.test(o.version)&&versionGE(o.version,installed),'Invalid or older base version');
 need(o.name===setupName(o.version)&&integer(o.size,1024,MAX_SETUP)&&typeof o.sha256==='string'&&hashRE.test(o.sha256),'Invalid asset identity');
 need(typeof o.notes==='string'&&Buffer.byteLength(o.notes,'utf8')<=MAX_NOTE,'Invalid release notes');
 need(integer(t,0,Number.MAX_SAFE_INTEGER-300)&&integer(o.publishedAt,0,Number.MAX_SAFE_INTEGER)&&integer(o.expiresAt,0,Number.MAX_SAFE_INTEGER)&&o.publishedAt<=t+300&&o.expiresAt>t&&o.expiresAt>o.publishedAt&&o.expiresAt-o.publishedAt<=14*DAY,'Invalid/stale index lifetime');
 return o
}
function bytes64(s,max){need(typeof s==='string'&&s.length>0&&s.length<=4*Math.ceil(max/3),'Invalid base64');const b=Buffer.from(s,'base64');need(b.length<=max&&b.toString('base64')===s,'Noncanonical base64');return b}
function parsePayload(raw,t,installed){need(Buffer.isBuffer(raw)&&raw.length>0&&raw.length<=MAX,'Oversized payload');return validate(json(raw),t,installed)}
function envelope(raw,key=PIN,t=now(),installed='5.0.0'){
 const e=json(raw);keys(e,['payload','signature']);const bytes=bytes64(e.payload,MAX),sig=bytes64(e.signature,64);need(sig.length===64&&key.asymmetricKeyType==='ed25519'&&crypto.verify(null,bytes,key,sig),'Release-index signature invalid');return parsePayload(bytes,t,installed)
}
function verifySetup(file,version,expected){
 file=regular(file);need(p.basename(file)===setupName(version),'Expected canonical Setup filename');const fd=fs.openSync(file,'r');try{
 const s=fs.fstatSync(fd);need(s.isFile()&&integer(s.size,1024,MAX_SETUP),'Setup size out of bounds');
 const sha=crypto.createHash('sha256'),b=Buffer.alloc(1024*1024);let n=0;while(n<s.size){const m=fs.readSync(fd,b,0,Math.min(b.length,s.size-n),null);need(m>0,'Early end');if(n===0){need(m>=64&&b.readUInt16LE(0)===0x5a4d,'Setup must be Windows PE');const off=b.readUInt32LE(60);need(off>=64&&off+24<=m&&b.readUInt32LE(off)===0x4550,'Setup PE signature missing')}sha.update(b.subarray(0,m));n+=m}
 need(fs.fstatSync(fd).size===s.size,'Setup mutated during read');const h=sha.digest('hex');if(expected)need(expected.size===n&&expected.sha256===h,'Setup does not match signed size/hash');return {name:p.basename(file),size:n,sha256:h}
 }finally{fs.closeSync(fd)}
}
function prepare(specPath,setup,out,t=now(),installed='5.0.0'){
 const spec=json(read(specPath,MAX));keys(spec,['version','notes','publishedAt','expiresAt']);need(typeof spec.version==='string'&&ver.test(spec.version),'Invalid index version');
 const o=validate({schema:1,kind:KIND,version:spec.version,...verifySetup(setup,spec.version),notes:spec.notes,publishedAt:spec.publishedAt,expiresAt:spec.expiresAt},t,installed);
 const raw=Buffer.from(JSON.stringify(o));need(raw.length<=MAX,'Payload too large');out=mkdir(out);writeNew(p.join(out,'payload.bin'),raw);return {payloadSHA256:crypto.createHash('sha256').update(raw).digest('hex'),index:o,output:out}
}
function seal(work,signature,setup,out,key=PIN,t=now(),installed='5.0.0'){
 const raw=read(p.join(work,'payload.bin'),MAX),sig=read(signature,64);need(sig.length===64,'Detached signature requires 64 raw bytes');const packed=Buffer.from(JSON.stringify({payload:raw.toString('base64'),signature:sig.toString('base64')}));
 const index=envelope(packed,key,t,installed);verifySetup(setup,index.version,index);out=mkdir(out);const f=p.join(out,NAME);writeNew(f,packed);return {manifest:NAME,sha256:crypto.createHash('sha256').update(packed).digest('hex'),verified:verify(f,setup,key,t,installed)}
}
function verify(file,setup,key=PIN,t=now(),installed='5.0.0'){need(p.basename(file)===NAME,'Use canonical signed release index name');const index=envelope(read(file,MAX*2),key,t,installed);verifySetup(setup,index.version,index);return index}
function cli(args){const [op,...a]=args;if(op==='prepare'&&[3,4].includes(a.length))return prepare(a[0],a[1],a[2],now(),a[3]);if(op==='seal'&&[4,5].includes(a.length))return seal(a[0],a[1],a[2],a[3],PIN,now(),a[4]);if(op==='verify'&&[2,3].includes(a.length))return verify(a[0],a[1],PIN,now(),a[2]);throw Error('Usage: prepare SPEC_JSON SETUP.exe NEW_WORK [installedBase]; seal WORK DETACHED_RAW_SIG SETUP.exe NEW_BUNDLE [installedBase]; verify releases-v5.json SETUP.exe [installedBase]')}
if(require.main===module){try{console.log(JSON.stringify(cli(process.argv.slice(2)),null,2))}catch(e){console.error(String(e.message));process.exitCode=1}}
module.exports={prepare,seal,verify,envelope,validate,cli,NAME,PIN,MAX,DAY,setupName};
