use serde_json::{json, Value as V};
use std::{
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{Storage::FileSystem::GetDriveTypeW, System::Com::*, UI::Shell::*};
mod migration10;
pub fn prepare_installed_data()->Result<(),String>{migration10::init()}
pub fn preflight_legacy_data(data:&Path)->Result<(),String>{migration10::preflight(data)}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
pub fn folder() -> PathBuf {
    if std::env::args().any(|a| a == "--channel-test") {
        return super::runtime_dir().join("channel-test");
    }
    if cfg!(test)
        || std::env::args().any(|a| {
            a == "--review"
                || a == "--qa"
                || a == "--bench"
                || a == "--self-test"
                || a == "--memory-check"
        })
    {
        super::runtime_dir().join("bench-data")
    } else {
        let root=crate::logical_exe().unwrap().parent().unwrap().join("data");
        if crate::PORTABLE{root}else{root.join("v5")}
    }
}
pub fn save(file: &str, value: &V) -> Result<(), String> {
    let base = folder();
    fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let tmp = base.join(format!("{}.{}.tmp", file, std::process::id()));
    fs::write(&tmp, value.to_string())
        .and_then(|_| fs::rename(&tmp, base.join(file)))
        .map_err(|e| e.to_string())
}
fn read(path: &Path) -> Option<V> {
    if fs::metadata(path).ok()?.len() > 4194304 {
        return None;
    }
    let s = fs::read_to_string(path).ok()?;
    serde_json::from_str(s.trim_start_matches('\u{feff}')).ok()
}
pub fn load(file: &str) -> Option<V> {
    read(&folder().join(file))
}
fn root_key(root: &str) -> String {
    root.trim().trim_matches('"').replace('/', "\\").trim_end_matches('\\').to_lowercase()
}
fn same_root(a: &str, b: &str) -> bool { !a.is_empty() && root_key(a) == root_key(b) }
fn register(meta: &mut V, path: &str, manual: bool, active: bool, time: u64) {
    let entry=&mut meta[root_key(path)];
    if !entry.is_object() { *entry=json!({"source":"auto","addedAt":time,"lastUsedAt":0}); }
    if manual { entry["source"]=json!("manual"); }
    if active { entry["lastUsedAt"]=json!(time); }
}
// Read-only import of 4.1's registered local roots. Existing 07 choices win.
fn import_catalog(s:&mut V, previous:&V, fallback:&str) {
    let mut dirs:Vec<String>=serde_json::from_value(s["roots"].clone()).unwrap_or_default();
    let removed=s["removed"].as_array().cloned().unwrap_or_default();
    let mut meta=s["rootMetadata"].clone(); if !meta.is_object(){meta=json!({});}
    let old=previous["activeRoot"].as_str().filter(|r|!r.is_empty()).unwrap_or(fallback);
    let rows=previous["installations"].as_array().into_iter().flatten().take(128)
        .cloned().chain(std::iter::once(json!({"root":old})));
    for row in rows {
        let r=row["root"].as_str().unwrap_or("").trim().trim_end_matches(['\\','/']);
        let units=r.as_bytes();
        if units.len()<3 || units.len()>2048 || !units[0].is_ascii_alphabetic() || units[1]!=b':' || !matches!(units[2],b'\\'|b'/') || r.contains('\0')
            || removed.iter().any(|x|x.as_str().is_some_and(|x|same_root(x,r))) { continue; }
        // Reject escaped/reparse/device paths and non-local drives before probing.
        let root=Path::new(r);
        if root.components().any(|c|matches!(c,std::path::Component::ParentDir)) {continue;}
        let drive=wide_drive(units[0]);if unsafe{GetDriveTypeW(drive.as_ptr())}!=3{continue;}
        if root.ancestors().any(|d|fs::symlink_metadata(d).is_ok_and(|m|m.file_attributes()&0x400!=0)) {continue;}
        if !legacy_data_path(root){continue;}
        // Probe only the known bundle files; a V4 catalog cannot redirect this
        // migration into a junction elsewhere via its Documents subdirectory.
        if ["Documents","Documents/configs","Documents/configs/pcconfig","Documents/configs/qualityconfig","Documents/configs/release_version_config","lifeafter.exe","mingrizhihou.exe","FeverGamesLauncher.exe"].iter().any(|n|{
            match fs::symlink_metadata(root.join(n)){Ok(m)=>m.file_attributes()&0x400!=0,Err(e)=>e.kind()!=std::io::ErrorKind::NotFound}
        }){continue;}
        if inspect(r).is_none(){continue;}
        let path=if let Some(d)=dirs.iter().find(|d|same_root(d,r)){d.clone()}else{dirs.push(r.to_owned());r.to_owned()};
        if !meta[root_key(&path)].is_object(){
            let added=row["addedAt"].as_u64().unwrap_or_else(now);
            register(&mut meta,&path,row["source"]=="manual",false,added);
            meta[root_key(&path)]["lastUsedAt"]=json!(row["lastUsedAt"].as_u64().unwrap_or(0));
        }
        if s["active"].as_str().unwrap_or("").is_empty() && same_root(r,old){s["active"]=json!(path);}
    }
    s["roots"]=json!(dirs);s["rootMetadata"]=meta;
}
fn wide_drive(drive:u8)->[u16;4]{[u16::from(drive),58,92,0]}
// Resolve only the known legacy user-data locations, not arbitrary home directories.
// A retry is allowed until a valid source was actually read. Existing 08 migration
// flags could mean only that an empty directory was visited, so use a new flag.
fn legacy_data_path(dir:&Path)->bool{
    if !dir.is_absolute()||dir.components().any(|c|matches!(c,std::path::Component::ParentDir)){return false}
    let text=dir.to_string_lossy();let units=text.as_bytes();
    if units.len()<3||!units[0].is_ascii_alphabetic()||units[1]!=b':'||!matches!(units[2],b'\\'|b'/'){return false}
    if unsafe{GetDriveTypeW(wide_drive(units[0]).as_ptr())}!=3{return false}
    if !dir.ancestors().all(|p|fs::symlink_metadata(p).is_ok_and(|m|m.is_dir()&&m.file_attributes()&0x400==0)){return false}
    dir.canonicalize().is_ok_and(|p|p.to_string_lossy().trim_start_matches(r"\\?\").eq_ignore_ascii_case(&text))
}
fn bounded_legacy_file(p:&Path,limit:u64)->Option<String>{
    use std::io::Read;
    let m=fs::symlink_metadata(p).ok()?;
    if !m.is_file()||m.file_attributes()&0x400!=0||m.len()>limit{return None}
    let mut text=String::new();
    fs::File::open(p).ok()?.take(limit+1).read_to_string(&mut text).ok()?;
    if text.len()as u64>limit{return None}
    Some(text)
}
fn try_legacy_catalog(s:&mut V,dir:&Path)->bool{
    if !legacy_data_path(dir){return false}
    let old=dir.join("game-installations.json");
    let previous=bounded_legacy_file(&old,4_194_304)
        .and_then(|v|serde_json::from_str::<V>(v.trim_start_matches('\u{feff}')).ok())
        .filter(|v|v["version"]==1&&v["activeRoot"].is_string()&&v["installations"].is_array());
    let fallback=bounded_legacy_file(&dir.join("game-root.txt"),8192).unwrap_or_default();
    let fallback=fallback.trim_start_matches('\u{feff}').trim();
    if previous.is_none()&&fallback.is_empty(){return false}
    let before=s["roots"].clone();
    let had_catalog=previous.is_some();
    import_catalog(s,&previous.unwrap_or(V::Null),fallback);
    // A fallback from a malformed catalog must resolve to an existing valid root,
    // or the failed migration remains retryable.
    had_catalog || before!=s["roots"] || s["roots"].as_array().is_some_and(|v|v.iter().any(|x|x.as_str().is_some_and(|r|same_root(r,fallback))))
}
fn apply_staged_catalog(s:&mut V)->bool{
    let legacy=s["legacyCatalog10"].clone();
    if !legacy.is_object(){return false}
    import_catalog(s,&legacy,legacy["fallback"].as_str().unwrap_or(""));
    if let Some(m)=s.as_object_mut(){m.remove("legacyCatalog10");}
    s["imported41Roots09"]=json!(true);s["imported41Roots"]=json!(true);
    true
}
fn catalog_from_41(s:&mut V){
    if cfg!(test)||apply_staged_catalog(s)||s["imported41Roots09"]==true{return}
    let mut dirs=Vec::new();
    dirs.extend(super::profiles::installed_data());
    if let Some(roam)=std::env::var_os("APPDATA"){
        for n in ["lifeafter-graphics-launcher","明日之后画质启动器"]{dirs.push(Path::new(&roam).join(n));}
    }
    if let Some(local)=std::env::var_os("LOCALAPPDATA"){dirs.push(Path::new(&local).join("LifeAfterGraphicsLauncher"));}
    let new=folder().canonicalize().ok();
    let mut found=false;
    for dir in dirs{
        if new.as_ref().is_some_and(|n|dir.canonicalize().is_ok_and(|d|n.to_string_lossy().eq_ignore_ascii_case(&d.to_string_lossy()))){continue}
        found|=try_legacy_catalog(s,&dir);
    }
    if found{s["imported41Roots09"]=json!(true);s["imported41Roots"]=json!(true);}
}
#[test]
fn upgrade09_catalog_no_false_marker(){
    let dir=Path::new(crate::ROOT).join(format!("legacy-cat-{}",uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let mut s=json!({"roots":[]});
    assert!(!try_legacy_catalog(&mut s,&dir));
    fs::write(dir.join("game-installations.json"),b"invalid").unwrap();
    assert!(!try_legacy_catalog(&mut s,&dir));
    let v=json!({"version":1,"activeRoot":"","installations":[]});
    fs::write(dir.join("game-installations.json"),v.to_string()).unwrap();
    assert!(try_legacy_catalog(&mut s,&dir));
    assert_eq!(s["roots"],json!([]));
    assert_eq!(fs::read_to_string(dir.join("game-installations.json")).unwrap(),v.to_string());
}
pub fn inspect(root: &str) -> Option<V> {
    let p = Path::new(root);
    let cfg = p.join("Documents/configs");
    let la = p.join("lifeafter.exe").is_file();
    let mr = p.join("mingrizhihou.exe").is_file();
    if !(la || mr) || !cfg.join("pcconfig").is_file() || !cfg.join("qualityconfig").is_file() {
        return None;
    }
    let fever = mr
        && (!la
            || root.to_lowercase().ends_with("\\mrzh")
            || p.join("FeverGamesLauncher.exe").is_file());
    let version = fs::read_to_string(cfg.join("release_version_config"))
        .unwrap_or_default()
        .trim()
        .chars()
        .take(40)
        .collect::<String>();
    let version = if version.is_empty() { "未知".to_string() } else { version };
    Some(
        json!({"folderHint":if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("mrzh")){"文件夹 mrzh"}else if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("lifeafter")){"文件夹 LifeAfter"}else{"文件特征"},"hasFeverLauncher":p.join("FeverGamesLauncher.exe").is_file(),"standardAvailable":true,"root":root,"valid":true,"platformId":if fever{"fever"}else{"netease"},"platformLabel":if fever{"发烧平台包体"}else{"老PC包体"},"version":version,"performanceAvailable":p.join("Documents/bin/x64-3/lifeafter.exe").is_file(),"fpsAvailable":p.join("Documents/script.py314.lc.npk").is_file()||(fever&&p.join("script.py314.lc.npk").is_file())}),
    )
}
fn matches_snapshot(actual: &V, expected: &str, quality: bool) -> bool {
    let Ok(data) = serde_json::from_str::<V>(expected.trim_start_matches('\u{feff}')) else {
        return false;
    };
    data.as_object().is_some_and(|obj| {
        obj.iter().all(|(k, v)| {
            (quality && k == "frame")
                || actual.get(k).is_some_and(|a| {
                    a == v || (a.is_number() && v.is_number() && a.as_f64() == v.as_f64())
                })
        })
    })
}
fn summary(root: &str) -> Option<String> {
    let base = Path::new(root).join("Documents/configs");
    let pc = read(&base.join("pcconfig"))?;
    let q = read(&base.join("qualityconfig"))?;
    let x = pc["resolution"][0].as_u64()?;
    let y = pc["resolution"][1].as_u64()?;
    let f = q["frame"].as_u64()?;
    let name = match (x, y, f) {
        (2560, 1440, 4 | 10)
            if matches_snapshot(&q, include_str!("qualityconfig.json"), true)
                && read(&base.join("optconfig")).is_some_and(|opt| {
                    matches_snapshot(&opt, include_str!("optconfig-graphics.json"), false)
                }) =>
        {
            "超极致画质"
        }
        (2560, 1440, 4) => "2K 120",

        (1920, 1080, 4) => "1080p 120",
        (1920, 1080, 2) => "1080p 60",
        (1600, 900, 4) => "900p 120",
        (1600, 900, 2) => "900p 60",
        (1280, 720, 2) => "720p 60",
        (960, 540, 2) => "540p 60",
        (960, 540, 11) => "挂机画质",
        (960, 540, 0) => "540p 25",
        _ => "自定义",
    };
    let mut text = format!("当前档位：{name} / {x}x{y} / frame={f}");
    for key in ["render", "light", "shadow", "plant"] {
        if let Some(n) = q[key].as_number() {
            text.push_str(&format!(" / {key}={n}"))
        }
    }
    Some(text)
}
fn scan(depth: usize) -> (Vec<String>, Vec<String>) {
    let mut found = vec![];
    let mut drives = vec![];
    for c in 'C'..='Z' {
        let d = format!("{c}:\\");
        let wide: Vec<u16> = d.encode_utf16().chain([0]).collect();
        if unsafe { GetDriveTypeW(wide.as_ptr()) } != 3 {
            continue;
        }
        drives.push(d.clone());
        let mut queue = vec![PathBuf::from(&d)];
        let mut remaining = 12_000usize;
        for level in 0..depth {
            let mut next = vec![];
            for dir in queue {
                if remaining == 0 { break; }
                remaining -= 1;
                for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                    let Ok(m) = entry.metadata() else { continue };
                    if !m.is_dir() || m.file_attributes() & 1024 != 0 {
                        continue;
                    }
                    let n = entry.file_name().to_string_lossy().to_lowercase();
                    if matches!(n.as_str(), "lifeafter" | "mrzh") {
                        let root = entry.path().to_string_lossy().to_string();
                        if inspect(&root).is_some() {
                            found.push(root)
                        }
                    } else if level + 1 < depth
                        && !n.starts_with('$')
                        && !matches!(
                            n.as_str(),
                            "windows"
                                | "system volume information"
                                | "programdata"
                                | "recovery"
                                | "appdata"
                                | "node_modules"
                                | ".git"
                                | "windows.old"
                        )
                    {
                        next.push(entry.path())
                    }
                }
            }
            queue = next;
        }
    }
    (drives, found)
}
pub fn pick(owner: isize) -> Option<String> {
    unsafe {
        if CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) < 0 {
            return None;
        }
        let mut dest = [0u16; 260];
        let mut bi: BROWSEINFOW = std::mem::zeroed();
        bi.hwndOwner = owner as _;
        bi.ulFlags = 0x41;
        let title: Vec<_> = "选择明日之后游戏目录\0".encode_utf16().collect();
        bi.lpszTitle = title.as_ptr();
        let item = SHBrowseForFolderW(&bi);
        let result = if !item.is_null() && SHGetPathFromIDListW(item, dest.as_mut_ptr()) != 0 {
            Some(
                String::from_utf16_lossy(&dest)
                    .trim_end_matches('\0')
                    .to_string(),
            )
        } else {
            None
        };
        CoTaskMemFree(item.cast());
        CoUninitialize();
        result
    }
}
static SCAN: OnceLock<Mutex<Option<(Vec<String>, Vec<String>)>>> = OnceLock::new();
pub fn prefetch() {
    let _ = SCAN.get_or_init(|| Mutex::new(Some(scan(2))));
}
static SETTINGS: OnceLock<Mutex<V>> = OnceLock::new();
pub fn handle(op: &str, arg: &str) -> Result<V, String> {
    let _guard = super::profiles::ACTION.lock().map_err(|_| "操作锁异常")?;
    if super::profiles::planning() && matches!(op, "choose" | "switch" | "remove" | "scan") {
        return Err("多开期间无法切换包体".into());
    }
    let picked = if op == "choose" {
        let chosen = arg
            .trim()
            .trim_matches('"')
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\");
        if !Path::new(&chosen).is_absolute() {
            return Err("请选择完整的游戏目录".into());
        }
        chosen
    } else {
        String::new()
    };
    let mut lock = SETTINGS
        .get_or_init(|| Mutex::new(load("settings.json").unwrap_or(json!({"roots":[]}))))
        .lock()
        .map_err(|_| "设置读取失败")?;
    let mut s = lock.clone();
    if op=="init" { catalog_from_41(&mut s); }
    let mut dirs: Vec<String> = serde_json::from_value(s["roots"].clone()).unwrap_or_default();
    let mut meta=s["rootMetadata"].clone();
    if !meta.is_object(){ meta=json!({}); }
    let mut drives = vec![];
    let mut active = s["active"].as_str().unwrap_or("").to_string();
    let removed: Vec<String> = serde_json::from_value(s["removed"].clone()).unwrap_or_default();
    match op {
        "init" | "scan" => {
            let (d, list) = if op == "init" {
                SCAN.get_or_init(|| Mutex::new(Some(scan(2))))
                    .lock()
                    .map_err(|_| "扫描失败")?
                    .take()
                    .unwrap_or_default()
            } else {
                scan(3)
            };
            drives = d;
            for p in list {
                if !dirs.iter().any(|r| same_root(r, &p))
                    && (op == "scan" || !removed.iter().any(|r| same_root(r, &p)))
                {
                    dirs.push(p)
                }
            }
            if op == "scan" {
                s["removed"] = json!([])
            }
        }
        "choose" | "switch" => {
            // Selecting a root only updates launcher preferences. Write guards stay on each operation.
            active = if op == "choose" {
                picked
            } else if let Some(d) = dirs.iter().find(|d| same_root(d,arg)) {
                d.clone()
            } else {
                return Err("不是已登记目录".into());
            };
            if inspect(&active).is_none() {
                return Err("缺少游戏程序或画质配置文件".into());
            }
            if let Some(saved)=dirs.iter().find(|d|same_root(d,&active)){active=saved.clone()}
            else { dirs.push(active.clone()); }
            register(&mut meta,&active,op=="choose",true,now());
            s["removed"]=json!(removed.iter().filter(|r|!same_root(r,&active)).collect::<Vec<_>>());
        }
        "remove" => {
            if same_root(arg,&active) {
                return Err("无法移除当前目录".into());
            }
            if !dirs.iter().any(|r|same_root(r,arg)) {return Err("未登记该目录".into())}
            dirs.retain(|r| !same_root(r,arg));
            if let Some(m)=meta.as_object_mut(){m.remove(&root_key(arg));}
            let mut list = removed;
            list.push(arg.into());
            s["removed"] = json!(list)
        }
        "state" => (),
        "read" => {
            return summary(&active)
                .map(|text| json!({"ok":true,"text":text}))
                .ok_or("未选择有效目录或无法解析画质配置".into())
        }
        "performance" => {
            if arg=="true" && !inspect(&active).is_some_and(|v| v["performanceAvailable"]==true) {
                return Err("当前包体没有 x64-3 性能通道，请使用标准通道".into());
            }
            s["performance"] = json!(arg == "true");
        },
        _ => return Err("不支持的操作".into()),
    }
    let mut keys=std::collections::HashSet::new();
    dirs.retain(|d| keys.insert(root_key(d)));
    for d in &dirs {register(&mut meta,d,false,false,now());}
    s["rootMetadata"]=meta.clone();
    let mut items: Vec<_> = dirs
        .iter()
        .map(|d| inspect(d).unwrap_or(json!({"root":d,"valid":false,"platformLabel":"无效目录"})))
        .collect();
    if inspect(&active).is_none() {
        active = items
            .iter()
            .find(|i| i["valid"] == true)
            .and_then(|i| i["root"].as_str())
            .unwrap_or("")
            .into()
    }
    for i in &mut items {
        let path=i["root"].as_str().unwrap_or("").to_owned();
        let m=&meta[root_key(&path)];
        i["active"]=json!(same_root(&path,&active));
        i["sourceLabel"]=json!(if m["source"]=="manual" {"手动添加"}else{"自动发现"});
        for k in ["source","addedAt","lastUsedAt"] {i[k]=m[k].clone();}
    }
    items.sort_by(|a,b|b["active"].as_bool().cmp(&a["active"].as_bool())
        .then_with(||b["valid"].as_bool().cmp(&a["valid"].as_bool()))
        .then_with(||b["lastUsedAt"].as_u64().cmp(&a["lastUsedAt"].as_u64()))
        .then_with(||a["root"].as_str().cmp(&b["root"].as_str())));
    s["active"] = json!(active);
    s["roots"] = json!(dirs);
    if s != *lock {
        save("settings.json", &s)?;
        *lock = s.clone()
    }
    let info = inspect(&active);
    let installs = json!({"installations":items,"activeRoot":active,"scan":{"drives":drives,"completedAt":now()}});
    let text = summary(&active).unwrap_or_else(|| {
        if active.is_empty() {
            "未发现有效游戏目录".into()
        } else {
            "无法解析当前画质配置".into()
        }
    });
    if op != "state" {
        super::log(&format!(
            "business {op} valid={} configs={}",
            items.iter().filter(|i| i["valid"] == true).count(),
            text.starts_with("当前档位")
        ));
    }
    Ok(
        json!({"ok":true,"root":active,"installation":info,"launchMode":info,"summary":text,"performanceMode":s["performance"]!=false && info.as_ref().is_some_and(|i|i["performanceAvailable"]==true),"data":installs,"installations":installs}),
    )
}

#[cfg(test)]
mod migration08_catalog_tests {
    use super::*;
    #[test] fn case_trailing_slash_and_history() {
        assert!(same_root(r"E:\Games\MRZH\",r"e:/games/mrzh"));assert!(!same_root("",""));
        let mut m=json!({});register(&mut m,r"E:\Games\MRZH",false,false,10);
        register(&mut m,r"e:/games/mrzh/",true,true,20);register(&mut m,r"E:\Games\MRZH",false,false,30);
        let entry=&m[root_key(r"E:\Games\MRZH")];assert_eq!(m.as_object().unwrap().len(),1);assert_eq!(entry["source"],"manual");
        assert_eq!(entry["addedAt"],10);assert_eq!(entry["lastUsedAt"],20);
    }
}


#[cfg(test)]
mod migration08_import {
    use super::*;
    #[test] fn import_41_catalog_honors_current_and_removed() {
        let r=Path::new(crate::ROOT).join("catalog-import-test").join(uuid::Uuid::new_v4().to_string());
        let c=r.join("Documents/configs"); fs::create_dir_all(&c).unwrap();
        for x in [r.join("mingrizhihou.exe"),c.join("pcconfig"),c.join("qualityconfig")]{fs::write(x,b"{}").unwrap();}
        let path=r.to_str().unwrap(); let prior=json!({"activeRoot":path,"installations":[{"root":path,"source":"manual","addedAt":9,"lastUsedAt":42}]});
        let mut settings=json!({"roots":[]}); import_catalog(&mut settings,&prior,"");assert_eq!(settings["active"],path);
        assert_eq!(settings["rootMetadata"][root_key(path)]["lastUsedAt"],42);assert_eq!(settings["roots"].as_array().unwrap().len(),1);
        let mut removed=json!({"roots":[],"removed":[path]});import_catalog(&mut removed,&prior,"");assert_eq!(removed["roots"],json!([]));
        settings["active"]=json!("already-set");import_catalog(&mut settings,&prior,"");assert_eq!(settings["active"],"already-set");
    }
}

