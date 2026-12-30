use super::*;
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
};
pub static DIRTY: AtomicBool = AtomicBool::new(false);
pub const DISCLAIMER: &str = "我已知晓随意安装补丁可能造成游戏异常，确认手动安装补丁";
pub const KINDS: [&str; 4] = ["avatar", "photo", "video", "camp"];
pub type Reply = (usize, Result<V, String>);
pub struct Core {
    pub state: V,
    pub tx: mpsc::Sender<Reply>,
    pub rx: mpsc::Receiver<Reply>,
    pub busy: bool,
    pub manual_hotfix: bool,
    pub refreshing: bool,
    pub developer: bool,
    pub capture: bool,
    pub popup: Option<V>,
    pub agreed: bool,
    pub archive: bool,
    pub details: bool,
    pub hf: hotfix_ui::State,
    pub edits: usize,
    pub upload: V,
    pub media_drafts: [(V, usize); 4],
    pub scale: i32,
    pub main: usize,
    pub other: usize,
    pub delay: u64,
    pub page: usize,

    pub auto: Vec<V>,
    pub release_dialog:u8,
    pub last_release_prompt:u64,
    pub install_exit_pending:bool,
    pub install_exit_committed:bool,
    pub release_result_seen:V,
    pub release_result_popup:V,

