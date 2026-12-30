//! Dedicated Windows low-level hook message pump; never performs SendInput,
//! disk/PE work, visual capture, UI updates, or explicit waits in callback.
//! Strict mapping owns only a valid fresh pair. Any uncertainty is fail-open.
use crate::model::Target;
use std::{cell::RefCell,ptr::null_mut,sync::{Arc,mpsc::{SyncSender,Receiver},atomic::{AtomicBool,AtomicU8,AtomicU32,AtomicU64,AtomicUsize,AtomicI32,Ordering::SeqCst}},thread,time::Instant};
use windows_sys::Win32::{Foundation::*,System::{LibraryLoader::GetModuleHandleW,SystemInformation::GetTickCount64,Threading::{GetCurrentProcessId,GetCurrentThreadId}},UI::{Input::KeyboardAndMouse::*,WindowsAndMessaging::*}};
pub const CLEAR:u8=1;pub const ACTIVE:u8=2;pub const SOFT_WAIT:u8=3;pub const UNKNOWN:u8=0;
const HEALTH_MS:u64=120;
// QPC-backed monotonic deadline independent of coarse Windows tick count. The
// base is initialized by the publisher before any hook can read a snapshot.
static CLOCK:std::sync::OnceLock<Instant>=std::sync::OnceLock::new();
fn stamp(t:Instant)->u64{
 let base=*CLOCK.get_or_init(Instant::now);
 t.saturating_duration_since(base).as_nanos().min(u128::from(u64::MAX-1)) as u64+1
}
// The mapper and the physical event use one high-resolution monotonic origin.
pub fn pulse_ms()->u64{ stamp(Instant::now()) / 1_000_000 }
const WAKE:u32=WM_APP+75;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub struct Bounds{pub l:i32,pub t:i32,pub r:i32,pub b:i32}
impl Bounds{pub fn contains(self,p:POINT)->bool{p.x>=self.l&&p.x<self.r&&p.y>=self.t&&p.y<self.b}}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]pub struct Snapshot{pub epoch:u64,pub target:Target,pub bounds:Bounds,pub client:Bounds,pub gate:u8}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Event{Down{id:u64,epoch:u64,target:Target,at:u64},Up{id:u64,epoch:u64,target:Target,at:u64},Wake}
pub struct Shared{
 pub requested:AtomicBool,pub closed:AtomicBool,pub emergency_ready:AtomicBool,pub hook_ready:AtomicBool,
 pub hook_tid:AtomicU32,pub heartbeat:AtomicU64,pub epoch:AtomicU64,pub held:AtomicU64,pub released:AtomicU64,gesture_seq:AtomicU64,
 // In-memory session totals only, no input coordinates or game data retained.
 pub aim_taken:AtomicU64,pub aim_pass:AtomicU64,pub aim_sent:AtomicU64,pub native_end:AtomicU64,pub duplicate:AtomicU64,pub moved_reject:AtomicU64,pub shot_owner:AtomicU64,pub retry_owner:AtomicU64,pub first_stamp:AtomicU64,pub first_delay:AtomicU64,pub interval:AtomicU64,pub last_edge:AtomicU64,pub edge_owner:AtomicU64,pub physical_down:AtomicU64,pub physical_captured:AtomicU64,pub send_requested:AtomicU64,pub send_queued:AtomicU64,pub hook_forwarded:AtomicU64,pub hook_rejected:AtomicU64,
 pub fault:AtomicBool,pub emergency_count:AtomicU64,pub worker_stopped:AtomicBool,pub permit_epoch:AtomicU64,pub skill_owner:AtomicU64,pub injection_guard_until:AtomicU64,
 fresh_until:AtomicU64,hold_until:AtomicU64,
 // single publisher: output worker. Sequence counter guards coherent address/rectangle.
 seq:AtomicU64, snap_epoch:AtomicU64,hwnd:AtomicUsize,pid:AtomicU32,gate:AtomicU8,
 client:[AtomicI32;4],l:AtomicI32,t:AtomicI32,r:AtomicI32,b:AtomicI32,
}
impl Shared{
 pub fn new()->Self{Self{requested:false.into(),closed:false.into(),emergency_ready:false.into(),hook_ready:false.into(),hook_tid:0.into(),heartbeat:0.into(),epoch:1.into(),held:0.into(),released:0.into(),gesture_seq:1.into(),aim_taken:0.into(),aim_pass:0.into(),aim_sent:0.into(),native_end:0.into(),duplicate:0.into(),moved_reject:0.into(),shot_owner:0.into(),retry_owner:0.into(),first_stamp:0.into(),first_delay:0.into(),interval:0.into(),last_edge:0.into(),edge_owner:0.into(),physical_down:0.into(),physical_captured:0.into(),send_requested:0.into(),send_queued:0.into(),hook_forwarded:0.into(),hook_rejected:0.into(),fault:false.into(),emergency_count:0.into(),worker_stopped:false.into(),permit_epoch:0.into(),skill_owner:0.into(),injection_guard_until:0.into(),fresh_until:0.into(),hold_until:0.into(),seq:0.into(),snap_epoch:0.into(),hwnd:0.into(),pid:0.into(),gate:UNKNOWN.into(),client:Default::default(),l:0.into(),t:0.into(),r:0.into(),b:0.into()}}
 pub fn invalidate(&self)->u64{self.held.store(0,SeqCst);self.released.store(0,SeqCst);self.skill_owner.store(0,SeqCst);self.permit_epoch.store(0,SeqCst);self.epoch.fetch_add(1,SeqCst).wrapping_add(1)}
 pub fn stop(&self,failed:bool){
  self.requested.store(false,SeqCst);if failed{self.fault.store(true,SeqCst)}self.invalidate();self.poke();
 }
 pub fn poke(&self){let tid=self.hook_tid.load(SeqCst);if tid!=0{unsafe{PostThreadMessageW(tid,WAKE,0,0);}}}
 pub fn publish(&self,value:Option<Snapshot>,now:u64){self.publish_timed(value,now,None,None)}
 /// A timed visual lease is not the heartbeat. Age expiration can only keep
 /// the matching physical UP route, never synthetic or fresh physical DOWN.
 pub fn publish_timed(&self,value:Option<Snapshot>,now:u64,fresh:Option<Instant>,hold:Option<Instant>){
  let _=stamp(Instant::now());
  self.seq.fetch_add(1,SeqCst);
  self.fresh_until.store(fresh.map_or(0,stamp),SeqCst);
  self.hold_until.store(hold.map_or(0,stamp),SeqCst);
  if let Some(q)=value{
   for (a,v) in self.client.iter().zip([q.client.l,q.client.t,q.client.r,q.client.b]){a.store(v,SeqCst)}
   self.snap_epoch.store(q.epoch,SeqCst);self.hwnd.store(q.target.0,SeqCst);self.pid.store(q.target.1,SeqCst);self.l.store(q.bounds.l,SeqCst);self.t.store(q.bounds.t,SeqCst);self.r.store(q.bounds.r,SeqCst);self.b.store(q.bounds.b,SeqCst);self.gate.store(q.gate,SeqCst);}
  else{self.gate.store(UNKNOWN,SeqCst);self.hwnd.store(0,SeqCst);self.pid.store(0,SeqCst)}
  self.heartbeat.store(now,SeqCst);self.seq.fetch_add(1,SeqCst);
 }
 fn published(&self,now:u64,need_hook:bool)->Option<Snapshot>{
  // One bounded read, never spin or wait on a writer.
  if !self.requested.load(SeqCst)||!self.emergency_ready.load(SeqCst)||(need_hook&&!self.hook_ready.load(SeqCst))||self.closed.load(SeqCst){return None}
  let n=self.seq.load(SeqCst);if n&1!=0{return None}
  let [l,t,r,b]=self.client.each_ref().map(|v|v.load(SeqCst));
  let mut q=Snapshot{client:Bounds{l,t,r,b},epoch:self.snap_epoch.load(SeqCst),target:Target(self.hwnd.load(SeqCst),self.pid.load(SeqCst)),bounds:Bounds{l:self.l.load(SeqCst),t:self.t.load(SeqCst),r:self.r.load(SeqCst),b:self.b.load(SeqCst)},gate:self.gate.load(SeqCst)};
  let b=self.heartbeat.load(SeqCst);
  let expiry=self.fresh_until.load(SeqCst);let keep=self.hold_until.load(SeqCst);
  if self.seq.load(SeqCst)!=n||q.epoch!=self.epoch.load(SeqCst)||b==0||now.saturating_sub(b)>HEALTH_MS||q.target.0==0||q.target.1==0||!(q.gate==CLEAR||q.gate==ACTIVE||q.gate==SOFT_WAIT){return None}
  let precise=stamp(Instant::now());
  if q.gate==SOFT_WAIT||(expiry!=0&&precise>=expiry){
    if keep==0||precise>=keep||self.held.load(SeqCst)==0{return None}
    q.gate=SOFT_WAIT;
  }
  Some(q)
 }
 pub fn snapshot(&self,now:u64)->Option<Snapshot>{self.published(now,true)}
 pub fn wants_hook(&self,now:u64)->Option<Snapshot>{
  self.published(now,false).or_else(||self.published(now,false)).filter(|s|s.gate==CLEAR||((s.gate==ACTIVE||s.gate==SOFT_WAIT)&&self.held.load(SeqCst)!=0))
 }
}
#[derive(Copy,Clone,Debug,PartialEq,Eq)]enum Latch{Idle,Pass,Owned{id:u64,epoch:u64,target:Target}}
#[derive(Debug)]pub struct Route{latch:Latch}
impl Route{
 pub fn new(already_down:bool)->Self{Self{latch:if already_down{Latch::Pass}else{Latch::Idle}}}
 /// Pure, bounded physical pair decision; queue acceptance is required BEFORE
 /// swallowing any fresh down. New duplicate Down after lost release fails open.
 pub fn physical(&mut self,down:bool,q:Option<Snapshot>,now:u64,shared:&Shared,mut send:impl FnMut(Event)->bool)->bool{
  if down{
   if self.latch!=Latch::Idle{
    if let Latch::Owned{id,..}=self.latch{shared.duplicate.store(id,SeqCst);}
    shared.held.store(0,SeqCst);self.latch=Latch::Pass;return false
   }
   let Some(s)=q.filter(|v|v.gate==CLEAR) else{self.latch=Latch::Pass;return false};
   let mut id=shared.gesture_seq.fetch_add(1,SeqCst);if id==0{id=shared.gesture_seq.fetch_add(1,SeqCst).max(1);}
   shared.first_stamp.store(now.saturating_add(1),SeqCst);
   shared.held.store(id,SeqCst);
   let accepted=send(Event::Down{id,epoch:s.epoch,target:s.target,at:now});
   if accepted{
    // Queue acceptance can race a simultaneous emergency/context change.
    // Mark the already queued event canceled before forwarding the real Down.
    if shared.requested.load(SeqCst)&&shared.epoch.load(SeqCst)==s.epoch&&shared.held.load(SeqCst)==id {
     self.latch=Latch::Owned{id,epoch:s.epoch,target:s.target};return true
    }
    shared.held.store(0,SeqCst);self.latch=Latch::Pass;return false
   }
   shared.held.store(0,SeqCst);self.latch=Latch::Pass;shared.stop(true);false
  }else{
   let prev=std::mem::replace(&mut self.latch,Latch::Idle);
   if let Latch::Owned{id,epoch,target}=prev{
    let was=shared.held.load(SeqCst);
    let valid=was==id&&q.is_some_and(|s|s.epoch==epoch&&s.target==target);
    if valid{
     shared.released.store(id,SeqCst);
     let _=shared.held.compare_exchange(id,0,SeqCst,SeqCst);
     if send(Event::Up{id,epoch,target,at:now}){return true}
     shared.released.store(0,SeqCst);shared.stop(true);
    }else{if was==id{shared.native_end.store(id,SeqCst);}shared.held.store(0,SeqCst);shared.released.store(0,SeqCst);}
   }
   false
  }
 }
}
// Keep the tag representable as a positive 32-bit extra-info value.
pub fn marker()->usize{0x4C00_0000usize|(unsafe{GetCurrentProcessId()as usize}&0x00FF_FFFF)}
struct Hooks{shared:Arc<Shared>,tx:SyncSender<Event>,route:Route,own_rejected:bool,own_down:bool}
thread_local!{static C:RefCell<Option<Hooks>>=RefCell::new(None);}
fn authorized_down(s:&Shared,q:Snapshot)->bool{
 let owner=s.skill_owner.load(SeqCst);
 q.epoch==s.permit_epoch.load(SeqCst)&&
 ((q.gate==CLEAR&&owner==0)||(q.gate==ACTIVE&&owner!=0&&s.held.load(SeqCst)==owner))
}
fn is_left(w:usize)->bool{w==WM_LBUTTONDOWN as usize||w==WM_LBUTTONUP as usize}
unsafe fn target_context(s:&Shared,now:u64)->Option<Snapshot>{
 let q=s.snapshot(now).or_else(||s.snapshot(GetTickCount64()))?;
 let h=GetForegroundWindow();if h.is_null()||h as usize!=q.target.0{return None}
 // Snapshot and foreground identity precede any exact event-point check.
 let mut pid=0;if GetWindowThreadProcessId(h,&mut pid)==0||pid!=q.target.1{return None}
 Some(q)
}
// A press can already be moving before the first event. Only use the event
// coordinates, never GetCursorPos (which may describe a later mouse sample).
// The client rectangle is a rejection bound, never sufficient for approval.
fn event_snapshot(front:Option<Snapshot>,p:POINT,verify:impl FnOnce(Snapshot,POINT)->Option<Snapshot>)->Option<Snapshot>{
 let q=front?;
 if !q.client.contains(p){return None}
 if q.bounds.contains(p){return Some(q)}
 let current=verify(q,p)?;
 (current.target==q.target&&current.epoch==q.epoch&&current.client==q.client&&current.gate==q.gate).then_some(current)
}
unsafe fn live_event_hit(s:&Shared,q:Snapshot,p:POINT)->Option<Snapshot>{
 use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
 let h=q.target.0 as HWND;
 let hit=WindowFromPoint(p);
 if hit.is_null()||(hit!=h&&IsChild(h,hit)==0){return None}
 let mut pid=0;
 if GetWindowThreadProcessId(hit,&mut pid)==0||pid!=q.target.1{return None}
 let mut rect=RECT::default();let mut origin=POINT::default();
 if GetClientRect(h,&mut rect)==0||ClientToScreen(h,&mut origin)==0||
    origin.x!=q.client.l||origin.y!=q.client.t||
    origin.x.checked_add(rect.right)!=Some(q.client.r)||
    origin.y.checked_add(rect.bottom)!=Some(q.client.b){return None}
 target_context(s,GetTickCount64())
}
unsafe extern "system" fn callback(code:i32,w:usize,l:isize)->isize{
 // Movement, wheel, other buttons, and unrelated events never enter state.
 if code<0||!is_left(w)||l==0{return CallNextHookEx(null_mut(),code,w,l)}
 let d=&*(l as *const MSLLHOOKSTRUCT);let down=w==WM_LBUTTONDOWN as usize;
 let injected=d.flags & (LLMHF_INJECTED|LLMHF_LOWER_IL_INJECTED)!=0;
 if injected&&d.dwExtraInfo!=marker(){return CallNextHookEx(null_mut(),code,w,l)}
 let eat=C.with(|cell|{let Ok(mut entry)=cell.try_borrow_mut()else{return false};let Some(c)=entry.as_mut()else{return false};
  let now=GetTickCount64();let front=target_context(&c.shared,now);
  let moved=front.is_some_and(|v|!v.bounds.contains(d.pt));
  let q=if injected&&!down{None}else{event_snapshot(front,d.pt,|v,p|live_event_hit(&c.shared,v,p))};
  if injected{
   // For this program's own standard input only: late wrong-destination
   // Down is dropped, matching Up balances only an admitted Down.
   if down{
    let owner=c.shared.shot_owner.load(SeqCst);
    let same=owner==0||owner==c.shared.held.load(SeqCst);
    let ok=same&&q.is_some_and(|v|authorized_down(&c.shared,v));
    if ok{
     if moved{c.shared.aim_sent.fetch_add(1,SeqCst);}
     let start=c.shared.first_stamp.swap(0,SeqCst);
     let stamp=pulse_ms();
     if start>0&&owner!=0{c.shared.first_delay.store(stamp.saturating_sub(start-1)+1,SeqCst);}
     let ordinary=owner!=0&&c.shared.skill_owner.load(SeqCst)==0;
     let previous=c.shared.edge_owner.swap(if ordinary{owner}else{0},SeqCst);
     let prev=c.shared.last_edge.swap(stamp,SeqCst);
     if ordinary&&previous==owner{c.shared.interval.store(stamp.saturating_sub(prev)+1,SeqCst);}
     c.own_down=true;c.own_rejected=false;c.shared.hook_forwarded.fetch_add(1,SeqCst);return false}
    if front.is_some_and(|v|!v.bounds.contains(d.pt)&&authorized_down(&c.shared,v))&&c.shared.held.load(SeqCst)!=0{
     c.shared.retry_owner.store(if same{owner}else{0},SeqCst);
     c.shared.moved_reject.fetch_add(1,SeqCst);
    }
    c.own_rejected=true;c.shared.hook_rejected.fetch_add(1,SeqCst);let _=c.tx.try_send(Event::Wake);return true
   }
   if c.own_down{c.own_down=false;c.own_rejected=false;return false}
   return std::mem::take(&mut c.own_rejected)
  }
  if down{c.shared.physical_down.fetch_add(1,SeqCst);}
  let intercepted=c.route.physical(down,q,pulse_ms(),&c.shared,|e|c.tx.try_send(e).is_ok());
  if down&&moved{
   let n=if intercepted{&c.shared.aim_taken}else{&c.shared.aim_pass};
   n.fetch_add(1,SeqCst);
  }
  if intercepted&&down{c.shared.physical_captured.fetch_add(1,SeqCst);}
  intercepted
 });
 if eat{1}else{CallNextHookEx(null_mut(),code,w,l)}
}
/// Creates the dedicated hook pump. Emergency hotkey belongs to this thread,
/// not to the GUI. Callback has no call to SendInput, no IO, no blocking lock.
pub fn start(shared:Arc<Shared>,tx:SyncSender<Event>,ui:usize,refresh:u32)->Result<Receiver<bool>,String>{
 let (ready,ack)=std::sync::mpsc::sync_channel(1);
 thread::Builder::new().name("mouse-hook-pump".into()).spawn(move||unsafe{
  let mut msg:MSG=std::mem::zeroed();PeekMessageW(&mut msg,null_mut(),0,0,PM_NOREMOVE);
  shared.hook_tid.store(GetCurrentThreadId(),SeqCst);
  let emergency=RegisterHotKey(null_mut(),2,MOD_CONTROL|MOD_ALT|MOD_NOREPEAT,VK_F11 as u32)!=0;
  shared.emergency_ready.store(emergency,SeqCst);let _=ready.try_send(emergency);
  C.with(|c|*c.borrow_mut()=Some(Hooks{shared:shared.clone(),tx:tx.clone(),route:Route::new(false),own_rejected:false,own_down:false}));
  let mut h:HHOOK=null_mut();let mut watchdog=0usize;
  loop{
   // Close disables physical authority first. A short, transparent drain
   // of any explicitly sent input may finish, then the hook is removed.
   if shared.closed.load(SeqCst)&&(h.is_null()||shared.injection_guard_until.load(SeqCst)<=GetTickCount64()){break}
   let n=GetMessageW(&mut msg,null_mut(),0,0);if n<=0{break}
   if msg.message==WM_HOTKEY&&msg.wParam==2{
    shared.stop(false);shared.emergency_count.fetch_add(1,SeqCst);let _=tx.try_send(Event::Wake);
   }
   let enabled=shared.requested.load(SeqCst)&&emergency;
   // If SendInput was already submitted, transparently drain briefly to
   // reject a late own Down after stop. Never keep physical interception
   // during this grace period (snapshot requires requested/current epoch).
   let deadline=shared.injection_guard_until.load(SeqCst);
   let drain=!h.is_null()&&deadline>GetTickCount64();
   if (enabled||drain)&&watchdog==0{
    watchdog=SetTimer(null_mut(),0,25,None);
    if watchdog==0{shared.stop(true);}
   }else if !enabled&&!drain&&watchdog!=0{KillTimer(null_mut(),watchdog);watchdog=0;}
   let want=watchdog!=0&&(drain||shared.wants_hook(GetTickCount64()).is_some_and(|q|{
    let fg=GetForegroundWindow();let mut pid=0;
    !fg.is_null()&&fg as usize==q.target.0&&GetWindowThreadProcessId(fg,&mut pid)!=0&&pid==q.target.1
   }));
   if want&&h.is_null(){
    // On installation, never capture the middle of a physical hold.
    let held=GetAsyncKeyState(VK_LBUTTON as i32)<0;
    C.with(|c|{if let Some(v)=c.borrow_mut().as_mut(){v.route=Route::new(held);v.own_rejected=false;v.own_down=false}});
    h=SetWindowsHookExW(WH_MOUSE_LL,Some(callback),GetModuleHandleW(std::ptr::null()),0);
    if h.is_null(){shared.stop(true);}
    shared.hook_ready.store(!h.is_null(),SeqCst);
    let _=tx.try_send(Event::Wake);PostMessageW(ui as HWND,refresh,0,0);
   }else if !want&&!h.is_null(){
    shared.hook_ready.store(false,SeqCst);shared.invalidate();UnhookWindowsHookEx(h);h=null_mut();
    C.with(|c|{if let Some(v)=c.borrow_mut().as_mut(){v.route=Route::new(false)}});
    let _=tx.try_send(Event::Wake);PostMessageW(ui as HWND,refresh,0,0);
   }
  }
  shared.hook_ready.store(false,SeqCst);if !h.is_null(){UnhookWindowsHookEx(h);}if watchdog!=0{KillTimer(null_mut(),watchdog);}
  if emergency{UnregisterHotKey(null_mut(),2);}shared.emergency_ready.store(false,SeqCst);shared.hook_tid.store(0,SeqCst);shared.held.store(0,SeqCst);
 }).map_err(|e|format!("无法创建独立输入线程：{}",e))?;
 Ok(ack)
}
#[cfg(test)]mod tests{
 use super::*;
 fn enabled()->Shared{let s=Shared::new();s.requested.store(true,SeqCst);s}
 fn ctx(mode:u8)->Snapshot{Snapshot{client:Bounds{l:0,t:0,r:1600,b:900},epoch:1,target:Target(1,2),bounds:Bounds{l:0,t:0,r:300,b:300},gate:mode}}
 #[test]fn unrelated_native_messages_are_not_left(){for m in [WM_MOUSEMOVE,WM_MOUSEWHEEL,WM_MOUSEHWHEEL,WM_RBUTTONDOWN,WM_RBUTTONUP,WM_MBUTTONDOWN,WM_MBUTTONUP,WM_XBUTTONDOWN,WM_XBUTTONUP]{assert!(!is_left(m as usize))}}
 #[test]fn no_queue_no_swallow(){let s=enabled();let mut r=Route::new(false);assert!(!r.physical(true,Some(ctx(CLEAR)),1,&s,|_|false));assert!(!r.physical(false,Some(ctx(CLEAR)),2,&s,|_|panic!()));assert!(s.fault.load(SeqCst));assert_eq!(s.held.load(SeqCst),0)}
 #[test]fn paused_new_gesture_native_until_release(){let s=enabled();for g in [None,Some(ctx(ACTIVE))]{let mut r=Route::new(false);assert!(!r.physical(true,g,1,&s,|_|panic!()));assert!(!r.physical(false,Some(ctx(CLEAR)),2,&s,|_|panic!()));}}
 #[test]fn clear_pair_captured_and_active_up_balanced(){let s=enabled();let mut r=Route::new(false);let mut v=vec![];assert!(r.physical(true,Some(ctx(CLEAR)),1,&s,|x|{v.push(x);true}));assert!(r.physical(false,Some(ctx(ACTIVE)),2,&s,|x|{v.push(x);true}));assert_eq!(v.len(),2);assert_eq!(s.held.load(SeqCst),0);}
 #[test]fn old_missing_release_never_eats_new_outside_click(){let s=enabled();let mut r=Route::new(false);assert!(r.physical(true,Some(ctx(CLEAR)),1,&s,|_|true));s.invalidate();assert!(!r.physical(true,None,2,&s,|_|panic!()));assert!(!r.physical(false,None,3,&s,|_|panic!()));}
 #[test]fn invalid_legacy_release_passes_and_drops_owner(){let s=enabled();let mut r=Route::new(false);assert!(r.physical(true,Some(ctx(CLEAR)),1,&s,|_|true));s.invalidate();assert!(!r.physical(false,None,2,&s,|_|panic!()));assert_eq!(s.held.load(SeqCst),0);}
 #[test]fn preexisting_hold_never_recaptured(){let s=enabled();let mut r=Route::new(true);assert!(!r.physical(false,Some(ctx(CLEAR)),2,&s,|_|panic!()));assert!(r.physical(true,Some(ctx(CLEAR)),3,&s,|_|true));}
 #[test]fn wait_route_only_tracks_previous_ownership(){
  let s=enabled();let mut r=Route::new(false);let mut seen=vec![];
  let mut send=|x|{seen.push(x);true};
  assert!(r.physical(true,Some(ctx(CLEAR)),1,&s,&mut send));
  assert!(r.physical(false,Some(ctx(SOFT_WAIT)),2,&s,&mut send));
  assert!(!r.physical(true,Some(ctx(SOFT_WAIT)),3,&s,&mut send));
  assert!(!r.physical(false,Some(ctx(CLEAR)),4,&s,&mut send));
  assert_eq!(seen.len(),2);
 }
 #[test]fn timed_lease_expires_to_release_only_without_new_authority(){
  let s=enabled();s.hook_ready.store(true,SeqCst);s.emergency_ready.store(true,SeqCst);
  let t=Instant::now();s.held.store(12,SeqCst);
  s.publish_timed(Some(ctx(CLEAR)),100,Some(t-std::time::Duration::from_millis(1)),Some(t+std::time::Duration::from_millis(500)));
  assert_eq!(s.snapshot(101).unwrap().gate,SOFT_WAIT);
  assert_eq!(s.wants_hook(101).unwrap().gate,SOFT_WAIT);
  s.held.store(0,SeqCst);assert!(s.snapshot(101).is_none());assert!(s.wants_hook(101).is_none());
  s.held.store(12,SeqCst);s.publish_timed(Some(ctx(SOFT_WAIT)),105,None,Some(t-std::time::Duration::from_millis(1)));assert!(s.snapshot(106).is_none());
  s.publish_timed(Some(ctx(CLEAR)),110,Some(t+std::time::Duration::from_secs(1)),None);assert_eq!(s.snapshot(111).unwrap().gate,CLEAR);
 }
 #[test]fn stale_epoch_heartbeat_and_stop_fail_open(){let s=Shared::new();s.requested.store(true,SeqCst);s.hook_ready.store(true,SeqCst);s.emergency_ready.store(true,SeqCst);s.publish(Some(ctx(CLEAR)),100);assert!(s.snapshot(110).is_some());assert!(s.snapshot(221).is_none());s.invalidate();assert!(s.snapshot(110).is_none());s.stop(false);assert!(s.snapshot(110).is_none());}
}

