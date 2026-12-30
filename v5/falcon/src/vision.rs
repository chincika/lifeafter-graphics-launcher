//! Window-only vision worker. Static valid samples are fresh when each bounded
//! capture independently succeeded; only the skill ROI is inspected. Content
//! equality is not proof of new GPU presentation, nor proof of staleness.
//! No frame logging or persistence; capture and classifier are worker-local.
use crate::{capture::{Capture,CaptureError,Roi},detector::{Detector,Evidence,Gate},model::Target,wgc_client::{self,WgcClient,HostFault,FaultKind,Poll,Sample}};
use std::{sync::{Arc,Mutex,Condvar},thread,time::{Duration,Instant}};
use windows_sys::Win32::{Foundation::HWND,UI::WindowsAndMessaging::{PostMessageW,GetForegroundWindow,GetWindowThreadProcessId}};
const CADENCE:Duration=Duration::from_millis(30);
const WGC_CADENCE:Duration=Duration::from_millis(10);
pub const MAX_FRESH:Duration=Duration::from_millis(100);
pub const MAX_VISUAL_WAIT:Duration=Duration::from_millis(500);
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct WgcScope{pub serial:u64,pub roi:[i32;4],pub client:[i32;4],pub dpi:u32}

#[derive(Clone,Debug)]
pub struct Observation{
    pub paused:bool,
    pub evidence:Evidence,
    pub sampled:Instant,
    pub cost_ms:u128,
    pub detail:String,
    pub scope:Option<WgcScope>,
    pub authority:u64,
    pub wait_since:Option<Instant>,
}
#[derive(Clone,Copy,Debug,Default)]
struct Counts { captured:u64, failed:u64, negative:u64, positive:u64, unknown:u64, waiting:u64, rebuilds:u64, recoveries:u64 }
impl Counts{
    fn add(&mut self,cap_ok:bool,e:Evidence){
        if cap_ok{self.captured=self.captured.saturating_add(1)}else{self.failed=self.failed.saturating_add(1)}
        let n=match e{Evidence::Negative=>&mut self.negative,Evidence::Positive=>&mut self.positive,Evidence::Unknown=>&mut self.unknown};
        *n=n.saturating_add(1);
    }
}
#[derive(Clone,Debug)]
struct Record {
    epoch:u64, sampled:Instant, cost_ms:u128, counts:Counts,
    evidence:Evidence, paused:bool, capture:String, classification:String, last_error:String, waiting_detail:String
}
impl Record{
    fn format(&self,current_epoch:u64,now:Instant)->String{
        let scope=if self.epoch==current_epoch{"当前目标"}else{"上次目标"};
        let age=now.saturating_duration_since(self.sampled).as_millis();
        let result=match self.evidence{
            Evidence::Positive=>"技能进行中",Evidence::Negative if self.paused=>"等待第二帧",Evidence::Negative=>"视觉已判无技能",Evidence::Unknown=>"未知，真实输入透传"
        };
        let result=if self.epoch==current_epoch&&age>MAX_FRESH.as_millis(){"采样已过期，真实输入透传"}else{result};
        let c=self.counts;
        let tail=if self.last_error.is_empty(){String::new()}else{format!("；最近失败：{}",self.last_error)};let waiting=if self.waiting_detail.is_empty(){String::new()}else{format!("；{}",self.waiting_detail)};
        format!("{scope} · {result} · {age}ms前 · {cost}ms\n采集成功 {} / 失败 {} / 等待 {}；判定无 {} / 有 {} / 疑 {}\n自动重建 {} 次 / 恢复有效识别 {} 次\n{}；{}{}{}",c.captured,c.failed,c.waiting,c.negative,c.positive,c.unknown,c.rebuilds,c.recoveries,self.capture,self.classification,tail,waiting,cost=self.cost_ms)
    }
}
#[derive(Clone,Debug,PartialEq,Eq)]pub struct FailureRecord{pub seq:u64,pub kind:u8,pub code:Option<u32>,pub stage:Option<u32>,pub reason:Option<u32>,pub phase:Option<u32>,pub cost:Option<u64>} struct Shared{fault:Option<FailureRecord>,epoch:u64,target:Option<Target>,wgc:bool,latest:Option<Observation>,diagnostic:Option<Record>,closed:bool}
fn target_still_foreground(t:Target)->bool{
    // Metadata-only final check on this vision worker. Nothing is captured.
    unsafe {
        let h=GetForegroundWindow();
        if h.is_null()||h as usize!=t.0||t.1==0{return false}
        let mut pid=0u32;
        GetWindowThreadProcessId(h,&mut pid)!=0&&pid==t.1
    }
}
fn real_target_error(err:CaptureError)->bool {
    // A focus transition can precede the UI epoch update. It is not a
    // completed target sample and must not replace the last actual target
    // diagnostic or inflate the capture-failure counter.
    err!=CaptureError::NotForeground
}
fn publish_result(a:&mut Shared,obs:Observation,record:Option<Record>){
    a.latest=Some(obs);
    if let Some(r)=record{a.diagnostic=Some(r)}
}
pub struct Watch{shared:Arc<(Mutex<Shared>,Condvar)>}

