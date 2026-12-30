#!/usr/bin/env node
'use strict';
// V5-only release adapter. No dependency/network activity unless an operator explicitly invokes --execute.
const fs=require('node:fs'),path=require('node:path'),crypto=require('node:crypto'),cp=require('node:child_process');
const {PIN,loadBundle,envelope,inventory,predecessor,CHANNEL,sha}=require('./hotfix-v5.cjs');
const TAG='launcher-components',REPO='chincika/lifeafter-graphics-launcher',GE='byssfz04/lifeafter-graphics-launcher';
const heads=new Set(['components-v5.json','updater-v5.json']);
const expect=(b,m)=>{if(!b)throw Error(m)};
function readBound(file,max){const fd=fs.openSync(file,'r');try{const s=fs.fstatSync(fd);expect(s.isFile()&&s.size>0&&s.size<=max,'Invalid local artifact');const b=Buffer.alloc(s.size);let n=0;while(n<b.length){const m=fs.readSync(fd,b,n,b.length-n,null);expect(m>0,'Short read');n+=m}return b}finally{fs.closeSync(fd)}}
async function bounded(resp,max){expect(resp?.ok!==false&&resp.body,'Remote read failed');const chunks=[];let n=0;for await (const x of resp.body){const b=Buffer.from(x);n+=b.length;expect(n<=max,'Remote exceeded bound');chunks.push(b)}expect(n>0,'Empty remote blob');return Buffer.concat(chunks)}
async function publishVerified({profile,bundle,transport,work,key=PIN,execute=false}){
 expect(Object.hasOwn(CHANNEL,profile),'Unknown channel');const name=CHANNEL[profile][1];
 const {feed,b}=loadBundle(bundle,profile,key);const signed=readBound(path.join(bundle,name),512*1024),assets=inventory(feed);const archive=profile+'-v5-feed-'+feed.sequence+'-'+sha(signed).slice(0,16)+'.json';
 let initial=await transport.list();const prior=initial.has(name)?await transport.read(name,512*1024):null;let same=false;
 if(prior){const prev=envelope(prior,profile,key);same=prev.b.equals(b);if(!same)predecessor(prev.feed,feed)}
 const desired=[...assets].map(([slug,[,file]])=>({slug,file:path.join(bundle,slug),size:file.size,hash:file.sha256}));desired.push({slug:archive,size:signed.length,hash:sha(signed)});
 const missing=[];
 async function verifyRemote(o){const got=await transport.read(o.slug,o.size);expect(got.length===o.size&&sha(got)===o.hash,'Remote immutable bytes mismatch: '+o.slug)}
 for(const o of desired){if(initial.has(o.slug))await verifyRemote(o);else missing.push(o.slug)}
 const plan={source:feed.kind,sequence:feed.sequence,writeOrder:[...missing,...(same?[]:[name])],legacyFeedsModified:false,mode:execute?'execute':'read-only-plan'};if(!execute)return plan;
 expect(fs.lstatSync(work).isDirectory()&&!fs.lstatSync(work).isSymbolicLink(),'Expected dedicated work dir');const stage=fs.mkdtempSync(path.join(work,'v5-ops-'));
 const savedArchive=path.join(stage,archive);fs.writeFileSync(savedArchive,signed,{flag:'wx'});const oldPath=path.join(stage,'previous-'+name);if(prior)fs.writeFileSync(oldPath,prior,{flag:'wx'});
 for(const o of desired){if(!missing.includes(o.slug))continue;const input=o.file||savedArchive;const local=readBound(input,o.size);expect(local.length===o.size&&sha(local)===o.hash,'Local asset changed');await transport.put(o.slug,input,false);await verifyRemote(o)}
 if(same)return plan;
 // Each account/channel must use a single-writer queue; recheck the head immediately before committing.
 const immediate=await transport.list();const before=immediate.has(name)?await transport.read(name,512*1024):null;expect((prior===null&&before===null)||(prior&&before&&prior.equals(before)),'Concurrent publisher changed remote head; retry after review');
 try{await transport.put(name,path.join(bundle,name),!!prior);const observed=await transport.read(name,512*1024);expect(observed.equals(signed),'Head read-back mismatch');}
 catch(e){
   // Restore only if the previous head existed and the destination is truly empty. Never overwrite an unknown/new head.
   if(prior){try{const after=await transport.list();if(!after.has(name)){await transport.put(name,oldPath,false);expect((await transport.read(name,512*1024)).equals(prior),'rollback verify failed')}}catch{throw Error('Commit failed; old signed envelope retained locally at '+oldPath+'; inspect target before retry')}}
   throw Error('Remote commit failed; inspect target before retry. Local journal: '+stage)
 }
 return plan
}
function safeName(n){expect(heads.has(n)||/^v5-[a-z-]+-[a-f0-9]{64}-[a-z0-9.-]+$/.test(n)||/^(components|updater)-v5-feed-[0-9]+-[a-f0-9]{16}\.json$/.test(n),'Non-V5 target filename refused');return n}
function remoteUrl(s,repo,host,name){const u=new URL(s);expect(!u.username&&!u.password&&!u.hash&&!u.search&&u.protocol==='https:'&&u.host===host&&u.pathname==='/'+repo+'/releases/download/'+TAG+'/'+safeName(name),'Unexpected release attachment URL');return u}
function github() {
 const gh=a=>{const q=cp.spawnSync('gh',a,{encoding:'utf8',maxBuffer:8*1024*1024,windowsHide:true});expect(!q.error&&q.status===0,'gh operation failed; check client authentication and release permissions');return q.stdout};
 async function list(){const rel=JSON.parse(gh(['api','repos/'+REPO+'/releases/tags/'+TAG]));expect(rel.tag_name===TAG&&!rel.draft&&rel.prerelease&&Array.isArray(rel.assets),'Expected existing published prerelease tag');const m=new Map();for(const a of rel.assets){expect(!m.has(a.name),'Duplicate attachment');m.set(a.name,a)}return m}
 return {list,async read(n,max){const a=(await list()).get(n);expect(a&&a.size>0&&a.size<=max,'Missing/oversize GH asset');const url=remoteUrl(a.browser_download_url,REPO,'github.com',n);return bounded(await fetch(url,{signal:AbortSignal.timeout(90000)}),max)},
 async put(n,file,replace){safeName(n);expect(!replace||heads.has(n),'Cannot replace immutable asset');let upload=file;
 // gh uses the local basename for the remote asset name, including rollback from the journal.
 if(path.basename(file)!==n){expect(heads.has(n),'Unexpected asset filename');const sub=fs.mkdtempSync(path.join(path.dirname(file),'restore-'));upload=path.join(sub,n);fs.copyFileSync(file,upload,fs.constants.COPYFILE_EXCL)}
 gh(['release','upload',TAG,upload,'--repo',REPO,...(replace?['--clobber']:[])])}};
}
function gitee(modulePath,work){
 // V4.1 source/release-operations/sync-gitee.cjs provides the existing authenticated transport; no private signing key required.
 expect(path.basename(modulePath)==='sync-gitee.cjs','Expected existing V4 Gitee transport');const {GiteeReleaseSync}=require(path.resolve(modulePath));
 const t=new GiteeReleaseSync({githubToken:process.env.GITHUB_TOKEN,giteeToken:process.env.GITEE_TOKEN,tempDir:work});let target;
 async function list(){const all=await t.listReleases();target=all.find(a=>a.tag_name===TAG);expect(target&&target.prerelease&&Number(target.id)>0,'Existing Gitee hotfix prerelease needed');return t.attachments(target.id)}
 return {list,async read(n,max){const a=(await list()).get(safeName(n));expect(a,'Missing Gitee attachment');const url=remoteUrl(a.browser_download_url,GE,'gitee.com',n);return bounded(await t.request(url.toString(),{},'Gitee signed V5 blob'),max)},
 async put(n,file,replace){safeName(n);expect(!replace||heads.has(n),'Cannot replace immutable attachment');const a=(await list()).get(n);if(replace){expect(a&&Number.isSafeInteger(Number(a.id))&&Number(a.id)>0,'Invalid Gitee mutable head ID');await t.giteeJson('/releases/'+target.id+'/attach_files/'+a.id,'DELETE',{})}else expect(!a,'Attachment already exists');await t.uploadFile(target,file,n)}};
}
if(require.main===module){
 const [mode,provider,profile,bundle,work,transportFile,...extra]=process.argv.slice(2);(async()=>{
  expect(['--plan','--execute'].includes(mode)&&['github','gitee'].includes(provider)&&profile&&bundle&&work&&!extra.length&&(provider==='gitee'?!!transportFile:!transportFile),'Usage: --plan|--execute github|gitee components|updater BUNDLE TEMP [existing-release-operations/sync-gitee.cjs]');
  const transport=provider==='github'?github():gitee(transportFile,work);const result=await publishVerified({profile,bundle,work,transport,execute:mode==='--execute'});console.log(JSON.stringify(result,null,2))
 })().catch(e=>{console.error(e.message);process.exitCode=1})
}
module.exports={publishVerified};
