//! Target identity, user configuration and OS hotkey registration.
//! Call current() only on foreground/configuration changes (never in WH_MOUSE_LL).
use crate::model::Target;
use std::{cell::RefCell,ffi::{OsStr,OsString},fs,io::{Read,Write},os::windows::ffi::{OsStrExt,OsStringExt},path::{Component,Path,PathBuf,Prefix},ptr, sync::atomic::{AtomicU64,Ordering}};
use windows_sys::Win32::{
    Foundation::{CloseHandle,HANDLE,HWND,POINT,RECT},
    Graphics::{Gdi::ClientToScreen,Dwm::{DwmGetWindowAttribute,DWMWA_CLOAKED}},
    Storage::FileSystem::{GetDriveTypeW,GetFileVersionInfoSizeW,GetFileVersionInfoW,MoveFileExW,VerQueryValueW,MOVEFILE_REPLACE_EXISTING,MOVEFILE_WRITE_THROUGH},
    Security::{GetTokenInformation,GetSidSubAuthorityCount,GetSidSubAuthority,IsValidSid,TOKEN_MANDATORY_LABEL,TOKEN_QUERY,TokenIntegrityLevel},
    System::Threading::{GetCurrentProcess,OpenProcess,OpenProcessToken,QueryFullProcessImageNameW,PROCESS_QUERY_LIMITED_INFORMATION},
    UI::{Input::KeyboardAndMouse::{RegisterHotKey,UnregisterHotKey,MOD_NOREPEAT},WindowsAndMessaging::{GetForegroundWindow,GetWindowThreadProcessId,GetClientRect,IsWindowVisible,IsIconic,GetCursorPos,GetCursorInfo,CURSORINFO,CURSOR_SHOWING,WindowFromPoint,IsChild,GetWindow,GW_HWNDPREV,GetWindowRect,GetWindowLongPtrW,GWL_EXSTYLE,WS_EX_LAYERED,WS_EX_TRANSPARENT,GetLayeredWindowAttributes,LWA_ALPHA}}
};
use std::ffi::c_void;
const EMODS:u32=3; const EKEY:u32=0x7A; // Ctrl + Alt + F11.
const EXE:&str="lifeafter.exe";
const LAYOUTS:[&str;6]=[r"bin\x64-a50\lifeafter.exe", r"bin\x64-a50-2\lifeafter.exe", r"bin\x64-a50-win7\lifeafter.exe", r"Documents\bin\x64\lifeafter.exe",r"Documents\bin\x64-2\lifeafter.exe",r"Documents\bin\x64-3\lifeafter.exe"];
const LIMIT:usize=96*1024; // enough for one Windows extended Unicode path.
fn wide(s:&OsStr)->Vec<u16>{s.encode_wide().chain(Some(0)).collect()}
fn winerr()->String{std::io::Error::last_os_error().to_string()}

