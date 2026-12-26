'use strict';
(()=>{
  const page=document.getElementById('mediaView');
  const specs={avatar:['头像',272,272],photo:['主页照片',1600,900],video:['主页视频',1280,720],camp:['营地名片',1920,1080]};
  const $=id=>document.getElementById('pm-'+id);
  const campPermission='仅市长或有权限的营地管理员可更换营地名片，请先确认您的账号具备更换权限。';
  const campDelay='更换后预计 15 分钟内生效。';
  const campDone='已更新，恢复原版';
  const campGuide=[
    '1. 进入游戏，传送至**市政厅**。',
    '2. 打开**营地管理沙盘**，选择**「营地外观」**。',
    '3. 点击外观沙盘内的**营地雕像**。',
    '4. 点击右下角**「生成营地名片」**。',
    '5. 在新界面点击**「设置为新名片」**。',
    '6. 看到**“营地名片已更新”**后**退出游戏**，再点击下方“'+campDone+'”。',
    '',
    '> info **'+campDelay+'** 恢复原版不会撤销名片更新，无需等待显示。',
    '> warn 如更新失败或放弃更换，也请**退出游戏并恢复原版**。'
  ].join('\n');
  page.innerHTML=`
    <div class="pm-tabs" role="group" aria-label="素材类型">${Object.entries(specs).map(([key,[name]])=>'<button data-kind="'+key+'">'+name+'</button>').join('')}</div>
    <div id="pm-video-guide" hidden><svg aria-hidden="true"><use href="#i-info"/></svg>
      <div><strong>首次使用前，请先确认录像目录已生成</strong><br>如果从未用游戏相册里的「智能成片」录制过视频，请先进入游戏录制一次。<br>确认游戏已生成录像目录后，回到这里选择本地视频，通过目录桥接替换新录像，再到游戏内确认并上传。</div>
    </div>
    <div class="pm-grid">
      <div class="pm-panel pm-preview">
        <div class="pm-line"><strong>预览</strong><span id="pm-permission" hidden></span><button id="pm-reset" class="pm-link">重置</button></div>
        <div id="pm-frame">
          <button id="pm-empty"><svg aria-hidden="true"><use href="#i-image"/></svg><b></b><small></small></button>
          <canvas id="pm-backdrop" hidden aria-hidden="true"></canvas>
          <canvas id="pm-canvas" hidden tabindex="0" aria-label="拖动调整构图，方向键微调，滚轮缩放"></canvas>
          <div id="pm-decoding" role="status" hidden><span aria-hidden="true"></span><b>正在解码视频…</b><small>正在准备首帧预览，请稍候</small></div>
          <video id="pm-movie" controls playsinline hidden preload="metadata"></video>
        </div>
        <div id="pm-tip"></div>
      </div>
      <div class="pm-panel pm-edit">
        <strong>素材</strong>
        <input id="pm-input" type="file" hidden>
        <button id="pm-choose">选择图片</button>
        <div id="pm-name"></div>
        <div id="pm-image"><div class="pm-line"><label for="pm-zoom">缩放</label><output id="pm-scale"></output></div>
          <input type="range" id="pm-zoom" min="100" max="400" value="100">
          <div id="pm-camp"><button id="pm-fit">完整显示</button><button id="pm-fill">铺满左侧</button><button id="pm-wide">全幅</button></div>
        </div>
        <div id="pm-video" hidden>
          <label><input id="pm-original" type="checkbox" checked> 保留 MP4 原片</label>
          <div id="pm-trim" hidden><label>开始（秒）<input type="number" id="pm-start" min="0" value="0" step="0.1"></label>
            <label>时长（秒）<input type="number" id="pm-length" min="0.1" max="300" step="0.1" value="15"></label></div>
          <small id="pm-codec"></small>
        </div>
        <div class="pm-line"><span>输出尺寸</span><span id="pm-size"></span></div>
        <div id="pm-actions">
          <button id="pm-apply" class="pm-primary"></button>
          <div class="pm-line"><button id="pm-manual">选择已有文件</button><button id="pm-save">另存为素材</button></div>
        </div>
      </div>
    </div>
    <div id="pm-status" role="status" aria-live="polite"></div>
    <div class="pm-panel pm-line pm-backup"><svg aria-hidden="true"><use href="#i-refresh"/></svg>
      <div><strong>媒体备份</strong><small>只恢复当前游戏目录的媒体文件，保留帧率设置和解锁记录。</small></div>
      <button id="pm-list" aria-expanded="false">查看恢复记录</button>
    </div>
    <div id="pm-rows" hidden></div>`;
  let kind='avatar',info={},busy=false,waiting=false,visible=false,drag=null,seq=0;
  const states={};
  // Only camp cards use a left-side composition.
  const leftRegion=k=>k==='camp';
  const fresh=(k=kind)=>({x:.5,y:.5,zoom:1,fit:leftRegion(k),wide:false,original:true,start:0,length:15});
  for(const key of Object.keys(specs)) states[key]=fresh(key);
  const state=()=>states[kind],canvas=$('canvas');
  let movie=$('movie');
  const notice=()=>isVideo()?'开始等待后，请在游戏相册中使用「智能成片」录制一段新视频。':'确认写入后将等待游戏退出，自动备份并写入脚本。';
  const patchPhrase='我已知晓随意安装补丁可能造成游戏异常，确认手动安装补丁';
  const typed=$('phrase');
  $('required').textContent=patchPhrase;
  for(const type of ['paste','drop'])typed.addEventListener(type,e=>e.preventDefault());
  typed.onbeforeinput=e=>{if(/Paste|Drop|Yank|ReplacementText/.test(e.inputType))e.preventDefault();};
  let dismiss;
  function promptMedia(title,body,ok='知道了',later='',allowClose=false,formatted=false,authorize=false){
    dismiss?.(false);
    const modal=$('modal'),prior=document.activeElement;
    $('title').textContent=title;window.dialogText.render($('body'),body,formatted||body===campGuide);
    $('ok').textContent=ok;$('later').textContent=later;$('later').hidden=!later;
    const force=$('close-game');force.hidden=!allowClose;
    modal.classList.toggle('camp-guide',body===campGuide);
    $('auth').hidden=!authorize;
    typed.value='';
    $('ok').disabled=authorize;
    typed.oninput=authorize?()=>{$('ok').disabled=typed.value!==patchPhrase;}:null;
    modal.hidden=false;
    $('body').tabIndex=$('body').scrollHeight>$('body').clientHeight?0:-1;
    return new Promise(resolve=>{
      dismiss=value=>{
        if(value && authorize && typed.value!==patchPhrase)return;
        if(value && authorize)value=typed.value;
        typed.oninput=null;typed.value='';$('auth').hidden=true;$('ok').disabled=false;
        modal.hidden=true;dismiss=null;modal.onkeydown=null;
        force.onclick=null;force.hidden=true;
        $('ok').onclick=$('later').onclick=null;prior?.focus();resolve(value);
      };
      force.onclick=()=>dismiss('close');
      $('ok').onclick=()=>dismiss(true);
      $('later').onclick=()=>dismiss(false);
      modal.onkeydown=e=>{
        if(e.key==='Escape'){e.stopPropagation();dismiss(false);}
        if(e.key==='Tab'){
          e.preventDefault();
          const buttons=[...modal.querySelectorAll('button:not(:disabled),input,[tabindex="0"]')].filter(b=>b.getClientRects().length);
          buttons[(buttons.indexOf(document.activeElement)+(e.shiftKey?-1:1)+buttons.length)%buttons.length].focus();
        }
      };
      (authorize?typed:later?$('later'):$('ok')).focus();
    });
  }
  window.launcher.onMediaProgress(phase=>{
    if(!busy||isVideo())return;
    dismiss?.(false);
    waiting=phase!=='writing';controls();
    if(phase==='waiting'){
      status('正在后台等待所有游戏客户端退出…');
      promptMedia('等待游戏退出','退出游戏后将自动备份并写入。也可以选择后台等待。\n> warn 点击**“帮我关闭游戏”**将立即强制结束所有安装目录下的游戏客户端和官方启动器，包括多开窗口。未保存的进度可能丢失。','后台等待','停止等待',true,true).then(ok=>{
        if(!waiting)return;
        if(ok==='close'){
          status('正在强制关闭游戏并检查剩余进程…');
          call('closeForWrite',{confirmed:true,expectedRoot:info.game}).catch(e=>{if(waiting)status(e.message,true);});
        }else if(!ok)call('cancelWait').catch(e=>status(e.message,true));
      });
    }else if(phase==='closeFailed'){
      const msg='仍检测到游戏进程，请手动关闭所有游戏客户端和官方启动器。确认全部退出后会自动继续写入。';
      status(msg,true);promptMedia('未能关闭全部游戏进程',msg);
    }else if(phase==='camera'){
      status('等待新头像照片，请在 15 分钟内进入游戏拍照。');
      promptMedia('请进入游戏拍照','头像脚本已就绪。请在 15 分钟内进入游戏，拍一张新照片。等启动器提示已替换后再上传。');
    }else status('正在备份并写入，请暂时不要启动游戏…');
  });
  function updatePatch(){
    const bar=$('patch'),text=$('patch-text'),apply=$('patch-apply'),restore=$('patch-restore');
    if(!bar)return;
    $('patch-kind').disabled=busy;
    const group=$('patch-kind').value==='avatar'?'avatar':'capture';
    const data=info.patches&&info.patches[group];
    const state=data?data.state:'unknown';
    let words,applyBlocked=true,restoreBlocked=true;
    if(info.deferred?.includes(group)){ words='等待退出游戏后自动还原'; }
    else if(!data && !info.patchError){ words='正在读取…'; }
    else if(info.patchError){ words='无法读取补丁状态：'+info.patchError; }
    else if(state==='original'){
      words='未安装'+(info.patches&&info.patches.gameRunning?'（游戏运行中，需完全退出游戏后安装）':'');
      applyBlocked=false;
    } else if(state==='patched'){ words='已安装'; restoreBlocked=false; }
    else if(state==='missing'){ words='当前游戏脚本版本不支持'; }
    else if(state==='shadowed'){words='检测到旧版完整包补丁，请先还原脚本';restoreBlocked=false;}
    else if(state==='partial'){ words='部分补丁状态异常，请先还原原版脚本'; restoreBlocked=false; }
    else { words='版本不匹配或状态异常，可尝试还原原版脚本'; restoreBlocked=false; }
    text.textContent=words;
    apply.dataset.blocked=String(applyBlocked);
    restore.dataset.blocked=String(restoreBlocked);
    apply.disabled=busy||applyBlocked;restore.disabled=busy||restoreBlocked;
  }
  const hasWait=()=>['avatar','video'].includes(kind);
  const isVideo=()=>kind==='video';
  const clamp=(x,min,max)=>Math.min(max,Math.max(min,x));
  const status=(text,bad=false)=>{ $('status').textContent=text;$('status').classList.toggle('pm-error',bad); };
  async function result(promise){
    const r=await promise;
    if(!r.ok) throw Error(r.error||'媒体操作失败');
    return r.data;
  }
  const call=(op,args)=>result(window.launcher.media(op,args));
  function controls(){
    const ready=!!state().file && $('decoding').hidden;
    for(const el of page.querySelectorAll('button,input')) el.disabled=busy||el.dataset.blocked==='true';
    for(const id of ['apply','save','manual','reset','zoom','fit','fill','wide']) $(id).disabled=busy||!ready;
    if(waiting) $('apply').disabled=false;
    $('original').disabled=busy||!info.encoder||!$('decoding').hidden;
    $('apply').textContent=waiting?'停止等待':busy?'处理中…':kind==='avatar'?(ready?'写入新照片':'请选择头像照片'):isVideo()?'等待新录像':kind==='camp'?'写入营地名片':'写入本地照片';
    $('manual').hidden=!hasWait();
    updatePatch();
  }
  function size(){
    const s=state(),[,w,h]=specs[kind];
    $('size').textContent=isVideo()&&s.original?(s.dimensions||movie.videoWidth?s.dimensions||movie.videoWidth+' × '+movie.videoHeight:'原片尺寸'):w+' × '+h;
    $('scale').textContent=Math.round(s.zoom*100)+'%';
    $('zoom').value=Math.round(s.zoom*100);
  }
  function layout(w,h){
    const s=state(),img=s.img;
    const area=s.wide?w:kind==='camp'?h*0.9735577:w;
    const scale=(s.fit?Math.min:Math.max)(area/img.width,h/img.height)*s.zoom;
    const iw=img.width*scale,ih=img.height*scale;
    return {x:(area-iw)*s.x,y:(h-ih)*s.y,iw,ih,area};
  }
  function paint(ctx,w,h,preview){
    const s=state(),box=layout(w,h);
    ctx.fillStyle='#152739';ctx.fillRect(0,0,w,h);
    ctx.imageSmoothingQuality='high';
    if(box.area<w || s.fit){
      const scale=Math.max(w/s.img.width,h/s.img.height)*1.15;
      const bw=s.img.width*scale,bh=s.img.height*scale;
      ctx.save();ctx.filter='blur('+Math.ceil(w/50)+'px)';
      ctx.drawImage(s.img,(w-bw)/2,(h-bh)/2,bw,bh);ctx.restore();
    }
    ctx.save();ctx.beginPath();ctx.rect(0,0,box.area,h);ctx.clip();
    ctx.drawImage(s.img,box.x,box.y,box.iw,box.ih);
    ctx.restore();
    if(preview&&box.area<w){
      ctx.setLineDash([6,5]);ctx.strokeStyle='white';ctx.beginPath();ctx.moveTo(box.area,0);ctx.lineTo(box.area,h);ctx.stroke();
    }
  }
  function redraw(){
    size();
    if(!visible)return;
    if(isVideo())return;
    const active=state().wide?'wide':state().fit?'fit':'fill';
    for(const id of ['fit','fill','wide']) $(id).setAttribute('aria-pressed',String(id===active));
    if(leftRegion(kind)) $('tip').textContent=campDelay+' '+(state().wide?'全幅按 16∶9 裁剪，游戏界面可能遮住右侧。':
      '营地名片预计显示虚线左侧。虚线不会写入图片。');
    if(!state().img)return;
    const w=kind==='avatar'?720:1280,h=720;
    canvas.width=w;canvas.height=h;
    const bg=$('backdrop');
    if(kind==='avatar'){
      bg.width=1280;bg.height=720;
      const b=layout(720,720);
      bg.getContext('2d').drawImage(state().img,280+b.x,b.y,b.iw,b.ih);
    }
    paint(canvas.getContext('2d'),w,h,true);
    const frame=$('frame'),ratio=w/h;
    const width=Math.min(frame.clientWidth,frame.clientHeight*ratio);
    $('backdrop').style.width=(width*16/9)+'px';$('backdrop').style.left=((frame.clientWidth-width*16/9)/2)+'px';
    canvas.style.width=width+'px';canvas.style.height=width/ratio+'px';
  }
  function reset(){
    const s=state(),duration=s.duration;Object.assign(s,fresh());s.asset=null;
    if(isVideo()){if(!s.poster)movie.currentTime=0;s.original=/\.mp4$/i.test(s.file.name);s.length=Math.min(15,duration||15);}
    show();
  }
  function show(){
    const s=state(),v=isVideo();
    page.dataset.kind=kind;
    $('video-guide').hidden=!v;
    $('permission').textContent=campPermission;
    $('permission').hidden=kind!=='camp';
    for(const el of page.querySelectorAll('[data-kind]'))el.setAttribute('aria-pressed',String(el.dataset.kind===kind));
    $('choose').textContent=v?'选择视频':'选择图片';
    $('empty').querySelector('b').textContent=v?'选择主页视频':'选择'+specs[kind][0]+'图片';
    $('empty').querySelector('small').textContent=v?(info.encoder?'MP4、MOV、M4V':'MP4 原片'):'JPG、PNG · 可拖入图片';
    $('name').textContent=s.file?.name||'尚未选择素材';$('name').title=s.file?.name||'';
    $('image').hidden=v;$('video').hidden=!v;$('camp').hidden=v;$('wide').hidden=!leftRegion(kind);$('fill').textContent=leftRegion(kind)?'铺满左侧':kind==='photo'?'铺满全幅':'铺满方框';
    $('backdrop').hidden=kind!=='avatar'||!s.img;
    $('empty').hidden=!!s.file;canvas.hidden=!s.img||v;movie.hidden=!v||!s.file;
    $('input').accept=v?(info.encoder?'.mp4,.mov,.m4v':'.mp4'):'.jpg,.jpeg,.png';
    $('original').checked=s.original;$('trim').hidden=s.original;
    $('start').value=s.start;$('length').value=s.length;
    $('codec').textContent=info.encoder?(s.original?'按原片比例复制，预览黑边不会写入。':'选段将等比缩放至 16∶9，空白处补黑边。'):'未安装转码组件，可直接使用 MP4 原片。';
    $('tip').textContent={avatar:'方形裁剪 · 拖动调整位置，滚轮缩放',photo:'16∶9 全幅预览 · 拖动调整位置，滚轮缩放',camp:'虚线左侧为预计可见区域，遮罩不会写入图片。',video:'开始等待新录像前，请确认素材预览。'}[kind];
    if(v&&s.poster)$('tip').textContent='当前编码仅支持首帧预览。可取消保留原片，转为 H.264。';
    redraw();controls();
  }
  function decoding(active){
    $('decoding').hidden=!active;
    $('frame').setAttribute('aria-busy',String(active));
    controls();
  }
  async function choose(file){
    if(!file||busy)return;
    const v=isVideo(),k=kind;
    if(!file.size||file.size>512*1024*1024||!(v?(info.encoder?/\.(mp4|mov|m4v)$/i:/\.mp4$/i):/\.(jpe?g|png)$/i).test(file.name))
      return status('请检查文件格式，大小不能超过 512 MiB。',true);
    const token=++seq;
    let url,probe;
    try{
      const s=fresh();s.file=file;
      if(v){
        url=URL.createObjectURL(file);
        movie.pause();decoding(true);status('正在读取视频并准备首帧预览…');
        probe=document.createElement('video');
        probe.preload='auto';
        try{
          const playable=await new Promise(resolve=>{
            const done=value=>{clearTimeout(timeout);resolve(value);};
            const timeout=setTimeout(()=>done(false),5000);
            const check=()=>{if(probe.videoWidth && probe.videoHeight && Number.isFinite(probe.duration) && probe.duration>0 && probe.readyState>=2)done(true);};
            probe.onloadedmetadata=probe.ondurationchange=probe.onloadeddata=probe.onresize=check;
            probe.onerror=()=>done(false);probe.src=url;
          });
          if(token!==seq)return;
          if(playable) s.duration=probe.duration;
          else{
            if(!info.encoder)throw Error('预览器无法读取视频画面或时长，且未安装备用解码组件。');
            status('正在使用备用解码器读取视频…');
            const meta=await result(window.launcher.mediaVideo(file,{probe:true}));
            if(token!==seq)return;
            s.duration=meta.duration;s.dimensions=meta.dimensions;
            URL.revokeObjectURL(url);
            url=URL.createObjectURL(new Blob([meta.image],{type:'image/jpeg'}));
            const poster=new Image();poster.src=url;await poster.decode();
            probe.removeAttribute('src');probe.poster=url;probe.load();
            s.poster=true;
          }
        }finally{probe.onloadedmetadata=probe.ondurationchange=probe.onloadeddata=probe.onresize=probe.onerror=null;}
        s.length=Math.min(15,s.duration||15);s.original=/\.mp4$/i.test(file.name);
      }else{
        s.img=await createImageBitmap(file,{imageOrientation:'from-image'});
      }
      if(token!==seq){s.img?.close();return;}
      states[k].img?.close();states[k]=s;
      if(v){
        movie.pause();
        if(movie.src)URL.revokeObjectURL(movie.src);
        if(movie.poster)URL.revokeObjectURL(movie.poster);
        // Keep the already decoded frame instead of opening the file again.
        probe.id=movie.id;probe.controls=!s.poster;probe.playsInline=true;
        probe.ontimeupdate=movie.ontimeupdate;
        movie.replaceWith(probe);movie=probe;url=null;
      }
      status(notice());
      show();
    }catch(e){if(token===seq)status(e.message,true);}
    finally{
      if(url)URL.revokeObjectURL(url);
      if(v&&token===seq)decoding(false);
    }
  }
  async function asset(){
    const s=state(),[,w,h]=specs[kind];
    if(s.asset)return s.asset;
    if(isVideo()){
      if(!s.original&&(s.start<0||s.length<=0||(s.duration && s.start+s.length>s.duration+.01)))throw Error('选段超出视频时长，请调整。');
      return s.asset=await result(window.launcher.mediaVideo(s.file,{original:s.original,start:s.start,duration:s.length}));
    }
    const out=document.createElement('canvas');out.width=w;out.height=h;
    paint(out.getContext('2d'),w,h,false);
    const blob=await new Promise(ok=>out.toBlob(ok,'image/jpeg',.98));
    if(!blob)throw Error('无法生成 JPEG，请更换图片');
    return s.asset=await call('image',{kind,bytes:new Uint8Array(await blob.arrayBuffer())});
  }

  async function refresh(){
    const rows=await call('list');
    $('rows').replaceChildren();
    if(!rows.length)$('rows').textContent='当前安装没有待恢复的媒体。';
    for(const row of rows){
      const line=document.createElement('div'),text=document.createElement('span'),btn=document.createElement('button');
      line.className='pm-line';
      text.textContent=specs[row.kind][0]+' · '+new Date(row.time).toLocaleString()+' · '+row.file+(row.copies===3?'（三处同步）':row.paired?'（含关联副本）':['photo','camp'].includes(row.kind)?'（旧版单文件，请先恢复）':'');
      btn.textContent='恢复备份';
      btn.onclick=()=>perform('restore',row.id,row.kind);
      line.append(text);
      if(row.kind!=='video'){
        const done=document.createElement('button');
        done.textContent=row.kind==='camp'?campDone:'已上传';done.onclick=()=>perform('uploaded',row.id,row.kind);line.append(done);
      }
      line.append(btn);$('rows').append(line);
    }
    $('list').textContent=$('rows').hidden?'查看恢复记录'+(rows.length?'（'+rows.length+'）':''):'收起记录';
    controls();
  }
  async function complete(id,recordKind=kind){
    const retained=recordKind==='camp'?'恢复不会撤销游戏内的名片更新。'+campDelay:'游戏内已上传的内容不会改变。';
    let restored=await call('restore',{id,confirmed:true});
    while(restored.needsExit){
      const close=await promptMedia('游戏仍在运行','> warn 点击**“确认恢复原版”**，启动器将立即强制结束所有安装目录下的游戏客户端和官方启动器，包括多开窗口。未保存的进度可能丢失。\n确认游戏退出后，将自动恢复原版备份。'+retained,'确认恢复原版','我自行退出',false,true);
      status(close?'正在关闭游戏并恢复原版备份…':'等待退出游戏后自动恢复原版备份…');
      restored=await call('restore',{id,confirmed:true,closeToken:restored.token,waitForExitOnly:!close});
    }
    const msg=restored.closeFailed?'仍检测到游戏进程，请手动关闭所有游戏客户端和官方启动器。原版尚未恢复，启动器将在游戏退出后自动重试。':restored.deferred?'请退出所有游戏客户端和官方启动器，保持画质启动器运行。检测到退出后将自动恢复原版备份。':'已恢复原版备份。'+retained;
    status(msg);
    await promptMedia(restored.closeFailed?'未能关闭全部游戏进程':restored.deferred?'等待退出游戏后恢复原版':'恢复完成',msg);
    info=await call('info');show();await refresh();
  }
  async function perform(action,id,recordKind){
    if(busy)return;
    busy=true;controls();
    try{
      if(action==='restore'||action==='uploaded'){
        if(action==='uploaded'||await promptMedia('恢复本地备份？','将恢复写入前的文件。游戏内已提交的内容会保留。','恢复备份','取消'))await complete(id,recordKind);
        return;
      }
      if(action!=='save'&&!isVideo()&&!await promptMedia('请先退出游戏客户端',(kind==='camp'?'> warn **'+campPermission+'**'+'\n\n':'')+'请退出所有游戏客户端和官方启动器。确认后，画质启动器会在后台检测退出状态，自动备份并写入'+specs[kind][0]+'脚本。写入期间请勿启动游戏。','备份并写入','取消',false,true))return;
      status('正在准备素材…');
      const item=await asset();
      if(action==='save'){
        const out=await call('exportAsset',{id:item.id,kind});
        status(out?'已保存到 '+out.output:'已取消另存');return;
      }
      const waitForNew=action==='apply'&&hasWait();
      const expectedRoot=info.game;
      let videoToken;
      if(isVideo()){
        status(waitForNew?'请确认录像替换操作。':'请选择要替换的本地录像。');
        const target=await call('videoTarget',{id:item.id,expectedRoot,waitForNew});
        if(!target){status('已取消选择。');return;}
        const body=waitForNew
          ?'启动器会备份现有录像，临时切换录像目录。\n\n请在 15 分钟内进入游戏相册，用「智能成片」录制一段新视频。替换完成后，请在游戏内确认预览再上传。'
          :'启动器会先备份下方录像，再用所选视频替换它。你可以在「媒体备份」中恢复原录像。';
        if(!await promptMedia(waitForNew?'等待下一段新录像？':'替换这段本地录像？',body+'\n\n'+target.path,
          waitForNew?'开始录像替换':'备份并替换','取消')){status('已取消替换。');return;}
        videoToken=target.token;
      }
      waiting=waitForNew&&isVideo();controls();
      status(waiting?'请在 15 分钟内回到游戏录制一段新视频。':'正在检查写入条件…');
      const r=await call('apply',{id:item.id,kind,waitForNew,expectedRoot,videoToken,confirmed:true});
      waiting=false;dismiss?.(false);controls();
      if(r&&!isVideo()){
        const msg=kind==='camp'?campGuide:(kind==='avatar'?'头像照片已替换，请在游戏内确认预览并上传。':'请进入游戏拍照，确认预览后上传。')+'\n上传成功后，请先关闭游戏，再点击“已上传”恢复原版备份。游戏内已上传的内容不会改变。\n即使未上传或上传失败，也请恢复原版。';
        status(kind==='camp'?'请在市政厅生成营地名片，再在新界面点击「设置为新名片」。'+campDelay:msg);
        if(await promptMedia(specs[kind][0]+'已写入',msg,kind==='camp'?campDone:'已上传','稍后确认'))return await complete(r.id);
        status(kind==='camp'?'请在市政厅的营地管理沙盘中选择「营地外观」，点击营地雕像，点击右下角「生成营地名片」，再在新界面点击「设置为新名片」。看到“营地名片已更新”后退出游戏，在媒体备份中恢复原版。'+campDelay:'原版尚未恢复。结束本轮操作后，请关闭游戏，在媒体备份中点击“已上传”或“恢复备份”。');
        $('rows').hidden=false;$('list').setAttribute('aria-expanded','true');
      }else status(r?'已完成录像替换，请在游戏内确认预览。':'已取消替换。');
      await refresh();
      info=await call('info');show();
    }catch(e){
      waiting=false;dismiss?.(false);status(e.message,true);
      if(!visible)await promptMedia('个性化任务已停止',e.message);
      try{info=await call('info');show();await refresh();}catch(err){status(e.message+' '+err.message,true);}
    }
    finally{busy=waiting=false;controls();}
  }
  async function patchAction(op){
    if(busy)return;
    busy=true;controls();
    try{
      const kind=$('patch-kind').value,expectedRoot=info.game;
      let authorization;
      if(op==='patchApply'){
        const label=$('patch-kind').selectedOptions[0].textContent;
        authorization=await promptMedia('确认手动安装补丁？','> warn 使用对应功能时会自动安装补丁，无需手动安装。随意安装可能造成游戏运行异常。\n目标：**'+label+'**。请先完全退出游戏客户端和官方启动器。','确定并手动安装','取消',false,true,true);
        if(!authorization)return;
      }else if(!await promptMedia('手动还原脚本？','请先退出游戏客户端和官方启动器。手动操作只修改所选脚本，不处理媒体文件。','继续','取消'))return;
      const r=await call(op,{kind,expectedRoot,authorization});
      status(r&&r.state==='patched'?'已安装游戏脚本补丁。':r&&r.state==='original'?'已还原游戏脚本补丁。':'已更新游戏脚本补丁。');
      info=await call('info');show();
    }catch(e){await promptMedia('脚本操作未完成',e.message);}
    finally{busy=false;controls();}
  }
  $('patch-kind').onchange=updatePatch;
  $('patch').closest('details').addEventListener('toggle',async e=>{
    if(!e.target.open||busy)return;
    try{const r=await call('info');if(!busy){info=r;updatePatch();}}
    catch(err){$('patch-text').textContent=err.message;}
  });
  $('patch-apply').onclick=()=>patchAction('patchApply');
  $('patch-restore').onclick=()=>patchAction('patchRestore');
  $('list').onclick=()=>{
    $('rows').hidden=!$('rows').hidden;$('list').setAttribute('aria-expanded',String(!$('rows').hidden));
    refresh().then(()=>{if(!$('rows').hidden)$('rows').scrollIntoView({block:'nearest'});}).catch(e=>status(e.message,true));
  };
  $('apply').onclick=()=>waiting?call('cancelWait').catch(e=>status(e.message,true)):perform('apply');
  $('save').onclick=()=>perform('save');$('manual').onclick=()=>perform('manual');
  $('reset').onclick=reset;
  $('empty').onclick=$('choose').onclick=()=>$('input').click();
  $('input').onchange=e=>{choose(e.target.files[0]);e.target.value='';};
  $('frame').ondragover=e=>e.preventDefault();
  $('frame').ondrop=e=>{e.preventDefault();choose(e.dataTransfer.files[0]);};
  for(const el of page.querySelectorAll('[data-kind]'))el.onclick=()=>{
    if(busy||kind===el.dataset.kind)return;
    ++seq;decoding(false);movie.pause();kind=el.dataset.kind;status(notice());show();
  };
  function change(props){if(busy)return;Object.assign(state(),props,{asset:null});redraw();}
  $('zoom').oninput=e=>change({zoom:Number(e.target.value)/100});
  $('fit').onclick=()=>change({wide:false,fit:true,x:.5,y:.5,zoom:1});
  $('fill').onclick=()=>change({wide:false,fit:false,x:.5,y:.5,zoom:1});
  $('wide').onclick=()=>change({wide:true,fit:false,x:.5,y:.5,zoom:1});
  $('original').onchange=e=>{
    if(e.target.checked&&state().file&&!/\.mp4$/i.test(state().file.name)){e.target.checked=false;status('原片模式仅支持 MP4',true);return;}
    change({original:e.target.checked});show();
  };
  for(const id of ['start','length'])$(id).oninput=e=>{
    change({[id]:Number(e.target.value)});
    if(id==='start'&&state().file&&!state().poster)movie.currentTime=state().start;
  };
  movie.onloadedmetadata=size;
  movie.ontimeupdate=()=>{if(isVideo()&&!state().original&&!movie.paused&&movie.currentTime>=state().start+state().length){movie.pause();movie.currentTime=state().start;}};
  canvas.onwheel=e=>{e.preventDefault();change({zoom:clamp(state().zoom-Math.sign(e.deltaY)*.05,1,4)});};
  canvas.onpointerdown=e=>{
    if(busy)return;
    canvas.setPointerCapture(e.pointerId);
    drag={px:e.clientX,py:e.clientY,x:state().x,y:state().y,...{box:layout(canvas.width,canvas.height)}};
  };
  canvas.onpointermove=e=>{
    if(!drag||!canvas.hasPointerCapture(e.pointerId))return;
    const {box,x,y,px,py}=drag;
    change({x:clamp(x+(e.clientX-px)*canvas.width/canvas.clientWidth/(box.area-box.iw||Infinity),0,1),
      y:clamp(y+(e.clientY-py)*canvas.height/canvas.clientHeight/(canvas.height-box.ih||Infinity),0,1)});
  };
  canvas.onlostpointercapture=()=>{drag=null;};
  canvas.onkeydown=e=>{
    if(!e.key.startsWith('Arrow'))return;e.preventDefault();
    const s=state();change({x:clamp(s.x+({ArrowLeft:.01,ArrowRight:-.01}[e.key]||0),0,1),
      y:clamp(s.y+({ArrowUp:.01,ArrowDown:-.01}[e.key]||0),0,1)});
  };
  new ResizeObserver(redraw).observe($('frame'));
  setInterval(async()=>{
    if(!visible || busy || !info.deferred?.length) return;
    try{
      const next=await call('info');
      if(visible && !busy && next.game===info.game){
        info=next;show();
        if(!info.deferred?.length){await refresh();status('已恢复原版备份。游戏内已提交的内容不会改变。');}
      }
    }catch(e){status(e.message,true);}
  },12000);
  window.mediaViewChanged=active=>{
    visible=active;
    if(!active){++seq;decoding(false);movie.pause();if(waiting&&isVideo())call('cancelWait').catch(()=>{});return;}
    show();if(busy)return;
    call('info').then(r=>{
      if(busy)return;
      info=r;show();
      const patched=['avatar','capture'].some(g=>r.patches&&r.patches[g]&&r.patches[g].state==='patched');
      if(!busy && !state().file)status(r.layout==='sample'||patched?'已识别本地媒体模块。游戏内显示效果请以提交前的预览为准。':'当前包体未匹配已审查的样本。可编辑、导出素材，游戏实际读取情况未知。');
      return refresh();
    }).catch(e=>status(e.message,true));
  };
})();
