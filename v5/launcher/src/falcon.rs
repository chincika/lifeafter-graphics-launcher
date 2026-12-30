//! Owns launcher-side configuration and lifecycle. No mouse hooks, game capture, or disk logging here.
use super::*;
use std::path::Path;
use tool_engine::{ToolEngine,ToolMode,ToolConfig};
use tool_keys::{Binding,Chord};
use tool_log::{ToolLog,Metrics,FailureKind};
#[derive(Clone,PartialEq,Debug)]
struct Settings{pinned:bool,cps:u32,hold:u32,visual:bool,chord:Chord,target:String}
impl Default for Settings{fn default()->Self{Self{pinned:false,cps:8,hold:220,visual:false,chord:Default::default(),target:String::new()}}}
fn valid_target(s:&str)->bool{s.is_empty() || ( s.len()<=925 && !s.chars().any(char::is_control) && !s.starts_with(r"\\") && s.as_bytes().get(1)==Some(&b':') && Path::new(s).is_absolute() && Path::new(s).file_name().and_then(|x|x.to_str()).is_some_and(|f|f.eq_ignore_ascii_case("lifeafter.exe")) )}
impl Settings{
 fn encode(&self)->V{json!({"schema":1,"trayPinned":self.pinned,"cps":self.cps,"holdMs":self.hold,"visual":self.visual,"mods":self.chord.mods,"key":self.chord.key,"target":self.target})}
 fn decode(v:&V)->Option<Self>{if v["schema"]!=1 {return None} let uint=|k:&str|u32::try_from(v[k].as_u64()?).ok();let cps=uint("cps")?;let hold=uint("holdMs")?;let target=v["target"].as_str()?;if !(2..=16).contains(&cps)||!(100..=600).contains(&hold)||!valid_target(target){return None}Some(Self{pinned:v["trayPinned"].as_bool().unwrap_or(false),cps,hold,visual:v["visual"].as_bool()?,chord:Chord::new(uint("mods")?,uint("key")?).ok()?,target:target.into()})}
 fn config(&self)->ToolConfig{ToolConfig{cps:self.cps,hold_ms:self.hold,visual:self.visual,target_path:self.target.clone()}}
}
#[derive(Default)]
pub struct Controller{loaded:bool,saved:Settings,draft:Settings,pub binding:Binding,bound:bool, log:ToolLog,engine:ToolEngine,wanted:u8,ready:bool,started:Option<std::time::Instant>,message:String,diag_note:String}
pub unsafe fn xy(h:HWND,l:isize)->(i32,i32){let mut r=RECT::default();GetClientRect(h,&mut r);((l as i16 as i32)*1600/r.right.max(1),((l>>16) as i16 as i32)*1025/r.bottom.max(1))}
fn choose(h:isize,save:bool)->Option<PathBuf>{use windows_sys::Win32::UI::Controls::Dialogs::*;
 let mut buf=vec![0u16;32768];if save{let name=wide("游隼-开发者日志.txt");buf[..name.len()].copy_from_slice(&name)}
 let filter=wide(if save{"文本日志 (*.txt)\0*.txt\0"}else{"明日之后客户端 (lifeafter.exe)\0lifeafter.exe\0"});let ext=wide("txt");let title=wide(if save{"导出本机诊断日志"}else{"选择明日之后游戏客户端 lifeafter.exe"});let mut o=OPENFILENAMEW::default();o.lStructSize=std::mem::size_of_val(&o) as _;o.hwndOwner=h as HWND;o.lpstrFile=buf.as_mut_ptr();o.nMaxFile=buf.len() as _;o.lpstrFilter=filter.as_ptr();o.lpstrTitle=title.as_ptr();o.Flags=OFN_NOCHANGEDIR|OFN_PATHMUSTEXIST|if save{OFN_OVERWRITEPROMPT}else{OFN_FILEMUSTEXIST};if save{o.lpstrDefExt=ext.as_ptr()}
 if unsafe{if save{GetSaveFileNameW(&mut o)}else{GetOpenFileNameW(&mut o)}}==0{return None}Some(std::ffi::OsString::from_wide(&buf[..buf.iter().position(|c|*c==0)?]).into())}
