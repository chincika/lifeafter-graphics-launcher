use super::*;
use windows_sys::Win32::UI::Shell::*;
pub use crate::flyout::confirm_phrase;
fn tray_text(rows:&[V])->(String,String){
 let status=if rows.is_empty(){"当前没有运行中的游戏".into()}else{format!("{} 个游戏实例运行中",rows.len())};
 let detail=if rows.is_empty(){"后台守护正在等待游戏".into()}else{rows.iter().take(2).map(|r|{
   let min=r["runningSeconds"].as_u64().unwrap_or(0)/60;
   format!("{} {}小时{}分",r["name"].as_str().unwrap_or("未命名实例").replace('&',"&&"),min/60,min%60)
 }).collect::<Vec<_>>().join(" · ")};
 (status,detail)
}
fn copy_wide(dst:&mut [u16],s:&str){
 let units=wide(s);let n=(dst.len()-1).min(units.len());dst[..n].copy_from_slice(&units[..n]);dst[n]=0;
}
unsafe fn tray_data(h:HWND)->NOTIFYICONDATAW {
 let mut n=NOTIFYICONDATAW::default();
 n.cbSize=std::mem::size_of_val(&n) as _;n.hWnd=h;n.uID=1;n.uFlags=NIF_ICON|NIF_MESSAGE|NIF_TIP;
 n.uCallbackMessage=WM_APP+42;n.hIcon=GetClassLongPtrW(h,GCLP_HICON) as _;
 copy_wide(&mut n.szTip,&format!("明日之后画质启动器\n{}",monitor::tray_status()));
 n
}
pub unsafe fn tray(h:HWND,add:bool)->bool{
 let n=tray_data(h);
 if !add{return Shell_NotifyIconW(NIM_DELETE,&n)!=0}
 Shell_NotifyIconW(NIM_ADD,&n)!=0 || Shell_NotifyIconW(NIM_MODIFY,&n)!=0
}
pub unsafe fn tip(h:HWND,title:&str,body:&str){
 let mut n=tray_data(h);n.uFlags=NIF_INFO;n.dwInfoFlags=NIIF_INFO;copy_wide(&mut n.szInfoTitle,title);copy_wide(&mut n.szInfo,body);Shell_NotifyIconW(NIM_MODIFY,&n);
}
pub unsafe fn refresh_tip(h:HWND){
 thread_local!{static PREV:std::cell::Cell<usize>=const {std::cell::Cell::new(usize::MAX)};}
 let count=monitor::instance_count();
 PREV.with(|v|{if v.get()!=count{let n=tray_data(h);if Shell_NotifyIconW(NIM_MODIFY,&n)!=0{v.set(count);}}});
}
pub unsafe fn hide(h: HWND, a: &mut App) {
    if !tray(h, true) {
        return;
    }
    ShowWindow(h, SW_HIDE);
    if hub::mark_tray_tip(){tip(h,"启动器已在后台运行","游戏时长会继续记录。点击托盘图标可重新打开控制中心。");}
    hotfix_ui::visibility(true);
    a.frame = None;
    a.media_back = None;
    a.coffee = None;
    // Keep size/theme keyed backgrounds only, avoiding synchronous decode on restore.
    a.surface = None;
    monitor::set_background(true);
    SetTimer(h, 1, 2500, None);
}
pub unsafe fn show(h: HWND) {
    monitor::set_background(false);
    ShowWindow(h, SW_RESTORE);
    hotfix_ui::visibility(false);
    SetForegroundWindow(h);
    if !hub::test(){tray(h, true);}else{tray(h,false);}
    SetTimer(h, 1, 300, None);
    repaint(h)
}
pub unsafe fn tray_menu(h:HWND,can_exit:bool,can_operate:bool,tool:Option<crate::falcon::TrayAction>,can_start:bool)->Option<usize>{
 let m=CreatePopupMenu();if m.is_null(){return None}
 let snapshot=monitor::dispatch("state".into(),0).unwrap_or_default();
 let (status,detail)=tray_text(snapshot["data"]["instances"].as_array().map(Vec::as_slice).unwrap_or_default());
 let server=hub::tray_server();
 AppendMenuW(m,MF_GRAYED,0,wide(&status).as_ptr());AppendMenuW(m,MF_GRAYED,0,wide(&detail).as_ptr());AppendMenuW(m,MF_SEPARATOR,0,null_mut());
 AppendMenuW(m,MF_STRING,1,wide("打开控制中心").as_ptr());
 if let Some(action)=tool{
   use crate::falcon::TrayAction::*;
   let (label,active)=match action{
     Maintenance=>("游隼 · 维护中",false),
     Start=>("游隼 · 开启连点",can_start),
     Stop=>("游隼 · 关闭连点",true),
     Diagnostic=>("游隼 · 视觉诊断中",false),
     Unsaved=>("游隼 · 请先保存设置",false),
   };
   AppendMenuW(m,if active{MF_STRING}else{MF_GRAYED},5,wide(label).as_ptr());
 }
 AppendMenuW(m,if server["running"]==true && can_operate{MF_STRING}else{MF_GRAYED},3,wide("打开远端状态页").as_ptr());
 AppendMenuW(m,(if can_operate{MF_STRING}else{MF_GRAYED})|(if server["enabled"]==true{MF_CHECKED}else{MF_UNCHECKED}),4,wide("局域网只读访问").as_ptr());
 AppendMenuW(m,MF_SEPARATOR,0,null_mut());
 AppendMenuW(m,if can_exit{MF_STRING}else{MF_GRAYED},2,wide("退出并停止记录").as_ptr());
 let mut pt=POINT::default();GetCursorPos(&mut pt);SetForegroundWindow(h);
 let id=TrackPopupMenuEx(m,TPM_RETURNCMD|TPM_RIGHTBUTTON|TPM_RIGHTALIGN|TPM_BOTTOMALIGN,pt.x,pt.y,h,null_mut());
 PostMessageW(h,WM_NULL,0,0);DestroyMenu(m);match id{1=>Some(0),2=>Some(1),3=>Some(2),4=>Some(3),5=>Some(4),_=>None}
}
#[test] fn runtime08_tray_text(){assert!(tray_text(&[]).0.contains("没有"));assert_eq!(tray_text(&[json!({"name":"A1","runningSeconds":3660})]).1,"A1 1小时1分");}