    pub owner: isize,
}
pub fn call(op: &str, args: V, root: &str) -> R<V> {
    let v = hub::checked(op, &args, root)?;
    if v["ok"] == false {
        return Err(v["error"].as_str().unwrap_or("操作失败").into());
    }
    Ok(v)
}
pub fn data(op: &str, args: V, root: &str) -> V {
    match call(op, args, root) {
        Ok(v) => v.get("data").cloned().unwrap_or(v),
        Err(e) => {
            log(&format!("{op} {e}"));
            json!({"error":e.to_string()})
        }
    }
}
fn combine_notices(state: &mut V, hotfix: V) {
    let Some(items) = hotfix.as_array() else {
        return;
    };
    for key in ["active", "archive"] {
        let mut combined = Vec::new();
        for item in items
            .iter()
            .filter(|m| key != "active" || m["active"] != false)
            .take(if key == "active" { 3 } else { usize::MAX })
        {
            let mut item = item.clone();
            item["hotfix"] = json!(true);
            combined.push(item)
        }
        if let Some(rows) = state[key].as_array_mut() {
            combined.append(rows)
        }
        // The signed minimum-security policy must remain visible ahead of component news.
        if key == "active" {
            combined.sort_by_key(|m| m["id"] != "__security_update");
        }
        state[key] = V::Array(combined)
    }
}
fn snapshot(game: V) -> V {
    let r = game["root"].as_str().unwrap_or("");
    let get = |op: &str, args| data(op, args, r);
    let boot = get("bootstrap", json!([]));
    let fps = if r.is_empty() {
        V::Null
    } else {
        match profiles::dispatch(&json!({"op":"status","root":r})) {
            Ok(v) => v["data"].clone(),
            Err(e) => json!({"message":e.to_string()}),
        }
    };
    let media = if r.is_empty() {
        V::Null
    } else {
        get("media", json!(["info", {}]))
    };
    let history: Vec<_> = ["day", "week", "month", "total"]
        .into_iter()
        .map(|k| get("getHistory", json!([k])))
        .collect();
    let mut state = json!({"boot":boot,"fps":fps,"media":media,"history":history,"hot":get("hotfixDetails",json!([false])),"policy":get("getProcessScheduling",json!([])),"consent":get("getFpsConsent",json!([])),"instances":instances(),"archive":get("getNoticeArchive",json!([]))["messages"],"active":get("getNotices",json!([true]))["messages"],"unread":get("getNotices",json!([false,true]))["messages"]});
    combine_notices(&mut state, get("hotfixNotices", json!([])));
    state["record"] = monitor::dispatch("state".into(), 0).unwrap_or_default()["enabled"].clone();
    state["game"] = game;
    state
}
pub fn instances() -> V {
    monitor::dispatch("snapshot".into(), 0).unwrap_or_default()["data"]["instances"].clone()
}
impl Core {
    pub fn new() -> Self {
        business::prefetch();
        monitor::start();
        let game = business::handle("init", "").unwrap_or_else(|e| json!({"summary":e}));
        let _ = hub::online::load_previous();
        let state = snapshot(game);
        log(&format!(
            "loaded installations={} fps={} media={} history={} archive={} encoder={}",
            state["game"]["installations"]["installations"]
                .as_array()
                .map_or(0, Vec::len),
            state["fps"]["state"],
            state["media"]["layout"],
            state["history"].as_array().unwrap().len(),
            state["archive"].as_array().map_or(0, Vec::len),
            state["media"]["encoder"]
        ));
        let auto = if hub::test() {
            vec![]
        } else {
            hub::online::automatic()
        };
        let mut core=Self::from_state(state, auto);
        if let Some(n)=hub::local_notice(){core.state["migration14"]=n;}
        core
    }
    pub fn from_state(state: V, auto: Vec<V>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            state,
            tx,
            rx,
            busy: false,
            manual_hotfix: false,
            refreshing: false,
            developer: false,
            capture: false,
            popup: None,
            agreed: false,
            archive: false,
            details: false,
            hf: hotfix_ui::State::default(),
            edits: 0,
            upload: V::Null,
            media_drafts: std::array::from_fn(|_| (V::Null,100)),
            scale: 15,
            main: 1,
            other: 8,
            delay: 20,
            page: 0,

            auto,
            release_dialog:0, last_release_prompt:0, install_exit_pending:false, install_exit_committed:false,
            release_result_seen:V::Null, release_result_popup:V::Null,

            owner: 0,
        }
    }
    pub fn root(&self) -> String {
        self.state["game"]["root"]
            .as_str()
            .unwrap_or("")
            .to_string()
    }
    pub fn bg(&self) -> &V {
        &self.state["boot"]["background"]
    }
    pub fn updates(&self) -> &V {
        &self.state["boot"]["update"]
    }
    pub fn list(&self, archive: bool) -> &[V] {
        self.state[if archive { "archive" } else { "active" }]
            .as_array()
            .map(|v| v.as_slice())
            .unwrap_or_default()
    }
    pub fn hotfix_modal(&self) -> bool {
        self.popup.is_none() && !self.details && (!self.busy || self.manual_hotfix) && (self.auto.is_empty() || self.manual_hotfix) && !self.install_exit_pending && self.hf.present()
    }
    pub fn modal(&self) -> bool {
        self.popup.is_some() || self.details || self.hotfix_modal()
    }
}
pub fn trim(s: &str, n: usize) -> String {
    let t = s.lines().next().unwrap_or("");
    if t.chars().count() <= n {
        t.into()
    } else {
        format!("{}…", t.chars().take(n - 1).collect::<String>())
    }
}
pub use crate::flyout::{menu, msg};
impl App {
    pub fn sync_game(&mut self, read: bool) {
        let g = &self.core.state["game"];
        self.perf = g["performanceMode"] != false;
        self.flags[1] = self.core.bg()["minimizeToTray"] == true;
        self.flags[2] = self.core.bg()["autoStart"] == true;
        if read {
            self.status = g["summary"].as_str().unwrap_or("请选择游戏目录").into();
            let s = self
                .status
                .trim_start_matches("当前档位：")
                .split(" / ")
                .next()
                .unwrap_or("");
            if let Some(i) = PRESETS.iter().position(|v| *v == s) {
                self.p = i
            } else if s == "挂机画质" {
                self.p = 8
            }
        }
    }
    pub fn job<F: FnOnce(String) -> R<V> + Send + 'static>(&mut self, id: usize, f: F) {
        if self.core.busy {
            self.status = "已有任务正在运行".into();
            return;
        }
        if id == 995 {
            self.core.refreshing = true;
        }
        self.core.busy = id != 995;
        self.core.manual_hotfix = id == 303;
        if id == 303 { self.core.details=false; self.scroll=0; self.status="正在检查热更新，请稍候…".into(); }
        else if id != 995 { self.status = "正在处理…".into(); }
        let tx = self.core.tx.clone();
        let root = self.core.root();
        let tab = self.tab;
        thread::spawn(move || {
            let reply = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let r = f(root.clone())?;
                if id==995 {
                    let get=|op:&str,args|data(op,args,"");
                    let mut data=json!({"boot":get("bootstrap",json!([])),"hot":get("hotfixDetails",json!([false])),"archive":get("getNoticeArchive",json!([]))["messages"],"active":get("getNotices",json!([true]))["messages"],"unread":get("getNotices",json!([false,true]))["messages"]});
                    combine_notices(&mut data,get("hotfixNotices",json!([])));
                    if tab==3 && !root.is_empty(){
                        data["forRoot"]=json!(root);
                        data["fps"]=match profiles::dispatch(&json!({"op":"status","root":root})){
                            Ok(v)=>v["data"].clone(),Err(e)=>json!({"message":e.to_string()})
                        };
                    }
                    if matches!(tab,4|6) {data["mediaRoot"]=json!(root);data["media"]=if root.is_empty(){V::Null}else{self::data("media",json!(["info",{}]),&root)};}
                    if tab==2{data["history"]=json!(["day","week","month","total"].map(|k|get("getHistory",json!([k]))))}
                    return Ok(data)
                }
                let game = business::handle("state", "")?;
                Ok::<V, Box<dyn std::error::Error + Send + Sync>>(
                    json!({"result":r,"state":snapshot(game)}),
                )
            }))
            .unwrap_or_else(|_| Err("任务异常中止，请检查日志".into()))
            .map_err(|e| e.to_string());
            let _ = tx.send((id, reply));
        });
    }
    pub fn service(&mut self, id: usize, op: &'static str, args: V) {
        self.job(id, move |r| call(op, args, &r))
    }
    pub fn tick(&mut self) -> bool {
        let mut changed = hotfix_ui::tick(self) | self.media_progress();
        if let Some(v)=hub::online::take_release_progress() {
            if self.core.busy && upgrade_ui::install_busy(&v) {
                self.core.state["boot"]["update"]=v;
                changed=true;
            }
        }
        if let Ok((id, res)) = self.core.rx.try_recv() {
            if id == 994 {
                if let Ok(v) = res {
                    if let Some(text) = v.as_str() {
                        self.status = text.into()
                    }
                }
                return true;
            }
            if id == 995 {
                self.core.refreshing = false;
                if self.core.busy {
                    DIRTY.store(true, Ordering::Relaxed);
                    // The refresh snapshot is stale, not the progress just consumed above.
                    return changed;
                }
                if let Ok(mut updated) = res {
                    for key in ["boot", "hot", "archive", "active", "unread"] {
                        self.core.state[key] = updated[key].take();
                    }
                    if updated["forRoot"] == self.core.root() {
                        self.core.state["fps"] = updated["fps"].take()
                    }
                    if !updated["mediaRoot"].is_null() && updated["mediaRoot"]==self.core.root() {
                        let was_available=self.media_available();
                        self.core.state["media"]=updated["media"].take();
                        if !self.media_available() && (was_available || !self.core.upload.is_null()) {self.clear_media_input();}
                    }
                    self.core.page = self
                        .core
                        .page
                        .min(self.core.list(true).len().saturating_sub(1) / 6);
                    if updated["history"].is_array() {
                        self.core.state["history"] = updated["history"].take()
                    }
                    let route = &self.core.updates()["downloadRoute"];
                    if self.status == "正在检测下载线路…" && route["source"] != "checking"
                    {
                        self.status = format!(
                            "{} · {}",
                            hub::online::route_title(route),
                            route["detail"].as_str().unwrap_or("")
                        );
                        self.history.push(self.status.clone());
                    }
                    if !self.qa {
                        self.core.auto = hub::online::automatic();
                    }
                }
                return true;
            }
            self.core.busy = false;
            self.core.manual_hotfix = false;
            changed = true;
            match res {
                Ok(mut v) => {
                    let r = v["result"].take();
                    let old = self.core.root();
                    self.core.state = v["state"].take();
                    if old != self.core.root() || !self.media_available() {self.clear_media_input();}
                    self.sync_game(false);
                    let text = r["text"]
                        .as_str()
                        .or(r["path"].as_str())
                        .or(r["data"]["message"].as_str())
                        .unwrap_or("操作完成");
                    self.status = text.to_string();
                    if id==303 {
                        let check=r.get("data").filter(|x|x.is_object()).unwrap_or(&r);
                        if check.get("items").is_some() {self.core.state["hot"]=check.clone();}
                        self.status=if let Some(e)=check["error"].as_str().filter(|s|!s.is_empty()) {format!("热更新检查未完成：{e}")}
                        else if check["checking"]==true {"正在进行的热更新检查仍在后台运行".into()}
                        else {"热更新检查已完成，查看详情可核对两通道与生效状态。".into()};
                    }
                    if id==224 && !self.qa && r["restartRequired"]==true && r["data"]["phase"]=="handoff" && upgrade_ui::auto(&r["data"]) {
                        self.core.install_exit_pending=true;self.core.state["boot"]["update"]=r["data"].clone();self.go(7);
                        self.status="安装助手已就绪。正常退出后会原位升级。".into();
                    }
                    if id==224 && !self.qa && r["restartRequired"]==true && !self.core.install_exit_pending{
                        let _=hub::online::installer::cancel_handoff();
                        self.status="更新接管状态异常，已停止接管；原程序继续运行。".into();
                        self.core.state["boot"]["update"]["phase"]=json!("install_failed");
                        self.core.state["boot"]["update"]["error"]=json!(self.status);
                    }
                    if id==224 && r["data"]["phase"]=="downloaded" {
                        let path=r["data"]["filePath"].as_str().or(r["path"].as_str()).unwrap_or("路径未返回");
                        self.open_notice(json!({"title":"更新包已下载并校验","body":format!("尚未安装或替换当前程序。请按需要手动使用已校验安装包。\n文件位置：{path}")}),true);
                    }
                    if id==499{self.status="已确认更新结果。".into();}
                    if id == 239 {
                        if let Some(path) = r["data"]["output"].as_str() {
                            self.status = format!("已保存至 {path}");
                        }
                    }
                    if id == 220 {
                        self.note_scroll = 0;
                    }
                    if matches!(id, 9 | 10 | 210 | 211) {
                        self.sync_game(true)
                    }
                    if id == 10 {
                        self.status = if r["canceled"] == true {
                            "已取消选择".into()
                        } else {
                            format!("当前目录 · {}", self.core.root())
                        };
                    }
                    if id == 236 && self.media_available() && r["data"]["expectedRoot"] == self.core.root() && r["data"]["kind"] == KINDS[self.media] {
                        self.core.upload = r["data"].clone();
                        draw::clear_media16();
                        self.core.edits = 100;
                        self.status = if self.media == 2 {
                            "开始等待后，请在游戏相册中使用「智能成片」录制一段新视频。"
                        } else {
                            "确认写入后将等待游戏退出，自动备份并写入脚本。"
                        }
                        .into()
                    }
                    if id == 238 {
                        flyout::msg(
                            self.core.owner,
                            r["title"].as_str().unwrap_or("媒体备份"),
                            &self.status,
                            false,
                        );
                    }
                    if id == 237 && r["data"].is_object() {
                        self.media_done(&r["data"])
                    }
                    if matches!(id, 308 | 309) {
                        self.status = match r["data"]["state"].as_str() {
                            Some("patched") => "已安装游戏脚本补丁。",
                            Some("original") => "已还原游戏脚本补丁。",
                            _ => "已更新游戏脚本补丁。",
                        }
                        .into();
                    }
                    // Manual 303 has a receipt of its own; do not obscure its terminal HUD
                    // by reopening details after the asynchronous reply.
                    if id == 302 { self.scroll=0; self.core.details = true; }
                }
                Err(s) => {
                    self.status = s;
                    if matches!(id, 224 | 225) && !self.qa {
                        // A periodic check may have taken CHECK after consent; never silently retry a download.
                        DIRTY.store(true, Ordering::Relaxed);
                        let reason=self.status.clone();
                        self.go(7);
                        self.status=reason;
                        flyout::msg(self.core.owner,"更新操作未完成",&format!("{}\n\n可在「消息与更新」稍后重试。",self.status),false);
                    }
                    if matches!(id, 236..=239 | 308 | 309) {
                        flyout::msg(
                            self.core.owner,
                            if id >= 308 {
                                "脚本操作未完成"
                            } else {
                                "个性化任务已停止"
                            },
                            &self.status,
                            false,
                        );
                    }
                    log(&self.status)
                }
            }

            let action = match id {
                6 => "性能通道",
                7 => "应用画质",
                8 => "应用并启动",
                9 => "读取当前画质",
                10 => "游戏目录",
                11 => "调度策略",
                13 => "刷新实例",
                152 | 156..=159 => "多开启动",
                210 | 211 => "恢复画质",
                220 => "检查更新",
                234 => "刷新帧率状态",
                230 => "启用游戏内帧率",
                231 => "恢复官方帧率",
                232 => "修复高帧黑屏",
                236 => "导入素材",
                237 => "应用素材",
                238 => "恢复素材",
                239 => "导出素材",
                308 => "安装脚本补丁",
                309 => "还原脚本",
                _ => "设置",
            };
            let root = self.core.root();
            self.detail = Some(if id == 9 {
                self.status.clone()
            } else if id == 236 && self.status.starts_with("素材准备") {
                format!(
                    "已导入{} · {}\n{}",
                    ["头像", "主页照片", "主页视频", "营地名片"][self.media],
                    self.core.upload["name"].as_str().unwrap_or("图片"),
                    "仅生成预览，尚未替换游戏文件。"
                )
            } else {
                format!(
                    "{} · {}{}",
                    action,
                    self.status,
                    if matches!(id, 7 | 8 | 210 | 211 | 230..=232 | 237 | 238 | 308 | 309) {
                        format!("\n{root}")
                    } else {
                        String::new()
                    }
                )
            });
            if id != 995 {
                self.history.push(self.status.clone());
                if self.history.len() > 300 {
                    self.history.remove(0);
                }
            }
        }
        let due =
            (matches!(self.tab, 2 | 4 | 5) || matches!(self.core.updates()["installedUpdateResult"]["phase"].as_str(),Some("waiting"|"installing"|"verifying"|"restarting"))) && self.last_refresh.elapsed().as_secs() >= 3 && !self.qa && !self.core.install_exit_pending;
        if !self.core.install_exit_pending && !self.core.busy && !self.core.refreshing && (DIRTY.swap(false, Ordering::Relaxed) || due)
        {
            self.last_refresh = std::time::Instant::now();
            self.job(995, |_| Ok(V::Null));
        }
        if !self.core.install_exit_pending && !self.core.modal() && !self.core.auto.is_empty() && !self.core.busy {
            let m = self.core.auto.remove(0);
            self.open_notice(m, false);
            changed = true;
        }
        if !self.qa && !self.core.modal() && !self.core.busy && self.core.auto.is_empty() {
            let local=self.core.state["migration14"].take();
            let warning=self.core.state["fps"]["warning"].as_str().unwrap_or("").to_string();
            if local.is_object(){self.open_notice(local,true);hub::mark_migration();return true}
            if !warning.is_empty() && !hub::fps::warning_seen(&self.core.root(),&warning){
                self.open_notice(json!({"title":"游戏更新与帧率检查","body":warning}),true);return true
            }
        }
        // Never cover a notice, hotfix, or user operation. Present a verified release once per check.
        if !self.core.install_exit_pending && !self.core.modal() && !self.core.busy && self.core.auto.is_empty() && !self.qa && upgrade_ui::release_allowed(self.core.updates()) {
            let v=self.core.updates().clone();
            if let Some(r)=upgrade_ui::outcome(&v).filter(|r| r["acknowledged"]!=true && !r["id"].is_null() && r["id"]!=self.core.release_result_seen) {
                self.core.release_result_seen=r["id"].clone();self.core.release_result_popup=r["id"].clone();
                let ok=upgrade_ui::outcome_success(r);
                self.open_notice(json!({"title":if ok{"更新安装已完成"}else{"更新未完成"},"body":format!("版本：{}\n{}{}",r["version"].as_str().unwrap_or("未知"),r["message"].as_str().or(r["error"].as_str()).unwrap_or("安装助手已返回结果。"),if ok{""}else{"\n可以在「消息与更新」立即检查并重新确认更新。"})}),true);
                return true;
            }
            if let Some(stamp)=hub::online::release_stamp(&v).filter(|n|*n>self.core.last_release_prompt) {
                self.core.last_release_prompt=stamp;
                self.release_offer(&v,false);
                changed=true;
            }
        }
        if self.qa && self.core.state["sample14"]==true{return changed}
        let v = instances();
        if self.core.state["instances"] != v {
            self.core.state["instances"] = v;
            changed = true
        }
        changed
    }
    pub fn review_release(&mut self,id:usize) {
        if !self.qa || !std::env::args().any(|s|s=="--review"){return}
        self.core.popup=None;self.core.archive=false;self.core.details=false;self.core.auto.clear();self.core.release_dialog=0;self.scroll=0;
        self.go(7);
        let mut v=json!({"phase":"available","message":"离线审核样例：发现兼容正式版。","currentVersion":"5.0.0-preview","latestVersion":"5.0.0","verifiedAsset":{"name":"离线样例（不可下载）"},"releaseNotes":"离线审核样例，不会联网、下载或安装。\n本次演示用于核对版本说明及确认流程。","awaitingConsent":true,"updateAvailable":true,"updatePromptSerial":8,"installKind":"installed","automaticInstallSupported":true});
        if id==482{v["phase"]=json!("downloading");v["progress"]=json!(45);v["bytesPerSecond"]=json!(3470000);v["awaitingConsent"]=json!(false);}
        if id==483{v["phase"]=json!("error");v["message"]=json!("下载失败");v["error"]=json!("离线样例：更新包摘要不匹配，未安装。");v["awaitingConsent"]=json!(false);}
        self.core.state["boot"]["update"]=v.clone();self.core.last_release_prompt=8;
        if id==480 {v=json!({"phase":"local_test","installKind":"portable","automaticInstallSupported":false,"updateAvailable":false,"awaitingConsent":false});self.core.state["boot"]["update"]=v.clone();}
        if id==481 {self.release_offer(&v,true);}
        if id>=485 {
            v["installKind"]=json!("installed");v["automaticInstallSupported"]=json!(true);
            v["awaitingConsent"]=json!(false);
            match id{
                485=>{v["awaitingConsent"]=json!(true);self.core.state["boot"]["update"]=v.clone();self.release_offer(&v,false);},
                486=>{v["phase"]=json!("preparing");v["message"]=json!("离线审核：正在准备安装助手。");},
                487=>{v["phase"]=json!("handoff");v["message"]=json!("离线审核：等待任务安全结束，不退出。");},
                488=>{v["phase"]=json!("install_succeeded");v["installedUpdateResult"]=json!({"id":"qa-ok","phase":"done","version":"5.0.0","message":"离线审核：模拟安装完成与重新启动。"});self.open_notice(json!({"title":"更新安装已完成","body":"离线审核样例：展示下一次启动时的验证成功结果。未实际安装。"}),true);},
                489=>{v["phase"]=json!("install_failed");v["error"]=json!("离线审核样例：安装助手未接管，程序保留原状态。");v["installedUpdateResult"]=json!({"id":"qa-fail","phase":"error","version":"5.0.0","message":"离线审核：模拟安装失败。"});self.open_notice(json!({"title":"更新未完成","body":"离线审核样例：模拟安装助手失败。启动器未被强制退出，可重新检查更新。"}),true);},
                494=>{v["currentVersion"]=json!("4.1.0");v["upgradeFromVersion"]=json!("4.1.0");v["awaitingConsent"]=json!(true);self.core.state["boot"]["update"]=v.clone();self.release_offer(&v,false);},
                _=>{}
            }
            self.core.state["boot"]["update"]=v.clone();
        }
        if id==484 {self.open_notice(json!({"id":"__security_update","type":"notice","title":"必须安装安全更新","body":"离线审核样例：安全策略要求至少 v5.0.0；受限操作暂停，仍可恢复官方配置。此演示不联网、不安装。"}),false);}
    }
    pub fn release_offer(&mut self,v:&V,decline:bool) {
        if !upgrade_ui::release_allowed(v){self.core.release_dialog=0;self.core.popup=None;self.status=upgrade_ui::phase_detail(v);return;}
        self.core.release_dialog=if decline {2}else{1};
        self.core.archive=false;self.core.agreed=false;self.scroll=0;
        let current=v["currentVersion"].as_str().unwrap_or(crate::hub::online::VERSION);
        let latest=v["latestVersion"].as_str().unwrap_or("未知");
        let notes:String=v["releaseNotes"].as_str().unwrap_or("暂无版本说明。").chars().take(6000).collect();
        self.notice_focus=0;
        self.core.popup=Some(if decline {
            json!({"title":"暂缓本次更新？","body":"将继续使用当前版本。若已收到强制安全策略，受限操作仍受限制。可在「消息与更新」重新检查。"})
        } else {
            json!({"title":"发现可用的 v5 正式版","body":format!("[rich]\n当前版本：{current}\n新版本：{latest}\n{}\n\n版本说明：\n{notes}",upgrade_ui::offer_body(v))})
        });
    }
    pub fn open_notice(&mut self, m: V, archive: bool) {
        self.notice_focus=0;self.resume_fps=false;
        self.core.archive = archive;
        self.core.agreed = false;
        self.scroll = 0;
        if !archive && !hub::test() {
            let _ = call("noticePresented", json!([m]), &self.core.root());
        }
        self.core.popup = Some(m);
    }
    pub fn close_notice(&mut self, ok: bool) {
        if self.core.details {
            self.core.details = false;
            return;
        }
        if self.core.release_dialog!=0 {
            if self.core.busy {
                self.status="请等待当前任务结束后再确认更新。".into();
                return; // Keep the consent dialog and token available.
            }
            let step=self.core.release_dialog;
            let v=self.core.updates().clone();
            if !upgrade_ui::release_allowed(&v) || hub::online::release_stamp(&v)!=Some(self.core.last_release_prompt) {
                self.core.release_dialog=0; self.core.popup=None;
                self.status="更新信息已变化，请重新检查。".into(); return;
            }
            if !ok {self.release_offer(&v,step==1);return}
            if !self.qa && step==1 && upgrade_ui::auto(&v){
                let safe=if profiles::busy()||media_ui::stoppable(){Err("当前仍有个性化或画质修改任务。".into())}else{hub::upgrade_media_ready()};
                if let Err(reason)=safe {self.status=format!("暂不能开始更新：{reason}");flyout::msg(self.core.owner,"请先结束修改任务",&self.status,false);return;}
            }
            self.core.release_dialog=0;self.core.popup=None;self.scroll=0;
            if self.qa {self.status=if step==1 && upgrade_ui::auto(&v){"离线审核：已确认下载并安装，未执行。"}else if step==1{"离线审核：已确认下载，未执行。"}else{"离线审核：已暂缓。"} .into();self.core.state["boot"]["update"]["awaitingConsent"]=json!(false);return}
            if step==1 {self.go(7);} // The confirmed package transfer must be visible, including startup offers.
            self.service(if step==1 {224} else {225},if step==1 {"confirmInstalledUpdate"} else {"postponeInstalledUpdate"},json!([self.core.last_release_prompt]));
            return
        }
        if !self.core.release_result_popup.is_null(){
            let id=self.core.release_result_popup.take();self.core.popup=None;self.scroll=0;
            if !self.qa {self.service(499,"acknowledgeInstalledUpdateResult",json!([id]));}
            return;
        }
        if let Some(mut m) = self.core.popup.clone() {
            if ok && !self.core.archive {
                if m["type"] == "disclaimer" && !self.core.agreed {
                    return;
                }
                m["agreed"] = json!(self.core.agreed);
                if !hub::test() {
                    if let Err(e) = call("acknowledgeNotice", json!([m]), &self.core.root()) {
                        self.status = e.to_string();
                        return;
                    }
                }
            }
            if !self.qa {
                DIRTY.store(true, Ordering::Relaxed)
            }
            self.core.popup = None;
            self.scroll = 0;
            self.notice_focus=0;
            if std::mem::take(&mut self.resume_fps) && ok && m["type"]=="disclaimer" && !self.qa {self.route(230);return;}
            if ok && m["id"]=="__security_update" && !self.qa {self.service(220,"checkForUpdates",json!([]));}
        }
    }
}

#[test]
fn component_notice_lists() {
    let mut s = json!({"active":[{"title":"普通"}],"archive":[{"title":"历史"}],"unread":[]});
    combine_notices(&mut s, json!([{"title":"组件","active":true}]));
    assert_eq!(s["active"][0]["hotfix"], true);
    assert_eq!(s["archive"][0]["title"], "组件");
    assert_eq!(s["archive"][1]["title"], "历史");
    assert_eq!(s["active"][1]["title"], "普通");
    assert_eq!(s["unread"], json!([]));
    let mut archive=json!({"active":[],"archive":[]});
    combine_notices(&mut archive,json!([{"title":"旧记录","active":false},{"title":"当前","active":true}]));
    assert_eq!(archive["active"].as_array().unwrap().len(),1);
    assert_eq!(archive["active"][0]["title"],"当前");
    assert_eq!(archive["archive"].as_array().unwrap().len(),2);
    let mut warning=json!({"active":[{"id":"__security_update"},{"id":"other"}],"archive":[]});
    combine_notices(&mut warning,json!([{"id":"component1"},{"id":"component2"},{"id":"component3"}]));
    assert_eq!(warning["active"][0]["id"],"__security_update");
    assert_eq!(warning["active"][1]["id"],"component1");
}
