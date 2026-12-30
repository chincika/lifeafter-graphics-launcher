 //! V5-only, user-consented installed upgrade. No V4 installer is ever executed.
use super::*;
// The former portable protocol remains an isolated unit-test fixture only.
// Formal builds have neither its updater nor its recovery worker entry.
#[cfg(test)]
#[path="portable_worker.rs"]
mod portable_worker;
use std::{io::{Read,Write,Seek,SeekFrom},os::windows::{fs::{MetadataExt,OpenOptionsExt},process::CommandExt},process::{Child,Command}};
use windows_sys::Win32::{Foundation::*,Storage::FileSystem::FILE_SHARE_READ,System::{Registry::*,Threading::*}};
#[path="installer_hot12.rs"]
pub mod hot12;
const PRODUCT:&str="org.lifeafter.graphicslauncher";
const EXE:&str="明日之后画质启动器.exe";
const KEY:&str=r"Software\Microsoft\Windows\CurrentVersion\Uninstall\07122ce9-2e69-568a-b86c-28b264da7299";
const JOURNAL:&str="installed-update-result.json";
const MARKER:&str=".v5-install.ini";
const MODE:&str="--v5-installed-update-worker";
const HEALTH:&str="--v5-upgrade-health";
const WAIT_MS:u32=90_000;
const MAX_PACKAGE:u64=536_870_912;
const SYNCH:u32=0x00100000;
const EVENT_SIGNAL:u32=0x0002;
fn w(s:&str)->Vec<u16>{s.encode_utf16().chain([0]).collect()}
fn error(s:&str)->Box<dyn std::error::Error+Send+Sync>{s.to_owned().into()}
fn digest(s:&str)->bool{s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit())}
fn version(s:&str)->Option<Version>{Version::parse(s).ok().filter(|v|v.major==5&&v.build.is_empty())}
fn stable(s:&str)->Option<Version>{version(s).filter(|v|v.pre.is_empty())}
fn same(a:&Path,b:&Path)->bool{fs::canonicalize(a).ok().zip(fs::canonicalize(b).ok()).is_some_and(|(a,b)|a==b)}
fn ordinary(p:&Path,dir:bool)->R<()>{
    let m=fs::symlink_metadata(p)?;
    if m.file_attributes()&0x400!=0||if dir{!m.is_dir()}else{!m.is_file()}{return Err(error("更新路径不是普通文件或目录"))}
    Ok(())
}
fn chain(p:&Path)->R<()>{
    if !p.is_absolute(){return Err(error("更新目录必须为绝对路径"))}
    for a in p.ancestors(){ordinary(a,true)?;}
    Ok(())
}
fn make_dir(p:&Path)->R<()>{
    if p.exists(){return chain(p)}
    let parent=p.parent().ok_or("无效目录")?;
    make_dir(parent)?;
    match fs::create_dir(p){Ok(())=>{},Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{},Err(e)=>return Err(e.into())}
    chain(p)
}
fn v5_data(root:&Path)->PathBuf{root.join("data").join("v5")}
pub(super) fn download_dir()->R<PathBuf>{
    if crate::PORTABLE||test()||std::env::args().any(|a|a=="--channel-test"){return Err(error("本地测试版不得下载正式升级包"))}
    let p=v5_data(&current_identity()?.root).join("downloads");
    make_dir(&p)?; Ok(p)
}
fn read_small(p:&Path)->R<String>{
    ordinary(p,false)?;
    let f=fs::File::open(p)?;
    if f.metadata()?.len()>65536{return Err(error("更新记录超限"))}
    let mut bytes=Vec::new();f.take(65537).read_to_end(&mut bytes)?;
    if bytes.len()>65536{return Err(error("更新记录超限"))}
    if bytes.starts_with(&[0xff,0xfe]) {
        if bytes.len()%2!=0{return Err(error("安装标记编码无效"))}
        return Ok(String::from_utf16(&bytes[2..].chunks_exact(2).map(|a|u16::from_le_bytes([a[0],a[1]])).collect::<Vec<_>>())?);
    }
    Ok(String::from_utf8(bytes)?.trim_start_matches('\u{feff}').to_owned())
}
fn read_json(p:&Path)->R<V>{Ok(serde_json::from_str(&read_small(p)?)?)}
fn write_json(p:&Path,v:&V)->R<()>{
    chain(p.parent().ok_or("无效更新记录")?)?;
    if p.exists(){ordinary(p,false)?}
    let tmp=p.with_extension(format!("{}.tmp",uuid::Uuid::new_v4()));
    let mut f=fs::File::create_new(&tmp)?;
    f.write_all(v.to_string().as_bytes())?;f.sync_all()?;drop(f);
    fs::rename(&tmp,p)?;Ok(())
}
fn reg_optional(n:&str)->R<Option<String>>{
    let mut b=[0u16;32768];let mut size=std::mem::size_of_val(&b) as u32;
    let status=unsafe{RegGetValueW(HKEY_CURRENT_USER,w(KEY).as_ptr(),w(n).as_ptr(),RRF_RT_REG_SZ,std::ptr::null_mut(),b.as_mut_ptr().cast(),&mut size)};
    if status==ERROR_FILE_NOT_FOUND||status==ERROR_PATH_NOT_FOUND{return Ok(None)}
    if status!=0{return Err(error("无法读取继承的 V4/V5 安装注册信息"))}
    let end=b.iter().position(|&x|x==0).ok_or("安装路径无效")?;
    Ok(Some(String::from_utf16(&b[..end])?))
}
fn reg(n:&str)->R<String>{reg_optional(n)?.ok_or_else(||error("没有有效的原安装注册信息"))}
// Electron 4.1 writes DisplayIcon as the absolute application path plus ,0,
// and actual installed copies may lack InstallLocation entirely.
fn parse_display_icon(raw:&str)->R<PathBuf>{
    let raw=raw.trim();
    let file=if let Some(rest)=raw.strip_prefix('"'){
        let (path,tail)=rest.split_once('"').ok_or("安装图标路径引号不完整")?;
        if !matches!(tail.trim(),""|",0"){return Err(error("安装图标索引无效"))}
        path
    }else{raw.strip_suffix(",0").unwrap_or(raw).trim_end()};
    if file.contains('"')||file.contains('\0')||file.contains('\r')||file.contains('\n'){return Err(error("安装路径不安全"))}
    let p=PathBuf::from(file);
    use std::path::{Component,Prefix};
    if !p.is_absolute()||p.file_name().and_then(|n|n.to_str())!=Some(EXE)
       ||!matches!(p.components().next(),Some(Component::Prefix(prefix)) if matches!(prefix.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
       ||p.components().any(|part|matches!(part,Component::ParentDir|Component::CurDir)){
        return Err(error("注册记录不是原安装版的绝对本地 EXE 路径"))
    }
    Ok(p)
}
fn expected_root()->R<PathBuf>{
    let exe=parse_display_icon(&reg("DisplayIcon")?)?;
    let root=exe.parent().ok_or("注册安装目录无效")?.to_owned();
    chain(&root)?;Ok(root)
}
fn parse_marker(s:&str)->R<(String,String)>{
    let mut section=false;let mut product=None;let mut v=None;let mut sha=None;
    for raw in s.lines(){let l=raw.trim();
        if l.starts_with('['){section=l=="[Installation]";continue}
        if !section||l.is_empty()||l.starts_with(';'){continue}
        let Some((k,val))=l.split_once('=')else{return Err(error("安装标记格式无效"))};
        let slot=match k.trim(){"Product"=>&mut product,"Version"=>&mut v,"ExeSHA256"=>&mut sha,_=>continue};
        if slot.replace(val.trim().to_owned()).is_some(){return Err(error("安装标记字段重复"))}
    }
    if product.as_deref()!=Some(PRODUCT){return Err(error("不是 V5 原生安装版"))}
    let v=v.filter(|s|version(s).is_some()).ok_or("安装版本无效")?;
    let sha=sha.filter(|s|digest(s)).ok_or("安装程序摘要无效")?.to_ascii_lowercase();
    Ok((v,sha))
}
fn read_locked(p:&Path,max:u64)->R<(fs::File,String,u64)>{
    ordinary(p,false)?;
    chain(p.parent().ok_or("更新文件目录无效")?)?;
    let mut f=fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(p)?;
    let m=f.metadata()?;
    if !m.is_file()||m.file_attributes()&0x400!=0||m.len()<2||m.len()>max{return Err(error("更新文件长度或类型无效"))}
    let mut magic=[0u8;2];f.read_exact(&mut magic)?;
    if &magic!=b"MZ"{return Err(error("更新文件不是 Windows 可执行程序"))}
    f.seek(SeekFrom::Start(0))?;
    let mut h=Sha256::new();let mut buf=[0u8;65536];let mut count=0u64;
    loop{let n=f.read(&mut buf)?;if n==0{break}count+=n as u64;if count>max{return Err(error("更新文件超过限制"))}h.update(&buf[..n]);}
    if count!=m.len(){return Err(error("更新文件长度变化"))}
    let sha=h.finalize().iter().map(|b|format!("{b:02x}")).collect::<String>();
    Ok((f,sha,count))
}
#[derive(Clone,Debug)]
struct Identity{root:PathBuf,exe:PathBuf,version:String,sha:String}
fn identity_at(root:&Path,loc:&str,icon:&str,reg_version:&str)->R<Identity>{
    chain(root)?;
    if root.join(".v5-install.pending").exists(){return Err(error("检测到未完成的安装事务，请先修复"))}
    let exe=root.join(EXE);
    let registered=parse_display_icon(icon)?;
    if (!loc.trim().is_empty()&&!same(root,Path::new(loc.trim().trim_matches('"'))))||!same(&exe,&registered){return Err(error("V5 安装路径与原注册信息不一致"))}
    let (v,sha)=parse_marker(&read_small(&root.join(MARKER))?)?;
    if v!=reg_version{return Err(error("V5 安装版本与注册信息不一致"))}
    let (_,actual,_)=read_locked(&exe,MAX_PACKAGE)?;
    if actual!=sha{return Err(error("当前安装程序摘要不一致"))}
    Ok(Identity{root:root.to_owned(),exe,version:v,sha})
}
fn identity()->R<Identity>{
    let root=expected_root()?;
    identity_at(&root,&reg_optional("InstallLocation")?.unwrap_or_default(),&reg("DisplayIcon")?,&reg("DisplayVersion")?)
}
fn current_identity()->R<Identity>{
    if crate::PORTABLE{return Err(error("便携版不是安装版"))}
    let i=identity()?;
    if i.version!=VERSION||!hot12::validate_host(&i,&std::env::current_exe()?){return Err(error("当前运行程序不是此 V5 安装版"))}
    Ok(i)
}
pub(super) fn automatic_supported()->bool{
    !crate::PORTABLE && install_kind()=="installed" && !std::env::args().any(|a|a=="--channel-test")
}
pub(super) fn install_kind()->&'static str{
    if crate::PORTABLE{return "portable"}
    static KIND:OnceLock<&'static str>=OnceLock::new();
    KIND.get_or_init(||if test(){"unknown"}else if current_identity().is_ok(){"installed"}else{"unknown"})
}
fn asset_name(a:&V)->R<String>{
    let v=a["version"].as_str().filter(|s|stable(s).is_some()).ok_or("缺少正式 V5 版本")?;
    let name=format!("LifeAfterLauncher-Setup-{v}.exe");
    if a["name"]!=name||a["kind"]!="installed"||!a["digest"].as_str().is_some_and(digest)||!a["size"].as_u64().is_some_and(|n|(1024..=MAX_PACKAGE).contains(&n)){return Err(error("无效的 V5 安装包清单"))}
    Ok(name)
}
fn verify_package(root:&Path,a:&V,requested:&Path)->R<fs::File>{
    let name=asset_name(a)?;
    let expected=v5_data(root).join("downloads").join(name);
    if !same(requested,&expected){return Err(error("安装包位置不匹配"))}
    let (locked,sha,size)=read_locked(&expected,MAX_PACKAGE)?;
    if a["size"]!=size||a["digest"].as_str().is_none_or(|s|!s.eq_ignore_ascii_case(&sha)){return Err(error("安装包长度或 SHA-256 不匹配"))}
    Ok(locked)
}
struct Handle(isize);
impl Handle{fn new(h:HANDLE)->R<Self>{if h.is_null(){Err(std::io::Error::last_os_error().into())}else{Ok(Self(h as isize))}}fn raw(&self)->HANDLE{self.0 as HANDLE}}
impl Drop for Handle{fn drop(&mut self){unsafe{CloseHandle(self.raw());}}}
fn creation(h:HANDLE)->R<u64>{
    let(mut c,mut e,mut k,mut u)=(FILETIME::default(),FILETIME::default(),FILETIME::default(),FILETIME::default());
    if unsafe{GetProcessTimes(h,&mut c,&mut e,&mut k,&mut u)}==0{return Err(std::io::Error::last_os_error().into())}
    Ok(((c.dwHighDateTime as u64)<<32)|c.dwLowDateTime as u64)
}
fn process(pid:u32)->R<Handle>{Handle::new(unsafe{OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION|SYNCH,0,pid)})}
fn image(h:HANDLE)->R<PathBuf>{
    let mut b=[0u16;32768];let mut n=b.len() as u32;
    if unsafe{QueryFullProcessImageNameW(h,0,b.as_mut_ptr(),&mut n)}==0{return Err(std::io::Error::last_os_error().into())}
    Ok(PathBuf::from(String::from_utf16(&b[..n as usize])?))
}
fn running(h:&Handle)->bool{unsafe{WaitForSingleObject(h.raw(),0)==WAIT_TIMEOUT}}
fn event_name(id:&str,kind:&str)->String{format!(r"Local\LifeAfterLauncher.V5.Installed.{id}.{kind}")}
fn new_event(id:&str,kind:&str)->R<Handle>{
    let s=w(&event_name(id,kind));let h=unsafe{CreateEventW(std::ptr::null(),1,0,s.as_ptr())};
    let result=Handle::new(h)?;
    if unsafe{GetLastError()}==ERROR_ALREADY_EXISTS{return Err(error("升级交接事件已存在"))}
    Ok(result)
}
fn open_event(id:&str,kind:&str)->R<Handle>{Handle::new(unsafe{OpenEventW(SYNCH|EVENT_SIGNAL,0,w(&event_name(id,kind)).as_ptr())})}
fn signal(h:&Handle)->R<()>{if unsafe{SetEvent(h.raw())}==0{Err(std::io::Error::last_os_error().into())}else{Ok(())}}
fn signaled(h:&Handle)->bool{unsafe{WaitForSingleObject(h.raw(),0)==WAIT_OBJECT_0}}
fn token(s:&str)->bool{uuid::Uuid::parse_str(s).is_ok_and(|u|u.to_string()==s)}
fn job_dir(i:&Identity,id:&str)->PathBuf{v5_data(&i.root).join("installed-update").join(id)}
fn journal(i:&Identity)->PathBuf{v5_data(&i.root).join(JOURNAL)}
fn result(i:&Identity,id:&str,target:&str,phase:&str,message:&str)->R<()>{
    write_json(&journal(i),&json!({"id":id,"version":target,"phase":phase,"message":message,"at":biz::now(),"acknowledged":false,"workerPid":std::process::id(),"workerCreated":creation(unsafe{GetCurrentProcess()})?}))
}
pub(super) fn state_result()->V{
    if crate::PORTABLE{return V::Null}
    if install_kind()!="installed"{return V::Null}
    let Ok(root)=expected_root()else{return V::Null};
    let p=v5_data(&root).join(JOURNAL);
    let Ok(mut v)=read_json(&p)else{return V::Null};
    if !v["id"].as_str().is_some_and(token)||!v["version"].as_str().is_some_and(|s|stable(s).is_some()){return V::Null}
    if matches!(v["phase"].as_str(),Some("waiting"|"installing"|"verifying"|"restarting")){
        let live=v["workerPid"].as_u64().and_then(|x|u32::try_from(x).ok()).and_then(|pid|process(pid).ok()).is_some_and(|h|running(&h)&&creation(h.raw()).ok()==v["workerCreated"].as_u64());
        if !live {
            // Avoid overwriting a terminal result committed concurrently by the worker.
            if read_json(&p).ok().as_ref()==Some(&v){
                v["phase"]=json!("error");v["message"]=json!("上次升级交接中断，未确认完成。请重新检查或手动修复安装。");v["at"]=json!(biz::now());
                let _=write_json(&p,&v);
            }else{return read_json(&p).unwrap_or_default()}
        }
    }
    v
}
pub(super) fn acknowledge(id:&V)->R{
    if crate::PORTABLE{return Err(error("本地测试版没有正式更新结果"))}
    let i=current_identity()?;
    let p=journal(&i);let mut v=read_json(&p)?;
    if id.as_str().is_none_or(|x|!token(x))||&v["id"]!=id||!matches!(v["phase"].as_str(),Some("done"|"error")){return Err(error("升级结果已变化"))}
    v["acknowledged"]=json!(true);write_json(&p,&v)?;Ok(ok(v))
}
struct Handoff{child:hot12::Spawned,ready:Handle,commit:Handle,abort:Handle,committed:bool}
static HANDOFF:Mutex<Option<Handoff>>=Mutex::new(None);
static STAGE_INSTALL_GATE:Mutex<()>=Mutex::new(());
// Hotfix downloads take place independently. Only their tiny active-head
// commit is coordinated with the worker's identity/authentication hand-off.
pub(super) fn commit_hotfix(f:impl FnOnce()->R<()>)->R<()>{
    let _guard=STAGE_INSTALL_GATE.lock().unwrap();
    if pending(){return Err(error("安装升级交接进行中；此次热更新未切换，后续检查将重试"))}
    f()
}
pub(super) fn pending()->bool{HANDOFF.lock().unwrap().is_some()}
fn upgrade_allowed(a:&V,current:&str,build:u64)->bool{
    let Some(cur)=version(current) else{return false};
    stable(a["version"].as_str().unwrap_or("")).is_some_and(|v|v>cur || v==cur && a["securityBuild"].as_u64().is_some_and(|b|b>build))
}
// Admission for both interactive NSIS and the unattended worker, before staging.
pub(crate) fn verify_reinstall14()->R<()>{
    let root=PathBuf::from(std::env::var_os("LA14_INSTALLED_ROOT").ok_or("缺少安装目录")?);
    let setup=PathBuf::from(std::env::var_os("LA14_SETUP_FILE").ok_or("缺少安装包")?);
    chain(&root)?;
    let previous=trusted_parent_build(&root.join(EXE))?;
    let next=env!("LA5_HF_BUILD").parse::<u32>()? as u64;
    if next<=previous||next>i32::MAX as u64{return Err(error("同版本安全构建未提高"))}
    let file=root.join("data/v5/feed-0.json");
    chain(file.parent().unwrap())?;
    ordinary(&file,false)?;
    if file.metadata()?.len()>8_388_608{return Err(error("安全策略缓存超限"))}
    let data:V=serde_json::from_slice(&fs::read(file)?)?;
    let policy=verify(&data["envelope"],0)?;
    let binding=&policy["updatePolicy"]["setup"];
    if binding["version"]!=VERSION || binding["securityBuild"]!=next
        || release_notice08::security_message(&policy,VERSION,previous).is_none()
        || release_notice08::security_message(&policy,VERSION,next).is_some(){
        return Err(error("安全策略与构建不匹配"))
    }
    let (_guard,sha,_)=read_locked(&setup,MAX_PACKAGE)?;
    if binding["sha256"]!=sha.to_ascii_lowercase(){return Err(error("整包与签名策略不匹配"))}
    Ok(())
}
fn trusted_parent_build(p:&Path)->R<u64>{
    if p.metadata()?.len()>128*1024*1024{return Err(error("启动器文件超限"))}
    let data=fs::read(p)?;
    let marker=format!("LA5-HF12|org.lifeafter.graphicslauncher|win64-1|runtime|{VERSION}|");
    let mut builds=data.windows(marker.len()).enumerate().filter(|(_,s)|*s==marker.as_bytes()).filter_map(|(i,_)|{
        let tail=&data[i+marker.len()..];
        let n=tail.iter().take(11).position(|&b|b==b'|')?;
        if !tail[n..].starts_with(b"|END12"){return None}
        std::str::from_utf8(&tail[..n]).ok()?.parse::<u32>().ok().map(u64::from)
    });
    let b=builds.next().ok_or("无法确认当前安全构建")?;
    if builds.any(|v|v!=b){return Err(error("当前安全构建冲突"))}
    Ok(b)
}
// A running hotfix may have been withdrawn since startup. Preserve independent
// worker authorization and avoid blaming the updater for a stale parent.
pub(super) fn ensure_handoff_host()->R<()>{
    if hot12::running_revision().is_some(){
        let i=current_identity()?;
        if !hot12::worker_parent_ok(&i,&std::env::current_exe()?){
            return Err(error("本次运行的热更新已撤回或更换。请从托盘完全退出启动器，从原安装入口重新打开，再检查更新。"))
        }
    }
    Ok(())
}
pub(super) fn prepare(a:&V,downloaded:&Path)->R<()>{
    let _guard=STAGE_INSTALL_GATE.lock().unwrap();
    ensure_handoff_host()?;
    prepare_with(a,downloaded,true)
}
fn prepare_with(a:&V,downloaded:&Path,allow_override:bool)->R<()>{
    if crate::PORTABLE{return Err(error("本地测试版不提供正式在线升级"))}
    if test(){return Err(error("隔离测试禁止真实安装"))}
    let i=current_identity()?;
    if !upgrade_allowed(a,&i.version,super::pe12::running_build()){return Err(error("安装版本并非更新"))}
    let _verified=verify_package(&i.root,a,downloaded)?;
    let mut pending=HANDOFF.lock().unwrap();
    if pending.is_some(){return Err(error("已有安装交接任务"))}
    let id=uuid::Uuid::new_v4().to_string();
    let dir=job_dir(&i,&id);make_dir(&dir)?;
    let worker=dir.join("worker.exe");
    if worker.exists(){return Err(error("升级工作器目录已占用"))}
    let (source,expected,_source_lock)=hot12::worker_source(&i,allow_override)?;
    let is_component=expected!=i.sha;
    fs::copy(&source,&worker)?;
    let (_worker_lock,sha,_)=read_locked(&worker,MAX_PACKAGE)?;
    if sha!=expected{return Err(error("升级工作器摘要不匹配"))}
    let req=json!({"id":id,"workerSha":expected,"asset":a,"oldVersion":i.version,"oldSha":i.sha,"parentPid":std::process::id(),"parentCreated":creation(unsafe{GetCurrentProcess()})?});
    write_json(&dir.join("request.json"),&req)?;
    let ready=new_event(&id,"ready")?;
    let commit=new_event(&id,"commit")?;
    let abort=new_event(&id,"abort")?;
    // If a host job disallows breakaway, dispatch fails and the current launcher
    // stays open instead of assuming that a child can survive shutdown.
    let begin=(||->R<hot12::Spawned>{
    let mut child=hot12::spawn_worker(&worker,&id,&i.root)?;
    let deadline=std::time::Instant::now()+Duration::from_secs(45);
    while !signaled(&ready){
        if let Some(s)=child.try_wait()?{return Err(format!("升级工作器未就绪（{s}）").into())}
        if std::time::Instant::now()>=deadline{
            let _=signal(&abort);
            if child.kill().is_err()&&!matches!(child.try_wait(),Ok(Some(_))){return Err(error("升级工作器未确认结束；未提交，启动器未退出"))}
            let _=child.wait();return Err(error("升级工作器未确认就绪，启动器未退出"))
        }
        thread::sleep(Duration::from_millis(100));
    }
    if child.try_wait()?.is_some(){return Err(error("升级工作器已提前结束"))}
    Ok(child)})();
    let child=match begin{Ok(child)=>child,Err(e) if is_component=>{
        // Never retry after COMMIT. This job can only be uncommitted here; its
        // abort signal is set before falling back to a fresh built-in worker.
        let _=signal(&abort);drop(pending);
        hot12::worker_observed(&i.root,&expected,"rejected",&format!("签名更新器在交接就绪前失败：{e}"));
        let _=result(&i,&id,&i.version,"error",&format!("签名更新器交接前失败，重试内置更新器：{e}"));
        return prepare_with(a,downloaded,false)
    },Err(e)=>return Err(e)};
    if is_component{hot12::worker_observed(&i.root,&expected,"healthy","签名工作器已启动且通过独立就绪确认；尚未提交安装");}
    *pending=Some(Handoff{child,ready,commit,abort,committed:false});
    Ok(())
}
pub fn startup_blocked()->bool{
    if crate::PORTABLE{return false}
    if test(){return false}
    let Ok(root)=expected_root()else{return false};
    if !same(&root.join(EXE),&std::env::current_exe().unwrap_or_default()){return false}
    if root.join(".v5-install.pending").exists(){return true}
    let Ok(v)=read_json(&v5_data(&root).join(JOURNAL))else{return false};
    matches!(v["phase"].as_str(),Some("waiting"|"installing"|"verifying"))
       && v["workerPid"].as_u64().and_then(|n|u32::try_from(n).ok()).and_then(|pid|process(pid).ok())
       .is_some_and(|h|running(&h)&&creation(h.raw()).ok()==v["workerCreated"].as_u64())
}
// The restarted app signals only after its real window/data initialization.
pub fn signal_startup_health(){
    if crate::PORTABLE{return}
    if test(){return}
    let args:Vec<String>=std::env::args().collect();
    if args.len()!=5||args[1]!=HEALTH||!token(&args[2])||!matches!(args[3].as_str(),"health"|"health-recovery")||args[4]!=VERSION{return}
    let Ok(i)=current_identity()else{return};
    let id=&args[2];let Ok(q)=read_json(&job_dir(&i,id).join("request.json"))else{return};
    if args[3]=="health" && q["asset"]["securityBuild"].as_u64().is_some_and(|b|super::pe12::running_build()<b){return}
    if q["id"]!=*id||!(q["asset"]["version"]==VERSION || (args[3]=="health-recovery"&&q["oldVersion"]==VERSION&&q["oldSha"]==i.sha)){return}
    let Ok(j)=read_json(&journal(&i))else{return};
    if j["id"]!=*id||!matches!(j["phase"].as_str(),Some("restarting"|"error")){return}
    let live=j["workerPid"].as_u64().and_then(|n|u32::try_from(n).ok()).and_then(|pid|process(pid).ok()).is_some_and(|h|running(&h)&&creation(h.raw()).ok()==j["workerCreated"].as_u64()&&image(h.raw()).is_ok_and(|p|same(&p,&job_dir(&i,id).join("worker.exe"))));
    if live{if let Ok(h)=open_event(id,&args[3]){let _=signal(&h);}}
}
pub fn confirm_handoff_exit()->R<()>{
    if test(){return Err(error("测试模式禁止安装退出"))}
    let mut p=HANDOFF.lock().unwrap();
    let h=p.as_mut().ok_or("没有待交接的更新任务")?;
    if h.child.try_wait()?.is_some()||!signaled(&h.ready){return Err(error("升级工作器已失效，启动器不会退出"))}
    signal(&h.commit)?;h.committed=true;Ok(())
}
pub fn cancel_handoff(){
    if let Ok(mut p)=HANDOFF.lock(){
        if p.as_ref().is_some_and(|h|!h.committed){if let Some(h)=p.take(){let _=signal(&h.abort);}}
    }
}
fn setup_args(dir:&Path)->R<String>{
    let s=dir.to_str().ok_or("安装目录编码无效")?;
    if !dir.is_absolute()||s.contains('"')||s.contains('\r')||s.contains('\n'){return Err(error("安装目录不安全"))}
    Ok(format!("/D={s}"))
}
trait InstallOps{
    fn stage(&mut self,phase:&str,message:&str)->R<()>;
    fn wait_parent(&mut self)->R<()>;
    fn invoke(&mut self)->R<()>;
    fn verify_new(&mut self)->R<()>;
    fn restart(&mut self)->R<()>;
}
fn run_after_ready(ops:&mut impl InstallOps)->R<()>{
    ops.stage("waiting","正在等待原启动器退出")?;
    let run=(||->R<()>{
        ops.wait_parent()?;
        ops.stage("installing","正在运行已验证的 V5 安装程序")?;
        ops.invoke()?;
        ops.stage("verifying","正在核验新安装程序及版本")?;
        ops.verify_new()?;
        ops.stage("restarting","已核验新版本，正在重新启动")?;
        ops.restart()?;
        ops.stage("done","安装升级完成，已启动新版本")?;Ok(())
    })();
    if let Err(ref e)=run{let _=ops.stage("error",&e.to_string());}
    run
}
struct RealOps{i:Identity,id:String,asset:V,parent:Handle,commit:Handle,abort:Handle,child:Option<Child>}
impl RealOps{
    fn target(&self)->&str{self.asset["version"].as_str().unwrap_or("")}
    fn package(&self)->PathBuf{v5_data(&self.i.root).join("downloads").join(self.asset["name"].as_str().unwrap_or(""))}
    fn launch_and_health(&mut self,now:&Identity,kind:&str)->R<()>{
        let (locked,sha,_)=read_locked(&now.exe,MAX_PACKAGE)?;
        if sha!=now.sha{return Err(error("新启动器摘要变化"))}
        let event=new_event(&self.id,kind)?;
        self.child=Some(Command::new(&now.exe).args([HEALTH,&self.id,kind,&now.version]).current_dir(&now.root).spawn()?);
        drop(locked);
        let deadline=std::time::Instant::now()+Duration::from_secs(25);
        loop{
            if let Some(s)=self.child.as_mut().unwrap().try_wait()?{return Err(format!("启动器在初始化前退出（{s}）").into())}
            if signaled(&event){
                thread::sleep(Duration::from_millis(350));
                if self.child.as_mut().unwrap().try_wait()?.is_none(){return Ok(())}
                return Err(error("启动器初始化后异常退出"));
            }
            if std::time::Instant::now()>=deadline{return Err(error("未收到启动器初始化确认"))}
            thread::sleep(Duration::from_millis(100));
        }
    }
    fn recover_verified(&mut self)->String{
        if running(&self.parent){return "原启动器仍运行，未重新启动。".into()}
        if let Some(c)=self.child.as_mut(){
            if matches!(c.try_wait(),Ok(None)){return "已创建启动器进程但未确认初始化，未重复启动。".into()}
        }
        let Ok(now)=identity()else{return "没有可验证的安装程序，未启动；请使用正式安装包修复。".into()};
        if !same(&now.exe,&self.i.exe)||!(now.version==self.target()||(now.version==self.i.version&&now.sha==self.i.sha)){return "安装路径或版本不符，未重新启动。".into()}
        if now.sha!=self.i.sha && self.asset["securityBuild"].as_u64().is_some_and(|b|trusted_parent_build(&now.exe).ok()!=Some(b)){
            return "新安全构建未核实，已停止自动启动。".into()
        }
        let label=if now.version==self.i.version && now.sha==self.i.sha{"原版本"}else{"新版本"};
        match self.launch_and_health(&now,"health-recovery"){
            Ok(())=>format!("已验证并重新打开{label}。"),
            Err(e)=>format!("未确认{label}成功启动：{e}"),
        }
    }
}
impl InstallOps for RealOps{
    fn stage(&mut self,phase:&str,message:&str)->R<()>{result(&self.i,&self.id,self.target(),phase,message)}
    fn wait_parent(&mut self)->R<()>{
        let deadline=std::time::Instant::now()+Duration::from_millis(WAIT_MS as u64);
        while !signaled(&self.commit){
            if signaled(&self.abort)||!running(&self.parent)||std::time::Instant::now()>=deadline{return Err(error("未收到原启动器确认退出，升级已停止"))}
            thread::sleep(Duration::from_millis(50));
        }
        if signaled(&self.abort){return Err(error("升级交接已取消"))}
        if unsafe{WaitForSingleObject(self.parent.raw(),WAIT_MS)}!=WAIT_OBJECT_0{return Err(error("原启动器未按时退出，升级已停止"))}
        Ok(())
    }
    fn invoke(&mut self)->R<()>{
        // Recheck exact registered identity and package immediately before creation.
        let now=identity()?;
        if now.version!=self.i.version||now.sha!=self.i.sha||!same(&now.exe,&self.i.exe){return Err(error("安装目标已变化，升级取消"))}
        crate::hub::migration_ready(&self.i.root.join("data"))?;
        let p=self.package();let _locked=verify_package(&self.i.root,&self.asset,&p)?;
        let status=Command::new(&p).args(["/S","--updated"]).raw_arg(setup_args(&self.i.root)?)
           .current_dir(&self.i.root).status()?;
        if !status.success(){return Err(format!("安装程序退出码：{:?}",status.code()).into())}
        Ok(())
    }
    fn verify_new(&mut self)->R<()>{
        let now=identity()?;
        if let Some(b)=self.asset["securityBuild"].as_u64(){if trusted_parent_build(&now.exe)?!=b{return Err(error("安装后的安全构建与签名声明不符"))}}
        if now.version!=self.target()||!same(&now.exe,&self.i.exe){return Err(error("新安装版路径、版本或摘要验证失败"))}
        Ok(())
    }
    fn restart(&mut self)->R<()>{
        let now=identity()?;
        if now.version!=self.target()||!same(&now.exe,&self.i.exe){return Err(error("新启动器验证失败，未重新启动"))}
        self.launch_and_health(&now,"health")
    }
}
fn worker(id:&str)->R<()>{
    if crate::PORTABLE||test()||!token(id){return Err(error("无效的安装工作器"))}
    let i=identity()?;
    if i.version!=VERSION{return Err(error("工作器版本与原安装版不一致"))}
    let dir=job_dir(&i,id);chain(&dir)?;
    let exe=dir.join("worker.exe");
    if !same(&exe,&std::env::current_exe()?){return Err(error("工作器运行路径无效"))}
    let (_,sha,_)=read_locked(&exe,MAX_PACKAGE)?;
    // A copied worker may instead be the independently signed updater image.
    let q=read_json(&dir.join("request.json"))?;
    if q["id"]!=id||!hot12::worker_authorized(&i,&sha,&q){return Err(error("升级交接标识或签名工作器不匹配"))}
    let a=q["asset"].clone();
    let name=asset_name(&a)?;
    if !upgrade_allowed(&a,&i.version,0){return Err(error("升级版本不合法"))}
    let parent=process(u32::try_from(q["parentPid"].as_u64().ok_or("缺少原进程")?)?)?;
    if !running(&parent)||creation(parent.raw())?!=q["parentCreated"].as_u64().ok_or("缺少原进程创建时间")?||!hot12::worker_parent_ok(&i,&image(parent.raw())?){return Err(error("原启动器进程身份已变化"))}
    let ready=open_event(id,"ready")?;let commit=open_event(id,"commit")?;let abort=open_event(id,"abort")?;
    // Local request JSON is not a source of trust. Re-obtain the exact
    // publisher metadata independently, with no mirror API trust fallback.
    let build=if a["version"]==i.version{trusted_parent_build(&image(parent.raw())?)?.max(trusted_parent_build(&i.exe)?)}else{0};
    let verified=super::release_for_installed_worker(&i.root,build)?;
    if a!=verified{return Err(error("官方发行清单变化，未安装"))}
    let package=v5_data(&i.root).join("downloads").join(name);
    let _locked=verify_package(&i.root,&a,&package)?;
    if signaled(&abort)||!running(&parent){return Err(error("原启动器已结束或取消"))}
    // Keep package share lock across handshake, wait and the second digest check.
    let mut ops=RealOps{i,id:id.to_owned(),asset:a,parent,commit,abort,child:None};
    let target=ops.target().to_owned();
    result(&ops.i,id,&target,"waiting","工作器已验证并取得原启动器进程")?;
    signal(&ready)?;
    let outcome=run_after_ready(&mut ops);
    if let Err(ref e)=outcome{
        let recovery=ops.recover_verified();
        let _=result(&ops.i,id,&target,"error",&format!("{e}；{recovery}"));
        // Error is persisted with recovery details; avoid the outer preflight error handler
        // replacing it with less useful text.
        std::process::exit(1);
    }
    outcome
}
pub fn worker_main()->bool{
    let args:Vec<String>=std::env::args().collect();
    // Never run the archived 09 online portable worker modes from 10.
    if matches!(args.get(1).map(String::as_str),Some("--v5-portable-update-worker"|"--v5-portable-recovery-worker")){return true}
    if args.get(1).map(String::as_str)!=Some(MODE){return false}
    if args.len()!=3{return true}
    if let Err(e)=worker(&args[2]){
        if let Ok(i)=identity(){let id=&args[2];if token(id)&&same(&job_dir(&i,id).join("worker.exe"),&std::env::current_exe().unwrap_or_default()){if let Ok(q)=read_json(&job_dir(&i,id).join("request.json")){if let Some(v)=q["asset"]["version"].as_str().filter(|s|stable(s).is_some()){let _=result(&i,id,v,"error",&e.to_string());}}}}
        std::process::exit(1);
    }true
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn installer09_marker_strict(){
        let s=format!("[Installation]\nProduct={PRODUCT}\nVersion=5.1.0\nExeSHA256={}","a".repeat(64));
        assert_eq!(parse_marker(&s).unwrap().0,"5.1.0");
        assert!(parse_marker(&s.replace("5.1.0","4.1.0")).is_err());
        assert!(parse_marker(&(s+"\nVersion=5.0.0")).is_err());
        assert!(asset_name(&json!({"name":"LifeAfterLauncher-Setup-4.1.0.exe","kind":"installed","version":"4.1.0","digest":"a".repeat(64),"size":2048})).is_err());
    }
    #[test]fn installer09_exact_package_and_digest(){
        let root=std::env::temp_dir().join(format!("la-v5-fixture-{}",uuid::Uuid::new_v4()));
        let dir=v5_data(&root).join("downloads");
        make_dir(&dir).unwrap();let p=dir.join("LifeAfterLauncher-Setup-5.1.0.exe");
        let mut b=vec![0u8;2048];b[0..2].copy_from_slice(b"MZ");fs::write(&p,&b).unwrap();
        let a=json!({"name":p.file_name().unwrap().to_string_lossy(),"kind":"installed","version":"5.1.0","size":2048,"digest":Sha256::digest(&b).iter().map(|x|format!("{x:02x}")).collect::<String>()});
        assert!(verify_package(&root,&a,&p).is_ok());
        b[12]=1;fs::write(&p,&b).unwrap();assert!(verify_package(&root,&a,&p).is_err());
        assert!(verify_package(&root,&a,&root.join("wrong.exe")).is_err());
        assert!(setup_args(Path::new(r"C:\Program Files\Launcher")).unwrap().ends_with("Program Files\\Launcher"));
    }
    struct Mock{calls:Vec<String>,fail:Option<&'static str>}
    impl Mock{fn call(&mut self,v:&str)->R<()>{self.calls.push(v.into());if self.fail==Some(v){Err(error("离线注入失败"))}else{Ok(())}}}
    impl InstallOps for Mock{
        fn stage(&mut self,p:&str,_:&str)->R<()>{self.call(p)}
        fn wait_parent(&mut self)->R<()>{self.call("wait-parent")}
        fn invoke(&mut self)->R<()>{self.call("installer-exit")}
        fn verify_new(&mut self)->R<()>{self.call("verify-version")}
        fn restart(&mut self)->R<()>{self.call("restart-exe")}
    }
    #[test]fn installer09_state_machine_and_no_restart_on_failure(){
        let mut m=Mock{calls:vec![],fail:None};run_after_ready(&mut m).unwrap();
        assert_eq!(m.calls,["waiting","wait-parent","installing","installer-exit","verifying","verify-version","restarting","restart-exe","done"]);
        for fail in ["wait-parent","installer-exit","verify-version","restart-exe"]{
            let mut m=Mock{calls:vec![],fail:Some(fail)};assert!(run_after_ready(&mut m).is_err());assert_eq!(m.calls.last().unwrap(),"error");
            if fail!="restart-exe"{assert!(!m.calls.iter().any(|s|s=="restart-exe"))}
            assert!(!m.calls.iter().any(|s|s=="done"));
        }
    }
    #[test]
    fn installer10_original_registered_icon_contract(){
        let real=r"D:\Program Files (x86)\lal\lifeafter-graphics-launcher\明日之后画质启动器.exe";
        for icon in [format!("{real},0"),format!("\"{real}\",0"),format!("\"{real}\""),real.into()]{
            assert_eq!(parse_display_icon(&icon).unwrap(),PathBuf::from(real));
        }
        for bad in [r"C:\other\LifeAfterLauncherV5.exe,0",r"\\host\share\明日之后画质启动器.exe",r"D:\other\..\明日之后画质启动器.exe",r"D:\other\明日之后画质启动器.exe,1","foo.exe"]{
            assert!(parse_display_icon(bad).is_err(),"{bad}");
        }
        assert!(KEY.ends_with("07122ce9-2e69-568a-b86c-28b264da7299"));
    }
    #[test]
    fn installer10_custom_root_identity_and_v4_data_isolation(){
        let root=std::env::temp_dir().join(format!("la-10 custom 安装 {}",uuid::Uuid::new_v4()));
        make_dir(&v5_data(&root).join("downloads")).unwrap();
        let exe=root.join(EXE);let mut b=vec![0;2048];b[..2].copy_from_slice(b"MZ");
        fs::write(&exe,&b).unwrap();
        let hash=Sha256::digest(&b).iter().map(|x|format!("{x:02x}")).collect::<String>();
        fs::write(root.join(MARKER),format!("[Installation]\nProduct={PRODUCT}\nVersion=5.0.0\nExeSHA256={hash}")).unwrap();
        let icon=format!("{}{}" ,exe.display(),",0");
        let i=identity_at(&root,"",&icon,"5.0.0").unwrap();
        assert_eq!(i.exe,exe);
        assert!(identity_at(&root,root.to_str().unwrap(),&icon,"5.0.0").is_ok());
        assert!(identity_at(&root,std::env::temp_dir().to_str().unwrap(),&icon,"5.0.0").is_err());
        assert!(identity_at(&root,"",&icon,"4.1.0").is_err());
        fs::write(root.join(".v5-install.pending"),b"in progress").unwrap();
        assert!(identity_at(&root,"",&icon,"5.0.0").is_err());
        let old=root.join("data").join("downloads");make_dir(&old).unwrap();let name="LifeAfterLauncher-Setup-5.0.1.exe";
        fs::write(old.join(name),&b).unwrap();let official=v5_data(&root).join("downloads").join(name);fs::write(&official,&b).unwrap();
        let a=json!({"name":name,"kind":"installed","version":"5.0.1","size":2048,"digest":hash});
        assert!(verify_package(&root,&a,&official).is_ok());
        assert!(verify_package(&root,&a,&old.join(name)).is_err());
        assert!(job_dir(&i,"sample").starts_with(v5_data(&root)));
        assert_eq!(journal(&i),v5_data(&root).join(JOURNAL));
        assert_eq!(fs::read(old.join(name)).unwrap(),b);
    }
    struct Fixture10Ops{
        old:Identity,parent:Handle,child:Child,req:V,package:PathBuf,registry:PathBuf,
        new_sha:String,steps:Vec<String>,id:String
    }
    impl Fixture10Ops{
        fn fixture_identity(&self,version:&str)->R<Identity>{
            let r=read_json(&self.registry)?;
            if r["DisplayVersion"]!=version{return Err(error("fixture registry version mismatch"))}
            identity_at(&self.old.root,r["InstallLocation"].as_str().unwrap_or(""),
                r["DisplayIcon"].as_str().ok_or("fixture registry DisplayIcon missing")?,version)
        }
    }
    impl InstallOps for Fixture10Ops{
        fn stage(&mut self,p:&str,message:&str)->R<()>{
            self.steps.push(p.into());result(&self.old,&self.id,self.req["version"].as_str().unwrap(),p,message)
        }
        fn wait_parent(&mut self)->R<()>{
            if !running(&self.parent)||!same(&image(self.parent.raw())?,&self.old.exe){
                return Err(error("fixture parent identity mismatch"))
            }
            if unsafe{WaitForSingleObject(self.parent.raw(),30_000)}!=WAIT_OBJECT_0{return Err(error("fixture parent did not exit"))}
            if !self.child.wait()?.success(){return Err(error("fixture parent exit failed"))}
            self.steps.push("exact-parent-exited".into());Ok(())
        }
        fn invoke(&mut self)->R<()>{
            let verified=self.fixture_identity(&self.old.version)?;
            assert_eq!(verified.sha,self.old.sha);
            let _locked=verify_package(&self.old.root,&self.req,&self.package)?;
            self.steps.push("data-v5-digest-verified".into());
            let status=Command::new(&self.package).args(["/S","--updated"]).raw_arg(setup_args(&self.old.root)?).current_dir(&self.old.root).status()?;
            self.steps.push(format!("installer-exit-{:?}",status.code()));
            if status.success(){Ok(())}else{Err(format!("fixture installer failed: {status}").into())}
        }
        fn verify_new(&mut self)->R<()>{
            let next=self.fixture_identity(self.req["version"].as_str().unwrap())?;
            assert_eq!(next.sha,self.new_sha);assert!(same(&next.exe,&self.old.exe));
            self.steps.push("same-chinese-exe-registry-marker-hash-verified".into());Ok(())
        }
        fn restart(&mut self)->R<()>{
            let next=self.fixture_identity(self.req["version"].as_str().unwrap())?;
            let p=next.root.join("fixture-starts.txt");
            let prior=fs::read_to_string(&p).unwrap_or_default();
            let (locked,h,_)=read_locked(&next.exe,MAX_PACKAGE)?;assert_eq!(h,next.sha);
            let status=Command::new(&next.exe).current_dir(&next.root).status()?;drop(locked);
            let now=fs::read_to_string(&p)?;
            assert!(status.success()&&now.starts_with(&prior)&&now[prior.len()..].contains(next.version.as_str()));
            self.steps.push("inert-new-exe-started".into());Ok(())
        }
    }
    /// Separate, single-use 10 fixture; the production binary does not contain this
    /// path or environment injection. Never point this harness at the real registry.
    #[test]
    fn installer10_real_inert_fixture_end_to_end(){
        let Some(dir)=std::env::var_os("LA5_INSTALL_FIXTURE_ROOT").map(PathBuf::from)else{
            println!("SKIP: exact dated 10 inert fixture environment not supplied");return
        };
        let allowed=Path::new(r"E:\Work\一键启动\临时文件\2026-12-29\小月-v5无缝升级10\installer\worker-e2e-01");
        assert!(same(&dir,allowed),"only the separately built 10 inert case may be consumed");
        chain(&dir).unwrap();
        let expected=|name:&str|{
            let s=std::env::var(name).expect("expected independent fixture SHA256");
            assert!(digest(&s));s.to_ascii_lowercase()
        };
        let old_sha=expected("LA5_INSTALL_FIXTURE_OLD_SHA256");
        let new_sha=expected("LA5_INSTALL_FIXTURE_NEW_SHA256");
        let setup_sha=expected("LA5_INSTALL_FIXTURE_SETUP_SHA256");
        let root=dir.join("fixture V5 application");let registry=dir.join("fixture-registry.json");
        let r=read_json(&registry).unwrap();
        assert_eq!(r["DisplayVersion"],"5.0.0");
        let old=identity_at(&root,r["InstallLocation"].as_str().unwrap_or(""),
            r["DisplayIcon"].as_str().unwrap(),"5.0.0").unwrap();
        assert_eq!(old.sha,old_sha);
        let sentinels=[root.join("data").join("sentinel.json"),v5_data(&root).join("sentinel.json")];
        let before=sentinels.iter().map(|p|fs::read(p).unwrap()).collect::<Vec<_>>();
        let source=dir.join("new").join("Fixture-Setup-5.0.1.exe");
        let (_source,sha,size)=read_locked(&source,MAX_PACKAGE).unwrap();assert_eq!(sha,setup_sha);
        let downloads=v5_data(&root).join("downloads");make_dir(&downloads).unwrap();
        let name="LifeAfterLauncher-Setup-5.0.1.exe";let package=downloads.join(name);
        assert!(!package.exists(),"fixture is single-use");
        fs::copy(&source,&package).unwrap();
        let req=json!({"kind":"installed","version":"5.0.1","name":name,"digest":setup_sha,"size":size});
        let child=Command::new(&old.exe).arg("--wait").current_dir(&root).spawn().unwrap();
        let parent=process(child.id()).unwrap();let born=creation(parent.raw()).unwrap();
        assert!(born>0);assert!(same(&image(parent.raw()).unwrap(),&old.exe));
        let id=uuid::Uuid::new_v4().to_string();
        let mut ops=Fixture10Ops{old,parent,child,req,package,registry,new_sha,steps:vec![],id};
        run_after_ready(&mut ops).unwrap();
        for (path,saved) in sentinels.iter().zip(before){assert_eq!(fs::read(path).unwrap(),saved)}
        assert_eq!(read_json(&journal(&ops.old)).unwrap()["phase"],"done");
        assert!(!root.join("data").join(JOURNAL).exists());
        println!("10 INERT end-to-end: parent birth={born}, steps={:?}; both old data and new V5 sentinels preserved",ops.steps);
    }

}
