//! Portable handoff integrated under the existing trusted installer supervisor.
//! Uses its process/event helpers and shared HANDOFF, not a second exit controller.
use super::*;
use super::super::portable::{Prepared,MAIN};
const PORTABLE_MODE:&str="--v5-portable-update-worker";
const HEALTH_MODE:&str="--v5-portable-health";
fn root_for_current()->R<PathBuf>{
 if !crate::PORTABLE||test(){return Err(error("不是可升级的 V5 便携版"))}
 let exe=std::env::current_exe()?;if exe.file_name().and_then(|n|n.to_str())!=Some(MAIN){return Err(error("便携启动器文件名不符合正式协议"))}
 let root=exe.parent().ok_or("便携目录无效")?.to_owned();chain(&root)?;Ok(root)
}
fn current()->R<Identity>{
 let root=root_for_current()?;let exe=root.join(MAIN);let (_,sha,_)=read_locked(&exe,MAX_PACKAGE)?;
 Ok(Identity{root,exe,version:VERSION.into(),sha})
}
fn path_for(i:&Identity,id:&str)->PathBuf{i.root.join("data").join("portable-update").join(id)}
fn asset_path(i:&Identity,a:&V)->R<PathBuf>{
 let ver=a["version"].as_str().filter(|s|stable(s).is_some()).ok_or("无正式V5便携版本")?;
 let name=format!("LifeAfterLauncher-Portable-{ver}.zip");
 if a["name"]!=name||a["kind"]!="portable"||!a["size"].as_u64().is_some_and(|x|(1024..=192*1024*1024).contains(&x))||!a["digest"].as_str().is_some_and(digest){return Err(error("便携包元数据无效"))}
 let p=i.root.join("data").join("downloads").join(name);ordinary(&p,false)?;chain(p.parent().unwrap())?;
 if fs::metadata(&p)?.len()!=a["size"].as_u64().unwrap(){return Err(error("便携包长度不符"))}
 Ok(p)
}
fn latest()->R{
 let list=super::super::official_releases()?;
 let (v,r)=super::super::release_notice08::pick_release(&list).ok_or("无正式 V5 发行版")?;
 super::super::verified_asset_for(&v,r,"portable").filter(|a| a["size"].as_u64().is_some_and(|n|n<=192*1024*1024)).ok_or_else(||error("没有可验证的V5便携包"))
}
pub(super) fn prepare(a:&V,downloaded:&Path)->R<()>{
 let i=current()?;
 if stable(a["version"].as_str().unwrap_or("")).is_none_or(|v|v<=Version::parse(VERSION).unwrap()){return Err(error("便携包不是更新版本"))}
 let expected=asset_path(&i,a)?;if !same(&expected,downloaded){return Err(error("便携包位置无效"))}
 let mut pending=HANDOFF.lock().unwrap();if pending.is_some(){return Err(error("已有升级交接任务"))}
 let id=uuid::Uuid::new_v4().to_string();let dir=path_for(&i,&id);make_dir(&dir)?;
 let worker=dir.join("worker.exe");if worker.exists(){return Err(error("工作器目录占用"))}
 let (_source,sha,_)=read_locked(&i.exe,MAX_PACKAGE)?;if sha!=i.sha{return Err(error("原便携程序变化"))}
 fs::copy(&i.exe,&worker)?;
 let (_worker_lock,copy_sha,_)=read_locked(&worker,MAX_PACKAGE)?;if copy_sha!=i.sha{return Err(error("工作器摘要不匹配"))}
 let req=json!({"id":id,"asset":a,"parentPid":std::process::id(),"parentCreated":creation(unsafe{GetCurrentProcess()})?,"oldSHA256":i.sha});
 write_json(&dir.join("request.json"),&req)?;
 let ready=new_event(&id,"ready")?;let commit=new_event(&id,"commit")?;let abort=new_event(&id,"abort")?;
 let mut child=Command::new(&worker).arg(PORTABLE_MODE).arg(&id).current_dir(&dir).creation_flags(0x00000008|0x00000200|0x01000000).spawn()?;
 let deadline=std::time::Instant::now()+Duration::from_secs(60);
 while !signaled(&ready){
  if child.try_wait()?.is_some(){return Err(error("便携工作器未就绪，启动器保持打开"))}
  if std::time::Instant::now()>=deadline{let _=signal(&abort);return Err(error("便携工作器未确认就绪，启动器保持打开"))}
  thread::sleep(Duration::from_millis(100));
 }
 if child.try_wait()?.is_some(){return Err(error("便携工作器提前退出"))}
 *pending=Some(Handoff{child:child.into(),ready,commit,abort,committed:false});Ok(())
}
fn worker_identity(id:&str)->R<Identity>{
 if !crate::PORTABLE||test()||!token(id){return Err(error("无效便携工作器"))}
 let worker=std::env::current_exe()?;
 let root=worker.ancestors().nth(4).ok_or("便携工作器路径无效")?.to_owned();
 chain(&root)?;
 let exe=root.join(MAIN);let (_,sha,_)=read_locked(&exe,MAX_PACKAGE)?;
 let i=Identity{root,exe,version:VERSION.into(),sha};
 if !same(&worker,&path_for(&i,id).join("worker.exe")){return Err(error("便携工作器位置无效"))}
 let (_,actual,_)=read_locked(&worker,MAX_PACKAGE)?;if actual!=i.sha{return Err(error("便携工作器与原启动器不一致"))}
 Ok(i)
}
fn restart_old(i:&Identity)->R<()>{
 let (locked,sha,_)=read_locked(&i.exe,MAX_PACKAGE)?;
 if sha!=i.sha{return Err(error("旧版摘要不符，不自动启动"))}
 let _child=Command::new(&i.exe).current_dir(&i.root).spawn()?;drop(locked);Ok(())
}
fn restart_new(i:&Identity,p:&Prepared,id:&str,version:&str)->R<Child>{
 let h=new_event(id,"portable-health")?;
 let target=p.executable();
 // New EXE digest was verified after the transaction. Re-open with no write/delete
 // sharing through CreateProcess. The expected digest comes from the pinned ZIP.
 let (locked,sha,_)=read_locked(&target,MAX_PACKAGE)?;
 if sha!=p.executable_digest(){return Err(error("便携新程序摘要不符"))}
 let mut child=Command::new(&target).args([HEALTH_MODE,id,version]).current_dir(&i.root).spawn()?;
 drop(locked);
 let deadline=std::time::Instant::now()+Duration::from_secs(35);
 loop{
  if let Some(s)=child.try_wait()?{return Err(format!("新便携版未确认启动：{s}").into())}
  if signaled(&h){
   thread::sleep(Duration::from_millis(750));
   if child.try_wait()?.is_none(){return Ok(child)}
   return Err(error("新便携版确认后提前退出"));
  }
  if std::time::Instant::now()>=deadline{
   // Exact child handle only, never PID lookup or other launcher termination.
   child.kill()?;let _=child.wait()?;return Err(error("新便携版没有确认正常启动"));
  }
  thread::sleep(Duration::from_millis(50));
 }
}
fn worker(id:&str)->R<()>{
 let i=worker_identity(id)?;let dir=path_for(&i,id);
 let q=read_json(&dir.join("request.json"))?;
 if q["id"]!=id||q["oldSHA256"]!=i.sha{return Err(error("便携交接标识不匹配"))}
 let a=q["asset"].clone();
 if latest()?!=a{return Err(error("官方便携发行元数据变化"))}
 let p=asset_path(&i,&a)?;
 let parent=process(u32::try_from(q["parentPid"].as_u64().ok_or("无父进程")?)?)?;
 if !running(&parent)||creation(parent.raw())?!=q["parentCreated"].as_u64().ok_or("缺少父进程时间")?||!same(&image(parent.raw())?,&i.exe){return Err(error("便携父进程身份变化"))}
 let ready=open_event(id,"ready")?;let commit=open_event(id,"commit")?;let abort=open_event(id,"abort")?;
 let v=a["version"].as_str().unwrap();
 let policy=i.root.join("data").join("feed-0.json");
 if policy.exists(){
   ordinary(&policy,false)?;chain(policy.parent().unwrap())?;
   let f=fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&policy)?;
   if f.metadata()?.len()>8_388_608{return Err(error("安全策略缓存超限"))}
   let mut data=Vec::new();f.take(8_388_609).read_to_end(&mut data)?;
   if data.len()>8_388_608{return Err(error("安全策略缓存超限"))}
   let q:V=serde_json::from_slice(&data)?;
   if !super::super::policy_allows(&Version::parse(v)?,&super::super::verify(&q["envelope"],0)?,&Version::parse(v)?,0){return Err(error("便携发行版不满足签名安全策略"))}
 }
 let mut prepared=Prepared::prepare(&i.root,&p,a["digest"].as_str().unwrap(),v)?;
 write_json(&dir.join("stage.json"),&json!({"stage":prepared.stage_dir().file_name().unwrap().to_string_lossy(),"version":v,"sha":a["digest"]}))?;
 if signaled(&abort)||!running(&parent){return Err(error("便携交接已取消"))}

 result(&i,id,v,"waiting","便携工作器已验证下载包及原进程，等待用户确认退出")?;
 signal(&ready)?;
 let deadline=std::time::Instant::now()+Duration::from_millis(WAIT_MS as u64);
 while !signaled(&commit){
  if signaled(&abort)||!running(&parent)||std::time::Instant::now()>=deadline{return Err(error("未收到原便携启动器确认退出"))}
  thread::sleep(Duration::from_millis(50));
 }
 if signaled(&abort)||unsafe{WaitForSingleObject(parent.raw(),WAIT_MS)}!=WAIT_OBJECT_0{return Err(error("便携更新交接取消或原启动器未退出"))}
 let run=(||->R<()>{
  result(&i,id,v,"installing","正在备份并替换已验证的便携程序和资源")?;
  prepared.apply()?;
  result(&i,id,v,"verifying","已逐项核验新便携文件，等待正常启动")?;
  result(&i,id,v,"restarting","正在启动已验证的新便携版")?;
  let mut child=restart_new(&i,&prepared,id,v)?; if let Err(e)=prepared.commit(){let _=child.kill();let _=child.wait();return Err(e)}
  result(&i,id,v,"done","新便携版已完成启动确认；旧版备份保留")?;Ok(())
 })();
 if let Err(e)=run{
  // If apply rolled itself back, this is harmless; if backup wasn't completed no
  // mutation occurred. Only restart the exact old verified EXE when recovery succeeds.
  let mut msg=e.to_string(); let _=result(&i,id,v,"error",&msg); if prepared.stage_dir().join("committed").exists(){return Err(error("更新已启动且提交，结果记录失败；备份已保留"))}
  if prepared.stage_dir().join("journal.json").exists() {
   match prepared.rollback(){Ok(())=>{if let Err(r)=restart_old(&i){msg+=&format!("；旧版已恢复但重启失败：{r}")}},Err(r)=>msg+=&format!("；恢复未完成，已保留备份：{r}")}
  } else if let Err(r)=restart_old(&i){msg+=&format!("；旧版重启失败：{r}")}
  let _=result(&i,id,v,"error",&msg);return Err(error(&msg))
 }
 Ok(())
}
pub(super) fn worker_main()->bool{
 let args:Vec<_>=std::env::args().collect();if args.get(1).map(String::as_str)==Some(RECOVER_MODE){if args.len()==4{if let Err(e)=recover_worker(&args[2],&args[3]){if token(&args[2])&&token(&args[3]){if let Ok(own)=std::env::current_exe(){if let Some(root)=own.ancestors().nth(4){let id=&args[2];let job=root.join("data").join("portable-update").join(id);if chain(&job).is_ok()&&same(&own,&job.join(format!("recovery-{}.exe",args[3]))){if let Ok(q)=read_json(&job.join("request.json")){if let Some(v)=q["asset"]["version"].as_str(){store_recovery_failure(root,id,v,&e.to_string());}}}}}}std::process::exit(1)}}return true} if args.get(1).map(String::as_str)!=Some(PORTABLE_MODE){return false}
 if args.len()==3 {if let Err(e)=worker(&args[2]){if let Ok(i)=worker_identity(&args[2]){if let Ok(q)=read_json(&path_for(&i,&args[2]).join("request.json")){if let Some(v)=q["asset"]["version"].as_str(){let _=result(&i,&args[2],v,"error",&e.to_string());}}}std::process::exit(1)}}true
}
/// Must be invoked after a normal main window has initialized and successfully painted.
/// The worker waits for this confirmation and verifies its own child stays alive.
pub(super) fn signal_health(){
 let args:Vec<_>=std::env::args().collect();
 if args.len()!=4||args[1]!=HEALTH_MODE||args[3]!=VERSION||!token(&args[2]){return}
 let id=&args[2];let run=(||->R<()>{
  let i=current()?;let q=read_json(&path_for(&i,id).join("request.json"))?;
  if q["asset"]["version"]!=VERSION||q["asset"]["kind"]!="portable"||q["id"]!=*id{return Err(error("无对应便携升级任务"))}
  let h=open_event(id,"portable-health")?;signal(&h)
 })();let _=run;
}


