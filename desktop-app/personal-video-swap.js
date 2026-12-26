'use strict';
// Port of 猫猫的百宝箱 2.9.2 video helper: swap the game's recording directory to a
// junction while recording, replace the fresh recording file in place, wait for the
// game's recording notification, verify it, then put the directory back.
const fs = require('node:fs/promises');
const {copyWritable}=require('./personal-media');
const fss = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const timers = require('node:timers/promises');

const RECORD_RE = /^mrzh-record-\d{8}-\d\d-\d\d-\d\d\.mp4$/;
const NOTIFY_RE = /"filePath"\s*:\s*"[^"]*?(mrzh-record-\d{8}-\d\d-\d\d-\d\d\.mp4)"/g;
const MIN_BYTES = 65536;
const GRACE_MS = 3000;
const POLL_MS = 120;
const NOTIFY_TIMEOUT_MS = 180000;
const WAIT_TIMEOUT_MS = 900000;

function abortError() {
  const e = new Error('已停止等待');
  e.name = 'AbortError';
  return e;
}

async function exists(p) {
  try { await fs.lstat(p); return true; } catch (e) { if (e.code === 'ENOENT') return false; throw e; }
}
async function sizeOf(p) {
  try { return (await fs.stat(p)).size; } catch { return -1; }
}
async function md5File(file) {
  return await new Promise((resolve, reject) => {
    const h = crypto.createHash('md5');
    const s = fss.createReadStream(file);
    s.on('error', reject);
    s.on('data', chunk => h.update(chunk));
    s.on('end', () => resolve(h.digest('hex')));
  });
}
async function uniquePath(dir, name) {
  let candidate = path.join(dir, name);
  if (!(await exists(candidate))) return candidate;
  for (;;) {
    const alt = path.join(dir, crypto.randomUUID() + '_' + name);
    if (!(await exists(alt))) return alt;
  }
}
async function plain(dir) {
  const st=await fs.lstat(dir);
  if(!st.isDirectory() || st.isSymbolicLink()) throw Error('录像目录不是普通文件夹：'+dir);
}

async function durable(file, value) {
  const temp=file+'.'+crypto.randomUUID()+'.tmp';
  const f=await fs.open(temp,'wx');
  try { await f.writeFile(JSON.stringify(value)); await f.sync(); }
  finally { await f.close(); }
  await fs.rename(temp,file);
}

class VideoSwap {
  constructor({ game, dataDir, linkState, log }) {
    this.docs = path.join(game, 'Documents', 'Record');
    this.link = path.join(this.docs, 'Record');
    this.swap = path.join(this.docs, 'swap4');
    this.recordLib = path.join(this.docs, 'data', 'recordlib.txt');
    this.work = path.join(dataDir, 'video-swap');
    this.game=game;
    this.journal=path.join(this.work,crypto.createHash('sha256').update(path.resolve(game).toLowerCase()).digest('hex')+'.json');
    this.logFile = path.join(this.work, 'placer.log');
    this.linkState = linkState;
    this.log = log || (() => {});
  }

  async note(message) {
    try {
      await fs.mkdir(this.work, { recursive: true });
      await fs.appendFile(this.logFile, new Date().toISOString() + ' ' + message + '\n');
    } catch { }
    try { this.log(message); } catch { }
  }

  async state(p) {
    return await this.linkState(p);
  }

  paths(j) {
    if(j.game!==this.game || !/^[a-f0-9-]{36}$/.test(j.id) || (j.name && !RECORD_RE.test(j.name)))
      throw Error('录像恢复记录不匹配，已保留现场');
    const saved=path.join(this.docs,'.media-'+j.id);
    return {saved,stage:saved+'.mp4',copies:saved+'.originals'};
  }

