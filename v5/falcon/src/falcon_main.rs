#![cfg_attr(not(test),windows_subsystem="windows")]
#![allow(dead_code,unused_imports)]
mod falcon_auth;mod model;mod target;mod driver;mod input;mod capture;mod detector;mod vision;mod wgc_client;
use std::{cell::RefCell,ptr::{null,null_mut},io::{self,BufRead,Write},sync::{Mutex,OnceLock,mpsc::sync_channel},time::{Duration,Instant}};
use windows_sys::Win32::{Foundation::*,Storage::FileSystem::{GetFileType,FILE_TYPE_PIPE},System::{LibraryLoader::GetModuleHandleW,Threading::CreateMutexW,Console::{GetStdHandle,STD_INPUT_HANDLE,STD_OUTPUT_HANDLE}},UI::{WindowsAndMessaging::*,HiDpi::*}};
#[link(name="wtsapi32",kind="raw-dylib")]extern "system"{fn WTSRegisterSessionNotification(h:HWND,f:u32)->i32;fn WTSUnRegisterSessionNotification(h:HWND)->i32;}
const RUN:u32=WM_APP+80;
const CHORD_NOTE:&str="Ctrl+Alt+F11 不可用或输入守护未就绪；未启用。";
#[derive(Default)]struct Host{hello:bool,configured:bool,started:bool,wts:bool,cfg:target::Settings,mutex:usize}
thread_local!{static H:RefCell<Host>=RefCell::new(Host::default());}
struct Request{line:String,reply:std::sync::mpsc::SyncSender<String>}
static CMD:OnceLock<Mutex<Option<Request>>>=OnceLock::new();
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()}
fn hex(s:&str,max:usize)->String{let b=s.as_bytes();let mut n=b.len().min(max);while !s.is_char_boundary(n){n-=1} if n==0{return "-".into()} const DIG:&[u8;16]=b"0123456789abcdef";let mut out=Vec::with_capacity(2*n);for c in &b[..n]{out.extend([DIG[(c>>4)as usize],DIG[(c&15)as usize]])}String::from_utf8(out).unwrap()}
fn unhex(v:&str)->Option<String>{if v=="-"{return Some(String::new())}if !v.is_ascii()||v.len()>1850||v.len()%2!=0||v.is_empty(){return None}let bytes:Option<Vec<u8>>=(0..v.len()).step_by(2).map(|i|u8::from_str_radix(&v[i..i+2],16).ok()).collect();String::from_utf8(bytes?).ok().filter(|s|!s.chars().any(char::is_control))}
fn config(a:&[&str])->Option<target::Settings>{if a.len()!=5{return None}let mut s=target::Settings::default();s.cps=a[1].parse().ok()?;s.hold=a[2].parse().ok()?;s.skill=match a[3]{"0"=>false,"1"=>true,_=>return None};s.wgc=true;s.path=unhex(a[4])?;s.validate().ok()?;Some(s)}
fn csv<const N:usize>(x:Option<[u64;N]>)->String{x.map(|v|v.map(|k|k.to_string()).join(",")).unwrap_or("-".into())}
fn err(s:&str)->String{format!("ERR {}",hex(s,640))}
fn read_line_limit<R:BufRead>(r:&mut R,max:usize)->io::Result<Option<String>>{let mut out=Vec::new();loop{let buf=r.fill_buf()?;if buf.is_empty(){if out.is_empty(){return Ok(None)}return Err(io::ErrorKind::UnexpectedEof.into())}let n=buf.iter().position(|b|*b==10);let take=n.unwrap_or(buf.len());if out.len()+take>max+1{return Err(io::ErrorKind::InvalidData.into())}out.extend_from_slice(&buf[..take]);r.consume(take+usize::from(n.is_some()));if n.is_some(){if out.last()==Some(&13){out.pop();}if out.len()>max||!out.iter().all(|c|matches!(c,32..=126)){return Err(io::ErrorKind::InvalidData.into())}return Ok(Some(String::from_utf8(out).unwrap()))}}}
unsafe fn stop(h:HWND,f:&mut Host){wgc_client::set_authorized_config(None);if f.started{driver::session_off();driver::change_focus(0,None);driver::shutdown(h);f.started=false}if f.wts{WTSUnRegisterSessionNotification(h);f.wts=false}if f.mutex!=0{CloseHandle(f.mutex as HANDLE);f.mutex=0}}
unsafe fn boot(h:HWND,f:&mut Host,mapping:bool)->Result<(),String>{if f.started{return Ok(())}
 let m=CreateMutexW(null(),0,wide(r"Local\LifeAfter-ClickAssist-Instance-1").as_ptr());if m.is_null(){return Err("无法取得工具实例锁。".into())}if GetLastError()==ERROR_ALREADY_EXISTS{CloseHandle(m);return Err("独立连点工具或另一个引擎仍在运行，请先停用并退出。".into())}f.mutex=m as usize;f.wts=WTSRegisterSessionNotification(h,0)!=0;if !f.wts{stop(h,f);return Err("系统会话监视未就绪；未启动工具。".into())} f.started=true;
 wgc_client::set_authorized_config(Some(f.cfg.clone())); driver::configure(f.cfg.cps,f.cfg.hold,f.cfg.skill,true);
 if driver::start_control(h,true,mapping).is_err(){stop(h,f);return Err(CHORD_NOTE.into())}
 let t=target::current(&f.cfg);driver::change_focus(GetForegroundWindow() as usize,t); Ok(())}
