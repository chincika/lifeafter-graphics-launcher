//! UI facade + independent action scheduler. The WH_MOUSE_LL callback is
//! owned by input.rs's dedicated message thread; no SendInput executes there.
use std::{cell::RefCell,ptr::null_mut,mem::size_of,sync::{Arc,Mutex,mpsc::{self,Receiver,SyncSender,RecvTimeoutError},atomic::Ordering::SeqCst},thread,time::{Duration,Instant}};
use windows_sys::Win32::{Foundation::*,System::SystemInformation::GetTickCount64,UI::{Accessibility::*,HiDpi::GetDpiForWindow,Input::KeyboardAndMouse::*,WindowsAndMessaging::*}};
use crate::{model::{Mapper,Cfg,Fx,Target},input::{self,Shared,Snapshot,Bounds,Event,CLEAR,ACTIVE,SOFT_WAIT,UNKNOWN},target,vision::{Watch,Observation,WgcScope,MAX_FRESH,MAX_VISUAL_WAIT},detector::Evidence};
pub const DRIVE:u32=WM_APP+41;pub const FOCUS:u32=WM_APP+42;pub const REFRESH:u32=WM_APP+43;pub const VISION:u32=WM_APP+44;pub const TIMER:usize=1641;pub const WATCH_TIMER:usize=1642;
#[derive(Clone,Debug)]struct Desired{target:Option<Target>,cps:u32,hold:u32,skill:bool,wgc:bool,diagnose:bool,generation:u64}
impl Default for Desired{fn default()->Self{Self{target:None,cps:8,hold:220,skill:false,wgc:false,diagnose:false,generation:1}}}
#[derive(Default,Clone,PartialEq,Eq)]struct Status{detail:String,visual:String,last_visual:String,hook:String,metrics:Metrics,counters:[u64;6]}
struct Runtime{shared:Arc<Shared>,desired:Arc<Mutex<Desired>>,status:Arc<Mutex<Status>>,tx:SyncSender<Event>}
#[derive(Default)]struct Front{ui:usize,events:usize,settings:Desired,rt:Option<Runtime>,last:String}
thread_local!{static E:RefCell<Front>=RefCell::new(Front::default());}
fn wake(rt:&Runtime){let _=rt.tx.try_send(Event::Wake);}
fn update(rt:&Runtime,mut v:Desired){
 // Invalidate authority before publishing new settings. Old queue messages
 // cannot reclaim a physical gesture after focus or config changes.
 {let mut d=rt.desired.lock().unwrap_or_else(|e|e.into_inner());rt.shared.invalidate();v.generation=d.generation.wrapping_add(1);*d=v;}
 wake(rt);
}
unsafe extern "system" fn fg_event(_:HWINEVENTHOOK,_:u32,h:HWND,_:i32,_:i32,_:u32,_:u32){
 let ui=E.with(|s|s.try_borrow().ok().map_or(0,|e|e.ui));if ui!=0{PostMessageW(ui as HWND,FOCUS,h as usize,0);}
}
pub unsafe fn start(h:HWND,watch:bool)->Result<(),String>{start_control(h,watch,true)} pub unsafe fn start_control(h:HWND,watch:bool,mapping:bool)->Result<(),String>{
 E.with(|s|s.borrow_mut().ui=h as usize);
 if !watch{return Ok(())}
 let ev=SetWinEventHook(EVENT_SYSTEM_FOREGROUND,EVENT_SYSTEM_FOREGROUND,null_mut(),Some(fg_event),0,0,WINEVENT_OUTOFCONTEXT);
 if ev.is_null(){return Err(format!("前台监视未就绪（{}），保持停用。",GetLastError()))}
 let shared=Arc::new(Shared::new());let desired=Arc::new(Mutex::new(E.with(|e|e.borrow().settings.clone())));let status=Arc::new(Mutex::new(Status::default()));
 let (tx,rx)=mpsc::sync_channel(64);let s=shared.clone();let d=desired.clone();let st=status.clone();let window=h as usize;
 // Start independent emergency/hook pump. It is not installed globally until
 // user enablement and never owns the GUI message pump.
 let emergency=if mapping{let ack=match input::start(shared.clone(),tx.clone(),window,REFRESH){Ok(v)=>v,Err(e)=>{UnhookWinEvent(ev);return Err(e)}};
 ack.recv_timeout(Duration::from_millis(600)).unwrap_or(false)}else{false};
 if let Err(e)=thread::Builder::new().name("click-output".into()).spawn(move||run(s,d,st,rx,window)){
  shared.closed.store(true,SeqCst);shared.poke();UnhookWinEvent(ev);return Err(format!("输出线程无法启动：{}",e))
 }
 E.with(|e|{let mut f=e.borrow_mut();f.events=ev as usize;f.rt=Some(Runtime{shared,desired,status,tx});});
 if emergency||!mapping{Ok(())}else{Err("紧急停用快捷键被占用或线程未就绪，保持停用。".into())}
}
pub unsafe fn configure(cps:u32,hold:u32,skill:bool,wgc:bool){
 E.with(|e|{let mut f=e.borrow_mut();let old=(f.settings.cps,f.settings.hold,f.settings.skill,f.settings.wgc);
  f.settings.cps=cps.clamp(2,16);f.settings.hold=hold.clamp(100,600);f.settings.skill=skill;f.settings.wgc=wgc;
  if old!=(f.settings.cps,f.settings.hold,f.settings.skill,f.settings.wgc){if let Some(rt)=&f.rt{update(rt,f.settings.clone())}}
 })
}
pub unsafe fn change_focus(event_hwnd:usize,t:Option<Target>){
 E.with(|e|{let mut f=e.borrow_mut();let changed=f.settings.target!=t||f.settings.target.is_some_and(|old|old.0!=event_hwnd);
  f.settings.target=t;
  if changed{if let Some(rt)=&f.rt{update(rt,f.settings.clone())}}
 })
}
fn verified_foreground(t:Option<Target>)->bool{
 let Some(t)=t else{return false};
 unsafe{let h=GetForegroundWindow();let mut pid=0;!h.is_null()&&h as usize==t.0&&GetWindowThreadProcessId(h,&mut pid)!=0&&pid==t.1}
}
pub fn status()->(bool,bool,String){E.with(|e|{
 let f=e.borrow();let Some(rt)=f.rt.as_ref()else{return(false,verified_foreground(f.settings.target),f.last.clone())};
 let s=rt.status.try_lock().map_or(String::new(),|s|s.detail.clone());
 (rt.shared.requested.load(SeqCst),verified_foreground(f.settings.target),if s.is_empty(){f.last.clone()}else{s})
})}
pub fn skill_status()->String{E.with(|e|{
 let f=e.borrow();if let Some(rt)=&f.rt{
  if let Ok(st)=rt.status.try_lock(){if !st.visual.is_empty(){return st.visual.clone()}}
 }
 if f.settings.diagnose{"仅视觉诊断 · 等待真实游戏前台".into()}else if f.settings.skill{"视觉检测待确认；真实输入放行".into()}else{"技能检测关闭".into()}
})}
/// Keep the latest foreground-game visual diagnostic separate from live state.
/// A focus loss clears inference authority, not the diagnostic text.
pub fn vision_diagnostic()->String{E.with(|e|{
 let f=e.borrow();if let Some(rt)=&f.rt{
  let st=rt.status.lock().unwrap_or_else(|e|e.into_inner());return st.last_visual.clone()
 }
 String::new()
})}
pub fn hook_status()->String{E.with(|e|{
 let f=e.borrow();let Some(rt)=&f.rt else{return "等待安全确认 · 不接管新输入".into()};
 if !rt.shared.requested.load(SeqCst){return if f.settings.diagnose{"仅视觉诊断 · 真实输入放行".into()}else if rt.shared.fault.load(SeqCst){"输入线程故障 · 真实输入放行".into()}else{"映射停用 · 真实输入放行".into()}}
 let now=unsafe{GetTickCount64()};
 if let Some(s)=rt.shared.snapshot(now){
  if s.gate==CLEAR{return "映射就绪 · 可转换前台左键".into()}
  if s.gate==ACTIVE{return "技能期间 · 新左键原样放行".into()}
  if s.gate==SOFT_WAIT{return "等待画面确认 · 暂停原长按；新按键放行".into()}
 }
 if let Ok(st)=rt.status.try_lock(){if !st.hook.is_empty()&&!st.hook.contains("映射就绪"){return st.hook.clone()}}
 "等待安全确认 · 真实输入放行".into()
})}
pub fn input_diagnostic()->String{E.with(|e|{
 let f=e.borrow();let Some(r)=f.rt.as_ref() else{return "左键观察: 0 / 接管: 0 / 请求: 0\nWin32入队: 0 / 自身钩放行: 0 / 拒绝: 0".into()};
 let s=&r.shared;
 format!("左键观察: {} / 接管: {} / 合成请求: {}\nWin32入队: {} / 自身钩放行: {} / 拒绝: {}",
  s.physical_down.load(SeqCst),s.physical_captured.load(SeqCst),s.send_requested.load(SeqCst),
  s.send_queued.load(SeqCst),s.hook_forwarded.load(SeqCst),s.hook_rejected.load(SeqCst))
})}
/// Explicit, session-local diagnostic mode. It does not grant input authority.
/// A user opening it stops mapping first. Ordinary enable is refused until the diagnostic mode stops.
pub fn diagnostic_active()->bool{E.with(|e|e.borrow().settings.diagnose)}
pub unsafe fn diagnostic(on:bool)->Result<(),String>{E.with(|e|{
 let mut f=e.borrow_mut();if f.settings.diagnose==on{return Ok(())}
 if f.rt.is_none(){return Err("视觉线程未就绪，请正常关闭并重新打开。".into())}
 f.settings.diagnose=on;
 if let Some(rt)=f.rt.as_ref(){
  if on{rt.shared.stop(false);}
  update(rt,f.settings.clone());
 }
 Ok(())
})}
pub unsafe fn enable(on:bool)->Result<(),String>{
 if on&&diagnostic_active(){return Err("当前仅视觉诊断，请先停止诊断，再启用连点。".into())}
 E.with(|e|{
 let mut f=e.borrow_mut();let Some(rt)=&f.rt else{return Err("独立输入线程未就绪，请保持停用。".into())};
 if on{
  if !rt.shared.emergency_ready.load(SeqCst){return Err("紧急停用快捷键不可用，禁止开启映射。".into())}
  if rt.shared.fault.load(SeqCst){return Err("输入保护已触发；请先关闭工具，正常点击松开，再重新打开。".into())}
  let now=GetTickCount64();let last=rt.shared.heartbeat.load(SeqCst);
  if rt.shared.worker_stopped.load(SeqCst)||last==0||now.saturating_sub(last)>250{return Err("输出线程未响应，保持停用；请关闭重开。".into())}
  rt.shared.fault.store(false,SeqCst);rt.shared.invalidate();rt.shared.requested.store(true,SeqCst);rt.shared.poke();wake(rt);f.last.clear();
 }else{rt.shared.stop(false);wake(rt);f.last="已停用映射，正常鼠标操作放行。".into();}
 Ok(())
})}
pub unsafe fn drive(_h:HWND){}
pub unsafe fn vision_tick(_h:HWND){}
pub unsafe fn session_off(){let _=enable(false);let _=diagnostic(false);}
pub unsafe fn shutdown(_h:HWND){
 let(events,rt)=E.with(|e|{let mut f=e.borrow_mut();f.ui=0;(std::mem::take(&mut f.events),f.rt.take())});
 if events!=0{UnhookWinEvent(events as HWINEVENTHOOK);}
 if let Some(rt)=rt{rt.shared.stop(false);rt.shared.closed.store(true,SeqCst);rt.shared.poke();wake(&rt);
  // Only a bounded wait for balancing release; hook authority is already off.
  let started=Instant::now();while (!rt.shared.worker_stopped.load(SeqCst)||rt.shared.hook_tid.load(SeqCst)!=0)&&started.elapsed()<Duration::from_millis(220){thread::sleep(Duration::from_millis(5));}
 }
}

