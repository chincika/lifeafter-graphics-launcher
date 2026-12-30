//! Private, versioned pipe bridge to the Codex-line 1.8.9 engine. No global mouse/keyboard
//! hooks in this process. Opening the page or reading status starts nothing.
use std::{fs::{self,File,OpenOptions},io::{self,Read,Write,BufRead,BufReader},os::windows::{fs::{MetadataExt,OpenOptionsExt},process::CommandExt,io::AsRawHandle},path::{Path,PathBuf},process::{Command,Child,ChildStdin,Stdio},sync::{Arc,Mutex,Condvar,mpsc::{self,Receiver}},thread,time::Duration};
use sha2::{Digest,Sha256};
use windows_sys::Win32::{Foundation::{CloseHandle,HANDLE},System::{JobObjects::*,Threading::CREATE_NO_WINDOW}};
const HELPER:&str="falcon-wgc.exe";
const HELPER_SHA:&str=include_str!("falcon-wgc.sha256");
const ENGINE_SHA:&str=include_str!("falcon-engine.sha256");
#[derive(Debug,Clone,Default,PartialEq,Eq)]pub struct ToolState{pub running:bool,pub enabled:bool,pub diagnostic:bool,pub foreground:bool,pub detail:String,pub vision:String,pub hook:String,pub input:Option<[u64;6]>,pub visual_counts:Option<[u64;8]>,pub hold_counts:Option<[u64;7]>,pub timing:Option<[u64;3]>,pub gate:u8,pub fault:Option<crate::tool_log::Failure>,pub error:String}
#[derive(Debug,Clone,Copy,PartialEq,Eq,Default)]pub enum ToolMode{#[default]Off,Mapping,Diagnostic}
#[derive(Debug,Clone,PartialEq,Eq)]pub struct ToolConfig{pub cps:u32,pub hold_ms:u32,pub visual:bool,pub target_path:String}
impl Default for ToolConfig{fn default()->Self{Self{cps:8,hold_ms:220,visual:true,target_path:String::new()}}}
impl ToolConfig{fn encode(&self)->Result<String,String>{if !(2..=16).contains(&self.cps)||!(100..=600).contains(&self.hold_ms){return Err("连点参数超出范围。".into())}let p=&self.target_path;let path=Path::new(p);
 if !p.is_empty()&&(!path.is_absolute()||p.starts_with(r"\\")||p.len()>925||p.chars().any(char::is_control)||!path.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.eq_ignore_ascii_case("lifeafter.exe"))){return Err("只允许选择本机明日之后客户端 lifeafter.exe。".into())}
 Ok(format!("CONFIG {} {} {} {}",self.cps,self.hold_ms,self.visual as u8,if p.is_empty(){"-".into()}else{p.as_bytes().iter().map(|b|format!("{b:02x}")).collect::<String>()}))}}
