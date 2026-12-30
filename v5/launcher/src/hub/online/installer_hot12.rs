//! Signed native component hand-off. The installed entry point is immutable;
//! no registry, original executable, user settings, or game file is replaced.
//! A staged component has no authority until the installed owner's signed
//! head, exact digest, host version and PE identity have been verified again.
use super::*;
use std::time::Instant;
use super::super::{native_payload12_at,updater_payload12_at,previous_payload12_at,NativePayload12};
const RUN:&str="--v5-signed-runtime-12";
const SLOT_MAX:u64=64*1024*1024;
const START_LIMIT:Duration=Duration::from_secs(30);
const GRACE:Duration=Duration::from_millis(750);
struct Context { anchor:PathBuf, sha:String, revision:u64, build:u64, id:String, parent:Handle }
static CTX:OnceLock<Context>=OnceLock::new();
static START_NOTE:OnceLock<String>=OnceLock::new();
pub(crate) fn take_note()->Option<&'static str>{START_NOTE.get().map(String::as_str)}
pub(crate) fn logical_exe()->std::io::Result<PathBuf>{
    if let Some(ctx)=CTX.get(){Ok(ctx.anchor.clone())}else{std::env::current_exe()}
}
pub(crate) fn running_revision()->Option<(u64,u64)>{CTX.get().map(|c|(c.revision,c.build))}
fn state_file(root:&Path)->PathBuf{v5_data(root).join("signed-component-launch12.json")}
fn last(root:&Path)->V{read_json(&state_file(root)).unwrap_or(V::Null)}
fn put(root:&Path,state:&str,sha:&str,rev:u64,reason:&str)->R<()>{
    make_dir(&v5_data(root))?;
    write_json(&state_file(root),&json!({"schema":1,"phase":state,"sha256":sha,"revision":rev,"reason":reason,"time":biz::now()}))
}
fn worker_log(root:&Path)->PathBuf{v5_data(root).join("signed-updater-observation13.json")}
pub(crate) fn observation(id:&str)->V{
    if crate::PORTABLE||test(){return V::Null}
    // The logical owner is the stable installed entry even inside a signed child.
    let Ok(owner)=logical_exe()else{return V::Null};
    let Some(root)=owner.parent()else{return V::Null};
    match id{
        "native-runtime"=>{
            let mut row=last(root);let rb=read_json(&prev_log(root)).unwrap_or(V::Null);
            if row.is_object()&&rb["candidate"]==row["sha256"]{row["rollbackPhase"]=rb["phase"].clone();row["rollbackReason"]=rb["reason"].clone();}
            row
        },
        "native-updater"=>read_json(&worker_log(root)).unwrap_or(V::Null),
        _=>V::Null
    }
}
fn worker_put(root:&Path,p:&NativePayload12,phase:&str,reason:&str)->R<()>{
    make_dir(&v5_data(root))?;
    write_json(&worker_log(root),&json!({"schema":1,"phase":phase,"sha256":p.sha256,"revision":p.revision,"reason":reason,"time":biz::now()}))
}
pub(super) fn worker_observed(root:&Path,sha:&str,phase:&str,reason:&str){
    if let Some(p)=updater_payload12_at(root).filter(|p|p.sha256==sha){
        if let Err(e)=worker_put(root,&p,phase,reason){crate::log(&format!("签名升级工作器交接记录未保存：{e}"));}
    }
}
fn declined(root:&Path,p:&NativePayload12)->bool{
    let row=last(root);row["sha256"]==p.sha256&&matches!(row["phase"].as_str(),Some("starting"|"rejected"))
}
fn slot_lock(p:&NativePayload12)->R<fs::File>{
    let (f,sha,n)=read_locked(&p.path,SLOT_MAX)?;
    if !digest(&p.sha256)||sha!=p.sha256||n!=p.size||p.revision==0{return Err(error("签名原生组件文件身份不符"))}
    Ok(f)
}
pub(super) fn validate_host(i:&Identity,exe:&Path)->bool{
    same(&i.exe,exe)||CTX.get().is_some_and(|c|c.anchor==i.exe&&same(exe,&std::env::current_exe().unwrap_or_default())&&read_locked(exe,SLOT_MAX).is_ok_and(|(_,sha,_)|sha==c.sha))
}
pub(super) fn worker_parent_ok(i:&Identity,parent:&Path)->bool{
    same(&i.exe,parent)||matching_image(&i.root,parent).is_some()
}
pub(super) fn worker_source(i:&Identity,allow_override:bool)->R<(PathBuf,String,fs::File)>{
        if allow_override{if let Some(p)=updater_payload12_at(&i.root){
        let row=read_json(&worker_log(&i.root)).unwrap_or(V::Null);
        let blocked=row["sha256"]==p.sha256&&row["phase"]=="rejected";
        if !blocked{
            match slot_lock(&p){
                Ok(f)=>return Ok((p.path,p.sha256,f)),
                Err(e)=>{let _=worker_put(&i.root,&p,"rejected",&format!("签名升级工作器验证失败：{e}"));}
            }
        }
    }}
    let(f,sha,_)=read_locked(&i.exe,MAX_PACKAGE)?;
    if sha!=i.sha{return Err(error("内置更新器摘要不符"))}
    Ok((i.exe.clone(),sha,f))
}
pub(super) fn worker_authorized(i:&Identity,sha:&str,q:&V)->bool{
    if q.get("workerSha").is_none(){return sha==i.sha} // compatible with the original queue.
    if q["workerSha"]!=sha{return false}
    sha==i.sha||updater_payload12_at(&i.root).is_some_and(|p|p.sha256==sha&&slot_lock(&p).is_ok())
}
fn matching_image(root:&Path,me:&Path)->Option<NativePayload12>{
    let (_own,sha,n)=read_locked(me,SLOT_MAX).ok()?;
    let matches=|p:&NativePayload12|sha==p.sha256&&n==p.size&&same(&stage_path(root,&p.sha256),me)&&slot_lock(p).is_ok();
    native_payload12_at(root).filter(&matches).or_else(||previous_payload12_at(root).filter(matches))
}
fn enter(args:&[String])->R<()>{
    if crate::PORTABLE||test()||!(args.len()==5||args.len()==6&&args[5]=="--background")
        ||!token(&args[2]){return Err(error("无效原生组件启动参数"))}
    let id=args[2].clone();let parent=process(args[3].parse()?)?;
    let i=identity()?;
    if i.version!=VERSION||!running(&parent)||creation(parent.raw())?!=args[4].parse::<u64>()?
        ||!same(&image(parent.raw())?,&i.exe){return Err(error("组件启动方不是当前注册程序"))}
    let me=std::env::current_exe()?;
    let p=matching_image(&i.root,&me).ok_or("已签名原生组件或健康修订不可用")?;
    if open_event(&id,"native12").is_err(){return Err(error("组件启动身份不符"))}
    if unsafe{windows_sys::Win32::System::LibraryLoader::SetDefaultDllDirectories(windows_sys::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32)}==0{return Err(error("无法限制组件动态系统库搜索"))}
    let row=last(&i.root);if row["sha256"].as_str().is_some_and(|s|s!=p.sha256)&&matches!(row["phase"].as_str(),Some("rejected"|"starting")){let _=START_NOTE.set(format!("当前热修订未通过启动确认，已恢复到此前通过验证的修订 {}。",p.revision));}
    CTX.set(Context{anchor:i.exe,sha:p.sha256,revision:p.revision,build:p.security_build,id,parent})
        .map_err(|_|error("重复原生组件启动"))?;Ok(())
}
pub(crate) fn health(){
        if let Some(c)=CTX.get(){if running(&c.parent){if let Ok(h)=open_event(&c.id,"native12"){
        let _=signal(&h);
        // The supervisor independently verifies readiness for its grace
        // interval and persists the outcome. Refresh the UI after that write.
        thread::spawn(||{thread::sleep(Duration::from_millis(1250));emit("notices",&json!(true));});
    }}}
}
enum Trial{Healthy,UserClosed,Failed(String),Uncertain(String)}
fn observe(mut child:Spawned,ready:&Handle,limit:Duration,grace:Duration)->Trial{
    let start=Instant::now();let mut first:Option<Instant>=None;
    loop{
        match child.try_wait(){
            Ok(Some(s))=>{
                // The GUI can complete readiness and exit normally between two
                // polling ticks. The supervisor retains the event after process exit.
                if s.success()&&signaled(ready){return Trial::UserClosed}
                return Trial::Failed(format!("新组件在确认启动前退出（{s}）"))
            },
            Err(e)=>return Trial::Uncertain(format!("无法确认子进程状态：{e}")),
            Ok(None)=>{}
        }
        if signaled(ready){
            let seen=*first.get_or_insert_with(Instant::now);
            if seen.elapsed()>=grace{return Trial::Healthy}
        }
        if start.elapsed()>=limit{
            // Only terminate our own as-yet-unhealthy child; never an unrelated instance.
            if child.kill().is_ok()&&child.wait().is_ok(){return Trial::Failed("未收到窗口初始化确认，已停止本次候选进程".into())}
            if matches!(child.try_wait(),Ok(Some(_))){return Trial::Failed("新组件未确认启动便退出".into())}
            return Trial::Uncertain("未确认候选进程已结束，未重复启动".into())
        }
        thread::sleep(Duration::from_millis(40));
    }
}
fn trial_with_limit(root:&Path,p:&NativePayload12,background:bool,limit:Duration,recovery:bool)->R<Trial>{
    // No payload path/command line comes from cached IPC or a mutable rollback log.
    let (image,_file)=guarded_copy(root,p)?;let id=uuid::Uuid::new_v4().to_string();
    let event=new_event(&id,"native12")?;
    if !recovery{put(root,"starting",&p.sha256,p.revision,"等待真实界面确认")?;}
    let pid=std::process::id().to_string();let stamp=creation(unsafe{GetCurrentProcess()})?.to_string();
    let mut args=vec![RUN,id.as_str(),pid.as_str(),stamp.as_str()];if background{args.push("--background");}
    let child=spawn_guarded(&image,&args,root,0)?;drop(_file);
    Ok(observe(child,&event,limit,GRACE))
}
// Return true if the stable entry point should stop; false means continue its
// built-in GUI. Other worker/QA/maintenance command lines are never forwarded.
pub(crate) fn startup()->bool{
    let args:Vec<_>=std::env::args().collect();
    if args.get(1).map(String::as_str)==Some(RUN){return enter(&args).is_err()}
    if crate::PORTABLE||test(){return false}
    if !(args.len()==1||args.len()==2&&args[1]=="--background"){return false}
    // Reject starting a downloaded image directly as an unregistered new app.
    let Ok(me)=std::env::current_exe()else{return false};
    if me.file_name().and_then(|x|x.to_str()).is_some_and(|n|matches!(n,"launcher-runtime.exe"|"launcher-updater.exe")){return true}
    if me.file_name().and_then(|x|x.to_str())!=Some(EXE){return false}
    let Ok(i)=current_identity()else{return false};
    // The installed build is a floor even after same-version setup.
    let floor=env!("LA5_HF_BUILD").parse::<u64>().expect("compiled security build");
    let Some(p)=native_payload12_at(&i.root).filter(|p|p.security_build>=floor)else{return false};
    let mutex=unsafe{CreateMutexW(std::ptr::null(),0,w(r"Local\LifeAfterGraphicsLauncher.SignedSupervisor12").as_ptr())};
    if mutex.is_null(){return false}
    let exists=unsafe{GetLastError()}==ERROR_ALREADY_EXISTS;
    let _gate=Handle(mutex as isize);
    if exists{return true} // First supervisor already owns any in-flight startup.
    let singleton=unsafe{OpenMutexW(SYNCH,0,w(r"Local\LifeAfterGraphicsLauncher.Native.V5").as_ptr())};
    if !singleton.is_null(){unsafe{CloseHandle(singleton);}return false} // existing UI focuses via normal singleton path.
    let background=args.len()==2;
    if !declined(&i.root,&p)&&finish_trial(&i.root,&p,trial_with_limit(&i.root,&p,background,START_LIMIT,false)){return true}
    if let Some(prev)=previous_payload12_at(&i.root).filter(|p|p.security_build>=floor){
        if fallback_previous(&i.root,&p,&prev,background,START_LIMIT){return true}
    }
    let _=START_NOTE.set("当前原生热修订未通过启动确认，已使用内置组件。".into());
    false
}
fn prev_log(root:&Path)->PathBuf{v5_data(root).join("signed-component-rollback12.json")}
fn rollback_log(root:&Path,c:&NativePayload12,p:&NativePayload12,phase:&str,why:&str)->R<()>{
    write_json(&prev_log(root),&json!({"candidate":c.sha256,"previous":p.sha256,"phase":phase,"reason":why,"time":biz::now()}))
}
// The only authority to execute a prior revision is the independent signed-head
// verifier. These local observations can veto a trial, never grant execution.
fn fallback_previous(root:&Path,c:&NativePayload12,p:&NativePayload12,bg:bool,limit:Duration)->bool{
    if p.sha256==c.sha256||p.revision>=c.revision{return false}
    let st=read_json(&prev_log(root)).unwrap_or(V::Null);
    if st["candidate"]==c.sha256&&st["previous"]==p.sha256&&matches!(st["phase"].as_str(),Some("starting"|"failed")){return false}
    if rollback_log(root,c,p,"starting","尝试上一个已确认的签名组件").is_err(){return false}
    let r=trial_with_limit(root,p,bg,limit,true);
    match r{
        Ok(Trial::Healthy|Trial::UserClosed)=>{let _=rollback_log(root,c,p,"healthy","已恢复先前健康修订");true}
        Ok(Trial::Uncertain(s))=>{let _=rollback_log(root,c,p,"failed",&s);true}
        other=>{let s=match other{Ok(Trial::Failed(s))=>s,Err(e)=>e.to_string(),_=>unreachable!()};
            let _=rollback_log(root,c,p,"failed",&s);false}
    }
}
fn finish_trial(root:&Path,p:&NativePayload12,result:R<Trial>)->bool{
    match result{
        Ok(Trial::Healthy|Trial::UserClosed)=>{let _=put(root,"healthy",&p.sha256,p.revision,"原生界面启动已确认");let _=write_json(&v5_data(root).join("native12-known-good.json"),&p.proof);true}
        Ok(Trial::Uncertain(s))=>{let _=put(root,"rejected",&p.sha256,p.revision,&s);true}
        r=>{let s=match r{Ok(Trial::Failed(s))=>s,Err(e)=>e.to_string(),_=>unreachable!()};
            let _=put(root,"rejected",&p.sha256,p.revision,&s);false}
    }
}