pub(super) fn capable()->bool{root_for_current().is_ok()}
fn record_path()->R<PathBuf>{Ok(root_for_current()?.join("data").join(JOURNAL))}
fn live(v:&V)->bool{
 v["workerPid"].as_u64().and_then(|n|u32::try_from(n).ok()).and_then(|pid|process(pid).ok()).is_some_and(|h|running(&h)&&creation(h.raw()).ok()==v["workerCreated"].as_u64())
}
pub(super) fn state_result()->V{
 let Ok(p)=record_path()else{return V::Null};let Ok(mut v)=read_json(&p)else{return V::Null};
 if !v["id"].as_str().is_some_and(token)||!v["version"].as_str().is_some_and(|s|stable(s).is_some()){return V::Null}
 if matches!(v["phase"].as_str(),Some("waiting"|"installing"|"verifying"|"restarting"))&&!live(&v){
  if read_json(&p).ok().as_ref()==Some(&v){
   v["phase"]=json!("error");v["message"]=json!("便携升级交接中断，未确认完成；保留升级恢复目录。");v["at"]=json!(biz::now());let _=write_json(&p,&v);
  }else{return read_json(&p).unwrap_or_default()}
 }
 v
}
pub(super) fn acknowledge(id:&V)->R{
 let p=record_path()?;let mut v=read_json(&p)?;
 if id.as_str().is_none_or(|x|!token(x))||&v["id"]!=id||!matches!(v["phase"].as_str(),Some("done"|"error")){return Err(error("便携升级结果已变化"))}
 v["acknowledged"]=json!(true);write_json(&p,&v)?;Ok(ok(v))
}
pub(super) fn startup_blocked()->bool{
 let Ok(root)=root_for_current()else{return false};
 let Ok(v)=read_json(&root.join("data").join(JOURNAL))else{return false};
 let Some(id)=v["id"].as_str().filter(|x|token(x))else{return false};
 let args:Vec<_>=std::env::args().collect();
 let health=args.len()==4&&args[1]==HEALTH_MODE&&args[2]==id&&args[3]==VERSION&&v["phase"]=="restarting"&&live(&v);
 if health{return false}
 if live(&v)&&matches!(v["phase"].as_str(),Some("waiting"|"installing"|"verifying"|"restarting")){return true}
 // A stale unresolved transaction must never silently launch mixed program code.
 // The exact old/new hash journal and backup are retained for the trusted recovery worker.
 let dir=root.join("data").join("portable-update").join(id);
 if let Ok(stage)=read_json(&dir.join("stage.json")){
  if let Some(n)=stage["stage"].as_str().filter(|s|s.strip_prefix(".native-v5-portable-update-").and_then(|x|uuid::Uuid::parse_str(x).ok()).is_some()){
   let p=root.join(n);if chain(&p).is_ok()&&p.join("journal.json").exists()&&!p.join("committed").exists()&&!p.join("rolled-back").exists(){if let Err(e)=begin_recovery(&root,id){store_recovery_failure(&root,id,v["version"].as_str().unwrap_or(""),&e.to_string());}return true}
  }
 }
 false
}

