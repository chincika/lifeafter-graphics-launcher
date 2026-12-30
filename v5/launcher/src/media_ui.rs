use super::*;
use backend::{call, KINDS};
use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
pub const PERMISSION: &str =
    "仅市长或有权限的营地管理员可更换营地名片，请先确认您的账号具备更换权限。";
pub const GUIDE:&str="1. 进入游戏，传送至市政厅。\n2. 打开营地管理沙盘，选择「营地外观」。\n3. 点击外观沙盘内的营地雕像。\n4. 点击右下角「生成营地名片」。\n5. 在新界面点击「设置为新名片」。\n6. 看到“营地名片已更新”后退出游戏，再点击下方“已更新，恢复原版”。\n\n更换后预计 15 分钟内生效。 恢复原版不会撤销名片更新，无需等待显示。\n如更新失败或放弃更换，也请退出游戏并恢复原版。";
pub const NAMES: [&str; 4] = ["头像", "主页照片", "主页视频", "营地名片"];
pub fn available(state: &V) -> bool {
    let root=state["game"]["root"].as_str().unwrap_or("");
    !root.is_empty() && state["media"]["game"].as_str()==Some(root)
        && state["game"]["installation"]["platformId"]=="fever"
        && state["media"]["available"]==true
}
pub fn reason(state: &V) -> &'static str {
    if state["game"]["root"].as_str().unwrap_or("").is_empty() {
        return "尚未选择游戏包体，请选择最新发烧平台包体。";
    }
    match state["media"]["reasonCode"].as_str() {
        Some("old_pc") => "当前是老 PC 包体，请切换到最新发烧平台包体。",
        Some("no_game") => "未找到有效的游戏包体，请选择最新发烧平台包体。",
        _ if state["game"]["installation"]["platformId"]=="netease" => "当前是老 PC 包体，请切换到最新发烧平台包体。",
        _ => "当前发烧包体版本尚未适配，请更新或切换到已适配的最新发烧平台包体。",
    }
}
pub fn recovery_available(state: &V) -> bool {
    let root=state["game"]["root"].as_str().unwrap_or("");
    !root.is_empty() && state["media"]["game"].as_str()==Some(root)
        && state["media"]["recoveryAvailable"]==true
}
impl App {
    pub fn video_available(&self)->bool{
        let s=&self.core.state;
        available(s) || (s["media"]["videoAvailable"]==true && s["game"]["installation"]["platformId"]=="fever"
            && s["game"]["root"].as_str().is_some_and(|r|!r.is_empty() && s["media"]["game"]==r))
    }
    pub fn media_available(&self)->bool {if self.maintenance(KINDS[self.media]).is_some(){return false} if self.media==2 {self.video_available()}else{available(&self.core.state)}}
    pub fn patch_controls(&self)->(bool,bool,&'static str){
        let k=if self.core.capture{"capture"}else{"avatar"};
        let m=&self.core.state["media"];
        if m["game"].as_str().is_none() || m["game"]!=self.core.state["game"]["root"]{return(false,false,"请先选择游戏目录")}
        if m["deferred"].as_array().is_some_and(|v|v.iter().any(|i|i==k)) || m["patches"][k]["pending"]==true{return(false,false,"等待恢复，请先处理上次写入")}
        if m["patches"]["gameRunning"]==true{return(false,false,"请先退出游戏和官方启动器")}
        match m["patches"][k]["state"].as_str(){
            Some("original")=>(available(&self.core.state),false,"未安装"),
            Some("patched")=>(false,true,"已安装"),
            Some("partial")=>(false,true,"部分安装，请先还原"),
            Some("missing")=>(false,false,"版本或备份不匹配"),
            Some("shadowed")=>(false,false,"旧模块被覆盖，请检查备份"),
            _=>(false,false,"无法读取脚本状态"),
        }
    }
    pub fn media_control_enabled(&self,id:usize)->bool {
        if self.tab==4 && self.maintenance(KINDS[self.media]).is_some(){
            if matches!(id,250..=254|235|236|238|239|243|245..=249){return false}
        }
        match id {
            172=>self.video_available() || self.maintenance("video").is_some(),
            170|171|173=>available(&self.core.state)||self.maintenance(KINDS[id-170]).is_some(),
            253=>self.tab==4 && self.media==2 && !self.core.busy && self.video_available(),
            251 | 252 | 254 => self.tab==4 && self.media==2 && !self.core.busy && self.media_available() && self.core.upload["kind"]=="video",
            250 => self.tab==4 && !self.media_available(),
            235 | 236 | 239 | 243 | 245 | 247..=249 => self.media_available(),
            308=>self.patch_controls().0,309=>self.patch_controls().1,
            237 | 242 => self.media_available() || stoppable(),
            238 => self.media_available(),
            240 => self.media_available() || recovery_available(&self.core.state),
            _ => true,
        }
    }
    pub fn switch_media_kind(&mut self, next:usize) {
        if next>=4 || next==self.media{return;}
        let root=self.core.root();
        if self.media_available() && self.core.upload["expectedRoot"]==root && self.core.upload["kind"]==KINDS[self.media] {
            self.core.media_drafts[self.media]=(self.core.upload.take(),self.core.edits.max(100));
        }
        self.media=next;
        self.playback=None;self.go(4);
        let (asset,zoom)=std::mem::replace(&mut self.core.media_drafts[next],(V::Null,100));
        self.core.upload=if self.media_available() && asset["expectedRoot"]==root && asset["kind"]==KINDS[next]{asset}else{V::Null};
        self.core.edits=zoom;
        draw::clear_media16(); self.dropped=None; self.pressed=0; self.focus=0;
    }
    pub fn clear_media_input(&mut self) {
        self.playback=None;
        self.core.media_drafts=std::array::from_fn(|_|(V::Null,100));
        self.core.upload=V::Null;
        draw::clear_media16();
        self.core.edits=100;
        self.dropped=None;
        self.pressed=0; self.hover=0; self.focus=0;
    }
}
static STEP: AtomicU8 = AtomicU8::new(0);
static PENDING: AtomicU8 = AtomicU8::new(0);
pub fn phase(s: &str) {
    let n = match s {
        "waiting" => 1,
        "writing" => 2,
        "camera" => 3,
        "video" => 4,
        "restored" => 5,
        "closeFailed" => 6,
        _ => 0,
    };
    STEP.store(if n == 6 { 1 } else { n }, SeqCst);
    PENDING.store(n, SeqCst);
}
pub fn waiting() -> bool {
    STEP.load(SeqCst) == 1
}
pub fn stoppable() -> bool {
    matches!(STEP.load(SeqCst), 1 | 3 | 4)
}
pub fn confirm_write(h: isize, i: usize) -> bool {
    let warn = if i == 3 {
        format!("{PERMISSION}\n\n")
    } else {
        String::new()
    };
    flyout::msg(h,"请先退出游戏客户端",&format!("{warn}请退出所有游戏客户端和官方启动器。确认后，画质启动器会在后台检测退出状态，自动备份并写入{}脚本。写入期间请勿启动游戏。",NAMES[i]),true)
}
fn restore_choice(h: isize, retained: &str) -> bool {
    flyout::msg(h,"游戏仍在运行",&format!("点击“确认恢复原版”，启动器将立即强制结束所有安装目录下的游戏客户端和官方启动器，包括多开窗口。未保存的进度可能丢失。\n确认游戏退出后，将自动恢复原版备份。{retained}"),true)
}
impl App {
    pub fn media_progress(&mut self) -> bool {
        let h = self.core.owner;
        match PENDING.swap(0, SeqCst) {
            1 => {
                self.status = "正在后台等待所有游戏客户端退出…".into();
                let choice = flyout::wait_choice(h);
                if waiting() {
                    let r = self.core.root();
                    match choice {
                        Some(3) => {
                            self.status = "正在强制关闭游戏并检查剩余进程…".into();
                            if call(
                                "media",
                                json!(["closeForWrite",{"confirmed":true,"expectedRoot":r}]),
                                &r,
                            )
                            .is_err()
                                && waiting()
                            {
                                self.status="仍检测到游戏进程，请手动关闭所有游戏客户端和官方启动器。确认全部退出后会自动继续写入。".into();
                                flyout::msg(h, "未能关闭全部游戏进程", &self.status, false);
                            }
                        }
                        None => {
                            let _ = call("media", json!(["cancelWait", {}]), &r);
                        }
                        _ => {}
                    }
                }
            }
            2 => self.status = "正在备份并写入，请暂时不要启动游戏…".into(),
            3 => {
                self.status = "等待新头像照片，请在 15 分钟内进入游戏拍照。".into();
                flyout::msg(h,"请进入游戏拍照","头像脚本已就绪。请在 15 分钟内进入游戏，拍一张新照片。等启动器提示已替换后再上传。",false);
            }
            4 => self.status = "请在 15 分钟内回到游戏录制一段新视频。".into(),
            5 => self.status = "已恢复原版备份。游戏内已提交的内容不会改变。".into(),
            6 => {
                self.status="仍检测到游戏进程，请手动关闭所有游戏客户端和官方启动器。确认全部退出后会自动继续写入。".into();
                flyout::msg(h, "未能关闭全部游戏进程", &self.status, false);
            }
            _ => return false,
        };
        true
    }
    pub fn media_done(&mut self, row: &V) {
        let h = self.core.owner;
        let Some(i) = KINDS.iter().position(|k| row["kind"] == *k) else {
            return;
        };
        if i == 2 {
            self.status = "已完成录像替换，请在游戏内确认预览。".into();
            return;
        }
        let body = if i == 3 {
            GUIDE.to_string()
        } else {
            format!("{}\n上传成功后，请先关闭游戏，再点击“已上传”恢复原版备份。游戏内已上传的内容不会改变。\n即使未上传或上传失败，也请恢复原版。",if i==0{"头像照片已替换，请在游戏内确认预览并上传。"}else{"请进入游戏拍照，确认预览后上传。"})
        };
        if flyout::msg(h, &format!("{}已写入", NAMES[i]), &body, true) {
            if self.qa {
                let _ = restore_choice(
                    h,
                    if i == 3 {
                        "恢复不会撤销游戏内的名片更新。更换后预计 15 分钟内生效。"
                    } else {
                        "游戏内已上传的内容不会改变。"
                    },
                );
                self.status = "只读演示 · 未结束任何进程，未写入或恢复游戏文件".into();
            } else {
                self.restore_media(row.clone())
            }
        } else {
            self.status=if i==3{"请在市政厅的营地管理沙盘中选择「营地外观」，点击营地雕像，点击右下角「生成营地名片」，再在新界面点击「设置为新名片」。看到“营地名片已更新”后退出游戏，在媒体备份中恢复原版。更换后预计 15 分钟内生效。"}else{"原版尚未恢复。结束本轮操作后，请关闭游戏，在媒体备份中点击“已上传”或“恢复备份”。"}.into();
        }
    }
    pub fn restore_media(&mut self, row: V) {
        let h = self.core.owner;
        self.job(238,move|r|{
 if row["game"]!=r{return Err("游戏目录已改变".into())}
 let retained=if row["kind"]=="camp"{"恢复不会撤销游戏内的名片更新。更换后预计 15 分钟内生效。"}else{"游戏内已上传的内容不会改变。"};
 let mut v=json!({"id":row["id"],"confirmed":true});
 let mut t=call("media",json!(["restore",v]),&r)?;
 if t["data"]["needsExit"]==true{
 let close=restore_choice(h,retained);
 v["closeToken"]=t["data"]["token"].clone();
 v["waitForExitOnly"]=json!(!close);
 t=call("media",json!(["restore",v]),&r)?;
 }
 let (title,body)=if t["data"]["closeFailed"]==true{("未能关闭全部游戏进程","仍检测到游戏进程，请手动关闭所有游戏客户端和官方启动器。原版尚未恢复，启动器将在游戏退出后自动重试。".into())}else if t["data"]["deferred"]==true{("等待退出游戏后恢复原版","请退出所有游戏客户端和官方启动器，保持画质启动器运行。检测到退出后将自动恢复原版备份。".into())}else if t["data"]["restored"]==true{("恢复完成",format!("已恢复原版备份。{retained}"))}else{return Err("请重新确认恢复".into())};
 Ok(json!({"title":title,"text":body}))
 })
    }
}