#[cfg(test)]
mod skill_permissions {
 use super::*;
 #[test]fn only_current_held_owner_can_start_skill_down(){
  let s=Shared::new();
  let mut q=Snapshot{client:Bounds{l:0,t:0,r:1600,b:900},epoch:4,target:Target(1,2),bounds:Bounds{l:0,t:0,r:10,b:10},gate:ACTIVE};
  s.permit_epoch.store(4,SeqCst);
  assert!(!authorized_down(&s,q));
  s.skill_owner.store(33,SeqCst);s.held.store(33,SeqCst);
  assert!(authorized_down(&s,q));
  s.held.store(0,SeqCst);assert!(!authorized_down(&s,q));
  s.held.store(34,SeqCst);assert!(!authorized_down(&s,q));
  q.gate=CLEAR;assert!(!authorized_down(&s,q));
  s.skill_owner.store(0,SeqCst);assert!(authorized_down(&s,q));
  q.gate=SOFT_WAIT;assert!(!authorized_down(&s,q));
 }
}

#[cfg(test)]
mod move_release_tests {
 use super::*;
 #[test]fn physical_release_outside_old_bounds_does_not_look_like_new_down(){
  let s=Shared::new();s.requested.store(true,SeqCst);
  let q=Snapshot{client:Bounds{l:0,t:0,r:1600,b:900},epoch:1,target:Target(1,2),bounds:Bounds{l:800,t:450,r:801,b:451},gate:CLEAR};
  let mut r=Route::new(false);
  assert!(r.physical(true,Some(q),1,&s,|_|true));
  let id=s.held.load(SeqCst);
  assert!(!r.physical(false,None,2,&s,|_|panic!()));
  assert_eq!(s.native_end.load(SeqCst),id);
  assert_eq!(s.held.load(SeqCst),0);
  assert!(r.physical(true,Some(q),3,&s,|_|true));
  let next=s.held.load(SeqCst);assert_ne!(id,next);
  assert!(!r.physical(true,Some(q),4,&s,|_|panic!()));
  assert_eq!(s.duplicate.load(SeqCst),next);
  assert_eq!(s.held.load(SeqCst),0);
 }
}

