//! Native, event-driven presentation. This module neither registers input hooks nor sends input.
use crate::target::Settings;
use std::{cell::RefCell, ptr::{null,null_mut}};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, System::LibraryLoader::GetModuleHandleW, UI::{Controls::{Dialogs::*, SetWindowTheme, DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED, ODT_BUTTON}, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*}};

pub const TOGGLE:i32=101; pub const APPLY:i32=102; pub const BROWSE:i32=103; pub const AUTO:i32=104; pub const DIAG:i32=105;
const CPS:i32=201; const HOLD:i32=202; const MODS:i32=203; const KEY:i32=204; const PATH:i32=205; pub const SKILL:i32=206; const VISION_RECORD:i32=207; pub const CAPTURE_BACKEND:i32=208;
const IDS:[i32;13]=[TOGGLE,CPS,HOLD,MODS,KEY,PATH,BROWSE,AUTO,SKILL,CAPTURE_BACKEND,DIAG,VISION_RECORD,APPLY];
const FILL:u32=0xF5F7FA; const CARD:u32=0xFFFFFF; const INK:u32=0x1A2734;
const SUB:u32=0x465A6C; const SOFT:u32=0x53697B; const EDGE:u32=0xD6E0E8; const ACCENT:u32=0x06659F;
const MOD_LIST:[(u32,&str);8]=[(0,"无修饰键"),(2,"Ctrl"),(1,"Alt"),(4,"Shift"),(3,"Ctrl + Alt"),(6,"Ctrl + Shift"),(5,"Alt + Shift"),(7,"Ctrl + Alt + Shift")];
#[derive(Default)]
struct View { enabled:bool, target:bool, detail:String, path:String, skill_applied:bool, backend_applied:bool, skill_detail:String, hook_detail:String, input_diag:String, vision_diag:String, diagnostic_only:bool, dpi:i32, fonts:[isize;5] }
thread_local!{static VIEW:RefCell<View>=RefCell::new(View::default());}
fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(std::iter::once(0)).collect()}
fn color(c:u32)->u32 { ((c>>16)&255) | (c&0xff00) | ((c&255)<<16) }
fn keys()->impl Iterator<Item=u32>{(0x70..0x7b).chain(0x7c..=0x87).chain(0x41..=0x5a).chain(0x30..=0x39)}
fn keyname(k:u32)->String{if (0x70..=0x87).contains(&k){format!("F{}",k-0x70+1)}else{char::from_u32(k).unwrap_or('?').to_string()}}
#[derive(Copy,Clone)] struct Metrics{dpi:i32,w:i32}
impl Metrics{
fn d(self,v:i32)->i32{(v*self.dpi+48)/96}
fn r(self,x:i32,y:i32,w:i32,h:i32)->RECT{RECT{left:self.d(x),top:self.d(y),right:self.d(x+w),bottom:self.d(y+h)}}
unsafe fn from(h:HWND)->Self{let mut r=RECT::default();GetClientRect(h,&mut r);let dpi=GetDpiForWindow(h).max(96)as i32;
let fit=dpi.min((r.right.max(1)*96/540).max(60)).min((r.bottom.max(1)*96/832).max(60)); Self{dpi:fit,w:(r.right*96+fit/2)/fit}}
}
unsafe fn item(h:HWND,id:i32)->HWND {GetDlgItem(h,id)}
unsafe fn settext(h:HWND,s:&str){if !h.is_null(){SetWindowTextW(h,wide(s).as_ptr());}}
unsafe fn gettext(h:HWND)->String{if h.is_null(){return String::new()}let n=GetWindowTextLengthW(h).clamp(0,32766);let mut b=vec![0u16;(n+1)as usize];let len=GetWindowTextW(h,b.as_mut_ptr(),n+1);String::from_utf16_lossy(&b[..len.max(0)as usize])}
unsafe fn child(h:HWND,id:i32,class:&str,t:&str,style:u32,ex:u32)->HWND{CreateWindowExW(ex,wide(class).as_ptr(),wide(t).as_ptr(),WS_CHILD|WS_VISIBLE|style,0,0,1,1,h,id as usize as HMENU,GetModuleHandleW(null()),null())}
unsafe fn combo_add(h:HWND,t:&str){SendMessageW(h,CB_ADDSTRING,0,wide(t).as_ptr()as isize);}
unsafe fn upd_font(h:HWND,m:Metrics){if VIEW.with(|v|v.borrow().dpi==m.dpi){return}
let mut fonts=[0isize;5];for(i,(sz,wt))in[(13,400),(15,400),(16,600),(28,650),(12,400)].into_iter().enumerate(){
 fonts[i]=CreateFontW(-m.d(sz),0,0,0,wt,0,0,0,DEFAULT_CHARSET as u32,0,0,CLEARTYPE_QUALITY as u32,0,wide("Microsoft YaHei UI").as_ptr())as isize;}
let old=VIEW.with(|v|{let mut b=v.borrow_mut();b.dpi=m.dpi;std::mem::replace(&mut b.fonts,fonts)});
for id in IDS{let c=item(h,id);if !c.is_null(){SendMessageW(c,WM_SETFONT,fonts[if id==VISION_RECORD{4}else{0}]as usize,1);}}
for f in old {if f!=0{DeleteObject(f as HGDIOBJ);}}}
pub unsafe fn init(h:HWND,s:&Settings){
child(h,TOGGLE,"BUTTON","启用连点",WS_TABSTOP|BS_OWNERDRAW as u32,0);
for(id,cap)in[(CPS,"连点频率"),(HOLD,"长按时间")]{let c=child(h,id,"EDIT","",WS_TABSTOP|(ES_NUMBER|ES_CENTER|ES_AUTOHSCROLL)as u32,WS_EX_CLIENTEDGE);SendMessageW(c,0x00C5,4,0); let _=cap;}
for id in [MODS,KEY]{let c=child(h,id,"COMBOBOX","",WS_TABSTOP|WS_VSCROLL|(CBS_DROPDOWNLIST|CBS_HASSTRINGS)as u32,0);SetWindowTheme(c,wide("Explorer").as_ptr(),null());}
for(_,n)in MOD_LIST{combo_add(item(h,MODS),n)}for k in keys(){combo_add(item(h,KEY),&keyname(k))}
child(h,PATH,"EDIT","",WS_TABSTOP|(ES_READONLY|ES_AUTOHSCROLL)as u32,0);
for(id,cap)in[(BROWSE,"选择文件…"),(AUTO,"自动识别")]{child(h,id,"BUTTON",cap,WS_TABSTOP|BS_OWNERDRAW as u32,0);}
let c=child(h,SKILL,"BUTTON","技能时长按",WS_TABSTOP|BS_AUTOCHECKBOX as u32,0);
SetWindowTheme(c,wide("Explorer").as_ptr(),null());
let backend=child(h,CAPTURE_BACKEND,"COMBOBOX","",WS_TABSTOP|WS_VSCROLL|(CBS_DROPDOWNLIST|CBS_HASSTRINGS)as u32,0);
SetWindowTheme(backend,wide("Explorer").as_ptr(),null());
combo_add(backend,"GDI · 现有客户区采集");
combo_add(backend,"WGC · 实验性目标窗口（需实机复验）");
SendMessageW(backend,CB_SETCURSEL,0,0);
child(h,DIAG,"BUTTON","仅视觉诊断（不连点）",WS_TABSTOP|BS_OWNERDRAW as u32,0);
child(h,VISION_RECORD,"EDIT","尚无实际目标记录；仅视觉诊断可检查采集来源及拒绝阶段。缺帧、恢复及取消记录将在映射期间统计。",WS_TABSTOP|WS_VSCROLL|(ES_MULTILINE|ES_READONLY|ES_AUTOVSCROLL|ES_NOHIDESEL)as u32,0);
child(h,APPLY,"BUTTON","保存设置",WS_TABSTOP|BS_OWNERDRAW as u32,0);
put(h,s);layout(h);
}
pub unsafe fn layout(h:HWND){let m=Metrics::from(h);let w=m.w;upd_font(h,m);
for(id,x,y,cw,ch) in [(TOGGLE,w-156,114,116,36),(CPS,130,227,64,27),(HOLD,w-142,227,64,27),
(MODS,130,284,158,248),(KEY,306,284,90,248),(PATH,43,414,(w-276).max(170),24),
(BROWSE,w-213,404,90,34),(AUTO,w-113,404,75,34),(SKILL,w-182,470,142,30),(CAPTURE_BACKEND,130,497,w-172,128),(DIAG,w-202,615,162,28),(VISION_RECORD,42,643,w-84,51),(APPLY,w-140,761,116,36)]{
let c=item(h,id);if !c.is_null(){SetWindowPos(c,null_mut(),m.d(x),m.d(y),m.d(cw),m.d(ch),SWP_NOZORDER|SWP_NOACTIVATE);}}
InvalidateRect(h,null(),0);}
pub unsafe fn status(h:HWND,enabled:bool,target:bool,detail:&str){
let (changed,newbtn)=VIEW.with(|v|{let mut b=v.borrow_mut();let newbtn=b.enabled!=enabled;let changed=newbtn||b.target!=target||b.detail!=detail;
if changed{if b.enabled!=enabled || b.target!=target{b.hook_detail.clear(); b.skill_detail.clear();} b.enabled=enabled;b.target=target;b.detail=detail.to_owned();}(changed,newbtn)});
if changed{if newbtn{settext(item(h,TOGGLE),if enabled{"停用连点"}else{"启用连点"});}InvalidateRect(h,null(),0);}}
/// A status update from the main UI thread. Never accesses or controls the input hook.
pub unsafe fn hook_status(h:HWND,text:&str){let changed=VIEW.with(|v|{let mut b=v.borrow_mut();if b.hook_detail==text{false}else{b.hook_detail=text.to_owned();true}});
if changed{let m=Metrics::from(h);let r=m.r(24,102,m.w-48,66);InvalidateRect(h,&r,0);}}
/// Scheduler counters only. Their delivery does not assert game acceptance.
pub unsafe fn input_diagnostic(h:HWND,text:&str){let changed=VIEW.with(|v|{let mut b=v.borrow_mut();if b.input_diag==text{false}else{b.input_diag=text.to_owned();true}});
if changed{let m=Metrics::from(h);let r=m.r(24,697,m.w-48,59);InvalidateRect(h,&r,0);}}
/// Last actual target sample/decision. Empty updates are deliberately ignored.
pub unsafe fn vision_diagnostic(h:HWND,text:&str){if text.trim().is_empty(){return}let changed=VIEW.with(|v|{let mut b=v.borrow_mut();if b.vision_diag==text{false}else{b.vision_diag=text.to_owned();true}});
if changed{let crlf=text.replace("\r\n","\n").replace("\n","\r\n");settext(item(h,VISION_RECORD),&crlf);let m=Metrics::from(h);let r=m.r(24,608,m.w-48,86);InvalidateRect(h,&r,0);}}
/// Pure presentation; only a driver-confirmed mode changes this flag.
pub unsafe fn diagnostic_mode(h:HWND,on:bool){let changed=VIEW.with(|v|{let mut b=v.borrow_mut();if b.diagnostic_only==on{false}else{b.diagnostic_only=on;b.skill_detail.clear();true}});
if changed{settext(item(h,DIAG),if on{"停止视觉诊断"}else{"仅视觉诊断（不连点）"});EnableWindow(item(h,TOGGLE),if on{0}else{1});InvalidateRect(h,null(),0);}}
pub unsafe fn put(h:HWND,s:&Settings){
settext(item(h,CPS),&s.cps.to_string());settext(item(h,HOLD),&s.hold.to_string());
let im=MOD_LIST.iter().position(|(m,_)|*m==s.mods&7).unwrap_or(0);let ik=keys().position(|k|k==s.key).unwrap_or(7);
SendMessageW(item(h,MODS),CB_SETCURSEL,im,0);SendMessageW(item(h,KEY),CB_SETCURSEL,ik,0);set_path(h,&s.path);
VIEW.with(|v|{let mut b=v.borrow_mut(); if b.skill_applied!=s.skill||b.backend_applied!=s.wgc{b.skill_detail.clear();b.hook_detail.clear();} b.skill_applied=s.skill;b.backend_applied=s.wgc;});
SendMessageW(item(h,SKILL),BM_SETCHECK,if s.skill{1}else{0},0);
SendMessageW(item(h,CAPTURE_BACKEND),CB_SETCURSEL,if s.wgc{1}else{0},0);
InvalidateRect(h,null(),0);}
pub unsafe fn skill_changed(h:HWND){let m=Metrics::from(h);let r=m.r(24,462,m.w-48,142);InvalidateRect(h,&r,0);}
pub unsafe fn backend_changed(h:HWND){skill_changed(h);}
pub unsafe fn skill_status(h:HWND,text:&str){let changed=VIEW.with(|v|{let mut b=v.borrow_mut();if b.skill_detail==text{false}else{b.skill_detail=text.to_owned();true}});
if changed{skill_changed(h);}}
pub unsafe fn set_path(h:HWND,path:&str){VIEW.with(|v|v.borrow_mut().path=path.to_owned());settext(item(h,PATH),if path.is_empty(){"自动识别 lifeafter.exe"}else{path});InvalidateRect(h,null(),0);}
pub unsafe fn clear_path(h:HWND){set_path(h,"");}
pub unsafe fn read(h:HWND)->Result<Settings,String>{
let cps=gettext(item(h,CPS)).trim().parse::<u32>().ok().filter(|n|(2..=16).contains(n)).ok_or("连点频率需要填 2 至 16 的整数。")?;
let hold=gettext(item(h,HOLD)).trim().parse::<u32>().ok().filter(|n|(100..=600).contains(n)).ok_or("长按时间需要填 100 至 600 毫秒。")?;
let mi=SendMessageW(item(h,MODS),CB_GETCURSEL,0,0);let ki=SendMessageW(item(h,KEY),CB_GETCURSEL,0,0);if mi<0||ki<0{return Err("请选择完整的开关快捷键。".into())}
let mods=MOD_LIST.get(mi as usize).ok_or("修饰键无效。")?.0;let key=keys().nth(ki as usize).ok_or("快捷键无效。")?;
if key<0x70 && mods&3==0{return Err("字母或数字快捷键至少需要搭配 Ctrl 或 Alt。".into())}
if key==0x7a&&mods==3{return Err("Ctrl + Alt + F11 是紧急停用键，请选择其他快捷键。".into())}
let bi=SendMessageW(item(h,CAPTURE_BACKEND),CB_GETCURSEL,0,0);if bi!=0&&bi!=1{return Err("请选择有效的视觉采集方式。".into())}
Ok(Settings{cps,hold,mods,key,path:VIEW.with(|v|v.borrow().path.clone()),skill:SendMessageW(item(h,SKILL),BM_GETCHECK,0,0)==1,wgc:bi==1})}
pub unsafe fn choose(h:HWND,current:&Settings)->Option<String>{
let title=wide("选择明日之后游戏客户端 lifeafter.exe");let filter:Vec<u16>="游戏客户端 (lifeafter.exe)\0lifeafter.exe\0\0".encode_utf16().collect();
let source=std::path::Path::new(&current.path);let dir=source.parent().and_then(|p|p.to_str()).map(wide);
let mut buffer=vec![0u16;32768];let mut ofn:OPENFILENAMEW=std::mem::zeroed();ofn.lStructSize=std::mem::size_of::<OPENFILENAMEW>()as u32;ofn.hwndOwner=h;ofn.lpstrTitle=title.as_ptr();ofn.lpstrFilter=filter.as_ptr();ofn.nFilterIndex=1;ofn.lpstrFile=buffer.as_mut_ptr();ofn.nMaxFile=buffer.len()as u32;ofn.lpstrInitialDir=dir.as_ref().map_or(null(),|p|p.as_ptr());
ofn.Flags=OFN_EXPLORER|OFN_FILEMUSTEXIST|OFN_PATHMUSTEXIST|OFN_NOCHANGEDIR|OFN_DONTADDTORECENT|OFN_HIDEREADONLY;
if GetOpenFileNameW(&mut ofn)==0{return None}let n=buffer.iter().position(|&c|c==0).unwrap_or(0);let path=String::from_utf16_lossy(&buffer[..n]);let f=std::path::Path::new(&path);
if !f.is_absolute()||!f.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.eq_ignore_ascii_case("lifeafter.exe"))||!f.is_file(){
MessageBoxW(h,wide("请选择文件名为 lifeafter.exe 的游戏客户端。").as_ptr(),wide("不是游戏客户端").as_ptr(),MB_OK|MB_ICONINFORMATION);return None}Some(path)}
unsafe fn panel(dc:HDC,r:RECT,c:u32,edge:u32,rad:i32){let save=SaveDC(dc);SelectObject(dc,GetStockObject(DC_BRUSH));SetDCBrushColor(dc,color(c));SelectObject(dc,GetStockObject(DC_PEN));SetDCPenColor(dc,color(edge));RoundRect(dc,r.left,r.top,r.right,r.bottom,rad,rad);RestoreDC(dc,save);}
unsafe fn fill(dc:HDC,r:RECT,c:u32){let b=GetStockObject(DC_BRUSH);SetDCBrushColor(dc,color(c));FillRect(dc,&r,b);}
unsafe fn drawtext(dc:HDC,mut r:RECT,t:&str,font:isize,c:u32,flags:u32){if t.is_empty(){return}let save=SaveDC(dc);
if font!=0{SelectObject(dc,font as HGDIOBJ);} SetBkMode(dc,TRANSPARENT as i32);SetTextColor(dc,color(c));let txt=wide(t);DrawTextW(dc,txt.as_ptr(),(txt.len()-1)as i32,&mut r,flags|DT_NOPREFIX);RestoreDC(dc,save);}
pub unsafe fn paint(h:HWND){let mut ps=PAINTSTRUCT::default();let dc=BeginPaint(h,&mut ps);if !dc.is_null(){paint_to(h,dc);}EndPaint(h,&ps);}
pub unsafe fn paint_to(h:HWND,dc:HDC){let m=Metrics::from(h);let w=m.w;let mut bounds=RECT::default();GetClientRect(h,&mut bounds);fill(dc,bounds,FILL);
let(en,fg,detail,fonts,skill_applied,backend_applied,skill_detail,hook_detail,input_diag,diagnostic_only)=VIEW.with(|v|{let b=v.borrow();(b.enabled,b.target,b.detail.clone(),b.fonts,b.skill_applied,b.backend_applied,b.skill_detail.clone(),b.hook_detail.clone(),b.input_diag.clone(),b.diagnostic_only)});
let l=DT_LEFT|DT_SINGLELINE|DT_VCENTER|DT_END_ELLIPSIS;
let text=|x,y,ww,hh,t:&str,ft,c|drawtext(dc,m.r(x,y,ww,hh),t,fonts[ft],c,l);
text(24,12,w-48,22,"明日之后  /  输入辅助",0,ACCENT);
text(23,34,w-48,42,"左键长按连点",3,INK);
text(24,74,w-48,22,"默认关闭；启用仅代表请求，实际是否转换请看下方诊断。",0,SUB);
panel(dc,m.r(24,102,w-48,66),CARD,EDGE,m.d(14));
let state_color=if en||diagnostic_only{ACCENT}else{0x758493};
panel(dc,m.r(43,119,9,9),state_color,state_color,m.d(9));
text(63,105,w-235,29,if diagnostic_only{if en{"切换中 · 等待停用映射"}else{"仅视觉诊断 · 映射停用"}}else if en&&fg{"已请求启用 · 目标已匹配"}else if en{"已请求启用 · 目标未匹配"}else{"已停用 · 输入状态"},2,INK);
let observed=if diagnostic_only&&!en{if fg{"仅检测游戏画面 · 不合成点击"}else{"等待正确游戏前台 · 不合成点击"}}else if !hook_detail.is_empty(){hook_detail.as_str()}else if en{"等待安全状态确认 · 不接管新输入"}else{"已停用 · 真实鼠标输入放行"};
drawtext(dc,m.r(63,132,w-235,34),observed,fonts[4],SUB,DT_LEFT|DT_WORDBREAK|DT_END_ELLIPSIS);
text(24,180,w-48,25,"操作设置",2,INK);
panel(dc,m.r(24,210,w-48,136),CARD,EDGE,m.d(14));
text(42,221,84,36,"连点频率",1,INK);text(204,222,71,34,"次/秒",0,SOFT);
text(w-252,221,102,36,"长按时间",1,INK);text(w-68,222,36,34,"毫秒",0,SOFT);
fill(dc,m.r(41,266,w-82,1),EDGE);
text(42,281,84,27,"开关热键",1,INK);text(293,282,12,24,"+",0,SOFT);
text(42,315,w-84,21,"按下即首击，达到长按时间后开始连点。热键保存后生效。",4,SOFT);
text(24,354,w-48,28,"目标客户端",2,INK);
panel(dc,m.r(24,386,w-48,66),CARD,EDGE,m.d(14));
let automatic=VIEW.with(|v|v.borrow().path.is_empty());
text(42,392,(w-282).max(160),19,if automatic{"匹配方式 · 自动"}else{"匹配方式 · 指定路径"},4,SOFT);
panel(dc,m.r(24,462,w-48,142),CARD,EDGE,m.d(14));
text(42,469,w-240,27,"高压水弹 · 视觉识别",2,INK);
text(42,497,84,25,"采集方式",1,INK);
let desired=SendMessageW(item(h,SKILL),BM_GETCHECK,0,0)==1;
let desired_wgc=SendMessageW(item(h,CAPTURE_BACKEND),CB_GETCURSEL,0,0)==1;
let current=if diagnostic_only{if !fg{"等待匹配游戏前台 · 仅诊断"}else if !skill_detail.is_empty(){skill_detail.as_str()}else{"等待目标采集 · 无须释放技能"}}else if !skill_applied{"识别关闭 · 不参与基础连点判断"}else if !en{"暂停视觉识别 · 连点已停用"}else if !fg{"等待匹配游戏前台 · 暂不采集"}else if !skill_detail.is_empty(){skill_detail.as_str()}else{"等待捕获 · 不接管新左键"};
let status=if (diagnostic_only||skill_applied&&en)&&fg{ACCENT}else{SOFT};
drawtext(dc,m.r(42,527,w-84,38),current,fonts[0],status,DT_LEFT|DT_WORDBREAK|DT_END_ELLIPSIS);
drawtext(dc,m.r(42,565,w-84,36),if desired!=skill_applied||desired_wgc!=backend_applied{"采集或视觉选项尚未保存，当前仍按原设置。\n保存后需主动开始仅诊断或重新启用连点。"}else if backend_applied{"技能期间保持左键按下，技能结束恢复连点。松手或失焦立即释放。\n缺帧或技能特征不明确时停发，最多保留原手势 500 毫秒。"}else{"技能中、保护/空帧或权限不明：新左键放行，不依倒计时。\n仅目标窗口；系统捕获提示或边框属正常，无须关闭。"},fonts[4],SOFT,DT_LEFT|DT_WORDBREAK|DT_END_ELLIPSIS);
panel(dc,m.r(24,608,w-48,86),CARD,EDGE,m.d(14));
text(42,611,(w-254).max(160),18,"上次游戏前台 · 视觉与长按诊断",0,INK);
text(42,629,(w-254).max(160),15,"切回工具可滚动并复制完整记录",4,SOFT);
panel(dc,m.r(24,697,w-48,59),CARD,EDGE,m.d(14));
text(42,699,240,20,"许可与实际输出诊断",0,INK);
text(w-208,699,166,20,"入队不等于游戏收到",4,SOFT);
let counters=if input_diag.is_empty(){"等待实际处理统计"}else{input_diag.as_str()};
drawtext(dc,m.r(42,719,w-84,34),counters,fonts[4],SUB,DT_LEFT|DT_WORDBREAK|DT_END_ELLIPSIS);
let note=if detail.is_empty(){"关闭视觉并保存可单测基础连点；若标准输入不兼容请停用。"}else{detail.as_str()};
drawtext(dc,m.r(25,761,(w-194).max(180),37),note,fonts[0],SUB,DT_LEFT|DT_WORDBREAK|DT_VCENTER|DT_END_ELLIPSIS);
fill(dc,m.r(24,801,w-48,1),EDGE);
text(24,806,w-48,23,"紧急停用 Ctrl + Alt + F11；也可关闭窗口退出。",4,SOFT);
}
pub unsafe fn draw_item(lp:LPARAM)->bool{if lp==0{return false}let d=&*(lp as *const DRAWITEMSTRUCT);if d.CtlType!=ODT_BUTTON||!(101..=105).contains(&d.CtlID){return false}
let id=d.CtlID as i32;let r=d.rcItem;let dc=d.hDC;let m=Metrics::from(GetParent(d.hwndItem));let pressed=d.itemState&ODS_SELECTED!=0;let disabled=d.itemState&ODS_DISABLED!=0;
let accent=id==TOGGLE;let root_bg=if id==APPLY{FILL}else{CARD};fill(dc,r,root_bg);
let (bg,border,fg)=if disabled{(0xEDF0F2,EDGE,0x8793A0)}else if accent&&pressed{(0x034C7C,0x034C7C,0xFFFFFF)}else if accent{(ACCENT,ACCENT,0xFFFFFF)}else if pressed{(0xE4EDF3,0xB9CDD9,INK)}else{(0xFAFCFD,0xB8C9D5,INK)};
panel(dc,r,bg,border,m.d(9));let fonts=VIEW.with(|v|v.borrow().fonts);drawtext(dc,r,&gettext(d.hwndItem),fonts[0],fg,DT_CENTER|DT_VCENTER|DT_SINGLELINE);
if d.itemState&ODS_FOCUS!=0 {let f=RECT{left:r.left+m.d(3),top:r.top+m.d(3),right:r.right-m.d(3),bottom:r.bottom-m.d(3)};DrawFocusRect(dc,&f);}true}
pub unsafe fn ctl_color(_h:HWND,dc:HDC,child:HWND)->Option<isize>{if child.is_null(){return None}match GetDlgCtrlID(child){CPS|HOLD|PATH|SKILL|VISION_RECORD=>{SetTextColor(dc,color(INK));SetBkColor(dc,color(CARD));Some(GetStockObject(WHITE_BRUSH)as isize)},_=>None}}
pub unsafe fn cleanup(){let old=VIEW.with(|v|std::mem::take(&mut *v.borrow_mut()));for f in old.fonts{if f!=0{DeleteObject(f as HGDIOBJ);}}}