fn now()->u64{unsafe{GetTickCount64()}}
fn status_update(shared:&Arc<Mutex<Status>>,s:Status,ui:usize){
 let changed={let mut last=shared.lock().unwrap_or_else(|e|e.into_inner());if *last==s{false}else{*last=s;true}};
 if changed{unsafe{PostMessageW(ui as HWND,REFRESH,0,0);}}
}
fn rid_label(r:u32)->String{let s=if r>=0x4000{"系统"}else if r>=0x3000{"高权限"}else if r>=0x2000{"普通权限"}else{"低权限"};format!("{}（0x{:X}）",s,r)}
unsafe fn point_in_target(t:Target,b:Bounds)->bool{
 let mut p=POINT{x:0,y:0};if GetCursorPos(&mut p)==0||!b.contains(p){return false}
 target::point_allowed(t,target::ClientBounds{left:b.l,top:b.t,right:b.r,bottom:b.b},p.x,p.y)
}
unsafe fn submit(flags:&[u32])->u32{
 let mut a=[INPUT::default();2];for(i,f)in flags.iter().enumerate(){a[i]=INPUT{r#type:INPUT_MOUSE,Anonymous:INPUT_0{mi:MOUSEINPUT{dwFlags:*f,dwExtraInfo:input::marker(),..Default::default()}}};}
 SendInput(flags.len()as u32,a.as_ptr(),size_of::<INPUT>()as i32)
}
#[derive(Default)]struct Ledger{down:bool,release_failed:bool,last_block:String,point_changed:bool,lease_wait:bool}
impl Ledger{
 // Balanced output is sent only from this scheduler; one bounded retry.
 unsafe fn release(&mut self,s:&Shared)->bool{
  if !self.down{return true}
  s.injection_guard_until.store(now().saturating_add(120),SeqCst);
  let ok=submit(&[MOUSEEVENTF_LEFTUP])==1||submit(&[MOUSEEVENTF_LEFTUP])==1;
  self.down=false;
  // No infinite retry loop if standard Windows release itself is refused.
  if !ok{self.release_failed=true;s.stop(true);}
  ok
 }
 unsafe fn deliver(&mut self,fx:Fx,s:&Shared,epoch:u64,t:Target,b:Bounds,skill_owner:Option<u64>,owner:Option<u64>)->bool{
  let gate=if skill_owner.is_some(){ACTIVE}else{CLEAR};
  self.lease_wait=false;self.point_changed=false;
  match fx{
   Fx::Up=>self.release(s),
   Fx::Down(p)|Fx::Tap(p)=>{
    let fresh=s.snapshot(now()).is_some_and(|a|a.epoch==epoch&&a.target==p&&a.gate==gate);
    if p!=t||!fresh{self.lease_wait=p==t&&s.snapshot(now()).is_some_and(|a|a.epoch==epoch&&a.target==p&&a.gate==SOFT_WAIT);self.last_block="输出前授权过期或目标变更；已停止旧手势，物理放行".into();return false}
    if !point_in_target(t,b){
     self.point_changed=true;self.last_block="输出前落点发生变化".into();return false
    }
    // Recheck after any expensive target query.
    if !s.snapshot(now()).is_some_and(|a|a.epoch==epoch&&a.target==p&&a.gate==gate){self.lease_wait=s.snapshot(now()).is_some_and(|a|a.epoch==epoch&&a.target==p&&a.gate==SOFT_WAIT);self.last_block="输出前状态已变化；真实输入放行".into();return false}
    s.injection_guard_until.store(now().saturating_add(120),SeqCst);
    if let Some(id)=skill_owner{
     if id==0||s.held.load(SeqCst)!=id||!matches!(fx,Fx::Down(_)){return false}
    }
    let id=if matches!(fx,Fx::Down(_)){let Some(id)=owner else{return false};if s.held.load(SeqCst)!=id{return false}id}else{0};
    s.shot_owner.store(id,SeqCst);
    s.skill_owner.store(skill_owner.unwrap_or(0),SeqCst);
    s.permit_epoch.store(epoch,SeqCst);
    if s.epoch.load(SeqCst)!=epoch||!s.requested.load(SeqCst){s.permit_epoch.store(0,SeqCst);self.last_block="发送前已取消授权".into();return false}
    let pair=matches!(fx,Fx::Tap(_));
    s.send_requested.fetch_add(1,SeqCst);
    let n=if pair{submit(&[MOUSEEVENTF_LEFTDOWN,MOUSEEVENTF_LEFTUP])}else{submit(&[MOUSEEVENTF_LEFTDOWN])};
    self.down=n==1;
    if n!=(if pair{2}else{1}){self.last_block=format!("Windows标准SendInput未完整入队（返回 {}）；已停用。请检查游戏是否接受标准输入。",n);s.stop(true);if self.down{self.release(s);}return false}
    s.send_queued.fetch_add(1,SeqCst);self.last_block.clear();true
   }
  }
 }
}
fn cancel(m:&mut Mapper,gesture:&mut Option<u64>,ledger:&mut Ledger,shared:&Shared){
 *gesture=None;shared.held.store(0,SeqCst);shared.released.store(0,SeqCst);
 m.cancel();m.forget_physical();unsafe{ledger.release(shared);}
}
pub(crate) fn gate_decision(skill:bool,eligible:bool,observation:Option<&Observation>,previous:u8)->(u8,String){
 if !eligible{return(UNKNOWN,"前台映射资格未确认；真实输入放行".into())}
 if !skill{return(CLEAR,"技能视觉关闭 · 仅检测基础连点".into())}
 let Some(o)=observation else{return(UNKNOWN,"等待有效画面；真实新输入放行".into())};
 if o.sampled.elapsed()>MAX_FRESH{return(UNKNOWN,"视觉采样超过100ms未刷新；真实新输入放行".into())}
 let cost=if o.cost_ms==0{"<1ms".to_string()}else{format!("{}ms",o.cost_ms)};
 match o.evidence{
  Evidence::Positive=>(ACTIVE,format!("高压水弹 · 按住时保持左键 · {}",cost)),
  Evidence::Negative if !o.paused=>(CLEAR,format!("未检测到技能 · {}",cost)),
  Evidence::Negative if previous==ACTIVE=>(ACTIVE,format!("等待确认技能结束 · {}",cost)),
  Evidence::Negative=>(UNKNOWN,"等待第二份独立画面确认；真实新输入放行".into()),
  Evidence::Unknown=>(UNKNOWN,if o.detail.is_empty(){"画面无法确认；真实新输入放行".into()}else{format!("{}；真实输入放行",o.detail)}),
 }
}
// An action that loses its final target/permission must not immediately
// republish Ready in the next scheduler slice. Require independent, fresh
// valid samples through a short settling window, and cap repeated failures.
#[derive(Default)]struct Recheck{since:Option<Instant>,first:Option<Instant>,failures:u8}
impl Recheck{
 fn reject(&mut self,at:Instant){self.since=Some(at);self.first=None;self.failures=self.failures.saturating_add(1);}
 fn ready(&mut self,valid:bool,at:Instant)->bool{
  let Some(since)=self.since else{return valid};
  if !valid{self.first=None;return false}
  let first=*self.first.get_or_insert(at);
  if at.saturating_duration_since(first)>=Duration::from_millis(48)&&at.saturating_duration_since(since)>=Duration::from_millis(100){
    self.since=None;self.first=None;true
  }else{false}
 }
 fn succeeded(&mut self){self.failures=0}
}
type VisualBinding=(u64,u64,WgcScope);
fn binding(o:Option<&Observation>,wepoch:u64,client:Option<([i32;4],u32)>)->Option<VisualBinding>{
 let o=o?;let scope=o.scope?;
 if client!=Some((scope.client,scope.dpi)){return None}
 Some((wepoch,o.authority,scope))
}
fn matched_wait(mode:u8,o:Option<&Observation>)->bool{
 mode==UNKNOWN||(mode==ACTIVE&&o.is_some_and(|o|o.evidence==Evidence::Negative&&o.wait_since.is_some()))
}
fn wait_window(o:Option<&Observation>,now:Instant)->Option<(Instant,Instant)>{
 let o=o?;o.scope?;
 let since=o.wait_since.or_else(||{
    let until=o.sampled.checked_add(MAX_FRESH)?;
    if now>=until{Some(until)}else{None}
 })?;
 Some((since,since.checked_add(MAX_VISUAL_WAIT)?))
}
#[derive(Default)]struct WaitStats{starts:u64,resumes:u64,active:u64,cancels:u64,timeouts:u64,longest:u128,began:Option<Instant>,last:String}
impl WaitStats{
 fn begin(&mut self,since:Instant){if self.began.is_none(){self.began=Some(since);self.starts=self.starts.saturating_add(1);self.last="等待画面确认".into()}}
 fn finish(&mut self,keep:Option<bool>,reason:&str){
  if let Some(since)=self.began.take(){
   self.longest=self.longest.max(since.elapsed().as_millis());
   match keep{Some(false)=>self.resumes=self.resumes.saturating_add(1),Some(true)=>self.active=self.active.saturating_add(1),None=>{self.cancels=self.cancels.saturating_add(1);if reason=="等待超限"{self.timeouts=self.timeouts.saturating_add(1)}}}
   self.last=reason.into()
  }
 }
 fn format(&self)->String{
  let live=self.began.map_or(0,|v|v.elapsed().as_millis());
  format!("短暂停发保留 {} 次 / 自动续连 {} / 转技能长按 {}\n最长 {}ms / 取消 {}（超限{}）· 最近：{}",self.starts,self.resumes,self.active,self.longest.max(live),self.cancels,self.timeouts,if self.last.is_empty(){"无"}else{&self.last})
 }
}
fn scheduler_delay(enabled:bool,deadline:Option<u64>,at:u64)->Duration{
 // Keep the normal safety poll, but wake earlier for an imminent edge.
 Duration::from_millis(if !enabled{50}else{deadline.map_or(8,|d|d.saturating_sub(at).clamp(1,8))})
}
fn run(shared:Arc<Shared>,desired:Arc<Mutex<Desired>>,st:Arc<Mutex<Status>>,rx:Receiver<Event>,ui:usize){
 let mut m=Mapper::default();let mut ledger=Ledger::default();let mut gesture=None::<u64>;let mut last_epoch=0;let mut old_gate=UNKNOWN;let mut watch:Option<Watch>=None;let mut wepoch=0;let mut prev_t=None;let mut next_event=None;
 let mut last_visual=String::new();let mut visual_generation=0u64;let mut prev_request=false;let mut cached:Option<Observation>=None;
 let mut integrity_cache:Option<(Target,Instant,Result<target::IntegrityPair,String>)>=None;
 let mut last_diag=Instant::now();let mut last_stat=Instant::now();let mut old_emergency=0;let mut stable=Status::default();let mut recheck=Recheck::default();let mut seen_rejected=0u64;let mut seen_moved=0u64;let mut aim_updates=0u64;let mut retries=0u64;let mut retry_allowed=None::<u64>;let mut seen_forwarded=0u64;
 let mut owner_binding:Option<VisualBinding>=None;let mut published_binding:Option<VisualBinding>=None;
 let mut soft_until:Option<Instant>=None;let mut waits=WaitStats::default();
 let mut last_interrupt=String::from("无"); let mut interruptions=0u64;
 // Support one bounded readiness pulse even when disabled. No GUI work here.
 loop{
  if shared.closed.load(SeqCst){break}
  let prior_gesture=gesture;
  let epoch=shared.epoch.load(SeqCst);
  let d=match desired.try_lock(){Ok(v)=>v.clone(),Err(_)=>{
   shared.publish(None,now());cancel(&mut m,&mut gesture,&mut ledger,&shared);owner_binding=None;published_binding=None;soft_until=None;waits.finish(None,"配置切换");
   thread::sleep(Duration::from_millis(5));continue
  }};
  let requested=shared.requested.load(SeqCst);
  let emergency=shared.emergency_count.load(SeqCst);
  if epoch!=last_epoch{cancel(&mut m,&mut gesture,&mut ledger,&shared);owner_binding=None;published_binding=None;waits.finish(None,if soft_until.is_some_and(|d|Instant::now()>=d){"等待超限"}else{"目标/配置/权限变化"});soft_until=None;m.set_enabled(requested);m.set_skill_paused(false,None,input::pulse_ms());last_epoch=epoch;old_gate=UNKNOWN;}
  m.cfg=Cfg{cps:d.cps,hold:d.hold};
  let t=d.target.filter(|_|requested&&shared.emergency_ready.load(SeqCst));
  let mut blocked=String::new();
  let mut level_text=String::new();
  let mut permission_ok=false;let mut client_geometry=None;
  let b=if let Some(t)=t {
   let refresh=integrity_cache.as_ref().map_or(true,|(id,stamp,r)|*id!=t||stamp.elapsed()>Duration::from_millis(if r.is_ok(){1500}else{250}));
   if refresh{integrity_cache=Some((t,Instant::now(),target::integrity_status(t).map_err(|e|e.to_string())));}
   let integrity=integrity_cache.as_ref().map(|(_,_,r)|r);
   match integrity{
    Some(Ok(p))=>{
     level_text=format!("工具 {} / 游戏 {}",rid_label(p.current),rid_label(p.target));
     if !p.permits_standard_input(){blocked=format!("{}；目标完整性级别更高，标准输入权限不相容",level_text);None}
     else{permission_ok=true;
     let aiming=gesture.is_some()||shared.held.load(SeqCst)!=0;
     let sample=if aiming{target::sample_aim(t)}else{target::sample(t)};
     match sample{
       Ok(q)=>{client_geometry=Some(([q.client.left,q.client.top,q.client.right,q.client.bottom],unsafe{GetDpiForWindow(t.0 as HWND)}));Some(Bounds{l:q.safe.left,t:q.safe.top,r:q.safe.right,b:q.safe.bottom})},
       Err(e)=>{blocked=e.to_string();None}
     }}
    }
    Some(Err(e))=>{blocked=e.clone();None}
    None=>{blocked="完整性级别尚未确认".into();None}
   }
  }else{if requested{blocked="当前前台未匹配已验证游戏客户端".into();}None};
  let valid=t.is_some()&&b.is_some();
  // Revalidate visual evidence only for real desired-target/config changes,
  // not a hook watchdog uninstall/reinstall of the same context.
  let diagnostic_only=d.diagnose&&!requested;
  // Diagnostic capture is explicit but has NO input authority. The same
  // independently verified foreground Target and Capture guards apply.
  let desired_watch=if diagnostic_only {d.target.filter(|t|verified_foreground(Some(*t)))}else if d.skill&&permission_ok{t}else{None};
  let reset_view=desired_watch!=prev_t||visual_generation!=d.generation||prev_request!=requested;
  if reset_view{cached=None;visual_generation=d.generation;prev_request=requested;}
  if desired_watch.is_some()&&watch.is_none(){match Watch::start(ui as HWND,VISION){Ok(w)=>watch=Some(w),Err(e)=>last_visual=format!("采集线程启动失败：{}\n尚未获得有效采样；真实输入放行",e)}}
  if let Some(w)=watch.as_ref(){wepoch=w.set_source(desired_watch,d.wgc,reset_view);if desired_watch.is_some(){if let Some(o)=w.observation(wepoch){cached=Some(o)}}if reset_view||desired_watch.is_some()&&last_diag.elapsed()>=Duration::from_millis(150){last_diag=Instant::now();if let Some(diag)=w.diagnostic(wepoch){last_visual=diag}}}
  prev_t=desired_watch;
  let observed_binding=binding(cached.as_ref(),wepoch,client_geometry);
  // The prior published Clear determines ownership, not an unobserved
  // newer frame. A hard-fault generation cannot revive an old held press.
  // Old events were admitted only under the prior coherent clear snapshot.
  // Collect without issuing actions until the NEW gate is verified.
  let mut pending=Vec::<Fx>::new();
  let mut first=None;let mut retry=false;
  let mut process_event=|event:Event|{
   match event{
    Event::Down{id,epoch:e,target:p,at} if e==epoch&&t==Some(p)&&valid&&(shared.held.load(SeqCst)==id||shared.released.load(SeqCst)==id)=>{
      if gesture.is_none(){
       // Hook admitted this pair while clear. An Active arriving just after is
       // applied below, before output. It may preserve exactly this gesture.
       m.set_enabled(true);m.set_skill_paused(false,Some(p),at);
       if m.down(Some(p),at){gesture=Some(id);first=Some(id);owner_binding=published_binding}else{m.forget_physical();shared.held.store(0,SeqCst)}
      }else{m.forget_physical();gesture=None;shared.held.store(0,SeqCst)}
    }
    Event::Up{id,epoch:e,target:p,..} if e==epoch&&gesture==Some(id)=>{
      let dest=if valid&&t==Some(p){Some(p)}else{None};let(_,f)=m.release(dest);if let Some(x)=f{pending.push(x)}gesture=None;owner_binding=None;soft_until=None;waits.finish(None,"物理松手");let _=shared.released.compare_exchange(id,0,SeqCst,SeqCst);
    }
    _=>{}
   }
  };
  if let Some(ev)=next_event.take(){process_event(ev)}
  for _ in 0..64{match rx.try_recv(){Ok(ev)=>process_event(ev),Err(_)=>break}}
  drop(process_event);
  let active_id=gesture;
  let rejected=shared.hook_rejected.load(SeqCst);let forwarded=shared.hook_forwarded.load(SeqCst);
  if forwarded!=seen_forwarded&&rejected==seen_rejected{recheck.succeeded();}
  seen_forwarded=forwarded;
  if rejected!=seen_rejected{
   // Retry only an explicitly refused edge, never a forwarded or late click.
   let moves=shared.moved_reject.load(SeqCst);
   let aim_only=moves.saturating_sub(seen_moved)==rejected.saturating_sub(seen_rejected)
     &&valid&&gesture.is_some_and(|id|shared.held.load(SeqCst)==id)
     &&owner_binding==observed_binding&&epoch==shared.epoch.load(SeqCst);
   retry=aim_only&&ledger.down&&old_gate==CLEAR&&rejected-seen_rejected==1
     &&retry_allowed.take()==gesture&&gesture==Some(shared.retry_owner.swap(0,SeqCst));
   seen_moved=moves;seen_rejected=rejected;
   if aim_only{unsafe{ledger.release(&shared);}}
   else if requested{ledger.last_block="自身末端钩子未放行迟到合成输入；取消旧手势，重新确认安全落点".into();recheck.reject(Instant::now());}
  }
  let recheck_ready=recheck.ready(valid,Instant::now());
  if recheck.failures>=3&&requested {shared.stop(true);ledger.last_block="连续多次实际输出许可失败；安全停用，避免反复吞键。".into();}
  let (mut mode,mut visual)=if diagnostic_only{
   let text=if desired_watch.is_some(){gate_decision(true,true,cached.as_ref(),UNKNOWN).1}else{"等待已验证游戏前台；切回后保留上次结果".into()};
   (UNKNOWN,format!("仅诊断 · {}",text))
  }else if valid{gate_decision(d.skill,true,cached.as_ref(),old_gate)}else{(UNKNOWN,if !d.skill{"技能视觉关闭 · 仅基础映射".into()}else if requested{"等待目标、权限和落点资格；真实输入放行".into()}else{"等待手动启用".into()})};
  let now_i=Instant::now();
  let permission_current=recheck_ready&&valid&&epoch==shared.epoch.load(SeqCst)&&shared.requested.load(SeqCst);
  if !permission_current||cached.as_ref().is_some_and(|o|o.scope.is_some()&&observed_binding.is_none()){mode=UNKNOWN}
  // A typed hard exit changes binding/authority even if subsequent frames
  // have already recovered. Never carry that older physical hold across it.
  let hard_binding_loss=owner_binding.is_some()&&owner_binding!=observed_binding;
  if hard_binding_loss&&gesture.is_some(){
   cancel(&mut m,&mut gesture,&mut ledger,&shared);owner_binding=None;soft_until=None;waits.finish(None,"真实视觉错误/几何变化");
   pending.retain(|a|matches!(a,Fx::Up));
  }
  let release_wait=gesture.is_some_and(|g|shared.held.load(SeqCst)!=g&&shared.released.load(SeqCst)==g);
  if gesture.is_some_and(|g|shared.held.load(SeqCst)!=g&&!release_wait){
    cancel(&mut m,&mut gesture,&mut ledger,&shared);owner_binding=None;soft_until=None;waits.finish(None,"物理已松手/新手势");pending.retain(|a|matches!(a,Fx::Up));
  }
  let held=gesture.is_some_and(|g|shared.held.load(SeqCst)==g)&&!release_wait;
  let ordinary=permission_current&&d.skill&&d.wgc&&held&&owner_binding.is_some()&&owner_binding==observed_binding&&rejected==seen_rejected;
  let window=if ordinary{wait_window(cached.as_ref(),now_i)}else{None};
  // During first fresh negative after a gap, even a former Active is still
  // waiting. Do not turn that one negative into a new lease or resume.
  let gap_pending=matched_wait(mode,cached.as_ref());
  if gap_pending {
   if let (Some((since,until)),Some(target))=(window,t){
    let until=soft_until.map_or(until,|old|old.min(until));
    if now_i<until{
     if let Some(f)=m.begin_visual_wait(Some(target),input::pulse_ms(),held){pending.push(f)}
     if m.visual_waiting(){soft_until=Some(until);waits.begin(since);mode=SOFT_WAIT;visual="等待画面确认 · 暂停原长按，双有效无技能帧后续连".into()}
    }
   }
  }
  if m.visual_waiting()&&mode!=SOFT_WAIT{
   let within=soft_until.is_some_and(|x|now_i<x);
   if ordinary&&within&&(mode==CLEAR||mode==ACTIVE)&&!gap_pending {
    if let Some(f)=m.resolve_visual_wait(t,input::pulse_ms(),held,mode==ACTIVE){pending.push(f)}
    waits.finish(Some(mode==ACTIVE),if mode==ACTIVE{"有效画面确认技能中"}else{"双有效无技能帧已恢复"});
    soft_until=None;
   }else{
    cancel(&mut m,&mut gesture,&mut ledger,&shared);owner_binding=None;
    waits.finish(None,if !within{"等待超限"}else{"真实视觉/目标/权限变化"});soft_until=None;
    pending.retain(|a|matches!(a,Fx::Up));
   }
  }
  if mode==UNKNOWN||!valid{
   shared.publish(None,now());published_binding=None;cancel(&mut m,&mut gesture,&mut ledger,&shared);owner_binding=None;waits.finish(None,if soft_until.is_some_and(|d|now_i>=d){"等待超限"}else{"视觉/权限不明确"});soft_until=None;m.set_skill_paused(true,None,input::pulse_ms());pending.retain(|a|matches!(a,Fx::Up));
  }else if let (Some(t),Some(b))=(t,b){
   // Transfer an outstanding pulse directly into the held state. If it
   // already ended, issue exactly one Down for this physical gesture.
   let skill_owner=if mode==ACTIVE&&held {gesture}else{None};
   if mode==ACTIVE{
    let _=m.set_skill_paused(true,Some(t),input::pulse_ms());
    pending.clear();
    if skill_owner.is_none(){unsafe{ledger.release(&shared);}}
    else if !ledger.down&&cached.as_ref().is_some_and(|o|o.evidence==Evidence::Positive){
     pending.push(Fx::Down(t));
    }
   }
   else if mode==SOFT_WAIT{pending.retain(|a|matches!(a,Fx::Up));}
   else if let Some(f)=m.set_skill_paused(false,Some(t),input::pulse_ms()){pending.push(f)}
   if mode==CLEAR&&old_gate==ACTIVE&&ledger.down{
    unsafe{ledger.release(&shared);}
    m.after_skill_up(input::pulse_ms());
   }
   let fresh=if d.skill&&mode!=SOFT_WAIT{cached.as_ref().and_then(|o|o.sampled.checked_add(MAX_FRESH))}else{None};
   let retain=if mode==SOFT_WAIT{soft_until}else if ordinary{fresh.and_then(|f|f.checked_add(MAX_VISUAL_WAIT))}else{None};
   let client=client_geometry.map_or(b,|([l,t,r,b],_)|Bounds{l,t,r,b});
   published_binding=if mode==CLEAR{observed_binding}else{None};
   shared.publish_timed(Some(Snapshot{client,epoch,target:t,bounds:b,gate:mode}),now(),fresh,retain);
   let mut retried=false;
   if mode!=SOFT_WAIT&&!release_wait {
    let at=input::pulse_ms();
    let edge=if mode==CLEAR&&held&&first==gesture{
     m.first_shot(t,at)
    }else if mode==CLEAR&&held&&retry{
     let f=m.retime_rejected(t,at);
     retried=f.is_some();
     if retried{retries=retries.saturating_add(1);}
     f.or_else(||m.tick(Some(t),at))
    }else{m.tick(Some(t),at)};
    if let Some(f)=edge{pending.push(f)}
   }else{unsafe{ledger.release(&shared);}}
   for f in pending{
    // A canceled long gesture may not emit a stale positive action.
    if matches!(f,Fx::Down(_))&&(gesture.is_none()||release_wait||gesture.is_some_and(|g|shared.held.load(SeqCst)!=g)){continue}
    retry_allowed=if !retried&&mode==CLEAR&&matches!(f,Fx::Down(_)){gesture}else{None};
    let mut ok=unsafe{ledger.deliver(f,&shared,epoch,t,client,skill_owner,gesture)};
    // Nothing was submitted if the old rectangle failed the point check.
    // Revalidate the latest location with the same client, DPI and expiry.
    if !ok&&matches!(f,Fx::Down(_))&&ledger.point_changed{
     if let Ok(q)=target::sample_aim(t){
      let geom=([q.client.left,q.client.top,q.client.right,q.client.bottom],unsafe{GetDpiForWindow(t.0 as HWND)});
      if Some(geom)==client_geometry&&gesture.is_some_and(|id|shared.held.load(SeqCst)==id)
        &&epoch==shared.epoch.load(SeqCst)&&shared.requested.load(SeqCst){
       let next=Bounds{l:q.safe.left,t:q.safe.top,r:q.safe.right,b:q.safe.bottom};
       shared.publish_timed(Some(Snapshot{client,epoch,target:t,bounds:next,gate:mode}),now(),fresh,retain);
       aim_updates=aim_updates.saturating_add(1);
       ok=unsafe{ledger.deliver(f,&shared,epoch,t,client,skill_owner,gesture)};
       if !ok&&ledger.point_changed{
        // Rapid motion outpaced both samples. Skip this edge only.
        ledger.last_block.clear();break
       }
      }
     }
    }
    if !ok{
     // Exact lease expiry can race the final point check. A retained old
     // gesture can enter the same safe no-output wait rather than be retired.
     if ledger.lease_wait&&ordinary&&gesture.is_some_and(|g|shared.held.load(SeqCst)==g){
      if let Some((since,until))=wait_window(cached.as_ref(),Instant::now()){
       if Instant::now()<until{
        let _=m.begin_visual_wait(Some(t),input::pulse_ms(),true);
        if m.visual_waiting(){soft_until=Some(until);waits.begin(since);mode=SOFT_WAIT;visual="等待画面确认 · 暂停原长按".into();published_binding=None;shared.publish_timed(Some(Snapshot{client,epoch,target:t,bounds:b,gate:SOFT_WAIT}),now(),None,Some(until));unsafe{ledger.release(&shared);}break}
       }
      }
     }
     shared.publish(None,now());published_binding=None;recheck.reject(Instant::now());cancel(&mut m,&mut gesture,&mut ledger,&shared);owner_binding=None;soft_until=None;waits.finish(None,"最终输出许可失效");
     if recheck.failures>=3{shared.stop(true);ledger.last_block="连续多次实际输出许可失败，安全停用；避免反复吞键。".into();}
     break
    }
   }
  }
  if let Some(id)=active_id.or(prior_gesture){
   if gesture.is_none()&&shared.native_end.load(SeqCst)!=id&&requested&&d.skill&&d.target.is_some()&&
      (active_id.is_some()||!valid||hard_binding_loss||!recheck_ready) {
    interruptions=interruptions.saturating_add(1);
    last_interrupt=if !blocked.is_empty(){blocked.clone()}
     else if !recheck_ready||!ledger.last_block.is_empty(){ledger.last_block.clone()}
     else if hard_binding_loss{cached.as_ref().map(|o|o.detail.clone()).filter(|x|!x.is_empty()).unwrap_or_else(||"采集会话或窗口尺寸变化".into())}
     else if shared.duplicate.load(SeqCst)==id{"收到第二次物理按下，原手势已结束".into()}
     else if !held||shared.released.load(SeqCst)==id{"输入授权或手势编号变化".into()}
     else{visual.clone()};
   }
  }
  old_gate=mode;
  let stopped=shared.fault.load(SeqCst);
  let key_emergency=emergency!=old_emergency;if key_emergency{old_emergency=emergency}
  let hook=if stopped{"输入队列/系统异常 · 已停用"}else if diagnostic_only{"仅视觉诊断 · 输入始终放行"}else if !requested{"映射停用 · 真实输入放行"}else if !shared.emergency_ready.load(SeqCst){"紧急键不可用 · 真实输入放行"}else if !valid{"目标/权限/落点未通过 · 物理输入放行"}else if !recheck_ready{"输出落点/授权变动 · 重新确认，物理输入放行"}else if mode==UNKNOWN{"画面/状态未确认 · 输入放行"}else if mode==ACTIVE{"技能期间 · 原长按保持，新按键放行"}else if mode==SOFT_WAIT{"等待画面确认 · 原长按暂停，等待新帧"}else if !shared.hook_ready.load(SeqCst){"等待安全钩子就绪 · 输入放行"}else{"映射就绪 · 可转换前台左键"};
  let detail=if ledger.release_failed{"系统拒绝合成释放，已停用；请正常点击松开并检查游戏。".into()}else if stopped{if !ledger.last_block.is_empty(){ledger.last_block.clone()}else{"输入保护触发，已停止映射。请重新启动工具前检查游戏。".into()}}else if key_emergency{"已紧急停用，正常输入放行。".into()}else if !blocked.is_empty(){blocked.clone()}else if !ledger.last_block.is_empty(){ledger.last_block.clone()}else if !level_text.is_empty(){format!("{}；就绪后松开左键，再重新长按。",level_text)}else{String::new()};
  if stable.hook!=hook||stable.detail!=detail||last_stat.elapsed()>=Duration::from_millis(300){
   let counters=[shared.physical_down.load(SeqCst),shared.physical_captured.load(SeqCst),shared.send_requested.load(SeqCst),shared.send_queued.load(SeqCst),shared.hook_forwarded.load(SeqCst),shared.hook_rejected.load(SeqCst)];
   let gap=shared.interval.load(SeqCst);let gap_ms=if gap==0{"暂无".into()}else{format!("{} ms",gap-1)};
   let delay=shared.first_delay.load(SeqCst);let first_ms=if delay==0{"暂无".into()}else{format!("{} ms",delay-1)};
   stable=Status{metrics:Metrics{fault:watch.as_ref().and_then(|w|w.failure()).or_else(||stable.metrics.fault.clone()),vision:if desired_watch.is_some(){watch.as_ref().and_then(|w|w.counts(wepoch))}else{None},hold:[interruptions,seen_moved,retries,waits.starts,waits.resumes,waits.active,waits.cancels],timing:[delay.saturating_sub(1) as u64,gap.saturating_sub(1) as u64,waits.longest.min(u64::MAX as u128) as u64],input:counters,gate:mode},hook:hook.into(),visual,last_visual:format!("中断 {} 次 · 最近 {}\n移动首按接管 {} / 放行 {} · 移动发射放行 {}\n移动重新定位 {} 次 / 落点变化拦截 {} 次 / 重试 {} 次\n最近首击放行耗时 {}（工具内）· 最近同次长按发射间隔 {gap_ms}\n{}\n{}",interruptions,last_interrupt,shared.aim_taken.load(SeqCst),shared.aim_pass.load(SeqCst),shared.aim_sent.load(SeqCst),aim_updates,seen_moved,retries,first_ms,waits.format(),last_visual),detail,counters};status_update(&st,stable.clone(),ui);last_stat=Instant::now();
  }
  let sleep=scheduler_delay(requested,m.deadline(),input::pulse_ms());
  match rx.recv_timeout(sleep){Ok(e)=>next_event=Some(e),Err(RecvTimeoutError::Timeout)=>{},Err(RecvTimeoutError::Disconnected)=>break}
 }
 shared.publish(None,now());shared.held.store(0,SeqCst);if let Some(w)=watch{w.shutdown();}
 unsafe{ledger.release(&shared);}shared.worker_stopped.store(true,SeqCst);
}

#[cfg(test)]mod gate_decision_tests{
 use super::*;
 fn obs(e:Evidence,paused:bool)->Observation{Observation{paused,evidence:e,sampled:Instant::now(),cost_ms:1,detail:String::new(),scope:None,authority:1,wait_since:None}}
 #[test]fn basic_mapping_does_not_depend_on_capture_or_visual_gate(){
  assert_eq!(gate_decision(false,true,None,UNKNOWN).0,CLEAR);
  assert_eq!(gate_decision(false,true,Some(&obs(Evidence::Unknown,true)),ACTIVE).0,CLEAR);
  assert_eq!(gate_decision(false,false,None,CLEAR).0,UNKNOWN);
 }
 #[test]fn active_waits_for_two_clear_and_unknown_never_allows(){
  assert_eq!(gate_decision(true,true,Some(&obs(Evidence::Positive,true)),CLEAR).0,ACTIVE);
  assert_eq!(gate_decision(true,true,Some(&obs(Evidence::Negative,true)),ACTIVE).0,ACTIVE);
  assert_eq!(gate_decision(true,true,Some(&obs(Evidence::Negative,false)),ACTIVE).0,CLEAR);
  assert_eq!(gate_decision(true,true,Some(&obs(Evidence::Unknown,true)),ACTIVE).0,UNKNOWN);
 }
 #[test]fn cached_sample_only_while_fresh(){
  let mut old=obs(Evidence::Negative,false);old.sampled=Instant::now()-MAX_FRESH-Duration::from_millis(1);
  assert_eq!(gate_decision(true,true,Some(&old),CLEAR).0,UNKNOWN);
  assert_eq!(gate_decision(true,true,Some(&obs(Evidence::Negative,false)),UNKNOWN).0,CLEAR);
  assert_eq!(gate_decision(true,true,None,CLEAR).0,UNKNOWN);
 }
}

