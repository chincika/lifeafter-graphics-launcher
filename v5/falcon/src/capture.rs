//! Bounded, foreground-only GDI client-area capture.
//! No desktop DC, whole-screen grab, PrintWindow or protected-content fallback.
//! Target identification precedes this worker; this module rechecks HWND/PID/focus,
//! full ROI visibility, geometry and top-level occlusion both before and after copy.
use crate::model::Target;
use std::{ffi::c_void,fmt,mem::size_of,ptr::{null_mut,copy_nonoverlapping},time::{Duration,Instant}};
use windows_sys::Win32::{Foundation::{HWND,POINT,RECT},
    Graphics::{Dwm::{DwmGetWindowAttribute,DWMWA_CLOAKED,DWMWA_EXTENDED_FRAME_BOUNDS}, Gdi::*},
    UI::HiDpi::GetDpiForWindow,
    UI::WindowsAndMessaging::{GetForegroundWindow,GetWindowThreadProcessId,GetClientRect,GetWindow,GetWindowRect,GetWindowDisplayAffinity,IsWindowVisible,IsIconic,GW_HWNDPREV,WindowFromPoint,IsChild}};

pub const FRAME_WIDTH:u32=800;
pub const FRAME_HEIGHT:u32=94;
const LEN:usize=(FRAME_WIDTH*FRAME_HEIGHT*4)as usize;
const MAX_COPY:Duration=Duration::from_millis(100);
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub struct Roi{pub x:u32,pub y:u32,pub w:u32,pub h:u32}
impl Default for Roi{fn default()->Self{Self{x:3300,y:6460,w:3380,h:705}}}
#[derive(Debug)]
pub struct Frame{pub width:u32,pub height:u32,pub bgra:Vec<u8>,pub captured_at:Instant}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub enum CaptureError{NotForeground,InvalidGeometry,Obscured,Protected,Unavailable,InvalidPixels,Slow,OtherWindow,MixedClient,DcUnavailable,RegionUnavailable,RegionClipped,BltFailed,Changed}
impl fmt::Display for CaptureError{fn fmt(&self,f:&mut fmt::Formatter<'_>)->fmt::Result{f.write_str(match self{
 Self::NotForeground=>"游戏已失去前台焦点",Self::InvalidGeometry=>"游戏客户区尺寸或捕获范围不可用",Self::Obscured=>"捕获区域无法确认完全可见",Self::Protected=>"窗口内容保护已开启",Self::Unavailable=>"系统客户区捕获不可用",Self::InvalidPixels=>"画面为空、黑屏或没有有效视觉信息",Self::Slow=>"捕获超时，保持暂停",Self::OtherWindow=>"ROI五点未全部命中目标游戏",Self::MixedClient=>"ROI跨客户窗口或超出渲染子窗口",Self::DcUnavailable=>"无法取得目标客户区GDI DC",Self::RegionUnavailable=>"GDI可见区域不可用",Self::RegionClipped=>"GDI可见区域未覆盖完整ROI",Self::BltFailed=>"GDI ROI复制失败",Self::Changed=>"窗口或渲染区在复制期间变化"
})}}
impl std::error::Error for CaptureError{}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct Bounds{l:i32,t:i32,r:i32,b:i32}
impl Bounds{
 fn from_rect(r:RECT)->Self{Self{l:r.left,t:r.top,r:r.right,b:r.bottom}}
 fn valid(self)->bool{self.r>self.l&&self.b>self.t}
 fn intersects(self,o:Self)->bool{self.l<o.r&&self.r>o.l&&self.t<o.b&&self.b>o.t}
 fn translated(self,p:POINT)->Option<Self>{Some(Self{l:self.l.checked_add(p.x)?,t:self.t.checked_add(p.y)?,r:self.r.checked_add(p.x)?,b:self.b.checked_add(p.y)?})}
}
fn relative(roi:Roi,w:i32,h:i32)->Option<Bounds>{
 let right=roi.x.checked_add(roi.w)?;let bottom=roi.y.checked_add(roi.h)?;
 if right>10000||bottom>10000||roi.w==0||roi.h==0||w<=0||h<=0{return None}
 let x=((w as i64)*(roi.x as i64)/10000)as i32;
 let y=((h as i64)*(roi.y as i64)/10000)as i32;
 let r=(((w as i64)*(right as i64)+9999)/10000)as i32;
 let b=(((h as i64)*(bottom as i64)+9999)/10000)as i32;
 if r-x<24||b-y<12{return None} Some(Bounds{l:x,t:y,r,b})
}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct Geometry{client:Bounds,screen:Bounds}
unsafe fn current_focus(hwnd:HWND,pid:u32)->bool{
 if hwnd.is_null()||pid==0||GetForegroundWindow()!=hwnd||IsWindowVisible(hwnd)==0||IsIconic(hwnd)!=0{return false}
 let mut p=0;GetWindowThreadProcessId(hwnd,&mut p)!=0&&p==pid
}
unsafe fn cloaked(hwnd:HWND)->bool{
 let mut v=0u32;DwmGetWindowAttribute(hwnd,DWMWA_CLOAKED as u32,(&mut v as *mut u32).cast(),4)>=0&&v!=0
}
unsafe fn geometry(target:Target,roi:Roi)->Result<Geometry,CaptureError>{
 let h=target.0 as HWND;if !current_focus(h,target.1)||cloaked(h){return Err(CaptureError::NotForeground)}
 let mut affinity=0;
 if GetWindowDisplayAffinity(h,&mut affinity)!=0&&affinity!=0{return Err(CaptureError::Protected)}
 let mut cr=RECT::default();let mut p=POINT{x:0,y:0};
 if GetClientRect(h,&mut cr)==0||cr.left!=0||cr.top!=0||ClientToScreen(h,&mut p)==0{return Err(CaptureError::InvalidGeometry)}
 let client=relative(roi,cr.right,cr.bottom).ok_or(CaptureError::InvalidGeometry)?;
 let screen=client.translated(p).ok_or(CaptureError::InvalidGeometry)?;
 // No partial, screen-spanning, minimized, or off-screen ROI.
 let a=MonitorFromPoint(POINT{x:screen.l,y:screen.t},MONITOR_DEFAULTTONULL);
 let b=MonitorFromPoint(POINT{x:screen.r-1,y:screen.b-1},MONITOR_DEFAULTTONULL);
 if a.is_null()||a!=b{return Err(CaptureError::InvalidGeometry)}
 let mut mi=MONITORINFO{cbSize:size_of::<MONITORINFO>()as u32,..Default::default()};
 if GetMonitorInfoW(a,&mut mi)==0{return Err(CaptureError::InvalidGeometry)}
 let monitor=Bounds::from_rect(mi.rcMonitor);
 if screen.l<monitor.l||screen.t<monitor.t||screen.r>monitor.r||screen.b>monitor.b{return Err(CaptureError::InvalidGeometry)}
 Ok(Geometry{client,screen})
}