use std::os::windows::ffi::OsStringExt;
pub const CONFIG_FILE:&str="falcon-tool.json";
const FILE:&str=CONFIG_FILE;
#[derive(Clone,Copy,PartialEq,Debug)]
pub enum TrayAction {Start,Stop,Diagnostic,Unsaved,Maintenance}
impl App {
 pub fn falcon_pause(&mut self){if self.falcon.wanted!=0{self.falcon_end_session();self.falcon_result("游隼维护中，工具已停用");}}
 pub fn falcon_tray(&self)->Option<TrayAction>{
   let f=&self.falcon;
   if !f.saved.pinned{return None}
   Some(match f.wanted{
     _ if self.maintenance("falcon").is_some()=>TrayAction::Maintenance,
     2=>TrayAction::Diagnostic,
     1=>TrayAction::Stop,
     _ if f.draft!=f.saved=>TrayAction::Unsaved,
     _=>TrayAction::Start,
   })
 }
 pub fn falcon_enter(&mut self){if self.falcon.loaded{return} self.falcon.loaded=true;if self.qa ||cfg!(test){return}
 if let Some(v)=business::load(FILE){if let Some(s)=Settings::decode(&v){self.falcon.saved=s.clone();self.falcon.draft=s;}else{self.falcon.message="旧工具配置无效，已采用默认设置；不会自动启用。".into();}}
 if self.core.owner!=0{let result=self.falcon.binding.apply(self.core.owner as HWND,self.falcon.saved.chord);self.falcon.bound=result.is_ok();if let Err(e)=result{self.falcon.message=e;}}
 }
 pub fn falcon_stop(&mut self){self.falcon.engine.stop();self.falcon.log.set_diagnostic(false);self.falcon.wanted=0;self.falcon.ready=false;self.falcon.started=None;self.falcon.binding.clear();self.falcon.bound=false;}
 fn falcon_result(&mut self,s:impl Into<String>){self.falcon.message=s.into();self.status=self.falcon.message.clone();}
 fn falcon_end_session(&mut self){if let Some(fault)=self.falcon.engine.snapshot().fault{self.falcon.log.record_failure(fault);}self.falcon.engine.stop();self.falcon.wanted=0;self.falcon.ready=false;self.falcon.started=None;self.falcon.log.flush();self.falcon.log.set_diagnostic(false);}
 fn falcon_start(&mut self,diag:bool)->Result<(),String>{
   crate::maintenance::check("falcon",Path::new(&self.core.root()))?;
   if self.qa||cfg!(test){return Err("只读审核：未启动输入或采集。".into())}
   if self.falcon.draft!=self.falcon.saved{return Err("设置尚未保存，请先选择“保存设置”。".into())}
   if diag && self.falcon.wanted==1{return Err("请先停用连狙，再开始仅视觉诊断。".into())}
   if !diag&&!self.falcon.bound{self.falcon.binding.apply(self.core.owner as HWND,self.falcon.saved.chord)?;self.falcon.bound=true;}
   let root=logical_exe().map_err(|e|e.to_string())?;let root=root.parent().ok_or("无法定位启动器目录")?;
   self.falcon_end_session();
   self.falcon.log.begin_engine_session();
   // Recording starts with the request, not the first returned sample, so
   // startup/authorization errors are not lost before DIAG is acknowledged.
   self.falcon.log.set_diagnostic(diag);
   if let Err(e)=self.falcon.engine.set_mode(root,if diag{ToolMode::Diagnostic}else{ToolMode::Mapping},self.falcon.saved.config()){
       self.falcon.log.record_control_failure(FailureKind::Setup,None);
       self.falcon.log.set_diagnostic(false);
       if diag{self.falcon.diag_note="诊断启动失败".into();}
       return Err(e)
   }
   if diag{self.falcon.diag_note="正在启动".into();} self.falcon.ready=false;self.falcon.started=Some(std::time::Instant::now());self.falcon.wanted=if diag{2}else{1};self.falcon_result(if diag{"正在启动仅视觉诊断…"}else{"正在启动工具…"});Ok(())
 }
 pub fn falcon_toggle_key(&mut self){if self.falcon.wanted!=2{self.falcon_action(16110);}}
 pub fn falcon_tick(&mut self)->bool{
   if self.qa||self.falcon.wanted==0{return false}
   let s=self.falcon.engine.snapshot();
   // Structural, whitelisted IPC diagnostics, not raw child content.
   if let Some(fault)=s.fault {self.falcon.log.record_failure(fault);}
   if !s.error.is_empty(){if self.falcon.wanted==2{self.falcon.diag_note="诊断未完成，请查看最近错误".into();}if s.fault.is_none(){self.falcon.log.record_control_failure(FailureKind::Transport,None);}self.falcon_end_session();self.falcon_result(s.error);return true}
   if s.enabled||s.diagnostic{
    if s.diagnostic{self.falcon.diag_note=if s.foreground{"诊断中 · 仅视觉"}else{"诊断中 · 等待游戏前台"}.into();}self.falcon.ready=true;self.falcon.started=None;self.falcon.log.set_diagnostic(s.diagnostic);if self.falcon.log.enabled(){
     self.falcon.log.record(Metrics{input:s.input,vision:s.visual_counts,hold:s.hold_counts,timing:s.timing,state:if s.foreground && (s.diagnostic || self.falcon.saved.visual) && matches!(s.gate,1|2){Some([s.enabled,true,s.gate==2])}else{None},target:Some([s.enabled,s.foreground]),..Default::default()});
    }
    self.falcon.message=if s.diagnostic{"仅视觉诊断，不发送鼠标输入"}else if s.foreground{"目标游戏位于前台"}else{"等待目标游戏前台"}.into();
   }else if self.falcon.ready || self.falcon.started.is_some_and(|i|i.elapsed()>std::time::Duration::from_secs(6)){
    if !self.falcon.ready{self.falcon.log.record_control_failure(FailureKind::Setup,None);}
    if self.falcon.wanted==2{self.falcon.diag_note="诊断已停止".into();}
    let msg=if self.falcon.ready{"工具已停止（紧急停用或工作进程退出）"}else{"工作进程未在时限内就绪，已停止"};self.falcon_end_session();self.falcon_result(msg);
   }
   true
 }
 pub fn falcon_model(&self)->tools_ui::Model{let f=&self.falcon;let s=f.engine.snapshot();let last=if let Some(v)=f.log.latest_diagnostic(){v.vision.map(|x|format!("诊断：成功 {} / 失败 {} / 等待 {}",x[0],x[1],x[2])).unwrap_or_default()}else{String::new()};
   tools_ui::Model{pinned:f.saved.pinned,enabled:s.enabled,visual:f.draft.visual,cps:f.draft.cps as i32,hold_ms:f.draft.hold as i32,hotkey:f.draft.chord.label(),target:f.draft.target.clone(),diagnostic:s.diagnostic || f.wanted==2 || (self.qa && f.log.diagnostic()),manual_log:f.log.manual(),effective_log:f.log.enabled(),diag_status:f.diag_note.clone(),visual_status:if s.vision.is_empty(){last}else{s.vision},failure_status:f.log.latest_failure().map(|v|v.entry.message.clone()).unwrap_or_default(),output_status:s.hook,rows:f.log.rows(None).map(|r|tools_ui::LogRow{id:r.id,time:r.time_text(),level:r.level.label().into(),source:r.source.label().into(),message:r.message.clone()}).collect()}
 }
 pub fn falcon_fixture(&mut self,id:usize){if !self.qa{return}
    let f=&mut self.falcon; let sample=Metrics{input:Some([9,9,50,50,1,0]),vision:Some([87,0,1,39,48,0,0,0]),target:Some([false,false]),..Default::default()};
    match id{16290=>{f.log.begin_engine_session();f.log.set_diagnostic(true);f.log.record(Metrics{input:None,..sample});f.log.flush();f.diag_note="隔离样例 · 仅视觉诊断（未采集、未发送输入）".into();},16291=>{f.log.set_diagnostic(false);f.diag_note="隔离样例 · 诊断结束，已恢复日志设置".into();},16292 if f.log.manual()=>{f.log.record(sample);f.log.flush();f.diag_note="隔离样例 · 正常手动日志（未运行引擎）".into();},16293=>{f.log.record_control_failure(FailureKind::Setup,Some(0x80004005));f.diag_note="隔离样例 · 模拟启动失败，未启动采集".into();},16294=>{f.diag_note="隔离样例 · 已失焦，故障信息仍保留".into();},_=>{}}
 }
 pub fn falcon_action(&mut self,id:usize){
   if self.tool_ui.get_mut().action(id){self.focus=self.tool_ui.get_mut().requested_focus();return}
   let res:Result<(),String>=(||{match id{
   16127=>{
     let f=&mut self.falcon;
     let mut next=f.saved.clone();
     next.pinned=!next.pinned;
     if !self.qa {business::save(FILE,&next.encode()).map_err(|e|format!("未能保存托盘设置：{e}"))?;}
     f.draft.pinned=next.pinned;
     f.saved=next;
     let pinned=f.saved.pinned;
     self.falcon_result(if pinned{"已固定到启动器托盘右键菜单"}else{"已取消托盘固定"});
   },
   16110=>{if self.falcon.wanted==2{return Err("请先结束仅视觉诊断，再开启连狙。".into())}if self.falcon.wanted==1{self.falcon_end_session();self.falcon_result("工具已停用");}else{self.falcon_start(false)?;}},
   16121=>{if self.falcon.wanted==2{self.falcon_end_session();self.falcon.diag_note="已结束".into();self.falcon_result("诊断已结束，日志恢复到先前的手动设置。")}else{self.falcon_start(true)?;}},
   16122=>{if self.falcon.wanted==2||self.falcon.log.diagnostic(){return Err("诊断期间自动记录，结束后恢复手动设置。".into())}let next=!self.falcon.log.manual();self.falcon.log.set_manual(next);},
   16125|16126=>{if self.qa{return Err("只读审核不写剪贴板或导出文件。".into())}self.falcon.log.flush();if self.falcon.log.len()==0{return Err("暂无可导出的日志。".into())}let text=self.falcon.log.to_text(None);if id==16125{if !action::copy_text(self.core.owner,&text){return Err("未能复制日志，请稍后重试。".into())}self.falcon_result("已复制本次会话的全部日志");}else if let Some(p)=choose(self.core.owner,true){if p.extension().is_none_or(|x|!x.eq_ignore_ascii_case("txt")){return Err("请选择 .txt 文本文件。".into())}fs::write(p,text.as_bytes()).map_err(|e|e.to_string())?;self.falcon_result("已导出本机日志");}},
   16111..=16118=>{if self.falcon.wanted!=0{return Err("请先停用工具或结束诊断，再修改设置。".into())}
    let h=self.core.owner as HWND;let f=&mut self.falcon;match id{
     16111=>f.draft.cps=f.draft.cps.saturating_sub(1).max(2),16112=>f.draft.cps=(f.draft.cps+1).min(16),16113=>f.draft.hold=f.draft.hold.saturating_sub(10).max(100),16114=>f.draft.hold=(f.draft.hold+10).min(600),16115=>f.draft.visual=!f.draft.visual,
     16116=>{if !h.is_null(){if let Some(chord)=tool_keys::record(h,f.draft.chord)?{f.draft.chord=chord;}}},
     16117=>{if self.qa{return Err("只读审核：未读取实际游戏路径。".into())}if let Some(p)=choose(h as isize,false){let p=p.to_string_lossy().to_string();if !valid_target(&p){return Err("请选择已安装客户端的 lifeafter.exe，本工具不接受其他程序。".into())}f.draft.target=p;}},
     16118=>{if self.qa{f.saved=f.draft.clone();self.falcon_result("仅在审核会话中暂存，未写入用户配置。");return Ok(())}
      let old=f.saved.chord;f.binding.apply(h,f.draft.chord)?;f.bound=true;
      if let Err(e)=business::save(FILE,&f.draft.encode()){if f.binding.apply(h,old).is_err(){f.binding.clear();f.bound=false;}return Err(format!("未能保存工具设置：{e}"))}
      f.saved=f.draft.clone();self.falcon_result("工具设置已保存");}
     _=>{}
    }
   },
   _=>{}
  }Ok(())})();if let Err(e)=res{self.falcon_result(e);}
 }
}
#[cfg(test)] mod tests{use super::*;#[test]fn tool_config_round_trip_safe_defaults(){let s=Settings::default();assert_eq!(Settings::decode(&s.encode()),Some(s));assert!(Settings::decode(&json!({"schema":2})).is_none());}#[test]fn invalid_target_and_hotkey_refused(){for target in [r"\\host\lifeafter.exe",r"C:\Windows\notepad.exe","lifeafter.exe"]{assert!(!valid_target(target))}let mut v=Settings::default().encode();v["key"]=json!(122);assert!(Settings::decode(&v).is_none());}#[test]fn nav_retains_settings_and_old_pages(){assert_eq!(page::nav_step(5,1),46);assert_eq!(page::nav_step(16,1),36);assert_eq!(page::nav_step(6,1),37);}}
#[cfg(test)] mod rc2_acceptance_tests{
    use super::*;
    #[test] fn diagnostic_error_survives_focus_loss_and_stop() {
        let core=backend::Core::from_state(json!({}),vec![]);
        let mut a=App::initial(PathBuf::from(ROOT),true,core);
        assert!(!a.falcon_model().effective_log);
        a.falcon_fixture(16290);
        assert!(a.falcon_model().effective_log);
        a.falcon_fixture(16293);
        let failure=a.falcon_model().failure_status;
        assert!(failure.contains("80004005"));
        assert!(!a.falcon_model().rows.is_empty());
        a.falcon_fixture(16294);
        assert_eq!(a.falcon_model().failure_status,failure);
        a.falcon_fixture(16291);
        assert_eq!(a.falcon_model().failure_status,failure);
        assert!(!a.falcon_model().effective_log);
        a.falcon_fixture(16290);
        assert!(a.falcon_model().failure_status.is_empty());
        assert!(a.falcon_model().effective_log);
    }
}