#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Settings{pub cps:u32,pub hold:u32,pub mods:u32,pub key:u32,pub path:String,pub skill:bool,pub wgc:bool}
impl Default for Settings{fn default()->Self{ Self{cps:8,hold:220,mods:3,key:0x77,path:String::new(),skill:false,wgc:false} }}
impl Settings{
    fn structural(&self)->Result<(),String>{
        if !(2..=16).contains(&self.cps){return Err("连点频率应为每秒 2–16 次。".into())}
        if !(100..=600).contains(&self.hold){return Err("长按判定应为 100–600 毫秒。".into())}
        validate_chord(self.mods,self.key)?;
        if !self.path.is_empty() && !possible_image(Path::new(&self.path)){return Err("请选择本机游戏客户端 lifeafter.exe 的完整路径，不是登录器。".into())}
        Ok(())
    }
    pub fn validate(&self)->Result<(),String>{
        self.structural()?;
        if !self.path.is_empty() {
            let p=local_image_path(Path::new(&self.path)).ok_or("找不到所选的本机 lifeafter.exe。".to_string())?;
            if !is_lifeafter_image(&p){return Err("所选文件不是可识别的网易《明日之后》游戏客户端。".into())}
        }
        Ok(())
    }
    pub fn load()->Self{Self::path_to_config().and_then(|p|{
        let mut b=String::new();
        fs::File::open(p).ok()?.take((LIMIT+1) as u64).read_to_string(&mut b).ok()?;
        parse(&b)
    }).unwrap_or_default()}
    pub fn save(&self)->Result<(),String>{
        self.validate()?;
        let p=Self::path_to_config().ok_or("无法找到当前账户的本地配置目录。")?;
        self.save_to(&p).map_err(|e|format!("无法保存配置：{e}"))
    }
    fn path_to_config()->Option<PathBuf>{
        let root=PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        if !root.is_absolute(){return None}
        Some(root.join("LifeAfterClickAssistV18").join("settings.ini"))
    }
    fn save_to(&self,p:&Path)->std::io::Result<()>{
        static SEQ:AtomicU64=AtomicU64::new(0);
        let dir=p.parent().ok_or_else(||std::io::Error::new(std::io::ErrorKind::InvalidInput,"没有配置父目录"))?;
        fs::create_dir_all(dir)?;
        let tmp=dir.join(format!(".settings-{}-{}-{}.tmp",std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos(),SEQ.fetch_add(1,Ordering::Relaxed)));
        let mut f=fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        let result=(||{
            f.write_all(encode(self).as_bytes())?; f.sync_all()?; drop(f);
            let a=wide(tmp.as_os_str());let b=wide(p.as_os_str());
            if unsafe{MoveFileExW(a.as_ptr(),b.as_ptr(),MOVEFILE_REPLACE_EXISTING|MOVEFILE_WRITE_THROUGH)}==0{Err(std::io::Error::last_os_error())}else{Ok(())}
        })();
        if result.is_err(){let _=fs::remove_file(tmp);} // only our newly-created temp, never the user's old settings.
        result
    }
}
fn encode(s:&Settings)->String{format!("version=8\ncps={}\nhold={}\nmods={}\nkey={}\npath={}\nskill={}\nwgc={}\n",s.cps,s.hold,s.mods,s.key,s.path,u8::from(s.skill),u8::from(s.wgc))}
fn parse(v:&str)->Option<Settings>{
    if v.len()>LIMIT{return None} let mut s=Settings::default();let mut flags=0u32;
    for line in v.lines(){let(k,x)=line.split_once('=')?; let bit=match k{
        "version"=>{if x!="8"{return None}1},"cps"=>{s.cps=x.parse().ok()?;2},"hold"=>{s.hold=x.parse().ok()?;4},
        "mods"=>{s.mods=x.parse().ok()?;8},"key"=>{s.key=x.parse().ok()?;16},"path"=>{s.path=x.to_string();32},"skill"=>{s.skill=match x{"0"=>false,"1"=>true,_=>return None};64},"wgc"=>{s.wgc=match x{"0"=>false,"1"=>true,_=>return None};128},_=>return None};
        if flags&bit!=0{return None}flags|=bit;
    }
    // Keep an unavailable explicit path: falling back to auto would broaden matching.
    if flags==255&&s.structural().is_ok(){Some(s)}else{None}
}
fn validate_chord(m:u32,k:u32)->Result<(),String>{
    let function=(0x70..=0x87).contains(&k)&&k!=0x7B; // F12 reserved by Windows.
    let alpha=(0x30..=0x39).contains(&k)||(0x41..=0x5A).contains(&k);
    if m&!7!=0||(!function&&!(alpha&&(m&3!=0))){return Err("使用 F1–F11、F13–F24，或带 Ctrl / Alt 的单个字母或数字；可加入 Shift。".into())}
    if (m,k)==(EMODS,EKEY){return Err("Ctrl+Alt+F11 已保留为紧急停止键。".into())}
    if (m,k)==(1,0x73){return Err("Alt+F4 是系统关闭窗口快捷键，请换一个。".into())}
    Ok(())
}
fn possible_image(p:&Path)->bool{
    let Some(s)=p.to_str() else{return false};
    if s.is_empty()||s.encode_utf16().count()>32760||s.chars().any(char::is_control){return false}
    let mut c=p.components();let disk=matches!(c.next(),Some(Component::Prefix(v)) if matches!(v.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)));
    if !disk||!matches!(c.next(),Some(Component::RootDir)){return false}
    if !c.all(|x|matches!(x,Component::Normal(n) if n.to_str().is_some_and(|z|!z.contains(':')))){return false}
    p.file_name().and_then(|n|n.to_str()).is_some_and(|s|s.eq_ignore_ascii_case(EXE))
}
fn local_drive(p:&Path)->bool{
    let Some(Component::Prefix(v))=p.components().next() else{return false};
    let c=match v.kind(){Prefix::Disk(c)|Prefix::VerbatimDisk(c)=>c,_=>return false};
    let root=[c as u16,58,92,0]; matches!(unsafe{GetDriveTypeW(root.as_ptr())},2|3) // removable or fixed.
}
fn local_image_path(p:&Path)->Option<PathBuf>{
    if !possible_image(p)||!local_drive(p){return None}
    let c=p.canonicalize().ok()?;
    if possible_image(&c)&&local_drive(&c)&&c.is_file(){Some(c)}else{None}
}
fn same_path(a:&Path,b:&Path)->bool{a.as_os_str().to_string_lossy().eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())}
fn install_root(path:&Path)->Option<PathBuf>{
    for pattern in LAYOUTS{
        let mut cur=path; let mut matched=true;
        for seg in pattern.rsplit('\\'){
            if !cur.file_name().and_then(|x|x.to_str()).is_some_and(|n|n.eq_ignore_ascii_case(seg)){matched=false;break}
            cur=cur.parent()?;
        }
        if matched{return Some(cur.to_owned())}
    }
    None
}
fn pe_info_text(blob:&[u32],n:usize,leaf:&str)->Option<String>{
    let key=wide(OsStr::new(leaf));let mut po:*mut c_void=ptr::null_mut();let mut count=0;
    if unsafe{VerQueryValueW(blob.as_ptr().cast(),key.as_ptr(),&mut po,&mut count)}==0||po.is_null()||count==0{return None}
    let pos=(po as usize).checked_sub(blob.as_ptr() as usize)?;
    if (pos&1)!=0||pos.checked_add((count as usize).checked_mul(2)?)?>n{return None}
    let chars=unsafe{std::slice::from_raw_parts(po.cast::<u16>(),count as usize)};
    let z=chars.iter().position(|&x|x==0).unwrap_or(chars.len()); String::from_utf16(&chars[..z]).ok()
}
fn is_lifeafter_image(p:&Path)->bool{
    let file=wide(p.as_os_str());let sz=unsafe{GetFileVersionInfoSizeW(file.as_ptr(),ptr::null_mut())};
    if sz==0||sz>4*1024*1024{return false}
    let mut blob=vec![0u32;(sz as usize+3)/4];let n=sz as usize;
    if unsafe{GetFileVersionInfoW(file.as_ptr(),0,sz,blob.as_mut_ptr().cast())}==0{return false}
    let query=wide(OsStr::new(r"\VarFileInfo\Translation"));let mut ptab:*mut c_void=ptr::null_mut();let mut bytes=0;
    if unsafe{VerQueryValueW(blob.as_ptr().cast(),query.as_ptr(),&mut ptab,&mut bytes)}==0||ptab.is_null()||bytes<4||bytes%4!=0{return false}
    let Some(of)=(ptab as usize).checked_sub(blob.as_ptr() as usize)else{return false};
    if of&1!=0||of.checked_add(bytes as usize).is_none_or(|e|e>n){return false}
    let translations=unsafe{std::slice::from_raw_parts(ptab.cast::<u16>(),bytes as usize/2)};
    translations.chunks_exact(2).take(128).any(|l|{
        let strval=|k:&str|pe_info_text(&blob,n,&format!(r"\StringFileInfo\{:04x}{:04x}\{}",l[0],l[1],k)).unwrap_or_default();
        strval("OriginalFilename").eq_ignore_ascii_case(EXE)&&strval("ProductName").eq_ignore_ascii_case("LifeAfter")&&{
            let company=strval("CompanyName");company.to_ascii_lowercase().contains("netease")||company.contains("网易")
        }
    })
}
fn accepts(path:&Path,s:&Settings)->bool{
    let Some(c)=local_image_path(path)else{return false};
    let authorized=if !s.path.is_empty(){local_image_path(Path::new(&s.path)).is_some_and(|wanted|same_path(&wanted,&c))}
        else{install_root(&c).is_some_and(|root|root.join("mingrizhihou.exe").is_file())};
    authorized && is_lifeafter_image(&c)
}
pub fn current(s:&Settings)->Option<Target>{
    let hwnd=unsafe{GetForegroundWindow()}; if hwnd.is_null(){return None}
    let mut pid=0;if unsafe{GetWindowThreadProcessId(hwnd,&mut pid)}==0||pid==0{return None}
    let handle=unsafe{OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,pid)}; if handle.is_null(){return None}
    struct Own(windows_sys::Win32::Foundation::HANDLE);impl Drop for Own{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
    let handle=Own(handle);let mut buf=vec![0u16;32768];let mut n=buf.len() as u32;
    if unsafe{QueryFullProcessImageNameW(handle.0,0,buf.as_mut_ptr(),&mut n)}==0{return None}
    let p=PathBuf::from(OsString::from_wide(&buf[..n as usize]));
    if !accepts(&p,s){return None}
    let mut current_pid=0;
    if unsafe{GetForegroundWindow()}!=hwnd||unsafe{GetWindowThreadProcessId(hwnd,&mut current_pid)}==0||current_pid!=pid{return None}
    Some(Target(hwnd as usize,pid))
}