#[cfg(test)]mod recheck_tests{
 use super::*;
 #[test]fn failed_output_cannot_publish_ready_next_slice(){
  let mut r=Recheck::default();let t=Instant::now();r.reject(t);
  assert!(!r.ready(true,t+Duration::from_millis(8)));
  assert!(!r.ready(true,t+Duration::from_millis(56)));
  assert!(!r.ready(false,t+Duration::from_millis(100)));
  assert!(!r.ready(true,t+Duration::from_millis(110)));
  assert!(r.ready(true,t+Duration::from_millis(160)));
 }
 #[test]fn repeated_failures_are_counted_until_success(){
  let mut r=Recheck::default();r.reject(Instant::now());r.reject(Instant::now());r.reject(Instant::now());assert_eq!(r.failures,3);r.succeeded();assert_eq!(r.failures,0);
 }
}

#[cfg(test)]
mod cadence_tests {
 use super::*;
 #[test]
 fn scheduler_hits_deadlines_without_extra_clicks() {
    let t=Some(Target(1,2));
    for cps in 2..=16 {
        let mut m=Mapper::default();
        m.cfg=Cfg{cps,hold:220};
        m.set_enabled(true);
        assert!(m.down(t,0));
        let mut at=0;
        let mut count=0;
        let period=1000u64.div_ceil(cps as u64);
        while count<100 {
            match m.tick(t,at) {
                Some(Fx::Down(_))=>{assert_eq!(at,220+period*count);count+=1;}
                Some(Fx::Up)|None=>{},
                _=>panic!("unexpected tap")
            }
            at+=scheduler_delay(true,m.deadline(),at).as_millis() as u64;
        }
        assert_eq!(m.release(t),(true,Some(Fx::Up)));
        assert_eq!(m.tick(t,at+500),None);
    }
 }
}

#[derive(Clone,Default,PartialEq,Eq)]pub struct Metrics{pub fault:Option<crate::vision::FailureRecord>,pub vision:Option<[u64;8]>,pub input:[u64;6],pub hold:[u64;7],pub timing:[u64;3],pub gate:u8}
pub fn metrics()->Option<Metrics>{E.with(|e|{let f=e.borrow();let rt=f.rt.as_ref()?;let st=rt.status.try_lock().ok()?;Some(st.metrics.clone())})}
pub fn worker_ready()->bool{E.with(|e|e.borrow().rt.as_ref().is_some_and(|r|r.shared.heartbeat.load(SeqCst)!=0))}