fn failure_wire(f:Option<&vision::FailureRecord>)->String{fn opt<T:ToString>(v:Option<T>)->String{v.map(|v|v.to_string()).unwrap_or("-".into())}f.map(|r|format!("{},{},{},{},{},{},{}",r.seq,r.kind,opt(r.code),opt(r.stage),opt(r.reason),opt(r.phase),opt(r.cost))).unwrap_or("-".into())} fn state()->String{let (en,fg,detail)=driver::status();let m=driver::metrics();format!("STATE {} {} {} {} {} {} {} {} {} {} {} {}",en as u8,driver::diagnostic_active()as u8,fg as u8,hex(&detail,640),hex(&driver::skill_status(),640),hex(&driver::hook_status(),640),csv(m.as_ref().map(|m|m.input)),csv(m.as_ref().and_then(|m|m.vision)),csv(m.as_ref().map(|m|m.hold)),csv(m.as_ref().and_then(|m|if m.timing[0]>0&&m.timing[1]>0{Some(m.timing)}else{None})),m.as_ref().map_or(0,|m|m.gate),failure_wire(m.as_ref().and_then(|m|m.fault.as_ref())))}
unsafe fn command(h:HWND,l:&str)->String{let a:Vec<_>=l.split_ascii_whitespace().collect();H.with(|f|{let mut f=f.borrow_mut();if a==["QUIT"]{stop(h,&mut f);return "BYE".into()}if a==["HELLO","1"]&&!f.hello{f.hello=true;return "OK 1".into()}if !f.hello{return err("协议握手不匹配。")}match a.as_slice(){
 ["STATUS"]=>state(),["CHECK","BRIDGE"] if f.configured&&!f.started=>match wgc_client::check_binding(&f.cfg){Ok(())=>"OK BRIDGE".into(),Err(e)=>err(&e)},["CONFIG",..] if !f.started=>if let Some(s)=config(&a){f.cfg=s;f.configured=true;"OK".into()}else{f.configured=false;err("参数或游戏目标验证失败。")},
 ["STOP"]|["ENABLE","0"]|["DIAG","0"]=>{stop(h,&mut f);"OK".into()},
 ["ENABLE","1"]|["DIAG","1"] if f.configured&&!f.started=>{let diag=a[0]=="DIAG";if let Err(e)=boot(h,&mut f,!diag){return err(&e)}let r=if diag{driver::diagnostic(true)}else{let t=Instant::now();while !driver::worker_ready()&&t.elapsed()<Duration::from_millis(200){std::thread::sleep(Duration::from_millis(2))}driver::enable(true)};match r{Ok(())=>"OK".into(),Err(e)=>{stop(h,&mut f);err(&e)}}},
 _=>err("无效命令、重复启动或未配置；请先停用。")}})}