/// Coordinates in physical screen pixels, only after confirming the exact
/// visible foreground game window. Compute outside the low-level input hook.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct ClientBounds{pub left:i32,pub top:i32,pub right:i32,pub bottom:i32}
impl ClientBounds{
    pub fn contains(&self,x:i32,y:i32)->bool{x>=self.left&&x<self.right&&y>=self.top&&y<self.bottom}
    fn valid(self)->bool{self.right>self.left&&self.bottom>self.top}
    fn intersects(self,b:Self)->bool{self.left<b.right&&self.right>b.left&&self.top<b.bottom&&self.bottom>b.top}
    fn area(self)->i64{(i64::from(self.right)-i64::from(self.left)).saturating_mul(i64::from(self.bottom)-i64::from(self.top))}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum TargetBlock{
    InvalidTarget,NotForeground,ProcessChanged,HiddenOrMinimized,ClientGeometry,CursorUnavailable,CursorOutside,PointerNotGame,Changed,IntegrityUnavailable,
}
impl std::fmt::Display for TargetBlock{fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    f.write_str(match self{
      Self::InvalidTarget=>"未识别游戏目标",
      Self::NotForeground=>"游戏不在前台",
      Self::ProcessChanged=>"游戏窗口与进程身份已变化",
      Self::HiddenOrMinimized=>"游戏窗口不可见或已最小化",
      Self::ClientGeometry=>"游戏客户区坐标不可用",
      Self::CursorUnavailable=>"无法读取实际鼠标位置",
      Self::CursorOutside=>"鼠标不在游戏客户区",
      Self::PointerNotGame=>"当前鼠标落点不是游戏客户窗口（可能被其他窗口遮挡）",
      Self::Changed=>"游戏窗口或鼠标落点在检查期间已变化",
      Self::IntegrityUnavailable=>"无法确认标准输入所需的进程完整性级别",
    })
}}
impl std::error::Error for TargetBlock{}
unsafe fn identity(t:Target)->Result<HWND,TargetBlock>{
    let h=t.0 as HWND;
    if h.is_null()||t.1==0{return Err(TargetBlock::InvalidTarget)}
    if GetForegroundWindow()!=h{return Err(TargetBlock::NotForeground)}
    let mut id=0;
    if GetWindowThreadProcessId(h,&mut id)==0||id!=t.1{return Err(TargetBlock::ProcessChanged)}
    if IsWindowVisible(h)==0||IsIconic(h)!=0{return Err(TargetBlock::HiddenOrMinimized)}
    let mut cloaked=0u32;
    if DwmGetWindowAttribute(h,DWMWA_CLOAKED as u32,(&mut cloaked as *mut u32).cast(),4)>=0&&cloaked!=0{return Err(TargetBlock::HiddenOrMinimized)}
    Ok(h)
}
fn checked_geometry(t:Target)->Result<ClientBounds,TargetBlock>{unsafe{
    let h=identity(t)?;
    let mut cr=RECT::default();
    if GetClientRect(h,&mut cr)==0||cr.left!=0||cr.top!=0||cr.right<=0||cr.bottom<=0{return Err(TargetBlock::ClientGeometry)}
    let mut a=POINT{x:0,y:0};let mut b=POINT{x:cr.right,y:cr.bottom};
    if ClientToScreen(h,&mut a)==0||ClientToScreen(h,&mut b)==0||b.x<=a.x||b.y<=a.y{return Err(TargetBlock::ClientGeometry)}
    identity(t)?;
    Ok(ClientBounds{left:a.x,top:a.y,right:b.x,bottom:b.y})
}}
pub fn geometry(t:Target)->Option<ClientBounds>{checked_geometry(t).ok()}
fn single_point(p:POINT)->Option<ClientBounds>{Some(ClientBounds{left:p.x,top:p.y,right:p.x.checked_add(1)?,bottom:p.y.checked_add(1)?})}
fn crop_around(rect:ClientBounds,block:ClientBounds,p:POINT)->Option<ClientBounds>{
    if !rect.valid()||!rect.contains(p.x,p.y){return None}
    if !block.valid()||!rect.intersects(block){return Some(rect)}
    // If a hit-test verified a pass-through pixel despite overlapping window
    // geometry, that proves THIS pixel only, not neighboring coordinates.
    if block.contains(p.x,p.y){return single_point(p)}
    let candidates=[
       ClientBounds{right:rect.right.min(block.left),..rect},
       ClientBounds{left:rect.left.max(block.right),..rect},
       ClientBounds{bottom:rect.bottom.min(block.top),..rect},
       ClientBounds{top:rect.top.max(block.bottom),..rect},
    ];
    candidates.into_iter().filter(|v|v.valid()&&v.contains(p.x,p.y)&&!v.intersects(block)).max_by_key(|v|v.area())
}
unsafe fn hit_target(t:Target,p:POINT)->bool{
    let h=t.0 as HWND;
    let hit=WindowFromPoint(p);
    if hit.is_null(){return false}
    let mut id=0;
    GetWindowThreadProcessId(hit,&mut id)!=0&&id==t.1&&(hit==h||IsChild(h,hit)!=0)
}
unsafe fn known_nonblocking(h:HWND)->bool{
    if IsWindowVisible(h)==0||IsIconic(h)!=0{return true}
    let mut cloaked=0u32;
    if DwmGetWindowAttribute(h,DWMWA_CLOAKED as u32,(&mut cloaked as *mut u32).cast(),4)>=0&&cloaked!=0{return true}
    // WS_EX_TRANSPARENT alone is NOT proof of invisible/pass-through pixels.
    // Skip only a layered, click-through window whose actual constant alpha
    // has been positively established to be zero. Per-pixel/unknown opacity
    // remains a possible blocker.
    let ex=GetWindowLongPtrW(h,GWL_EXSTYLE)as u32;
    if ex&(WS_EX_LAYERED|WS_EX_TRANSPARENT)==(WS_EX_LAYERED|WS_EX_TRANSPARENT){
      let mut alpha=255u8;let mut flags=0u32;
      if GetLayeredWindowAttributes(h,ptr::null_mut(),&mut alpha,&mut flags)!=0&&flags&LWA_ALPHA!=0&&alpha==0{return true}
    }
    false
}
unsafe fn safe_bounds(t:Target,client:ClientBounds,p:POINT)->Option<ClientBounds>{
    let mut safe=client;
    let mut above=t.0 as HWND;
    // Inspect geometry only; no DC, title, UI content, or interaction with
    // other processes. Finite enumeration and exact-point fallback when
    // geometry cannot prove a larger region.
    for _ in 0..128{
      let h=GetWindow(above,GW_HWNDPREV);
      if h.is_null(){return Some(safe)}
      if h==above||h==t.0 as HWND{return single_point(p)}
      above=h;
      if known_nonblocking(h){continue}
      let mut id=0;
      if GetWindowThreadProcessId(h,&mut id)==0||id==0{return single_point(p)}
      // Even same-game-process top-level overlays need not be children of the
      // selected game HWND. Only the verified client/child hit can authorize.
      let mut r=RECT::default();
      if GetWindowRect(h,&mut r)==0{return single_point(p)}
      let block=ClientBounds{left:r.left,top:r.top,right:r.right,bottom:r.bottom};
      safe=crop_around(safe,block,p)?;
    }
    single_point(p)
}
/// Snapshot of a verified current game hit and a bounded region not overlapped
/// by known visible blocking windows. Cursor hidden is diagnostic only: games
/// often hide the cursor while accepting ordinary mouse input.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct TargetSample{pub client:ClientBounds,pub safe:ClientBounds,pub x:i32,pub y:i32,pub cursor_visible:bool}
// A one-pixel hit under a transparent overlay cannot authorize its
// neighbours. Replace it with the latest independently verified point.
fn aim_bounds(client:ClientBounds,old:ClientBounds,p:POINT,hit:bool)->Result<ClientBounds,TargetBlock>{
    if !client.contains(p.x,p.y){return Err(TargetBlock::CursorOutside)}
    if !hit{return Err(TargetBlock::PointerNotGame)}
    if old.contains(p.x,p.y){Ok(old)}else{single_point(p).ok_or(TargetBlock::ClientGeometry)}
}
pub fn sample(t:Target)->Result<TargetSample,TargetBlock>{sample_mode(t,false)}
// During an admitted gesture authorize only the verified pixel. A changed
// event position still needs live_event_hit, never an expanded permission.
pub fn sample_aim(t:Target)->Result<TargetSample,TargetBlock>{sample_mode(t,true)}
fn sample_mode(t:Target,aim:bool)->Result<TargetSample,TargetBlock>{unsafe{
    let client=checked_geometry(t)?;
    let mut p=POINT::default();
    if GetCursorPos(&mut p)==0{return Err(TargetBlock::CursorUnavailable)}
    if !client.contains(p.x,p.y){return Err(TargetBlock::CursorOutside)}
    if !hit_target(t,p){return Err(TargetBlock::PointerNotGame)}
    let safe=if aim{single_point(p)}else{safe_bounds(t,client,p)}.ok_or(TargetBlock::ClientGeometry)?;
    let mut cursor=CURSORINFO{cbSize:std::mem::size_of::<CURSORINFO>() as u32,..Default::default()};
    let cursor_visible=!aim&&GetCursorInfo(&mut cursor)!=0&&cursor.flags&CURSOR_SHOWING!=0;
    // No stale authorization after move, focus switch, target resize, or
    // hit-test change; callers retry on their dedicated output worker.
    let mut latest=POINT::default();
    if GetCursorPos(&mut latest)==0{return Err(TargetBlock::CursorUnavailable)}
    if checked_geometry(t)!=Ok(client){return Err(TargetBlock::Changed)}
    let safe=aim_bounds(client,safe,latest,client.contains(latest.x,latest.y)&&hit_target(t,latest))?;
    identity(t)?;
    Ok(TargetSample{client,safe,x:latest.x,y:latest.y,cursor_visible})
}}
/// The resulting rectangle is the *permission* rectangle, not the entire client.
pub fn eligibility(t:Target)->Result<ClientBounds,TargetBlock>{sample(t).map(|s|s.safe)}
/// Revalidate immediately before submitting a positive synthetic event. Call
/// only off the hook thread: WindowFromPoint can involve window hit testing.
pub fn point_allowed(t:Target,bounds:ClientBounds,x:i32,y:i32)->bool{unsafe{
    let Ok(client)=checked_geometry(t)else{return false};
    if !bounds.contains(x,y)||!client.contains(x,y){return false}
    let p=POINT{x,y};let mut actual=POINT::default();
    if GetCursorPos(&mut actual)==0||!bounds.contains(actual.x,actual.y)||!client.contains(actual.x,actual.y){return false}
    if !hit_target(t,p)||!hit_target(t,actual){return false}
    let mut after=POINT::default();
    GetCursorPos(&mut after)!=0&&bounds.contains(after.x,after.y)&&client.contains(after.x,after.y)
        &&hit_target(t,after)&&checked_geometry(t)==Ok(client)
}}