type Sig=Arc<(Mutex<bool>,Condvar)>;type Store=Arc<Mutex<(u64,ToolState)>>;
#[derive(Default)]pub struct ToolEngine{state:Store,serial:Arc<Mutex<()>>,cancel:Option<Sig>}
fn signal(s:&Sig){let mut v=s.0.lock().unwrap_or_else(|x|x.into_inner());*v=true;s.1.notify_all()}
fn cancelled(s:&Sig)->bool{*s.0.lock().unwrap_or_else(|x|x.into_inner())}
fn publish(st:&Store,n:u64,v:ToolState){if let Ok(mut x)=st.lock(){if x.0==n{x.1=v}}}
impl ToolEngine{
 pub fn snapshot(&self)->ToolState{self.state.lock().unwrap_or_else(|x|x.into_inner()).1.clone()}
 pub fn stop(&mut self){if let Some(s)=self.cancel.take(){signal(&s)}let mut v=self.state.lock().unwrap_or_else(|x|x.into_inner());v.0=v.0.wrapping_add(1);v.1=ToolState::default()}
 pub fn set_mode(&mut self,root:&Path,mode:ToolMode,cfg:ToolConfig)->Result<(),String>{self.stop();if mode==ToolMode::Off{return Ok(())}if !root.is_absolute(){return Err("找不到安装目录。".into())}let conf=cfg.encode()?;let root=root.to_path_buf();let sig:Sig=Default::default();let cancel=sig.clone();let st=self.state.clone();let n={let mut q=st.lock().unwrap_or_else(|x|x.into_inner());q.1.detail="正在校验并连接工具引擎…".into();q.0};let serial=self.serial.clone();
 thread::Builder::new().name("falcon-host".into()).spawn(move||{let _order=serial.lock().unwrap_or_else(|x|x.into_inner());if cancelled(&sig){return}
 if let Err(e)=run(&root,mode,&conf,&sig,&st,n){if let Ok(mut x)=st.lock(){if x.0==n{x.1.running=false;x.1.enabled=false;x.1.diagnostic=false;x.1.error=e.clone();x.1.detail=e;}}}}).map_err(|_|"无法启动工具控制线程。".to_string())?;
 self.cancel=Some(cancel);Ok(())}}
impl Drop for ToolEngine{fn drop(&mut self){self.stop();let start=std::time::Instant::now();while start.elapsed()<Duration::from_millis(450){if self.serial.try_lock().is_ok(){break}thread::sleep(Duration::from_millis(5));}}}
struct Job(HANDLE);
impl Job{fn make()->Result<Self,String>{unsafe{let j=CreateJobObjectW(std::ptr::null(),std::ptr::null());if j.is_null(){return Err("无法创建工具进程保护。".into())}let o=Self(j);let mut x:JOBOBJECT_EXTENDED_LIMIT_INFORMATION=std::mem::zeroed();x.BasicLimitInformation.LimitFlags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;if SetInformationJobObject(j,JobObjectExtendedLimitInformation,&x as *const _ as _,std::mem::size_of_val(&x)as u32)==0{return Err("无法设置退出回收保护。".into())}Ok(o)}}
 fn bind(&self,c:&Child)->bool{unsafe{AssignProcessToJobObject(self.0,c.as_raw_handle()as HANDLE)!=0}}}
