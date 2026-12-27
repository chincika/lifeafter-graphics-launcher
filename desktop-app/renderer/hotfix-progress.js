'use strict';
(() => {
  if (!window.launcher?.onHotfixProgress) return;
  const part = id => document.getElementById('hf'+id);
  const modal=part('Modal'), ok=part('OK'), more=part('More');
  const names={backend:'后台组件',renderer:'启动器界面',updater:'更新器'};
  const titles={prepare:'正在准备热更新',download:'正在下载热更新',verify:'正在校验文件',apply:'正在应用更新',failed:'热更新未完成'};
  const otherDialogs=[...document.querySelectorAll('.modal-backdrop')].filter(el=>el!==modal);
  let jobs=[], current, previous;
  function show(){
    const job=jobs.find(j=>j.key===current?.key)||jobs[0];
    if(!job || otherDialogs.some(el=>!el.hidden)){
      if(!modal.hidden){
        modal.hidden=true;
        if(!job) previous?.focus();
      }
      current=null;
      return;
    }
    const first=job.key!==current?.key;
    const transition=first || current.finished!==job.finished;
    if(modal.hidden)previous=document.activeElement;
    modal.hidden=false;
    current=job;
    const done=job.phase==='done', failed=job.phase==='failed';
    modal.dataset.phase=job.phase;
    part('Label').textContent=job.profile==='updater'?'更新器热更新':'组件热更新';
    part('Number').textContent='#'+job.sequence;
    modal.querySelector('use').setAttribute('href',done?'#i-check':failed?'#i-info':'#i-refresh');
    const title=done?(job.background?'后台热更新已完成':'热更新已完成'):titles[job.phase];
    if(part('Title').textContent!==title)part('Title').textContent=title;
    part('Summary').hidden=!job.finished;
    part('Progress').hidden=job.finished;
    part('Items').hidden=!done;
    more.hidden=!job.finished;
    ok.textContent=job.finished?'知道了':'转入后台';
    if(transition){
      part('Details').hidden=true;
      more.textContent='查看详情';
      more.setAttribute('aria-expanded','false');
    }
    if(!job.finished){
      const value=job.total?Math.floor(100*job.bytes/job.total):0;
      part('Current').textContent=names[job.items[job.index].id]+' · 第 '+(job.index+1)+' 项，共 '+job.items.length+' 项';
      const speed=job.phase==='download'?formatDownloadSpeed(job.bytesPerSecond):'';
      part('Percent').textContent=[speed,job.total?value+'%':''].filter(Boolean).join(' · ');
      part('Track').hidden=!job.total;
      part('Track').setAttribute('aria-valuenow',value);
      part('Track').firstElementChild.style.width=value+'%';
      const step=job.phase==='apply'?2:job.phase==='verify'?1:0;
      [...part('Steps').children].forEach((el,i)=>el.classList.toggle('hf-active',i===step));
      part('Steps').firstElementChild.textContent=job.phase==='prepare'?'准备中':step===0?'下载中':'下载';
    }else{
      part('Summary').textContent=failed?'本次热更新未能完成，请查看详情。':
        job.background?'启动器在后台运行期间已静默完成热更新。':'组件已通过校验，生效时间如下。';
      part('Items').replaceChildren();
      if(done) for(const item of job.items){
        const row=document.createElement('div'), label=document.createElement('span'), state=document.createElement('span');
        label.textContent=names[item.id];
        const restart=item.id==='renderer', deferred=item.id==='updater'&&job.deferred;
        state.textContent=restart?'下次启动时生效':deferred?'空闲时生效':item.action==='disable'?'已切回内置版本':'已生效';
        if(!restart&&!deferred)state.className='hf-live';
        row.append(label,state);part('Items').append(row);
      }
      part('Details').textContent=job.items.map(item=>names[item.id]+' · 修订 '+item.revision+' · '+(item.action==='disable'?'停用热修复':item.size.toLocaleString()+' 字节')).join('\n')+(failed?'\n'+(job.error||'请稍后重试。'):'');
    }
    if(first)ok.focus();
  }
  more.onclick=()=>{
    const detail=part('Details');
    detail.hidden=!detail.hidden;
    more.setAttribute('aria-expanded',String(!detail.hidden));
    more.textContent=detail.hidden?'查看详情':'收起详情';
  };
  ok.onclick=()=>{
    if(current)window.launcher.hotfixAction(current.key,current.finished?'dismiss':'background');
  };
  modal.onkeydown=e=>{
    if(e.key==='Escape'){e.preventDefault();ok.click();}
    if(e.key==='Tab'){e.preventDefault();(!more.hidden&&document.activeElement===ok?more:ok).focus();}
  };
  const watch=new MutationObserver(show);
  for(const el of otherDialogs) watch.observe(el,{attributes:true,attributeFilter:['hidden']});
  window.launcher.onHotfixProgress(value=>{jobs=value;show();});
})();