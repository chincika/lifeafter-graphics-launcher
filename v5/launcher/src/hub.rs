use crate::{business as biz, monitor, profiles};
use serde_json::{json, Value as V};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    thread,
    time::Duration,
};

type R<T = V> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub mod fps;
mod history;
pub fn normalize_legacy_history(v:&V,now:u64)->Result<Vec<V>,String>{history::normalize_v4(v,now).map_err(|e|e.to_string())}
mod lan;
pub fn recommendation(p:&str)->V{schedule::recommended(p)}
pub fn remote_clients()->usize {lan::client_count()}
pub(crate) mod media;
mod upgrade_data09;
/// Read-only preflight; the caller must prevent jobs from starting after the check.
pub fn migration_ready(data:&std::path::Path)->Result<(),String>{upgrade_data09::inspect(&data.join("v5"))}
pub fn upgrade_media_ready()->Result<(),String>{
    let _guard=profiles::ACTION.try_lock().map_err(|_|"当前仍有本地写入/恢复任务，请稍后重试".to_string())?;
    if profiles::planning(){return Err("当前仍有计划中的本地任务，请稍后重试".into());}
    upgrade_data09::inspect(&biz::folder())
}
pub mod online;
mod schedule;

static SETTINGS: Mutex<()> = Mutex::new(());
fn prefs() -> V {
    biz::load("preferences.json").unwrap_or(json!({}))
}
fn put(key: &str, value: V) -> R<()> {
    let _guard = SETTINGS.lock().unwrap();
    let mut s = prefs();
    s[key] = value;
    biz::save("preferences.json", &s)?;
    Ok(())
}
fn ok(data: V) -> V {
    json!({"ok":true,"data":data})
}
pub fn test() -> bool {
    cfg!(test)
        || std::env::args()
            .any(|a| matches!(a.as_str(), "--review" | "--qa" | "--bench" | "--self-test" | "--memory-check"))
}
pub fn tray() -> bool {
    prefs()["minimizeToTray"] != false
}
fn emit(name:&str,v:&V){crate::event(name,v)} fn open(path: &str) -> R {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let s: Vec<_> = path.encode_utf16().chain([0]).collect();
    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            windows_sys::core::w!("open"),
            s.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if rc as isize <= 32 {
        return Err("系统无法打开目标".into());
    }
    Ok(ok(V::Null))
}
pub static LAN_FAILURE:std::sync::Mutex<Option<String>>=std::sync::Mutex::new(None);
pub fn init() {
    
    if !test() {
        thread::spawn(|| {
            if prefs()["lanEnabled"] == true {
                if let Err(e) = lan::start() {
                    let _=put("lanEnabled",json!(false));
                    crate::log(&format!("局域网服务启动失败：{e}"));
                    *LAN_FAILURE.lock().unwrap()=Some(format!("局域网服务启动失败：{e}"));
                }
            }
            online::start();
        });
    }
}
pub use schedule::decorate;

pub fn checked(op: &str, args: &V, root: &str) -> R {
    let media = op == "media";
    let write = matches!(
        op,
        "applyNativeFps" | "restoreNativeFps" | "repairNativeFpsStartup"
    ) || media
        && matches!(
            args[0].as_str(),
            Some("apply" | "restore" | "patchApply" | "patchRestore" | "videoTarget")
        );
    if write && (test() || profiles::planning()) {
        return Err("测试或多开期间不写入游戏".into());
    }
    let _lock = if write {
        Some(
            profiles::ACTION
                .try_lock()
                .map_err(|_| "已有操作正在进行")?,
        )
    } else {
        None
    };
    if write || (media && !matches!(args[0].as_str(),Some("image"|"upload"|"video"|"cancelWait"))) || op == "openNativeFpsBackups" {
        if biz::load("settings.json").unwrap_or_default()["active"] != root
            || biz::inspect(root).is_none()
        {
            return Err("请先选择游戏安装目录".into());
        }
    }
    let x = &args[0];
    let y = &args[1];
    match op {
        "bootstrap" => Ok(ok(
            json!({"background":lan::state(),"update":online::state(),"processScheduling":{"policies":schedule::policies()}}),
        )),
        "getProcessScheduling" => Ok(ok(
            json!({"topology":schedule::topology(),"policies":schedule::policies()}),
        )),
        "saveProcessPolicy" => schedule::save(x, y),
        "resetProcessPolicy" => schedule::save(x,&schedule::recommended(x.as_str().unwrap_or(""))),
        "importLegacyHistory"=>history::import_file(Path::new(x.as_str().ok_or("缺少历史文件")?)),
        "getHistory" | "exportHistory" | "openHistoryFolder" => {
            history::request(op, x.as_str().unwrap_or("total"), y)
        }
        "media" => media::request(Path::new(root), x.as_str().unwrap_or(""), y),
        "getBackgroundState"
        | "setBackgroundOption"
        | "rotatePairingCode"
        | "revokeRemoteDevice"
        | "revokeAllRemoteDevices"
        | "openRemotePage" => lan::request(op, x, y),
        "getFpsConsent"
        | "acceptFpsConsent"
        | "openNativeFpsBackups"
        | "applyNativeFps"
        | "restoreNativeFps"
        | "repairNativeFpsStartup" => fps::request(Path::new(root), op, x),
        "openRichLink" => {
            let u = x.as_str().unwrap_or("");
            let url: url::Url = u.parse()?;
            if url.scheme() != "https"
                || !url.username().is_empty()
                || url.password().is_some()
                || u.len() > 2048
            {
                return Err("无效链接".into());
            }
            open(url.as_str())?;
            Ok(json!(true))
        }
        _ => online::request(op, x, y),
    }
}
pub fn schedule_handoff(preset:&str,pid:u32,raw:u64,path:&std::path::Path)->R<()>{schedule::apply_checked(preset,pid,Some((raw,path)))}
pub fn tray_server()->V {lan::state()["server"].clone()}
pub fn local_notice()->Option<V>{
    if test(){return None}
    let marker=biz::load(".v5-data-schema.json")?;
    if prefs()["migrationRead14"]==true || marker["completed"]!=true || !marker["converted"].as_array().is_some_and(|v|!v.is_empty()){return None}
    Some(json!({"title":"4.1 数据迁移已完成","body":format!("已转换 {} 类数据。旧数据和恢复备份仍保留在原安装目录的 data 文件夹。\n\n主题、公告提醒频率和已读记录需要重新设置。旧设备授权不沿用，请将书签更新为当前地址（端口 17667）并重新配对。最多 32 台设备，每次授权 30 天。",marker["converted"].as_array()?.len())}))
}
pub fn mark_migration(){let _=put("migrationRead14",json!(true));}
pub fn mark_tray_tip()->bool{
    if test() || prefs()["trayTipShown"]==true{return false}
    put("trayTipShown",json!(true)).is_ok()
}
mod slots;
pub fn finish_media(){media::resume_when(true)}
pub fn recover() {
    media::resume()
}
pub fn retain_ui() -> bool {
    if test() {
        return std::env::args().any(|a| a == "--keep");
    }
    prefs()["retainUI"] == true
}
pub fn set_retain(value: bool) -> R<()> {
    put("retainUI", json!(value))
}
pub fn dark_theme()->bool{prefs()["theme"]=="dark"}
pub fn save_theme(dark:bool)->R<()>{put("theme",json!(if dark{"dark"}else{"light"}))}

#[cfg(test)] pub(crate) fn review14_inspect(d:&std::path::Path)->Result<(),String>{upgrade_data09::inspect(d)}