#[cfg(test)]
mod tray_tests {
 use super::*;
 #[test] fn pin_is_independent_of_draft_and_mode(){
   let mut a=App::initial(PathBuf::from(ROOT),true,backend::Core::from_state(json!({}),vec![]));
   let mut old=Settings::default().encode();
   old.as_object_mut().unwrap().remove("trayPinned");
   assert!(!Settings::decode(&old).unwrap().pinned);
   assert_eq!(a.falcon_tray(),None);
   a.falcon_action(16112);
   a.falcon_action(16127);
   assert_eq!(a.falcon.saved.cps,8);
   assert_eq!(a.falcon.draft.cps,9);
   assert_eq!(a.falcon_tray(),Some(TrayAction::Unsaved));
   a.falcon_action(16118);
   assert!(Settings::decode(&a.falcon.saved.encode()).unwrap().pinned);
   assert_eq!(a.falcon_tray(),Some(TrayAction::Start));
   a.falcon.wanted=2;
   assert_eq!(a.falcon_tray(),Some(TrayAction::Diagnostic));
   a.falcon.wanted=1;
   assert_eq!(a.falcon_tray(),Some(TrayAction::Stop));
   a.falcon_action(16110);
   assert_eq!(a.falcon_tray(),Some(TrayAction::Start));
   a.falcon_action(16127);
   assert_eq!(a.falcon_tray(),None);
 }
}
