//! Explicitly opted-in WGC companion boundary. No image data crosses the pipe.
//! A compiled-in companion digest, private one-shot GO, kill-on-close job,
//! exact target/geometry/session binding, and real QPC freshness all matter.
use crate::{detector::Evidence,model::Target,target};
use sha2::{Digest,Sha256};
use std::{
 collections::BTreeMap,fs::{File,OpenOptions},io::{self,Read,Write},
 os::windows::{fs::{MetadataExt,OpenOptionsExt},io::AsRawHandle,process::CommandExt},
 path::{Path,PathBuf},process::{Child,Command,Stdio},ptr,
 sync::{Arc,mpsc::{self,Receiver,SyncSender,TryRecvError},atomic::{AtomicBool,Ordering}},
 thread,time::{Duration,Instant},
};
use windows_sys::Win32::{
 Foundation::{CloseHandle,HANDLE,HWND,POINT,WAIT_TIMEOUT},
 Graphics::Gdi::{MonitorFromPoint,MONITOR_DEFAULTTONULL},
 Security::Cryptography::{BCryptGenRandom,BCRYPT_USE_SYSTEM_PREFERRED_RNG},
 System::{JobObjects::*,Threading::{OpenProcess,WaitForSingleObject,PROCESS_SYNCHRONIZE,PROCESS_QUERY_LIMITED_INFORMATION}},
 UI::{HiDpi::{AreDpiAwarenessContextsEqual,GetThreadDpiAwarenessContext,DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,GetDpiForWindow},
 WindowsAndMessaging::{GetForegroundWindow,GetWindowThreadProcessId,IsWindowVisible,IsIconic,GetWindowDisplayAffinity,WDA_NONE}},
};
const MAX_LINE:usize=4096;
const MAX_FRAME_AGE_100NS:i64=1_000_000;
/// A previously accepted same-scope gesture may pause with no output for
/// at most this long measured from its actual last valid sample, not a poll.
pub const MAX_SOFT_HOLD:Duration=Duration::from_millis(600);
const QUEUE_CAP:usize=16;
const HANDSHAKE_LIMIT:Duration=Duration::from_secs(2);
const FIRST_FRAME_LIMIT:Duration=Duration::from_secs(8);
const NEW_FRAME_LIMIT:Duration=Duration::from_secs(2);
const HELPER_BASENAME:&str="falcon-wgc.exe";
const HELPER_HASH:Option<&str>=option_env!("LACLICK_WGC_HELPER_SHA256");
const MAX_HELPER_BYTES:u64=128*1024*1024;

#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum FaultKind{
 Unavailable,Startup,Api,Protected,Focus,Geometry,Waiting,Stale,InvalidPixels,GpuBusy,Protocol,Exited,
}
impl FaultKind{
 fn parse(s:&str)->Option<Self>{Some(match s{
  "Unavailable"=>Self::Unavailable,"Api"=>Self::Api,"Protected"=>Self::Protected,
  "Focus"=>Self::Focus,"Geometry"=>Self::Geometry,"Waiting"=>Self::Waiting,"Stale"=>Self::Stale,
  "InvalidPixels"=>Self::InvalidPixels,"GpuBusy"=>Self::GpuBusy,_=>return None
 })}
 pub fn label(self)->&'static str{match self{
  Self::Unavailable=>"官方WGC不可用",Self::Startup=>"WGC子进程未能安全启动",Self::Api=>"WGC系统API异常或权限拒绝",
  Self::Protected=>"目标窗口可能受保护",Self::Focus=>"游戏窗口失去前台",Self::Geometry=>"目标窗口采集几何不一致",
  Self::Waiting=>"等待新画面帧",Self::Stale=>"WGC帧已过期或重复",Self::InvalidPixels=>"目标画面无效或为空",
  Self::GpuBusy=>"GPU采集暂时繁忙",Self::Protocol=>"WGC内部协议异常",Self::Exited=>"WGC子进程已经退出",
 }}
 pub fn code(self)->u8{match self{Self::Unavailable=>1,Self::Startup=>2,Self::Api=>3,Self::Protected=>4,Self::Focus=>5,Self::Geometry=>6,Self::Waiting=>7,Self::Stale=>8,Self::InvalidPixels=>9,Self::GpuBusy=>10,Self::Protocol=>11,Self::Exited=>12}} fn terminal(self)->bool{!matches!(self,Self::Waiting|Self::GpuBusy|Self::Stale)}
}
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct HostFault{pub kind:FaultKind,pub cost_ms:u64,pub detail:String,pub fallback_permitted:bool,terminal:bool,geometry_retry:bool,pub(crate) blank_retry:bool,raw_code:Option<u32>}
impl HostFault{
 pub fn allows_gdi(&self)->bool{self.fallback_permitted&&matches!(self.kind,FaultKind::Unavailable|FaultKind::Startup)}
 pub fn retry_geometry(&self)->bool{self.kind==FaultKind::Geometry&&self.geometry_retry}
 pub fn terminal(&self)->bool{self.terminal}
 pub(crate) fn new(kind:FaultKind,cost_ms:u64,detail:String)->Self{Self{kind,cost_ms,detail,fallback_permitted:false,terminal:kind.terminal(),geometry_retry:false,blank_retry:false,raw_code:None}}
 pub fn numeric_fields(&self)->[Option<u32>;4]{let d=Detail::parse(&self.detail);let code=self.raw_code.or_else(||d.as_ref()?.value("code").map(|v|v as i32 as u32));let field=|k:&str|d.as_ref()?.value(k).and_then(|v|u32::try_from(v).ok());[code,field("stage"),field("why"),field("phase")]} fn terminal_fault(kind:FaultKind,cost_ms:u64,detail:String)->Self{Self{terminal:true,..Self::new(kind,cost_ms,detail)}}
}
#[derive(Clone,Debug)]
pub struct Sample{pub why:i64,pub sampled:Instant,pub evidence:Evidence,pub cost_ms:u64,pub detail:String}
#[derive(Clone,Debug)]
pub enum Poll{Frame(Sample),Pending,Waiting(WaitSample),Fault(HostFault)}
#[derive(Clone,Debug)]
pub struct WaitSample{pub last_valid:Instant,pub detail:String}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct WgcContinuity{pub roi:[i32;4],pub client:[i32;4],pub dpi:u32,pub last_valid:Instant}