/// Standard Windows SendInput is subject to UIPI. Query only the public
/// integrity RID (not identity, privileges, session credentials or token data).
/// Cache outside the hook by validated foreground PID/epoch; no elevation.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct IntegrityPair{pub current:u32,pub target:u32}
impl IntegrityPair{pub fn permits_standard_input(&self)->bool{self.current>=self.target}}
unsafe fn integrity_rid(process:HANDLE)->Option<u32>{
    if process.is_null(){return None}
    struct Token(HANDLE);
    impl Drop for Token{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
    let mut raw:HANDLE=ptr::null_mut();
    if OpenProcessToken(process,TOKEN_QUERY,&mut raw)==0||raw.is_null(){return None}
    let token=Token(raw);let mut len=0u32;
    GetTokenInformation(token.0,TokenIntegrityLevel,ptr::null_mut(),0,&mut len);
    if len<std::mem::size_of::<TOKEN_MANDATORY_LABEL>()as u32||len>4096{return None}
    // Vec<usize> provides pointer alignment required by TOKEN_MANDATORY_LABEL.
    let word=std::mem::size_of::<usize>();
    let mut buf=vec![0usize;(len as usize+word-1)/word];
    let mut actual=0;
    if GetTokenInformation(token.0,TokenIntegrityLevel,buf.as_mut_ptr().cast(),len,&mut actual)==0||
       actual>len||actual<std::mem::size_of::<TOKEN_MANDATORY_LABEL>()as u32{return None}
    let label=&*(buf.as_ptr().cast::<TOKEN_MANDATORY_LABEL>());
    let sid=label.Label.Sid;if sid.is_null(){return None}
    let base=buf.as_ptr()as usize;let start=(sid as usize).checked_sub(base)?;
    // Bounds check the SID header and complete sub-authority list before
    // passing it to SID helpers. Retain only the last mandatory integrity RID.
    if start.checked_add(8)?>actual as usize{return None}
    let count=*((sid as *const u8).add(1))as usize;
    if count==0||start.checked_add(8+4*count)?>actual as usize||IsValidSid(sid)==0{return None}
    let c=GetSidSubAuthorityCount(sid);
    if c.is_null()||*c as usize!=count{return None}
    let rid=GetSidSubAuthority(sid,(count-1)as u32);
    if rid.is_null(){None}else{Some(*rid)}
}
pub fn integrity_status(t:Target)->Result<IntegrityPair,TargetBlock>{unsafe{
    identity(t)?;
    struct Process(HANDLE);impl Drop for Process{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}
    let h=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION,0,t.1);
    if h.is_null(){return Err(TargetBlock::IntegrityUnavailable)}
    let p=Process(h);
    let current=integrity_rid(GetCurrentProcess()).ok_or(TargetBlock::IntegrityUnavailable)?;
    let target=integrity_rid(p.0).ok_or(TargetBlock::IntegrityUnavailable)?;
    identity(t)?;
    Ok(IntegrityPair{current,target})
}}