impl Drop for Job{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
const NO_LINK:u32=0x400;
fn local(p:&Path,want_dir:bool)->Result<(),String>{let m=fs::symlink_metadata(p).map_err(|_|"工具组件缺失，请重新安装启动器。".to_string())?;if m.file_attributes()&NO_LINK!=0||m.is_dir()!=want_dir{return Err("工具组件路径无效；不会启动。".into())}Ok(())}
fn pin(p:&Path,h:&str)->Result<File,String>{local(p,false)?;let mut f=OpenOptions::new().read(true).share_mode(1).open(p).map_err(|_|"无法只读锁定工具组件。".to_string())?;let m=f.metadata().map_err(|_|"无法读取组件信息。")?;if !m.is_file()||m.len()==0||m.len()>16*1024*1024{return Err("工具组件大小不正确。".into())}
 let mut sha=Sha256::new();let mut b=[0u8;65536];loop{let n=f.read(&mut b).map_err(|_|"无法验证工具文件。")?;if n==0{break}sha.update(&b[..n]);}if !sha.finalize().iter().map(|b|format!("{b:02x}")).collect::<String>().eq_ignore_ascii_case(h.trim()){return Err("工具文件与已审核 1.8.9 版本不一致；不会启动。".into())}Ok(f)}
fn decode(v:&str)->Option<String>{if v=="-"{return Some(String::new())}if v.is_empty()||v.len()>4096||v.len()%2!=0||!v.is_ascii(){return None}let b:Option<Vec<u8>>=(0..v.len()).step_by(2).map(|i|u8::from_str_radix(&v[i..i+2],16).ok()).collect();String::from_utf8(b?).ok()}
fn counts<const N:usize>(s:&str)->Option<Option<[u64;N]>>{if s=="-"{return Some(None)}let xs=s.split(',').map(str::parse::<u64>).collect::<Result<Vec<_>,_>>().ok()?;Some(Some(xs.try_into().ok()?))}
fn flag(s:&str)->Option<bool>{match s{"1"=>Some(true),"0"=>Some(false),_=>None}}
fn failure(s:&str)->Option<Option<crate::tool_log::Failure>>{if s=="-"{return Some(None)}let a:Vec<_>=s.split(',').collect();if a.len()!=7{return None}fn opt<T:std::str::FromStr>(s:&str)->Option<Option<T>>{if s=="-"{Some(None)}else{Some(Some(s.parse().ok()?))}}let seq=a[0].parse::<u64>().ok()?;if seq==0{return None}Some(Some(crate::tool_log::Failure{sequence:seq,kind:crate::tool_log::FailureKind::from_wire(a[1].parse().ok()?)?,code:opt(a[2])?,stage:opt(a[3])?,reason:opt(a[4])?,phase:opt(a[5])?,cost_ms:opt(a[6])?}))} fn parse_state(s:&str)->Option<ToolState>{let a:Vec<_>=s.split_ascii_whitespace().collect();if a.len()!=13||a[0]!="STATE"{return None}let g=a[11].parse::<u8>().ok()?;if g>3{return None}Some(ToolState{running:true,enabled:flag(a[1])?,diagnostic:flag(a[2])?,foreground:flag(a[3])?,detail:decode(a[4])?,vision:decode(a[5])?,hook:decode(a[6])?,input:counts(a[7])?,visual_counts:counts(a[8])?,hold_counts:counts(a[9])?,timing:counts(a[10])?,gate:g,fault:failure(a[12])?,error:String::new()})}
/// Limits bytes before allocation, even if an incompatible worker returns a line without LF.
fn nextline(r:&mut impl BufRead)->io::Result<Option<String>>{let mut v=Vec::<u8>::new();loop{let b=r.fill_buf()?;if b.is_empty(){return if v.is_empty(){Ok(None)}else{Err(io::ErrorKind::UnexpectedEof.into())}}let pos=b.iter().position(|&x|x==10);let n=pos.unwrap_or(b.len());if n+v.len()>16384{return Err(io::ErrorKind::InvalidData.into())}v.extend_from_slice(&b[..n]);r.consume(n+usize::from(pos.is_some()));if pos.is_some(){if v.last()==Some(&13){v.pop();}if !v.iter().all(|b|matches!(b,32..=126)){return Err(io::ErrorKind::InvalidData.into())}return Ok(Some(String::from_utf8(v).unwrap()))}}}
struct Link{stdin:ChildStdin,rx:Receiver<String>,child:Child,_job:Job,_pins:(File,File)}
impl Link{fn open(root:&Path)->Result<Self,String>{let tools=root.join("tools");let dir=tools.join("falcon");local(&tools,true)?;local(&dir,true)?;let exe=dir.join("falcon-engine.exe");let e=pin(&exe,ENGINE_SHA)?;let h=pin(&dir.join(HELPER),HELPER_SHA)?;let job=Job::make()?;
 let mut c=Command::new(&exe).arg("--falcon-stdio-v1").current_dir(&dir).creation_flags(CREATE_NO_WINDOW).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_|"无法启动工具引擎。".to_string())?;
 if !job.bind(&c){let _=c.kill();let _=c.wait();return Err("无法绑定引擎回收保护；未启用。".into())}
 let stdout=c.stdout.take().ok_or("缺少私有通信管道。")?;let stdin=c.stdin.take().ok_or("缺少私有控制管道。")?;let (tx,rx)=mpsc::sync_channel(2);
 thread::Builder::new().name("falcon-status".into()).spawn(move||{let mut r=BufReader::new(stdout);while let Ok(Some(s))=nextline(&mut r){if tx.send(s).is_err(){break}}}).map_err(|_|"无法启动工具状态接收。".to_string())?;Ok(Self{stdin,rx,child:c,_job:job,_pins:(e,h)})}
 fn call(&mut self,s:&str,timeout:u64)->Result<String,String>{writeln!(self.stdin,"{s}").and_then(|_|self.stdin.flush()).map_err(|_|"工具引擎已断开。".to_string())?;let ans=self.rx.recv_timeout(Duration::from_millis(timeout)).map_err(|_|"工具引擎无响应或意外退出，已停止。".to_string())?;if let Some(v)=ans.strip_prefix("ERR "){Err(decode(v).filter(|s|!s.is_empty()).unwrap_or("工具拒绝命令。".into()))}else{Ok(ans)}}
 fn ok(&mut self,s:&str,expected:&str,ms:u64)->Result<(),String>{if self.call(s,ms)?!=expected{Err("工具通信协议版本不匹配。".into())}else{Ok(())}}
}
impl Drop for Link{fn drop(&mut self){let _=self.call("QUIT",450);let t=std::time::Instant::now();while t.elapsed()<Duration::from_millis(140){if self.child.try_wait().ok().flatten().is_some(){return}thread::sleep(Duration::from_millis(5));}/* Job close releases the full tree. */}}
fn run(root:&Path,mode:ToolMode,conf:&str,s:&Sig,st:&Store,n:u64)->Result<(),String>{let mut link=Link::open(root)?;link.ok("HELLO 1","OK 1",1600)?;if cancelled(s){return Ok(())}link.ok(conf,"OK",1200)?;if cancelled(s){return Ok(())}link.ok(if mode==ToolMode::Mapping{"ENABLE 1"}else{"DIAG 1"},"OK",1800)?;
 loop{if cancelled(s){return Ok(())}let ans=link.call("STATUS",700)?;let v=parse_state(&ans).ok_or("工具状态数据无效。")?;
 if (mode==ToolMode::Mapping&&!v.enabled)||(mode==ToolMode::Diagnostic&&!v.diagnostic){let mut v=v;v.running=false;publish(st,n,v);break}publish(st,n,v);let q=s.0.lock().unwrap_or_else(|x|x.into_inner());let _=s.1.wait_timeout_while(q,Duration::from_millis(160),|v|!*v).unwrap_or_else(|x|x.into_inner());}Ok(())}