const RECOVER_MODE:&str="--v5-portable-recovery-worker";
fn recovery_stage(root:&Path,id:&str)->R<PathBuf>{
 let dir=root.join("data").join("portable-update").join(id);chain(&dir)?;
 let st=read_json(&dir.join("stage.json"))?;
 let n=st["stage"].as_str().filter(|s|s.strip_prefix(".native-v5-portable-update-").and_then(|x|uuid::Uuid::parse_str(x).ok()).is_some()).ok_or("便携恢复目录标识无效")?;
 let p=root.join(n);chain(&p)?;
 if !p.join("journal.json").is_file()||p.join("committed").exists()||p.join("rolled-back").exists(){return Err(error("便携事务无需恢复"))}
 Ok(p)
}
// Current program (old or new) is already executing. Copy that exact image as
// recovery worker, not any executable pointed to by the local recovery journal.
fn begin_recovery(root:&Path,id:&str)->R<()>{
 let original=current()?;if !same(&original.root,root){return Err(error("恢复根目录变化"))}
 let _stage=recovery_stage(root,id)?;
 let job=path_for(&original,id);chain(&job)?;
 let _exclusive=new_event(id,"portable-recovery-lock")?;
 let nonce=uuid::Uuid::new_v4().to_string();
 let worker=job.join(format!("recovery-{nonce}.exe"));
 let (_source,sha,_)=read_locked(&original.exe,MAX_PACKAGE)?;
 if sha!=original.sha||worker.exists(){return Err(error("恢复程序源变化"))}
 fs::copy(&original.exe,&worker)?;
 let (_lock,copy,_)=read_locked(&worker,MAX_PACKAGE)?;if copy!=sha{return Err(error("恢复程序复制摘要变化"))}
 write_json(&job.join(format!("recover-{nonce}.json")),&json!({"job":id,"nonce":nonce,"parentPid":std::process::id(),"parentCreated":creation(unsafe{GetCurrentProcess()})?,"imageSha":sha}))?;
 let ready=new_event(&nonce,"recovery-ready")?;let commit=new_event(&nonce,"recovery-commit")?;
 let mut child=Command::new(&worker).args([RECOVER_MODE,id,&nonce]).current_dir(&job).creation_flags(0x00000008|0x00000200|0x01000000).spawn()?;
 let deadline=std::time::Instant::now()+Duration::from_secs(20);
 while !signaled(&ready){
  if child.try_wait()?.is_some()||std::time::Instant::now()>=deadline{return Err(error("恢复工作器未确认就绪"))}
  thread::sleep(Duration::from_millis(50));
 }
 signal(&commit)?;Ok(())
}
fn recover_worker(id:&str,nonce:&str)->R<()>{
 if !crate::PORTABLE||test()||!token(id)||!token(nonce){return Err(error("非法恢复工作器参数"))}
 let own=std::env::current_exe()?;let root=own.ancestors().nth(4).ok_or("恢复工作器路径无效")?.to_owned();
 let job=root.join("data").join("portable-update").join(id);chain(&job)?;
 if !same(&own,&job.join(format!("recovery-{nonce}.exe"))){return Err(error("恢复工作器位置无效"))}
 let q=read_json(&job.join(format!("recover-{nonce}.json")))?;
 if q["job"]!=id||q["nonce"]!=nonce{return Err(error("恢复请求不匹配"))}
 let parent=process(u32::try_from(q["parentPid"].as_u64().ok_or("缺少恢复父进程")?)?)?;
 let exe=root.join(MAIN);
 if !running(&parent)||creation(parent.raw())?!=q["parentCreated"].as_u64().ok_or("缺失恢复父进程创建时间")?||!same(&image(parent.raw())?,&exe){return Err(error("恢复父进程身份变化"))}
 let (_own,own_sha,_)=read_locked(&own,MAX_PACKAGE)?;let (parent_file,parent_sha,_)=read_locked(&exe,MAX_PACKAGE)?;
 if own_sha!=parent_sha||q["imageSha"]!=own_sha{return Err(error("恢复程序与当前父进程镜像不一致"))}
 drop(parent_file);
 let old_req=read_json(&job.join("request.json"))?;
 if old_req["id"]!=id{return Err(error("原更新任务标识无效"))}
 let version=old_req["asset"]["version"].as_str().filter(|s|stable(s).is_some()).ok_or("原目标版本无效")?.to_owned();
 let old_sha=old_req["oldSHA256"].as_str().filter(|s|digest(s)).ok_or("原启动器摘要无效")?.to_owned();
 let stage=recovery_stage(&root,id)?;
 let prepared=Prepared::recover(&root,&stage)?;
 if prepared.old_executable_digest()!=Some(old_sha.as_str())||![old_sha.as_str(),prepared.executable_digest()].contains(&parent_sha.as_str()){return Err(error("恢复期启动器摘要不匹配旧版/候选版"))}
 let _exclusive=open_event(id,"portable-recovery-lock")?;
 let ready=open_event(nonce,"recovery-ready")?;let commit=open_event(nonce,"recovery-commit")?;
 signal(&ready)?;
 if unsafe{WaitForSingleObject(commit.raw(),20_000)}!=WAIT_OBJECT_0||unsafe{WaitForSingleObject(parent.raw(),WAIT_MS)}!=WAIT_OBJECT_0{return Err(error("恢复父进程未安全退出"))}
 let old=Identity{root,exe,version:VERSION.into(),sha:old_sha};
 let x=prepared.rollback();
 let message=match &x{Ok(())=>"上次便携升级中断，已按逐文件摘要恢复旧版；请重新检查更新".to_owned(),Err(e)=>format!("便携恢复未完成；备份保留：{e}")};
 result(&old,id,&version,"error",&message)?;x?;
 if let Err(e)=restart_old(&old){let _=result(&old,id,&version,"error",&format!("{message}；旧版重启失败：{e}"));return Err(e)}
 Ok(())
}

