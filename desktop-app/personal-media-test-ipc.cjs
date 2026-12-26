'use strict';
const fs = require('node:fs');
const fsp = require('node:fs/promises');
const path = require('node:path');
const assert = require('node:assert/strict');
const crypto = require('node:crypto');

const dapp = path.resolve(__dirname, '.');
process.resourcesPath = dapp;
const { registerMedia } = require(path.join(dapp, 'personal-media-ipc.js'));

const base = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'la-ipc-'));
const game = path.join(base, 'game');
const userData = path.join(base, 'userData');
const vault = path.join(userData, 'personal-media-v1');
const link = path.join(game, 'Documents', 'Record', 'Record');
const swap = path.join(game, 'Documents', 'Record', 'swap4');
const lib = path.join(game, 'Documents', 'Record', 'data', 'recordlib.txt');

const jpeg = Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0, 16, 0x4a, 0x46, 0x49, 0x46, 0, 1, 1, 0, 0, 1]);
const mp4 = Buffer.concat([Buffer.from([0, 0, 0, 0x18]), Buffer.from('ftypisom'), Buffer.alloc(100, 7)]);

let refuseClose=false;
let states = { avatar: 'original', capture: 'original', gameRunning: false };
const calls = [];

function linkState(p) {
  const real = path.resolve(p);
  if (!fs.existsSync(p)) return { exists: false, isDirectory: false, isReparsePoint: false };
  if (real === path.resolve(link)) {
    let reparse = false;
    if (fs.existsSync(swap)) {
      const token = '.probe-' + Math.random();
      fs.writeFileSync(path.join(swap, token), 'x');
      reparse = fs.existsSync(path.join(link, token));
      try { fs.unlinkSync(path.join(swap, token)); } catch { }
    }
    return { exists: true, isDirectory: true, isReparsePoint: reparse };
  }
  return { exists: true, isDirectory: true, isReparsePoint: false };
}

async function runBackend(args) {
  calls.push(args);
  if(args[0]==='--personal-media-close'){assert.equal(args[1],game);if(!refuseClose)states.gameRunning=false;return {ok:true,text:'{}'};}
  if(args[0]==='--personal-media-running') return {ok:true,text:JSON.stringify({gameRunning:states.gameRunning})};
  if (args[0] === '--personal-media-link-state') {
    return { ok: true, text: JSON.stringify({ ok: true, ...linkState(args[1]) }) };
  }
  if (args[0] === '--personal-media-status') {
    return { ok: true, text: JSON.stringify({
      ok: true, gameRunning: states.gameRunning, root: args[1],
      avatar: { state: states.avatar }, capture: { state: states.capture } }) };
  }
  if (args[0] === '--personal-media-apply') {
    const group = args[2] === 'avatar' ? 'avatar' : 'capture';
    states[group] = 'patched';
    return { ok: true, text: JSON.stringify({ ok: true, state: 'patched' }) };
  }
  if (args[0] === '--personal-media-restore') {
    const group = args[2] === 'avatar' ? 'avatar' : 'capture';
    states[group] = 'original';
    return { ok: true, text: JSON.stringify({ ok: true, state: 'original' }) };
  }
  throw Error('unexpected backend call ' + args.join(' '));
}

let handler;
const mainFrame = {};
const wc = { mainFrame };
const win = { webContents: wc };
const ipcMain = { handle(channel, fn) { if (channel === 'launcher:personal-media') handler = fn; } };
const dialog = {
  async showMessageBox() { throw Error('unexpected native confirmation'); },
  async showOpenDialog(winArg, opts) {
    opts = opts || winArg;
    if (opts.title && String(opts.title).includes('头像照片')) return { canceled: false, filePaths: [path.join(game, 'Documents/g66discrete/mrzh_1.jpg')] };
    throw Error('unexpected open dialog ' + opts.title);
  },
  async showSaveDialog() { return { canceled: true }; }
};
const app = { getPath: () => userData };
registerMedia({ app, dialog, ipcMain, window: () => win, root: () => game, runBackend });

async function call(op, payload = {}) {
  const r = await handler({ sender: wc, senderFrame: mainFrame }, op, {confirmed:true,...payload});
  if (!r.ok) throw Error(r.error);
  return r.data;
}
const wait = ms => new Promise(r => setTimeout(r, ms));
async function waitFor(fn, ms = 5000) {
  const end = Date.now() + ms;
  while (Date.now() < end) { if (await fn()) return true; await wait(50); }
  return false;
}

async function asset(kind, buf) {
  const id = crypto.randomUUID();
  const dir = path.join(vault, id);
  await fsp.mkdir(dir, { recursive: true });
  await fsp.writeFile(path.join(dir, kind === 'video' ? 'asset.mp4' : 'asset.jpg'), buf);
  await fsp.writeFile(path.join(dir, 'asset.json'), JSON.stringify({ kind }));
  return id;
}