#[cfg(test)]mod falcon_parent_tests{use super::*;#[test]fn strict_wire(){let a=parse_state("STATE 1 0 1 - - - 1,2,3,4,5,6 - - - 1 -").unwrap();assert_eq!(a.input.unwrap()[3],4);for l in ["STATE 1 0 1 - - - 1,2 - - - 1 -","STATE 2 0 1 - - - - - - - 1 -","STATE 0 0 0 - - - - - - - 4 -"]{assert!(parse_state(l).is_none())}}
 #[test]fn safe_defaults(){let e=ToolEngine::default();assert!(!e.snapshot().running&&e.cancel.is_none());assert!(ToolConfig{target_path:r"C:\temp\other.exe".into(),..Default::default()}.encode().is_err());assert!(ToolConfig{target_path:r"\\server\dir\lifeafter.exe".into(),..Default::default()}.encode().is_err());assert!(nextline(&mut &[b'x';17000][..]).is_err())}}

#[cfg(test)]mod rc2_fault_wire_tests{use super::*;#[test]fn exact_fault_with_phase(){let s=parse_state("STATE 0 1 0 - - - - - - - 0 3,3,2147942405,5,6,61,12").unwrap();let f=s.fault.unwrap();assert_eq!(f.sequence,3);assert_eq!(f.code,Some(2147942405));assert_eq!(f.phase,Some(61));assert!(parse_state("STATE 0 1 0 - - - - - - - 0 3,3,invalid,5,6,61,12").is_none());}}