#[derive(Clone,Debug,Eq,PartialEq)]
struct Binding{nonce:String,epoch:u64,target:Target,roi:[i32;4]}
impl Binding{
 fn fields(&self)->String{format!("{}|{}|{}|{}|{},{},{},{}",self.nonce,self.epoch,self.target.0,self.target.1,self.roi[0],self.roi[1],self.roi[2],self.roi[3])}
}
#[derive(Clone,Debug,Default,Eq,PartialEq)]
struct Detail{values:BTreeMap<String,i64>}
impl Detail{
 fn parse(s:&str)->Option<Self>{
  let mut values=BTreeMap::new();
  if s.is_empty(){return Some(Self{values})}
  if s.len()>512||!s.is_ascii(){return None}
  for pair in s.split(';'){
   let (k,v)=pair.split_once('=')?;
   if !matches!(k,"w"|"h"|"age"|"code"|"stage"|"dpi"|"dwmw"|"dwmh"|"clientw"|"clienth"|"itemw"|"itemh"|"roiw"|"roih"|"why"|"lo"|"hi"|"score"|"blue"|"oldw"|"oldh"|"olddpi"|"oldclientw"|"oldclienth"|"olddwmw"|"olddwmh"|"oldroiw"|"oldroih"|"contentw"|"contenth"|"texw"|"texh"|"phase"|"rowpitch"|"discard"){return None}
   let n=number::<i64>(v,true)?;
   // All diagnostics are numeric only. HRESULT is signed 32 bit; other
   // metadata has conservatively bounded magnitude, including old geometry.
   if if k=="code"{i32::try_from(n).is_err()}else{!(-1_000_000..=1_000_000).contains(&n)}{return None}
   if values.insert(k.to_owned(),n).is_some(){return None}
  }
  Some(Self{values})
 }
 fn value(&self,k:&str)->Option<i64>{self.values.get(k).copied()}
 fn why(&self)->Option<i64>{self.value("why")}
 fn valid_frame(&self,e:Evidence)->bool{
  if self.value("w")!=Some(800)||self.value("h")!=Some(94)||self.value("stage")!=Some(6)||
     !self.value("age").is_some_and(|a|(0..=100).contains(&a)){return false}
  match e{Evidence::Negative=>self.why()==Some(10),Evidence::Positive=>self.why()==Some(7),
    Evidence::Unknown=>self.why().is_some_and(|r|(0..=6).contains(&r)||r==8||r==9)}
 }
 fn confirmed_change(&self)->bool{
  self.why()==Some(100)&& (self.value("stage")==Some(4)&&self.value("phase")==Some(20)||matches!(self.value("stage"),Some(3|5))&&
    matches!(self.value("phase"),Some(20..=25|27)))
 }
 fn text(&self)->String{self.values.iter().map(|(k,v)|format!("{k}={v}")).collect::<Vec<_>>().join(";")}
}
#[derive(Debug,PartialEq,Eq)]
enum Wire{
 Hello(Binding),Frame{binding:Binding,seq:u64,qpc:i64,evidence:Evidence,cost_ms:u64,detail:Detail},
 Fault{binding:Binding,seq:u64,kind:FaultKind,cost_ms:u64,detail:Detail},Malformed,Closed,
}
fn number<T:std::str::FromStr>(s:&str,signed:bool)->Option<T>{
 let digits=if signed{s.strip_prefix('-').unwrap_or(s)}else{s};
 if digits.is_empty()||!digits.bytes().all(|b|b.is_ascii_digit())||(digits.len()>1&&digits.starts_with('0'))||s=="-0"{return None}
 s.parse().ok()
}
fn nonce_valid(s:&str)->bool{s.len()==32&&s.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b))}
fn roi_parse(s:&str)->Option<[i32;4]>{
 let mut parts=s.split(',');let mut roi=[0;4];
 for n in &mut roi{*n=number(parts.next()?,true)?;}
 if parts.next().is_some(){return None}
 if i64::from(roi[2])-i64::from(roi[0])<24||i64::from(roi[3])-i64::from(roi[1])<12{return None}Some(roi)
}
fn read_binding<'a>(p:&mut impl Iterator<Item=&'a str>)->Option<Binding>{
 let nonce=p.next()?.to_owned();if !nonce_valid(&nonce){return None}
 let epoch=number(p.next()?,false)?;let hwnd=number(p.next()?,false)?;let pid=number(p.next()?,false)?;
 let roi=roi_parse(p.next()?)?;
 if epoch==0||hwnd==0||pid==0{return None}Some(Binding{nonce,epoch,target:Target(hwnd,pid),roi})
}
fn parse_line(input:&[u8])->Wire{
 fn inner(input:&[u8])->Option<Wire>{
  if input.len()>MAX_LINE{return None}
  let s=std::str::from_utf8(input).ok()?;let s=s.strip_suffix('\r').unwrap_or(s);
  if !s.is_ascii()||s.bytes().any(|b|b<32||b==127){return None}
  let mut p=s.split('|');
  match p.next()?{
   "H"=>{if p.next()?!="2"{return None}let b=read_binding(&mut p)?;if p.next().is_some(){return None}Some(Wire::Hello(b))},
   tag@("F"|"E")=>{
    let binding=read_binding(&mut p)?;
    let seq=number::<u64>(p.next()?,false)?;if seq==0{return None}
    if tag=="F"{
     let qpc=number::<i64>(p.next()?,false)?;if qpc<=0{return None}
     let evidence=match p.next()?{"N"=>Evidence::Negative,"P"=>Evidence::Positive,"U"=>Evidence::Unknown,_=>return None};
     let cost_ms=number::<u64>(p.next()?,false)?;if cost_ms>60_000{return None}
     let detail=Detail::parse(p.next()?)?;if !detail.valid_frame(evidence)||p.next().is_some(){return None}
     Some(Wire::Frame{binding,seq,qpc,evidence,cost_ms,detail})
    }else{
     let kind=FaultKind::parse(p.next()?)?;
     let cost_ms=number::<u64>(p.next()?,false)?;if cost_ms>60_000{return None}
     let detail=Detail::parse(p.next()?)?;if p.next().is_some(){return None}
     Some(Wire::Fault{binding,seq,kind,cost_ms,detail})
    }
   },_=>None
  }
 }
 inner(input).unwrap_or(Wire::Malformed)
}
#[link(name="kernel32")]
unsafe extern "system"{
 fn QueryPerformanceCounter(v:*mut i64)->i32;
 fn QueryPerformanceFrequency(v:*mut i64)->i32;
}
fn qpc_now()->Option<(i64,Instant)>{
 let(mut tick,mut hz)=(0i64,0i64);
 if unsafe{QueryPerformanceFrequency(&mut hz)}==0||hz<=0{return None}
 let stamp=Instant::now();
 if unsafe{QueryPerformanceCounter(&mut tick)}==0||tick<=0{return None}
 let t=i64::try_from(i128::from(tick)*10_000_000i128/i128::from(hz)).ok()?;
 if t>0{Some((t,stamp))}else{None}
}
fn sampled_at(raw:i64,now_qpc:i64,now:Instant)->Option<Instant>{
 if raw<=0{return None}
 let age=now_qpc.checked_sub(raw)?;
 if !(0..=MAX_FRAME_AGE_100NS).contains(&age){return None}
 now.checked_sub(Duration::from_nanos((age as u64).checked_mul(100)?))
}
struct FrameGate{expected:Binding,last:Option<i64>,last_good:Option<Instant>,trusted:Option<Instant>,late_dropped:u64,seq:u64,hello:bool,unsafe_seen:bool,sealed:bool}
impl FrameGate{
 fn new(expected:Binding)->Self{Self{expected,last:None,last_good:None,trusted:None,late_dropped:0,seq:0,hello:false,unsafe_seen:false,sealed:false}}
 fn fail(&mut self,f:HostFault)->Poll{
  if f.terminal(){self.sealed=true}
  // A real error/unknown cannot preserve a pre-error physical hold.
  self.trusted=None;
  if !matches!(f.kind,FaultKind::Waiting|FaultKind::GpuBusy|FaultKind::Unavailable){self.unsafe_seen=true}
  Poll::Fault(f)
 }
 fn bad(&mut self,msg:&str)->Poll{self.fail(HostFault::terminal_fault(FaultKind::Protocol,0,msg.into()))}
 fn waiting(&mut self,now:Instant,detail:String)->Poll{
  if !self.hello||self.sealed{return Poll::Pending}
  let Some(last_valid)=self.trusted else{return Poll::Pending};
  if !now.checked_duration_since(last_valid).is_some_and(|a|a<=MAX_SOFT_HOLD){
   return self.fail(HostFault::new(FaultKind::Stale,0,"同一真实目标续帧短暂停顿超过600ms；旧长按取消".into()))
  }
  Poll::Waiting(WaitSample{last_valid,detail})
 }
 /// Grant only from the one actual observation returned to the caller;
 /// a frame hidden by stronger same-batch evidence never grants authority.
 fn delivered(&mut self,result:&Poll){
  match result{
   // Ambiguity does not renew the last known frame or grant input.
   Poll::Frame(s) if s.evidence==Evidence::Unknown=>{
    if !matches!(s.why,8|9){self.trusted=None}
   }
   Poll::Frame(s)=>self.trusted=Some(s.sampled),
   Poll::Fault(_)=>self.trusted=None,
   Poll::Pending|Poll::Waiting(_)=>{}
  }
 }
 fn check(&mut self,scope:&Binding,seq:u64)->bool{
  if !self.hello||self.expected!=*scope||self.seq.checked_add(1)!=Some(seq){return false}
  self.seq=seq;true
 }
 fn interpret(&mut self,wire:Wire,clock:Option<(i64,Instant)>)->Poll{
  if self.sealed{return self.bad("WGC会话已撤销")}
  match wire{
   Wire::Hello(b)=>{
    if self.hello||self.seq!=0||self.expected!=b{return self.bad("WGC握手身份或几何不匹配")}
    self.hello=true;Poll::Pending
   },
   Wire::Frame{binding,seq,qpc,evidence,cost_ms,detail}=>{
    if !self.check(&binding,seq){return self.bad("WGC帧缺少握手、身份错误或序号不连续")}
    if self.last.is_some_and(|prev|qpc<=prev){return self.fail(HostFault::terminal_fault(FaultKind::Stale,cost_ms,"WGC渲染帧时间重复或倒退".into()))}
    let Some((now,stamp))=clock else{return self.bad("无法获取系统QPC")};
    let prior=self.last;
    // Time direction/strict QPC order are non-negotiable. An authenticated,
    // monotonic *negative* result that merely arrives too late may only be
    // discarded as healthy waiting for an existing recent trusted sample.
    // It cannot update last_good/trusted or classify the current screen.
    let Some(age)=now.checked_sub(qpc)else{return self.fail(HostFault::terminal_fault(FaultKind::Stale,cost_ms,"WGC帧时间异常".into()))};
    if age<0{return self.fail(HostFault::terminal_fault(FaultKind::Stale,cost_ms,"WGC帧时间来自未来".into()))}
    if age>MAX_FRAME_AGE_100NS{
     self.last=Some(qpc);
     if evidence==Evidence::Negative&&age<=6_000_000&&self.trusted.is_some_and(|t|stamp.checked_duration_since(t).is_some_and(|a|a<=MAX_SOFT_HOLD)){
      self.late_dropped=self.late_dropped.saturating_add(1);
      return self.waiting(stamp,format!("WGC真实负帧传输超过100ms已弃用;host_age_ms={};dropped_late={}",age/10_000,self.late_dropped))
     }
     let kind=if self.last_good.is_some(){HostFault::new(FaultKind::Stale,cost_ms,"WGC帧已超过100ms，旧输入授权撤销".into())}else{HostFault::terminal_fault(FaultKind::Stale,cost_ms,"WGC首帧已过期".into())};return self.fail(kind)
    }
    let Some(sampled)=sampled_at(qpc,now,stamp)else{return self.fail(HostFault::terminal_fault(FaultKind::Stale,cost_ms,"WGC采样时钟异常".into()))};
    let fresh_gap=self.last_good.and_then(|v|sampled.checked_duration_since(v)).map_or(0,|v|v.as_millis());self.last=Some(qpc);self.last_good=Some(sampled);
    let why=detail.why().unwrap_or(0);
    if evidence==Evidence::Unknown{self.unsafe_seen=true;if !matches!(why,8|9){self.trusted=None;}}
    let host_age=age/10_000;
    let arrival_delta=host_age.saturating_sub(detail.value("age").unwrap_or(host_age));
    let gap=prior.map_or(0,|v|qpc.saturating_sub(v)/10_000);
    Poll::Frame(Sample{why,sampled,evidence,cost_ms,detail:format!("{};host_age_ms={host_age};age_delta_ms={arrival_delta};qpc_gap_ms={gap};fresh_gap_ms={fresh_gap};dropped_late={}",detail.text(),self.late_dropped)})
   },
   Wire::Fault{binding,seq,kind,cost_ms,detail}=>{
    if !self.check(&binding,seq){return self.bad("WGC错误报告缺少握手、身份错误或序号不连续")}
    // Only the authenticated "no new pool frame" stage is a soft wait.
    // First/continuity/session timeouts and all other failures remain hard.
    if kind==FaultKind::Waiting{
     if detail.value("stage")==Some(5){
      let Some((_,now))=clock else{return self.bad("WGC等待时钟不可确认")};
      return self.waiting(now,detail.text())
     }
     return self.fail(HostFault::terminal_fault(FaultKind::Waiting,cost_ms,detail.text()))
    }
    let mut f=HostFault::new(kind,cost_ms,detail.text());
    // Geometry retry is ONLY an authenticated report of a confirmed change,
    // not an unclassified mismatch, permission failure, or unknown pixels.
    f.blank_retry=kind==FaultKind::InvalidPixels&&detail.value("stage")==Some(5);
    f.geometry_retry=kind==FaultKind::Geometry&&detail.confirmed_change();
    // Only documented technical unavailability during startup. Never fall
    // back after protected, unknown, malformed, or previously captured data.
    f.fallback_permitted=kind==FaultKind::Unavailable&&!self.unsafe_seen&&self.last.is_none();
    self.fail(f)
   },
   Wire::Malformed=>self.bad("WGC消息格式错误、越界或包含非数字诊断"),
   Wire::Closed=>self.fail(HostFault::terminal_fault(FaultKind::Exited,0,"WGC结果通道关闭".into())),
  }
 }
}
struct Batch{latest:Option<Sample>,positive:Option<Sample>,unknown:Option<Sample>,waiting:Option<WaitSample>,fault:Option<HostFault>}
impl Batch{
 fn new()->Self{Self{latest:None,positive:None,unknown:None,waiting:None,fault:None}}
 fn add(&mut self,p:Poll){
  match p{
   Poll::Fault(f)=>{
    // A security/protocol/terminal failure outranks availability or a
    // restart hint. Within a batch, no negative masks an uncertain skill.
    fn rank(f:&HostFault)->u8{
     if matches!(f.kind,FaultKind::Protocol|FaultKind::Protected|FaultKind::Api|FaultKind::InvalidPixels){5}
     else if f.terminal&&!f.retry_geometry()&&!f.allows_gdi(){4}
     else if f.retry_geometry(){3}
     else if !f.allows_gdi(){2}else{1}
    }
    if self.fault.as_ref().is_none_or(|old|rank(&f)>rank(old)){self.fault=Some(f);}
   },
   Poll::Frame(s) if s.evidence==Evidence::Unknown=>self.unknown=Some(s),
   Poll::Frame(s) if s.evidence==Evidence::Positive=>self.positive=Some(s),
   Poll::Frame(s)=>self.latest=Some(s),
   Poll::Waiting(w)=>self.waiting=Some(w),Poll::Pending=>{}
  }
 }
 fn finish(self)->Poll{
  if let Some(f)=self.fault{Poll::Fault(f)}else if let Some(s)=self.unknown.or(self.positive).or(self.latest){Poll::Frame(s)}else if let Some(w)=self.waiting{Poll::Waiting(w)}else{Poll::Pending}
 }
}
fn queue(tx:&SyncSender<Wire>,overflow:&AtomicBool,wire:Wire)->bool{
 match tx.try_send(wire){
  Ok(())=>true,
  Err(mpsc::TrySendError::Full(_))=>{overflow.store(true,Ordering::Release);false},
  Err(mpsc::TrySendError::Disconnected(_))=>false,
 }
}
fn read_lines(mut stream:impl Read,tx:SyncSender<Wire>,overflow:Arc<AtomicBool>){
 let mut buf=[0u8;512];let mut line=Vec::with_capacity(512);
 loop{
  let n=match stream.read(&mut buf){Ok(n)=>n,Err(e)if e.kind()==io::ErrorKind::Interrupted=>continue,Err(_)=>{let _=queue(&tx,&overflow,Wire::Closed);return}};
  if n==0{if !line.is_empty(){let _=queue(&tx,&overflow,Wire::Malformed);}let _=queue(&tx,&overflow,Wire::Closed);return}
  for b in &buf[..n]{
   if *b==b'\n'{
    let wire=parse_line(&line);line.clear();let malformed=wire==Wire::Malformed;
    if !queue(&tx,&overflow,wire)||malformed{return}
   }else{
    if line.len()>=MAX_LINE{let _=queue(&tx,&overflow,Wire::Malformed);return}
    line.push(*b);
   }
  }
 }
}
fn target_front(t:Target)->bool{unsafe{
 let h=t.0 as HWND;let mut p=0;
 !h.is_null()&&t.1!=0&&GetForegroundWindow()==h&&IsWindowVisible(h)!=0&&IsIconic(h)==0&&GetWindowThreadProcessId(h,&mut p)!=0&&p==t.1
}}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Geometry{roi:[i32;4],client:[i32;4],dpi:u32}
fn geometry(t:Target)->Result<Geometry,HostFault>{
 if !target_front(t){return Err(HostFault::new(FaultKind::Focus,0,"目标游戏不在前台".into()))}
 if unsafe{AreDpiAwarenessContextsEqual(GetThreadDpiAwarenessContext(),DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)}==0{
  return Err(HostFault::new(FaultKind::Geometry,0,"物理坐标DPI上下文不可确认".into()))
 }
 let h=t.0 as HWND;let mut affinity=u32::MAX;
 // The official WGC session itself respects display affinity. On some
 // ordinary cross-process windows this metadata API cannot answer; do not
 // infer permission or fall back to another capture method from its failure.
 if unsafe{GetWindowDisplayAffinity(h,&mut affinity)}!=0&&affinity!=WDA_NONE{
  return Err(HostFault::new(FaultKind::Protected,0,"目标捕获权限无法确认".into()))
 }
 let b=target::geometry(t).ok_or_else(||HostFault::new(FaultKind::Geometry,0,"目标客户区无法确认".into()))?;
 let client=[b.left,b.top,b.right,b.bottom];
 let (w,hgt)=(b.right.checked_sub(b.left).unwrap_or(0),b.bottom.checked_sub(b.top).unwrap_or(0));
 if w<=0||hgt<=0{return Err(HostFault::new(FaultKind::Geometry,0,"客户区为空".into()))}
 let floor=|n:i32,a:i64|->i32{(i64::from(n)*a/10000) as i32};
 let ceil=|n:i32,a:i64|->i32{((i64::from(n)*a+9999)/10000)as i32};
 let rect=[b.left.checked_add(floor(w,3300)),b.top.checked_add(floor(hgt,6460)),b.left.checked_add(ceil(w,6680)),b.top.checked_add(ceil(hgt,7165))];
 let [Some(l),Some(top),Some(r),Some(bot)]=rect else{return Err(HostFault::new(FaultKind::Geometry,0,"ROI坐标溢出".into()))};
 let roi=[l,top,r,bot];let dpi=unsafe{GetDpiForWindow(h)};
 let a=unsafe{MonitorFromPoint(POINT{x:l,y:top},MONITOR_DEFAULTTONULL)};
 let z=unsafe{MonitorFromPoint(POINT{x:r-1,y:bot-1},MONITOR_DEFAULTTONULL)};
 if dpi==0||r-l<24||bot-top<12||l<b.left||top<b.top||r>b.right||bot>b.bottom||a.is_null()||a!=z{
  return Err(HostFault::new(FaultKind::Geometry,0,"ROI尺寸、DPI或显示器边界不符".into()))
 }
 if !target_front(t){return Err(HostFault::new(FaultKind::Focus,0,"校验几何时目标已变化".into()))}
 Ok(Geometry{roi,client,dpi})
}
pub fn verified_roi(t:Target)->Result<[i32;4],HostFault>{geometry(t).map(|g|g.roi)}
fn geometry_changed()->HostFault{
 let mut f=HostFault::terminal_fault(FaultKind::Geometry,0,"stage=3;why=100".into());f.geometry_retry=true;f
}
fn startup(detail:String)->HostFault{HostFault::new(FaultKind::Startup,0,detail)}
fn rejected(detail:&str)->HostFault{HostFault::new(FaultKind::Protocol,0,detail.into())}
pub fn sibling_path()->Result<PathBuf,HostFault>{
 let exe=std::env::current_exe().map_err(|_|startup("无法定位主程序".into()))?;
 Ok(exe.parent().ok_or_else(||startup("无法定位主程序目录".into()))?.join(HELPER_BASENAME))
}
fn digest_expected(value:&str)->Option<[u8;32]>{
 if value.len()!=64||!value.is_ascii(){return None}
 let mut out=[0;32];for (i,b) in out.iter_mut().enumerate(){*b=u8::from_str_radix(&value[i*2..i*2+2],16).ok()?;}Some(out)
}
fn digest_file(file:&mut File)->io::Result<[u8;32]>{
 let mut hash=Sha256::new();let mut buf=[0u8;32*1024];let mut total=0u64;
 loop{let n=file.read(&mut buf)?;if n==0{break}total+=n as u64;if total>MAX_HELPER_BYTES{return Err(io::Error::new(io::ErrorKind::InvalidData,"helper too large"))}hash.update(&buf[..n]);}
 Ok(hash.finalize().into())
}
fn trusted_path(path:&Path)->Result<(PathBuf,File),HostFault>{
 if !path.is_absolute()||path.file_name().and_then(|v|v.to_str())!=Some(HELPER_BASENAME){return Err(rejected("WGC子进程文件名或路径不匹配"))}
 let expected=sibling_path()?;
 let parent=expected.parent().ok_or_else(||rejected("主程序目录不正确"))?.canonicalize().map_err(|_|rejected("主程序目录无法核实"))?;
 let meta=std::fs::symlink_metadata(path).map_err(|_|startup("WGC伴随程序未安装或不可访问".into()))?;
 // Reject reparse/hard redirection by checking actual canonical sibling.
 if !meta.is_file()||meta.file_type().is_symlink()||meta.file_attributes()&0x400!=0||meta.len()==0||meta.len()>MAX_HELPER_BYTES{
  return Err(rejected("WGC伴随程序不是受限的本地普通文件"))
 }
 let resolved=path.canonicalize().map_err(|_|rejected("WGC真实路径无法核实"))?;
 if resolved.parent()!=Some(parent.as_path())||resolved.file_name().and_then(|v|v.to_str())!=Some(HELPER_BASENAME){
  return Err(rejected("WGC伴随程序不在主程序的真实目录"))
 }
 let digest=HELPER_HASH.and_then(digest_expected).ok_or_else(||rejected("此开发构建没有绑定WGC伴随程序摘要"))?;
 // Keep a read handle denying WRITE/DELETE share through CreateProcess and
 // the child lifetime; a replacement cannot race a successful digest check.
 let mut file=OpenOptions::new().read(true).share_mode(0x1).open(&resolved).map_err(|_|rejected("WGC伴随程序无法锁定"))?;
 if digest_file(&mut file).ok()!=Some(digest){return Err(rejected("WGC伴随程序SHA-256校验不通过"))}
 Ok((resolved,file))
}
struct Handle(usize);
impl Handle{
 fn get(&self)->HANDLE{self.0 as HANDLE}
 fn new(h:HANDLE)->Option<Self>{if h.is_null(){None}else{Some(Self(h as usize))}}
}
impl Drop for Handle{fn drop(&mut self){unsafe{CloseHandle(self.get());}}}
fn target_handle(t:Target)->Option<Handle>{
 Handle::new(unsafe{OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION|PROCESS_SYNCHRONIZE,0,t.1)})
}
fn still_alive(h:&Handle)->bool{(unsafe{WaitForSingleObject(h.get(),0)})==WAIT_TIMEOUT}
fn nonce()->Option<String>{
 let mut b=[0u8;16];if unsafe{BCryptGenRandom(ptr::null_mut(),b.as_mut_ptr(),b.len() as u32,BCRYPT_USE_SYSTEM_PREFERRED_RNG)}<0{return None}
 Some(b.iter().map(|v|format!("{v:02x}")).collect())
}
fn job_for(child:&Child)->Result<Handle,HostFault>{
 let job=Handle::new(unsafe{CreateJobObjectW(ptr::null(),ptr::null())}).ok_or_else(||startup("无法建立WGC子进程隔离作业".into()))?;
 let mut info=JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
 info.BasicLimitInformation.LimitFlags=JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
 if unsafe{SetInformationJobObject(job.get(),JobObjectExtendedLimitInformation,(&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),std::mem::size_of_val(&info)as u32)}==0||
    unsafe{AssignProcessToJobObject(job.get(),child.as_raw_handle() as HANDLE)}==0{
  return Err(startup("无法将WGC子进程绑定到生命周期作业".into()))
 }
 Ok(job)
}
fn bounded_stop(child:&mut Child){
 let _=child.kill();
 let deadline=Instant::now()+Duration::from_millis(100);
 loop{match child.try_wait(){Ok(Some(_))|Err(_)=>break,Ok(None) if Instant::now()>=deadline=>break,_=>thread::sleep(Duration::from_millis(5))}}
}
struct PipeHost{child:Option<Child>,job:Option<Handle>,rx:Receiver<Wire>,overflow:Arc<AtomicBool>,gate:FrameGate,started:Instant,exit_at:Option<Instant>}
impl PipeHost{
 // Test code supplies an inert fixture process. Production's command is
 // constructed only after trusted_path/digest and target identity checks.
 fn attach(mut child:Child,binding:Binding,settings:&target::Settings,go:impl FnOnce()->bool)->Result<Self,HostFault>{
  let job=match job_for(&child){Ok(v)=>v,Err(e)=>{bounded_stop(&mut child);return Err(e)}};
  let Some(stdout)=child.stdout.take()else{drop(job);bounded_stop(&mut child);return Err(startup("WGC结果管道缺失".into()))};
  let Some(mut stdin)=child.stdin.take()else{drop(job);bounded_stop(&mut child);return Err(startup("WGC启动管道缺失".into()))};
  let (tx,rx)=mpsc::sync_channel(QUEUE_CAP);let overflow=Arc::new(AtomicBool::new(false));let ov=overflow.clone();
  if thread::Builder::new().name("wgc-classification-reader".into()).spawn(move||read_lines(stdout,tx,ov)).is_err(){
   drop(job);bounded_stop(&mut child);return Err(startup("WGC读取线程无法创建".into()))
  }
  // One short ASCII message fits an empty anonymous pipe. Never wait for
  // HELLO here. Closing the write end authenticates the one-shot command.
  if !go(){drop(stdin);drop(job);bounded_stop(&mut child);return Err(HostFault::new(FaultKind::Focus,0,"启动许可前游戏目标已变化".into()))}
  let Some(auth)=crate::falcon_auth::grant(&binding.nonce,binding.epoch,settings)else{drop(stdin);drop(job);bounded_stop(&mut child);return Err(rejected("V5 WGC authorization invalid"))};
  if stdin.write_all(auth.as_bytes()).is_err(){drop(stdin);drop(job);bounded_stop(&mut child);return Err(startup("WGC一次性启动许可发送失败".into()))}
  drop(stdin);
  Ok(Self{child:Some(child),job:Some(job),rx,overflow,gate:FrameGate::new(binding),started:Instant::now(),exit_at:None})
 }
 fn poll(&mut self)->Poll{
  if self.child.is_none(){return Poll::Fault(HostFault::terminal_fault(FaultKind::Exited,0,"WGC会话已关闭".into()))}
  if self.overflow.load(Ordering::Acquire){
   self.stop();return self.gate.bad("WGC消息队列越界，结果全部撤销")
  }
  let mut batch=Batch::new();let mut closed=false;let mut batch_n=0usize;
  for _ in 0..QUEUE_CAP{
   // Only the vision worker waits. Wake immediately on the first message,
   // then drain the rest without delaying an Active or fault.
   let next=if batch_n==0 {
    self.rx.recv_timeout(Duration::from_millis(10)).map_err(|e|match e{
     mpsc::RecvTimeoutError::Timeout=>TryRecvError::Empty,
     mpsc::RecvTimeoutError::Disconnected=>TryRecvError::Disconnected,
    })
   }else{self.rx.try_recv()};
   match next{
    Ok(Wire::Closed)=>{closed=true;break},
    Ok(msg)=>{batch_n+=1;
     let p=self.gate.interpret(msg,qpc_now());batch.add(p);
     // Continue bounded drain even after an explicit terminal report: a
     // contradictory later message must not hide behind an Unavailable.
    },
    Err(TryRecvError::Empty)=>break,
    Err(TryRecvError::Disconnected)=>{closed=true;break}
   }
  }
  if self.overflow.load(Ordering::Acquire){
   self.stop();return self.gate.bad("WGC消息队列越界，结果全部撤销")
  }
  let mut latest=batch.finish();
  if let Poll::Fault(f)=&latest{if f.terminal(){self.stop();return latest}}
  let exited=match self.child.as_mut().unwrap().try_wait(){Ok(None)=>false,_=>true};
  let now=Instant::now();
  if closed||exited||self.exit_at.is_some(){
   // Process exit revokes the old authority immediately. The final
   // authenticated E can still be inside the OS pipe / reader scheduling;
   // allow a tiny bounded drain for that terminal report, never another F.
   let began=*self.exit_at.get_or_insert(now);
   if closed||now.saturating_duration_since(began)>=Duration::from_millis(50){
    self.stop();return Poll::Fault(HostFault::terminal_fault(FaultKind::Exited,0,"WGC结果管道或进程已经结束".into()))
   }
   self.gate.trusted=None;let mut fault=HostFault::new(FaultKind::Exited,0,"WGC进程已退出，正在有界读取最后错误；输入透传".into());
   fault.terminal=false;
   return Poll::Fault(fault)
  }
  if !self.gate.hello&&now.saturating_duration_since(self.started)>=HANDSHAKE_LIMIT{
   self.stop();return self.gate.bad("WGC握手超时")
  }
  let limit=if self.gate.last_good.is_some(){NEW_FRAME_LIMIT}else{FIRST_FRAME_LIMIT};
  if now.saturating_duration_since(self.gate.last_good.unwrap_or(self.started))>=limit{
   self.stop();return Poll::Fault(HostFault::terminal_fault(FaultKind::Stale,0,"WGC新有效帧超时".into()))
  }
  if let Poll::Frame(s)=&mut latest{s.detail.push_str(&format!(";batch_n={batch_n}"));}
  // A live, handshaken, previously returned fresh classification can be
  // retained only as an explicit no-output continuation waiting state.
  if matches!(&latest,Poll::Pending){
   latest=self.gate.waiting(now,"WGC会话存活，正在等待真实新帧".into());
  }
  self.gate.delivered(&latest);
  latest
 }
 fn stop(&mut self){
  // Release job/authority first; the owned helper and any descendant are
  // terminated by Windows even if the parent crashes. Never wait unbounded.
  self.gate.sealed=true;self.gate.trusted=None;self.job.take();
  if let Some(mut child)=self.child.take(){bounded_stop(&mut child);}
 }
}
impl Drop for PipeHost{fn drop(&mut self){self.stop()}}
pub struct WgcClient{host:PipeHost,target:Target,geometry:Geometry,target_process:Handle,_verified_binary:File}
impl WgcClient{
 pub fn start(helper:&Path,t:Target,epoch:u64)->Result<Self,HostFault>{
  let settings=authorized_config().ok_or_else(||rejected("V5 WGC authorization missing"))?;
  if !settings.wgc{return Err(rejected("未保存启用WGC视觉的明确授权"))}
  if epoch==0||!target_front(t)||target::current(&settings)!=Some(t){
   return Err(HostFault::new(FaultKind::Focus,0,"仅允许已核实的官方布局前台游戏窗口".into()))
  }
  let process=target_handle(t).ok_or_else(||HostFault::new(FaultKind::Focus,0,"目标进程身份无法固定".into()))?;
  if !still_alive(&process){return Err(HostFault::new(FaultKind::Focus,0,"目标已退出".into()))}
  let geom=geometry(t)?;
  let (path,binary)=trusted_path(helper)?;
  let nonce=nonce().ok_or_else(||rejected("WGC会话随机数生成失败"))?;
  let binding=Binding{nonce:nonce.clone(),epoch,target:t,roi:geom.roi};
  let mut cmd=Command::new(&path);
  cmd.arg("--worker").arg(std::process::id().to_string()).arg(t.0.to_string()).arg(t.1.to_string()).arg(epoch.to_string()).arg(nonce);
  for v in geom.roi{cmd.arg(v.to_string());}
  cmd.current_dir(path.parent().ok_or_else(||rejected("WGC工作目录无法核实"))?)
   .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000);
  cmd.env_clear();for key in ["SystemRoot","WINDIR"]{if let Some(v)=std::env::var_os(key){cmd.env(key,v);}}
  if !still_alive(&process)||geometry(t)!=Ok(geom){return Err(HostFault::new(FaultKind::Focus,0,"WGC启动前目标已变化".into()))}
  let child=cmd.spawn().map_err(|e|{let mut f=startup(format!("WGC伴随程序创建失败 (Windows {})",e.raw_os_error().unwrap_or(0)));f.raw_code=e.raw_os_error().map(|v|v as u32);f})?;
  let host=PipeHost::attach(child,binding,&settings,||still_alive(&process)&&geometry(t)==Ok(geom))?;
  Ok(Self{host,target:t,geometry:geom,target_process:process,_verified_binary:binary})
 }
 fn validate(&self,t:Target)->Result<(),HostFault>{
  if t!=self.target||!still_alive(&self.target_process){return Err(HostFault::new(FaultKind::Focus,0,"WGC目标身份已变化或退出".into()))}
  let g=geometry(t)?;if g!=self.geometry{return Err(geometry_changed())}Ok(())
 }
 pub fn poll(&mut self,t:Target)->Poll{
  if let Err(f)=self.validate(t){self.stop();return Poll::Fault(f)}
  let result=self.host.poll();
  // Reject results collected across a physical geometry/window transition.
  if let Err(f)=self.validate(t){self.stop();
    if matches!(&result,Poll::Fault(old) if old.terminal()&&!old.retry_geometry()&&!old.allows_gdi()){return result}
    return Poll::Fault(f)
  }
  result
 }
 /// Exact still-live companion identity. Never infer soft waiting from a
 /// pending launch, dead child, unverified ROI or prior unknown/error.
 pub fn continuity(&self)->Option<WgcContinuity>{
  if !self.host.gate.hello||self.host.gate.sealed||self.host.exit_at.is_some(){return None}
  let child=self.host.child.as_ref()?;
  if unsafe{WaitForSingleObject(child.as_raw_handle() as HANDLE,0)}!=WAIT_TIMEOUT{return None}
  let last_valid=self.host.gate.trusted?;
  if !Instant::now().checked_duration_since(last_valid).is_some_and(|a|a<=MAX_SOFT_HOLD)||self.validate(self.target).is_err(){return None}
  Some(WgcContinuity{roi:self.geometry.roi,client:self.geometry.client,dpi:self.geometry.dpi,last_valid})
 }
 pub fn stop(&mut self){self.host.stop()}
}
impl Drop for WgcClient{fn drop(&mut self){self.stop()}}

