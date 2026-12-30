#![windows_subsystem="windows"]
//! Standalone, user-initiated, bounded WGC diagnostics. No input hooks, synthesis,
//! hotkeys, clipboard reads, image preview, or disk logging.
#![allow(dead_code)]
#[path="../model.rs"] mod model;
#[path="../target.rs"] mod target;
#[path="../capture_wgc.rs"] mod capture_wgc;
#[path="../detector.rs"] mod detector;
#[path="../wgc_worker.rs"] mod wgc_worker;
mod capture {
    pub struct Frame {pub width:u32,pub height:u32,pub bgra:Vec<u8>,pub captured_at:std::time::Instant}
}
use capture_wgc::{Wgc,WgcError};
use detector::{Detector,Evidence};
use model::Target;
use std::{cell::RefCell,ptr::{null,null_mut},sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU64,Ordering}},thread,time::{Duration,Instant}};
use windows_sys::Win32::{
 Foundation::*,
 Graphics::Gdi::*,
 System::{LibraryLoader::GetModuleHandleW,SystemInformation::GetLocalTime},
 UI::{HiDpi::*,Input::KeyboardAndMouse::EnableWindow,WindowsAndMessaging::*},
};

const START:i32=101;const STOP:i32=102;const TITLE:i32=201;const NOTE:i32=202;
const STATUS:i32=203;const REPORT:i32=204;const FOOT:i32=205;
const PROBE_LIMIT:Duration=Duration::from_secs(45);
const FIRST_FRAME_LIMIT:Duration=Duration::from_secs(8);
const NEW_FRAME_LIMIT:Duration=Duration::from_secs(2);
const EXPECTED:usize=800*94*4;