/// Only an independently completed sample timestamp counts toward recovery.
/// A capture failure, duplicate timestamp, expired or non-monotonic frame
/// always cancels a previous Clear. The same valid pixel content at a NEW
/// sample timestamp remains eligible; no pixel equality timer.
struct FreshGate {
    gate:Gate,
    origin:Instant,
    previous:Option<Instant>,
    confirming:bool,
}
impl FreshGate {
    fn new(origin:Instant)->Self {Self{gate:Gate::new(),origin,previous:None,confirming:false}}
    fn reset(&mut self){self.gate.reset();self.previous=None;self.confirming=false}
    // A pending pool grants no output. Retain only a first fresh vote,
    // never a prior CLEAR decision. The next sample must itself be fresh.
    fn lapse(&mut self){if !self.confirming{self.reset()}}
    fn fault(&mut self,detail:&'static str)->(Evidence,bool,&'static str){
        self.reset();(Evidence::Unknown,true,detail)
    }
    fn accept(&mut self,evidence:Evidence,sampled:Instant,now:Instant)->(Evidence,bool,&'static str){
        if evidence==Evidence::Unknown {
            return self.fault("画面信息不足，无法确认技能状态");
        }
        let Some(age)=now.checked_duration_since(sampled) else {
            return self.fault("采样时间异常");
        };
        if age>MAX_FRESH{return self.fault("画面采样超时")}
        if let Some(prev)=self.previous{
            let Some(gap)=sampled.checked_duration_since(prev) else{
                return self.fault("采样时间倒退");
            };
            if gap.is_zero(){return self.fault("重复的采样时间戳")}
            if gap>MAX_FRESH||(!self.confirming&&now.saturating_duration_since(prev)>MAX_FRESH){self.gate.reset();}
        }
        let Some(t)=sampled.checked_duration_since(self.origin) else{
            return self.fault("采样时间异常");
        };
        let at=t.as_millis().min(u128::from(u64::MAX)) as u64;
        self.previous=Some(sampled);
        let paused=self.gate.update(evidence,at);
        self.confirming=paused&&evidence==Evidence::Negative;
        (evidence,paused,"")
    }
}

// WGC is an explicit opt-in to an isolated, authenticated companion. This
// process receives only classification and original QPC-derived timestamps.
// No WGC DLL/GPU objects or captured pixels are loaded into the input host.
enum SourceStep {
    
    Frame(Sample,Option<WgcScope>),
    Pending { detail:String, waiting:bool, scope:Option<WgcScope> },
    Fault { detail:String, cost_ms:u128, recordable:bool },
}
struct RebuildWait {
    began:Instant,
    blank:bool,
    stable:Option<([i32;4],Instant)>,
    reason:String,
}
const RETRY_WINDOW:Duration=Duration::from_secs(30);
const RETRY_STABLE:Duration=Duration::from_millis(500);
const RETRY_LIMIT:usize=3;
const RETRY_WAIT_LIMIT:Duration=Duration::from_secs(8);
struct IsolatedVision {fault:Option<FailureRecord>,failure_seq:u64,
    host:Option<WgcClient>,  blocked:Option<String>,
    rebuild:Option<RebuildWait>, retries:std::collections::VecDeque<Instant>, serial:u64,
}
impl IsolatedVision {
    fn new()->Self{Self{fault:None,failure_seq:0,host:None,blocked:None,rebuild:None,retries:Default::default(),serial:0}}
    fn reset(&mut self){
        self.host.take();self.blocked=None;self.rebuild=None;
        self.retries.clear();
        // serial remains unique across target/option epochs. Child sessions
        // also carry a fresh random nonce and explicit target/ROI binding.
    }
    fn recent_retries(&mut self,now:Instant)->usize{
        while self.retries.front().is_some_and(|v|now.saturating_duration_since(*v)>=RETRY_WINDOW){
            self.retries.pop_front();
        }
        self.retries.len()
    }
    fn note_fault(&mut self,f:&HostFault){if f.kind==FaultKind::Focus||(f.kind==FaultKind::Waiting&&!f.terminal()){return}self.failure_seq=self.failure_seq.saturating_add(1);let [code,stage,reason,phase]=f.numeric_fields();self.fault=Some(FailureRecord{seq:self.failure_seq,kind:f.kind.code(),code,stage,reason,phase,cost:if stage.is_some()||f.cost_ms>0{Some(f.cost_ms)}else{None}});} fn handle_fault(&mut self,f:HostFault,now:Instant)->SourceStep{self.note_fault(&f);
        let detail=format!("WGC {} · {}",f.kind.label(),f.detail);
        let cost_ms=f.cost_ms as u128;
        if f.allows_gdi(){self.host.take();self.blocked=Some(detail.clone());return SourceStep::Fault{detail,cost_ms,recordable:true};}
        if f.retry_geometry()||f.blank_retry{
            self.host.take();
            if !f.blank_retry&&self.recent_retries(now)>=RETRY_LIMIT{
                self.blocked=Some(format!("{detail}；30秒内最多3次重建，已安全停止"));
            }else{
                self.rebuild=Some(RebuildWait{blank:f.blank_retry,began:now,stable:None,reason:detail.clone()});
            }
            return SourceStep::Fault{detail:format!("{detail}；旧会话已撤权，等待同一目标几何稳定"),cost_ms,recordable:true}
        }
        if f.kind==FaultKind::Waiting&&!f.terminal(){
            return SourceStep::Pending{detail,waiting:true,scope:None};
        }
        if !f.terminal()&&matches!(f.kind,FaultKind::Stale|FaultKind::GpuBusy|FaultKind::Exited){
            // A real stale/busy frame revokes the old gate, but a healthy
            // session can yield a new independently timed frame later.
            return SourceStep::Fault{detail,cost_ms,recordable:true};
        }
        self.host.take();
        self.blocked=Some(detail.clone());
        SourceStep::Fault{detail,cost_ms,recordable:f.kind!=FaultKind::Focus}
    }
    fn cooling(&mut self,wait:&mut RebuildWait,now:Instant)->bool{
        if !wait.blank{return false}
        if self.recent_retries(now)>=RETRY_LIMIT{
            wait.stable=None;wait.began=now;return true
        }
        false
    }
    fn step(&mut self,t:Target,now:Instant)->SourceStep{
        
        if let Some(reason)=&self.blocked{
            return SourceStep::Pending{detail:format!("WGC已安全停止 · {reason}"),waiting:false,scope:None};
        }
        if let Some(mut wait)=self.rebuild.take(){
            if self.cooling(&mut wait,now){
                self.rebuild=Some(wait);
                return SourceStep::Pending{detail:"空画面连续出现，30秒最多重建3次，冷却后自动重试".into(),waiting:true,scope:None}
            }
            if !wait.blank&&(now.saturating_duration_since(wait.began)>=RETRY_WAIT_LIMIT||self.recent_retries(now)>=RETRY_LIMIT){
                let detail=format!("{}；同一目标几何在有界等待内未能重建，安全停止",wait.reason);
                self.blocked=Some(detail.clone());
                return SourceStep::Fault{detail,cost_ms:0,recordable:true}
            }
            match wgc_client::verified_roi(t){
                Ok(roi)=>{
                    let stable_for=if wait.blank{Duration::from_millis(180)}else{RETRY_STABLE};
                    let ready=wait.stable.is_some_and(|(last,since)|last==roi&&now.saturating_duration_since(since)>=stable_for);
                    if ready{
                        self.retries.push_back(now);
                        // Continue into a wholly NEW child/session below.
                    }else{
                        if wait.stable.is_none_or(|(last,_)|last!=roi){wait.stable=Some((roi,now))}
                        let detail=format!("WGC几何待稳定 · {} · 重建前要求{}ms同目标同ROI",wait.reason,stable_for.as_millis());
                        self.rebuild=Some(wait);
                        return SourceStep::Pending{detail,waiting:true,scope:None}
                    }
                }
                Err(f)=>{
                    if f.kind==FaultKind::Focus{
                        self.blocked=Some(f.detail.clone());
                        return SourceStep::Fault{detail:f.detail,cost_ms:0,recordable:false}
                    }
                    if matches!(f.kind,FaultKind::Protected|FaultKind::Api|FaultKind::InvalidPixels|FaultKind::Protocol){self.note_fault(&f);
                        self.blocked=Some(f.detail.clone());
                        return SourceStep::Fault{detail:f.detail,cost_ms:0,recordable:true}
                    }
                    // No child exists during the settling window. A missing
                    // geometry observation never advances the stable timer.
                    wait.stable=None;
                    self.rebuild=Some(wait);
                    return SourceStep::Pending{detail:format!("WGC等待可验证的同目标几何：{}",f.detail),waiting:true,scope:None};
                }
            }
        }
        if self.host.is_none(){
            self.serial=self.serial.wrapping_add(1).max(1);
            match wgc_client::sibling_path().and_then(|path|WgcClient::start(&path,t,self.serial)){
                Ok(host)=>{self.host=Some(host);return SourceStep::Pending{detail:"WGC已启动隔离目标窗口会话，等待真实新帧；不接管".into(),waiting:true,scope:None}},
                Err(f)=>return self.handle_fault(f,now),
            }
        }
        let host=self.host.as_mut().unwrap();
        let result=host.poll(t);
        let scope=host.continuity().map(|g|WgcScope{serial:self.serial,roi:g.roi,client:g.client,dpi:g.dpi});
        match result{
            Poll::Frame(s)=>SourceStep::Frame(s,scope),
            Poll::Pending=>SourceStep::Pending{detail:"WGC等待首个真实帧".into(),waiting:true,scope:None},
            Poll::Waiting(w)=>SourceStep::Pending{detail:w.detail,waiting:true,scope},
            Poll::Fault(f)=>self.handle_fault(f,now),
        }
    }
}