#[derive(Clone,Copy,Debug,Eq,PartialEq)]
enum Opacity{Regular,Zero,Alpha(u8),LayeredUnknown,TransparentStyle}
impl Opacity{
 fn label(self)->String{match self{Self::Regular=>"普通窗".into(),Self::Zero=>"整窗alpha=0".into(),Self::Alpha(a)=>format!("整窗alpha={a}"),Self::LayeredUnknown=>"分层窗alpha未知".into(),Self::TransparentStyle=>"透明样式但像素未知".into()}}
 fn uncertain_layer(self)->bool{!matches!(self,Self::Regular|Self::Zero)}
}
unsafe fn opacity(hwnd:HWND)->Opacity{
 use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW,GetLayeredWindowAttributes,GWL_EXSTYLE,WS_EX_LAYERED,WS_EX_TRANSPARENT,LWA_ALPHA};
 let ex=GetWindowLongPtrW(hwnd,GWL_EXSTYLE) as u32;
 if ex&WS_EX_LAYERED==0{return if ex&WS_EX_TRANSPARENT!=0{Opacity::TransparentStyle}else{Opacity::Regular}}
 let(mut key,mut alpha,mut flags)=(0u32,255u8,0u32);
 if GetLayeredWindowAttributes(hwnd,&mut key,&mut alpha,&mut flags)!=0&&flags&LWA_ALPHA!=0{
    if alpha==0{Opacity::Zero}else{Opacity::Alpha(alpha)}
 }else{Opacity::LayeredUnknown}
}