unsafe extern "system" fn wnd(h:HWND,m:u32,w:usize,l:isize)->isize{match m{
 RUN=>{if let Some(r)=CMD.get().and_then(|q|q.lock().ok()?.take()){let x=command(h,&r.line);let _=r.reply.send(x);}0},
 driver::FOCUS=>{H.with(|f|{if let Ok(f)=f.try_borrow(){if f.started{let now=GetForegroundWindow()as usize;let t=target::current(&f.cfg);driver::change_focus(if now==w{w}else{0},t)}}});0},
 driver::REFRESH|driver::VISION|driver::DRIVE=>0,
 WM_WTSSESSION_CHANGE if matches!(w,4|7)=>{driver::session_off();0},WM_POWERBROADCAST if w==4=>{driver::session_off();1},
 WM_QUERYENDSESSION=>1,WM_ENDSESSION if w!=0=>{DestroyWindow(h);0},WM_CLOSE=>{DestroyWindow(h);0},
 WM_DESTROY=>{H.with(|f|stop(h,&mut f.borrow_mut()));PostQuitMessage(0);0},_=>DefWindowProcW(h,m,w,l)}}
fn main(){if std::env::args().skip(1).collect::<Vec<_>>()!=["--falcon-stdio-v1"]{return}unsafe{if GetFileType(GetStdHandle(STD_INPUT_HANDLE))!=FILE_TYPE_PIPE||GetFileType(GetStdHandle(STD_OUTPUT_HANDLE))!=FILE_TYPE_PIPE{return}
 SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);let _=CMD.set(Mutex::new(None));let cn=wide("LifeAfterLauncher.Falcon.Stdio.V1");let hi=GetModuleHandleW(null());let cl=WNDCLASSW{lpfnWndProc:Some(wnd),hInstance:hi,lpszClassName:cn.as_ptr(),..std::mem::zeroed()};if RegisterClassW(&cl)==0{return}let h=CreateWindowExW(WS_EX_TOOLWINDOW,cn.as_ptr(),cn.as_ptr(),WS_POPUP,0,0,0,0,null_mut(),null_mut(),hi,null());if h.is_null(){return}
 let window=h as usize;
 let th=std::thread::Builder::new().name("falcon-private-stdio".into()).spawn(move||{let mut input=io::stdin().lock();let mut out=io::stdout().lock();while let Ok(Some(line))=read_line_limit(&mut input,2048){let quit=line=="QUIT";let(tx,rx)=sync_channel(1);if let Ok(mut q)=CMD.get().unwrap().lock(){*q=Some(Request{line,reply:tx})}if PostMessageW(window as HWND,RUN,0,0)==0{break}let Ok(ans)=rx.recv_timeout(Duration::from_secs(3))else{break};if writeln!(out,"{}",ans).and_then(|_|out.flush()).is_err()||quit{break}}
 PostMessageW(window as HWND,WM_CLOSE,0,0);});
 if th.is_err(){DestroyWindow(h);return}let mut m:MSG=std::mem::zeroed();while GetMessageW(&mut m,null_mut(),0,0)>0{TranslateMessage(&m);DispatchMessageW(&m);}}}
#[cfg(test)]mod falcon_protocol_tests{use super::*;#[test]fn config_verified_not_broadened(){let c=config(&["CONFIG","8","220","1","-"]).unwrap();assert!(c.wgc&&c.skill&&c.path.is_empty());for s in [&["CONFIG","17","220","1","-"],&["CONFIG","8","99","1","-"],&["CONFIG","8","220","2","-"],&["CONFIG","8","220","1","00"],&["CONFIG","8","220","1","616263"]]{assert!(config(s).is_none())}}#[test]fn bound_and_unicode(){assert_eq!(hex("中文",4),"e4b8ad");assert_eq!(unhex("e4b8ad").unwrap(),"中");assert!(unhex("c345").is_none());assert!(read_line_limit(&mut &b"HELLO 1\r\n"[..],7).unwrap().is_some());assert!(read_line_limit(&mut &b"pwn"[..],3).is_err());assert!(read_line_limit(&mut &b"oversized\n"[..],3).is_err())}}