  async prepare() {
    await plain(this.docs);
    await plain(path.join(this.docs,'data'));
    if(await exists(this.swap)) throw Error('检测到已有 swap4 目录，请先核实旧录像，未移动文件。');
    const j={game:this.game,id:crypto.randomUUID(),had:await exists(this.link)};
    if(j.had){
      await plain(this.link);
      for(const e of await fs.readdir(this.link,{withFileTypes:true})){
        if(!e.isFile() || !RECORD_RE.test(e.name.replace(/\.jpg$/i,'.mp4')))
          throw Error('录制目录含有其他文件或文件夹，已取消操作。请检查 '+path.join(this.link,e.name));
      }
    }
    await fs.mkdir(this.work,{recursive:true});
    await durable(this.journal,j);
    this.tx=j;
    const {saved}=this.paths(j);
    await fs.mkdir(this.swap);
    if(j.had) await fs.rename(this.link,saved);
    await fs.symlink(this.swap,this.link,'junction');
    await this.checkLink();
  }

  async checkLink(){
    await plain(this.swap);
    if(!(await this.state(this.link)).isReparsePoint ||
       (await fs.realpath(this.link)).toLowerCase()!==(await fs.realpath(this.swap)).toLowerCase())
      throw Error('录像联接已变化，未操作外部目录');
  }

  async restoreDirectory(j){
    const {saved}=this.paths(j);
    if(await exists(this.link) && (await fs.lstat(this.link)).isSymbolicLink()){
      await this.checkLink();
      await fs.rmdir(this.link);
    }
    if(await exists(saved)){
      await plain(saved);
      if(await exists(this.link)) throw Error('录像目录有冲突，原录像保留在 '+saved);
      await fs.rename(saved,this.link);
    } else if(!j.had) await fs.mkdir(this.link,{recursive:true});
    await plain(this.link);
  }

  async place(name,source,srcMd5){
    const j=this.tx;
    const {stage,saved}=this.paths(j);
    const raw=await fs.lstat(path.join(this.swap,name));
    if(!raw.isFile() || raw.isSymbolicLink() || await exists(path.join(saved,name)))
      throw Error('录像文件异常或与已有录像重名，已停止。');
    await this.checkLink();
    await this.restoreDirectory(j);
    const dest=path.join(this.link,name);
    if(await exists(dest)) throw Error('目标录像已存在，已停止。');
    await copyWritable(source,stage);
    if(await md5File(stage)!==srcMd5) throw Error('投放的素材校验失败');
    j.name=name;j.digest=srcMd5;
    await durable(this.journal,j);
    await fs.link(stage,dest);
    await fs.unlink(stage);
  }

  async readNotify(name) {
    const size=await sizeOf(this.recordLib);
    if(size<0) return null;
    if(size<this.mark){this.mark=0;this.tail='';}
    if(size===this.mark) return null;
    const handle=await fs.open(this.recordLib,'r');
    try {
      const buf=Buffer.alloc(Math.min(size-this.mark,65536));
      const {bytesRead}=await handle.read(buf,0,buf.length,this.mark);
      this.mark+=bytesRead;
      const text=(this.tail||'')+buf.toString('utf8',0,bytesRead);
      this.tail=text.slice(-8192);
      for(const match of text.matchAll(NOTIFY_RE)) if(match[1]===name) return {name};
      return null;
    } finally {await handle.close();}
  }

  async recover(){
    if(!await exists(this.journal)) return;
    try {
      const j=JSON.parse(await fs.readFile(this.journal,'utf8'));
      const {stage,copies}=this.paths(j);
      await plain(this.docs);
      await this.restoreDirectory(j);
      if(await exists(stage)) await fs.unlink(stage);
      if(await exists(this.swap)){
        await plain(this.swap);
        for(const name of await fs.readdir(this.swap)){
          const from=path.join(this.swap,name),to=path.join(this.link,name);
          if(!(await fs.lstat(from)).isFile()) throw Error('临时目录含有未知文件夹或链接');
          if(await exists(to)){
            await fs.mkdir(copies,{recursive:true});
            await plain(copies);
            if(!j.confirmed && name===j.name && (await fs.lstat(to)).isFile() && await md5File(to)===j.digest){
              await fs.rename(to,await uniquePath(copies,'cancelled_'+name));
              await fs.rename(from,to);
            } else await fs.rename(from,await uniquePath(copies,name));
          } else await fs.rename(from,to);
        }
        await fs.rmdir(this.swap);
      }
      // Directory recovery is independent of the lifetime of an uploaded recording.
      await fs.unlink(this.journal);
      this.tx=null;
    } catch(e){
      await this.note('recovery failed: '+e.message);
      throw Error('录像恢复未完成，已保留记录，请解除占用后重新进入个性化页面。'+e.message);
    }
  }