#[cfg(test)]
mod moving_start {
 use super::*;
 fn published()->Snapshot{Snapshot{client:Bounds{l:0,t:0,r:1600,b:900},epoch:1,target:Target(9,4),bounds:Bounds{l:800,t:450,r:801,b:451},gate:CLEAR}}
 #[test]fn first_press_after_motion_old_and_new(){
  let q=published();let s=Shared::new();s.requested.store(true,SeqCst);
  for i in 1..=2000{
   let p=POINT{x:50+(i*13)%1500,y:100+(i*23)%700};
   let old=Some(q).filter(|v|v.bounds.contains(p));
   let mut native=Route::new(false);
   assert!(!native.physical(true,old,0,&s,|_|panic!()));
   assert!(!native.physical(false,Some(q),300,&s,|_|panic!()));
   let mut r=Route::new(false);
   let start=event_snapshot(Some(q),p,|v,_|Some(v));
   assert!(r.physical(true,start,0,&s,|_|true));
   let end=event_snapshot(Some(q),POINT{x:1300,y:350},|v,_|Some(v));
   assert!(r.physical(false,end,300,&s,|_|true));
  }
 }
 #[test]fn window_overlays_geometry_and_epochs_do_not_grant_a_press(){
  let q=published();let p=POINT{x:550,y:400};
  assert!(event_snapshot(Some(q),p,|_,_|None).is_none());
  assert!(event_snapshot(None,p,|_,_|panic!()).is_none());
  assert!(event_snapshot(Some(q),POINT{x:-1,y:400},|_,_|panic!()).is_none());
  for changed in [Snapshot{epoch:2,..q},Snapshot{target:Target(9,3),..q},Snapshot{gate:ACTIVE,..q},Snapshot{client:q.bounds,..q}]{
   assert!(event_snapshot(Some(q),p,|_,_|Some(changed)).is_none());
  }
  assert!(event_snapshot(Some(q),POINT{x:800,y:450},|_,_|panic!()).is_some());
 }
}
