//! Parent-authorized, opt-in standard WGC numeric-only companion. No GUI/input.
use crate::{capture::Frame,capture_wgc::{self,GeometrySnapshot,Metrics,Wgc,WgcError},detector::{Detector,Diagnostic,Evidence,Reason},model::Target,target};
use std::{ffi::{OsStr,OsString},io::Write,os::windows::ffi::OsStringExt,path::PathBuf,ptr::null_mut,sync::{Arc,mpsc::{self,SyncSender},atomic::{AtomicBool,AtomicU64,Ordering}},thread,time::{Duration,Instant}};
use windows_sys::Win32::{
 Foundation::{CloseHandle,GetLastError,HANDLE,INVALID_HANDLE_VALUE,ERROR_BROKEN_PIPE,WAIT_TIMEOUT},
 Storage::FileSystem::{GetFileType,FILE_TYPE_PIPE,ReadFile},
 System::{Console::{GetStdHandle,STD_INPUT_HANDLE,STD_OUTPUT_HANDLE},Diagnostics::ToolHelp::{CreateToolhelp32Snapshot,Process32FirstW,Process32NextW,PROCESSENTRY32W,TH32CS_SNAPPROCESS},Pipes::PeekNamedPipe,Threading::{OpenProcess,PROCESS_QUERY_LIMITED_INFORMATION,PROCESS_SYNCHRONIZE,QueryFullProcessImageNameW,WaitForSingleObject}},
 UI::HiDpi::{SetThreadDpiAwarenessContext,DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
};
const PARENT:&str="falcon-engine.exe";
const HELPER:&str="falcon-wgc.exe";
const LEN:usize=800*94*4;
const FRESH:Duration=Duration::from_millis(100);
const FIRST:Duration=Duration::from_secs(8);
const CONTINUITY:Duration=Duration::from_secs(2);
const LIMIT:Duration=Duration::from_secs(30*60);
const WIRE_LIMIT:usize=4096;
const MAX_GO:usize=crate::falcon_auth::MAX_GRANT;
/// Moderate bounded cadence; no high-resolution timer/process priority or
/// busy wait. The WGC frame pool already drains to the newest of two frames.
const CADENCE:Duration=Duration::from_millis(33);

#[derive(Clone,Debug,PartialEq,Eq)]
struct Request {parent:u32,target:Target,epoch:u64,nonce:String,roi:[i32;4]}
fn canonical<T:std::str::FromStr+ToString>(s:&str)->Option<T>{let v:T=s.parse().ok()?;(v.to_string()==s).then_some(v)}
impl Request{
 fn parse(args:&[String])->Option<Self>{
  if args.len()!=10||!matches!(args[0].as_str(),"--worker"|"--binding-check"){return None}
  let parent:u32=canonical(&args[1])?;let hwnd:usize=canonical(&args[2])?;let pid:u32=canonical(&args[3])?;let epoch:u64=canonical(&args[4])?;
  if parent==0||pid==0||parent==pid||hwnd==0||epoch==0{return None}
  let nonce=&args[5];if nonce.len()!=32||!nonce.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return None}
  let roi:[i32;4]=[canonical(&args[6])?,canonical(&args[7])?,canonical(&args[8])?,canonical(&args[9])?];
  let w=i64::from(roi[2])-i64::from(roi[0]);let h=i64::from(roi[3])-i64::from(roi[1]);
  if !(400..=2400).contains(&w)||!(47..=282).contains(&h){return None}
  Some(Self{parent,target:Target(hwnd,pid),epoch,nonce:nonce.clone(),roi})
 }
 fn identity(&self)->String{let [l,t,r,b]=self.roi;format!("{}|{}|{}|{}|{l},{t},{r},{b}",self.nonce,self.epoch,self.target.0,self.target.1)}
 fn hello(&self)->String{format!("H|2|{}\n",self.identity())}
 fn go(&self)->String{crate::falcon_auth::grant(&self.nonce,self.epoch,&target::Settings{wgc:true,..Default::default()}).unwrap()}
 fn fault(&self,seq:u64,kind:&str,cost:u64,detail:&str)->String{format!("E|{}|{seq}|{kind}|{}|{detail}\n",self.identity(),cost.min(60_000))}
 fn frame(&self,seq:u64,qpc:i64,evidence:Evidence,cost:u64,detail:&str)->String{
  let e=match evidence{Evidence::Negative=>"N",Evidence::Positive=>"P",Evidence::Unknown=>"U"};
  format!("F|{}|{seq}|{qpc}|{e}|{}|{detail}\n",self.identity(),cost.min(60_000))
 }
}
struct Own(HANDLE);
impl Drop for Own{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
impl Own{
 fn open(pid:u32)->Option<Self>{let h=unsafe{OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION|PROCESS_SYNCHRONIZE,0,pid)};if h.is_null(){None}else{Some(Self(h))}}
 fn alive(&self)->bool{unsafe{WaitForSingleObject(self.0,0)==WAIT_TIMEOUT}}
 fn image(&self)->Option<PathBuf>{let mut buf=vec![0u16;32768];let mut n=buf.len()as u32;
  if unsafe{QueryFullProcessImageNameW(self.0,0,buf.as_mut_ptr(),&mut n)}==0{return None}
  PathBuf::from(OsString::from_wide(&buf[..n as usize])).canonicalize().ok()
 }
}
fn direct_parent()->Option<u32>{unsafe{
 let h=CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS,0);if h==INVALID_HANDLE_VALUE||h.is_null(){return None}
 let _owned=Own(h);let mut p:PROCESSENTRY32W=std::mem::zeroed();p.dwSize=std::mem::size_of::<PROCESSENTRY32W>()as u32;
 if Process32FirstW(h,&mut p)==0{return None}
 loop{if p.th32ProcessID==std::process::id(){return Some(p.th32ParentProcessID)}if Process32NextW(h,&mut p)==0{return None}}
}}
fn authenticate_parent(req:&Request)->Option<Own>{
 if direct_parent()!=Some(req.parent){return None}
 let parent=Own::open(req.parent)?;if !parent.alive(){return None}
 let own=std::env::current_exe().ok()?.canonicalize().ok()?;let image=parent.image()?;
 if own.file_name()!=Some(OsStr::new(HELPER))||image.file_name()!=Some(OsStr::new(PARENT))||own.parent()!=image.parent(){return None}
 parent.alive().then_some(parent)
}
fn std_pipe(which:u32)->Option<HANDLE>{let h=unsafe{GetStdHandle(which)};(!h.is_null()&&h!=INVALID_HANDLE_VALUE&&unsafe{GetFileType(h)==FILE_TYPE_PIPE}).then_some(h)}
fn matches_go(req:&Request,bytes:&[u8])->bool{crate::falcon_auth::decode(&req.nonce,req.epoch,bytes).is_some()}
/// A single exact GO and EOF, with a two-second cap. No capture before GO.
fn authorize_pipe(req:&Request,parent:&Own,h:HANDLE)->Option<target::Settings>{
 let deadline=Instant::now()+Duration::from_secs(2);let mut bytes=Vec::with_capacity(MAX_GO);
 while parent.alive()&&Instant::now()<deadline{
  let mut available=0u32;let ok=unsafe{PeekNamedPipe(h,null_mut(),0,null_mut(),&mut available,null_mut())};
  if ok==0{return if unsafe{GetLastError()}==ERROR_BROKEN_PIPE{crate::falcon_auth::decode(&req.nonce,req.epoch,&bytes)}else{None}}
  if available>0{
   let mut b=[0u8;MAX_GO];let count=(available as usize).min(MAX_GO);
   // Read only bytes already reported by the OS, with no buffered stdin
   // prefetch that could hide extra bytes following the authorized GO.
   let mut got=0u32;let ok=unsafe{ReadFile(h,b.as_mut_ptr(),count as u32,&mut got,null_mut())};
   if ok==0||got==0{return None}
   let n=got as usize;
   if n>count||bytes.len()+n>MAX_GO{return None}
   bytes.extend_from_slice(&b[..n]);if !bytes.is_ascii(){return None}
  }else{thread::sleep(Duration::from_millis(10))}
 }None
}
/// Bounded queue: stuck output must not hold a capture session open.
struct Writer{tx:Option<SyncSender<String>>,count:Arc<AtomicU64>,dead:Arc<AtomicBool>}
impl Writer{
 fn start()->Option<Self>{
  let(tx,rx)=mpsc::sync_channel::<String>(4);let count=Arc::new(AtomicU64::new(0));let dead=Arc::new(AtomicBool::new(false));
  let c=count.clone();let d=dead.clone();thread::Builder::new().name("wgc-numeric-writer".into()).spawn(move||{
   let mut out=std::io::stdout().lock();while let Ok(line)=rx.recv(){if out.write_all(line.as_bytes()).and_then(|_|out.flush()).is_err(){break}c.fetch_add(1,Ordering::Release);}
   d.store(true,Ordering::Release);
  }).ok()?;Some(Self{tx:Some(tx),count,dead})
 }
 fn send(&self,line:String)->bool{line.len()<=WIRE_LIMIT&&line.is_ascii()&&!self.dead.load(Ordering::Acquire)&&self.tx.as_ref().is_some_and(|tx|tx.try_send(line).is_ok())}
 fn handshake(&self,r:&Request,parent:&Own)->bool{
  if !self.send(r.hello()){return false}
  let end=Instant::now()+Duration::from_millis(200);
  while parent.alive()&&!self.dead.load(Ordering::Acquire)&&Instant::now()<end{if self.count.load(Ordering::Acquire)>0{return true}thread::sleep(Duration::from_millis(5));}
  false
 }
 fn finish(mut self){self.tx.take();let end=Instant::now()+Duration::from_millis(200);while !self.dead.load(Ordering::Acquire)&&Instant::now()<end{thread::sleep(Duration::from_millis(5));}}
}
#[derive(Default)]struct Detail(Vec<(&'static str,i64)>);
impl Detail{
 fn set(&mut self,k:&'static str,v:i64){if let Some(x)=self.0.iter_mut().find(|x|x.0==k){x.1=v}else{self.0.push((k,v))}}
 fn pair(&mut self,k:[&'static str;2],v:[u32;2]){self.set(k[0],i64::from(v[0]));self.set(k[1],i64::from(v[1]));}
 fn old(&mut self,g:GeometrySnapshot){self.pair(["oldclientw","oldclienth"],g.client);self.pair(["olddwmw","olddwmh"],g.dwm);self.pair(["oldroiw","oldroih"],g.roi);self.set("olddpi",g.dpi as i64)}
 fn geo(&mut self,g:GeometrySnapshot){self.pair(["clientw","clienth"],g.client);self.pair(["dwmw","dwmh"],g.dwm);self.pair(["roiw","roih"],g.roi);self.set("dpi",g.dpi as i64)}
 fn metrics(&mut self,m:Metrics){
  self.old(m.initial);self.geo(m.observed);self.pair(["itemw","itemh"],m.item);self.pair(["oldw","oldh"],m.item);
  self.pair(["contentw","contenth"],m.content);self.pair(["texw","texh"],m.texture);self.set("rowpitch",m.row_pitch as i64);
 }
 fn text(&self)->String{self.0.iter().map(|(k,v)|format!("{k}={v}")).collect::<Vec<_>>().join(";")}
}
fn reason(r:Reason)->i64{match r{Reason::Unchecked=>0,Reason::Size=>1,Reason::Aspect=>2,Reason::Bytes=>3,Reason::Dark=>4,Reason::Flat=>5,Reason::Sparse=>6,Reason::TitleMatched=>7,Reason::TitleBorderline=>8,Reason::AnchoredBlue=>9,Reason::Clear=>10}}
fn sample_detail(m:Metrics,d:Diagnostic,age:u64)->String{
 let mut v=Detail::default();v.metrics(m);v.set("w",d.width as i64);v.set("h",d.height as i64);v.set("age",age.min(100)as i64);
 v.set("stage",6);v.set("why",reason(d.reason));for(k,x)in [("lo",d.low),("hi",d.high),("score",d.title_score)]{if let Some(x)=x{v.set(k,x as i64)}}
 if let Some(b)=d.blue_bar{v.set("blue",i64::from(u8::from(b)))}v.text()
}
fn api_phase(stage:&str)->i64{match stage{
 "WinRT初始化"=>40,"可用性"=>41,"窗口捕获工厂"=>42,"创建指定窗口捕获项"=>43,"窗口捕获尺寸"=>44,
 "创建硬件D3D11"=>45,"DXGI设备"=>46,"WinRT D3D设备"=>47,"IDirect3DDevice"=>48,
 "帧池"=>49,"创建捕获会话"=>50,"启动指定窗口捕获"=>51,"读取新帧"=>52,
 "合成器帧时间"=>53,"QPC"=>54,"QPC频率"=>55,"本帧内容尺寸"=>56,"窗口Surface"=>57,
 "DXGI Surface互操作"=>58,"窗口GPU纹理"=>59,"ROI staging纹理"=>60,"只读ROI staging"=>61,_=>99}}
fn fault_detail(e:&WgcError,stage:i64,m:Option<Metrics>)->(&'static str,String){
 let mut d=Detail::default();d.set("stage",stage);if let Some(m)=m{d.metrics(m)}
 let kind=match e{
  WgcError::Focus=>"Focus",WgcError::Protected=>"Protected",WgcError::Unavailable=>"Unavailable",
  WgcError::Waiting=>"Waiting",WgcError::Stale=>"Stale",WgcError::InvalidPixels=>"InvalidPixels",WgcError::GpuBusy=>"GpuBusy",
  WgcError::Api(name,hr)=>{d.set("code",hr.0 as i64);d.set("phase",api_phase(name));"Api"},
  WgcError::Geometry=>"Geometry",
  WgcError::GeometryAt(phase)=>{d.set("phase",*phase as i64);"Geometry"},
  WgcError::GeometryChanged{phase,old,new}=>{d.set("phase",*phase as i64);d.set("why",100);d.old(*old);d.geo(*new);"Geometry"},
  WgcError::GeometrySize{stage,item,dwm,client,dpi}=>{
   d.pair(["dwmw","dwmh"],*dwm);d.pair(["clientw","clienth"],*client);d.set("dpi",*dpi as i64);
   let content=*stage=="ContentSize";d.set("phase",if content{25}else{26});
   if content {d.set("contentw",item[0]as i64);d.set("contenth",item[1]as i64);}
   else{d.set("itemw",item[0]as i64);d.set("itemh",item[1]as i64);}
   if content&&item.iter().all(|n|(1..=8192).contains(n))&&m.is_some_and(|m|m.item!=[item[0]as u32,item[1]as u32]){d.set("why",100);}
   "Geometry"
  },
 };(kind,d.text())
}
fn elapsed_ms(t:Instant)->u64{t.elapsed().as_millis().min(60_000)as u64}
fn fault(w:&Writer,r:&Request,seq:&mut u64,e:&WgcError,stage:i64,m:Option<Metrics>,cost:u64)->bool{
 let(kind,detail)=fault_detail(e,stage,m);*seq+=1;w.send(r.fault(*seq,kind,cost,&detail))
}
fn change_roi(w:&Writer,r:&Request,seq:&mut u64,g:GeometrySnapshot){
 let mut d=Detail::default();d.set("stage",3);d.set("phase",27);d.set("why",100);
 d.pair(["oldroiw","oldroih"],[(i64::from(r.roi[2])-i64::from(r.roi[0]))as u32,(i64::from(r.roi[3])-i64::from(r.roi[1]))as u32]);d.geo(g);
 *seq+=1;let _=w.send(r.fault(*seq,"Geometry",0,&d.text()));
}
fn authorized(r:&Request,cfg:&target::Settings)->bool{cfg.wgc&&target::current(cfg)==Some(r.target)}
fn deadline_stage(start:Instant,last:Option<Instant>,now:Instant)->Option<i64>{
 if now.duration_since(start)>=LIMIT{return Some(9)}
 if let Some(t)=last {if now.duration_since(t)>=CONTINUITY{return Some(8)}}else if now.duration_since(start)>=FIRST{return Some(7)}None
}
fn timed_out(w:&Writer,r:&Request,seq:&mut u64,stage:i64,m:Metrics){
 let mut d=Detail::default();d.metrics(m);d.set("stage",stage);*seq+=1;let _=w.send(r.fault(*seq,"Waiting",0,&d.text()));
}
fn run(req:&Request,parent:&Own,game:&Own,writer:&Writer,cfg:target::Settings){
 let mut seq=0u64;
 if !parent.alive()||!game.alive()||!authorized(req,&cfg){return}
 if !writer.handshake(req,parent){return}
 let initial=match capture_wgc::inspect_roi(req.target){Ok(g)=>g,Err(e)=>{fault(writer,req,&mut seq,&e,3,None,0);return}};
 if initial.0!=req.roi{change_roi(writer,req,&mut seq,initial.1);return}
 let now=Instant::now();let mut wgc=match Wgc::new(req.target){Ok(v)=>v,Err(e)=>{fault(writer,req,&mut seq,&e,4,None,elapsed_ms(now));return}};
 // Reject a geometry change that occurred between preflight and session creation.
 match capture_wgc::inspect_roi(req.target){
  Ok((r,g)) if r!=req.roi=>{change_roi(writer,req,&mut seq,g);return},
  Ok(_)=>{},Err(e)=>{fault(writer,req,&mut seq,&e,3,Some(wgc.metrics()),0);return},
 }
 let started=Instant::now();let mut last:Option<Instant>=None;let mut last_status=started;let mut recheck=started;let mut last_qpc=0;
 let mut detector=Detector::new();let mut buffer=vec![0;LEN];
 loop{
  if !parent.alive()||!game.alive()||writer.dead.load(Ordering::Acquire){break}
  if recheck.elapsed()>=Duration::from_secs(1){
   if !authorized(req,&cfg){let _=fault(writer,req,&mut seq,&WgcError::Focus,2,Some(wgc.metrics()),0);break}
   recheck=Instant::now();
  }
  if let Some(stage)=deadline_stage(started,last,Instant::now()){timed_out(writer,req,&mut seq,stage,wgc.metrics());break}
  let begin=Instant::now();
  let result=wgc.read_roi(req.target,req.roi,&mut buffer);
  // Poll an empty frame pool sooner without increasing the classification rate.
  let cadence=if matches!(&result,Err(WgcError::Waiting)){Duration::from_millis(8)}else{CADENCE};
  match result{
   Ok(stamp)=>{
    if buffer.len()!=LEN{let _=fault(writer,req,&mut seq,&WgcError::InvalidPixels,6,Some(wgc.metrics()),elapsed_ms(begin));break}
    let mut frame=Frame{width:800,height:94,bgra:std::mem::take(&mut buffer),captured_at:stamp};
    let evidence=detector.analyze(&frame);detector.clear_pixels();frame.bgra.fill(0);buffer=std::mem::take(&mut frame.bgra);
    if !parent.alive()||!game.alive(){break}
    if let Err(e)=wgc.validate_epoch(req.target,req.roi){fault(writer,req,&mut seq,&e,3,Some(wgc.metrics()),elapsed_ms(begin));break}
    if let Some(stage)=deadline_stage(started,last,Instant::now()){timed_out(writer,req,&mut seq,stage,wgc.metrics());break}
    let qpc=wgc.last_frame_qpc_100ns();
    if stamp.elapsed()>FRESH||qpc<=last_qpc||qpc<=0{
      // True stale/repeated/invalid timestamp is not an ordinary empty
      // frame pool. Revoke immediately; never hide it behind soft waiting.
      if !fault(writer,req,&mut seq,&WgcError::Stale,6,Some(wgc.metrics()),elapsed_ms(begin)){break}
      last_status=Instant::now();
    }else{
      let detail=format!("{};discard={}",sample_detail(wgc.metrics(),detector.diagnostic(),elapsed_ms(stamp)),wgc.discarded().min(1_000_000));
      seq+=1;if !writer.send(req.frame(seq,qpc,evidence,elapsed_ms(begin),&detail)){break}
      last=Some(stamp);last_qpc=qpc;last_status=Instant::now();
    }
   },
   Err(WgcError::Waiting)=>{
    // Ordinary S_OK/null frame: pace status diagnostics, never fabricate
    // a sample timestamp. Parent may preserve only an already-owned hold.
    if last_status.elapsed()>=Duration::from_millis(250)&&last.is_none_or(|t|t.elapsed()>=FRESH){
      if !fault(writer,req,&mut seq,&WgcError::Waiting,5,Some(wgc.metrics()),elapsed_ms(begin)){break}last_status=Instant::now();
    }
   },
   Err(e @ (WgcError::GpuBusy|WgcError::Stale))=>{
    // True stale/busy is a hard authority loss even on its FIRST instance.
    // Healthy later frames may recover; this error may not be soft waiting.
    if !fault(writer,req,&mut seq,&e,5,Some(wgc.metrics()),elapsed_ms(begin)){break}last_status=Instant::now();
   },
   Err(e)=>{let _=fault(writer,req,&mut seq,&e,5,Some(wgc.metrics()),elapsed_ms(begin));break}
  }
  if let Some(rest)=cadence.checked_sub(begin.elapsed()){thread::sleep(rest)}
 }
 buffer.fill(0);detector.clear_pixels();drop(wgc);
}
pub fn entry(args:&[String]){
 let Some(req)=Request::parse(args)else{return};
 let Some(parent)=authenticate_parent(&req)else{return};
 let(Some(input),Some(_output))=(std_pipe(STD_INPUT_HANDLE),std_pipe(STD_OUTPUT_HANDLE))else{return};
 let Some(cfg)=authorize_pipe(&req,&parent,input)else{return};
 if unsafe{SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)}.is_null(){return}
 if args.first().is_some_and(|a|a=="--binding-check"){if parent.alive(){if let Some(writer)=Writer::start(){let _=writer.handshake(&req,&parent);writer.finish();}}return} if !authorized(&req,&cfg){return}
 let Some(game)=Own::open(req.target.1)else{return};
 let Some(writer)=Writer::start()else{return};
 run(&req,&parent,&game,&writer,cfg);writer.finish();
}
#[cfg(test)]mod tests{
 use super::*;
 fn req()->Request{Request{parent:12,target:Target(123,45),epoch:7,nonce:"0123456789abcdef0123456789abcdef".into(),roi:[-841,901,-39,996]}}
 fn args()->Vec<String>{["--worker","12","123","45","7","0123456789abcdef0123456789abcdef","-841","901","-39","996"].iter().map(|v|v.to_string()).collect()}
 #[test]fn exact_cli_and_go(){
  let r=req();assert_eq!(Request::parse(&args()),Some(r.clone()));
  for (i,bad) in [(1,"0"),(2,"0"),(3,"12"),(4,"0"),(5,"0123456789ABCDEF0123456789ABCDEF"),(6,"-0841"),(8,"-841"),(9,"2000")]{
   let mut a=args();a[i]=bad.into();assert!(Request::parse(&a).is_none());
  }
  let mut a=args();a.push("extra".into());assert!(Request::parse(&a).is_none());assert!(matches_go(&r,r.go().as_bytes()));
  for b in ["GO|fake|7\n","GO|0123456789abcdef0123456789abcdef|8\n","GO|0123456789abcdef0123456789abcdef|7\r\n","GO|0123456789abcdef0123456789abcdef|7\nx"]{assert!(!matches_go(&r,b.as_bytes()))}
 }
 #[test]fn exact_seq_wire_no_text_or_pixels(){
  let r=req();let prefix="0123456789abcdef0123456789abcdef|7|123|45|-841,901,-39,996";
  assert_eq!(r.hello(),format!("H|2|{prefix}\n"));
  assert_eq!(r.frame(1,900000,Evidence::Negative,4,"w=800;h=94"),format!("F|{prefix}|1|900000|N|4|w=800;h=94\n"));
  assert_eq!(r.fault(2,"Geometry",100_000,"why=100"),format!("E|{prefix}|2|Geometry|60000|why=100\n"));
 }
 fn metrics()->Metrics{let g=GeometrySnapshot{client:[2369,1333],dwm:[2371,1372],roi:[802,95],dpi:120};Metrics{initial:g,observed:g,item:[2371,1372],content:[2371,1372],texture:[2371,1372],row_pitch:3328}}
 #[test]fn known_geometry_changes_only_are_restartable(){
  let m=metrics();let (kind,d)=fault_detail(&WgcError::GeometryChanged{phase:23,old:m.initial,new:GeometrySnapshot{dpi:144,..m.observed}},5,Some(m));
  assert_eq!(kind,"Geometry");assert!(d.contains("why=100"));assert!(d.contains("olddpi=120"));assert!(d.contains("dpi=144"));
  for e in [WgcError::Geometry,WgcError::GeometryAt(33),WgcError::GeometryAt(34),WgcError::Protected,WgcError::InvalidPixels]{assert!(!fault_detail(&e,5,Some(m)).1.contains("why=100"))}
  let size=|stage,item|WgcError::GeometrySize{stage,item,dwm:[2371,1372],client:[2369,1333],dpi:120};
  assert!(fault_detail(&size("ContentSize",[2000,1200]),5,Some(m)).1.contains("why=100"));
  for e in [size("ContentSize",[0,0]),size("ContentSize",[9000,8000]),size("ContentSize",[2371,1372]),size("Item.Size",[2000,1200])]{assert!(!fault_detail(&e,5,Some(m)).1.contains("why=100"))}
 }
 #[test]fn bounded_initial_continuity_and_session_paths(){
  let t=Instant::now();assert_eq!(deadline_stage(t,None,t+FIRST-Duration::from_millis(1)),None);
  assert_eq!(deadline_stage(t,None,t+FIRST),Some(7));
  assert_eq!(deadline_stage(t,Some(t+Duration::from_secs(9)),t+Duration::from_secs(10)),None);
  assert_eq!(deadline_stage(t,Some(t+Duration::from_secs(9)),t+Duration::from_secs(11)),Some(8));
  assert_eq!(deadline_stage(t,Some(t+LIMIT-Duration::from_millis(1)),t+LIMIT),Some(9));
 }
 #[test]fn nonpixel_diagnostic_has_only_scalar_entries(){
  let d=sample_detail(metrics(),Diagnostic{width:800,height:94,low:Some(5),high:Some(240),title_score:Some(26),blue_bar:Some(false),reason:Reason::Clear},4);
  assert!(d.contains("why=10"));assert!(d.contains("score=26"));assert!(d.contains("age=4"));
  let mut keys=std::collections::HashSet::new();for kv in d.split(';'){let(k,v)=kv.split_once('=').unwrap();assert!(keys.insert(k));assert!(v.parse::<i64>().is_ok());}
 }
 #[test]fn invalid_target_never_enters_capture(){
  assert!(capture_wgc::inspect_roi(Target(0,0)).is_err());
  let mut r=req();r.target=Target(0,0);assert!(!authorized(&r,&target::Settings::default()));
 }

 #[test]fn real_anonymous_pipe_requires_exact_go_and_eof(){
  use windows_sys::Win32::{Storage::FileSystem::WriteFile,System::Pipes::CreatePipe};
  fn run(bytes:&[u8],r:&Request,parent:&Own)->bool{
   let(mut rd,mut wr)=(null_mut(),null_mut());
   assert_ne!(unsafe{CreatePipe(&mut rd,&mut wr,null_mut(),512)},0);
   let(read,write)=(Own(rd),Own(wr));
   assert_eq!(unsafe{GetFileType(read.0)},FILE_TYPE_PIPE);
   let mut written=0;assert_ne!(unsafe{WriteFile(write.0,bytes.as_ptr(),bytes.len()as u32,&mut written,null_mut())},0);
   assert_eq!(written as usize,bytes.len());drop(write);
   authorize_pipe(r,parent,read.0).is_some()
  }
  let r=req();let parent=Own::open(std::process::id()).unwrap();
  assert!(run(r.go().as_bytes(),&r,&parent));
  assert!(!run(format!("{}extra",r.go()).as_bytes(),&r,&parent));
  assert!(!run(b"GO|bad|7\n",&r,&parent));
  assert!(!run(r.go().trim_end().as_bytes(),&r,&parent));
 }
 #[test]fn unknown_api_or_map_contract_failure_never_retries_geometry(){
  let e=WgcError::Api("只读ROI staging",windows::core::HRESULT(0x80070005u32 as i32));
  let(kind,d)=fault_detail(&e,5,Some(metrics()));
  assert_eq!(kind,"Api");assert!(d.contains("phase=61"));assert!(d.contains("code=-2147024891"));assert!(!d.contains("why=100"));
 }
}
