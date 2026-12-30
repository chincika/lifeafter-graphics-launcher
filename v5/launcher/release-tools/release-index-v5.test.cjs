'use strict';
const fs=require('node:fs'),p=require('node:path'),crypto=require('node:crypto'),assert=require('node:assert/strict'),cp=require('node:child_process');
const idx=require('./release-index-v5.cjs');
const t=Math.floor(Date.now()/1000),base=fs.mkdtempSync(p.join(process.argv[2],'index-v5-')),f=(...a)=>p.join(base,...a),put=(name,data)=>fs.writeFileSync(f(name),data,{flag:'wx'}),pack=o=>Buffer.from(JSON.stringify(o)),qa=crypto.generateKeyPairSync('ed25519'),wrong=crypto.generateKeyPairSync('ed25519'),pass=[];
const good=(s,test)=>{test();pass.push(s)},bad=(s,test)=>good(s,()=>assert.throws(test)),env=o=>{const b=pack(o);return pack({payload:b.toString('base64'),signature:crypto.sign(null,b,qa.privateKey).toString('base64')})};
const setup=Buffer.alloc(4096);setup.writeUInt16LE(0x5a4d);setup.writeUInt32LE(128,60);setup.writeUInt32LE(0x4550,128);put('LifeAfterLauncher-Setup-5.0.1.exe',setup);
const spec={version:'5.0.1',notes:'更新说明',publishedAt:t,expiresAt:t+idx.DAY};put('spec.json',pack(spec));
const staged=idx.prepare(f('spec.json'),f('LifeAfterLauncher-Setup-5.0.1.exe'),f('work'),t);const payload=fs.readFileSync(f('work','payload.bin'));const o=JSON.parse(payload);put('test.sig',crypto.sign(null,payload,qa.privateKey));const published=idx.seal(f('work'),f('test.sig'),f('LifeAfterLauncher-Setup-5.0.1.exe'),f('sealed'),qa.publicKey,t);
good('actual detached signing test prepares and verifies full artifact',()=>assert.equal(published.verified.sha256,crypto.createHash('sha256').update(setup).digest('hex')));
good('signed index only has fixed 9 fields and canonical name',()=>{assert.equal(Object.keys(idx.verify(f('sealed',idx.NAME),f('LifeAfterLauncher-Setup-5.0.1.exe'),qa.publicKey,t)).length,9);assert.equal(published.manifest,'releases-v5.json')});
bad('production CLI rejects temporary signing key',()=>idx.verify(f('sealed',idx.NAME),f('LifeAfterLauncher-Setup-5.0.1.exe'),idx.PIN,t));
bad('different test key rejected',()=>idx.envelope(fs.readFileSync(f('sealed',idx.NAME)),wrong.publicKey,t));
bad('tampered payload rejected',()=>idx.envelope(pack({payload:Buffer.from('{}').toString('base64'),signature:fs.readFileSync(f('test.sig')).toString('base64')}),qa.publicKey,t));
for(const [why,change] of [
 ['wrong protocol kind',{kind:'Other'}],['future schema',{schema:2}],['unexpected field',{unexpected:1}],['missing note via undefined',{notes:undefined}],
 ['old major',{version:'4.1.0',name:'LifeAfterLauncher-Setup-4.1.0.exe'}],['prerelease',{version:'5.0.1-preview'}],['leading zero',{version:'5.00.1'}],['build suffix',{version:'5.0.1+test'}],
 ['foreign filename',{name:'Other-Setup.exe'}],['portable ZIP filename',{name:'LifeAfterLauncher-Portable-5.0.1.zip'}],['traversal name',{name:'../LifeAfterLauncher-Setup-5.0.1.exe'}],['upper-case SHA',{sha256:o.sha256.toUpperCase()}],['too short SHA',{sha256:'a'.repeat(63)}],
 ['oversize',{size:512*1024*1024+1}],['undersize',{size:1023}],['size not integer',{size:1024.1}],
 ['notes UTF8 >8192',{notes:'中'.repeat(2731)}],['expiry equals now',{expiresAt:t}],['future beyond slack',{publishedAt:t+301,expiresAt:t+1000}],['expiry before publish',{publishedAt:t,expiresAt:t-1}],['life >14 days',{expiresAt:t+14*idx.DAY+1}],['noninteger seconds',{expiresAt:t+0.5}]
 ])bad(why,()=>idx.envelope(env({...o,...change}),qa.publicKey,t));
bad('installed newer release rejects older fallback',()=>idx.envelope(env(o),qa.publicKey,t,'5.0.2'));
good('same installed release metadata allowed but client need not offer upgrade',()=>assert.equal(idx.envelope(env(o),qa.publicKey,t,'5.0.1').version,'5.0.1'));
good('14d and 300s boundary accepted',()=>assert.equal(idx.envelope(env({...o,publishedAt:t+300,expiresAt:t+300+14*idx.DAY,notes:''}),qa.publicKey,t).publishedAt,t+300));
bad('expired at subsequent verification',()=>idx.envelope(env(o),qa.publicKey,t+idx.DAY));
bad('wrong Setup bytes fail actual hash validation',()=>{const x=Buffer.from(setup);x[1000]=1;const q=f('bad');fs.mkdirSync(q);fs.writeFileSync(p.join(q,'LifeAfterLauncher-Setup-5.0.1.exe'),x);idx.verify(f('sealed',idx.NAME),p.join(q,'LifeAfterLauncher-Setup-5.0.1.exe'),qa.publicKey,t)});
bad('oversized encoded signed payload refused',()=>idx.envelope(env({...o,notes:'x'.repeat(32768)}),qa.publicKey,t));
bad('duplicate destination directory refused',()=>idx.prepare(f('spec.json'),f('LifeAfterLauncher-Setup-5.0.1.exe'),f('work'),t));
const real=cp.spawnSync(process.execPath,[p.join(__dirname,'release-index-v5.cjs'),'verify',f('sealed',idx.NAME),f('LifeAfterLauncher-Setup-5.0.1.exe')],{encoding:'utf8'});good('actual executable CLI does not have test-key escape hatch',()=>{assert.notEqual(real.status,0);assert.match(real.stderr,/signature invalid/)});
console.log(JSON.stringify({pass:pass.length,tests:pass,offline:true,productionKeyAccess:false,privateKeyOnDisk:false,fixture:base},null,2));