#[derive(Default)]struct Keys{hwnd:usize,active:Option<(i32,u32,u32)>}
thread_local!{static KEYS:RefCell<Keys>=RefCell::new(Keys::default());}
trait HotOps{fn add(&mut self,id:i32,mods:u32,key:u32)->Result<(),String>;fn del(&mut self,id:i32)->Result<(),String>;}
struct SystemOps(HWND);
impl HotOps for SystemOps{
    fn add(&mut self,id:i32,mods:u32,key:u32)->Result<(),String>{if unsafe{RegisterHotKey(self.0,id,mods|MOD_NOREPEAT,key)}!=0{Ok(())}else{Err(winerr())}}
    fn del(&mut self,id:i32)->Result<(),String>{if unsafe{UnregisterHotKey(self.0,id)}!=0{Ok(())}else{Err(winerr())}}
}
impl Keys{
    fn apply(&mut self,hw:usize,s:&Settings,ops:&mut impl HotOps)->Result<(),String>{
        validate_chord(s.mods,s.key)?;
        if hw==0 || (self.hwnd!=0&&self.hwnd!=hw){return Err("快捷键必须在同一工具窗口注册。".into())}

        if self.active.is_some_and(|(_,m,k)|(m,k)==(s.mods,s.key)){return Ok(())}
        let id=if self.active.is_some_and(|(id,_,_)|id==1){3}else{1};
        ops.add(id,s.mods,s.key).map_err(|e|format!("启停快捷键不可用，可能已被占用；请换一个组合。({e})"))?;
        if let Some((old,_,_))=self.active{
            if let Err(e)=ops.del(old){let _=ops.del(id);return Err(format!("无法切换快捷键，原键仍有效。({e})"))}
        }
        self.hwnd=hw;self.active=Some((id,s.mods,s.key));Ok(())
    }
    fn matches(&self,h:usize,id:usize,lp:isize)->bool{
        self.hwnd==h&&self.active.is_some_and(|(i,m,k)|i as usize==id&&((lp as usize&0xffff)as u32&!MOD_NOREPEAT)==m&&((lp as usize>>16)&0xffff)as u32==k)
    }
}
pub fn register(h:HWND,s:&Settings)->Result<(),String>{KEYS.with(|state|state.borrow_mut().apply(h as usize,s,&mut SystemOps(h)))}
pub fn is_toggle(h:HWND,id:usize,lparam:isize)->bool{KEYS.with(|s|s.borrow().matches(h as usize,id,lparam))}
pub fn unregister(h:HWND){KEYS.with(|state|{let mut s=state.borrow_mut();if !h.is_null()&&s.hwnd==h as usize{
    if let Some((id,_,_))=s.active{let _=SystemOps(h).del(id);}

    *s=Keys::default();
}})}
#[cfg(test)] mod tests{
    use super::*;
    #[test] fn relative_layouts_match_only_six(){for x in LAYOUTS{let root=Path::new(r"D:\OtherRoot");assert_eq!(install_root(&root.join(x)).as_deref(),Some(root));}
        assert!(install_root(Path::new(r"E:\foo\lifeafter.exe")).is_none());assert!(install_root(Path::new(r"E:\r\bin\x64-a50\mrzh_launcher.exe")).is_none());
        assert!(install_root(Path::new(r"E:\r\Documents\bin\x64-2\lifeafter.exe.old")).is_none());}
    #[test]fn manual_path_requires_local_absolute_image(){for p in [r"C:\d\LIFEAFTER.EXE",r"\\?\E:\游戏\lifeafter.exe"]{assert!(possible_image(Path::new(p)),"{p}")}
        for p in [r"lifeafter.exe",r"X:lifeafter.exe",r"C:\r\..\bin\lifeafter.exe",r"\\server\share\lifeafter.exe",r"\\?\UNC\server\share\lifeafter.exe",r"C:\r\foo:evil\lifeafter.exe",r"C:\r\mingrizhihou.exe"]{assert!(!possible_image(Path::new(p)),"{p}");}}
    #[test]fn prefs_round_trip_and_keep_missing_chosen_target(){let s=Settings{path:r"Z:\无此目录\lifeafter.exe".into(),..Default::default()};assert_eq!(parse(&encode(&s)),Some(s));}
    #[test]fn bad_settings_refused(){let f=encode(&Settings::default()); for v in [f.replace("version=8","version=2"),f.replace("hold=220","hold=0"),f.replace("cps=8","cps=999"),f.replace("mods=3","mods=8"),format!("{f}key=119\n"),f.replace("path=","path=X:\n")]{assert!(parse(&v).is_none(),"{v}");}}
    #[test]fn hotkey_policy(){assert!(validate_chord(3,0x77).is_ok());assert!(validate_chord(0,0x70).is_ok());assert!(validate_chord(2,0x41).is_ok());for (m,k) in [(0,0x41),(4,0x32),(3,0x7a),(0,0x7b),(8,0x41),(1,0x73)]{assert!(validate_chord(m,k).is_err())}}
    #[derive(Default)]struct Fake{active:Vec<(i32,u32,u32)>,fail:Option<(u32,u32)>}
    impl HotOps for Fake{fn add(&mut self,id:i32,m:u32,k:u32)->Result<(),String>{if self.fail==Some((m,k)){return Err("busy".into())} self.active.push((id,m,k));Ok(())}
        fn del(&mut self,id:i32)->Result<(),String>{self.active.retain(|v|v.0!=id);Ok(())}}
    #[test]fn ui_registers_toggle_only_emergency_is_other_thread(){let mut keys=Keys::default();let mut os=Fake::default();let s=Settings::default();keys.apply(1,&s,&mut os).unwrap();assert_eq!(os.active,vec![(1,s.mods,s.key)]);assert!(!keys.matches(1,2,((EKEY<<16)|EMODS)as isize));}
    #[test]fn initial_toggle_conflict_does_not_set_active_identity(){let mut keys=Keys::default();let s=Settings::default();let mut os=Fake{fail:Some((s.mods,s.key)),..Default::default()};assert!(keys.apply(1,&s,&mut os).is_err());assert!(keys.active.is_none());assert_eq!(keys.hwnd,0);assert!(os.active.is_empty());}

    #[test]fn corner_overlay_preserves_main_safe_area(){
       let client=ClientBounds{left:0,top:0,right:1600,bottom:900};let p=POINT{x:800,y:450};
       let corner=ClientBounds{left:0,top:0,right:150,bottom:140};let safe=crop_around(client,corner,p).unwrap();
       assert!(safe.contains(800,450));assert!(safe.area()>client.area()/2);assert!(!safe.intersects(corner));
       let off=ClientBounds{left:1600,top:0,right:1620,bottom:900};assert_eq!(crop_around(client,off,p),Some(client));
    }
    #[test]fn verified_transparent_hit_never_authorizes_neighbor(){
       let client=ClientBounds{left:0,top:0,right:1600,bottom:900};let p=POINT{x:50,y:60};
       let obstacle=ClientBounds{left:0,top:0,right:150,bottom:140};let safe=crop_around(client,obstacle,p).unwrap();
       assert_eq!(safe,ClientBounds{left:50,top:60,right:51,bottom:61});assert!(!safe.contains(51,60));
    }
    #[test]fn sequential_overlays_exclude_both_and_keep_point(){
       let client=ClientBounds{left:-800,top:50,right:1000,bottom:1050};let p=POINT{x:100,y:500};
       let a=ClientBounds{left:-800,top:50,right:-400,bottom:450};
       let b=ClientBounds{left:700,top:300,right:1000,bottom:650};
       let safe=crop_around(crop_around(client,a,p).unwrap(),b,p).unwrap();
       assert!(safe.contains(p.x,p.y));assert!(!safe.intersects(a));assert!(!safe.intersects(b));
       assert!(crop_around(client,a,POINT{x:-900,y:500}).is_none());
    }

    #[test]fn medium_to_high_integrity_not_authorized(){assert!(!IntegrityPair{current:0x2000,target:0x3000}.permits_standard_input());assert!(IntegrityPair{current:0x3000,target:0x3000}.permits_standard_input());assert_eq!(integrity_status(Target(0,0)),Err(TargetBlock::InvalidTarget));}

    #[test]fn invalid_target_denied_without_cursor_or_hit_query(){assert_eq!(sample_aim(Target(0,0)),Err(TargetBlock::InvalidTarget));assert_eq!(eligibility(Target(0,0)),Err(TargetBlock::InvalidTarget));assert!(!point_allowed(Target(0,0),ClientBounds{left:0,top:0,right:2,bottom:2},0,0));}

    #[test]fn foreground_geometry_invalid_never_accepted(){assert!(geometry(Target(0,0)).is_none());let r=ClientBounds{left:-100,top:5,right:100,bottom:75};assert!(r.contains(-100,5));assert!(!r.contains(100,5));assert!(!r.contains(0,75));}

    #[test]fn rebind_failure_preserves_old_shortcut(){let mut keys=Keys::default();let mut os=Fake::default();let s=Settings::default();assert!(keys.apply(22,&s,&mut os).is_ok());
        let changed=Settings{key:0x78,..s.clone()};os.fail=Some((3,0x78));assert!(keys.apply(22,&changed,&mut os).is_err());assert_eq!(keys.active,Some((1,3,0x77)));assert_eq!(os.active.len(),1);}
    #[test]fn successful_swap_rejects_old_queued_messages(){let mut keys=Keys::default();let mut os=Fake::default();let s=Settings::default();keys.apply(22,&s,&mut os).unwrap();
        let changed=Settings{key:0x78,..s.clone()};keys.apply(22,&changed,&mut os).unwrap();assert!(keys.matches(22,3,((0x78<<16)|3)as isize)); assert!(!keys.matches(22,1,((0x77<<16)|3)as isize));assert!(!keys.matches(23,3,((0x78<<16)|3)as isize));
        keys.apply(22,&s,&mut os).unwrap();assert!(keys.matches(22,1,((0x77<<16)|3)as isize));assert_eq!(os.active.len(),1);}
    #[test]fn unrelated_program_is_not_a_game(){let p=std::env::current_exe().unwrap();assert!(!accepts(&p,&Settings::default()));}
}

