'use strict';
// Run with: node hotfix-v5.test.cjs OWN_TEMP_DIR [V4_HANDOFF_ROOT]
// Fixture Ed25519 keypair is generated in memory and never written or printed.
const fs=require('node:fs'),p=require('node:path'),http=require('node:http'),crypto=require('node:crypto'),assert=require('node:assert/strict'),cp=require('node:child_process');
const lib=require('./hotfix-v5.cjs');const {prepare,seal,loadBundle,envelope,predecessor,validateFeed,inventory,cli,sha,PIN,CHANNEL,ORIGIN}=lib;
async function run(){
 const qaRoot=process.argv[2];assert.ok(qaRoot&&fs.lstatSync(qaRoot).isDirectory()&&!fs.lstatSync(qaRoot).isSymbolicLink(),'Usage: node hotfix-v5.test.cjs OWN_TEMP_DIR [V4_HANDOFF_ROOT]');
 const base=fs.mkdtempSync(p.join(qaRoot,'offline-')),f=(...n)=>p.join(base,...n),rows=[],key=crypto.generateKeyPairSync('ed25519'),other=crypto.generateKeyPairSync('ed25519');let legacy;
 const note=(id,fn)=>{fn();rows.push(id)},bad=(id,fn)=>note(id,()=>assert.throws(fn));const j=o=>Buffer.from(JSON.stringify(o));const file=(n,b)=>fs.writeFileSync(f(n),b,{flag:'wx'});
 const signed=b=>j({payload:b.toString('base64'),signature:crypto.sign(null,b,key.privateKey).toString('base64')});const cert={};
 const spec=(profile,sequence,changes,announcement)=>({profile,sequence,changes,...(announcement?{announcement}:{})});
 const item=(id,revision,files,x={})=>({id,baseVersion:'5.0.0',revision,action:'apply',files,...x});
 const pe=(role,security,version='5.0.0')=>{const b=Buffer.alloc(2048);b.writeUInt16LE(0x5a4d);b.writeUInt32LE(128,60);b.writeUInt32LE(0x4550,128);b.writeUInt16LE(0x8664,132);b.writeUInt16LE(2,150);b.writeUInt16LE(0x20b,152);b.write('LA5-HF12|org.lifeafter.graphicslauncher|win64-1|'+role+'|'+version+'|'+security+'|END12',512,'ascii');return b};
 file('r.exe',pe('runtime',3));file('u.exe',pe('updater',0));file('nt.json',j({schema:1,requestTimeoutSeconds:12}));file('dl.json',j({schema:1,maxParallelDownloads:8,maxChunkKiB:256}));file('page.html','<!doctype html><title>V5 QA</title>');file('site.js','document.title="local QA"');file('site.css','body{font-family:sans-serif}');
 const nt=item('backend',2,[{name:'network-policy.json',source:'nt.json'}]),rt=item('native-runtime',1,[{name:'launcher-runtime.exe',source:'r.exe'}],{securityBuild:3}),up=item('native-updater',1,[{name:'launcher-updater.exe',source:'u.exe'}],{securityBuild:0}),dp=item('updater',1,[{name:'download-policy.json',source:'dl.json'}]),ren=item('renderer',1,[{name:'remote-index.html',source:'page.html'},{name:'remote-app.js',source:'site.js'},{name:'remote-styles.css',source:'site.css'}]);
 function build(tag,s,previous=null){
  file(tag+'.json',j(s));const work=f(tag+'-work'),out=f(tag+'-bundle');const prepared=prepare(f(tag+'.json'),work,previous,key.publicKey);const payload=fs.readFileSync(p.join(work,'payload.bin'));
  const sig=crypto.sign(null,payload,key.privateKey);file(tag+'.sig',sig);const order=seal(work,f(tag+'.sig'),s.profile,out,previous,key.publicKey);const feed=loadBundle(out,s.profile,key.publicKey).feed;return {out,work,order,feed,payload,prepared}
 }
 const a=build('a',spec('components',21,[rt,ren,nt],{title:'离线验证',body:'更新原生运行时及局域网页面。'})),b=build('b',spec('updater',21,[up,dp]));
 note('component signed envelope+all input assets verified',()=>assert.equal(a.order.immutableAssetsFirst.length,5));
 note('updater separate signed envelope and worker role',()=>assert.equal(b.order.immutableAssetsFirst.length,2));
 note('shared component release tag with V5-specific feed heads',()=>assert.deepEqual([a.order.manifestLast,b.order.manifestLast],['components-v5.json','updater-v5.json']));
 note('No V4 feed overwritten/no complete installer payload',()=>assert.ok([a,b].every(o=>!fs.readdirSync(o.out).some(x=>['updater.json','components.json'].includes(x)||x.includes('Setup-')))));
 bad('production pinned CLI refuses test envelope',()=>cli(['verify','components',a.out,'--first']));
 bad('wrong channel with correct ephemeral key refused',()=>envelope(fs.readFileSync(p.join(a.out,'components-v5.json')),'updater',key.publicKey));
 bad('signature signed by another key refused',()=>envelope(fs.readFileSync(p.join(a.out,'components-v5.json')),'components',other.publicKey));
 bad('CLI explicit baseline required',()=>cli(['verify','components',a.out]));
 bad('unbounded versions rejected',()=>validateFeed({...a.feed,components:[{...a.feed.components[0],maxVersion:'5.1.0'}]},'components'));
 bad('duplicate component target rejected',()=>validateFeed({...a.feed,components:[a.feed.components[0],a.feed.components[0]]},'components'));
 bad('old-major target rejected',()=>validateFeed({...a.feed,components:[{...a.feed.components[0],minVersion:'4.1.0',maxVersion:'4.1.0'}]},'components'));
 const v=structuredClone(a.feed);v.components.find(c=>c.id==='native-runtime').files[0].url='https://example.invalid/foo.exe';bad('foreign asset URL rejected',()=>validateFeed(v,'components'));
 const mutated=JSON.parse(fs.readFileSync(p.join(a.out,'components-v5.json')));mutated.payload=Buffer.from('{}').toString('base64');bad('tampered signed bytes rejected',()=>envelope(j(mutated),'components',key.publicKey));
 file('nt2.json',j({schema:1,requestTimeoutSeconds:10}));const n2={...nt,revision:3,files:[{name:'network-policy.json',source:'nt2.json'}]};
 const a2=build('a2',spec('components',22,[n2]),a.out);
 note('only new blob listed before manifest (component-granular delta)',()=>assert.equal(a2.order.immutableAssetsFirst.length,1));
 note('previous unchanged renderer/runtime preserved for fresh installs',()=>assert.deepEqual(a2.feed.components.filter(c=>c.id!=='backend'),a.feed.components.filter(c=>c.id!=='backend')));
 note('unchanged old asset hashes byte-identical',()=>{for(const [k] of inventory(a2.feed))if(inventory(a.feed).has(k))assert.ok(fs.readFileSync(p.join(a.out,k)).equals(fs.readFileSync(p.join(a2.out,k))))});
 bad('old sequence rejected',()=>predecessor(a2.feed,a.feed));bad('same sequence rejected',()=>predecessor(a.feed,a.feed));
 const conflict={...a2.feed,components:a2.feed.components.map(c=>c.id==='backend'?{...c,revision:2}:c)};
 bad('changed component equal revision rejected',()=>predecessor(a.feed,conflict));
 bad('silently dropping previous slot rejected',()=>predecessor(a.feed,{...a2.feed,components:[a2.feed.components[0]]}));
 bad('security build decrease rejected',()=>predecessor(a.feed,{...a2.feed,components:a2.feed.components.map(c=>c.id==='native-runtime'?{...c,revision:2,securityBuild:2}:c)}));
 function no(tag,x,profile='components'){file(tag+'.json',j(spec(profile,30,[x])));bad(tag,()=>prepare(f(tag+'.json'),f(tag+'-work'),null,key.publicKey))}
 no('no-fps-legacy-patch',item('backend',1,[{name:'fps-patches/dll.bin',source:'r.exe'}]));no('no-arbitrary-dll',item('backend',1,[{name:'x.dll',source:'r.exe'}]));no('no-dotdot-source',item('backend',1,[{name:'network-policy.json',source:'../nt.json'}]));no('no-path-ADS-source',item('backend',1,[{name:'network-policy.json',source:'nt.json:path'}]));
 no('native-disable-reject-payload',{...rt,action:'disable'});no('no-updater-security-build',{...up,securityBuild:9},'updater');
 no('no-role-cross-load',{...rt,files:[{name:'launcher-runtime.exe',source:'u.exe'}]});no('no-version-marker-mismatch',{...rt,baseVersion:'5.0.1'});no('no-security-marker-mismatch',{...rt,securityBuild:4});
 file('mutable.dll',(()=>{const q=pe('runtime',3);q.writeUInt16LE(0x2002,150);return q})());no('no-PE-DLL-as-exe',{...rt,files:[{name:'launcher-runtime.exe',source:'mutable.dll'}]});
 file('junk.png',Buffer.from('nope'));no('bad-PNG',item('renderer',1,[{name:'app-icon.png',source:'junk.png'}]));file('bad-policy.json',j({schema:1,requestTimeoutSeconds:600}));no('bad-policy-range',item('backend',1,[{name:'network-policy.json',source:'bad-policy.json'}]));
 file('bad.js',Buffer.from([0xff,0xfe,0x00]));no('bad-LAN-encoding',item('renderer',1,[{name:'remote-app.js',source:'bad.js'}]));no('no-duplicate-file',item('renderer',1,[ren.files[0],ren.files[0]]));
 const av=build('av',spec('components',23,[{...n2,action:'disable',files:[],revision:4}]),a2.out);note('signed data disable emits no blob, preserves runtime',()=>{assert.equal(av.order.immutableAssetsFirst.length,0);assert.equal(av.feed.components.find(c=>c.id==='backend').action,'disable')});
 const op=cp.spawnSync(process.execPath,[p.join(__dirname,'hotfix-v5.cjs'),'verify','components',a2.out,'--first'],{encoding:'utf8'});note('actual CLI process enforces pinned key',()=>{assert.notEqual(op.status,0);assert.match(op.stderr,/Signature verification failed/)});
 if(process.argv[3]){
  const v4=process.argv[3],official=p.join(v4,'hotfix','components-9.json');const mod=require(p.join(v4,'source','desktop-app','component-hotfix.js'));const e4=fs.readFileSync(official);legacy=e4;const feed=mod.verifyEnvelope(JSON.parse(e4),PIN,'components').feed;
  note('actual archived V4 original signature & original V4 parser valid',()=>assert.equal(feed.sequence,9));bad('native payload rejected by actual V4 parser even with valid test signature',()=>mod.verifyEnvelope(JSON.parse(fs.readFileSync(p.join(a.out,'components-v5.json'))),key.publicKey,'components'));
  bad('official V4 manifest is not a V5 payload',()=>envelope(e4,'components',PIN));cert.v4OfficialManifestSHA256=sha(e4);
 }
 const mounts=new Map();for(const target of [a2,b]){for(const [nm] of inventory(target.feed))mounts.set(nm,fs.readFileSync(p.join(target.out,nm)));mounts.set(target.order.manifestLast,fs.readFileSync(p.join(target.out,target.order.manifestLast)))}if(legacy)mounts.set('components.json',legacy);
 const requests=[];const prefix='/releases/download/launcher-components/';const s=http.createServer((req,res)=>{requests.push(req.url);const buf=req.method==='GET'&&req.url.startsWith(prefix)&&mounts.get(req.url.slice(prefix.length));res.writeHead(buf?200:404);res.end(buf||'not found')});
 await new Promise((resolve,reject)=>{s.once('error',reject);s.listen(0,'127.0.0.1',resolve)});try{
  const origin='http://127.0.0.1:'+s.address().port+prefix;
  for(const t of [a2,b]){const data=Buffer.from(await (await fetch(origin+t.order.manifestLast)).arrayBuffer());const check=envelope(data,t.order.profile,key.publicKey);for(const [name,[,file]] of inventory(check.feed)){const rr=await fetch(origin+name);assert.equal(rr.status,200);assert.equal(sha(Buffer.from(await rr.arrayBuffer())),file.sha256)}rows.push('loopback network: '+t.order.profile+' signed feed & all blob hashes');}
  if(legacy){const archive=Buffer.from(await(await fetch(origin+'components.json')).arrayBuffer());assert.ok(archive.equals(legacy));rows.push('loopback network: V4 URL returns unchanged official bytes')}
 }finally{s.closeAllConnections();await new Promise(resolve=>s.close(resolve))}
 const aw=build('runtime-withdrawn',spec('components',24,[{...rt,revision:2,action:'disable',files:[]}]),a2.out);
 note('signed runtime withdrawal removes executable from new snapshot, keeps security floor',()=>{const c=aw.feed.components.find(x=>x.id==='native-runtime');assert.equal(c.action,'disable');assert.equal(c.securityBuild,3);assert.equal(c.files.length,0)});
 const restored=build('runtime-reapply',spec('components',25,[{...rt,revision:3}]),aw.out);
 note('reapply after missed withdrawal automatically bars older fallback revisions',()=>assert.equal(restored.feed.components.find(c=>c.id==='native-runtime').minimumFallbackRevision,3));
 const floor=restored.feed.components.find(c=>c.id==='native-runtime');
 bad('signed reapply lacking minimum fallback floor rejected',()=>predecessor(aw.feed,{...restored.feed,components:restored.feed.components.map(c=>c.id==='native-runtime'?{...c,minimumFallbackRevision:0}:c)}));
 bad('minimum fallback cannot decrease in subsequent apply',()=>predecessor(restored.feed,{...restored.feed,sequence:26,components:restored.feed.components.map(c=>c.id==='native-runtime'?{...c,revision:4,minimumFallbackRevision:2}:c)}));
 const preserved=build('runtime-preserve-floor',spec('components',26,[{...rt,revision:4}]),restored.out);
 note('subsequent apply preserves floor automatically',()=>assert.equal(preserved.feed.components.find(c=>c.id==='native-runtime').minimumFallbackRevision,floor.minimumFallbackRevision));
 no('minimum fallback cannot exceed revision',{...rt,minimumFallbackRevision:2});
 no('data slots cannot supply PE fallback',{...nt,minimumFallbackRevision:1});
 const uw=build('updater-withdrawn',spec('updater',22,[{...up,revision:2,action:'disable',files:[]}]),b.out);
 const ur=build('updater-reapply',spec('updater',23,[{...up,revision:3}]),uw.out);
 note('independent updater withdrawal/reapply same fence with security build zero',()=>{const u=ur.feed.components.find(c=>c.id==='native-updater');assert.equal(u.minimumFallbackRevision,3);assert.equal(u.securityBuild,0)});
 file('bad-floor-spec.json',j(spec('components',25,[{...rt,revision:3,minimumFallbackRevision:2}])));
 bad('builder rejects manually lowered fence',()=>prepare(f('bad-floor-spec.json'),f('bad-floor-work'),aw.out,key.publicKey));
 const {publishVerified}=require('./hotfix-v5-operations.cjs');
 const records=new Map([['components.json',Buffer.from('UNTOUCHED_V4')],['updater.json',Buffer.from('KEEP_V4')]]),writes=[];
 const mem={list:async()=>new Map(records),read:async(n,max)=>{const x=records.get(n);assert.ok(x&&x.length<=max);return x},put:async(n,file,replace)=>{assert.equal(replace,records.has(n));writes.push(n);records.set(n,fs.readFileSync(file))}};
 const opts=(t,execute,transport=mem)=>({profile:t.order.profile,bundle:t.out,work:base,transport,key:key.publicKey,execute});await publishVerified(opts(a,false));note('operator plan does not write',()=>assert.equal(writes.length,0));
 await publishVerified(opts(a,true));note('transport uploads immutable assets, archive then V5 manifest',()=>{assert.equal(writes.at(-1),'components-v5.json');assert.match(writes.at(-2),/^components-v5-feed-/)});
 await publishVerified(opts(b,true));note('updater mirror does not modify V4 mutable feeds',()=>assert.equal(records.get('updater.json').toString(),'KEEP_V4'));
 const cw=writes.length;await publishVerified(opts(a,true));note('reconcile idempotent when head identical',()=>assert.equal(writes.length,cw));
 const first=[...inventory(a.feed).keys()].find(n=>inventory(a2.feed).has(n)),original=records.get(first);records.set(first,Buffer.from('bad'));await assert.rejects(()=>publishVerified(opts(a2,true)));records.set(first,original);rows.push('existing immutable remote name with wrong digest blocks write');
 const failing={...mem,put:async(n,z,rep)=>{if(n==='components-v5.json'&&rep){records.delete(n);throw Error('simulated mirror attachment error')}return mem.put(n,z,rep)}};
 await assert.rejects(()=>publishVerified(opts(a2,true,failing)));note('missing head restored to old signed bytes on mirror failure',()=>assert.ok(records.get('components-v5.json').equals(fs.readFileSync(p.join(a.out,'components-v5.json')))));
 await publishVerified(opts(a2,true));await assert.rejects(()=>publishVerified(opts(a,true)));rows.push('remote verified higher sequence blocks downgrade');
 note('both legacy heads byte unchanged after successful and interrupted V5 writes',()=>assert.deepEqual([records.get('components.json').toString(),records.get('updater.json').toString()],['UNTOUCHED_V4','KEEP_V4']));
 const mkPng=(width,height)=>{const b=Buffer.alloc(33);Buffer.from('89504e470d0a1a0a0000000d49484452','hex').copy(b);b.writeUInt32BE(width,16);b.writeUInt32BE(height,20);return b};
 file('image.png',mkPng(1,1));const icon=Buffer.alloc(23);icon.writeUInt16LE(1,2);icon.writeUInt16LE(1,4);icon.writeUInt32LE(1,14);icon.writeUInt32LE(22,18);file('logo.ico',icon);
 const allRenderer=['app-icon.png','installed-background.png','support-coffee.png','cover.png','lifeafter-logo.png'].map(name=>({name,source:'image.png'}));allRenderer.push({name:'app.ico',source:'logo.ico'},...ren.files);
 const ra=build('renderer-all',spec('components',24,[item('renderer',2,allRenderer)]),a2.out);note('all nine signed renderer slots accepted',()=>assert.equal(ra.feed.components.find(c=>c.id==='renderer').files.length,9));
 const af=[...inventory(a2.feed).keys()][0];const badBundle=f('damaged');fs.cpSync(a2.out,badBundle,{recursive:true});fs.appendFileSync(p.join(badBundle,af),'x');bad('corrupt blob in signed bundle is rejected',()=>loadBundle(badBundle,'components',key.publicKey));
 return {passed:rows.length,checks:rows,publicKeyOnlyInProduction:true,network:'ephemeral IPv4 loopback only; no public release',privateKeyOnDisk:false,peTests:'synthetic headers/markers; did not run executable images',requests:requests.length,assetGranularity:'entire changed component file, not a binary delta algorithm',...cert,fixturePath:base}
}
run().then(o=>{console.log(JSON.stringify(o,null,2))}).catch(e=>{console.error(e.stack);process.exitCode=1});