fn store_recovery_failure(root:&Path,id:&str,version:&str,why:&str){
 let msg=format!("无法自动恢复便携版：{why}。请保留升级备份和恢复记录，不要覆盖或删除 data 目录。关闭其他启动器后再次打开重试；若仍失败，请联系作者恢复旧版。");
 if token(id)&&stable(version).is_some(){
  let i=Identity{root:root.into(),exe:root.join(MAIN),version:VERSION.into(),sha:String::new()};let _=result(&i,id,version,"error",&msg);
 }
 let text=w(&msg);let title=w("便携升级未完成");
 unsafe{windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(std::ptr::null_mut(),text.as_ptr(),title.as_ptr(),windows_sys::Win32::UI::WindowsAndMessaging::MB_OK|windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONERROR);}
}
#[cfg(test)]
mod process_fixture09 {
 use super::*;
 use std::io::Write;
 fn fixture_exe(root:&Path,name:&str,mode:&str)->PathBuf{
  let src=root.join(format!("{name}.cs")); let target=root.join(format!("{name}.exe"));
  let code=format!(r#"using System;
using System.IO;
using System.Threading;
class Fixture {{ public static void Main(string[] args) {{
 string root=AppDomain.CurrentDomain.BaseDirectory;
 if(args.Length==1&&args[0]=="--parent") {{File.WriteAllText(Path.Combine(root,"parent-ready.txt"),"ready");Thread.Sleep(1600);return;}}
 if("{mode}"=="failure"){{File.WriteAllText(Path.Combine(root,"new-failed.txt"),"failed");Environment.Exit(23);}}
 if(args.Length==3&&args[0]=="--v5-portable-health"){{
  File.WriteAllText(Path.Combine(root,"new-started.txt"),args[2]);
  using(EventWaitHandle ev=EventWaitHandle.OpenExisting("Local\\LifeAfterLauncher.V5.Installed."+args[1]+".portable-health")){{ev.Set();}}
  Thread.Sleep(2300);return;
 }}
 File.WriteAllText(Path.Combine(root,"old-restarted.txt"),"old");
 }} }}"#);
  fs::write(&src,code).unwrap();
  let csc=PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("Microsoft.NET/Framework64/v4.0.30319/csc.exe");
  let out=Command::new(csc).arg("/nologo").arg("/target:exe").arg(format!("/out:{}",target.display())).arg(src).creation_flags(0x08000000).output().unwrap();
  assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stdout));target
 }
 fn mkcase(fail:bool)->(Identity,Prepared,Child,Handle){
  let root=std::env::temp_dir().join(format!("portable-process09-{}",uuid::Uuid::new_v4()));
  fs::create_dir(&root).unwrap();fs::create_dir(root.join("data")).unwrap();
  fs::write(root.join("data/preferences.json"),b"KEEP USER DATA 09").unwrap();fs::write(root.join("unknown.txt"),b"DO NOT DELETE").unwrap();
  let old=fixture_exe(&root,"old-fixture","old");let new=fixture_exe(&root,"new-fixture",if fail{"failure"}else{"success"});
  let exe=root.join(MAIN);fs::copy(&old,&exe).unwrap();
  let (_,sha,_)=read_locked(&exe,MAX_PACKAGE).unwrap();
  let i=Identity{root:root.clone(),exe:exe.clone(),version:"5.0.0".into(),sha};
  let b=super::super::super::portable::fixture_package(&fs::read(new).unwrap());
  let zip=root.join("fixture.zip");fs::write(&zip,&b).unwrap();
  let d=Sha256::digest(&b).iter().map(|x|format!("{x:02x}")).collect::<String>();
  let mut parent=Command::new(&exe).arg("--parent").creation_flags(0x08000000).spawn().unwrap();
  let handle=process(parent.id()).unwrap();assert!(running(&handle));assert!(same(&image(handle.raw()).unwrap(),&exe));assert!(creation(handle.raw()).unwrap()>0);
  let p=Prepared::prepare(&root,&zip,&d,"5.0.1").unwrap();
  assert!(running(&handle));assert!(parent.try_wait().unwrap().is_none());(i,p,parent,handle)
 }
 fn parent_exit(mut child:Child,h:Handle){
  assert_eq!(unsafe{WaitForSingleObject(h.raw(),10000)},WAIT_OBJECT_0);
  assert!(child.wait().unwrap().success());
 }
 fn unchanged(i:&Identity){
  assert_eq!(fs::read(i.root.join("data/preferences.json")).unwrap(),b"KEEP USER DATA 09");
  assert_eq!(fs::read(i.root.join("unknown.txt")).unwrap(),b"DO NOT DELETE");
 }
 #[test]
 fn portable_real_process_health_and_commit(){
  let (i,mut p,parent,h)=mkcase(false);parent_exit(parent,h);p.apply().unwrap();
  let id=uuid::Uuid::new_v4().to_string();
  let mut child=restart_new(&i,&p,&id,"5.0.1").unwrap();
  assert_eq!(fs::read_to_string(i.root.join("new-started.txt")).unwrap(),"5.0.1");
  assert!(child.try_wait().unwrap().is_none());
  p.commit().unwrap();assert!(p.stage_dir().join("committed").is_file());unchanged(&i);
  assert!(child.wait().unwrap().success());
 }
 #[test]
 fn portable_real_process_failed_start_recovers_old(){
  let (i,mut p,parent,h)=mkcase(true);parent_exit(parent,h);p.apply().unwrap();
  let id=uuid::Uuid::new_v4().to_string();
  assert!(restart_new(&i,&p,&id,"5.0.1").is_err());
  assert!(i.root.join("new-failed.txt").exists());p.rollback().unwrap();
  let (_,sha,_)=read_locked(&i.exe,MAX_PACKAGE).unwrap();assert_eq!(sha,i.sha);
  restart_old(&i).unwrap();let until=std::time::Instant::now()+Duration::from_secs(7);
  while !i.root.join("old-restarted.txt").exists()&&std::time::Instant::now()<until{thread::sleep(Duration::from_millis(100))}
  assert!(i.root.join("old-restarted.txt").exists());assert!(p.stage_dir().join("rolled-back").exists());assert!(!p.stage_dir().join("committed").exists());
  unchanged(&i);
 }
}