#[cfg(test)]mod skill_prefs{use super::*;
#[test]fn skill_prefs_default_off_and_roundtrip(){let mut s=Settings::default();assert!(!s.skill&&!s.wgc);s.skill=true;s.wgc=true;assert_eq!(parse(&encode(&s)),Some(s.clone()));assert!(parse(&encode(&s).replace("skill=1","skill=2")).is_none());assert!(parse(&encode(&s).replace("skill=1\n","")).is_none());assert!(parse(&encode(&s).replace("wgc=1","wgc=2")).is_none());assert!(parse(&encode(&s).replace("wgc=1\n","")).is_none());}
}

#[cfg(test)]
mod aim_tests{
 use super::*;
 #[test]fn moving_across_a_single_pixel_permission_rechecks_every_hit(){
  let client=ClientBounds{left:0,top:0,right:1600,bottom:900};
  let mut safe=single_point(POINT{x:800,y:450}).unwrap();
  for n in 1..=2000{
   let p=POINT{x:100+(n*37)%1400,y:50+(n*17)%800};
   assert!(!safe.contains(p.x,p.y));
   assert_eq!(aim_bounds(client,safe,p,false),Err(TargetBlock::PointerNotGame));
   safe=aim_bounds(client,safe,p,true).unwrap();
   assert_eq!(safe.area(),1);assert!(safe.contains(p.x,p.y));
  }
  assert_eq!(aim_bounds(client,safe,POINT{x:1600,y:450},true),Err(TargetBlock::CursorOutside));
 }
}
