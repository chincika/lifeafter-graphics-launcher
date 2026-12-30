mod handoff;
mod handoff_windows;
pub(crate) use handoff_windows::verify_target as verify_handoff_target;
use crate::business::{load, now, save};
use serde_json::{json, Value as V};
use std::{
    collections::HashMap,
    mem::{size_of, zeroed},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Diagnostics::ToolHelp::*, ProcessStatus::*, Threading::*},
    UI::WindowsAndMessaging::*,
};
pub static BACK: AtomicBool = AtomicBool::new(false);
#[derive(Default)]
struct Data {
    items: Vec<V>,
    sessions: Vec<V>,
    enabled: bool,
    identity: Identity,
    last: u64,
    saved: u64,
    history_blocked: bool,
}
fn data() -> &'static Mutex<Data> {
    static D: OnceLock<Mutex<Data>> = OnceLock::new();
    D.get_or_init(|| {
        let mut d = Data {
            enabled: load("record.json") != Some(json!(false)),
            identity: Identity { preferred: load("primary.json").and_then(|v|v.as_str().map(str::to_owned)).unwrap_or_default(), ..Default::default() },
            ..Default::default()
        };
        let file=crate::business::folder().join("history.json");
        match std::fs::metadata(&file) {
            Ok(m) if m.is_file() && m.len()<=64*1024*1024 => match std::fs::read(&file).ok().and_then(|b|serde_json::from_slice::<Vec<V>>(&b).ok()) {
                Some(rows) if rows.iter().all(|s|s.is_object()&&s["from"].is_u64()&&s["startedAt"].is_u64()&&s["pid"].is_u64()) => d.sessions=rows,
                _=>d.history_blocked=true,
            },
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>(),
            _=>d.history_blocked=true,
        }
        if d.history_blocked {crate::log("启动记录无法安全读取；保留旧文件，本次不会覆盖它。");}
        for s in &mut d.sessions {
            s["active"] = json!(false); clear_pending(s);
        }
        Mutex::new(d)
    })
}
pub fn instance_count()->usize{data().lock().unwrap().items.len()}
pub fn tray_status()->String {let n=instance_count();if n==0{"当前没有运行中的游戏".into()}else{format!("{n} 个游戏实例运行中")}}
pub fn running() -> bool {
    !data().lock().unwrap().items.is_empty()
}
fn account(title: &str) -> String {
    static ID: OnceLock<regex::Regex> = OnceLock::new();
    let pattern = ID.get_or_init(|| {
        regex::Regex::new(
            r"(?i)(?:游戏\s*ID|角色\s*ID|UID|ID)\s*[:：#-]?\s*([A-Za-z0-9_\-一-鿿]{2,32})",
        )
        .unwrap()
    });
    if let Some(c) = pattern.captures(title) {
        return c[1].to_owned();
    }
    let first = title.split(" - ").next().unwrap_or("").trim();
    if (2..=32).contains(&first.chars().count())
        && first != "明日之后"
        && !first.eq_ignore_ascii_case("LifeAfter")
        && title.contains(" - ")
    {
        first.to_owned()
    } else {
        String::new()
    }
}
unsafe extern "system" fn window(hwnd: HWND, l: LPARAM) -> i32 {
    let sizes = &mut *(l as *mut HashMap<u32, (i32, i32, String)>);
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if let Some(size) = sizes.get_mut(&pid) {
        let mut r: RECT = zeroed();
        if IsWindowVisible(hwnd) != 0 && GetClientRect(hwnd, &mut r) != 0 && r.right > size.0 {
            let mut buf = [0u16; 512];
            let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), 512).max(0) as usize;
            *size = (
                r.right,
                r.bottom,
                account(&String::from_utf16_lossy(&buf[..n])),
            )
        }
    }
    1
}
fn ticks(t: FILETIME) -> u64 {
    ((t.dwHighDateTime as u64) << 32) + t.dwLowDateTime as u64
}
fn capture(track:bool) -> Option<(Vec<V>,Vec<V>)> {
    unsafe {
        let snapshot_start=handoff_windows::stamp();
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut e: PROCESSENTRY32W = zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as _;
        let mut more = Process32FirstW(snap, &mut e);
        let mut items = vec![];
        let mut brokers = vec![];
        let mut sizes = HashMap::<u32, (i32, i32, String)>::new();
        while more != 0 {
            let name = String::from_utf16_lossy(
                &e.szExeFile[..e.szExeFile.iter().position(|&c| c == 0).unwrap_or(260)],
            )
            .to_ascii_lowercase();
            let broker=name=="mrzh_launcher.exe";
            if matches!(name.as_str(), "lifeafter.exe" | "mingrizhihou.exe") || (track && broker) {
                let pid = e.th32ProcessID;
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if !h.is_null() {
                    let mut mem: PROCESS_MEMORY_COUNTERS = zeroed();
                    let len = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
                    mem.cb = len;
                    K32GetProcessMemoryInfo(h, &mut mem, len);
                    let (mut a, mut b, mut c, mut d) = (zeroed(), zeroed(), zeroed(), zeroed());
                    if GetProcessTimes(h, &mut a, &mut b, &mut c, &mut d) != 0 {
                        let start = (ticks(a) / 10000).saturating_sub(11644473600000);
                        let mut image = vec![0u16; 32768];
                        let mut length=image.len() as u32;
                        let exe=if QueryFullProcessImageNameW(h,0,image.as_mut_ptr(),&mut length)!=0 {String::from_utf16_lossy(&image[..length as usize])}else{String::new()};
                        // A handle opened after the snapshot may identify a recycled PID.
                        let raw=if ticks(a)<=snapshot_start {ticks(a)}else{0};
                        if broker{brokers.push(json!({"pid":pid,"parentPid":e.th32ParentProcessID,"imagePath":exe,"rawBirth":raw}));}
                        else{
                        sizes.insert(pid, (0, 0, String::new()));
                        items.push(json!({"pid":pid,"parentPid":e.th32ParentProcessID,"imagePath":exe,"name":format!("实例_{pid}"),"startedAt":start,"runningSeconds":now().saturating_sub(start)/1000,"workingSetBytes":mem.WorkingSetSize,"ticks":ticks(c)+ticks(d),"rawBirth":raw}));
                        }
                    }else if track { brokers.push(json!({"pid":pid,"parentPid":e.th32ParentProcessID})); }
                    CloseHandle(h);
                }else if track { brokers.push(json!({"pid":pid,"parentPid":e.th32ParentProcessID})); }
            }
            more = Process32NextW(snap, &mut e);
        }
        let last = GetLastError(); CloseHandle(snap); if last != 18 { return None; }
        if !items.is_empty() {
            EnumWindows(Some(window), &mut sizes as *mut _ as isize);
            for i in &mut items {
                let (w, h, name) = &sizes[&(i["pid"].as_u64()? as u32)];
                if !name.is_empty() {
                    i["name"] = json!(name);
                }
                i["width"] = json!(w);
                i["height"] = json!(h)
            }
        }
        Some((items,brokers))
    }
}
fn same(x: &V, y: &V) -> bool {
    x["pid"] == y["pid"] && x["startedAt"] == y["startedAt"]
}
fn placeholder(name: &str) -> bool {
    name.is_empty() || name == "主号" || name == "小号" || name.starts_with("实例_")
        || name.strip_prefix("小号").is_some_and(|s| !s.trim().is_empty() && s.trim().chars().all(|c| c.is_ascii_digit()))
}
fn clear_pending(s: &mut V) {
    if let Some(m) = s.as_object_mut() { m.remove("pending"); m.remove("pendingAt"); }
}
fn sync_sessions(sessions: &mut Vec<V>, items: &[V], enabled: bool, t: u64) -> bool {
    let mut dirty = false;
    for s in sessions.iter_mut() {
        if s["active"] == true && (!enabled || !items.iter().any(|i| same(i,s))) {
            s["active"] = json!(false);
            clear_pending(s);
            dirty=true;
        }
    }
    if !enabled { return dirty; }
    for i in items {
        let name = i["name"].as_str().unwrap_or("");
        let mut switch_at=None;
        if let Some(s) = sessions.iter_mut().rev().find(|s| same(s,i) && s["active"]==true) {
            let current = s["account"].as_str().unwrap_or("");
            if current == name || placeholder(name) {
                if !s["pending"].is_null() { clear_pending(s); dirty=true; }
            } else if placeholder(current) {
                s["account"]=json!(name);
                clear_pending(s);
                dirty=true;
            } else if s["pending"]==name {
                let at=s["pendingAt"].as_u64().unwrap_or(t).clamp(s["from"].as_u64().unwrap_or(t).min(t),t);
                s["active"]=json!(false);
                s["endedAt"]=json!(at);
                s["durationMs"]=json!(at.saturating_sub(s["from"].as_u64().unwrap_or(at)));
                clear_pending(s);
                switch_at=Some(at);
                dirty=true;
            } else {
                s["pending"]=json!(name);
                s["pendingAt"]=json!(t);
                dirty=true;
            }
        }
        if !sessions.iter().any(|s| same(s,i) && s["active"]==true) {
            let prior=sessions.iter().any(|s| same(s,i) && s["account"]==name);
            sessions.push(json!({"pid":i["pid"],"account":name,"startedAt":i["startedAt"],"from":switch_at.unwrap_or(t),"active":true,"countsAsLaunch":switch_at.is_some() || !prior}));
            dirty=true;
        }
        if let Some(s)=sessions.iter_mut().rev().find(|s| same(s,i) && s["active"]==true) {
            s["endedAt"]=json!(t);
            s["durationMs"]=json!(t.saturating_sub(s["from"].as_u64().unwrap_or(t)));
        }
    }
    dirty
}
fn interval_for(back: bool, remote: usize, running: bool) -> u64 {
    match (back,remote>0,running) {
        (false,_,_)=>2000,
        (true,true,true)=>3000,
        (true,true,false)|(true,false,true)=>5000,
        (true,false,false)=>15000,
    }
}
pub fn interval_ms() -> u64 {
    let d=data().lock().unwrap();
    let base=interval_for(BACK.load(Ordering::Relaxed),crate::hub::remote_clients(),!d.items.is_empty());
    if d.identity.pending.is_empty(){base}else{base.min(2000)}
}
static WORKER: OnceLock<std::thread::Thread> = OnceLock::new();
static RESCHEDULE: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);
pub fn wake() {
    RESCHEDULE.store(true,Ordering::Relaxed);
    if let Some(t)=WORKER.get() { t.unpark(); }
}
pub fn set_background(back:bool) {
    if BACK.swap(back,Ordering::Relaxed)!=back { wake(); }
}