#[derive(Clone,Default)]
struct ProbeView { running:bool, status:String, report:String, session:String }
static NEXT_SESSION:AtomicU64=AtomicU64::new(1);
fn new_session()->String{
    let mut t:SYSTEMTIME=unsafe{std::mem::zeroed()};
    unsafe{GetLocalTime(&mut t)};
    let n=NEXT_SESSION.fetch_add(1,Ordering::Relaxed);
    format!("会话 #{n:03} · 本地开始 {:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear,t.wMonth,t.wDay,t.wHour,t.wMinute,t.wSecond,t.wMilliseconds)
}
#[derive(Default,Clone)]
struct Counts {ok:u64,failed:u64,waiting:u64,busy:u64,stale:u64,negative:u64,positive:u64,unknown:u64}
fn render(c:&Counts,extra:&str,last:&str)->String {
 format!("采集成功: {}　失败: {}\r\n等待首帧/新帧: {}　GPU忙: {}　已弃用过期: {}\r\n判定无技能: {}　有技能: {}　未知: {}\r\n{}\r\n{}",
 c.ok,c.failed,c.waiting,c.busy,c.stale,c.negative,c.positive,c.unknown,extra,last)
}
fn publish(state:&Arc<Mutex<ProbeView>>,run:bool,status:&str,report:String){
 let mut value=state.lock().unwrap_or_else(|e|e.into_inner());
 value.running=run;value.status=status.into();value.report=format!("{}\r\n{}",value.session,report);
}
fn verified(t:Target)->bool{unsafe{let h=GetForegroundWindow();let mut pid=0;!h.is_null()&&h as usize==t.0&&GetWindowThreadProcessId(h,&mut pid)!=0&&pid==t.1}}
fn roi_bounds(t:Target)->Result<[i32;4],String> {
 if !verified(t){return Err("目标已失去前台，未采集。".into())}
 unsafe{
  let h=t.0 as HWND;let mut rc=RECT::default();let mut p=POINT{x:0,y:0};
  if GetClientRect(h,&mut rc)==0||rc.left!=0||rc.top!=0||ClientToScreen(h,&mut p)==0||rc.right<=0||rc.bottom<=0{
     return Err("客户区几何不可确认。".into())
  }
  let floor=|n:i32,a:i64|->i32{((n as i64*a)/10000)as i32};
  let ceil=|n:i32,a:i64|->i32{((n as i64*a+9999)/10000)as i32};
  let x=floor(rc.right,3300);let y=floor(rc.bottom,6460);let r=ceil(rc.right,6680);let b=ceil(rc.bottom,7165);
  if r-x<24||b-y<12||r>rc.right||b>rc.bottom{return Err("目标ROI尺寸或坐标不符。".into())}
  let add=|v:i32,o:i32|v.checked_add(o).ok_or_else(||"ROI 坐标溢出。".to_string());
  let bounds=[add(x,p.x)?,add(y,p.y)?,add(r,p.x)?,add(b,p.y)?];
  let a=MonitorFromPoint(POINT{x:bounds[0],y:bounds[1]},MONITOR_DEFAULTTONULL);
  let z=MonitorFromPoint(POINT{x:bounds[2]-1,y:bounds[3]-1},MONITOR_DEFAULTTONULL);
  if a.is_null()||a!=z{return Err("ROI超出同一显示器物理区域。".into())}
  if !verified(t){return Err("目标在几何校验期间已变更。".into())}
  Ok(bounds)
 }
}

fn probe(cancel:Arc<AtomicBool>,state:Arc<Mutex<ProbeView>>){
 let start=Instant::now();let deadline=start+PROBE_LIMIT;let cfg=target::Settings::default();
 let mut cnt=Counts::default();let mut last_success="尚无有效样本；未执行分类。".to_string();let mut last=last_success.clone();
 let mut aux="仅接受已验证的本机游戏客户端。".to_string();
 if unsafe{SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)}.is_null(){
   publish(&state,false,"已结束 · DPI坐标不可确认",render(&cnt,&aux,&last));return
 }
 publish(&state,true,"等待游戏前台 · 请切回游戏",render(&cnt,&aux,&last));
 let target=loop {
  if cancel.load(Ordering::Acquire)||Instant::now()>=deadline{
   publish(&state,false,"已结束 · 尚未出现正确游戏前台",render(&cnt,&aux,&last));return;
  }
  if let Some(t)=target::current(&cfg){break t}
  thread::sleep(Duration::from_millis(80));
 };
 if cancel.load(Ordering::Acquire)||!verified(target){publish(&state,false,"已结束 · 目标已变化",render(&cnt,&aux,&last));return}
 let initial_roi=match roi_bounds(target){
   Ok(r)=>r,Err(e)=>{cnt.failed+=1;publish(&state,false,"已结束 · 几何校验拒绝",render(&cnt,&e,&last));return}
 };
 aux=format!("目标已匹配；ROI {}×{}（物理像素）",initial_roi[2]-initial_roi[0],initial_roi[3]-initial_roi[1]);
 publish(&state,true,"正在启动系统目标窗口捕获",render(&cnt,&aux,&last));
 let mut wgc=match Wgc::new(target){
   Ok(v)=>v,Err(e)=>{cnt.failed+=1;last=format!("WGC启动失败：{e}");publish(&state,false,"已结束 · WGC启动失败",render(&cnt,&aux,&last));return}
 };
 let geometry_label=aux.clone();let mut detector=Detector::new();let mut buffer=vec![0u8;EXPECTED];let capture_started=Instant::now();let mut last_valid_at:Option<Instant>=None;
 let reason=loop{
  if cancel.load(Ordering::Acquire){break "已停止 · 最后结果已保留"}
  if Instant::now()>=deadline{break "已结束 · 45秒诊断到期"}
  if !verified(target){break "已结束 · 游戏前台已离开"}
  let no_valid_elapsed=last_valid_at.unwrap_or(capture_started).elapsed();
  if last_valid_at.is_none()&&no_valid_elapsed>=FIRST_FRAME_LIMIT{
    last=format!("首帧等待达到8秒；尚未取得100ms内的有效帧。\r\n{last_success}");break "已结束 · 首帧等待超时(8秒)"
  }
  if last_valid_at.is_some()&&no_valid_elapsed>=NEW_FRAME_LIMIT{
    last=format!("2秒内未取得新有效帧，诊断已结束。\r\n{last_success}");break "已结束 · 新帧等待超时(2秒)"
  }
  let roi=match roi_bounds(target){
   Ok(r)=>r,Err(e)=>{cnt.failed+=1;last=format!("ROI 几何拒绝：{e}");break "已结束 · ROI几何失败"}
  };
  let begin=Instant::now();let valid_deadline=if let Some(t)=last_valid_at{t+NEW_FRAME_LIMIT}else{capture_started+FIRST_FRAME_LIMIT};
  match wgc.read_roi(target,roi,&mut buffer){
   Ok(stamp)=>{
     if cancel.load(Ordering::Acquire)||!verified(target){buffer.fill(0);break "已结束 · 目标或诊断状态已变化"}
     if Instant::now()>=deadline||Instant::now()>=valid_deadline{
       buffer.fill(0);last=format!("等待截止后返回的帧已弃用。\r\n{last_success}");break if Instant::now()>=deadline{"已结束 · 45秒诊断到期"}else if last_valid_at.is_none(){"已结束 · 首帧等待超时(8秒)"}else{"已结束 · 新帧等待超时(2秒)"}
     }
     
     if buffer.len()!=EXPECTED {
       cnt.failed+=1;last=format!("返回长度错误：{}（拒绝分类）",buffer.len());break "已结束 · 无效ROI长度"
     }
     if stamp.elapsed()>Duration::from_millis(100){
       cnt.failed+=1;cnt.stale+=1;buffer.fill(0);last=format!("超过100ms鲜度，未执行分类。\r\n{last_success}");
     }else{
       let mut frame=capture::Frame{width:800,height:94,bgra:std::mem::take(&mut buffer),captured_at:stamp};
       let evidence=detector.analyze(&frame);detector.clear_pixels();
       if cancel.load(Ordering::Acquire)||!verified(target){frame.bgra.fill(0);break "已结束 · 目标或诊断状态已变化"}
       if Instant::now()>=deadline||Instant::now()>=valid_deadline{
         frame.bgra.fill(0);last=format!("等待截止后才完成的判定已弃用。\r\n{last_success}");break if Instant::now()>=deadline{"已结束 · 45秒诊断到期"}else if last_valid_at.is_none(){"已结束 · 首帧等待超时(8秒)"}else{"已结束 · 新帧等待超时(2秒)"}
       }
       if stamp.elapsed()>Duration::from_millis(100){
         cnt.failed+=1;cnt.stale+=1;last=format!("判定结束时已超过100ms鲜度，结果弃用。\r\n{last_success}");
       }else{
         cnt.ok+=1;last_valid_at=Some(Instant::now());
         match evidence{Evidence::Negative=>cnt.negative+=1,Evidence::Positive=>cnt.positive+=1,Evidence::Unknown=>cnt.unknown+=1}
         last_success=format!("最近有效样本: 诊断开始后 {} ms；采样与判定: {} ms\r\n{}",start.elapsed().as_millis(),begin.elapsed().as_millis(),detector.diagnostic().summary());
         last=last_success.clone();
       }
       frame.bgra.fill(0);buffer=std::mem::take(&mut frame.bgra);
     }
   }
   Err(WgcError::Waiting)=>{
     cnt.waiting+=1;last=format!("当前无新帧（S_OK/空帧或等待），未执行分类。\r\n{last_success}");
   }
   Err(WgcError::GpuBusy)=>{
     cnt.busy+=1;last=format!("GPU暂忙，未执行分类。\r\n{last_success}");
   }
   Err(WgcError::Stale)=>{
     cnt.failed+=1;cnt.stale+=1;last=format!("WGC返回过期帧，未执行分类。\r\n{last_success}");
   }
   Err(e)=>{
     cnt.failed+=1;last=format!("WGC拒绝：{e}\r\n采集/分类未成功；没有尝试其它窗口。\r\n{last_success}");
     aux=format!("{}；WGC: {}",geometry_label,wgc.diagnostic());
     break "已结束 · WGC返回失败"
   }
  }
  // Only numerical information leaves the worker. The frame is wiped before
  // polling again; previous diagnostics remain available after focus leaves.
  let msg=if let Some(t)=last_valid_at{
   format!("WGC目标窗口 · 距有效帧 {}ms / 2000ms · 总 {} / 45 秒",t.elapsed().as_millis().min(2000),start.elapsed().as_secs().min(45))
  }else{
   format!("等待首个有效帧 {} / 8 秒 · 总 {} / 45 秒",capture_started.elapsed().as_secs().min(8),start.elapsed().as_secs().min(45))
  };
  aux=format!("{}；{}",geometry_label,wgc.diagnostic());
  publish(&state,true,&msg,render(&cnt,&aux,&last));
  thread::sleep(Duration::from_millis(80));
 };
 buffer.fill(0);
 drop(wgc);
 publish(&state,false,reason,render(&cnt,&aux,&last));
}

fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()}
struct UI{preview:bool,cancel:Option<Arc<AtomicBool>>,data:Option<Arc<Mutex<ProbeView>>>,font:HFONT,headline:HFONT,dpi:i32,shown_status:String,shown_report:String}
thread_local!{static APP:RefCell<Option<UI>>=RefCell::new(None);}
unsafe fn item(h:HWND,id:i32)->HWND{GetDlgItem(h,id)}
unsafe fn settext(h:HWND,text:&str){if !h.is_null(){SetWindowTextW(h,wide(text).as_ptr());}}
unsafe fn create(h:HWND,id:i32,kind:&str,text:&str,style:u32,ext:u32)->HWND{
 CreateWindowExW(ext,wide(kind).as_ptr(),wide(text).as_ptr(),WS_CHILD|WS_VISIBLE|style,0,0,1,1,h,id as usize as HMENU,GetModuleHandleW(null()),null())
}
unsafe fn redraw(h:HWND,v:ProbeView){
 let (status,report)=APP.with(|a|{let mut a=a.borrow_mut();let Some(ui)=a.as_mut()else{return(false,false)};
 let s=ui.shown_status!=v.status;let r=ui.shown_report!=v.report;if s{ui.shown_status=v.status.clone();}if r{ui.shown_report=v.report.clone();}(s,r)});
 if status{settext(item(h,STATUS),&v.status)}if report{settext(item(h,REPORT),&v.report)}
}
unsafe fn start(h:HWND){
 let pair=APP.with(|a|{let mut a=a.borrow_mut();let u=a.as_mut()?;if u.preview||u.data.is_some(){return None}
 let cancel=Arc::new(AtomicBool::new(false));let session=new_session();let state=Arc::new(Mutex::new(ProbeView{running:true,status:"等待游戏前台 · 请切回游戏".into(),report:format!("{session}\r\n开始等待，尚无样本。"),session:session.clone()}));
 u.cancel=Some(cancel.clone());u.data=Some(state.clone());Some((cancel,state,session))});
 let Some((cancel,data,session))=pair else{return};
 EnableWindow(item(h,START),0);EnableWindow(item(h,STOP),1);
 redraw(h,ProbeView{running:true,status:"等待游戏前台 · 请切回游戏".into(),report:format!("{session}\r\n开始等待，尚无样本。"),session:session.clone()});
 if thread::Builder::new().name("wgc-numeric-diagnostic".into()).spawn(move||probe(cancel,data)).is_err(){
  APP.with(|a|if let Some(u)=a.borrow_mut().as_mut(){u.cancel=None;u.data=None});
  redraw(h,ProbeView{running:false,status:"无法启动诊断线程".into(),report:format!("{session}\r\n未启动捕获。"),session});
  EnableWindow(item(h,START),1);EnableWindow(item(h,STOP),0);return
 }
 SetTimer(h,1,180,None);
}
unsafe fn stop(h:HWND){
 let flag=APP.with(|a|a.borrow().as_ref().and_then(|u|u.cancel.clone()));
 if let Some(f)=flag{f.store(true,Ordering::Release);EnableWindow(item(h,STOP),0);settext(item(h,STATUS),"正在停止诊断并关闭系统捕获…");}
}
unsafe fn tick(h:HWND){
 let data=APP.with(|a|a.borrow().as_ref().and_then(|u|u.data.clone()));
 if let Some(data)=data{
  if let Ok(view)=data.try_lock(){
   let v=view.clone();drop(view);let running=v.running;redraw(h,v);
   if !running{
    KillTimer(h,1);APP.with(|a|if let Some(u)=a.borrow_mut().as_mut(){u.cancel=None;u.data=None});
    EnableWindow(item(h,START),1);EnableWindow(item(h,STOP),0);
   }
  }
 }else{KillTimer(h,1);}
}
unsafe fn layout(h:HWND){
 let mut rc=RECT::default();GetClientRect(h,&mut rc);let dpi=GetDpiForWindow(h).max(96) as i32;
 let fit=dpi.min((rc.right.max(1)*96/520).max(64)).min((rc.bottom.max(1)*96/400).max(64));let d=|x:i32|(x*fit+48)/96;
 let w=rc.right*96/fit;let ht=rc.bottom*96/fit;
 APP.with(|a|if let Some(u)=a.borrow_mut().as_mut(){if u.dpi!=fit{
  let f=CreateFontW(-d(14),0,0,0,400,0,0,0,DEFAULT_CHARSET as u32,0,0,CLEARTYPE_QUALITY as u32,0,wide("Microsoft YaHei UI").as_ptr());
  let t=CreateFontW(-d(24),0,0,0,600,0,0,0,DEFAULT_CHARSET as u32,0,0,CLEARTYPE_QUALITY as u32,0,wide("Microsoft YaHei UI").as_ptr());
  let old=[u.font,u.headline];u.font=f;u.headline=t;u.dpi=fit;
  for id in [TITLE,NOTE,STATUS,REPORT,FOOT,START,STOP]{SendMessageW(item(h,id),WM_SETFONT,if id==TITLE{t as usize}else{f as usize},1);}
  for f in old{if !f.is_null(){DeleteObject(f as HGDIOBJ);}}
 }});
 for(id,x,y,cw,ch)in[(TITLE,24,15,w-48,35),(NOTE,24,56,w-48,45),(STATUS,24,109,w-48,26),
 (REPORT,24,141,w-48,(ht-226).max(150)),(START,24,ht-75,190,34),(STOP,226,ht-75,145,34),(FOOT,24,ht-33,w-48,21)]{
 SetWindowPos(item(h,id),null_mut(),d(x),d(y),d(cw),d(ch),SWP_NOZORDER|SWP_NOACTIVATE);
 }
}
unsafe extern "system" fn wnd(h:HWND,msg:u32,w:WPARAM,l:LPARAM)->LRESULT {
 match msg{
 WM_CREATE=>{
  create(h,TITLE,"STATIC","WGC 目标窗口诊断（不连点）",0,0);
  create(h,NOTE,"STATIC","开始后切回明日之后；仅已验证游戏窗口，系统捕获边框正常。\r\n最多45秒，首帧8秒/续帧2秒无有效帧则结束，失焦立即停止。",0,0);
  create(h,STATUS,"STATIC","已停用 · 未开始捕获",0,0);
  create(h,REPORT,"EDIT","尚无结果。诊断数据只保留在本窗口，可选择复制；不显示或保留游戏画面。",WS_TABSTOP|WS_VSCROLL|(ES_MULTILINE|ES_READONLY|ES_AUTOVSCROLL|ES_NOHIDESEL) as u32,WS_EX_CLIENTEDGE);
  create(h,START,"BUTTON","开始诊断（不连点）",WS_TABSTOP|BS_PUSHBUTTON as u32,0);
  create(h,STOP,"BUTTON","停止诊断",WS_TABSTOP|BS_PUSHBUTTON as u32,0);
  create(h,FOOT,"STATIC","本工具不接管鼠标、不启用连点；保护、权限或空帧不通过时保留拒绝原因。",0,0);
  let preview=APP.with(|a|a.borrow().as_ref().is_some_and(|u|u.preview));
  EnableWindow(item(h,START),if preview{0}else{1});EnableWindow(item(h,STOP),0);
  if preview{settext(item(h,STATUS),"仅界面预览 · 捕获已禁用");}
  layout(h);0
 },
 WM_SIZE=>{layout(h);0},
 WM_COMMAND=>{if w>>16==0{match(w&65535)as i32{START=>start(h),STOP=>stop(h),_=>{}}}0},
 WM_TIMER if w==1=>{tick(h);0},
 WM_CTLCOLORSTATIC|WM_CTLCOLOREDIT|WM_CTLCOLORBTN=>{let dc=w as HDC;SetTextColor(dc,0x0031271C);SetBkColor(dc,0x00FFFFFF);GetStockObject(WHITE_BRUSH)as isize},
 WM_ERASEBKGND=>{let mut r=RECT::default();GetClientRect(h,&mut r);FillRect(w as HDC,&r,GetStockObject(WHITE_BRUSH));1},
 WM_DPICHANGED=>{if l!=0{let r=*(l as *const RECT);SetWindowPos(h,null_mut(),r.left,r.top,r.right-r.left,r.bottom-r.top,SWP_NOZORDER|SWP_NOACTIVATE);}layout(h);0},
 WM_CLOSE=>{stop(h);DestroyWindow(h);0},
 WM_DESTROY=>{KillTimer(h,1);APP.with(|a|if let Some(u)=a.borrow_mut().take(){
  if let Some(c)=u.cancel{c.store(true,Ordering::Release);}for f in [u.font,u.headline]{if !f.is_null(){DeleteObject(f as HGDIOBJ);}}
 });PostQuitMessage(0);0},
 _=>DefWindowProcW(h,msg,w,l)
 }
}
fn main(){
 let args:Vec<_>=std::env::args().skip(1).collect();
 if args.first().is_some_and(|v|v=="--worker"){wgc_worker::entry(&args);return}
 if args.as_slice()==["--startup-check"]{use std::io::Write;let _=std::io::stdout().write_all(b"WGC-PROBE-STARTUP-OK-1.8.9 NO-CAPTURE NO-INPUT\n");return}
 let preview=args.as_slice()==["--qa-preview"];
 if !args.is_empty()&&!preview{return}
 unsafe{
  let _=SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
  APP.with(|a|*a.borrow_mut()=Some(UI{preview,cancel:None,data:None,font:null_mut(),headline:null_mut(),dpi:0,shown_status:String::new(),shown_report:String::new()}));
  let hinst=GetModuleHandleW(null());let class=wide("LifeAfterWgcNumericProbeV170");
  let wc=WNDCLASSW{lpfnWndProc:Some(wnd),hInstance:hinst,hCursor:LoadCursorW(null_mut(),IDC_ARROW),hbrBackground:GetStockObject(WHITE_BRUSH),lpszClassName:class.as_ptr(),..std::mem::zeroed()};
  if RegisterClassW(&wc)==0{return}
  let title=wide("明日之后 · WGC视觉诊断 1.8.9");
  let dpi=GetDpiForSystem().max(96) as i32;let style=WS_OVERLAPPED|WS_CAPTION|WS_SYSMENU|WS_MINIMIZEBOX|WS_CLIPCHILDREN;
  let mut rect=RECT{left:0,top:0,right:600*dpi/96,bottom:420*dpi/96};
  AdjustWindowRectExForDpi(&mut rect,style,0,0,dpi as u32);
  let h=CreateWindowExW(0,class.as_ptr(),title.as_ptr(),style,CW_USEDEFAULT,CW_USEDEFAULT,
    rect.right-rect.left,rect.bottom-rect.top,null_mut(),null_mut(),hinst,null());
  if h.is_null(){return}
  ShowWindow(h,if preview{SW_SHOWNOACTIVATE}else{SW_SHOW});UpdateWindow(h);
  let mut m=MSG::default();while GetMessageW(&mut m,null_mut(),0,0)>0{
   if IsDialogMessageW(h,&m)==0{TranslateMessage(&m);DispatchMessageW(&m);}
  }
 }
}