#[cfg(test)]mod tests{
 use super::*;
 fn b()->Binding{Binding{nonce:"0123456789abcdef0123456789abcdef".into(),epoch:8,target:Target(47,63),roi:[-20,30,800,125]}}
 fn parse(s:String)->Wire{parse_line(s.as_bytes())}
 fn h(g:&Binding)->Wire{parse(format!("H|2|{}",g.fields()))}
 fn f(g:&Binding,seq:u64,qpc:i64,e:&str)->Wire{let why=match e{"P"=>7,"U"=>8,_=>10};parse(format!("F|{}|{seq}|{qpc}|{e}|4|w=800;h=94;stage=6;age=4;why={why}",g.fields()))}
 fn e(g:&Binding,seq:u64,kind:&str,why:i64)->Wire{parse(format!("E|{}|{seq}|{kind}|0|why={why};stage=5;phase=23",g.fields()))}
 fn fault(p:Poll,kind:FaultKind)->HostFault{match p{Poll::Fault(f)=>{assert_eq!(f.kind,kind);f},_=>panic!("expected {kind:?}")}}
 #[test]fn only_capture_blank_can_rebuild(){
  for stage in [5,6]{
   let b=b();let mut g=FrameGate::new(b.clone());g.interpret(h(&b),None);
   let w=parse(format!("E|{}|1|InvalidPixels|3|stage={stage}",b.fields()));
   let err=fault(g.interpret(w,None),FaultKind::InvalidPixels);
   assert_eq!(err.blank_retry,stage==5);assert!(err.terminal()&&!err.allows_gdi());
  }
 }
 #[test]fn exact_bounded_protocol_and_numeric_metadata(){
  let b=b();assert!(matches!(h(&b),Wire::Hello(_)));assert!(matches!(f(&b,1,2000,"N"),Wire::Frame{..}));
  assert!(matches!(e(&b,2,"Protected",0),Wire::Fault{kind:FaultKind::Protected,..}));
  for s in ["HELLO|1".into(),format!("H|3|{}",b.fields()),format!("F|{}|1|0|N|1|x=1",b.fields()),
    format!("F|{}|01|8|N|1|why=10",b.fields()),format!("F|{}|1|8|Clear|1|why=10",b.fields()),
    format!("F|{}|1|8|N|60001|why=10",b.fields()),format!("F|{}|1|8|N|1|why=10|x",b.fields()),
    format!("F|{}|1|8|N|1|why=10;why=99",b.fields()),format!("F|{}|1|8|N|1|why=C:\\private",b.fields()),
    format!("F|{}|1|8|N|1|why=10\n",b.fields()),format!("F|{}|1|8|N|1|why=10\0",b.fields())]{
   assert_eq!(parse(s),Wire::Malformed);
  }
  assert_eq!(parse_line(&vec![b'a';MAX_LINE+1]),Wire::Malformed);
  assert!(Detail::parse("phase=12;rowpitch=4096;code=-2147024809;olddpi=120;roiw=802;roih=95").is_some());
 }
 #[test]fn qpc_exact_age_future_and_stale(){
  let t=Instant::now();assert_eq!(sampled_at(2_000_000,2_000_000,t),Some(t));
  assert_eq!(sampled_at(1_000_000,2_000_000,t),t.checked_sub(Duration::from_millis(100)));
  assert!(sampled_at(999_999,2_000_000,t).is_none());assert!(sampled_at(2_000_001,2_000_000,t).is_none());
  assert!(qpc_now().is_some());
 }
 #[test]fn strict_handshake_scope_nonce_and_sequence(){
  let b=b();let clock=Some((2_000_001,Instant::now()));
  let mut g=FrameGate::new(b.clone());assert!(fault(g.interpret(f(&b,1,2_000_000,"N"),clock),FaultKind::Protocol).terminal());
  for changed in [
   Binding{nonce:"f".repeat(32),..b.clone()},Binding{epoch:9,..b.clone()},
   Binding{target:Target(48,63),..b.clone()},Binding{target:Target(47,99),..b.clone()},
   Binding{roi:[-21,30,800,125],..b.clone()}]{
    let mut g=FrameGate::new(b.clone());assert!(matches!(g.interpret(h(&b),clock),Poll::Pending));
    assert!(fault(g.interpret(f(&changed,1,2_000_000,"N"),clock),FaultKind::Protocol).terminal());
  }
  let mut g=FrameGate::new(b.clone());g.interpret(h(&b),clock);
  assert!(matches!(g.interpret(f(&b,1,2_000_000,"N"),clock),Poll::Frame(_)));
  assert!(fault(g.interpret(f(&b,1,2_000_001,"N"),clock),FaultKind::Protocol).terminal());
  let mut g=FrameGate::new(b.clone());g.interpret(h(&b),clock);
  assert!(fault(g.interpret(f(&b,3,2_000_000,"N"),clock),FaultKind::Protocol).terminal());
 }
 #[test]fn identical_or_future_actual_timestamps_never_fresh(){
  let b=b();let c=Some((2_000_010,Instant::now()));let mut g=FrameGate::new(b.clone());g.interpret(h(&b),c);
  assert!(matches!(g.interpret(f(&b,1,2_000_000,"N"),c),Poll::Frame(_)));
  assert!(fault(g.interpret(f(&b,2,2_000_000,"N"),c),FaultKind::Stale).terminal());
  let mut g=FrameGate::new(b.clone());g.interpret(h(&b),c);
  assert!(fault(g.interpret(f(&b,1,2_000_011,"N"),c),FaultKind::Stale).terminal());
  let mut g=FrameGate::new(b.clone());g.interpret(h(&b),c);
  assert!(fault(g.interpret(f(&b,1,999_999,"N"),c),FaultKind::Stale).terminal());
 }
 #[test]fn denied_uncertain_and_exited_never_allow_fallback(){
  let b=b();let c=Some((2_000_010,Instant::now()));
  for kind in ["Protected","Api","Geometry","InvalidPixels"]{
   let mut g=FrameGate::new(b.clone());g.interpret(h(&b),c);
   assert!(matches!(g.interpret(e(&b,1,kind,0),c),Poll::Fault(f) if !f.allows_gdi()));
   assert!(!fault(g.interpret(e(&b,2,"Unavailable",0),c),FaultKind::Protocol).allows_gdi());
  }
  let mut g=FrameGate::new(b.clone());g.interpret(h(&b),c);g.interpret(f(&b,1,2_000_000,"U"),c);
  assert!(!fault(g.interpret(e(&b,2,"Unavailable",0),c),FaultKind::Unavailable).allows_gdi());
  let mut g=FrameGate::new(b.clone());g.interpret(h(&b),c);
  assert!(fault(g.interpret(e(&b,1,"Unavailable",0),c),FaultKind::Unavailable).allows_gdi());
 }
 #[test]fn only_confirmed_geometry_can_restart_new_scope(){
  let b=b();let c=Some((2_000_010,Instant::now()));
  let mut g=FrameGate::new(b.clone());g.interpret(h(&b),c);let f=fault(g.interpret(e(&b,1,"Geometry",100),c),FaultKind::Geometry);
  assert!(f.retry_geometry()&&!f.allows_gdi()&&f.terminal());
  let mut g=FrameGate::new(b.clone());g.interpret(h(&b),c);assert!(!fault(g.interpret(e(&b,1,"Geometry",2),c),FaultKind::Geometry).retry_geometry());
  let other=Binding{epoch:b.epoch+1,nonce:"1".repeat(32),..b.clone()};let mut g=FrameGate::new(other.clone());g.interpret(h(&other),c);
  assert!(!fault(g.interpret(e(&b,1,"Geometry",100),c),FaultKind::Protocol).retry_geometry());
  assert!(geometry_changed().retry_geometry());
 }
 #[test]fn reader_reports_overlong_immediately_not_after_newline(){
  let (tx,rx)=mpsc::sync_channel(8);let over=Arc::new(AtomicBool::new(false));
  read_lines(io::Cursor::new(vec![b'x';MAX_LINE+1]),tx,over.clone());assert_eq!(rx.recv().unwrap(),Wire::Malformed);
  assert!(rx.try_recv().is_err());assert!(!over.load(Ordering::Acquire));
 }
 #[test]fn reader_reports_truncated_frame_and_queue_overflow(){
  let (tx,rx)=mpsc::sync_channel(8);let over=Arc::new(AtomicBool::new(false));
  read_lines(io::Cursor::new(format!("H|2|{}\nF|",b().fields())),tx,over.clone());
  assert!(matches!(rx.recv().unwrap(),Wire::Hello(_)));assert_eq!(rx.recv().unwrap(),Wire::Malformed);assert_eq!(rx.recv().unwrap(),Wire::Closed);
  let (tx,_rx)=mpsc::sync_channel(1);assert!(queue(&tx,&over,Wire::Closed));assert!(!queue(&tx,&over,Wire::Closed));assert!(over.load(Ordering::Acquire));
 }
 #[test]fn batch_keeps_positive_and_unknown_and_hard_fault(){
  let s=|e|Poll::Frame(Sample{why:0,sampled:Instant::now(),evidence:e,cost_ms:1,detail:String::new()});
  let mut bt=Batch::new();bt.add(s(Evidence::Positive));bt.add(s(Evidence::Negative));
  assert!(matches!(bt.finish(),Poll::Frame(Sample{evidence:Evidence::Positive,..})));
  let mut bt=Batch::new();bt.add(s(Evidence::Unknown));bt.add(s(Evidence::Positive));bt.add(s(Evidence::Negative));
  assert!(matches!(bt.finish(),Poll::Frame(Sample{evidence:Evidence::Unknown,..})));
  let mut bt=Batch::new();let mut f=HostFault::new(FaultKind::Unavailable,0,String::new());f.fallback_permitted=true;
  bt.add(Poll::Fault(f));bt.add(Poll::Fault(HostFault::new(FaultKind::Protected,0,String::new())));bt.add(s(Evidence::Negative));
  assert!(!fault(bt.finish(),FaultKind::Protected).allows_gdi());
 }
 #[test]fn invalid_target_and_unbound_helper_never_launch(){
  assert!(WgcClient::start(Path::new(r"X:\missing.exe"),Target(0,0),1).is_err());
  assert!(trusted_path(Path::new(r"X:\wrong.exe")).is_err());
  assert!(digest_expected("g").is_none());assert_eq!(digest_expected(&"ab".repeat(32)),Some([171;32]));
  let a=nonce().unwrap();let b=nonce().unwrap();assert!(nonce_valid(&a)&&nonce_valid(&b)&&a!=b);
 }
 #[test]fn soft_wait_only_after_delivered_real_frame_and_never_refreshes_stamp(){
  let b=b();let t=Instant::now();let mut g=FrameGate::new(b.clone());let clock=|(q,ms)|Some((q,t+Duration::from_millis(ms)));
  assert!(matches!(g.waiting(t,"pre-H".into()),Poll::Pending));
  assert!(matches!(g.interpret(h(&b),clock((2_000_010,0))),Poll::Pending));
  assert!(matches!(g.waiting(t,"pre-F".into()),Poll::Pending));
  let got=g.interpret(f(&b,1,2_000_010,"N"),clock((2_000_010,0)));
  assert!(matches!(got,Poll::Frame(_)));g.delivered(&got);
  assert!(matches!(g.waiting(t+Duration::from_millis(101),"none".into()),Poll::Waiting(WaitSample{last_valid,..}) if last_valid==t));
  // A monotonically newer negative arrives 110ms old; it cannot become
  // a current classification or extend the original trusted sample.
  let delayed=g.interpret(f(&b,2,2_100_010,"N"),clock((3_200_010,120)));
  assert!(matches!(delayed,Poll::Waiting(WaitSample{last_valid,..}) if last_valid==t));g.delivered(&delayed);
  assert_eq!(g.trusted,Some(t));assert_eq!(g.last_good,Some(t));assert_eq!(g.late_dropped,1);
  assert!(matches!(g.waiting(t+Duration::from_millis(600),"none".into()),Poll::Waiting(_)));
  let end=fault(g.waiting(t+Duration::from_millis(601),"none".into()),FaultKind::Stale);assert!(!end.terminal()&&!end.allows_gdi()&&g.trusted.is_none());
  let fresh=g.interpret(f(&b,3,8_500_010,"N"),clock((8_500_011,650)));assert!(matches!(fresh,Poll::Frame(_)));
  g.delivered(&fresh);assert!(g.trusted.is_some()); // watch still requires 2 fresh confirmations; no old hold.
 }
 #[test]fn soft_wait_never_masks_unsafe_unknown_duplicate_future_or_timeout(){
  let b=b();let t=Instant::now();
  for msg in [e(&b,2,"Protected",0),e(&b,2,"GpuBusy",0),parse(format!("E|{}|2|Waiting|0|stage=8",b.fields())),
    f(&b,2,2_000_010,"N"),f(&b,2,9_000_000,"N"),f(&b,2,2_100_010,"P"),f(&b,2,2_100_010,"U")]{
   let mut g=FrameGate::new(b.clone());g.interpret(h(&b),Some((2_000_010,t)));
   let fresh=g.interpret(f(&b,1,2_000_010,"N"),Some((2_000_010,t)));g.delivered(&fresh);
   assert!(matches!(g.interpret(msg,Some((3_200_010,t+Duration::from_millis(120)))),Poll::Fault(_)));
   assert!(g.trusted.is_none());
  }
  let mut g=FrameGate::new(b.clone());g.interpret(h(&b),Some((2_000_010,t)));
  let fresh=g.interpret(f(&b,1,2_000_010,"N"),Some((2_000_010,t)));g.delivered(&fresh);
  let waiting=parse(format!("E|{}|2|Waiting|0|stage=5",b.fields()));
  assert!(matches!(g.interpret(waiting,Some((3_200_010,t+Duration::from_millis(120)))),Poll::Waiting(WaitSample{last_valid,..}) if last_valid==t));
 }
 #[test]fn only_ambiguous_title_or_bar_retains_previous_stamp(){
  let b=b();let t=Instant::now();
  for why in [1,2,3,4,5,6,8,9]{
   let mut g=FrameGate::new(b.clone());g.interpret(h(&b),Some((2_000_010,t)));
   let f1=g.interpret(f(&b,1,2_000_010,"N"),Some((2_000_010,t)));g.delivered(&f1);
   let wire=parse(format!("F|{}|2|2300010|U|4|w=800;h=94;stage=6;age=4;why={why}",b.fields()));
   let result=g.interpret(wire,Some((2_300_010,t+Duration::from_millis(30))));
   g.delivered(&result);
   assert!(matches!(result,Poll::Frame(Sample{evidence:Evidence::Unknown,..})));
   assert_eq!(g.trusted,if matches!(why,8|9){Some(t)}else{None});
  }
 }
}