fn check_stage(dir:&Path,name:&str,allow_request:bool)->R<()>{
    chain(dir)?;
    for ent in fs::read_dir(dir)?{
        let ent=ent?;let n=ent.file_name();
        if n!=name&&!(allow_request&&n=="request.json"){return Err(error("组件运行目录包含非白名单文件，已阻止启动"))}
        ordinary(&ent.path(),false)?;
    }
    Ok(())
}
fn stage_path(root:&Path,sha:&str)->PathBuf{v5_data(root).join("signed-runtime12").join(sha).join("launcher-runtime.exe")}
fn guarded_copy(root:&Path,p:&NativePayload12)->R<(PathBuf,fs::File)>{
    let mut input=slot_lock(p)?;input.seek(SeekFrom::Start(0))?;
    let path=stage_path(root,&p.sha256);let dir=path.parent().ok_or("组件目录无效")?;
    make_dir(dir)?;check_stage(dir,"launcher-runtime.exe",false)?;
    if !path.try_exists()?{
        // Use an exclusive fresh file and keep the source locked throughout.
        // An interrupted copy is never launched on the next boot: digest must match.
        let mut out=fs::OpenOptions::new().write(true).create_new(true).share_mode(0).open(&path)?;
        if std::io::copy(&mut input,&mut out)?!=p.size{return Err(error("原生组件复制不完整"))}
        out.sync_all()?;drop(out);
    }
    let (lock,sha,n)=read_locked(&path,SLOT_MAX)?;
    if sha!=p.sha256||n!=p.size{return Err(error("隔离执行映像摘要不匹配"))}
    check_stage(dir,"launcher-runtime.exe",false)?;Ok((path,lock))
}
// Win32 starts the child with OS loader mitigations before static DLL imports.
// Only a literal application path and ASCII tokens generated by this module
// enter its command line. No shell, inherited handles or user-controlled argv.
pub(super) struct Spawned(Handle);
#[cfg(test)] impl From<Child> for Spawned{fn from(child:Child)->Self{use std::os::windows::io::IntoRawHandle;Self(Handle(child.into_raw_handle() as isize))}}
impl Spawned{
    pub(super) fn try_wait(&mut self)->std::io::Result<Option<std::process::ExitStatus>>{
        use std::os::windows::process::ExitStatusExt;
        match unsafe{WaitForSingleObject(self.0.raw(),0)}{
            WAIT_TIMEOUT=>Ok(None),WAIT_OBJECT_0=>{let mut code=0;
                if unsafe{GetExitCodeProcess(self.0.raw(),&mut code)}==0{return Err(std::io::Error::last_os_error())}
                Ok(Some(std::process::ExitStatus::from_raw(code)))},
            _=>Err(std::io::Error::last_os_error())
        }
    }
    pub(super) fn kill(&mut self)->std::io::Result<()>{if unsafe{TerminateProcess(self.0.raw(),124)}==0{Err(std::io::Error::last_os_error())}else{Ok(())}}
    pub(super) fn wait(&mut self)->std::io::Result<()>{if unsafe{WaitForSingleObject(self.0.raw(),5000)}!=WAIT_OBJECT_0{Err(std::io::Error::new(std::io::ErrorKind::TimedOut,"组件进程尚未结束"))}else{Ok(())}}
}
pub(super) fn spawn_guarded(exe:&Path,args:&[&str],cwd:&Path,flags:u32)->R<Spawned>{
    use std::os::windows::ffi::OsStrExt;
    let ext=exe.to_str().ok_or("组件映像路径无效")?;
    if ext.contains('"')||args.iter().any(|a|a.is_empty()||!a.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-')){
        return Err(error("组件交接参数无效"))
    }
    let mut cmd=w(&format!("\"{ext}\" {}",args.join(" ")));
    let exe:Vec<u16>=exe.as_os_str().encode_wide().chain([0]).collect();
    let cwd:Vec<u16>=cwd.as_os_str().encode_wide().chain([0]).collect();
    unsafe{
        let mut size=0usize;
        InitializeProcThreadAttributeList(std::ptr::null_mut(),1,0,&mut size);
        if size==0||size>65536{return Err(error("系统不支持组件安全启动"))}
        let mut buf=vec![0usize;size.div_ceil(std::mem::size_of::<usize>())];
        let list=buf.as_mut_ptr().cast();
        if InitializeProcThreadAttributeList(list,1,0,&mut size)==0{return Err(std::io::Error::last_os_error().into())}
        let policy:u64=(1u64<<52)|(1u64<<56)|(1u64<<60); // winbase.h IMAGE_LOAD_NO_REMOTE, NO_LOW_LABEL, PREFER_SYSTEM32
        let r=(||->R<Spawned>{
            if UpdateProcThreadAttribute(list,0,PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY as usize,
                (&policy as *const u64).cast(),8,std::ptr::null_mut(),std::ptr::null())==0{return Err(std::io::Error::last_os_error().into())}
            let mut si=STARTUPINFOEXW::default();si.StartupInfo.cb=std::mem::size_of::<STARTUPINFOEXW>()as u32;si.lpAttributeList=list;
            let mut pi=PROCESS_INFORMATION::default();
            if CreateProcessW(exe.as_ptr(),cmd.as_mut_ptr(),std::ptr::null(),std::ptr::null(),0,flags|EXTENDED_STARTUPINFO_PRESENT,
                std::ptr::null(),cwd.as_ptr(),&si.StartupInfo,&mut pi)==0{return Err(std::io::Error::last_os_error().into())}
            CloseHandle(pi.hThread);Ok(Spawned(Handle::new(pi.hProcess)?))
        })();
        DeleteProcThreadAttributeList(list);r
    }
}
pub(super) fn spawn_worker(exe:&Path,id:&str,root:&Path)->R<Spawned>{
    if !token(id){return Err(error("无效交接标识"))}
    check_stage(exe.parent().ok_or("工作器目录无效")?,"worker.exe",true)?;
    spawn_guarded(exe,&[MODE,id],root,0x00000008|0x00000200|0x01000000)
}