static CAPTURE: Mutex<()> = Mutex::new(());
pub fn refresh() {
    let Ok(_guard) = CAPTURE.lock() else { return };
    if STOP.load(Ordering::Relaxed) { return; } let track=!data().lock().unwrap().identity.pending.is_empty();
    let Some((mut items,brokers)) = capture(track) else { return };
    let mut d = data().lock().unwrap();
    let t = now(); if t < d.last { return; }
    let mut dirty = false;
    let threads = std::thread::available_parallelism()
        .map(|x| x.get())
        .unwrap_or(1);
    for i in &mut items {
        if let Some(old) = d.items.iter().find(|o| same(i, o)) {
            let delta = i["ticks"]
                .as_u64()
                .unwrap()
                .saturating_sub(old["ticks"].as_u64().unwrap());
            i["cpuPercent"] = json!(
                delta as f64 / 100.0 / (t.saturating_sub(d.last)).max(1) as f64 / threads as f64
            )
        }
    }
    let before = d.identity.preferred.clone();
    let actions = d.identity.observe(&items,&brokers,t);
    if before != d.identity.preferred { if let Err(e)=save("primary.json",&json!(d.identity.preferred)){crate::log(&format!("保存主号失败：{e}"));} }
    let enabled=d.enabled;
    dirty |= sync_sessions(&mut d.sessions,&items,enabled,t);
    if !d.history_blocked && (dirty || (!items.is_empty() && enabled && t.saturating_sub(d.saved) >= 60000)) {
        if save("history.json", &json!(d.sessions)).is_ok() {
            d.saved = t
        }
    }
    d.items = items;
    d.last = t;
    drop(d);
    for (preset,id,path,reply) in actions {
        let result=crate::hub::schedule_handoff(&preset,id.pid,id.raw,&path)
            .map(|_|(id.pid,handoff_windows::birth(id.raw)))
            .map_err(|e|format!("已确认客户端 PID {}，调度未生效：{e}",id.pid));
        if let Err(e)=&result{crate::log(e)}
        let _=reply.send(result);
    }
}
pub fn dispatch(op:String,value:u64)->Result<V,String>{dispatch_checked(op,value,None)}
pub fn select_instance(pid:u64,birth:u64)->Result<V,String>{dispatch_checked("primary".into(),pid,Some(birth))}
fn dispatch_checked(op:String,value:u64,expected:Option<u64>)->Result<V,String>{
    let mut d = data().lock().map_err(|_| "监控暂不可用")?;
    match op.as_str() {
        "record" => {
            save("record.json", &json!(value != 0))?;
            d.enabled = value != 0;
            if !d.enabled {
                if sync_sessions(&mut d.sessions,&[],false,now()) && !d.history_blocked {
                    save("history.json",&json!(d.sessions))?;
                }
            }
            drop(d);
            refresh();
            return Ok(json!({"ok":true,"value":value!=0}));
        }
        "primary" => {
            if !d.items.iter().any(|i| i["pid"] == value && expected.is_none_or(|b|i["startedAt"]==b)) {
                return Err("实例已退出".into());
            }
            let row=d.items.iter().find(|i|i["pid"]==value).unwrap().clone();
            let name=known(&row).unwrap_or("").to_string();
            save("primary.json",&json!(name))?;
            d.identity.preferred=name;
            d.identity.selected=key(&row);
            d.identity.selected_raw=row["rawBirth"].as_u64().filter(|n|*n!=0);
            for p in &mut d.identity.pending {p.main=false;}

        }
        _ => {}
    }
    let mut items = d.items.clone();
    super::hub::decorate(&mut items);
    for i in &mut items {
        i["isPrimary"] = json!(d.identity.selected.is_some() && key(i)==d.identity.selected);
        if let Some(obj)=i.as_object_mut(){obj.remove("rawBirth");obj.remove("imagePath");obj.remove("parentPid");obj.remove("ticks");}
    }
    Ok(json!({"ok":true,"enabled":d.enabled,"data":{"instances":items,"capturedAt":d.last}}))
}
pub fn start() {
    refresh();
    std::thread::spawn(|| {
        use std::time::{Duration,Instant};
        let _=WORKER.set(std::thread::current());
        let mut last_capture=Instant::now();
        let mut last_recover=Instant::now();
        while !STOP.load(Ordering::Relaxed) {
            let capture_every=Duration::from_millis(interval_ms());
            let recover_every=Duration::from_secs(if BACK.load(Ordering::Relaxed){5}else{2});
            if RESCHEDULE.swap(false,Ordering::Relaxed) || last_capture.elapsed()>=capture_every {
                refresh();
                last_capture=Instant::now();
            }
            if last_recover.elapsed()>=recover_every {
                crate::hub::recover();
                last_recover=Instant::now();
            }
            std::thread::park_timeout(capture_every.saturating_sub(last_capture.elapsed()).min(recover_every.saturating_sub(last_recover.elapsed())).max(Duration::from_millis(1)));
        }
    });
}
pub fn finish() {
    STOP.store(true,Ordering::Relaxed);
    wake();
    let Ok(_guard)=CAPTURE.lock() else {return;};
    if let Ok(mut d)=data().lock() {
        sync_sessions(&mut d.sessions,&[],false,now());
        if !d.history_blocked && !d.sessions.is_empty() {
            if let Err(e)=save("history.json",&json!(d.sessions)) {crate::log(&format!("保存启动记录失败: {e}"));}
        }
    }
}
#[derive(Default)]
struct Identity {
    selected: Option<(u32,u64)>,
    selected_raw: Option<u64>,
    preferred: String,
    pending: Vec<Intent>,
}
type LaunchAck=Result<(u32,u64),String>;
type Acknowledge=std::sync::mpsc::Sender<LaunchAck>;
struct Intent {reply:Acknowledge,chain:handoff::Chain<handoff_windows::Pin>,root:std::path::PathBuf,main:bool,preset:String}
fn key(row:&V)->Option<(u32,u64)>{Some((row["pid"].as_u64()?.try_into().ok()?,row["startedAt"].as_u64()?))}
fn known(row:&V)->Option<&str>{row["name"].as_str().map(str::trim).filter(|v|!placeholder(v)&&v.chars().count()<=80)}
impl Identity {
    fn observe(&mut self,rows:&[V],brokers:&[V],t:u64)->Vec<(String,handoff::Id,std::path::PathBuf,Acknowledge)>{
        use handoff::{Row,Id};
        use std::path::{Path,PathBuf};
        let has_pending_main=self.pending.iter().any(|p|p.main);
        self.selected=self.selected.filter(|k|rows.iter().any(|r|key(r)==Some(*k) && self.selected_raw.is_none_or(|raw|r["rawBirth"]==raw)));
        if self.selected.is_none(){self.selected_raw=None;}
        let mut jobs=vec![];
        let mut paths:Vec<(Id,u32,PathBuf,bool)>=Vec::new();
        if !self.pending.is_empty(){
            for r in rows.iter().chain(brokers){
                let Some(pid)=r["pid"].as_u64().and_then(|p|u32::try_from(p).ok()) else {continue};
                let raw=r["rawBirth"].as_u64().unwrap_or(0);
                let Some(pp)=r["parentPid"].as_u64().and_then(|p|u32::try_from(p).ok()) else {continue};
                let path=r["imagePath"].as_str().map(Path::new).filter(|p|p.is_absolute() && raw!=0)
                    .and_then(|p|std::fs::canonicalize(p).ok()).unwrap_or_default();
                paths.push((Id{pid,raw},pp,path,r["width"].as_i64().unwrap_or(0)>0 && r["height"].as_i64().unwrap_or(0)>0));
            }
        }
        self.pending.retain_mut(|intent|{
            if t.saturating_sub(handoff_windows::birth(intent.chain.entry().raw))>120000{
                let _=intent.reply.send(Err("120 秒内未确认唯一客户端，未应用调度。".into()));crate::log("启动已派发，但未能在 120 秒内唯一确认目标游戏客户端；未指定主号或应用调度。");return false
            }
            let observed:Vec<_>=paths.iter().map(|(id,parent,path,ready)|Row{id:*id,parent:*parent,role:handoff_windows::role(&intent.root,path),ready:*ready}).collect();
            if let Some(id)=intent.chain.step(&observed,|r|{
                let entry=paths.iter().find(|p|p.0==r.id)?;
                handoff_windows::Pin::reopen(r.id,&entry.2)
            }){
                let Some((_,_,expected,_))=paths.iter().find(|p|p.0==id) else {return true};
                // Pin/revalidate the terminal on the same object before assigning a name.
                let Some(_guard)=handoff_windows::Pin::reopen(id,expected) else {return true};
                let birth=handoff_windows::birth(id.raw);
                if intent.main { self.selected=Some((id.pid,birth));self.selected_raw=Some(id.raw);
                    self.preferred=rows.iter().find(|r|key(r)==Some((id.pid,birth))).and_then(known).unwrap_or("").to_string();
                }
                crate::log(&format!("已确认游戏窗口 PID {}，创建时间 {}，预设 {}，将核对调度。",id.pid,birth,intent.preset));
                jobs.push((intent.preset.clone(),id,expected.clone(),intent.reply.clone()));false
            }else{true}
        });
        if !has_pending_main && self.selected.is_none() && !self.preferred.is_empty(){
            let mut matches=rows.iter().filter(|r|known(r)==Some(&self.preferred));
            if let Some(r)=matches.next(){if matches.next().is_none(){self.selected=key(r);self.selected_raw=r["rawBirth"].as_u64().filter(|v|*v!=0)}}
        }
        if let Some(k)=self.selected{
            if let Some(n)=rows.iter().find(|v|key(v)==Some(k)).and_then(known){self.preferred=n.to_string();}
        }
        jobs
    }
}
pub fn queue_launched(child:&std::process::Child,root:&std::path::Path,path:&std::path::Path,preset:&str,main:bool)->Option<std::sync::mpsc::Receiver<LaunchAck>>{
    if crate::hub::test(){return None}
    let (reply,ack)=std::sync::mpsc::channel();
    use std::os::windows::io::AsHandle;
    use handoff::{Held,Role};
    let pin=(||{
        let root=std::fs::canonicalize(root).ok()?;
        let path=std::fs::canonicalize(path).ok()?;
        let role=handoff_windows::role(&root,&path);
        if !matches!(role,Role::Entry|Role::Legacy|Role::Binary){return None;}
        let h=child.as_handle().try_clone_to_owned().ok()?;
        let pin=handoff_windows::Pin::from_owned(h,child.id(),&path)?;
        Some((root,role,pin))
    })();
    let Some((root,role,pin))=pin else{crate::log("启动已派发；启动进程身份不可验证，未请求主号或调度。");return None};
    {
        let mut d=data().lock().unwrap();
        if d.identity.pending.iter().any(|p|p.chain.entry()==pin.id()){return None;}
        if d.identity.pending.len()>=8 { d.identity.pending.remove(0); }
        if main {for p in &mut d.identity.pending {p.main=false;}}
        d.identity.pending.push(Intent{reply,chain:handoff::Chain::new(pin,role),main,preset:preset.into(),root});
    }
    wake();Some(ack)
}
#[cfg(test)]
mod runtime08_identity {
    use super::*;
    fn row(pid:u32,start:u64,name:&str)->V{json!({"pid":pid,"startedAt":start,"name":name})}
    #[test] fn pid_reuse_late_name_and_saved_preference(){
        let mut d=Identity{selected:Some((8,112)),..Default::default()};
        d.observe(&[row(8,112,"Alpha")],&[],220);assert_eq!(d.preferred,"Alpha");
        d.observe(&[row(8,300,"Beta")],&[],400);assert!(d.selected.is_none());
        d.observe(&[row(12,450,"Alpha")],&[],460);assert_eq!(d.selected,Some((12,450)));
    }
}