static V5_CONFIG:std::sync::OnceLock<std::sync::Mutex<Option<target::Settings>>>=std::sync::OnceLock::new();
pub fn set_authorized_config(s:Option<target::Settings>){let mut c=V5_CONFIG.get_or_init(Default::default).lock().unwrap_or_else(|e|e.into_inner());*c=s;}
fn authorized_config()->Option<target::Settings>{V5_CONFIG.get_or_init(Default::default).lock().ok()?.clone()}
/// Explicit binding-only self-check; neither engine input nor helper capture
/// is started. It must receive the exact authenticated helper HELLO.
pub fn check_binding(s:&target::Settings)->Result<(),String>{
 let helper=sibling_path().map_err(|e|e.detail)?;let (path,_pin)=trusted_path(&helper).map_err(|e|e.detail)?;
 let binding=Binding{nonce:nonce().ok_or("nonce unavailable")?,epoch:1,target:Target(1,1),roi:[0,0,800,94]};
 let mut cmd=Command::new(&path);cmd.arg("--binding-check").arg(std::process::id().to_string()).arg("1").arg("1").arg("1").arg(&binding.nonce);
 for v in binding.roi{cmd.arg(v.to_string());}
 cmd.current_dir(path.parent().ok_or("invalid parent")?).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(0x0800_0000).env_clear();
 for k in ["SystemRoot","WINDIR"]{if let Some(v)=std::env::var_os(k){cmd.env(k,v);}}
 let c=cmd.spawn().map_err(|e|format!("WGC binding check spawn failed (Windows {})",e.raw_os_error().unwrap_or(0)))?;
 let mut host=PipeHost::attach(c,binding.clone(),s,||true).map_err(|e|e.detail)?;
 match host.rx.recv_timeout(Duration::from_millis(1000)){Ok(Wire::Hello(reply)) if reply==binding=>Ok(()),_=>Err("WGC authenticated binding check did not reply".into())}
}