// A normal empty WGC queue is not a new sample or a fresh negative. Preserve
// the original valid timestamp only until its real 100ms life ends; otherwise
// revoke through UNKNOWN without manufacturing a current capture time.
fn pending_observation(previous:Option<&Observation>,gate:&mut FreshGate,now:Instant,detail:&str)->Observation{
    if let Some(prior)=previous{
        if prior.evidence!=Evidence::Unknown&&now.checked_duration_since(prior.sampled).is_some_and(|age|age<=MAX_FRESH){
            return prior.clone();
        }
    }
    gate.lapse();
    Observation{paused:true,evidence:Evidence::Unknown,sampled:previous.map_or(now,|v|v.sampled),cost_ms:0,detail:detail.to_owned(),scope:None,authority:1,wait_since:None}
}
// This scoped continuity is not a permission to synthesize. It exclusively
// identifies ordinary WGC wait across a short fixed freshness lapse.
#[derive(Default)]struct ContinuityTrack{
    scope:Option<WgcScope>,last:Option<Instant>,since:Option<Instant>,authority:u64,
}
impl ContinuityTrack{
    fn new()->Self{Self{authority:1,..Default::default()}}
    fn retire(&mut self){if self.scope.take().is_some(){self.authority=self.authority.wrapping_add(1).max(1)}self.last=None;self.since=None;}
    fn expire(&mut self,now:Instant,gate:&mut FreshGate){
        if let Some(last)=self.last{
            if let Some(at)=last.checked_add(MAX_FRESH){
                if now>=at&&self.since.is_none(){self.since=Some(at);gate.lapse()}
            }
        }
        if self.since.is_some_and(|s|now.saturating_duration_since(s)>=MAX_VISUAL_WAIT){self.retire();gate.reset()}
    }
    // Only a fresh, ambiguous title/bar in this live session may keep
    // the existing physical owner. Reset all votes, never extend the timer.
    fn uncertain(&mut self,scope:Option<WgcScope>,sampled:Instant,now:Instant,gate:&mut FreshGate){
        gate.reset();
        self.expire(now,gate);
        if self.scope.is_none()||self.scope!=scope||
           !self.last.is_some_and(|last|last<sampled)||
           !now.checked_duration_since(sampled).is_some_and(|age|age<=MAX_FRESH){
            self.retire();return
        }
        self.since=Some(self.since.map_or(sampled,|s|s.min(sampled)));
    }
    fn pending(&mut self,scope:Option<WgcScope>,now:Instant,gate:&mut FreshGate){
        if scope.is_none()||scope!=self.scope{self.retire();gate.reset();return}
        self.expire(now,gate);
    }
    fn frame(&mut self,scope:Option<WgcScope>,e:Evidence,now:Instant,gate:&mut FreshGate){
        if scope.is_none()||e==Evidence::Unknown{self.retire();return}
        if self.scope!=scope{self.retire();gate.reset();self.scope=scope;}
        self.expire(now,gate);
        if self.scope.is_none(){self.scope=scope;}
    }
    fn accepted(&mut self,e:Evidence,paused:bool,sampled:Instant,gate:&mut FreshGate){
        if e==Evidence::Unknown{self.retire();gate.reset();return}
        if self.scope.is_some(){self.last=Some(sampled);if e==Evidence::Positive||!paused{self.since=None}}
    }
    fn annotate(&self,o:&mut Observation){o.scope=self.scope;o.authority=self.authority;o.wait_since=self.since;}
}
struct Reading{evidence:Evidence,sampled:Instant,cap_ok:bool,recordable:bool,detail:String,capture:String,classification:String,cost_ms:u128}
impl Watch {
    pub fn start(hwnd:HWND,msg:u32)->Result<Self,String>{
        let hwnd=hwnd as usize;
        let shared=Arc::new((
            Mutex::new(Shared{fault:None,epoch:1,target:None,wgc:false,latest:None,diagnostic:None,closed:false}),
            Condvar::new(),
        ));
        let shared_worker=shared.clone();
        thread::Builder::new().name("skill-roi".into()).spawn(move||{
            
            
            let mut host=IsolatedVision::new();let mut recovering=false;
            let mut gate=FreshGate::new(Instant::now());let mut continuity=ContinuityTrack::new();
            let mut old_epoch=0;
            let mut counts=Counts::default();let mut last_error=String::new();
            let mut last_obs:Option<Observation>=None;let mut last_record:Option<Record>=None;let mut last_notify:Option<Instant>=None;
            let(lock,cv)=&*shared_worker;
            loop{
                let(epoch,target,use_wgc,closed)={
                    let a=lock.lock().unwrap_or_else(|e|e.into_inner());
                    (a.epoch,a.target,a.wgc,a.closed)
                };
                if closed{return}
                if old_epoch!=epoch{
                    // All cleanup (including process handles and GDI buffers)
                    // happens outside the small shared state lock.
                    recovering=false;host.reset();gate.reset();continuity=ContinuityTrack::new();
                    counts=Counts::default();last_error.clear();last_obs=None;last_record=None;old_epoch=epoch;
                }
                let Some(t)=target else{
                    // No target means no capture or child process.
                    host.reset();
                    let a=lock.lock().unwrap_or_else(|e|e.into_inner());
                    let _a=cv.wait_while(a,|v|!v.closed&&v.epoch==epoch&&v.target.is_none()).unwrap_or_else(|e|e.into_inner());
                    continue
                };
                let started=Instant::now();
                let rebuilding=host.rebuild.is_some();
                let step=if !target_still_foreground(t){
                    host.reset();
                    SourceStep::Fault{detail:"目标已离开前台，忽略本次采样".into(),cost_ms:0,recordable:false}
                }else{host.step(t,started)};
                if rebuilding&&host.host.is_some(){counts.rebuilds+=1;recovering=true}
                if host.host.is_none(){recovering=false}
                let (obs,mut record)=match step{
                    SourceStep::Pending{detail,waiting,scope}=>{
                        if waiting{counts.waiting=counts.waiting.saturating_add(1)}
                        let now=Instant::now();
                        continuity.pending(scope,now,&mut gate);
                        let mut obs=if scope.is_some()&&scope==continuity.scope{
                            pending_observation(last_obs.as_ref(),&mut gate,now,&detail)
                        }else{
                            Observation{paused:true,evidence:Evidence::Unknown,sampled:last_obs.as_ref().map_or(now,|v|v.sampled),cost_ms:0,detail:detail.clone(),scope:None,authority:1,wait_since:None}
                        };
                        continuity.annotate(&mut obs);
                        let mut rec=last_record.clone().unwrap_or_else(||Record{
                            epoch,sampled:obs.sampled,cost_ms:0,counts,evidence:Evidence::Unknown,paused:true,
                            capture:"隔离WGC目标窗口 · 尚无有效帧".into(),
                            classification:"未执行图像分类".into(),last_error:String::new(),waiting_detail:String::new(),
                        });
                        rec.counts=counts;rec.evidence=obs.evidence;rec.paused=obs.paused;rec.sampled=obs.sampled;
                        rec.waiting_detail=detail;
                        (obs,Some(rec))
                    },
                    other=>{
                        let ambiguous=matches!(&other,SourceStep::Frame(s,Some(_)) if s.evidence==Evidence::Unknown&&matches!(s.why,8|9));
                        let source_scope=match &other{SourceStep::Frame(_,s)=>*s,_=>None};
                        let mut read=match other{
                            
                            SourceStep::Frame(s,scope)=>Reading{evidence:if scope.is_some(){s.evidence}else{Evidence::Unknown},sampled:s.sampled,cap_ok:true,recordable:true,
                                detail:if s.evidence==Evidence::Unknown{format!("WGC判定不确定 · {}（why={}）",match s.why{8=>"技能标题相似",9=>"蓝条出现但标题未确认",4=>"画面过暗",5=>"对比度不足",6=>"有效像素过少",_=>"画面无效"},s.why)}else{String::new()},
                                capture:format!("WGC隔离子进程 · {}",s.detail),classification:"真实新帧数值分类，无像素通信".into(),cost_ms:s.cost_ms as u128},
                            SourceStep::Fault{detail,cost_ms,recordable}=>Reading{evidence:Evidence::Unknown,
                                sampled:Instant::now(),cap_ok:false,recordable,detail:detail.clone(),capture:detail,
                                classification:"未执行图像分类".into(),cost_ms},
                            SourceStep::Pending{..}=>unreachable!(),
                        };
                        if !target_still_foreground(t){
                            host.reset();read.evidence=Evidence::Unknown;read.recordable=false;
                            read.detail="目标已离开前台，忽略本次采样".into();
                        }
                        let now=Instant::now();
                        let(evidence,paused,validation)=if ambiguous&&read.recordable{
                            continuity.uncertain(source_scope,read.sampled,now,&mut gate);
                            (Evidence::Unknown,true,"")
                        }else{
                            continuity.frame(source_scope,read.evidence,now,&mut gate);
                            let v=gate.accept(read.evidence,read.sampled,now);
                            continuity.accepted(v.0,v.1,read.sampled,&mut gate);
                            v
                        };
                        let detail=if read.detail.is_empty(){validation.to_owned()}else{read.detail};
                        let rec=if read.recordable{
                            counts.add(read.cap_ok,evidence);
                            if evidence==Evidence::Unknown{last_error=detail.clone()}
                            Some(Record{epoch,sampled:read.sampled,cost_ms:read.cost_ms,counts,evidence,paused,
                                capture:read.capture,classification:read.classification,last_error:last_error.clone(),waiting_detail:String::new()})
                        }else{None};
                        let mut obs=Observation{paused,evidence,sampled:read.sampled,cost_ms:read.cost_ms,detail,scope:None,authority:1,wait_since:None};
                        continuity.annotate(&mut obs);
                        (obs,rec)
                    }
                };
                // A foreground transition even during pending IPC is a hard
                // authority loss; never let a previously valid frame leak.
                let obs=if !target_still_foreground(t){
                    host.reset();gate.reset();continuity.retire();record=None;
                    Observation{paused:true,evidence:Evidence::Unknown,sampled:obs.sampled,cost_ms:0,detail:"目标已离开前台，真实输入放行".into(),scope:None,authority:continuity.authority,wait_since:None}
                }else{obs};
                if recovering&&obs.scope.is_some()&&(obs.evidence==Evidence::Positive||(!obs.paused&&obs.evidence==Evidence::Negative)){
                    recovering=false;counts.recoveries+=1;
                    if let Some(r)=record.as_mut(){r.counts=counts}
                }
                last_obs=Some(obs.clone());
                if let Some(r)=record.as_ref(){last_record=Some(r.clone())}
                {
                    let mut a=lock.lock().unwrap_or_else(|e|e.into_inner());
                    if a.closed{return}
                    if a.epoch!=epoch||a.target!=Some(t)||a.wgc!=use_wgc{continue}
                    if let Some(f)=host.fault.take(){a.fault=Some(f);}publish_result(&mut a,obs,record);
                }
                if last_notify.is_none_or(|t|t.elapsed()>=Duration::from_millis(120)){unsafe{PostMessageW(hwnd as HWND,msg,epoch as usize,0);}last_notify=Some(Instant::now());}
                // A live pipe already waits for frames. Avoid adding a second polling delay.
                let cadence=if use_wgc&&host.host.is_some(){Duration::ZERO}else if host.rebuild.is_some(){Duration::from_millis(50)}else if use_wgc&&host.blocked.is_none(){WGC_CADENCE}else{CADENCE};let wait=cadence.saturating_sub(started.elapsed());
                if wait>Duration::ZERO{
                    let a=lock.lock().unwrap_or_else(|e|e.into_inner());
                    let _=cv.wait_timeout_while(a,wait,|v|!v.closed&&v.epoch==epoch).unwrap_or_else(|e|e.into_inner());
                }
            }
        }).map_err(|e|format!("无法创建技能检测线程：{}",e))?;
        Ok(Self{shared})
    }
    pub fn set_source(&self,target:Option<Target>,wgc:bool,reset:bool)->u64{
        let(lock,cv)=&*self.shared;let mut a=lock.lock().unwrap_or_else(|e|e.into_inner());
        if reset||a.target!=target||a.wgc!=wgc{
            a.epoch=a.epoch.wrapping_add(1);a.target=target;a.wgc=wgc;a.latest=None;cv.notify_all();
        }
        a.epoch
    }
    // Retain GDI-compatible test callers; the driver uses explicit set_source.
    pub fn set_target(&self,target:Option<Target>)->u64{self.set_source(target,false,false)}
    pub fn reset_target(&self,target:Option<Target>)->u64{self.set_source(target,false,true)}
    pub fn observation(&self,epoch:u64)->Option<Observation>{
        // The output worker (never the isolated mouse hook) can take this
        // small state lock. Transient writer contention is not capture failure.
        let a=self.shared.0.lock().unwrap_or_else(|e|e.into_inner());
        if a.epoch==epoch{a.latest.clone()}else{None}
    }
    /// Returns a durable last-target record with count and reason, even if
    /// focus was switched to our own UI after the last game sample. Epoch
    /// mismatch is refused; stale records are clearly labeled "上次目标".
    /// No pixels are retained here or written to disk.
    pub fn failure(&self)->Option<FailureRecord>{self.shared.0.try_lock().ok()?.fault.clone()} pub fn counts(&self,epoch:u64)->Option<[u64;8]>{let a=self.shared.0.try_lock().ok()?;let r=a.diagnostic.as_ref()?;if a.epoch!=epoch || r.epoch!=epoch{return None}let c=r.counts;Some([c.captured,c.failed,c.waiting,c.negative,c.positive,c.unknown,c.rebuilds,c.recoveries])} pub fn diagnostic(&self,epoch:u64)->Option<String>{
        let record={
            let a=self.shared.0.lock().unwrap_or_else(|e|e.into_inner());
            if a.epoch!=epoch{return None}
            a.diagnostic.clone()
        }?;
        Some(record.format(epoch,Instant::now()))
    }
    pub fn shutdown(&self){
        let(lock,cv)=&*self.shared;let mut a=lock.lock().unwrap_or_else(|e|e.into_inner());
        a.closed=true;a.target=None;a.latest=None;cv.notify_all();
        // No authority to synthesize input, no join on a graphics-driver stall.
    }
}
impl Drop for Watch{fn drop(&mut self){self.shutdown()}}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::{Frame,FRAME_WIDTH,FRAME_HEIGHT};
    #[test]
    fn wgc_pending_keeps_original_stamp_only_to_100ms_then_requires_two_new_negatives(){
        let t=Instant::now();let mut g=FreshGate::new(t);
        let e=Evidence::Negative;g.accept(e,t,t);assert!(!g.accept(e,t+Duration::from_millis(20),t+Duration::from_millis(20)).1);
        let old=Observation{paused:false,evidence:e,sampled:t+Duration::from_millis(20),cost_ms:1,detail:String::new(),scope:None,authority:1,wait_since:None};
        let pending=pending_observation(Some(&old),&mut g,t+Duration::from_millis(100),"waiting");
        assert_eq!(pending.sampled,old.sampled);assert_eq!(pending.evidence,e);assert!(!pending.paused);
        let expired=pending_observation(Some(&old),&mut g,t+Duration::from_millis(121),"waiting");
        assert_eq!(expired.sampled,old.sampled);assert_eq!(expired.evidence,Evidence::Unknown);assert!(expired.paused);
        assert!(g.accept(e,t+Duration::from_millis(140),t+Duration::from_millis(140)).1);
        assert!(!g.accept(e,t+Duration::from_millis(170),t+Duration::from_millis(170)).1);
    }
    #[test]
    fn blank_revokes_then_rearms_after_budget(){
        let mut h=IsolatedVision::new();let t=Instant::now();
        h.retries.extend([t,t,t]);let mut f=HostFault::new(FaultKind::InvalidPixels,3,"stage=5".into());f.blank_retry=true;
        assert!(matches!(h.handle_fault(f,t),SourceStep::Fault{recordable:true,..}));
        let mut w=h.rebuild.take().unwrap();assert!(h.blocked.is_none()&&h.host.is_none());
        assert!(h.cooling(&mut w,t+Duration::from_secs(29)));
        assert!(!h.cooling(&mut w,t+Duration::from_secs(30)));assert!(w.stable.is_none());
        for kind in [FaultKind::Protected,FaultKind::Protocol,FaultKind::InvalidPixels,FaultKind::Api]{
            h.reset();h.handle_fault(HostFault::new(kind,0,String::new()),t);
            assert!(h.blocked.is_some()&&h.rebuild.is_none());
        }
    }
    #[test]
    fn wgc_geometry_retry_budget_is_bounded_to_three_per_window(){
        let t=Instant::now();let mut h=IsolatedVision::new();
        h.retries.extend([t,t+Duration::from_secs(1),t+Duration::from_secs(2)]);
        assert_eq!(h.recent_retries(t+Duration::from_secs(29)),3);
        assert_eq!(h.recent_retries(t+Duration::from_secs(30)),2);
        h.serial=41;h.reset();assert_eq!(h.serial,41);assert!(h.retries.is_empty());
    }
    #[test]
    fn identical_valid_non_skill_samples_clear_and_stay_clear_over_six_seconds(){
        let origin=Instant::now();
        let mut g=FreshGate::new(origin);
        let mut d=Detector::default();
        let(w,h)=(FRAME_WIDTH,FRAME_HEIGHT);
        let mut data=vec![0;w as usize*h as usize*4];
        for y in 0..h as usize{for x in 0..w as usize{
            let c=if (x/31+y/7)%2==0{45}else{108};
            data[(y*w as usize+x)*4..(y*w as usize+x)*4+4].copy_from_slice(&[c,c,c,255]);
        }}
        let mut frame=Frame{width:w,height:h,bgra:data,captured_at:origin};
        for n in 0..=200 {
            let sampled=origin+Duration::from_millis(n*30);
            frame.captured_at=sampled;
            let e=d.analyze(&frame);
            assert_eq!(e,Evidence::Negative);
            let got=g.accept(e,sampled,sampled+Duration::from_millis(2));
            assert_eq!(got,(Evidence::Negative,n==0,""));
        }
    }
    #[test]
    fn two_distinct_timestamps_and_no_duplicate_read_recovery(){
        let t=Instant::now();let mut g=FreshGate::new(t);let e=Evidence::Negative;
        assert!(g.accept(e,t,t).1);
        assert_eq!(g.accept(e,t,t+Duration::from_millis(10)).0,Evidence::Unknown);
        let a=t+Duration::from_millis(30);let b=t+Duration::from_millis(60);
        assert!(g.accept(e,a,a).1);assert!(!g.accept(e,b,b).1);
    }
    #[test]
    fn failures_stale_future_clock_and_gap_require_new_confirmations(){
        let t=Instant::now();let mut g=FreshGate::new(t);let e=Evidence::Negative;
        let m=|n|t+Duration::from_millis(n);
        assert!(g.accept(e,m(0),m(1)).1);assert!(!g.accept(e,m(30),m(31)).1);
        assert_eq!(g.accept(Evidence::Unknown,m(60),m(61)).0,Evidence::Unknown);
        assert!(g.accept(e,m(90),m(91)).1);assert!(!g.accept(e,m(120),m(121)).1);
        assert_eq!(g.accept(e,m(150),m(251)).0,Evidence::Unknown);
        assert!(g.accept(e,m(260),m(261)).1);assert!(!g.accept(e,m(290),m(291)).1);
        assert_eq!(g.accept(e,m(350),m(349)).0,Evidence::Unknown);
        assert!(g.accept(e,m(400),m(401)).1);assert!(!g.accept(e,m(430),m(431)).1);
        assert!(g.accept(e,m(550),m(551)).1);assert!(!g.accept(e,m(580),m(581)).1);
        assert_eq!(g.accept(e,m(570),m(582)).0,Evidence::Unknown);
    }
    #[test]
    fn positive_pauses_immediately_and_epoch_reset_clears_history(){
        let t=Instant::now();let mut g=FreshGate::new(t);let e=Evidence::Negative;
        let m=|n|t+Duration::from_millis(n);
        g.accept(e,m(0),m(0));assert!(!g.accept(e,m(30),m(30)).1);
        assert!(g.accept(Evidence::Positive,m(60),m(60)).1);
        assert!(g.accept(e,m(90),m(90)).1);
        g.reset();assert!(g.accept(e,m(120),m(120)).1);assert!(!g.accept(e,m(150),m(150)).1);
    }
    #[test]
    fn observation_contention_not_interpreted_as_missing_sample(){
        let t=Instant::now();
        let watch=Watch{shared:Arc::new((Mutex::new(Shared{fault:None,
            epoch:4,target:Some(Target(8,9)),wgc:false,latest:Some(Observation{
                paused:false,evidence:Evidence::Negative,sampled:t,cost_ms:1,detail:String::new(),scope:None,authority:1,wait_since:None,
            }),diagnostic:None,closed:false}),Condvar::new()))};
        // Occupy the short state lock just long enough to exercise the
        // previous try_lock failure path; no window/capture/OS input launched.
        let shared=watch.shared.clone();
        let (tx,rx)=std::sync::mpsc::sync_channel(1);
        let thread=std::thread::spawn(move||{
            let _a=shared.0.lock().unwrap();tx.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        });
        rx.recv().unwrap();
        assert_eq!(watch.observation(4).unwrap().sampled,t);
        assert!(watch.observation(3).is_none());
        thread.join().unwrap();
    }
    #[test]
    fn sticky_record_survives_target_reset_and_labels_previous_target() {
        let t=Instant::now();let mut c=Counts::default();
        c.add(false,Evidence::Unknown);c.add(true,Evidence::Negative);c.add(true,Evidence::Negative);
        let watch=Watch{shared:Arc::new((Mutex::new(Shared{fault:None,
            epoch:4,target:Some(Target(8,9)),wgc:false,latest:None,diagnostic:Some(Record{
                epoch:4,sampled:t,cost_ms:5,counts:c,evidence:Evidence::Negative,paused:false,
                capture:"真实目标 ROI".into(),classification:"有效画面未匹配技能".into(),last_error:"ROI遮挡".into(),waiting_detail:String::new()
            }),closed:false}),Condvar::new()))};
        let first=watch.diagnostic(4).unwrap();
        assert!(first.contains("当前目标"));assert!(first.contains("采集成功 2 / 失败 1"));
        assert!(first.contains("最近失败：ROI遮挡"));
        let later=watch.set_target(None);assert_ne!(later,4);
        assert!(watch.observation(later).is_none());assert!(watch.diagnostic(4).is_none());
        assert!(watch.diagnostic(later).unwrap().contains("上次目标"));
    }
    #[test]
    fn loss_of_focus_before_epoch_update_keeps_the_actual_target_record(){
        let t=Instant::now();let mut counts=Counts::default();
        counts.add(true,Evidence::Negative);
        let old=Record{epoch:7,sampled:t,cost_ms:2,counts,evidence:Evidence::Negative,paused:false,
            capture:"实际目标ROI".into(),classification:"有效画面".into(),last_error:String::new(),waiting_detail:String::new()};
        let mut a=Shared{fault:None,epoch:7,target:Some(Target(2,3)),wgc:false,latest:None,diagnostic:Some(old),closed:false};
        assert!(!real_target_error(CaptureError::NotForeground));
        assert!(real_target_error(CaptureError::Changed));assert!(real_target_error(CaptureError::InvalidPixels));
        let fail=|now:Instant|Observation{paused:true,evidence:Evidence::Unknown,sampled:now,cost_ms:0,detail:"已失焦".into(),scope:None,authority:1,wait_since:None};
        publish_result(&mut a,fail(t+Duration::from_millis(30)),None);
        assert_eq!(a.latest.as_ref().unwrap().evidence,Evidence::Unknown);
        let kept=a.diagnostic.as_ref().unwrap();
        assert_eq!(kept.sampled,t);assert_eq!(kept.counts.failed,0);
        assert_eq!(kept.capture,"实际目标ROI");
        assert!(kept.format(7,t).contains("视觉已判无技能"));
        assert!(!kept.format(7,t).contains("映射Ready"));
        a.diagnostic=None;
        publish_result(&mut a,fail(t+Duration::from_millis(40)),None);
        assert!(a.diagnostic.is_none());assert_eq!(a.latest.as_ref().unwrap().evidence,Evidence::Unknown);
    }
}

