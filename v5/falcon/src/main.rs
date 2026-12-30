#![windows_subsystem="windows"]
mod model; mod target; mod driver; mod ui; mod capture; mod detector; mod vision; mod input; mod wgc_client;
use std::{cell::RefCell,ptr::{null,null_mut},mem::zeroed};
use target::Settings;
use windows_sys::Win32::{Foundation::*,System::{LibraryLoader::GetModuleHandleW,Threading::CreateMutexW},Graphics::Dwm::DwmSetWindowAttribute,UI::{HiDpi::*,WindowsAndMessaging::*}};
const CLASS:&str="LifeAfterClickAssistWindow1";
fn w(s:&str)->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()}
struct App{cfg:Settings,ready:bool,preview:bool,detail:String,session_notify:bool}
thread_local!{static A:RefCell<App>=RefCell::new(App{cfg:Settings::default(),ready:false,preview:false,detail:String::new(),session_notify:false});}
#[link(name="wtsapi32",kind="raw-dylib")]extern "system"{fn WTSRegisterSessionNotification(hwnd:HWND,flags:u32)->i32;fn WTSUnRegisterSessionNotification(hwnd:HWND)->i32;}
fn set_note(t:&str){A.with(|a|a.borrow_mut().detail=t.to_owned())}
fn preview()->bool{A.with(|a|a.borrow().preview)}
unsafe fn refresh(h:HWND){let(on,target,d)=driver::status();let n=A.with(|a|a.borrow().detail.clone());ui::status(h,on,target,if n.is_empty(){&d}else{&n});ui::diagnostic_mode(h,driver::diagnostic_active());ui::skill_status(h,&driver::skill_status());ui::hook_status(h,&driver::hook_status());ui::input_diagnostic(h,&driver::input_diagnostic());ui::vision_diagnostic(h,&driver::vision_diagnostic());}
unsafe fn focus(h:HWND,event:usize){
 let cfg=A.with(|a|a.borrow().cfg.clone());
 let t=target::current(&cfg);driver::change_focus(event,t);refresh(h)
}
unsafe fn toggle(h:HWND){
 if preview(){return}let was=driver::status().0;
 if !was && !A.with(|a|a.borrow().ready){set_note("未启用：请换一个未占用的快捷键，保存设置后再试。");refresh(h);return}
 if !was{focus(h,GetForegroundWindow() as usize);}
 set_note("");if let Err(e)=driver::enable(!was){set_note(&e)}refresh(h);
}
unsafe fn apply(h:HWND){
 if preview(){return}
 let mut s=match ui::read(h){Ok(s)=>s,Err(e)=>{set_note(&e);refresh(h);return}};
 if let Err(e)=s.validate(){set_note(&e);refresh(h);return}
 if let Err(e)=target::register(h,&s){set_note(&e);refresh(h);return}
 let old_backend=A.with(|a|a.borrow().cfg.wgc);
 let changed_backend=old_backend!=s.wgc;
 // Never start a different capture backend just by saving a setting.
 if changed_backend{let _=driver::enable(false);let _=driver::diagnostic(false);}
 let saved=s.save();
 let wgc_save_failed=saved.is_err()&&s.wgc;
 if wgc_save_failed{let _=driver::enable(false);let _=driver::diagnostic(false);s.wgc=false;}
 driver::configure(s.cps,s.hold,s.skill,s.wgc);ui::put(h,&s);A.with(|a|{let mut a=a.borrow_mut();a.cfg=s;a.ready=true;});
 match saved{Ok(()) if changed_backend=>set_note("采集方式已保存，映射与诊断已停止；请重新主动启用或仅诊断。"),Ok(())=>set_note("设置已保存。"),Err(e) if wgc_save_failed=>set_note(&format!("WGC未成功保存，安全保持关闭：{}。其它设置仅本次生效。",e)),Err(e)=>set_note(&format!("设置仅本次生效：{}",e))}
 focus(h,GetForegroundWindow() as usize);
}
unsafe extern "system" fn wnd(h:HWND,m:u32,wp:usize,lp:isize)->isize{
 match m{
 WM_CREATE=>{
  let s=A.with(|a|a.borrow().cfg.clone());ui::init(h,&s);driver::configure(s.cps,s.hold,s.skill,s.wgc);
  if let Err(e)=driver::start(h,!preview()){set_note(&e)}
  if !preview(){match target::register(h,&s){Ok(())=>A.with(|a|a.borrow_mut().ready=true),Err(e)=>set_note(&e)}
   let reg=WTSRegisterSessionNotification(h,0)!=0;A.with(|a|a.borrow_mut().session_notify=reg);
   focus(h,GetForegroundWindow() as usize);
  }else{refresh(h)}
  let corner:u32=2;DwmSetWindowAttribute(h,33,&corner as *const _ as _,4);0
 }
 WM_COMMAND=>{if (wp&65535)==208&&(wp>>16)==1{ui::backend_changed(h);return 0}if (wp>>16)!=0{return 0}match (wp&65535)as u32{
  101=>toggle(h),102=>apply(h),103=>{let s=ui::read(h).unwrap_or_else(|_|A.with(|a|a.borrow().cfg.clone()));if let Some(path)=ui::choose(h,&s){ui::set_path(h,&path);set_note("客户端已选择，点击保存设置后生效。");refresh(h)}},
  104=>{ui::clear_path(h);set_note("已选自动识别，点击保存设置后生效。");refresh(h)},206=>{ui::skill_changed(h);},105=>{if !preview(){set_note("");let active=driver::diagnostic_active();if let Err(e)=driver::diagnostic(!active){set_note(&e)}else if !active{focus(h,GetForegroundWindow() as usize);}refresh(h)}},_=>()}
  0
 }
 WM_HOTKEY=>{if !preview(){if target::is_toggle(h,wp,lp){toggle(h)}}0}
 driver::DRIVE=>{driver::drive(h);0}
 driver::FOCUS=>{if !preview(){focus(h,wp)}0}
 driver::REFRESH=>{set_note("");refresh(h);0}
 driver::VISION=>{if !preview(){driver::vision_tick(h);ui::diagnostic_mode(h,driver::diagnostic_active());ui::skill_status(h,&driver::skill_status());ui::hook_status(h,&driver::hook_status());ui::input_diagnostic(h,&driver::input_diagnostic());ui::vision_diagnostic(h,&driver::vision_diagnostic());}0}
 WM_TIMER if wp==driver::TIMER=>{driver::drive(h);0}
 WM_TIMER if wp==driver::WATCH_TIMER=>{if !preview(){driver::vision_tick(h);ui::diagnostic_mode(h,driver::diagnostic_active());ui::skill_status(h,&driver::skill_status());ui::hook_status(h,&driver::hook_status());ui::input_diagnostic(h,&driver::input_diagnostic());ui::vision_diagnostic(h,&driver::vision_diagnostic());}0}
 WM_WTSSESSION_CHANGE if wp==7||wp==4=>{if !preview(){driver::session_off();set_note("会话已锁定或断开，映射已停用。");refresh(h)}0}
 WM_POWERBROADCAST if wp==4=>{if !preview(){driver::session_off();set_note("电脑即将休眠，映射已停用。");refresh(h)}1}
 WM_DRAWITEM=>if ui::draw_item(lp){1}else{DefWindowProcW(h,m,wp,lp)},
 WM_CTLCOLORSTATIC|WM_CTLCOLOREDIT|WM_CTLCOLORLISTBOX|WM_CTLCOLORBTN=>ui::ctl_color(h,wp as _,lp as _).unwrap_or_else(||DefWindowProcW(h,m,wp,lp)),
 WM_ERASEBKGND=>1,
 WM_PAINT=>{ui::paint(h);0}
 WM_PRINTCLIENT=>{ui::paint_to(h,wp as _);0}
 WM_SIZE=>{ui::layout(h);0}
 WM_DPICHANGED=>{if lp!=0{let r=&*(lp as *const RECT);SetWindowPos(h,null_mut(),r.left,r.top,r.right-r.left,r.bottom-r.top,SWP_NOACTIVATE|SWP_NOZORDER);ui::layout(h);}0}
 WM_QUERYENDSESSION=>1,
 WM_ENDSESSION if wp!=0=>{driver::shutdown(h);0}
 WM_CLOSE=>{DestroyWindow(h);0}
 WM_DESTROY=>{driver::shutdown(h);if !preview(){target::unregister(h);if A.with(|a|a.borrow().session_notify){WTSUnRegisterSessionNotification(h);}}ui::cleanup();PostQuitMessage(0);0}
 _=>DefWindowProcW(h,m,wp,lp)
 }
}
fn main(){unsafe{
 let qa=std::env::args().skip(1).any(|s|s=="--qa-preview");
 A.with(|a|{let mut a=a.borrow_mut();a.preview=qa;a.cfg=if qa{Settings::default()}else{Settings::load()};});
 SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
 let cn=w(CLASS);let mut mutex=null_mut();
 if !qa{mutex=CreateMutexW(null(),0,w("Local\\LifeAfter-ClickAssist-Instance-1").as_ptr());if !mutex.is_null()&&GetLastError()==ERROR_ALREADY_EXISTS{let x=FindWindowW(cn.as_ptr(),null());if !x.is_null(){ShowWindow(x,SW_RESTORE);SetForegroundWindow(x);}CloseHandle(mutex);return}}
 let hi=GetModuleHandleW(null());let cls=WNDCLASSW{lpfnWndProc:Some(wnd),hInstance:hi,lpszClassName:cn.as_ptr(),hCursor:LoadCursorW(null_mut(),IDC_ARROW),..zeroed()};
 if RegisterClassW(&cls)==0{return}
 let dpi=GetDpiForSystem().max(96);let style=WS_OVERLAPPED|WS_CAPTION|WS_SYSMENU|WS_MINIMIZEBOX;
 let mut r=RECT{left:0,top:0,right:(600*dpi/96) as i32,bottom:(832*dpi/96) as i32};
 AdjustWindowRectExForDpi(&mut r,style,0,0,dpi);let (ww,hh)=(r.right-r.left,r.bottom-r.top);let mut wa:RECT=zeroed();
 SystemParametersInfoW(SPI_GETWORKAREA,0,&mut wa as *mut _ as _,0);
 let ww=ww.min((wa.right-wa.left).max(ww.min(400)));let hh=hh.min((wa.bottom-wa.top).max(hh.min(540)));
 let (x,y)=((wa.left+(wa.right-wa.left-ww)/2).max(wa.left),(wa.top+(wa.bottom-wa.top-hh)/2).max(wa.top));
 let h=CreateWindowExW(0,cn.as_ptr(),w("明日之后 · 左键连点 1.8.9 · 独立测试版").as_ptr(),style,x,y,ww,hh,null_mut(),null_mut(),hi,null());
 if !h.is_null(){if !qa{ShowWindow(h,SW_SHOWNORMAL);}let mut m:MSG=zeroed();while GetMessageW(&mut m,null_mut(),0,0)>0{if IsDialogMessageW(h,&m)==0{TranslateMessage(&m);DispatchMessageW(&m);}}}
 if !mutex.is_null(){CloseHandle(mutex);}
}}