(async () => {

  for (const d of ['Documents/g66discrete', 'Documents/Record/Record', 'Documents/Record/data']) {
    await fsp.mkdir(path.join(game, d), { recursive: true });
  }
  await fsp.mkdir(vault, { recursive: true });
  await fsp.writeFile(lib, '');
  await fsp.writeFile(path.join(game, 'Documents/g66discrete/mrzh_1.jpg'), jpeg);
  const photoId = await asset('photo', jpeg);
  const avatarBytes = Buffer.concat([jpeg, Buffer.from([1, 2, 3])]);
  const avatarId = await asset('avatar', avatarBytes);
  const videoId = await asset('video', mp4);

  // 1. status
  const info = await call('info');
  assert.equal(info.patches.avatar.state, 'original');
  assert.equal(info.patches.capture.state, 'original');
  console.log('info PASS');

  // 2. explicit patch apply/restore
  await assert.rejects(call('patchApply',{kind:'photo',expectedRoot:game+'-old'}),/游戏目录已变化/);
  const authorization='我已知晓随意安装补丁可能造成游戏异常，确认手动安装补丁';
  for(const invalid of [undefined,authorization+' ',authorization.replace('，',',')])
    await assert.rejects(call('patchApply',{kind:'photo',expectedRoot:game,authorization:invalid}),/确认语句/);
  const pa = await call('patchApply', { kind: 'photo', expectedRoot:game, authorization });
  assert.equal(pa.state, 'patched');
  assert.equal((await call('info')).patches.capture.state, 'patched');
  const pr = await call('patchRestore', { kind: 'camp', expectedRoot:game });
  assert.equal(pr.state, 'original');
  console.log('patch buttons PASS');

  // 3. photo apply: auto patch + write capture_ovr1.jpg
  calls.length = 0;
  const start=()=>call('apply',{id:photoId,kind:'photo',waitForNew:false,expectedRoot:game});
  states.gameRunning=true;
  const cancelled=start();
  assert(await waitFor(()=>calls.some(a=>a[0]==='--personal-media-running')));
  await call('cancelWait');
  await assert.rejects(cancelled,/停止等待/);
  calls.length=0;
  const job=start();
  assert(await waitFor(()=>calls.some(a=>a[0]==='--personal-media-running')));
  assert.equal(states.capture,'original');
  assert(!fs.existsSync(path.join(game,'Documents/capture_ovr1.jpg')));
  states.gameRunning=false;
  const applied = await job;
  assert.equal(states.capture, 'patched');
  assert.ok(calls.some(a => a[0] === '--personal-media-apply' && a[2] === 'capture'));
  const capture = path.join(game, 'Documents/capture_ovr1.jpg');
  assert.ok(fs.existsSync(capture), 'capture_ovr1.jpg 存在');
  assert.ok(fs.readFileSync(capture).equals(jpeg));
  let rows = await call('list');
  assert.equal(rows.length, 1);
  // restore: media + patch
  await call('restore', { id: applied.id });
  assert.equal(states.capture, 'original');
  assert.equal(fs.existsSync(capture), false, 'capture_ovr1.jpg 已还原移除');
  rows = await call('list');
  assert.equal(rows.length, 0);
  console.log('photo apply/restore + auto patch PASS');

  // 4. avatar manual apply
  calls.length = 0;
  const before = fs.readFileSync(path.join(game, 'Documents/g66discrete/mrzh_1.jpg'));
  const av = await call('apply', { id: avatarId, kind: 'avatar', waitForNew: false, expectedRoot: game });
  assert.equal(states.avatar, 'patched');
  assert.ok(fs.readFileSync(path.join(game, 'Documents/g66discrete/mrzh_1.jpg')).equals(avatarBytes));
  states.gameRunning=true;
  await fsp.unlink(path.join(game,'Documents/g66discrete/mrzh_1.jpg'));
  const ask=await call('restore',{id:av.id,closeToken:'invalid'});
  assert(ask.needsExit && states.gameRunning);
  assert(!fs.existsSync(path.join(game,'Documents/g66discrete/mrzh_1.jpg')));
  assert.equal(states.avatar,'patched');
  assert.equal((await call('restore',{id:av.id,closeToken:ask.token})).deferred,false);
  assert(!states.gameRunning);
  assert.equal(calls.filter(a=>a[0]==='--personal-media-close').length,1);
  await call('info');
  assert.equal(states.avatar, 'original');
  assert.ok(fs.readFileSync(path.join(game, 'Documents/g66discrete/mrzh_1.jpg')).equals(before));
  console.log('avatar apply/restore PASS');

  await assert.rejects(call('closeForWrite',{expectedRoot:game}),/等待状态/);
  states.gameRunning=true;refuseClose=true;calls.length=0;
  const blocked=start();
  assert(await waitFor(()=>calls.some(a=>a[0]==='--personal-media-running')));
  await call('closeForWrite',{expectedRoot:game});
  assert(await waitFor(()=>calls.some(a=>a[0]==='--personal-media-close')));
  await wait(700);
  assert(states.gameRunning && states.capture==='original' && !fs.existsSync(capture));
  states.gameRunning=false;
  const fallback=await blocked;
  states.gameRunning=true;
  const auth=await call('restore',{id:fallback.id});
  assert((await call('restore',{id:fallback.id,closeToken:auth.token})).closeFailed);
  assert(fs.existsSync(capture)&&states.capture==='patched');
  refuseClose=false;states.gameRunning=false;
  await call('info');
  assert(!fs.existsSync(capture)&&states.capture==='original');
  console.log('close failure and manual fallback PASS');
  const manual=await call('apply',{id:photoId,kind:'photo',expectedRoot:game});
  states.gameRunning=true;
  const check=await call('restore',{id:manual.id});
  assert((await call('restore',{id:manual.id,closeToken:check.token,waitForExitOnly:true})).deferred);
  assert(states.gameRunning && fs.existsSync(capture));
  states.gameRunning=false;
  await call('info');
  assert(!fs.existsSync(capture) && states.capture==='original');
  await call('apply',{id:photoId,kind:'photo',expectedRoot:game});
  await call('info');
  assert(fs.existsSync(capture));
  await registerMedia({app,dialog,ipcMain,window:()=>win,root:()=>game,runBackend}).recover();
  assert(!fs.existsSync(capture) && states.capture==='original');
  console.log('manual exit and interrupted session PASS');

  const waiting=call('apply',{id:avatarId,kind:'avatar',waitForNew:true,expectedRoot:game});
  assert(await waitFor(()=>states.avatar==='patched'));
  states.gameRunning=true;
  await call('cancelWait');
  await assert.rejects(waiting,/退出后将自动还原/);
  assert.equal(states.avatar,'patched');
  assert.deepEqual((await call('info')).deferred,['avatar']);
  states.gameRunning=false;
  const restarted=registerMedia({app,dialog,ipcMain,window:()=>win,root:()=>game,runBackend});
  await restarted.recover();
  assert.equal(states.avatar,'original');
  assert.deepEqual((await call('info')).deferred,[]);
  console.log('cancel while running and restart restore PASS');
  // 5. video junction flow through IPC
  const oldName = 'mrzh-record-20260101-10-00-00.mp4';
  await fsp.writeFile(path.join(link, oldName), Buffer.alloc(200000, 1));
  await fsp.writeFile(path.join(link, oldName.replace(/\.mp4$/, '.jpg')), Buffer.alloc(500, 2));
  calls.length = 0;
  const request={id:videoId,kind:'video',waitForNew:true,expectedRoot:game};
  await assert.rejects(call('apply',request),/请重新确认/);
  const {token}=await call('videoTarget',request);
  assert.equal(linkState(link).isReparsePoint,false);
  const pending=call('apply',{...request,videoToken:token});
  assert.equal(await waitFor(() => linkState(link).isReparsePoint, 3000), true, 'video: link 应成为联接');
  assert.ok(!calls.some(a => a[0] === '--personal-media-apply'), 'video 不应打脚本补丁');
  const newName = 'mrzh-record-20261225-23-10-00.mp4';
  await fsp.writeFile(path.join(link, newName), Buffer.alloc(90000, 3));
  assert.equal(await waitFor(() => !linkState(link).isReparsePoint && fs.existsSync(path.join(link, newName)), 5000), true, 'video: 应切入真实目录');
  assert.ok(fs.readFileSync(path.join(link, newName)).equals(mp4), 'video: 放入素材');
  await fsp.writeFile(path.join(swap, newName.replace(/\.mp4$/, '.jpg')), Buffer.alloc(400, 4));
  await fsp.appendFile(lib, JSON.stringify({ duration: 15, filePath: 'x/Documents/Record/Record/' + newName }) + '\n');
  const vr = await pending;
  assert.equal(vr.file, newName);
  assert.ok(fs.existsSync(path.join(link, oldName)), 'video: 旧录像已恢复');
  assert.equal(fs.existsSync(swap), false, 'video: swap 已清理');
  console.log('video junction via IPC PASS');
})().catch(e => { console.error(e); process.exitCode = 1; });