#[cfg(test)]
mod sustained_press_tests {
 use super::*;
 use crate::model::{Fx,Mapper};
 #[test]
 fn thirty_gaps_same_hold_then_release() {
    let t=Instant::now();
    let at=|ms| t+Duration::from_millis(ms);
    let target=Some(Target(1,2));
    let scope=Some(WgcScope{serial:1,client:[0,0,1600,900],roi:[529,619,1070,683],dpi:120});
    let mut gate=FreshGate::new(t);
    let mut track=ContinuityTrack::new();
    let negative=|ms,track:&mut ContinuityTrack,gate:&mut FreshGate|{
        track.frame(scope,Evidence::Negative,at(ms),gate);
        let (e,paused,_)=gate.accept(Evidence::Negative,at(ms),at(ms));
        track.accepted(e,paused,at(ms),gate);
        paused
    };
    assert!(negative(0,&mut track,&mut gate));
    for ms in [30,90,150,210,240]{assert!(!negative(ms,&mut track,&mut gate))}
    let mut m=Mapper::default();
    m.set_enabled(true);
    assert!(m.down(target,20));
    assert_eq!(m.tick(target,240),Some(Fx::Down(target.unwrap())));
    let token=track.authority;
    let mut last=240;
    for n in 0..30 {
        assert_eq!(m.tick(target,last+45),Some(Fx::Up));
        track.pending(scope,at(last+101),&mut gate);
        assert_eq!(track.since,Some(at(last+100)));
        assert_eq!(m.begin_visual_wait(target,last+101,true),None);
        let first=last+120+(n%5)*65;
        assert!(negative(first,&mut track,&mut gate));
        assert_eq!(track.since,Some(at(last+100)));
        assert_eq!(m.tick(target,first),None);
        last=first+30;
        assert!(!negative(last,&mut track,&mut gate));
        assert_eq!(track.authority,token);
        assert_eq!(track.since,None);
        assert_eq!(m.resolve_visual_wait(target,last,true,false),None);
        assert_eq!(m.tick(target,last),Some(Fx::Down(target.unwrap())));
        assert_eq!(m.tick(target,last),None);
    }
    assert_eq!(m.begin_visual_wait(target,last+101,true),Some(Fx::Up));
    assert_eq!(m.release(target),(true,None));
    track.pending(scope,at(last+600),&mut gate);
    assert_ne!(track.authority,token);
    assert_eq!(m.resolve_visual_wait(target,last+650,false,false),None);
    assert_eq!(m.tick(target,last+700),None);
 }
}

