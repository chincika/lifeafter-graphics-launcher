#![windows_subsystem = "windows"]
use serde_json::{json, Value as V};
use std::{env, fs, path::PathBuf, ptr::null_mut};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*, GdiPlus::*},
    System::LibraryLoader::GetModuleHandleW,
    UI::{HiDpi::*, WindowsAndMessaging::*},
};
type R<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
mod action;
mod notice13;
mod maintenance;
pub(crate) fn logical_exe()->std::io::Result<PathBuf>{hub::online::installer::hot12::logical_exe()}
mod frontend12;
mod backend;
mod panels14;
mod playback14;
mod video15;
mod editor15;
mod business;
mod flyout;
mod hub;
mod monitor;
mod profiles;
mod shell;
use profiles::{desired, preset, Native};
const PORTABLE: bool = option_env!("LA5_BUILD_PORTABLE").is_some();
const ROOT: &str = env!("TEMP");
fn runtime_dir() -> PathBuf {
    if !cfg!(test) {
        let data = crate::logical_exe().unwrap().with_file_name("data");
        if PORTABLE || hub::test() {
            data.join("runtime")
        } else {
            data.join("v5").join("runtime")
        }
    } else {
        PathBuf::from(ROOT)
    }
}
static GAME_TEMP: std::sync::OnceLock<[Option<std::ffi::OsString>; 2]> = std::sync::OnceLock::new();
static PRIOR: std::sync::OnceLock<Option<std::ffi::OsString>> = std::sync::OnceLock::new();
fn game_command(path: &std::path::Path) -> std::process::Command {
    let mut c = std::process::Command::new(path);
    if let Some(vars) = GAME_TEMP.get() {
        for (k, v) in ["TEMP", "TMP"].iter().zip(vars) {
            if let Some(value) = v {
                c.env(k, value);
            } else {
                c.env_remove(k);
            }
        }
    }
    if let Some(Some(v)) = PRIOR.get() {
        c.env("RTSSHooksCompatibility", v);
    } else {
        c.env_remove("RTSSHooksCompatibility");
    }
    c
}
fn log(s: &str) {
    use std::io::Write;
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(runtime_dir().join(format!("{}.log", std::process::id())))
    {
        let _ = writeln!(f, "{} {s}", business::now());
    }
}
mod media_ui;
mod crop_view;
mod crop_editor16;
mod hotfix_ui;
mod upgrade_ui;
fn event(_name: &str, _v: &V) {
    if _name == "hotfix" { hotfix_ui::event(_v); return; }
    if _name == "media" {
        media_ui::phase(_v.as_str().unwrap_or_default());
    }
    backend::DIRTY.store(true, std::sync::atomic::Ordering::Relaxed)
}
mod draw;
mod page;
mod rich;
mod views;
mod tools_ui; mod tool_engine; mod tool_log; mod tool_keys; mod falcon;
use draw::{Bitmap, Box4, Canvas};
use page::*;
use std::result::Result::Ok;
const PRESETS: [&str; 9] = [
    "超极致画质",
    "2K 120",
    "1080p 120",
    "1080p 60",
    "900p 120",
    "900p 60",
    "720p 60",
    "540p 60",
    "540p 25",
];
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn asset(s: &str) -> String {
    crate::logical_exe()
        .unwrap()
        .with_file_name(s)
        .to_string_lossy()
        .into()
}
fn fixture() -> Vec<Vec<u8>> {
    vec![
        br#"{"resolution":[2560,1440]}"#.to_vec(),
        br#"{"frame":4}"#.to_vec(),
        br#"{"yingguang_sen":1,"illum_auto_switch":0}"#.to_vec(),
    ]
}
struct App {
    tool_ui:std::cell::RefCell<tools_ui::ToolUi>,
    falcon:falcon::Controller,
    core: backend::Core,
    tab: usize,
    period: usize,
    recent_offset: usize,
    notice_offset: usize,
    last_refresh: std::time::Instant,
    media: usize,
    pan: (i32, i32),
    preview_dirty16: bool,
    count: usize,
    flags: [bool; 3],
    media_back: Option<Bitmap>,
    scroll: usize,

    p: usize,
    dark: bool,
    perf: bool,
    status: String,
    playback:Option<playback14::Preview>,
    panel:usize,
    draft:V,
    notice_focus:usize,
    resume_fps:bool,
    hover: usize,
    pressed: usize,
    qa: bool,
    focus: usize,
    buttons: Vec<(usize, Box4)>,
    cache: Option<(Bitmap, Bitmap)>,
    surface: Option<(usize, Bitmap)>,
    tool_scroll: i32,
    note_scroll: usize,
    dropped: Option<PathBuf>,
    coffee: Option<Bitmap>,
    frame: Option<Bitmap>,
    dir: PathBuf,
    history: Vec<String>,
    detail: Option<String>,
}
impl App {
    fn initial(dir: PathBuf, qa: bool, core: backend::Core) -> Self {
        App {
            tool_ui:Default::default(), falcon:Default::default(),
            core,
            tab: 0,
            period: 0,
            recent_offset: 0,
            notice_offset: 0,
            last_refresh: std::time::Instant::now(),
            media: 0,
            pan: (0, 0),
            preview_dirty16:false,
            count: 3,
            flags: [false, true, false],
            media_back: None,
            scroll: 0,

            dir,
            p: 0,
            dark: !qa && hub::dark_theme(),
            perf: true,
            playback:None,
            panel:0,draft:V::Null,
            notice_focus:0,resume_fps:false,
            hover: 0,
            pressed: 0,
            qa,
            focus: 0,
            status: "原生预览 · 仅操作隔离样本".into(),
            buttons: buttons(),
            cache: None,
            surface: None,
            tool_scroll: 0,
            note_scroll: 0,
            dropped: None,
            coffee: None,
            frame: None,
            history: vec![],
            detail: None,
        }
    }