#[derive(Clone,Debug,Default,Eq,PartialEq)]
struct OverlapReport{raw:u16,hidden:u16,transparent:u16,frame_excluded:u16,shape_excluded:u16,deferred:u16,block:Option<&'static str>,detail:String}
impl OverlapReport{
 fn text(&self)->String{
   format!("遮挡框 {} / 透明或隐藏 {} / 边界排除 {} / 形状排除 {} / 待SYSRGN验证 {}{}",
        self.raw,u32::from(self.hidden)+u32::from(self.transparent),self.frame_excluded,self.shape_excluded,self.deferred,
        self.block.map_or(String::new(),|v|format!(" · 拒绝：{v} {}",self.detail)))
 }
}
fn intersection(a:Bounds,b:Bounds)->Option<Bounds>{let v=Bounds{l:a.l.max(b.l),t:a.t.max(b.t),r:a.r.min(b.r),b:a.b.min(b.b)};if v.valid(){Some(v)}else{None}}
#[derive(Clone,Copy,Debug,Eq,PartialEq)]enum ShapeCover{NoOverlap,Overlap,Unknown}
unsafe fn shape_cover(hwnd:HWND,raw:Bounds,roi:Bounds)->ShapeCover{
 let shape=Object(CreateRectRgn(0,0,0,0));let hit=Object(CreateRectRgn(0,0,0,0));
 if shape.0.is_null()||hit.0.is_null(){return ShapeCover::Unknown}
 match GetWindowRgn(hwnd,shape.0 as HRGN){
   NULLREGION=>return ShapeCover::NoOverlap,
   SIMPLEREGION|COMPLEXREGION=>{},
   _=>return ShapeCover::Unknown, // no custom region is not proof of no pixels.
 }
 let Some(dx)=raw.l.checked_neg() else{return ShapeCover::Unknown};
 let Some(dy)=raw.t.checked_neg() else{return ShapeCover::Unknown};
 let Some(local)=roi.translated(POINT{x:dx,y:dy})else{return ShapeCover::Unknown};
 let want=Object(CreateRectRgn(local.l,local.t,local.r,local.b));
 if want.0.is_null(){return ShapeCover::Unknown}
 match CombineRgn(hit.0 as HRGN,shape.0 as HRGN,want.0 as HRGN,RGN_AND){
   NULLREGION=>ShapeCover::NoOverlap,SIMPLEREGION|COMPLEXREGION=>ShapeCover::Overlap,_=>ShapeCover::Unknown,
 }
}
unsafe fn real_frame(hwnd:HWND)->Option<Bounds>{
 let mut r=RECT::default();
 if DwmGetWindowAttribute(hwnd,DWMWA_EXTENDED_FRAME_BOUNDS as u32,(&mut r as *mut RECT).cast(),size_of::<RECT>() as u32)<0{return None}
 let b=Bounds::from_rect(r);if b.valid(){Some(b)}else{None}
}
unsafe fn crossing_hits_target(target:Target,a:Bounds)->bool{
 // Only used for a regular window with no proven visible shape. In addition
 // to this supplemental intersection test, production still verifies all ROI
 // points, exact render source and complete SYSRGN before AND after copying.
 let root=target.0 as HWND;if !current_focus(root,target.1){return false}
 let points=[POINT{x:a.l,y:a.t},POINT{x:a.r-1,y:a.t},POINT{x:a.l,y:a.b-1},POINT{x:a.r-1,y:a.b-1},POINT{x:a.l+(a.r-a.l)/2,y:a.t+(a.b-a.t)/2}];
 for p in points{
   let q=WindowFromPoint(p);let mut pid=0;
   if q.is_null()||GetWindowThreadProcessId(q,&mut pid)==0||pid!=target.1||(q!=root&&IsChild(root,q)==0){return false}
 }
 current_focus(root,target.1)
}
unsafe fn overlap_check(target:Target,roi:Bounds,allow_hit_probe:bool)->OverlapReport{
 let root=target.0 as HWND;let mut report=OverlapReport::default();let mut prev=root;
 for _ in 0..256{
   let h=GetWindow(prev,GW_HWNDPREV);
   if h.is_null(){return report}
   if h==prev||h==root{report.block=Some("窗口层级无法核实");return report}
   prev=h;
   if IsWindowVisible(h)==0||IsIconic(h)!=0||cloaked(h){report.hidden=report.hidden.saturating_add(1);continue}
   let alpha=opacity(h);
   if alpha==Opacity::Zero{report.transparent=report.transparent.saturating_add(1);continue}
   let actual_frame=real_frame(h);
   let mut r=RECT::default();
   if GetWindowRect(h,&mut r)==0{
      if let Some(frame)=actual_frame{if !frame.intersects(roi){report.frame_excluded=report.frame_excluded.saturating_add(1);continue}}
      report.block=Some("上层窗口边界无法核实");report.detail=if actual_frame.is_some(){"DWM真实边界相交，原始框不可用".into()}else{"系统与DWM边界均不可用".into()};return report
   }
   let raw=Bounds::from_rect(r);
   let Some(raw_cross)=intersection(raw,roi)else{continue};
   report.raw=report.raw.saturating_add(1);
   let mut other_pid=0;let pknown=GetWindowThreadProcessId(h,&mut other_pid)!=0&&other_pid!=0;
   let ownership=if !pknown{"归属未知"}else if other_pid==target.1{"同PID"}else{"外PID"};
   let cross=if let Some(frame)=actual_frame{
      match intersection(frame,roi){Some(v)=>v,None=>{report.frame_excluded=report.frame_excluded.saturating_add(1);continue}}
   }else{raw_cross};
   let shape=shape_cover(h,raw,roi);
   if shape==ShapeCover::NoOverlap{report.shape_excluded=report.shape_excluded.saturating_add(1);continue}
   let shape_label=if shape==ShapeCover::Overlap{"真实region相交"}else{"自定义region未知"};
   let desc=||format!("{} / {} / DWM边界{} / {} / ROI交叠{}×{}",ownership,alpha.label(),
       if actual_frame.is_some(){"相交"}else{"未取得"},shape_label,cross.r-cross.l,cross.b-cross.t);
   if shape==ShapeCover::Overlap{report.block=Some("上层窗口有效形状实际相交");report.detail=desc();return report}
   // Unknown layered/per-pixel/translucent coverage can paint other content
   // despite hit-testing passing through. Do not use that as a visual clear.
   if alpha.uncertain_layer(){report.block=Some("上层透明层实际可见性未知");report.detail=desc();return report}
   if actual_frame.is_some(){report.block=Some("DWM真实可见边界相交");report.detail=desc();return report}
   // Rectangles without a verified region are only coarse hints. A standard
   // same-game source hit across the intersection can defer the check to
   // exact GDI clipping, but may never authorize alone.
   if allow_hit_probe&&pknown&&crossing_hits_target(target,cross){report.deferred=report.deferred.saturating_add(1);continue}
   report.block=Some("上层窗口遮挡或交叠无法确认");report.detail=desc();return report

 }
 report.block=Some("上层窗口层级过多或未确认");report
}
#[cfg(test)]
pub fn check_owned_overlap_test(target:Target,roi:Roi)->Result<(),CaptureError>{unsafe{
 #[link(name="user32")]
 unsafe extern "system"{fn GetThreadDesktop(id:u32)->*mut c_void;fn GetUserObjectInformationW(h:*mut c_void,idx:i32,info:*mut c_void,len:u32,needed:*mut u32)->i32;}
 use windows_sys::Win32::System::Threading::{GetCurrentThreadId,GetCurrentProcessId};
 let h=target.0 as HWND;let thread=GetCurrentThreadId();let mut pid=0;
 if h.is_null()||GetWindowThreadProcessId(h,&mut pid)!=thread||pid==0||pid!=GetCurrentProcessId()||pid!=target.1{return Err(CaptureError::NotForeground)}
 let desk=GetThreadDesktop(thread);let mut input=1i32;let mut bytes=0;
 if desk.is_null()||GetUserObjectInformationW(desk,6,(&mut input as *mut i32).cast(),4,&mut bytes)==0||input!=0{return Err(CaptureError::NotForeground)}
 let mut rect=RECT::default();let mut origin=POINT{x:0,y:0};
 if GetClientRect(h,&mut rect)==0||rect.left!=0||rect.top!=0||ClientToScreen(h,&mut origin)==0{return Err(CaptureError::InvalidGeometry)}
 let screen=relative(roi,rect.right,rect.bottom).and_then(|r|r.translated(origin)).ok_or(CaptureError::InvalidGeometry)?;
 // No hit-testing on a non-input private desktop. Only conclusive region
 // exclusions are allowed in this fixture; any uncertain rectangle is blocked.
 let report=overlap_check(target,screen,false);let mut after=1i32;
 if GetUserObjectInformationW(desk,6,(&mut after as *mut i32).cast(),4,&mut bytes)==0||after!=0{return Err(CaptureError::NotForeground)}
 if report.block.is_none(){Ok(())}else{Err(CaptureError::Obscured)}
}}

#[derive(Clone,Copy,Debug,Eq,PartialEq)]
struct SourceView{hwnd:usize,client:Bounds,is_child:bool}
fn inside_client(screen:Bounds,origin:POINT,w:i32,h:i32)->Option<Bounds>{
 let local=Bounds{l:screen.l.checked_sub(origin.x)?,t:screen.t.checked_sub(origin.y)?,r:screen.r.checked_sub(origin.x)?,b:screen.b.checked_sub(origin.y)?};
 if local.valid()&&local.l>=0&&local.t>=0&&local.r<=w&&local.b<=h{Some(local)}else{None}
}
fn pick_same_source(samples:&[usize])->Option<usize>{
 let &first=samples.first()?;if first!=0&&samples.iter().all(|v|*v==first){Some(first)}else{None}
}
unsafe fn source_view(target:Target,screen:Bounds)->Result<SourceView,CaptureError>{
 let root=target.0 as HWND;
 if !current_focus(root,target.1){return Err(CaptureError::NotForeground)}
 let points=[POINT{x:screen.l,y:screen.t},POINT{x:screen.r-1,y:screen.t},POINT{x:screen.l,y:screen.b-1},POINT{x:screen.r-1,y:screen.b-1},POINT{x:screen.l+(screen.r-screen.l)/2,y:screen.t+(screen.b-screen.t)/2}];
 let mut sources=[0usize;5];
 for(i,p)in points.into_iter().enumerate(){
   let q=WindowFromPoint(p);let mut pid=0;
   if q.is_null()||GetWindowThreadProcessId(q,&mut pid)==0||pid!=target.1||(q!=root&&IsChild(root,q)==0){return Err(CaptureError::OtherWindow)}
   sources[i]=q as usize;
 }
 let source=pick_same_source(&sources).ok_or(CaptureError::MixedClient)? as HWND;
 if IsWindowVisible(source)==0||IsIconic(source)!=0||cloaked(source){return Err(CaptureError::OtherWindow)}
 let mut affinity=0;if GetWindowDisplayAffinity(source,&mut affinity)!=0&&affinity!=0{return Err(CaptureError::Protected)}
 let mut origin=POINT{x:0,y:0};let mut rect=RECT::default();
 if GetClientRect(source,&mut rect)==0||rect.left!=0||rect.top!=0||ClientToScreen(source,&mut origin)==0{return Err(CaptureError::InvalidGeometry)}
 let client=inside_client(screen,origin,rect.right,rect.bottom).ok_or(CaptureError::MixedClient)?;
 if !current_focus(root,target.1){return Err(CaptureError::NotForeground)}
 Ok(SourceView{hwnd:source as usize,client,is_child:source!=root})
}

struct Object(HGDIOBJ);
impl Drop for Object{fn drop(&mut self){if !self.0.is_null(){unsafe{DeleteObject(self.0);}}}}
struct WindowDc{hwnd:HWND,dc:HDC}
impl Drop for WindowDc{fn drop(&mut self){if !self.dc.is_null(){unsafe{ReleaseDC(self.hwnd,self.dc);}}}}

unsafe fn visible_check(dc:HDC,a:Bounds)->Result<(),CaptureError>{
 let visible=Object(CreateRectRgn(0,0,0,0));let wanted=Object(CreateRectRgn(a.l,a.t,a.r,a.b));let diff=Object(CreateRectRgn(0,0,0,0));
 if visible.0.is_null()||wanted.0.is_null()||diff.0.is_null(){return Err(CaptureError::RegionUnavailable)}
 // SYSRGN is in screen coordinates. Refuse when unavailable; never
 // reinterpret uncertain clipping as permission or fall back to a desktop DC.
 if GetRandomRgn(dc,visible.0 as HRGN,SYSRGN as i32)!=1{return Err(CaptureError::RegionUnavailable)}
 match CombineRgn(diff.0 as HRGN,wanted.0 as HRGN,visible.0 as HRGN,RGN_DIFF){
   NULLREGION=>Ok(()),
   0=>Err(CaptureError::RegionUnavailable),
   _=>Err(CaptureError::RegionClipped),
 }
}

struct Surface{dc:HDC,bmp:HBITMAP,old:HGDIOBJ,bits:*mut u8,bytes:usize}
impl Surface{
 unsafe fn new(src:HDC,width:u32,height:u32)->Result<Self,CaptureError>{
   let dc=CreateCompatibleDC(src);if dc.is_null(){return Err(CaptureError::Unavailable)}
   let mut bmi=BITMAPINFO::default();bmi.bmiHeader.biSize=size_of::<BITMAPINFOHEADER>()as u32;
   bmi.bmiHeader.biWidth=width as i32;bmi.bmiHeader.biHeight=-(height as i32);
   bmi.bmiHeader.biPlanes=1;bmi.bmiHeader.biBitCount=32;bmi.bmiHeader.biCompression=BI_RGB;
   let mut ptr:*mut c_void=null_mut();let bmp=CreateDIBSection(src,&bmi,DIB_RGB_COLORS,&mut ptr,null_mut(),0);
   if bmp.is_null()||ptr.is_null(){if !bmp.is_null(){DeleteObject(bmp);}DeleteDC(dc);return Err(CaptureError::Unavailable)}
   let old=SelectObject(dc,bmp);if old.is_null()||old as isize == -1 {DeleteObject(bmp);DeleteDC(dc);return Err(CaptureError::Unavailable)}
   if SetStretchBltMode(dc,COLORONCOLOR)==0{SelectObject(dc,old);DeleteObject(bmp);DeleteDC(dc);return Err(CaptureError::Unavailable)}
   Ok(Self{dc,bmp,old,bits:ptr.cast(),bytes:(width*height*4) as usize})
 }
 unsafe fn wipe(&self){std::ptr::write_bytes(self.bits,0,self.bytes);}
}
impl Drop for Surface{fn drop(&mut self){unsafe{self.wipe();SelectObject(self.dc,self.old);DeleteObject(self.bmp);DeleteDC(self.dc);}}}

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
struct PixelStats{bright:usize,spread:[u8;3],luma_min:u8,luma_max:u8,luma_avg:u8}
fn pixel_stats(bgra:&mut[u8])->Option<(u64,PixelStats)>{
 if bgra.len()!=LEN{return None}
 let mut hash=0xcbf29ce484222325u64;let mut lo=[255u8;3];let mut hi=[0u8;3];let mut bright=0usize;let mut sum=0u64;let mut low=255u8;let mut high=0u8;
 for px in bgra.chunks_exact_mut(4){
   let max=px[0].max(px[1]).max(px[2]);for i in 0..3{lo[i]=lo[i].min(px[i]);hi[i]=hi[i].max(px[i]);}if max>10{bright+=1}
   let rgb=(px[0] as u32)|((px[1] as u32)<<8)|((px[2] as u32)<<16);
   hash=(hash^rgb as u64).wrapping_mul(1099511628211);px[3]=255;
   let l=((77*u32::from(px[2])+150*u32::from(px[1])+29*u32::from(px[0]))>>8)as u8;low=low.min(l);high=high.max(l);sum+=u64::from(l);
 }
 let spread=[hi[0]-lo[0],hi[1]-lo[1],hi[2]-lo[2]];
 Some((hash,PixelStats{bright,spread,luma_min:low,luma_max:high,luma_avg:(sum/u64::from(FRAME_WIDTH*FRAME_HEIGHT)) as u8}))
}
fn valid_stats(s:PixelStats)->bool{s.bright>=((FRAME_WIDTH*FRAME_HEIGHT)as usize/200).max(1)&&s.spread.into_iter().any(|d|d>=6)}
fn pixels(bgra:&mut [u8])->Option<u64>{let(hash,stats)=pixel_stats(bgra)?;if valid_stats(stats){Some(hash)}else{None}}

pub struct Capture{surface:Option<Surface>,frame:Frame,diagnostic:String}
impl Capture{
 pub fn new()->Self{Self{surface:None,frame:Frame{width:FRAME_WIDTH,height:FRAME_HEIGHT,bgra:vec![0;LEN],captured_at:Instant::now()},diagnostic:String::new()}}
 pub fn reset(&mut self){self.frame.bgra.fill(0);self.surface.take();self.diagnostic.clear();self.frame.captured_at=Instant::now();}
 pub fn diagnostic(&self)->&str{&self.diagnostic}
 fn fail(&mut self,e:CaptureError)->Result<&Frame,CaptureError>{
    self.frame.bgra.fill(0);if let Some(v)=self.surface.as_ref(){unsafe{v.wipe();}}
    Err(e)
 }
 // A new successfully completed, validated sample is fresh independently of
 // pixel equality. Static HUD/scene bytes are not evidence of a frozen
 // graphics driver. Standard GDI alone cannot prove GPU presentation novelty.
 fn finish_sample(&mut self,start:Instant,now:Instant)->Result<(),CaptureError>{
    if now.checked_duration_since(start).map_or(true,|age|age>MAX_COPY){return Err(CaptureError::Slow)}
    self.frame.captured_at=now;
    Ok(())
 }
 unsafe fn grab(&mut self,src:HDC,c:Bounds)->Result<(),CaptureError>{
    if self.surface.is_none(){self.surface=Some(Surface::new(src,FRAME_WIDTH,FRAME_HEIGHT)?)}
    let dest=self.surface.as_ref().unwrap();dest.wipe();
    if StretchBlt(dest.dc,0,0,FRAME_WIDTH as i32,FRAME_HEIGHT as i32,src,c.l,c.t,c.r-c.l,c.b-c.t,SRCCOPY)==0||GdiFlush()==0{return Err(CaptureError::BltFailed)}
    Ok(())
 }
 unsafe fn readback(&mut self)->Result<u64,CaptureError>{
    let dest=self.surface.as_ref().ok_or(CaptureError::Unavailable)?;
    copy_nonoverlapping(dest.bits,self.frame.bgra.as_mut_ptr(),LEN);dest.wipe();
    let (digest,stats)=pixel_stats(&mut self.frame.bgra).ok_or(CaptureError::InvalidPixels)?;
    self.diagnostic.push_str(&format!(" · 亮点 {}/75200，亮度 {}–{}，均值 {}",stats.bright,stats.luma_min,stats.luma_max,stats.luma_avg));
    if valid_stats(stats){Ok(digest)}else{Err(CaptureError::InvalidPixels)}
 }
 #[cfg(test)]
 pub fn capture_owned_test(&mut self,target:Target,roi:Roi)->Result<&Frame,CaptureError>{
    self.diagnostic.clear();
    let start=Instant::now();
    // Release has no path to this entry. Test may only access a window
    // owned by this process and on a desktop positively verified non-input.
    #[link(name="user32")]
    unsafe extern "system"{
       fn GetThreadDesktop(id:u32)->*mut c_void;
       fn GetUserObjectInformationW(h:*mut c_void,idx:i32,info:*mut c_void,len:u32,needed:*mut u32)->i32;
    }
    use windows_sys::Win32::System::Threading::{GetCurrentThreadId,GetCurrentProcessId};
    let result=(||unsafe{
      let h=target.0 as HWND;let mut pid=0;
      let owner_thread=GetWindowThreadProcessId(h,&mut pid);let thread=GetCurrentThreadId();
      if h.is_null()||owner_thread!=thread||pid==0||pid!=GetCurrentProcessId()||pid!=target.1{return Err(CaptureError::NotForeground)}
      let desk=GetThreadDesktop(thread);let mut input=1i32;let mut bytes=0;
      if desk.is_null()||GetUserObjectInformationW(desk,6,(&mut input as *mut i32).cast(),4,&mut bytes)==0||input!=0{return Err(CaptureError::NotForeground)}
      let mut cr=RECT::default();
      if GetClientRect(h,&mut cr)==0||cr.left!=0||cr.top!=0{return Err(CaptureError::InvalidGeometry)}
      let client=relative(roi,cr.right,cr.bottom).ok_or(CaptureError::InvalidGeometry)?;
      let src=WindowDc{hwnd:h,dc:GetDCEx(h,null_mut(),DCX_CACHE|DCX_CLIPCHILDREN|DCX_CLIPSIBLINGS)};
      if src.dc.is_null(){return Err(CaptureError::Unavailable)}
      self.grab(src.dc,client)?; self.readback()?;
      let mut input_again=1i32;
      if GetUserObjectInformationW(desk,6,(&mut input_again as *mut i32).cast(),4,&mut bytes)==0||input_again!=0{return Err(CaptureError::NotForeground)}
      self.finish_sample(start,Instant::now())?;Ok(())
    })();
    match result{Ok(())=>Ok(&self.frame),Err(e)=>self.fail(e)}
 }
 pub fn capture(&mut self,target:Target,roi:Roi)->Result<&Frame,CaptureError>{
    let start=Instant::now();self.diagnostic.clear();
    let result=(||unsafe{
        let geom=geometry(target,roi)?;
        let root=target.0 as HWND;let mut cr=RECT::default();GetClientRect(root,&mut cr);
        self.diagnostic=format!("GDI 客户区 {}×{} / ROI {}×{} · DPI {}",cr.right,cr.bottom,geom.client.r-geom.client.l,geom.client.b-geom.client.t,GetDpiForWindow(root));
        let overlap=overlap_check(target,geom.screen,true);
        self.diagnostic.push_str(&format!(" · {}",overlap.text()));
        if overlap.block.is_some(){return Err(CaptureError::Obscured)}
        let view=source_view(target,geom.screen)?;
        self.diagnostic.push_str(if view.is_child{" · 游戏子窗口"}else{" · 游戏主窗口"});
        let hwnd=view.hwnd as HWND;
        let src=WindowDc{hwnd,dc:GetDCEx(hwnd,null_mut(),DCX_CACHE|DCX_CLIPCHILDREN|DCX_CLIPSIBLINGS)};
        if src.dc.is_null(){return Err(CaptureError::DcUnavailable)}
        visible_check(src.dc,geom.screen)?;
        self.grab(src.dc,view.client)?;
        // Reject any race with focus, top-level overlap, source child or
        // window movement before releasing pixels to the detector.
        if geometry(target,roi)?!=geom||source_view(target,geom.screen)?!=view{return Err(CaptureError::Changed)}
        let after=overlap_check(target,geom.screen,true);
        if after.block.is_some(){self.diagnostic.push_str(&format!(" · 复制后{}",after.text()));return Err(CaptureError::Obscured)}
        visible_check(src.dc,geom.screen)?;
        if start.elapsed()>MAX_COPY{return Err(CaptureError::Slow)}
        self.readback()?;
        self.finish_sample(start,Instant::now())?;
        self.diagnostic.push_str(&format!(" · {}ms",start.elapsed().as_millis()));
        Ok(())
    })();
    match result{Ok(())=>Ok(&self.frame),Err(e)=>{
       let e=if unsafe{!current_focus(target.0 as HWND,target.1)}{CaptureError::NotForeground}else{e};
       if !self.diagnostic.is_empty(){self.diagnostic.push_str(" · ");}
       self.diagnostic.push_str(&format!("{} · {}ms",e,start.elapsed().as_millis()));
       self.fail(e)
    }}
 }
}
impl Default for Capture{fn default()->Self{Self::new()}}
impl Drop for Capture{fn drop(&mut self){self.frame.bgra.fill(0);}}
#[cfg(test)]mod tests{
 use super::*;
 #[test]fn coordinate_roi_relative_not_desktop(){
   let r=Roi::default();assert_eq!(relative(r,2048,1152),Some(Bounds{l:675,t:744,r:1369,b:826}));
   assert_eq!(relative(r,2560,1440),Some(Bounds{l:844,t:930,r:1711,b:1032}));
   let shifted=relative(r,2048,1152).unwrap().translated(POINT{x:-130,y:12});
   assert_eq!(shifted,Some(Bounds{l:545,t:756,r:1239,b:838})); // explicit coordinate translation, never fixed desktop position.
 }
 #[test]fn invalid_geometry(){assert!(relative(Roi{x:9999,y:0,w:9,h:1000},100,100).is_none());assert!(relative(Roi{x:u32::MAX,y:100,w:10,h:12},2000,1000).is_none());assert!(relative(Roi::default(),0,1440).is_none());assert!(relative(Roi::default(),40,40).is_none());}
 #[test]fn fully_black_and_uniform_rejected(){let mut b=vec![0;LEN];assert!(pixels(&mut b).is_none());for p in b.chunks_exact_mut(4){p.copy_from_slice(&[42,42,42,99])}assert!(pixels(&mut b).is_none());for p in b.chunks_exact_mut(4){p.copy_from_slice(&[12,200,220,255])}assert!(pixels(&mut b).is_none());}
 #[test]fn meaningful_pixels_digest_ignores_driver_alpha(){let mut b=vec![0;LEN];for(i,p)in b.chunks_exact_mut(4).enumerate(){p.copy_from_slice(&[i as u8,99,200,155]);}let x=pixels(&mut b).unwrap();for p in b.chunks_exact_mut(4){p[3]=0;}assert_eq!(pixels(&mut b),Some(x));b[0]=4;assert_ne!(pixels(&mut b),Some(x));assert_eq!(b[3],255);}
 #[test]fn identical_valid_samples_are_fresh_after_long_static_scene(){
   let mut c=Capture::new();
   for (i,p) in c.frame.bgra.chunks_exact_mut(4).enumerate(){p.copy_from_slice(&[(i%201)as u8,118,193,255]);}
   let t=Instant::now();let digest=pixels(&mut c.frame.bgra).unwrap();
   c.finish_sample(t,t+Duration::from_millis(5)).unwrap();
   for n in 1..=200 {
      let start=t+Duration::from_millis(n*30);
      assert_eq!(pixels(&mut c.frame.bgra),Some(digest));
      c.finish_sample(start,start+Duration::from_millis(5)).unwrap();
      assert_eq!(c.frame.captured_at,start+Duration::from_millis(5));
   }
 }
 #[test]fn too_slow_or_invalid_clock_never_publishes_a_new_timestamp(){
   let mut c=Capture::new();let mark=c.frame.captured_at;let t=Instant::now();
   assert_eq!(c.finish_sample(t,t+Duration::from_millis(101)),Err(CaptureError::Slow));
   assert_eq!(c.frame.captured_at,mark);
   assert_eq!(c.finish_sample(t+Duration::from_millis(5),t),Err(CaptureError::Slow));
   assert_eq!(c.frame.captured_at,mark);
   assert_eq!(c.fail(CaptureError::Unavailable).unwrap_err(),CaptureError::Unavailable);assert!(c.frame.bgra.iter().all(|v|*v==0));
 }

 #[test]fn render_child_offset_and_selection_only_same_window(){let roi=Bounds{l:400,t:300,r:800,b:366};assert_eq!(inside_client(roi,POINT{x:270,y:24},600,500),Some(Bounds{l:130,t:276,r:530,b:342}));assert!(inside_client(roi,POINT{x:770,y:24},600,500).is_none());assert_eq!(pick_same_source(&[3,3,3,3,3]),Some(3));assert_eq!(pick_same_source(&[3,3,4,3,3]),None);assert_eq!(pick_same_source(&[0,0,0,0,0]),None);}
 #[test]fn quality_stats_diagnose_dark_and_color_variation(){let mut flat=vec![0;LEN];let(_,s)=pixel_stats(&mut flat).unwrap();assert_eq!(s.bright,0);assert_eq!(s.luma_max,0);assert!(!valid_stats(s));let mut tex=vec![0;LEN];for(i,p)in tex.chunks_exact_mut(4).enumerate(){p.copy_from_slice(&[(i%255)as u8,120,90,0]);}let(_,s)=pixel_stats(&mut tex).unwrap();assert_eq!(s.bright,(FRAME_WIDTH*FRAME_HEIGHT)as usize);assert!(s.spread[0]>200);assert!(valid_stats(s));}

 #[test]fn no_foreground_target_never_gets_dc(){let mut c=Capture::new();assert_eq!(c.capture(Target(0,0),Roi::default()).unwrap_err(),CaptureError::NotForeground);assert!(c.surface.is_none());assert!(c.frame.bgra.iter().all(|v|*v==0));}
}
