// Install beside cdn-contract.cjs and the repository's existing sync-gitee.cjs.
// This worker intentionally makes no network calls when it is merely required.
'use strict';
const fs=require('node:fs'),os=require('node:os'),path=require('node:path');
const {GH,GE,TAG,FAST,SLOW,URLS,inspect,compare,readPublic,digest}=require('./cdn-contract.cjs');
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
async function verifyAfter(read,n,expected){for(let i=0;i<4;i++){if(i)await sleep(350*i);let x;try{x=await read(n)}catch{continue}if(x?.sha===expected.sha&&x.seq===expected.seq)return;if(x&&x.seq>=expected.seq)throw Error('signed head conflict')}throw Error('public readback unconfirmed')}
async function sync({file,sequence,sha256,source,adapter}){
 if(![FAST,SLOW].includes(file)||!Number.isSafeInteger(sequence)||sequence<1||!/^[0-9a-f]{64}$/.test(sha256))throw Error('invalid release selector');
 const src=await source(file);if(!src||src.sha!==sha256||src.seq!==sequence)throw Error('origin changed or target invalid; rerun with current revision');
 const observe=async()=>{const meta=await adapter.meta(file);const pub=await adapter.read(file);if(Boolean(meta)!==Boolean(pub)||meta&&(meta.size!==pub.bytes.length))throw Error('metadata/public CDN disagree');return {meta,pub}};
 const old=await observe();if(compare(src,old.pub)==='match')return 'already-current';
 const arch=(s)=>file.replace('.json','-s'+s.seq+'-'+s.sha.slice(0,16)+'.json');
 for(const x of [old.pub,src].filter(Boolean))await adapter.immutable(arch(x),x.bytes);
 const again=await observe(),latest=await source(file);
 if(!latest||latest.sha!==src.sha||(old.meta?.id??null)!==(again.meta?.id??null)||(old.pub?.sha??null)!==(again.pub?.sha??null))throw Error('changed during preparation');
 await adapter.replace(file,src,old);await verifyAfter(adapter.read,file,src);return 'publicly-verified';
}
async function publicBytes(url){const r=await fetch(url+'?immutable='+Date.now(),{cache:'no-store',signal:AbortSignal.timeout(10000)});if(!r.ok)throw Error('public read failed');let len=0,arr=[];for await(const c of r.body){len+=c.length;if(len>262144)throw Error('public object too large');arr.push(Buffer.from(c))}return Buffer.concat(arr)}
const validId=x=>typeof x==='string'?/^[1-9][0-9]*$/.test(x):Number.isSafeInteger(x)&&x>0;
const strictGiteeFetch=(raw,options={},fetcher=fetch)=>{
 const u=new URL(raw);if(u.protocol!=='https:'||u.hostname!=='gitee.com'||u.port||u.username||u.password||u.hash||!/^\/api\/v5\/repos\/byssfz04\/lifeafter-graphics-launcher\/releases(?:\/[0-9]+(?:\/attach_files(?:\/[0-9]+)?)?)?$/.test(u.pathname)||!['GET','POST','DELETE'].includes(String(options.method||'GET').toUpperCase()))throw Error('Untrusted Gitee notice API route');
 return fetcher(u,{...options,redirect:'error'});
};
async function sourceFromGithub(name,{fetcher=fetch,read=readPublic}={}){
 if(![FAST,SLOW].includes(name))throw Error('unknown signed feed');
 async function metadata(){
  const token=process.env.GITHUB_TOKEN;if(!token)throw Error('GitHub read authorization missing');
  const r=await fetcher('https://api.github.com/repos/'+GH+'/releases/tags/'+TAG,{headers:{Authorization:'Bearer '+token,Accept:'application/vnd.github+json'},redirect:'error',cache:'no-store',signal:AbortSignal.timeout(10000)});if(!r.ok)throw Error('GitHub source metadata unavailable');
  const q=await r.json();if(q.id!==429201524||q.tag_name!==TAG||q.draft||!q.prerelease||!Array.isArray(q.assets))throw Error('Wrong official notice release');
  const a=q.assets.filter(x=>x.name===name);if(a.length!==1||a[0].state!=='uploaded'||!validId(a[0].id)||!Number.isSafeInteger(a[0].size)||a[0].size<1||a[0].size>262144||!/^sha256:[a-f0-9]{64}$/.test(a[0].digest||''))throw Error('Invalid source asset');
  return a[0]
 }
 const a=await metadata(),p=await read('github',name,fetcher);if(!p||'sha256:'+p.sha!==a.digest||p.bytes.length!==a.size)throw Error('GitHub public CDN is stale or invalid');
 const v=await metadata();if(a.id!==v.id||a.digest!==v.digest||a.size!==v.size)throw Error('GitHub current source changed');
 return p;
}
function makeGitee(){const {GiteeReleaseSync}=require('./sync-gitee.cjs');const dir=fs.mkdtempSync(path.join(os.tmpdir(),'notice-mirror-'));const g=new GiteeReleaseSync({githubToken:process.env.GITHUB_TOKEN,giteeToken:process.env.GITEE_TOKEN,tempDir:dir,fetchImpl:strictGiteeFetch,requestTimeoutMs:15000,maxAttempts:2});if(!process.env.GITEE_TOKEN)throw Error('Gitee authorization not provisioned');
 async function rel(){const a=(await g.listReleases()).filter(x=>x.tag_name===TAG);if(a.length!==1||!a[0].prerelease||a[0].draft||!validId(a[0].id))throw Error('Gitee notice release must already exist and be public prerelease');return a[0]}
 async function info(n){const r=await rel();const a=(await g.attachments(r.id)).get(n);if(!a)return null;if(!validId(a.id)||!Number.isSafeInteger(Number(a.size))||Number(a.size)<1||Number(a.size)>262144)throw Error('Invalid Gitee asset');return {size:Number(a.size),id:String(a.id)}}
 async function put(n,bytes){const r=await rel(),p=path.join(dir,n);fs.writeFileSync(p,bytes);await g.uploadFile(r,p,n)}
 async function immutable(n,b){if(!await info(n))await put(n,b);if(digest(await publicBytes(URLS.gitee+n))!==digest(b))throw Error('immutable Gitee object mismatch')}
 return {meta:info,read:n=>readPublic('gitee',n),immutable,async replace(n,x,old){const r=await rel(),a=await info(n);if(a?.id!==old.meta?.id)throw Error('Gitee attachment changed');if(a){await g.giteeJson('/releases/'+r.id+'/attach_files/'+a.id,'DELETE',{})}
 try{await put(n,x.bytes)}catch(e){if(old.pub&&!(await info(n)))await put(n,old.pub.bytes);throw e}}};
}
if(require.main===module)(async()=>{const p=process.env;console.log(await sync({file:p.FILE,sequence:Number(p.SEQ),sha256:p.SHA,source:n=>sourceFromGithub(n),adapter:makeGitee()}))})().catch(()=>{console.error('Gitee signed notice mirror not confirmed. Check public signed heads and provisioning.');process.exitCode=1});
module.exports={sync,sourceFromGithub,strictGiteeFetch};