    fn save(&mut self) -> R<()> {
        let out = desired(&fixture(), PRESETS[self.p], Native::default())?;
        fs::create_dir_all(&self.dir)?;
        let data = json!({"preset":self.p,"performance":self.perf,"dark":self.dark,"configs":out});
        let file = self.dir.join("sample.json");
        fs::write(&file, serde_json::to_vec(&data)?)?;
        if serde_json::from_slice::<V>(&fs::read(file)?)? != data {
            return Err("回读不一致".into());
        }
        self.history.push(format!("{} · 应用成功", PRESETS[self.p]));
        Ok(())
    }
    fn read(&mut self) -> R<()> {
        let v: V = serde_json::from_slice(&fs::read(self.dir.join("sample.json"))?)?;
        let p = v["preset"].as_u64().filter(|p| *p < 9).ok_or("无效档位")? as usize;
        if v["configs"] != json!(desired(&fixture(), PRESETS[p], Native::default())?) {
            return Err("样本校验失败".into());
        }
        self.p = p;
        self.perf = v["performance"] == true;
        self.dark = v["dark"] == true;
        self.cache = None;
        Ok(())
    }
    unsafe fn paint(&mut self, h: HWND) {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        let mut r = RECT::default();
        GetClientRect(h, &mut r);
        let (w, y) = (r.right, r.bottom);
        // Direct manipulation of an opaque viewport: repaint only the editor.
        let dirty=std::mem::take(&mut self.preview_dirty16);
        if dirty && self.tab==4 && self.media!=2 && self.media_available() && !self.core.modal() && self.panel==0 && self.core.upload["workPreview16"]==true && w>0 && y>0 {
            let region=crop_editor16::transient_rect(w,y);
            if let Some(f)=self.frame.as_ref().filter(|f|f.w==w && f.h==y) {
                if ps.rcPaint.left>=region.left && ps.rcPaint.top>=region.top && ps.rcPaint.right<=region.right && ps.rcPaint.bottom<=region.bottom{
                    let mut c=Canvas::new(f);
                    crop_editor16::paint(&mut c,&self.core.upload,self.core.edits);
                    c.finish();
                    BitBlt(dc,region.left,region.top,region.right-region.left,region.bottom-region.top,f.dc,region.left,region.top,SRCCOPY);
                    EndPaint(h,&ps);return;
                }
            }
        }
        if w > 0 && y > 0 {
            if self
                .cache
                .as_ref()
                .is_some_and(|(b, _)| b.w != w || b.h != y)
            {
                self.cache = None;
            }
            if self.frame.as_ref().is_none_or(|b| b.w != w || b.h != y) {
                self.frame = Some(Bitmap::new(dc, w, y));
                self.coffee = None;
                self.media_back = None;
            }
            if self.cache.is_none() {
                let b = Bitmap::new(dc, w, y);
                let c = Canvas::new(&b);
                let assets = draw::Assets::new();
                if self.media_back.is_none() {
                    let small = Bitmap::new(dc, w * 874 / 1600, y * 425 / 1025);
                    let preview = Canvas::new(&small);
                    preview.thumbnail(&assets);
                    preview.finish();
                    self.media_back = Some(small);
                }
                c.wall(self.dark, &assets);
                c.finish();
                let g = Bitmap::new(dc, w, y);
                let glass = Canvas::new(&g);
                glass.glass(self.dark, &assets);
                glass.finish();
                self.cache = Some((b, g));
                self.surface = None;
            }
            let f = self.frame.as_ref().unwrap();
            let (wall, glass) = self.cache.as_ref().unwrap();
            if self.tab==16 {self.tool_ui.get_mut().set_viewport(w,GetDpiForWindow(h));}
            let surface_id=if self.tab==4 && self.media==2 && self.media_available(){15}else{self.tab};
            let (active, surface) = self
                .surface
                .get_or_insert_with(|| (usize::MAX, Bitmap::new(dc, w, y)));
            if *active != surface_id {
                wall.copy(surface.dc);
                Canvas::place(surface, glass, surface_id, self.dark).finish();
                *active = surface_id;
            }
            surface.copy(f.dc);
            if self.tab == 6 {
                let code = self.coffee.get_or_insert_with(|| {
                    let i = Bitmap::new(dc, w * 187 / 1600, y * 187 / 1025);
                    let g = Canvas::new(&i);
                    g.image("support-coffee.png", (0, 0, 1600, 1025));
                    g.finish();
                    i
                });
                let (x, top) = (1279, 615);
                BitBlt(
                    f.dc,
                    w * x / 1600,
                    y * top / 1025,
                    code.w,
                    code.h,
                    code.dc,
                    0,
                    0,
                    SRCCOPY,
                );
            }
            if self.tab == 4 && self.media!=2 && self.media_available() {
                let mw = w * 874 / 1600;
                let mh = y * 425 / 1025;
                let image = self.media_back.get_or_insert_with(|| {
                    let i = Bitmap::new(dc, mw, mh);
                    let g = Canvas::new(&i);
                    g.image("installed-background.png", (0, 0, 1600, 1025));
                    g.finish();
                    i
                });
                BitBlt(
                    f.dc,
                    w * 310 / 1600,
                    y * 285 / 1025,
                    mw,
                    mh,
                    image.dc,
                    0,
                    0,
                    SRCCOPY,
                );
            }
            let mut c = Canvas::new(f);
            self.draw(&mut c);
            c.finish();
            if self.core.modal() {
                rich::popup(f, self);
            }
            f.copy(dc);
        }
        EndPaint(h, &ps);
    }
    unsafe fn hit(&self, h: HWND, l: LPARAM) -> usize {
        let mut r = RECT::default();
        GetClientRect(h, &mut r);
        let x = (l as i16 as i32) * 1600 / r.right.max(1);
        let y = ((l >> 16) as i16 as i32) * 1025 / r.bottom.max(1);
        self.control_at(x, y)
    }
    fn control_at(&self, x: i32, y: i32) -> usize {
        if self.core.modal() {
            return rich::hit(self, x, y);
        }
        if self.tab==4 && self.maintenance(backend::KINDS[self.media]).is_some(){
            if (1350..1520).contains(&x)&&(852..900).contains(&y)&&media_ui::recovery_available(&self.core.state){return 240}
            if (1250..1540).contains(&x)&&(638..682).contains(&y)&&media_ui::stoppable(){return 237}
        }
        if self.tab==16 && x>=260 && y>=65 {return self.tool_ui.borrow().hit(x,y);}
        if self.tab==7 && (703..912).contains(&x) && (597..643).contains(&y){return 268;}
        if self.tab == 6 && x > 286 && x < 1157 && y >= 154 && !(168..904).contains(&y) && y < 980 {
            return 0;
        }
        self.buttons
            .iter()
            .filter(|(id, _)| self.media_control_enabled(*id))

            .filter(|(id, _)| *id!=235 || self.media!=2)
            .filter(|(id, _)| {
                !matches!(id, 247..=249) || (self.media != 2 && (*id != 249 || self.media == 3))
            })
            .filter(|(id, _)| *id != 243 || matches!(self.media, 0 | 2))
            .filter(|(id, _)| {
                !matches!(id, 224 | 225) || self.core.updates()["awaitingConsent"] == true
            })
            .filter(|(id, _)| *id!=226 || upgrade_ui::manual_file(self.core.updates()).is_some())
            .filter(|(id, _)| !matches!(id,220..=226) || upgrade_ui::release_allowed(self.core.updates()))
            .filter(|(id, _)| *id!=303 || !upgrade_ui::local_test(self.core.updates()))
            .filter(|(id, _)| !matches!(id,220..=223) || self.release_check_enabled())
            .filter(|(id, _)| !matches!(id, 266 | 267) || self.core.list(true).len() > 6)
            .filter(|(id, _)| !(230..=234).contains(id) || self.fps_enabled(*id))
            .find(|(_, (a, b, w, z))| x >= *a && y >= *b && x < a + w && y < b + z)
            .map_or(0, |v| v.0)
    }
    fn act(&mut self, id: usize) {
        match id {
            1 | 199 => {
                self.dark = !self.dark;
                if !self.qa {
                    if let Err(e) = hub::save_theme(self.dark) {
                        self.status = format!("主题保存失败，{e}")
                    }
                }
                self.cache = None;
                self.surface = None;
                self.media_back = None
            }
            6 => self.perf = !self.perf,
            7 | 8 => {
                self.status = match self.save() {
                    Ok(()) => format!(
                        "{} · 已写入并验证隔离样本{}",
                        PRESETS[self.p],
                        if id == 8 {
                            "，预览不启动真实游戏"
                        } else {
                            ""
                        }
                    ),
                    Err(e) => format!("写入失败 · {e}"),
                }
            }
            9 => {
                self.status = match self.read() {
                    Ok(()) => "已读取隔离样本".into(),
                    Err(_) => "尚无有效样本，请先应用预设".into(),
                }
            }
            20..=24 => self.p = QUICK[id - 20],
            100..=108 => self.p = id - 100,
            30..=38 => self.go(if id == 38 { 6 } else { id - 30 }),
            150 => self.flags[0] = !self.flags[0],
            151 => self.count = (self.count + 1) % 4,
            152 => {
                self.status = format!("已预览 1 个主号与 {} 个小号的计划，不启动游戏", self.count)
            }
            160..=163 => {
                self.period = id - 160;
                self.recent_offset = 0
            }
            170..=173 => self.media = id - 170,
            180..=181 => {
                let i = id - 179;
                self.flags[i] = !self.flags[i];
                self.status = "仅预览开关外观，未修改系统和托盘设置".into()
            }
            195|196 if self.notice_focus>=5000=>{self.notice_focus=0;self.act(id)},
            195 => self.scroll = (self.scroll + 5).min(rich::bound(self)),
            196 => self.scroll = self.scroll.saturating_sub(5),
            10 => self.status = "目录选择已隔离，预览只使用测试样本".into(),
            11 => self.status = "预览未修改任何进程调度".into(),
            12 => self.go(7),
            13 => self.status = "隔离环境 · 无游戏实例".into(),
            _ => {}
        }
    }
}
thread_local! {static SOURCE:std::cell::Cell<HDC>=const{std::cell::Cell::new(null_mut())};}
unsafe fn slider(h: HWND, l: LPARAM, a: &mut App) {
    let mut r = RECT::default();
    GetClientRect(h, &mut r);
    let x = (l as i16 as i32) * 1600 / r.right.max(1);
    a.core.edits = (100 + ((x - 1259).clamp(0, 271) * 300 + 135) / 271) as usize;
    repaint(h);
}
unsafe fn repaint(h: HWND) {
    InvalidateRect(h, null_mut(), 0);
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    thread_local! {static ROUTING: std::cell::Cell<bool> = const {std::cell::Cell::new(false)};}
    if ROUTING.get() {
        return match m {
            WM_PRINTCLIENT => {
                let src = SOURCE.get();
                if !src.is_null() {
                    let mut r = RECT::default();
                    GetClientRect(h, &mut r);
                    BitBlt(w as HDC, 0, 0, r.right, r.bottom, src, 0, 0, SRCCOPY);
                }
                0
            }
            WM_CLOSE | WM_COMMAND | WM_TIMER => 0,
            _ => DefWindowProcW(h, m, w, l),
        };
    }
    let ptr = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut App;
    if ptr.is_null() {
        return DefWindowProcW(h, m, w, l);
    }
    match m {
        n if n == WM_APP + 42 => {
            if matches!(l as u32, WM_LBUTTONUP | WM_LBUTTONDBLCLK | windows_sys::Win32::UI::Shell::NIN_BALLOONUSERCLICK) {
                shell::show(h)
            } else if l as u32 == WM_RBUTTONUP {
                SetForegroundWindow(h);
                let tool=(*ptr).falcon_tray();
                let can_start=|| !(*ptr).qa && !(*ptr).core.busy && !(*ptr).core.modal() && (*ptr).panel==0 && IsWindowEnabled(h)!=0 && !(*ptr).core.install_exit_pending;
                match shell::tray_menu(h, !(*ptr).core.busy, !(*ptr).core.busy && !(*ptr).core.modal(),tool,can_start()) {
                    Some(4) if tool==(*ptr).falcon_tray() && (tool==Some(falcon::TrayAction::Stop) || (tool==Some(falcon::TrayAction::Start) && can_start())) => {
                        (*ptr).falcon_action(16110);
                        repaint(h);
                    }
                    Some(0) => shell::show(h),
                    Some(2) if !(*ptr).core.busy && !(*ptr).core.modal() => (*ptr).service(185,"openRemotePage",json!([])),
                    Some(3) if !(*ptr).core.busy && !(*ptr).core.modal() => {
                        let enable=hub::tray_server()["enabled"]!=true;
                        if flyout::msg(h as _,"局域网只读访问",if enable{"确认开启局域网只读访问？"}else{"确认关闭局域网只读访问？"},true){
                            (*ptr).service(182,"setBackgroundOption",json!(["lanEnabled",enable]));
                        }
                    }
                    Some(1) if !(*ptr).core.busy && !(*ptr).core.install_exit_pending => {
                        DestroyWindow(h);
                    }
                    _ => {}
                }
            }
            return 0;
        }
        WM_HOTKEY=>{if (*ptr).falcon.binding.matches(h,w,l) && !(*ptr).qa && !(*ptr).core.modal() && (*ptr).panel==0 && IsWindowEnabled(h)!=0 { (*ptr).falcon_toggle_key();repaint(h); }return 0;}
        WM_TIMER if w==1414=>{
            let app=&mut *ptr;
            if let Some(p)=app.playback.as_mut(){
                if app.tab!=4 || app.media!=2 || app.core.upload["id"]!=p.id || IsWindowVisible(h)==0 {
                    app.playback=None;
                }else if !app.core.modal() && !p.paused{
                    if let Err(reason)=p.advance(){app.status=reason;app.playback=None;}
                    repaint(h);
                }
            }
            if app.playback.is_none(){KillTimer(h,1414);}
            return 0;
        }
        WM_TIMER if !IsWindowEnabled(h).eq(&0) => {
            if !(*ptr).qa {
                shell::refresh_tip(h);
                if let Some(err)=hub::LAN_FAILURE.lock().unwrap().take(){
                    (*ptr).status=err;
                    if IsWindowVisible(h)==0 {hotfix_ui::balloon(h,"局域网服务启动失败，请检查端口 17667");} else {repaint(h);}
                }
            }
            if (*ptr).maintenance_tick() && IsWindowVisible(h)!=0 {repaint(h);}
            if (*ptr).falcon_tick() && (*ptr).tab==16 && IsWindowVisible(h)!=0 { repaint(h); }
            if (*ptr).tick() && IsWindowVisible(h) != 0 { repaint(h) }
            let a=&mut *ptr;
            if upgrade_ui::ready_exit(a.qa,a.core.install_exit_pending,a.core.busy,a.core.refreshing,a.core.modal()){
                let safety=if profiles::busy()||media_ui::stoppable(){Err("有正在执行的修改任务".into())}else{hub::upgrade_media_ready().map_err(|e| -> Box<dyn std::error::Error+Send+Sync>{e.into()})};
                match safety.and_then(|_|hub::online::installer::confirm_handoff_exit()){
                    Ok(())=>{a.core.install_exit_committed=true;DestroyWindow(h);return 0;}
                    Err(e)=>{
                        let _=hub::online::installer::cancel_handoff();
                        a.core.install_exit_pending=false;
                        let message=format!("更新助手未能接管，启动器尚未退出：{e}");
                        a.core.state["boot"]["update"]["phase"]=json!("install_failed");
                        a.core.state["boot"]["update"]["error"]=json!(message);
                        a.go(7);a.status=message;
                        a.open_notice(json!({"title":"更新未完成","body":format!("{}\n请重新检查更新后重试。",a.status)}),true);
                        repaint(h);
                    }
                }
            }
            return 0;
        }
        WM_CLOSE if (*ptr).core.busy || (*ptr).core.install_exit_pending => {
            (*ptr).status = "请等待当前任务结束".into();
            repaint(h);
            return 0;
        }
        WM_KEYDOWN if (*ptr).core.hotfix_modal() => {
            let id=(*ptr).core.hf.key(w); if id!=0 { hotfix_ui::route(&mut *ptr,id); }
            repaint(h);return 0;
        }
        WM_KEYDOWN if (*ptr).panel!=0 && !(*ptr).core.hotfix_modal()=>{
            let id=match w{27=>9000,33|38=>9001,34|40=>9002,_=>0};
            if id!=0{panels14::route(&mut *ptr,id);repaint(h)}return 0;
        }
        WM_KEYDOWN if (*ptr).core.modal() => {
            match w {
                27 => (*ptr).close_notice(false),
                9 if (*ptr).core.popup.is_some()=>rich::focus_next(&mut *ptr,windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(16)<0),
                13|32 if (*ptr).notice_focus!=0=>{let id=(*ptr).notice_focus;(*ptr).route(id);}
                13 if (*ptr).core.popup.is_some()=>{let accept=!(*ptr).core.archive;(*ptr).close_notice(accept);},
                33 | 38 => (*ptr).act(196),
                34 | 40 => (*ptr).act(195),
                32 => (*ptr).core.agreed = !(*ptr).core.agreed,
                _ => {}
            }
            repaint(h);
            return 0;
        }
        WM_PRINTCLIENT => {
            if let Some(f) = &(*ptr).frame {
                f.copy(w as HDC);
            }
            return 0;
        }
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            (*ptr).paint(h);
            return 0;
        }
        WM_SIZE => repaint(h),
        WM_CLOSE if !(*ptr).qa && hub::tray() => {
            shell::hide(h, &mut *ptr);
            return 0;
        }
        WM_DESTROY => {
            (*ptr).falcon_stop();
            (*ptr).playback=None;
            if !(*ptr).core.install_exit_committed {hub::finish_media();}
            monitor::finish();
            shell::tray(h, false);
            PostQuitMessage(0);
            return 0;
        }
        WM_GETMINMAXINFO => {
            let mm = &mut *(l as *mut MINMAXINFO);
            mm.ptMinTrackSize = POINT { x: 1120, y: 718 };
            return 0;
        }
        WM_DPICHANGED => {
            let r = &*(l as *const RECT);
            SetWindowPos(
                h,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER,
            );
            return 0;
        }
        WM_LBUTTONUP => {
            if (*ptr).tab==16 && (*ptr).tool_ui.get_mut().drag_end(){(*ptr).pressed=0;ReleaseCapture();repaint(h);return 0;}
            let id = (*ptr).hit(h, l);
            let pressed = (*ptr).pressed;
            (*ptr).pressed = 0;
            ReleaseCapture();
            if id != 0 && id == pressed {
                SendMessageW(h, WM_COMMAND, id, 0);
            }
            return 0;
        }
        WM_CAPTURECHANGED => {
            (*ptr).tool_ui.get_mut().drag_end();
            (*ptr).pressed = 0;
            return 0;
        }
        0x2a3 => {
            (*ptr).hover = 0;
            repaint(h);
            return 0;
        }
        WM_MOUSEMOVE => {
            if (*ptr).tab==16 && !(*ptr).core.modal() {let (x,y)=falcon::xy(h,l);if (*ptr).tool_ui.get_mut().drag_move(x,y){repaint(h);return 0;}}
            if matches!((*ptr).pressed,235|246) && !(*ptr).media_available() {
                (*ptr).pressed=0;
                ReleaseCapture();
                return 0;
            }
            if (*ptr).pressed == 246 {
                let a = &mut *ptr;
                let mut r = RECT::default();
                GetClientRect(h, &mut r);
                let next = (l as i16 as i32, (l >> 16) as i16 as i32);
                let sx=r.right.max(1) as f64/1600.;let sy=r.bottom.max(1) as f64/1025.;
                if crop_editor16::pan(&mut a.core.upload,a.core.edits,sx,sy,(next.0-a.pan.0) as f64/sx,(next.1-a.pan.1) as f64/sy){
                    a.preview_dirty16=true;
                    InvalidateRect(h,&crop_editor16::transient_rect(r.right,r.bottom),0);
                }
                a.pan=next;
                return 0;
            }
            if (*ptr).pressed == 235 {
                slider(h, l, &mut *ptr);
                return 0;
            }
            if (*ptr).qa {
                return 0;
            }
            let mut evt = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as _,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            TrackMouseEvent(&mut evt);
            let a = &mut *ptr;
            let id = a.hit(h, l);
            if id != a.hover {
                a.hover = id;
                repaint(h);
            }
            if id > 0 {
                SetCursor(LoadCursorW(null_mut(), IDC_HAND));
            }
            return 0;
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            if (*ptr).tab==16 && !(*ptr).core.modal() && (*ptr).panel==0{let (x,y)=falcon::xy(h,l);if (*ptr).tool_ui.get_mut().drag_begin(x,y){(*ptr).pressed=0;SetCapture(h);repaint(h);return 0;}}
            let id = (*ptr).hit(h, l);
            if id==254 && !(*ptr).core.busy {
                let mut rect=RECT::default();GetClientRect(h,&mut rect);
                (*ptr).seek_video(((l as i16 as f64)*1600./rect.right.max(1) as f64-430.)/535.);
                return 0;
            }
            if id == 236
                && (*ptr).media != 2
                && (*ptr).media_available()
                && (*ptr).core.upload.is_object()
                && !(*ptr).core.busy
            {
                let mut r = RECT::default();
                GetClientRect(h, &mut r);
                if (l as i16 as i32) * 1600 / r.right.max(1) < 1200 {
                    (*ptr).focus=246;
                    (*ptr).pressed = 246;
                    (*ptr).pan = (l as i16 as i32, (l >> 16) as i16 as i32);
                    SetCapture(h);
                    return 0;
                }
            }
            if id == 235 {
                if (*ptr).media != 2 && !(*ptr).core.busy {
                    (*ptr).pressed = 235;
                    SetCapture(h);
                    slider(h, l, &mut *ptr);
                }
                return 0;
            }
            if !(*ptr).core.hotfix_modal() { (*ptr).focus = 0; }
            if id == 0 && (*ptr).core.modal() {
                return 0;
            }
            if id == 0 {
                let mut r = RECT::default();
                GetClientRect(h, &mut r);
                if ((l >> 16) as i32) * 1025 < r.bottom * 65 {
                    if m == WM_LBUTTONDBLCLK {
                        SendMessageW(h, WM_COMMAND, 3, 0);
                    } else {
                        SendMessageW(h, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
                    }
                }
            } else {
                (*ptr).pressed = id;
                SetCapture(h);
            }
            return 0;
        }
        WM_DROPFILES => {
            use windows_sys::Win32::UI::Shell::{DragFinish, DragQueryFileW, DragQueryPoint};
            let drop = w as *mut _;
            let mut pt = POINT::default();
            let mut r = RECT::default();
            GetClientRect(h, &mut r);
            let n = DragQueryFileW(drop, u32::MAX, null_mut(), 0);
            let mut buf = vec![0u16; 32768];
            let len = DragQueryFileW(drop, 0, buf.as_mut_ptr(), 32768);
            let inside = DragQueryPoint(drop, &mut pt) != 0
                && (if (*ptr).media==2 {307..1139}else{310..1184}).contains(&(pt.x * 1600 / r.right.max(1)))
                && (if (*ptr).media==2 {360..828}else{285..710}).contains(&(pt.y * 1025 / r.bottom.max(1)));
            DragFinish(drop);
            if inside
                && (*ptr).tab == 4
                && (*ptr).media_available()
                && !(*ptr).core.modal()
                && !(*ptr).core.busy
                && n == 1
                && len > 0
            {
                (*ptr).dropped = Some(PathBuf::from(String::from_utf16_lossy(
                    &buf[..len as usize],
                )));
                SendMessageW(h, WM_COMMAND, 236, 0);
                (*ptr).dropped = None;
            } else {
                (*ptr).status = if (*ptr).tab==4 && !(*ptr).media_available() {media_ui::reason(&(*ptr).core.state)} else {"请将一个素材拖至个性化预览区域，或等待任务结束"}.into();
                repaint(h)
            }
            return 0;
        }
        WM_MOUSEWHEEL if !(*ptr).core.modal() => {
            let mut p = POINT {
                x: l as i16 as i32,
                y: (l >> 16) as i16 as i32,
            };
            ScreenToClient(h, &mut p);
            let mut r = RECT::default();
            GetClientRect(h, &mut r);
            let x = p.x * 1600 / r.right.max(1);
            let y = p.y * 1025 / r.bottom.max(1);
            let down = ((w >> 16) as i16) < 0;
            let a = &mut *ptr;
            if a.tab==16 && a.panel==0 && a.tool_ui.get_mut().wheel(x,y,(w>>16) as i16 as i32){repaint(h);return 0;}
            if a.tab == 0 && (1062..1559).contains(&x) && (285..940).contains(&y) {
                let max = a.core.list(false).len().saturating_sub(6);
                a.notice_offset = if down {
                    (a.notice_offset + 1).min(max)
                } else {
                    a.notice_offset.saturating_sub(1)
                };
                repaint(h);
                return 0;
            }
            if a.tab == 2 && (850..1562).contains(&x) && (395..873).contains(&y) {
                let max = a.core.state["history"][a.period]["recent"]
                    .as_array()
                    .map_or(0, Vec::len)
                    .saturating_sub(7);
                a.recent_offset = if down {
                    (a.recent_offset + 1).min(max)
                } else {
                    a.recent_offset.saturating_sub(1)
                };
                repaint(h);
                return 0;
            }
            if a.tab == 4
                && a.media_available()
                && a.media != 2
                && !a.core.busy
                && ((310..1184).contains(&x) && (285..710).contains(&y)
                    || (1250..1540).contains(&x) && (391..505).contains(&y))
            {
                a.core.edits = (a.core.edits.max(100) as i32 + if down { -5 } else { 5 })
                    .clamp(100, 400) as usize;
                repaint(h);
                return 0;
            }
            if a.tab == 6 && a.core.developer && (286..1157).contains(&x) && (154..919).contains(&y)
            {
                a.tool_scroll = (a.tool_scroll + if down { 48 } else { -48 }).clamp(0, 144);
                let status = a.status.clone();
                a.go(6);
                a.status = status;
                repaint(h)
            }
            if a.tab == 7 && (286..942).contains(&x) && (600..941).contains(&y) {
                let v = a.core.updates();
                let max = views::notes(v)
                    .len()
                    .saturating_sub(if v["awaitingConsent"] == true || upgrade_ui::manual_file(v).is_some() { 6 } else { 9 });
                a.note_scroll = if down {
                    (a.note_scroll + 3).min(max)
                } else {
                    a.note_scroll.saturating_sub(3)
                };
                repaint(h)
            }
            return 0;
        }
        WM_MOUSEWHEEL if (*ptr).core.hotfix_modal() => {
            (*ptr).core.hf.scroll(if (w>>16) as i16>0 {-2} else {2});repaint(h);return 0;
        }
        WM_MOUSEWHEEL if (*ptr).panel!=0=>{
            panels14::route(&mut *ptr,if (w>>16) as i16>0{9001}else{9002});repaint(h);return 0;
        }
        WM_MOUSEWHEEL if (*ptr).core.modal() => {
            let a = &mut *ptr;
            if (w >> 16) as i16 > 0 {
                a.scroll = a.scroll.saturating_sub(2)
            } else {
                a.scroll = (a.scroll + 2).min(rich::bound(a))
            }
            repaint(h);
            return 0;
        }
        WM_KEYDOWN if (*ptr).qa && (112..=116).contains(&w) => {
            (*ptr).route(w - 112 + 450);
            repaint(h);
            return 0;
        }
        WM_KEYDOWN if (*ptr).tab==4 && (*ptr).focus==246 && matches!(w,37..=40)
           && (*ptr).media!=2 && (*ptr).media_available() && !(*ptr).core.busy && (*ptr).core.upload.is_object() => {
            let a=&mut *ptr;
            let mut r=RECT::default();GetClientRect(h,&mut r);
            let (sx,sy)=(r.right.max(1) as f64/1600.,r.bottom.max(1) as f64/1025.);
            let (dx,dy)=match w{37=>(-6.,0.),39=>(6.,0.),38=>(0.,-6.),_=>(0.,6.)};
            if crop_editor16::pan(&mut a.core.upload,a.core.edits,sx,sy,dx/sx,dy/sy){a.preview_dirty16=true;InvalidateRect(h,&crop_editor16::transient_rect(r.right,r.bottom),0);}
            return 0;
        }
        WM_KEYDOWN if (*ptr).tab==16 && !(*ptr).core.modal() && (*ptr).panel==0 => {
            let a=&mut *ptr; if let Some((id,activate))=a.tool_ui.get_mut().key(w,GetKeyState(VK_SHIFT as i32)<0,a.focus){a.focus=id;if activate && id!=0{SendMessageW(h,WM_COMMAND,id,0);}}else if matches!(w,37|39){SendMessageW(h,WM_COMMAND,page::nav_step(16,if w==37{-1}else{1}),0);}repaint(h);return 0;
        }
        WM_KEYDOWN if (*ptr).tab != 0 => {
            match w {
                27 if (*ptr).tab == 9 => (*ptr).go(7),
                33 | 38 if (*ptr).tab == 9 => (*ptr).act(196),
                34 | 40 if (*ptr).tab == 9 => (*ptr).act(195),
                37 => {
                    SendMessageW(h, WM_COMMAND, page::nav_step((*ptr).tab,-1), 0);
                }
                39 => {
                    SendMessageW(h, WM_COMMAND, page::nav_step((*ptr).tab,1), 0);
                }
                _ => {}
            }
            repaint(h);
            return 0;
        }
        WM_KEYDOWN => {
            let a = &mut *ptr;
            match w {
                9 => {
                    const ORDER: [usize; 10] = [5, 20, 21, 22, 23, 24, 6, 7, 8, 9];
                    a.focus = ORDER[ORDER
                        .iter()
                        .position(|v| *v == a.focus)
                        .map_or(0, |i| (i + 1) % 10)];
                }
                37 | 38 => a.p = (a.p + 8) % 9,
                39 | 40 => a.p = (a.p + 1) % 9,
                13 | 32 => {
                    let id = a.focus;
                    SendMessageW(h, WM_COMMAND, id, 0);
                }
                27 => a.focus = 0,
                _ => {}
            }
            repaint(h);
            return 0;
        }
        WM_COMMAND => {
            if (16290..=16294).contains(&w) && (*ptr).qa && (*ptr).tab==16 && env::args().any(|a|a=="--review") && !(*ptr).core.modal(){ (*ptr).falcon_fixture(w);repaint(h);UpdateWindow(h);return 1; }
            if w==899 && (*ptr).qa && env::args().any(|v|v=="--review"){
                let a=&mut *ptr;
                a.core.state["game"]["installations"]=json!({"scan":{"drives":["C:","D:","E:"]},"installations":[
                  {"root":"D:\\Program Files (x86)\\LifeAfter","platformLabel":"老PC包体","platformId":"netease","version":"20260724","valid":true,"active":true,"sourceLabel":"手动添加","folderHint":"文件夹 LifeAfter","performanceAvailable":true,"fpsAvailable":true},
                  {"root":"E:\\FeverGames\\mrzh","platformLabel":"发烧平台包体","platformId":"fever","version":"20260724","valid":true,"active":false,"sourceLabel":"自动发现","folderHint":"文件夹 mrzh","performanceAvailable":true,"fpsAvailable":true}]});
                a.core.state["instances"]=json!([{"name":"远星","pid":1840,"isPrimary":true,"width":2560,"height":1440,"cpuPercent":16,"runningSeconds":3750,"workingSetBytes":2666000000u64,"scheduling":{"ok":true,"priorityLabel":"高","cpuModeLabel":"全部核心"}},{"name":"秋日","pid":2048,"width":1280,"height":720,"cpuPercent":3,"runningSeconds":1703,"workingSetBytes":1276000000,"scheduling":{"ok":true,"priorityLabel":"低","cpuModeLabel":"能效核心"}}]);
                a.core.state["sample14"]=json!(true);a.p=1;
                a.status="隔离界面演示 · 示例目录与账号".into();
                repaint(h);return 1;
            }
            if ((480..=489).contains(&w)||w==494) && (*ptr).qa && env::args().any(|x|x=="--review") {
                (*ptr).review_release(w);repaint(h);UpdateWindow(h);return 1;
            }
            if (*ptr).qa && env::args().any(|a|a=="--review") && (880..=886).contains(&w) {
                let v=if w==886{json!([])}else{hotfix_ui::fixture(["prepare","download","verify","apply","done","failed"][w-880])};
                (*ptr).core.hf.sync(&v);repaint(h);return 0;
            }
            if w==887 && (*ptr).qa && env::args().any(|a|a=="--review") {
                // Offline review only: data-shaped specimen, real native detail renderer.
                let a=&mut *ptr;a.core.state["hot"]=hotfix_ui::details_fixture();a.core.details=true;a.core.popup=None;a.scroll=0;
                repaint(h);UpdateWindow(h);return 1
            }
            if w == 493 && (*ptr).qa {
                UpdateWindow(h);
                return 1;
            }
            if w == 490 && (*ptr).qa {
                shell::hide(h, &mut *ptr);
                return 0;
            }
            if w == 491 && (*ptr).qa {
                shell::show(h);
                return 0;
            }
            if w == 492 && (*ptr).qa {
                return if (*ptr).core.modal() { 1 } else { 0 };
            }
            if (230..=234).contains(&w) && !(*ptr).fps_enabled(w) {
                return 0;
            }
            flyout::DARK.store((*ptr).dark, std::sync::atomic::Ordering::Relaxed);
            let a = &*ptr;
            let update = a.core.updates();
            let selected = match w {
                5 => Some(a.p),
                150 => Some(a.flags[0] as usize),
                151 => Some(a.count),
                153 => Some(a.core.main),
                154 => Some(8 - a.core.other),
                155 => [5, 10, 20, 30, 60].iter().position(|x| *x == a.core.delay),
                216 => Some((a.core.scale / 10).clamp(0, 8) as usize),
                221 => ["startup", "daily", "weekly", "monthly"]
                    .iter()
                    .position(|s| update["frequency"] == *s),
                222 => ["auto", "cnb", "github", "gitee"]
                    .iter()
                    .position(|s| update["updateSource"] == *s),
                307 => Some(a.core.capture as usize),
                _ => None,
            };
            flyout::ANCHOR.set(
                a.buttons
                    .iter()
                    .find(|(i, _)| {
                        *i == w
                            && matches!(
                                w,
                                5 | 10 | 11 | 150 | 151 | 153..=155 | 216 | 221 | 222 | 235 | 250 | 307
                            )
                    })
                    .map(|(_, b)| (*b, selected)),
            );
            SOURCE.set(a.frame.as_ref().map_or(null_mut(), |f| f.dc));
            if (w == 33 && a.tab != 3 || w == 230)
                && !a.core.modal()
                && a.core.state["consent"]["accepted"] != true
                && (!a.qa || env::args().any(|x| x == "--review"))
            {
                if w == 33 {
                    (*ptr).go(3);
                    repaint(h);
                    UpdateWindow(h);
                    SOURCE.set((*ptr).frame.as_ref().map_or(null_mut(), |f| f.dc));
                }
                ROUTING.set(true);
                let yes = flyout::fps(h as _);
                ROUTING.set(false);
                if yes {
                    if (*ptr).qa {
                        (&mut (*ptr).core.state)["consent"]["accepted"] = json!(true);
                    } else if let Err(err) = backend::call(
                        "acceptFpsConsent",
                        json!(["2026-10-06-v1"]),
                        &(*ptr).core.root(),
                    ) {
                        (*ptr).status = err.to_string();
                        repaint(h);
                        return 0;
                    } else {
                        (&mut (*ptr).core.state)["consent"]["accepted"] = json!(true);
                    }
                }
                if w == 33 || !yes {
                    repaint(h);
                    return 0;
                }
            }
            ROUTING.set(true);
            let handled = (*ptr).route(w);
            ROUTING.set(false);
            if w != 5 {
                flyout::ANCHOR.set(None);
            }
            if handled {
                repaint(h);
                return 0;
            }
            match w {
                2 => {
                    if (*ptr).qa {
                        ShowWindow(h, SW_MINIMIZE);
                    } else {
                        shell::hide(h, &mut *ptr)
                    }
                }
                3 => {
                    ShowWindow(
                        h,
                        if IsZoomed(h) != 0 {
                            SW_RESTORE
                        } else {
                            SW_MAXIMIZE
                        },
                    );
                }
                4 => {
                    PostMessageW(h, WM_CLOSE, 0, 0);
                }
                5 => {
                    if let Some(i) = backend::menu(h as _, &PRESETS) {
                        (*ptr).act(100 + i)
                    }
                }
                14 => {
                    let a = &*ptr;
                    let body = a.detail.clone().unwrap_or_else(|| {
                        a.core.state["game"]["summary"]
                            .as_str()
                            .unwrap_or(&a.status)
                            .to_string()
                    });
                    backend::msg(h as _, "操作详情", &body, false);
                }
                _ => (*ptr).act(w),
            }
            repaint(h);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(h, m, w, l)
}
fn main() {
    // Keep the build-time identity in the exact linked image inspected by the component feed.
    std::hint::black_box(hub::online::linked_stamp12());
    // The dedicated updater PE has no GUI, migration or game-launch entry.
    if env!("LA5_HF_ROLE")=="updater" {if !hub::online::installer::worker_main(){std::process::exit(2)} return;}
    // The V4 installer worker only knows exit code and the original executable
    // path. Run an isolated, non-UI admission probe before normal startup or
    // runtime directory creation, allowing the installer to roll back on failure.
    let a: Vec<_> = env::args().collect();
    if a.get(1).is_some_and(|s|s=="--clip15"){std::process::exit(editor15::run(&a));}
    if a.get(1).is_some_and(|s|s=="--verify-reinstall14"){
        std::process::exit(if !PORTABLE && a.len()==2 && hub::online::installer::verify_reinstall14().is_ok(){0}else{1});
    }
    if a.get(1).is_some_and(|s| s == "--migration-probe") {
        if PORTABLE || a.len() != 2 {
            std::process::exit(2);
        }
        match business::prepare_installed_data() {
            Ok(()) => std::process::exit(0),
            Err(_) => std::process::exit(1),
        }
    }
    if hub::online::installer::worker_main(){return;}
    if !hub::test() && hub::online::installer::startup_blocked(){return;}
    if hub::online::installer::hot12::startup(){return;}
    std::panic::set_hook(Box::new(|e| {
        let _ = fs::write(runtime_dir().join("diagnostic.txt"), e.to_string());
    }));
    unsafe {
        let _ = PRIOR.set(env::var_os("RTSSHooksCompatibility"));
        env::set_var("RTSSHooksCompatibility", "0");
        let _ = GAME_TEMP.set([env::var_os("TEMP"), env::var_os("TMP")]);
        // A window lookup cannot serialize two simultaneous starts before HWND creation.
        let singleton=if !hub::test(){
            use windows_sys::Win32::System::Threading::CreateMutexW;
            let lock=CreateMutexW(null_mut(),0,wide(r"Local\LifeAfterGraphicsLauncher.Native.V5").as_ptr());
            if lock.is_null(){flyout::msg(0,"启动失败","无法取得单实例锁。",false);return}
            if GetLastError()==ERROR_ALREADY_EXISTS{
                CloseHandle(lock);
                for _ in 0..40{
                    let old=FindWindowW(wide("LA5NativeBusiness").as_ptr(),null_mut());
                    if !old.is_null(){PostMessageW(old,WM_APP+42,0,WM_LBUTTONUP as _);break}
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                return;
            }
            lock
        }else{null_mut()};
        if !hub::test() && !PORTABLE {
            if let Err(e) = business::prepare_installed_data() {
                MessageBoxW(null_mut(), wide(&format!("无法安全准备原安装目录中的数据。\n{e}\n旧版数据未覆盖，请先检查迁移记录。")).as_ptr(),
                    wide("明日之后画质启动器 · 数据迁移").as_ptr(), MB_OK | MB_ICONERROR);
                if !singleton.is_null(){CloseHandle(singleton);}
                return;
            }
        }
        let runtime = runtime_dir();
        if fs::create_dir_all(&runtime)
            .and_then(|_| {
                fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(runtime.join(format!("{}.log", std::process::id())))
            })
            .is_err()
        {
            flyout::msg(
                0,
                "无法写入数据目录",
                "请将整个文件夹解压到可写位置，再启动。",
                false,
            );
            return;
        }
        env::set_var("TMP", &runtime);
        env::set_var("TEMP", &runtime);
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if !PORTABLE && !hub::test() {
            // Reuse the original Electron builder appId so the existing installed
            // shortcut/taskbar identity remains the same after a native upgrade.
            let status=windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(
                wide("org.lifeafter.graphicslauncher").as_ptr());
            if status < 0 { log(&format!("AppUserModelID setup failed: {status:#x}")); }
        }
        let mut token = 0;
        let config = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 1,
        };
        assert_eq!(GdiplusStartup(&mut token, &config, null_mut()), 0);
        let base = runtime_dir();
        let qa = hub::test();
        let dir = base.join(if qa {
            format!("qa-{}", std::process::id())
        } else {
            "preview".into()
        });
        let mut a = Box::new(App::initial(dir, qa, backend::Core::new()));
        a.go(0);
        a.sync_game(true);
        if let Some(note)=hub::online::installer::hot12::take_note(){a.status=note.into();}
        hub::init();
        let class = wide(if qa {
            "LA5NativeBusinessQA"
        } else {
            "LA5NativeBusiness"
        });
        let inst = GetModuleHandleW(null_mut());
        let wc = WNDCLASSW {
            style: CS_DBLCLKS,
            hInstance: inst,
            lpfnWndProc: Some(proc),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hIcon: frontend12::window_icon(),
            lpszClassName: class.as_ptr(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let mut r = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut r as *mut RECT).cast(), 0);
        let scale = (GetDpiForSystem() as f32 / 120.)
            .min((r.right - r.left) as f32 / 1600.)
            .min((r.bottom - r.top) as f32 / 1025.);
        let (w, y) = ((1600. * scale) as i32, (1025. * scale) as i32);
        let h = CreateWindowExW(
            WS_EX_APPWINDOW,
            class.as_ptr(),
            wide(if PORTABLE || qa { "明日之后画质启动器 · v5 本地测试" } else { "明日之后画质启动器" }).as_ptr(),
            WS_POPUP | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU,
            (r.right + r.left - w) / 2,
            (r.bottom + r.top - y) / 2,
            w,
            y,
            null_mut(),
            null_mut(),
            inst,
            null_mut(),
        );
        assert!(!h.is_null());
        windows_sys::Win32::UI::Shell::DragAcceptFiles(h, 1);
        a.core.owner = h as isize;
        if !qa && business::load(falcon::CONFIG_FILE).is_some(){a.falcon_enter();}
        SetTimer(h, 1, 300, None);
        SetWindowLongPtrW(h, GWLP_USERDATA, (&mut *a as *mut App) as isize);
        DwmSetWindowAttribute(h, 33, (&2u32 as *const u32).cast(), 4);
        if !qa{shell::tray(h,true);}
        if !qa && env::args().any(|x| x == "--background") {
            shell::hide(h, &mut a)
        } else {
            ShowWindow(h, if qa { SW_SHOWNOACTIVATE } else { SW_SHOW });
            hotfix_ui::visibility(false);
        }
        UpdateWindow(h);
        log("window ready");
        if !qa {hub::online::installer::signal_startup_health();hub::online::installer::hot12::health();}
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        drop(a);
        draw::clear_media16();action::cleanup_preview16();draw::release_notice_icon();
        GdiplusShutdown(token);
        if !singleton.is_null(){CloseHandle(singleton);}
    }
}

#[cfg(test)]
mod parity {
    use super::*;
    fn fixture() -> App {
        let core = backend::Core::from_state(
            json!({"game":{"root":"fixture","installation":{"platformId":"fever"}},"media":{"available":true,"game":"fixture","reasonCode":"available"},"fps":{"state":"official","applyAvailable":true},"boot":{"update":{"awaitingConsent":true,"installKind":"installed"}},"archive":[1,2,3,4,5,6,7],"active":[1,2,3,4,5,6]}),
            vec![],
        );
        App::initial(PathBuf::from(ROOT), true, core)
    }
    #[test]
    fn panels14_interactions(){
        let mut a=fixture();
        a.core.state["policy"]=json!({"topology":{"cpuSets":[{"id":5,"group":0,"logicalProcessorIndex":0}]}});
        a.core.state["instances"]=json!([{"pid":8},{"pid":9,"isPrimary":true}]);
        a.core.state["game"]["installations"]=json!({"installations":[{"active":true},{"root":"fixture2"}]});
        a.route(10);assert_eq!(a.control_at(1480,493),9301);a.route(9000);
        a.route(244);assert_eq!(a.control_at(1030,421),9400);a.route(9000);
        a.route(11);a.route(9101);a.route(9114);a.route(9131);assert_eq!(a.panel,11);
        a.route(9200);assert_eq!(a.draft["cpuSetIds"],json!([5]));a.route(9000);assert!(a.core.state["policy"]["policies"].is_null());
        a.route(11);a.route(9130);a.route(9131);assert_eq!(a.panel,0);assert!(!a.core.modal());
    }
    #[test]
    fn release_notice08_dialog_retry_and_stale_offer() {
        let mut a=fixture();
        let v=json!({"installKind":"installed","awaitingConsent":true,"updateAvailable":true,"verifiedAsset":{"version":"5.1.0"},"latestVersion":"5.1.0","updatePromptSerial":7});
        a.core.state["boot"]["update"]=v.clone();a.core.last_release_prompt=7;
        a.release_offer(&v,false);
        a.core.busy=true;
        assert!(a.route(402));assert_eq!(a.core.release_dialog,1);assert!(a.core.popup.is_some());
        a.core.busy=false;
        assert!(a.route(403));assert_eq!(a.core.release_dialog,2);
        assert!(a.route(403));assert_eq!(a.core.release_dialog,1);
        a.core.state["boot"]["update"]["awaitingConsent"]=json!(false);
        assert!(a.route(402));assert_eq!(a.core.release_dialog,0);assert!(a.core.popup.is_none());assert!(!a.core.busy);
    }
    #[test]
    fn upgrade_ui09_real_route_consent_and_pending_gate() {
        let mut a=fixture();a.go(7);
        let installed=json!({"installKind":"installed","automaticInstallSupported":true,"phase":"available","awaitingConsent":true,"updateAvailable":true,"verifiedAsset":{"version":"5.1.0"},"latestVersion":"5.1.0","updatePromptSerial":11});
        a.core.state["boot"]["update"]=installed.clone();
        assert!(a.route(224));assert_eq!(a.core.release_dialog,1);
        assert!(a.core.popup.as_ref().unwrap()["body"].as_str().unwrap().contains("在原安装目录升级"));
        assert!(a.route(402));assert_eq!(a.core.release_dialog,0);assert!(a.status.contains("未执行"));assert!(!a.core.install_exit_pending);
        let mut portable=installed.clone();portable["installKind"]=json!("portable");portable["automaticInstallSupported"]=json!(false);portable["updatePromptSerial"]=json!(12);
        a.core.state["boot"]["update"]=portable;
        assert!(a.route(224));assert!(a.core.popup.is_none());assert!(!a.release_check_enabled());
        assert!(a.route(402));assert!(!a.core.install_exit_pending);
        let mut verified_portable=installed.clone();verified_portable["installKind"]=json!("portable");verified_portable["verifiedAsset"]["kind"]=json!("portable");verified_portable["updatePromptSerial"]=json!(13);
        a.core.state["boot"]["update"]=verified_portable;
        for id in 220..=226 {assert!(a.route(id));assert!(a.core.popup.is_none());assert!(!a.core.busy);}
        assert_eq!(a.control_at(820,340),0);assert_eq!(a.control_at(454,856),0);assert!(!a.release_check_enabled());
        assert!(a.route(402));assert!(!a.core.install_exit_pending);
        a.core.install_exit_pending=true;let tab=a.tab;
        assert!(!a.release_check_enabled());assert!(a.route(30));assert_eq!(a.tab,tab);
        assert!(!upgrade_ui::ready_exit(a.qa,true,false,false,false));
    }

    #[test]
    fn notice13_real_release_controls_and_rows_remain_actionable() {
        let mut a=fixture();a.go(7);
        a.core.state["boot"]["update"]=json!({"installKind":"installed","phase":"downloading","progress":45,"bytesPerSecond":512,"activeSource":"gitee","downloadRoute":{"source":"github"}});
        let v=a.core.updates();assert_eq!(upgrade_ui::meter(v),Some(45));assert_eq!(upgrade_ui::check_label(v),"45%");assert!(upgrade_ui::phase_detail(v).contains("512 B/s"));
        assert_eq!(upgrade_ui::route_used(v).0,"Gitee");assert!(upgrade_ui::route_used(v).1.contains("已切换"));
        for &(id,x,y) in &[(220,820,340),(221,401,459),(222,700,459),(223,844,538)]{assert_eq!(a.control_at(x,y),0);assert!(a.route(id));assert!(!a.core.busy);}
        a.core.state["boot"]["update"]["phase"]=json!("install_preparing");
        assert_eq!(upgrade_ui::phase_title(a.core.updates()),"正在准备安装");assert!(upgrade_ui::install_busy(a.core.updates()));assert_eq!(upgrade_ui::meter(a.core.updates()),None);
        a.core.state["boot"]["update"]["phase"]=json!("current");assert_eq!(a.control_at(820,340),220);assert_eq!(a.control_at(401,459),221);
        a.core.state["archive"]=json!([{"title":"同版历史","hotfix":true,"profile":"updater","version":8},{"title":"历史风险","active":false},{"title":"正在生效","active":true,"type":"disclaimer"}]);
        assert!(a.route(190));assert!(a.core.archive);assert!(a.route(403));assert!(a.route(191));assert!(a.core.archive);assert!(a.route(403));
        assert!(a.route(192));assert!(!a.core.archive);assert!(a.route(402));assert!(a.core.popup.is_some());assert!(a.route(401));assert!(a.route(402));assert!(a.core.popup.is_none());
    }
    #[test]
    fn integration08_release_check_button_disabled() {
        let mut a=fixture();
        a.go(7);
        for phase in ["checking","downloading"] {
            a.core.state["boot"]["update"]["phase"]=json!(phase);
            assert!(!a.release_check_enabled());assert_eq!(a.control_at(820,340),0);
            assert!(a.route(220));assert!(!a.core.busy);
        }
        a.core.state["boot"]["update"]["phase"]=json!("error");
        assert!(a.release_check_enabled());assert_eq!(a.control_at(820,340),220);
        a.core.busy=true;assert!(!a.release_check_enabled());assert_eq!(a.control_at(820,340),0);
    }
    #[test]
    fn integration08_discarded_refresh_keeps_progress_repaint() {
        let mut a=fixture();
        a.core.busy=true; a.core.refreshing=true;
        event("hotfix",&hotfix_ui::fixture("download"));
        a.core.tx.send((995,Ok(json!({})))).unwrap();
        assert!(a.tick());
        assert!(a.core.hf.present());
        assert!(!a.core.refreshing);
        event("hotfix",&json!([]));
    }
    #[test]
    fn hotfix_modal_route_priority_and_actions() {
        let mut a=fixture();
        a.core.hf.sync(&hotfix_ui::fixture("download"));
        assert!(a.core.hotfix_modal());
        assert_eq!(a.control_at(880,681),hotfix_ui::OK);
        assert_eq!(a.control_at(400,120),0);
        a.open_notice(json!({"title":"优先提示","type":"notice","body":"检查排队"}),true);
        assert!(!a.core.hotfix_modal());
        assert_ne!(a.control_at(880,681),hotfix_ui::OK);
        a.close_notice(true);
        assert!(a.core.hotfix_modal());
        let id=a.control_at(880,681); assert!(a.route(id)); assert!(!a.core.modal());
        a.core.hf.sync(&hotfix_ui::fixture("failed"));
        let id=a.control_at(500,681); assert_eq!(id,hotfix_ui::MORE);
        assert!(a.route(id)); assert!(a.core.hf.expanded);
        a.core.details=true; assert!(!a.core.hotfix_modal());
        a.core.details=false; let id=a.core.hf.key(27); assert!(a.route(id));assert!(!a.core.modal());
    }

    #[test]
    fn control_centers() {
        let mut a = fixture();
        a.core.developer = true;
        let mut errors = vec![];
        for tab in 0..8 {
            for variant in 0..if tab == 4 {
                4
            } else if matches!(tab, 3 | 6) {
                2
            } else {
                1
            } {
                if tab==6 {
                    a.core.state["media"]["patches"]["avatar"]["state"]=json!(if variant==0{"original"}else{"patched"});
                    a.core.state["media"]["game"]=a.core.state["game"]["root"].clone();
                }
                a.media = variant;
                a.core.upload=if tab==4 && variant==2 {json!({"kind":"video","id":"p","expectedRoot":"fixture"})}else{V::Null};
                a.tool_scroll = if variant == 1 && tab == 6 { 144 } else { 0 };
                if tab == 3 {
                    a.core.state["fps"] = if variant == 0 {
                        json!({"state":"official","applyAvailable":true})
                    } else {
                        json!({"state":"native","restoreAvailable":true})
                    };
                }
                a.go(tab);
                for &(id, (x, y, w, h)) in &a.buttons {
                    if tab==6 && ((variant==0 && id==309)||(variant==1 && id==308)){
                        assert_eq!(a.control_at(x+w/2,y+h/2),0);continue;
                    }
                    if tab == 6 && id >= 210 && !(168..904).contains(&(y + h / 2)) {
                        continue;
                    }
                    if (matches!(id,251|252) && (tab!=4 || variant!=2)) || id == 250 || id == 235 && variant == 2 || id == 243 && !matches!(variant, 0 | 2)
                        || id == 249 && variant != 3
                        || matches!(id, 247 | 248) && variant == 2
                    {
                        continue;
                    }
                    if tab == 3 && ((id == 231 && variant == 0) || (id == 230 && variant == 1)) {
                        continue;
                    }
                    // The static hit list deliberately includes all conditional update states.
                    // Test the controls that are actually visible, and verify the shared
                    // rectangle under every mutually exclusive state in its own regression.
                    if (matches!(id,224|225) && a.core.updates()["awaitingConsent"]!=true)
                        || (id==226 && upgrade_ui::manual_file(a.core.updates()).is_none()) {continue;}
                    let found = a.control_at(x + w / 2, y + h / 2);
                    if found != id {
                        errors.push((tab, variant, id, found, x + w / 2, y + h / 2))
                    }
                }
            }
        }
        assert_eq!(errors, vec![], "tab,variant,expected,actual,x,y");
    }
    #[test]
    fn upgrade09_consent_and_download_path_share_only_one_visible_control(){
        let mut a=fixture();a.go(7);
        a.core.state["boot"]["update"]=json!({"phase":"downloaded","awaitingConsent":true,"filePath":"fixture.exe","installKind":"installed"});
        assert_eq!(a.control_at(454,856),224);
        assert!(upgrade_ui::manual_file(a.core.updates()).is_none());
        a.core.state["boot"]["update"]["awaitingConsent"]=json!(false);
        assert_eq!(a.control_at(454,856),226);
        assert!(upgrade_ui::manual_file(a.core.updates()).is_some());
        a.core.state["boot"]["update"]["phase"]=json!("idle");
        assert_eq!(a.control_at(454,856),0);
    }
    #[test]
    fn media_draft_round_trip(){
        let mut a=fixture();a.go(4);assert!(a.route(170));a.core.upload=json!({"id":"a","kind":"avatar","expectedRoot":"fixture","mode":"fill","panX":0.74});a.core.edits=165;
        assert!(a.route(173));assert!(a.core.upload.is_null());a.core.upload=json!({"id":"c","kind":"camp","mode":"wide","expectedRoot":"fixture"});
        assert!(a.route(170));assert_eq!(a.core.upload["id"],"a");assert_eq!(a.core.upload["panX"],0.74);assert_eq!(a.core.edits,165);
        assert!(a.route(173));assert_eq!(a.core.upload["mode"],"wide");assert!(a.route(245));assert_eq!(a.core.upload["mode"],"fit");
        a.clear_media_input();assert!(a.route(170));assert!(a.core.upload.is_null());
        assert!(a.route(172));assert_eq!(a.control_at(1455,450),0);assert_eq!(a.control_at(1455,382),253);
    }
    #[test]
    fn video15_independent_gate(){
        let mut a=fixture();a.go(4);
        a.core.state["media"]["available"]=json!(false);
        a.core.state["media"]["videoAvailable"]=json!(true);
        assert!(!a.media_available());assert_eq!(a.control_at(535,175),172);
        assert!(a.route(172));assert!(a.media_available());assert_eq!(a.control_at(1455,382),253);
        assert!(!a.media_control_enabled(308));assert!(!a.media_control_enabled(170));
    }
    #[test]
    fn locked_media_page_hit_and_route_guards() {
        let mut a=fixture();
        a.go(4);
        assert!(a.media_available());
        assert_eq!(a.control_at(1300,320),236);
        assert_eq!(a.control_at(747,526),236);
        for (reason,platform) in [("old_pc","netease"),("unsupported_version","fever"),("no_game","")] {
            a.core.state["game"]["installation"]["platformId"]=json!(platform);
            a.core.state["media"]["available"]=json!(false);
            a.core.state["media"]["reasonCode"]=json!(reason);
            a.core.state["media"]["recoveryAvailable"]=json!(false);
            a.go(4);
            assert_eq!(a.control_at(1240,118),10);
            assert_eq!(a.control_at(747,526),250);
            assert_eq!(a.control_at(1300,320),0);
            assert_eq!(a.control_at(1300,453),0);
            assert_eq!(a.control_at(400,175),0);
            assert_eq!(a.control_at(1450,720),0);
            assert_eq!(a.control_at(1450,875),0);
            for id in [170,171,172,173,235,236,237,238,239,240,243,245,247,248,249,251,252,308] {
                assert!(!a.media_control_enabled(id),"{reason}/{id}");
                assert!(a.route(id));
            }
            a.core.state["media"]["recoveryAvailable"]=json!(true);
            assert_eq!(a.control_at(1450,875),240);
        }
        a.core.state["game"]["installation"]["platformId"]=json!("fever");
        a.core.state["media"]["available"]=json!(true);
        a.core.state["media"]["game"]=json!("different-root");
        assert!(!a.media_available(),"stale response cannot unlock new root");
    }
    #[test]
    fn button_states() {
        let mut a = fixture();
        a.act(38);
        assert_eq!(a.tab,6,"与 v4 一致，关于入口打开工具页");
        a.go(4);
        assert_eq!(a.control_at(1240, 118), 10);
        a.go(7);
        a.core.state["boot"]["update"]["awaitingConsent"] = json!(false);
        assert_eq!(a.control_at(428, 855), 0);
        a.go(3);
        assert_eq!(a.control_at(1430, 240), 234);
        assert_eq!(a.control_at(1200, 750), 0);
        assert_eq!(a.control_at(1200, 860), 233); // native backup folder
        assert_eq!(a.buttons.iter().filter(|(id,_)| (230..=234).contains(id)).count(),5);
        assert_eq!(a.control_at(500,459),0);
        assert_eq!(a.control_at(500,480),0);
        assert_eq!(a.control_at(1200, 690), 230);
        for key in ["updatePending", "gameRunning"] {
            a.core.state["fps"][key] = json!(true);
            assert_eq!(a.control_at(1200, 690), 0, "{key}");
            a.core.state["fps"][key] = json!(false)
        }
        a.core.state["fps"] =
            json!({"state":"native","idleFrameAvailable":true,"restoreAvailable":true});
        assert_eq!(a.control_at(1200, 750), 231);
        assert_eq!(a.control_at(1200, 690), 0);
        assert_eq!(fps_label(0, &a.core.state["fps"]), "360 FPS");
        assert_eq!(fps_label(8, &a.core.state["fps"]), "5 FPS");
        a.core.state["fps"]["updatePending"] = json!(true);
        assert_eq!(fps_label(8, &a.core.state["fps"]), "25 FPS");
    }
}



#[test] fn review14_notice_pages_and_active(){
 let mut a=App::initial(PathBuf::from(ROOT),true,backend::Core::from_state(json!({"archive":(0..100).map(|i|json!({"title":i.to_string(),"active":false})).collect::<Vec<_>>() }), vec![]));
 a.go(7);for i in 0..100{if i>0&&i%6==0{assert!(a.route(267));}let id=a.control_at(1120,330+(i%6)*94);assert!(a.route(id));assert!(a.core.archive);assert_eq!(a.core.popup.as_ref().unwrap()["title"],i.to_string());a.route(403);}
 println!("100 archived actions and close routes matched"); 
}