#[cfg(test)]
mod checks {
    use super::*;
    #[test]
    fn game_id() {
        assert_eq!(account("示例玩家 -  - 一区 - 明日之后"), "示例玩家");
        assert_eq!(account("明日之后 UID：A123"), "A123");
        assert_eq!(account("明日之后"), "");
    }
}
pub fn merge_v4(rows:Vec<V>)->Result<V,String>{
    use std::io::Write;
    let mut d=data().lock().map_err(|_|"历史记录暂不可用")?;
    if d.history_blocked{return Err("当前 V5 记录无法安全读取。为保护原文件，未执行导入。".into())}
    let mut merged=d.sessions.clone();
    let (added,updated)=merge_rows(&mut merged,rows);
    if added+updated==0{return Ok(json!({"ok":true,"text":"已核对，未发现需要导入的新记录。"}))}
    let path=crate::business::folder();std::fs::create_dir_all(&path).map_err(|e|e.to_string())?;
    let encoded=serde_json::to_vec(&merged).map_err(|e|e.to_string())?;
    if encoded.len()>64*1024*1024{return Err("合并后记录超过容量限制，未作更改。".into())}
    let backup=path.join(format!("导入前启动记录-{}.json",uuid::Uuid::new_v4()));
    let mut f=std::fs::OpenOptions::new().write(true).create_new(true).open(&backup).map_err(|e|e.to_string())?;
    f.write_all(&serde_json::to_vec(&d.sessions).map_err(|e|e.to_string())?).and_then(|_|f.sync_all()).map_err(|e|e.to_string())?;
    save("history.json",&json!(merged))?;d.sessions=merged;d.saved=now();
    Ok(json!({"ok":true,"text":format!("已导入 {added} 条、更新 {updated} 条。合并前备份：{}",backup.display())}))
}
fn merge_rows(v:&mut Vec<V>,incoming:Vec<V>)->(usize,usize){
    let mut keys=std::collections::HashMap::new();
    for (i,r) in v.iter().enumerate(){if let Some(k)=r["v4id"].as_str(){keys.insert(k.to_owned(),i);}}
    let(mut added,mut updated)=(0,0);
    for row in incoming{
        let k=row["v4id"].as_str().unwrap().to_owned();
        if let Some(&i)=keys.get(&k){
            if row["endedAt"].as_u64()>v[i]["endedAt"].as_u64(){v[i]=row;updated+=1;}
        }else{
            keys.insert(k,v.len());v.push(row);added+=1;
        }
    }
    (added,updated)
}
#[test] fn runtime08_import_idempotence(){
 let row=|end:i32|json!({"v4id":"12:150:125","endedAt":end,"pid":12,"from":150,"account":"A"});
 let base=json!({"from":77,"pid":5,"account":"native"});
 let mut v=vec![base.clone()];assert_eq!(merge_rows(&mut v,vec![row(181),row(181)]),(1,0));assert_eq!(merge_rows(&mut v,vec![row(181)]),(0,0));
 assert_eq!(merge_rows(&mut v,vec![row(200)]),(0,1));assert_eq!(v.len(),2);assert_eq!(v[0],base);
}
pub fn sessions() -> Vec<V> {
    data().lock().unwrap().sessions.clone()
}
pub fn clients() -> Result<Vec<u32>, String> {
    unsafe {
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE {
            return Err("无法确认游戏进程".into());
        }
        let mut e: PROCESSENTRY32W = zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as _;
        let mut more = Process32FirstW(h, &mut e);
        let mut ids = vec![];
        while more != 0 {
            let name = String::from_utf16_lossy(
                &e.szExeFile[..e.szExeFile.iter().position(|&c| c == 0).unwrap_or(260)],
            )
            .to_ascii_lowercase();
            if matches!(
                name.as_str(),
                "mrzh_launcher.exe" | "lifeafter.exe" | "mingrizhihou.exe"
            ) {
                ids.push(e.th32ProcessID)
            }
            more = Process32NextW(h, &mut e)
        }
        let last = windows_sys::Win32::Foundation::GetLastError();
        CloseHandle(h);
        if last != 18 {
            return Err("进程枚举未完成".into());
        }
        Ok(ids)
    }
}
pub fn occupied() -> bool {
    !clients().is_ok_and(|v| v.is_empty())
}