#[cfg(test)]
mod delayed_frame_tests {
    use super::*;
    #[test]
    fn delayed_first_vote_survives_empty_polls_but_never_grants_a_click() {
        let t=Instant::now();
        let ms=|n|t+Duration::from_millis(n);
        let scope=Some(WgcScope{serial:1,client:[0,0,1600,900],roi:[529,619,1070,683],dpi:120});
        let mut g=FreshGate::new(t);
        let mut c=ContinuityTrack::new();
        let mut last=None;
        let mut clears=0;
        for n in 0..40 {
            let stamp=n*90;
            for poll in [stamp+20,stamp+40] {
                c.pending(scope,ms(poll),&mut g);
                let o=pending_observation(last.as_ref(),&mut g,ms(poll),"empty");
                assert!(o.paused);
                last=Some(o);
            }
            let now=ms(stamp+60);
            c.frame(scope,Evidence::Negative,now,&mut g);
            let(e,paused,_)=g.accept(Evidence::Negative,ms(stamp),now);
            c.accepted(e,paused,ms(stamp),&mut g);
            if !paused{clears+=1;}
            last=Some(Observation{paused,evidence:e,sampled:ms(stamp),cost_ms:3,
                detail:String::new(),scope,authority:c.authority,wait_since:c.since});
        }
        assert_eq!(clears,20);
        assert!(g.accept(Evidence::Negative,ms(3600),ms(3701)).1);
        assert!(g.accept(Evidence::Negative,ms(3710),ms(3720)).1);
        assert!(g.accept(Evidence::Positive,ms(3730),ms(3740)).1);
        assert!(g.accept(Evidence::Negative,ms(3750),ms(3760)).1);
    }
}

