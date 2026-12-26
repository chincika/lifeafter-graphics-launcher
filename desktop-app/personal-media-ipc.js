'use strict';
const path=require('node:path');
const {createMedia,mediaPath,sizes}=require('./personal-media');
const {VideoSwap,durable}=require('./personal-video-swap');
const fs=require('node:fs');

function registerMedia({app,dialog,ipcMain,window,root,runBackend}) {
  const dataDir=path.join(app.getPath('userData'),'personal-media-v1');
  const encoder=path.join(process.resourcesPath,'media-tools','ffmpeg.exe');
  const service=createMedia({root,data:dataDir,encoder});
  let pending, writing=false;

  const patchGroup=kind=>kind==='avatar'?'avatar':kind==='photo'||kind==='camp'?'capture':null;
  const backupDir=()=>path.join(dataDir,'script-backups');
  function backendError(result){
    const detail=String(result.error||'后台操作失败');
    const line=detail.split(/\r?\n/).find(x=>x.trim())||'后台操作失败';
    return Error(line.replace(/^[\w.`]+Exception[：:]\s*/,'').replace(/^[A-Za-z.]+Exception：/,'').trim());
  }
  async function callBackend(args,timeout=120000){
    if(typeof runBackend!=='function') throw Error('后台接口不可用');
    const r=await runBackend(args,timeout);
    if(!r.ok) throw backendError(r);
    try{return JSON.parse(String(r.text||'').replace(/^\uFEFF/,'').trim());}
    catch{throw Error('后台返回数据异常');}
  }
  const readPatchStatus=game=>callBackend(['--personal-media-status',game],120000);
  const applyScriptPatch=(game,group)=>callBackend(['--personal-media-apply',game,group,backupDir()],300000);
  const restoreScriptPatch=(game,group)=>callBackend(['--personal-media-restore',game,group,backupDir()],300000);
  async function readLinkState(link){
    const r=await callBackend(['--personal-media-link-state',link],30000);
    return {exists:!!r.exists,isDirectory:!!r.isDirectory,isReparsePoint:!!r.isReparsePoint};
  }

  const swapFor=game=>new VideoSwap({game,dataDir,linkState:readLinkState});
  const deferred=(game,group)=>path.join(dataDir,'restore-'+group+'-'+
    require('node:crypto').createHash('sha256').update(game.toLowerCase()).digest('hex')+'.json');
  const live=new Set();
  let challenge,videoTarget;
  async function running(){
    const r=await callBackend(['--personal-media-running'],15000);
    if(typeof r.gameRunning!=='boolean')throw Error('无法确认游戏状态，请退出游戏后重试。');
    return r.gameRunning;
  }
  let retry, recovering, closing=false, activeWrite;
  function schedule(){
    if(retry || closing) return;
    retry=setTimeout(()=>{retry=null;recover([...known]).catch(e=>console.warn(e.message));},12000);
    retry.unref();
  }
  async function resume(game){
    if(!game || !path.isAbsolute(game)) return;
    const swap=swapFor(game);
    const groups=['avatar','capture'].filter(g=>fs.existsSync(deferred(game,g)));
    if(!fs.existsSync(swap.journal) && !groups.length) return;
    const local=createMedia({root:()=>game,data:dataDir,encoder});
    if(await local.game()!==game) throw Error('恢复目标目录已变化，请核实游戏路径');
    await swap.recover();
    for(const group of groups){
      const file=deferred(game,group);
      const job=JSON.parse(await fs.promises.readFile(file,'utf8'));
      if(job.game!==game || job.group!==group) throw Error('待还原记录与游戏目录不匹配');
      if(live.has(file))continue;
      if(await running()){schedule();continue;}
      const rows=(await local.list()).filter(row=>patchGroup(row.kind)===group);
      // A crash between writing the media and recording its id leaves a script-only journal.
      for(const row of rows){
        if(job.id && job.id!==row.id)throw Error('恢复记录已变化，请检查媒体备份。');
        await local.restore(row.id);
      }
      {
        const status=await readPatchStatus(game);
        if(status.gameRunning!==false){schedule();continue;}
        if(['patched','shadowed'].includes(status[group]?.state)){
          const result=await restoreScriptPatch(game,group);
          if(result.state!=='original'||(await readPatchStatus(game))[group]?.state!=='original') throw Error('待还原的脚本状态已变化，请检查游戏版本');
        } else if(status[group]?.state!=='original') throw Error('待还原的脚本不匹配，已保留恢复记录');
      }
      await fs.promises.unlink(file);
    }
  }
  const known=new Set();
  function recover(roots=[root()]){
    for(const g of roots) if(g) known.add(g);
    if(writing){schedule();return Promise.resolve();}
    if(!recovering) recovering=(async()=>{
      const errors=[];
      for(const game of new Set(roots)){
        try{await resume(game);}catch(e){schedule();errors.push(e.message);}
      }
      if(errors.length) throw Error(errors.join('\n'));
    })().finally(()=>{recovering=null;});
    return recovering;
  }
  app.on?.('before-quit',event=>{
    closing=true;
    clearTimeout(retry);
    if(!activeWrite && !recovering && !live.size) return;
    event.preventDefault();
    pending?.abort();
    if(!closingWait) closingWait=Promise.allSettled([activeWrite,recovering]).then(async()=>{
      if(live.size){
        live.clear();
        try{await recover([...known]);}catch(e){console.warn(e.message);}
      }
      app.quit();
    });
  });
  let closingWait;
  function progress(phase){
    const wc=window()?.webContents;
    if(wc && !wc.isDestroyed?.()) wc.send?.('launcher:media-progress',phase);
  }
  let exitWait;
  async function closeClients(game){
    try{await callBackend(['--personal-media-close',game],15000);}
    catch(e){console.warn(e.message);}
    if(await running())return false;
    await require('node:timers/promises').setTimeout(500);
    return !await running();
  }
  async function waitForExit(expectedRoot){
    const controller=pending=new AbortController();
    const {signal}=controller;
    try{
      let idle=0;
      const wait=exitWait={expectedRoot,requested:false};
      progress('waiting');
      while(idle<2){
        signal.throwIfAborted();
        if(closing || expectedRoot!==root()) throw Error('游戏目录或启动器状态已变化，已停止写入');
        const result=await callBackend(['--personal-media-running'],15000);
        if(typeof result.gameRunning!=='boolean') throw Error('无法确认游戏是否已退出，已停止写入');
        if(wait.requested){
          signal.throwIfAborted();
          wait.requested=false;exitWait=null;
          if(closing||root()!==expectedRoot) throw Error('游戏目录已变化，已停止写入');
          if(result.gameRunning && !await closeClients(expectedRoot))progress('closeFailed');
          idle=0;
          continue;
        }
        idle=result.gameRunning?0:idle+1;
        if(idle<2){
          const {setTimeout:delay}=require('node:timers/promises');
          try{await Promise.race([delay(idle?500:1500,null,{signal}),new Promise(resolve=>{wait.wake=resolve;})]);}
          finally{wait.wake=null;}
        }
      }
      signal.throwIfAborted();
      if(expectedRoot!==root() || closing) throw Error('游戏目录或启动器状态已变化，已停止写入');
      progress('writing');
    }finally{pending=null;exitWait=null;}
  }
  const actions={
    closeForWrite({confirmed,expectedRoot}){
      if(confirmed!==true || !exitWait || exitWait.requested || exitWait.expectedRoot!==expectedRoot ||
         root()!==expectedRoot || closing || pending?.signal.aborted)throw Error('等待状态已变化，未结束游戏。');
      exitWait.requested=true;
      exitWait.wake?.();
      return true;
    },
    async info(){
      const game=root();
      if(!writing) await recover([game]);
      const layout=await service.inspectLayout().catch(()=>'unknown');
      let patches=null,patchError=null;
      try{patches=await readPatchStatus(game);}catch(e){patchError=e.message;}
      return {encoder:fs.existsSync(encoder),game,layout,patches,patchError,deferred:game?['avatar','capture'].filter(g=>!live.has(deferred(game,g))&&fs.existsSync(deferred(game,g))):[]};
    },
    async image({kind,bytes}){
      if(!['avatar','photo','camp'].includes(kind) || !(bytes instanceof Uint8Array) || bytes.length>16*1024*1024)
        throw Error('请选择有效图片');
      const picture=require('electron').nativeImage.createFromBuffer(Buffer.from(bytes));
      const {width,height}=picture.getSize();
      if(width!==sizes[kind][0] || height!==sizes[kind][1]) throw Error('导出尺寸不匹配');
      return service.storeImage(kind,picture.toJPEG(96));
    },
    async video({input,options}){
      if(!input) throw Error('请从本地选择视频文件');
      if(options?.probe===true)return service.probeVideo(input);
      return service.prepare('video',input,options);
    },
    cancelWait(){pending?.abort();return null;},
    async patchApply({kind,expectedRoot,authorization}){
      if(!expectedRoot || expectedRoot!==root()) throw Error("游戏目录已变化，请重新进入个性化页面");
      if(authorization!=='我已知晓随意安装补丁可能造成游戏异常，确认手动安装补丁')throw Error('手动安装补丁需要完整输入确认语句');
      const group=patchGroup(kind);
      if(!group) throw Error('主页视频使用录像目录替换，不需要脚本补丁');
      const game=await service.game();
      if(fs.existsSync(deferred(game,group))) throw Error('脚本正在等待退出游戏后还原');
      return applyScriptPatch(game,group);
    },
    async patchRestore({kind,expectedRoot}){
      if(!expectedRoot || expectedRoot!==root()) throw Error("游戏目录已变化，请重新进入个性化页面");
      const group=patchGroup(kind);
      if(!group) throw Error('主页视频使用录像目录替换，不需要脚本补丁');
      const game=await service.game();
      if(fs.existsSync(deferred(game,group)))throw Error('请在媒体备份中恢复本轮图片和脚本。');
      return restoreScriptPatch(game,group);
    },
    async prepare({kind,options}) {
      const extensions=kind==='video'?['mp4','mov','m4v']:['jpg','jpeg','png'];
      const r=await dialog.showOpenDialog(window(),{title:'选择本地素材',properties:['openFile'],
        filters:[{name:'素材',extensions}]});
      if(r.canceled) return null;
      return service.prepare(kind,r.filePaths[0],options);
    },
    async exportAsset({id,kind}) {
      const ext=kind==='video'?'mp4':'jpg';
      const r=await dialog.showSaveDialog(window(),{title:'另存为素材',defaultPath:'LifeAfter-media.'+ext,
        filters:[{name:'媒体副本',extensions:[ext]}]});
      return r.canceled?null:service.exportAsset(id,kind,r.filePath);
    },
    list:()=>service.list(),
    async videoTarget({id,expectedRoot,waitForNew}) {
      videoTarget=null;
      if(!expectedRoot||expectedRoot!==root()||pending||closing)throw Error('当前游戏或等待任务已变化');
      const game=await service.game();
      let file;
      if(!waitForNew){
        const r=await dialog.showOpenDialog(window(),{title:'选择已录制完成的本地录像',
          properties:['openFile'],defaultPath:path.join(game,'Documents','Record','Record'),
          filters:[{name:'本地录像',extensions:['mp4']}]});
        if(r.canceled)return null;
        file=mediaPath('video',path.relative(game,r.filePaths[0]).split(path.sep).join('/'));
      }
      if(expectedRoot!==root()||pending||closing)throw Error('当前游戏或等待任务已变化');
      const token=require('node:crypto').randomUUID();
      videoTarget={token,id,game,file,waitForNew,until:Date.now()+300000};
      return {token,path:file?path.join(game,file):game};
    },
    async apply({id,kind,waitForNew,expectedRoot,confirmed,videoToken}) {
      if(!expectedRoot || expectedRoot!==root()) throw Error('游戏目录已变化，请重新进入个性化页面');
      if(pending) throw Error('已有任务正在等待新媒体');
      const game=await service.game();
      const group=patchGroup(kind);
      let target;
      if(kind==='video'){
        target=videoTarget;
        videoTarget=null;
        if(confirmed!==true||!target||target.token!==videoToken||target.game!==game||
           target.id!==id||target.waitForNew!==waitForNew||target.until<=Date.now())
          throw Error('请重新确认录像替换目标');
      }
      if(group){
        if(confirmed!==true) throw Error('请先确认备份并写入');
        if((await service.list()).some(row=>patchGroup(row.kind))) throw Error('上一轮图片写入尚未恢复，请先在媒体备份中恢复原版。');
        if(['avatar','capture'].some(g=>fs.existsSync(deferred(game,g))))throw Error('请先完成上一轮脚本还原。');
        await service.assetPath(id,kind);
        await waitForExit(expectedRoot);
        if(fs.existsSync(deferred(game,group))) await resume(game);
      }
      let patchInfo=null;
      if(group){
        try{patchInfo=await readPatchStatus(game);}
        catch(e){throw Error('无法读取游戏脚本补丁状态：'+e.message);}
        const g=patchInfo[group];
        if(!g || g.state==='missing') throw Error('当前游戏脚本版本不受支持，找不到对应媒体模块。');
        if(g.state==='shadowed') throw Error('完整包中有旧版媒体补丁，请先还原脚本。');
        if(!['original','patched'].includes(g.state))
          throw Error('游戏脚本处于未审查或部分补丁状态，请先还原原版脚本。');
      }
      if(group && fs.existsSync(deferred(game,group))) throw Error('请退出游戏，等待上一次补丁还原');
      if(group && (await service.list()).some(row=>patchGroup(row.kind)===group)) throw Error('请先恢复已有媒体任务');
      const needPatch=!!group && patchInfo[group].state==='original';
      if(group && patchInfo.gameRunning!==false)
        throw Error('请先完全退出游戏，再安装脚本补丁。');
      const job=group && deferred(game,group);
      const ensurePatch=async()=>{
        if(closing || expectedRoot!==root())throw Error('当前游戏已变化，已停止写入');
        if((await callBackend(['--personal-media-running'],15000)).gameRunning!==false)
          throw Error('检测到游戏重新启动，已停止写入，请退出后重试');
        known.add(game);
        await durable(job,{game,group});
        if(!needPatch)return;
        try{
          const r=await applyScriptPatch(game,group);
          if(r.state!=='patched') throw Error('未完成脚本安装');

        } catch(e){schedule();throw e;}
      };
      const finish=async result=>{
        await durable(job,{game,group,id:result.id});
        live.add(job);
        return result;
      };
      const rollbackPatch=async()=>{
        if(!fs.existsSync(job)) return;
        try{await resume(game);}
        catch(e){schedule();throw Error('脚本还原未完成，已保留记录。'+e.message);}
        if(fs.existsSync(job)) throw Error('已停止等待。游戏退出后将自动还原脚本，关闭启动器后会在下次启动时重试。');
      };

      if(waitForNew && (kind==='avatar'||kind==='video')) {
        const video=kind==='video';
        if(expectedRoot!==root()||pending) throw Error('当前游戏或等待任务已变化');
        if(closing) throw Error("启动器正在退出");
        pending=new AbortController();
        const signal=pending.signal;
        try {
          if(video){
            const source=await service.assetPath(id,'video');
            const swap=new VideoSwap({game,dataDir,linkState:readLinkState});
            return await swap.run(source,signal,15*60*1000);
          }
          await ensurePatch();
          try {
            const found=await service.nextFile('avatar',signal,15*60*1000,()=>progress('camera'));
            if(found.game!==game) throw Error('游戏目录已更改');
            mediaPath(kind,found.file);
            return await finish(await service.apply(id,found.file,game,kind,found.identity,found.includePair));
          } catch(e) { await rollbackPatch(); throw e; }
        } finally { pending=null; }
      }

      let file='Documents/capture_ovr1.jpg';
      let identity,includePair=false;
      if(kind==='video')file=target.file;
      if(kind==='avatar'){
        const r=await dialog.showOpenDialog(window(),{title:'选择游戏新生成的头像照片',
          properties:['openFile'],defaultPath:path.join(game,'Documents','g66discrete'),
          filters:[{name:'本地媒体',extensions:['jpg']}]});
        if(r.canceled)return null;
        file=path.relative(game,r.filePaths[0]).split(path.sep).join('/');
      }
      mediaPath(kind,file);
      if(expectedRoot!==root()) throw Error('游戏目录已变化');
      if(!group) return service.apply(id,file,game,kind,identity);
      try {
        await ensurePatch();
        if((await callBackend(['--personal-media-running'],15000)).gameRunning!==false)
          throw Error('游戏已重新启动，请退出游戏后重试');
        return await finish(await service.apply(id,file,game,kind,identity));
      } catch(e) { await rollbackPatch(); throw e; }
    },
    async restore({id,confirmed,closeToken,waitForExitOnly}) {
      const row=(await service.list()).find(x=>x.id===id);
      if(!row) throw Error('未找到媒体恢复记录');
      if(confirmed!==true) throw Error('请先确认恢复备份');
      const game=await service.game();
      const group=patchGroup(row.kind);
      if(!group)return service.restore(id);
      const file=deferred(game,group);
      const authorized=challenge && challenge.game===game && challenge.id===id &&
        challenge.token===closeToken && challenge.until>Date.now();
      challenge=null;
      if(await running() && !authorized){
        const token=require('node:crypto').randomUUID();
        challenge={token,id,game,until:Date.now()+300000};
        return {needsExit:true,token};
      }
      if(root()!==game)throw Error('游戏目录已变化，请重新确认。');
      known.add(game);
      await durable(file,{game,group,id});
      live.delete(file);
      try{
        if(authorized && !waitForExitOnly && await running()){
          if(root()!==game)throw Error('游戏目录已变化，请手动退出。');
          if(!await closeClients(game)){
            schedule();
            return {id,deferred:true,closeFailed:true};
          }
        }
        await resume(game);
        return {id,deferred:fs.existsSync(file)};
      }catch(e){
        schedule();
        throw Error('恢复未完成，已保留记录并将重试。'+e.message);
      }
    }
  };
  ipcMain.handle('launcher:personal-media',async(event,op,payload={})=>{
    try {
      if(!window() || event.sender!==window().webContents || event.senderFrame!==event.sender.mainFrame ||
         !Object.hasOwn(actions,op)) throw Error('不支持的媒体请求');
      const write=['videoTarget','apply','restore','patchApply','patchRestore'].includes(op);
      if(write && closing) throw Error('启动器正在退出');
      if(write && recovering) await recovering;
      if(write && closing) throw Error('启动器正在退出');
      if(write && writing) throw Error('已有媒体操作正在进行');
      if(write) writing=true;
      try{
        const task=actions[op](payload);
        if(write) activeWrite=task;
        return {ok:true,data:await task};
      } finally{if(write){activeWrite=null;writing=false;}}
    }catch(e){return {ok:false,error:e.name==='AbortError'?'已停止等待':e.cmd?'转换失败，请检查素材格式或改用 MP4 原片':e.message};}
  });
  return {recover};
}
module.exports={registerMedia};