#[test]
fn dot_back_and_remote_interval_matrix() {
    assert_eq!(interval_for(false,0,false),2000);
    assert_eq!(interval_for(true,0,false),15000);
    assert_eq!(interval_for(true,0,true),5000);
    assert_eq!(interval_for(true,1,true),3000);
    assert_eq!(interval_for(true,1,false),5000);
}
#[test]
fn dot_switch_counts_once_at_first_confirmed_sample() {
    let i=|name:&str,start:u64|json!({"pid":101,"startedAt":start,"name":name});
    let mut s=vec![];
    sync_sessions(&mut s,&[i("A1",100)],true,1000);
    sync_sessions(&mut s,&[i("B1",100)],true,2000);
    assert_eq!(s.len(),1);
    sync_sessions(&mut s,&[i("B1",100)],true,3400);
    assert_eq!(s.len(),2);
    assert_eq!(s[0]["endedAt"],2000);
    assert_eq!(s[0]["durationMs"],1000);
    assert_eq!(s[1]["from"],2000);
    assert_eq!(s[1]["countsAsLaunch"],true);
}
#[test]
fn dot_placeholder_transient_and_pause_resume() {
    let i=|name:&str,start:u64|json!({"pid":202,"startedAt":start,"name":name});
    let mut s=vec![];
    sync_sessions(&mut s,&[i("实例_202",100)],true,1000);
    sync_sessions(&mut s,&[i("A1",100)],true,2000);
    assert_eq!(s.len(),1);
    assert_eq!(s[0]["account"],"A1");
    sync_sessions(&mut s,&[i("B1",100)],true,3000);
    sync_sessions(&mut s,&[i("A1",100)],true,4000);
    assert_eq!(s.len(),1);
    sync_sessions(&mut s,&[i("A1",100)],false,5000);
    assert_eq!(s[0]["active"],false);
    assert_eq!(s[0]["endedAt"],4000);
    sync_sessions(&mut s,&[i("A1",100)],true,6000);
    assert_eq!(s.len(),2);
    assert_eq!(s[1]["countsAsLaunch"],false);
    sync_sessions(&mut s,&[i("A1",5000)],true,7000);
    assert_eq!(s.len(),3);
    assert_eq!(s[2]["countsAsLaunch"],true);
}