#[cfg(test)]
mod ambiguous_tests{
 use super::*;
 #[test]fn no_timer_extension_and_no_revival_across_errors(){
  let t=Instant::now();let ms=|n|t+Duration::from_millis(n);
  let scope=Some(WgcScope{serial:1,client:[0,0,1600,900],roi:[528,581,1069,645],dpi:120});
  let mut g=FreshGate::new(t);
  let mut c=ContinuityTrack::new();
  c.uncertain(scope,t,t,&mut g);assert!(c.scope.is_none());
  c.frame(scope,Evidence::Negative,t,&mut g);
  c.accepted(Evidence::Negative,false,t,&mut g);
  let old=c.authority;
  for n in [30,60,90,200,300,500]{
   c.uncertain(scope,ms(n),ms(n+5),&mut g);
   assert_eq!(c.since,Some(ms(30)));assert_eq!(c.authority,old);
  }
  c.uncertain(scope,ms(530),ms(530),&mut g);
  assert_ne!(c.authority,old);assert!(c.scope.is_none());
  c.frame(scope,Evidence::Negative,ms(550),&mut g);
  assert!(g.accept(Evidence::Negative,ms(550),ms(550)).1);
  c.uncertain(None,ms(560),ms(560),&mut g);assert!(c.scope.is_none());
 }
}

#[cfg(test)]mod falcon_wgc_only_regression{use super::*;#[test]fn explicit_unavailable_never_enables_a_capture_fallback(){for kind in [FaultKind::Unavailable,FaultKind::Startup]{let mut host=IsolatedVision::new();let mut f=HostFault::new(kind,0,"not available".into());f.fallback_permitted=true;assert!(f.allows_gdi());let t=Instant::now();assert!(matches!(host.handle_fault(f,t),SourceStep::Fault{..}));assert!(host.host.is_none()&&host.blocked.is_some());}}}