#[cfg(test)]
mod win_checks{
    use super::*;
    const FIXTURE:&str=include_str!("hot12_window_fixture.rs.txt");
    fn build(dir:&Path,label:&str)->NativePayload12{
        let p=dir.join(label);fs::create_dir_all(&p).unwrap();
        let src=p.join("inert_window.rs");fs::write(&src,FIXTURE).unwrap();let exe=p.join("test.exe");
        let mut c=Command::new("rustc");c.arg("--edition=2021").arg(&src).arg("-o").arg(&exe);
        if label!="good"{c.args(["--cfg",label]);}
        let out=c.output().unwrap();assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stderr));
        let (_,sha,size)=read_locked(&exe,SLOT_MAX).unwrap();
        NativePayload12{path:exe,sha256:sha,size,revision:12,security_build:0,proof:json!({"fixture":"inert-proof","label":label})}
    }
    #[test]
    fn signed12_real_windows_boot_fail_timeout_quarantine_no_data_changes(){
        let root=Path::new(crate::ROOT).join(format!("signed12-real-{}",uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join("data")).unwrap();
        let anchor=root.join("owner.exe");let data=root.join("data").join("owner.json");
        fs::write(&anchor,b"unchanged stable").unwrap();fs::write(&data,b"unchanged user data").unwrap();
        let src=root.join("fixture-src");let mut good=build(&src,"good");good.revision=11;
        assert!(finish_trial(&root,&good,trial_with_limit(&root,&good,false,Duration::from_secs(7),false)));assert_eq!(read_json(&v5_data(&root).join("native12-known-good.json")).unwrap(),good.proof);
        let quick=build(&src,"quick");assert!(matches!(trial_with_limit(&root,&quick,false,Duration::from_secs(5),false),Ok(Trial::UserClosed)));assert!(finish_trial(&root,&quick,Ok(Trial::UserClosed)));assert!(!declined(&root,&quick));assert_eq!(read_json(&v5_data(&root).join("native12-known-good.json")).unwrap(),quick.proof);
        let no_ready=build(&src,"no_ready");let r=trial_with_limit(&root,&no_ready,false,Duration::from_secs(5),false);assert!(matches!(&r,Ok(Trial::Failed(_))));assert!(!finish_trial(&root,&no_ready,r));assert!(declined(&root,&no_ready));
        let mut quick=quick;quick.revision=11;let bad=build(&src,"bad");
        let r=trial_with_limit(&root,&bad,false,Duration::from_secs(4),false);
        assert!(matches!(&r,Ok(Trial::Failed(m)) if m.contains("23")),"unexpected result");
        assert!(!finish_trial(&root,&bad,r));assert!(declined(&root,&bad));assert!(!declined(&root,&good));
        assert!(fallback_previous(&root,&bad,&quick,false,Duration::from_secs(6)));assert!(declined(&root,&bad));assert_eq!(read_json(&prev_log(&root)).unwrap()["phase"],"healthy");
        assert!(fallback_previous(&root,&bad,&good,false,Duration::from_secs(6)));assert!(declined(&root,&bad));assert_eq!(read_json(&prev_log(&root)).unwrap()["phase"],"healthy");
        let stuck=build(&src,"hang");
        let r=trial_with_limit(&root,&stuck,true,Duration::from_millis(330),false);assert!(matches!(r,Ok(Trial::Failed(_))));
        assert!(!finish_trial(&root,&stuck,r));assert!(declined(&root,&stuck));
        let mut older_bad=bad;older_bad.revision=10;assert!(!fallback_previous(&root,&stuck,&older_bad,false,Duration::from_secs(5)));let prev=read_json(&prev_log(&root)).unwrap();assert_eq!(prev["phase"],"failed");assert!(!fallback_previous(&root,&stuck,&older_bad,false,Duration::from_secs(5)));assert_eq!(read_json(&prev_log(&root)).unwrap(),prev);
        let stage=stage_path(&root,&good.sha256);fs::write(stage.with_file_name("foreign.note"),b"never load").unwrap();
        assert!(guarded_copy(&root,&good).is_err());
        let up=src.join("worker");fs::create_dir_all(&up).unwrap();let worker=up.join("worker.exe");
        fs::copy(&good.path,&worker).unwrap();fs::write(up.join("request.json"),b"{}").unwrap();
        let id=uuid::Uuid::new_v4().to_string();let ready=new_event(&id,"ready").unwrap();let mut child=spawn_worker(&worker,&id,&root).unwrap();
        let t=Instant::now();while !signaled(&ready)&&t.elapsed()<Duration::from_secs(5){thread::sleep(Duration::from_millis(20));}
        assert!(signaled(&ready));child.wait().unwrap();
        assert_eq!(fs::read(&anchor).unwrap(),b"unchanged stable");assert_eq!(fs::read(&data).unwrap(),b"unchanged user data");
        println!("Windows native12: good GUI ready + image-load mitigations / ready+normal immediate exit not quarantined / no-ready exit0 fails / normal quick-close recovery accepted / early exit 23 / hanging child / verified previous GUI restored without unquarantining failed candidate / previous failure stops retry loop / digest quarantine / foreign neighbor denied / signed-updater handshake transport / sentinel unchanged.");
    }
}
