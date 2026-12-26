'use strict';
(()=>{
  const part=id=>document.getElementById('dev'+id);
  const modal=part('Modal'),details=part('Details'),check=part('Check');
  let request=0,pending=false;
  const names={backend:'后台组件',renderer:'启动器界面',updater:'更新器'};
  function close(){
    modal.hidden=true;
    details.focus();
  }
  async function refresh(force=false){
    if(pending)return;
    const seq=++request;
    pending=force;
    if(force){check.disabled=true;part('Status').textContent='正在检查两个热更新通道…';}
    try{
      const data=await window.launcher.hotfixDetails?.(force);
      if(request!==seq)return;
      if(!data?.items)throw Error(data?.error||'当前版本不支持检查组件热更新。');
      const when=data.checkedAt?'上次检查 '+new Date(data.checkedAt).toLocaleString('zh-CN'):'本次启动后尚未检查';
      const label=data.sequence?'#'+data.sequence:'内置版本';
      part('Sequence').hidden=!label;
      part('Sequence').textContent=label;
      part('Status').textContent=data.error?'检查未完成，请查看详情':data.checking?'正在检查热更新…':
        when+(data.changed?' · 已更新':data.checkedAt?' · 检查完成':'');
      part('Title').textContent='组件热更新 '+label;
      part('Time').textContent=when+(data.source?' · '+data.source:'');
      part('Version').textContent='启动器 v'+data.version;
      part('Items').replaceChildren();
      for(const entry of data.items){
        const row=document.createElement('div'),name=document.createElement('b'),rev=document.createElement('span'),state=document.createElement('span');
        name.textContent=names[entry.id];
        rev.textContent=(entry.builtin?'内置':'')+(entry.revision?'修订 '+entry.revision:'版本');
        if(entry.sequence)rev.textContent+=' · #'+entry.sequence;
        state.textContent=entry.state;
        row.append(name,rev,state);part('Items').append(row);
      }
      part('Message').textContent=data.error||((data.latest?'已验证组件清单 #'+data.latest+'，':'')+'更新器清单'+(data.updaterSequence?' #'+data.updaterSequence:'暂无记录')+'。检查两个通道时会自动下载并校验适用的更新。');
    }catch(e){
      if(seq===request)part('Status').textContent=part('Message').textContent=e.message;
    }finally{
      if(seq===request){pending=false;check.disabled=false;part('ModalCheck').disabled=false;}
    }
  }
  details.closest('details').addEventListener('toggle',e=>{if(e.target.open)refresh();});
  details.onclick=()=>{modal.hidden=false;part('Close').focus();refresh();};
  check.onclick=()=>{part('ModalCheck').disabled=true;refresh(true);};
  part('ModalCheck').onclick=()=>{close();check.click();};
  part('Close').onclick=close;
  modal.onkeydown=e=>{
    if(e.key==='Escape')close();
    if(e.key==='Tab'){e.preventDefault();(document.activeElement===part('Close')&&!pending?part('ModalCheck'):part('Close')).focus();}
  };
  window.launcher.onHotfixProgress?.(jobs=>{
    if(!pending && jobs.some(j=>j.finished) && details.closest('details').open)setTimeout(()=>refresh(),250);
  });
})();