  async run(source, signal, timeoutMs = WAIT_TIMEOUT_MS) {
    const src = await fs.stat(source).catch(() => null);
    if (!src || !src.isFile() || src.size <= 0) throw Error('视频不存在或为空');
    const srcMd5 = await md5File(source);
    const resolved = path.resolve(source);
    for (const dir of [this.link, this.swap]) {
      const prefix = path.resolve(dir) + path.sep;
      if (resolved.startsWith(prefix)) throw Error('请将素材复制到录制目录外再选择');
    }
    await this.recover();
    if(signal?.aborted) throw abortError();
    try {
      await this.prepare();
      this.mark = await sizeOf(this.recordLib);
      if (this.mark < 0) this.mark = 0;
      const deadline = Date.now() + timeoutMs;
      let candidate = null, firstSeen = 0;
      let placed = null, placedAt = 0;
      let state = 'armed';
      for (;;) {
        if (signal && signal.aborted) throw abortError();
        if (Date.now() > deadline) throw Error('等待新录像超时');
        if (state === 'armed') {
          let pick = null;
          for (const name of await fs.readdir(this.swap)) {
            if (!RECORD_RE.test(name)) continue;
            if (pick === null || name > pick) pick = name;
          }
          if (pick) {
            if (candidate !== pick) {
              candidate = pick;
              firstSeen = Date.now();
              await this.note('saw recording file ' + pick + ' size=' + (await sizeOf(path.join(this.swap, pick))));
            }
            if (candidate === pick) {
              const size = await sizeOf(path.join(this.swap, pick));
              const ready = size >= MIN_BYTES || (size > 0 && Date.now() - firstSeen > GRACE_MS);
              if (ready) {
                const name = pick;
                candidate = null;
                await this.place(name, source, srcMd5);
                placed = name;
                placedAt = Date.now();
                state = 'placed';
              }
            }
          }
        } else if (state === 'placed') {
          const notify = await this.readNotify(placed);
          if (notify) {
            const target = path.join(this.link, placed);
            if (!(await exists(target)) || await md5File(target)!==srcMd5)
              throw Error('目标录像丢失或内容已变化，未完成替换');
            if(signal?.aborted) throw abortError();
            this.tx.confirmed=true;
            await durable(this.journal,this.tx);
            break;
          }
          if (!(await exists(path.join(this.link,placed)))) throw Error('目标录像已消失，未完成替换');
          if (Date.now() - placedAt > NOTIFY_TIMEOUT_MS)
            throw Error('未收到录像完成通知，请检查游戏相册后重试');
        }
        try { await timers.setTimeout(POLL_MS, null, signal ? { signal } : undefined); }
        catch (e) { if (e.name === 'AbortError' || (signal && signal.aborted)) throw abortError(); throw e; }
      }
      return { ok: true, file: placed, cover: placed ? placed.replace(/\.mp4$/i, '.jpg') : null };
    } finally {
      const finished=this.tx;
      if(finished) await this.recover();
      if(finished?.confirmed){
        const file=path.join(this.link,finished.name);
        if(!await exists(file) || await md5File(file)!==finished.digest)
          throw Error('原录像目录已恢复。新录像已被移除或更改，请在游戏相册确认结果。');
      }
    }
  }
}
module.exports = { durable, VideoSwap, RECORD_RE };
