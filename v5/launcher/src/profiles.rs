use crate::{
    business::{self, now},
    monitor,
};
use serde_json::{json, Value as V};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Seek, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
};
type R<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
mod backup4;
const NAMES: [&str; 3] = ["pcconfig", "qualityconfig", "optconfig"];
const MAX: u64 = 4 * 1024 * 1024;

fn parse(bytes: &[u8]) -> R<V> {
    let v: V = serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(bytes))?;
    if !v.is_object() {
        return Err("配置不是 JSON 对象".into());
    }
    Ok(v)
}
// Retain untouched fields verbatim, including nested key bindings and large numeric IDs.
fn merge(bytes: &[u8], mut changes: V) -> R<Vec<u8>> {
    let old = parse(bytes)?;
    let mut i = if bytes.starts_with(&[239, 187, 191]) {
        3
    } else {
        0
    };
    let mut out = Vec::new();
    let mut copied = 0;
    let skip = |i: &mut usize| {
        while bytes.get(*i).is_some_and(u8::is_ascii_whitespace) {
            *i += 1
        }
    };
    skip(&mut i);
    i += 1;
    let mut count = 0;
    loop {
        skip(&mut i);
        if bytes[i] == b'}' {
            break;
        }
        let mut keys = serde_json::Deserializer::from_slice(&bytes[i..]).into_iter::<String>();
        let k = keys.next().ok_or("配置字段无效")??;
        i += keys.byte_offset();
        skip(&mut i);
        i += 1;
        skip(&mut i);
        let mut vals = serde_json::Deserializer::from_slice(&bytes[i..]).into_iter::<V>();
        let _ = vals.next().ok_or("配置值缺失")??;
        let end = i + vals.byte_offset();
        if let Some(value) = changes.as_object_mut().unwrap().remove(&k) {
            out.extend_from_slice(&bytes[copied..i]);
            out.extend(serde_json::to_vec(&value)?);
            copied = end;
        }
        i = end;
        count += 1;
        skip(&mut i);
        if bytes[i] == b',' {
            i += 1
        }
    }
    if old.as_object().unwrap().len() != count {
        return Err("配置含重复字段，未写入".into());
    }
    out.extend_from_slice(&bytes[copied..i]);
    for (k, v) in changes.as_object().unwrap() {
        if count > 0 {
            out.push(b',')
        }
        count += 1;
        out.extend(serde_json::to_vec(k)?);
        out.push(b':');
        out.extend(serde_json::to_vec(v)?)
    }
    out.extend_from_slice(&bytes[i..]);
    parse(&out)?;
    Ok(out)
}
#[derive(Default, Clone, Copy)]
pub struct Native {
    enabled: bool,
    idle: bool,
    prototype: bool,
}
// Resolve 4.1 gameBackupPaths without running its migration, cleanup or writes.
pub fn native_dir(root: &Path) -> PathBuf {
    use sha2::{Digest, Sha256};
    let key = root.to_string_lossy().trim_end_matches('\\').to_lowercase();
    let id = Sha256::digest(key.as_bytes())
        .iter()
        .take(12)
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    business::folder().join("native").join(id)
}
pub fn installed_data() -> Option<PathBuf> {
    use windows_sys::{core::w, Win32::System::Registry::*};
    let mut buf = [0u16; 32768];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let rc = unsafe {
        RegGetValueW(HKEY_CURRENT_USER,w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\07122ce9-2e69-568a-b86c-28b264da7299"),w!("DisplayIcon"),RRF_RT_REG_SZ,std::ptr::null_mut(),buf.as_mut_ptr().cast(),&mut size)
    };
    if rc != 0 {
        return None;
    }
    let icon = String::from_utf16(&buf[..buf.iter().position(|&x| x == 0)?]).ok()?;
    let install = Path::new(icon.trim_end_matches(",0").trim_matches('"')).parent()?;
    Some(install.join("data"))
}
pub fn installed_native(root: &Path) -> Option<PathBuf> {
    use sha2::{Digest, Sha256};
    let install = installed_data()?;
    let key = root.to_str()?.trim_end_matches('\\').to_lowercase();
    let id = Sha256::digest(key.as_bytes())
        .iter()
        .take(12)
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let dir = install
        .join("game-backups")
        .join(id)
        .join("fps-backups/游戏内档位");
    dir.is_dir().then_some(dir)
}
fn status(root: &Path) -> R<V> {
    super::hub::fps::status(root)
}
fn native(v: &V) -> R<Native> {
    if v["ok"] != true || v["updatePending"] == true || v["legacyRepair"]==true {
        return Err("游戏更新待完成或状态未知，已停止".into());
    }
    match v["state"].as_str() {
        Some("official") => Ok(Native::default()),
        Some("native") => Ok(Native {
            enabled: true,
            idle: v["idleFrameAvailable"] == true,
            prototype: false,
        }),
        Some("prototype") => Ok(Native {
            prototype: true,
            ..Native::default()
        }),
        _ => Err("帧率模块状态无法识别，请先修复游戏文件后重试".into()),
    }
}
pub fn preset(p: &str, frame: u64, n: Native) -> R<(u32, u32, u64)> {
    let high = if (n.enabled && (7..=10).contains(&frame)) || (n.prototype && frame == 7) {
        frame
    } else {
        4
    };
    Ok(match p {
        "超极致画质" => (2560, 1440, if n.enabled { 10 } else { 4 }),
        "2K 120" => (2560, 1440, high),
        "1080p 120" => (1920, 1080, high),
        "1080p 60" => (1920, 1080, 2),
        "900p 120" => (1600, 900, high),
        "900p 60" => (1600, 900, 2),
        "720p 60" => (1280, 720, 2),
        "540p 60" => (960, 540, 2),
        "540p 25" => (960, 540, if n.idle { 11 } else { 0 }),
        "factory" => (2560, 1440, 4),
        _ => return Err("未知画质预设".into()),
    })
}
pub fn desired(before: &[Vec<u8>], p: &str, n: Native) -> R<Vec<Vec<u8>>> {
    let pc = parse(&before[0])?;
    let quality = parse(&before[1])?;
    let res = pc["resolution"].as_array().ok_or("没有有效分辨率")?;
    if res.len() != 2 || res.iter().any(|x| x.as_u64().unwrap_or(0) == 0) {
        return Err("分辨率结构异常".into());
    }
    let (w, h, f) = preset(p, quality["frame"].as_u64().ok_or("帧率字段无效")?, n)?;
    let mut out = before.to_vec();
    out[0] = merge(&before[0], json!({"resolution":[w,h]}))?;
    let mut q = json!({});
    if p == "超极致画质" || p == "540p 25" {
        let extreme = p == "超极致画质";
        let opt = before.get(2).ok_or("缺少 optconfig，写入已取消")?;
        let ov = parse(opt)?;
        if !ov["yingguang_sen"].is_number() || !ov["illum_auto_switch"].is_number() {
            return Err("荧光配置不完整，写入已取消".into());
        }
        let fields = parse(if extreme {
            include_bytes!("optconfig-graphics.json").as_slice()
        } else {
            include_bytes!("idle-opt.json").as_slice()
        })?;
        out[2] = merge(opt, fields)?;
        q = parse(if extreme {
            include_bytes!("qualityconfig.json").as_slice()
        } else {
            include_bytes!("idle.json").as_slice()
        })?;
    }
    q["frame"] = json!(f);
    out[1] = merge(&before[1], q)?;
    Ok(out)
}
fn plain(path: &Path) -> R<()> {
    if fs::symlink_metadata(path)?.file_attributes() & 0x400 != 0 {
        return Err(format!("不写入重解析点 {}", path.display()).into());
    }
    Ok(())
}
fn write_new(p: &Path, b: &[u8]) -> R<()> {
    let mut f = OpenOptions::new().write(true).create_new(true).open(p)?;
    f.write_all(b)?;
    f.sync_all()?;
    if fs::read(p)? != b {
        return Err("备份回读失败".into());
    }
    Ok(())
}
fn read_file(f: &mut File) -> R<Vec<u8>> {
    if f.metadata()?.len() > MAX {
        return Err("配置过大".into());
    }
    f.rewind()?;
    let mut b = vec![];
    f.read_to_end(&mut b)?;
    Ok(b)
}
fn replace(f: &mut File, b: &[u8]) -> R<()> {
    f.rewind()?;
    f.write_all(b)?;
    f.set_len(b.len() as u64)?;
    f.sync_all()?;
    if read_file(f)? != b {
        return Err("配置回读不一致".into());
    }
    Ok(())
}
fn files(base: &Path, count: usize) -> R<Vec<File>> {
    NAMES[..count]
        .iter()
        .map(|name| {
            let path = base.join(name);
            plain(&path)?;
            let f = OpenOptions::new()
                .read(true)
                .write(true)
                .share_mode(0)
                .open(&path)
                .map_err(|e| format!("无法独占打开 {name}，请检查占用和权限。{e}"))?;
            Ok(f)
        })
        .collect()
}
fn snapshot(open: &mut [File]) -> R<Vec<Vec<u8>>> {
    open.iter_mut().map(read_file).collect()
}
fn backup_dir(root: &Path) -> R<PathBuf> {
    let key = root.canonicalize()?.to_string_lossy().to_lowercase();
    let id = key.bytes().fold(14695981039346656037u64, |h, b| {
        (h ^ b as u64).wrapping_mul(1099511628211)
    });
    let dir = business::folder()
        .join("profiles")
        .join(format!("{id:016x}"));
    fs::create_dir_all(&dir)?;
    plain(&dir)?;
    let meta = dir.join("installation.txt");
    if !meta.exists() {
        write_new(&meta, key.as_bytes())?
    }
    if fs::read(&meta)? != key.as_bytes() {
        return Err("备份归属不匹配".into());
    }
    Ok(dir)
}
fn backup_data(root: &Path, dir: &Path, which: &str) -> R<Vec<Vec<u8>>> {
    plain(dir)?;
    let mut output = vec![];
    for name in NAMES {
        let path = dir.join(format!("{name}.{which}"));
        if !path.exists() && name == "optconfig" {
            break;
        }
        plain(&path)?;
        let b = fs::read(&path)?;
        parse(&b)?;
        output.push(b)
    }
    let manifest = parse(&fs::read(dir.join("transaction.json"))?)?;
    if manifest["root"] != json!(root) || manifest["count"] != output.len() {
        return Err("备份文件不完整".into());
    }
    Ok(output)
}
fn list(dir: &Path, suffix: &str) -> R<Vec<PathBuf>> {
    let mut v = vec![];
    for entry in fs::read_dir(dir)? {
        let p = entry?.path();
        if p.extension().is_some_and(|e| e == suffix) {
            plain(&p)?;
            v.push(p)
        }
    }
    v.sort();
    Ok(v)
}
fn rollback(base: &Path, j: &Path) -> R<()> {
    let root = base.parent().and_then(Path::parent).ok_or("无效目录")?;
    let before = backup_data(root, j, "bak")?;
    let target = backup_data(root, j, "new")?;
    let mut f = files(base, before.len())?;
    let cur = snapshot(&mut f)?;
    for i in 0..f.len() {
        if cur[i] != before[i] && cur[i] != target[i] {
            return Err(
                format!("上次操作中断且配置已被外部修改，保留恢复点 {}", j.display()).into(),
            );
        }
    }
    for (file, bytes) in f.iter_mut().zip(&before) {
        replace(file, bytes)?
    }
    fs::rename(j, j.with_extension("rolledback"))?;
    Ok(())
}
fn executable(root: &Path, fever: bool, perf: bool) -> R<PathBuf> {
    let path = root.join(if perf {
        "Documents/bin/x64-3/lifeafter.exe"
    } else if fever {
        "mingrizhihou.exe"
    } else {
        "lifeafter.exe"
    });
    if !path.is_file() || !path.canonicalize()?.starts_with(root.canonicalize()?) {
        return Err("未找到所选启动通道，请检查游戏目录或关闭性能优先".into());
    }
    plain(&path)?;
    Ok(path)
}
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Mutex,
};
pub static ACTION: Mutex<()> = Mutex::new(());
static PLAN: AtomicBool = AtomicBool::new(false);
pub fn planning() -> bool {
    PLAN.load(Ordering::SeqCst)
}
pub fn busy() -> bool {
    planning() || ACTION.try_lock().is_err()
}

pub fn plan(active: bool) {
    PLAN.store(active, Ordering::SeqCst)
}

fn optional_missing(root:&Path)->R<bool>{
    let docs=root.join("Documents");
    let file="script.py314.lc.npk";
    for p in [root.join(file),docs.join(file),docs.join("update.ini.tmp"),root.join("update.ini.tmp"),native_dir(root)] {
        match fs::symlink_metadata(&p){
            Ok(_)=>return Ok(false),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>{},Err(e)=>return Err(e.into())
        }
    }
    Ok(installed_native(root).is_none())
}
fn execute(
    root: &Path,
    dir: &Path,
    req: &V,
    exe: Option<PathBuf>,
    probe: impl FnOnce() -> R<Native>,
) -> R<V> {
    let op = req["op"].as_str().ok_or("操作缺失")?;
    let p = req["preset"].as_str().unwrap_or("");
    let base = root.join("Documents/configs");
    plain(root)?;
    plain(&root.join("Documents"))?;
    plain(&base)?;
    let _lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .share_mode(0)
        .open(dir.join("write.lock"))?;
    for j in list(dir, "pending")? {
        rollback(&base, &j)?
    }
    if op == "clean" {return backup4::clean(root,dir)}
    if op == "archive" {
        let done = list(dir, "done")?;
        let mut count = 0;
        for j in done.iter().skip(1).take(done.len().saturating_sub(4)) {
            fs::rename(j, j.with_extension("archive"))?;
            count += 1
        }
        return Ok(
            json!({"ok":true,"text":format!("已归档 {count} 份备份，保留首次与最近三份。")}),
        );
    }
    let restore = if op == "restore" {
        Some(if let Some(last)=list(dir,"done")?.pop(){ backup_data(root,&last,"bak")? }
        else { backup4::restore(root,if cfg!(test){None}else{installed_data()})? })
    } else {
        None
    };
    let count = restore.as_ref().map(Vec::len).unwrap_or(
        if op == "scale" || matches!(p, "超极致画质" | "540p 25") {
            3
        } else {
            2
        },
    );
    let extra = p.ends_with("120")
        && matches!(
            parse(&fs::read(base.join("qualityconfig"))?)?["frame"].as_u64(),
            Some(7..=10)
        );
    let saved_frame = restore
        .as_ref()
        .and_then(|saved| parse(&saved[1]).ok())
        .and_then(|q| q["frame"].as_u64())
        .unwrap_or(0);
    let needs_probe = saved_frame >= 7 || (op == "apply" && (exe.is_some() || count == 3 || extra));
    let mut absent=false;
    let n = if needs_probe {
        match probe(){
            Ok(n)=>n,
            Err(e) if op=="apply" && exe.is_some() && !extra && saved_frame<7 && optional_missing(root)?=>{
                absent=true;
                crate::log(&format!("未发现可选帧率文件，仅使用官方档位。{e}"));Native::default()
            }
            Err(e)=>return Err(e),
        }
    } else {
        Native::default()
    };
    if saved_frame >= 7
        && !((n.enabled && (7..=10).contains(&saved_frame))
            || (n.prototype && saved_frame == 7)
            || (n.idle && saved_frame == 11))
    {
        return Err("原备份含当前游戏不支持的帧率档位，未恢复".into());
    }
    let mut handles = files(&base, count)?;
    let before = snapshot(&mut handles)?;
    for b in &before {
        parse(b)?;
    }
    if absent && (!optional_missing(root)? || !parse(&before[1])?["frame"].as_u64().is_some_and(|v|v<7)){
        return Err("存在非官方帧率配置或更新，已停止启动，请先恢复".into())
    }
    if !needs_probe
        && p.ends_with("120")
        && matches!(parse(&before[1])?["frame"].as_u64(), Some(7..=10))
    {
        return Err("配置发生变化，请重试".into());
    }
    let target = match op {
        "apply" if p != "factory" => desired(&before, p, n)?,
        "factory" => desired(&before, "factory", n)?,
        "restore" => restore.unwrap(),
        "repair-frame" => {
            let mut out = before.clone();
            let n = parse(&before[1])?["frame"].as_u64().ok_or("帧率配置无效")?;
            if n < 7 {
                return Ok(json!({"text":"当前帧率档位正常"}));
            }
            if n > 11 {
                return Err("帧率字段未知".into());
            }
            out[1] = merge(&before[1], json!({"frame":4}))?;
            out
        }
        "scale" => {
            let value = req["value"].as_f64().ok_or("跳字倍率无效")?;
            if !(0.1..=8.).contains(&value) || (value * 10.).fract().abs() > 0.00001 {
                return Err("请输入 0.1 至 8.0 之间的一位小数".into());
            }
            let mut out = before.clone();
            out[2] = merge(&before[2], json!({"tiaozi_size":value}))?;
            out
        }
        _ => return Err("无效操作".into()),
    };
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_nanos();
    let stage = dir.join(format!("{id:020}-{}.stage", std::process::id()));
    fs::create_dir(&stage)?;
    for i in 0..count {
        write_new(&stage.join(format!("{}.bak", NAMES[i])), &before[i])?;
        write_new(&stage.join(format!("{}.new", NAMES[i])), &target[i])?;
    }
    write_new(
        &stage.join("transaction.json"),
        json!({"count":count,"root":root,"op":op,"preset":p,"time":now()})
            .to_string()
            .as_bytes(),
    )?;
    let j = stage.with_extension("pending");
    let done = stage.with_extension("done");
    fs::rename(stage, &j)?;
    let result = (|| -> R<()> {
        for i in 0..count {
            if before[i] != target[i] {
                replace(&mut handles[i], &target[i])?
            }
        }
        fs::rename(&j, &done)?;
        Ok(())
    })();
    if let Err(e) = result {
        let mut good = true;
        for i in 0..count {
            if before[i] != target[i] && replace(&mut handles[i], &before[i]).is_err() {
                good = false
            }
        }
        if good {
            fs::rename(&j, j.with_extension("rolledback"))?;
            return Err(format!("写入失败，已回滚。{e}").into());
        }
        return Err(format!("回滚未完成，保留备份 {}。{e}", j.display()).into());
    }
    drop(handles);
    let mut message = format!("配置已回读确认。备份 {}", done.display());
    if p == "540p 25" {
        message.push_str(if n.idle {
            "。已应用游戏内 5 FPS"
        } else {
            "。已应用 25 FPS"
        })
    }
    if p == "超极致画质" && !n.enabled {
        message.push_str("。帧率已回退至 120 FPS")
    }
    let mut pid = None;
    if let Some(path) = exe {
        match crate::game_command(&path).current_dir(root).spawn() {
            Ok(c) => {
                pid = Some(c.id());
                let reply=monitor::queue_launched(&c,root,&path,p,req["role"]=="main");
                if req["waitClient"]==true {
                    let (actual,birth)=reply.ok_or("已发送启动请求，但入口身份无法验证。请先核对窗口。")?
                        .recv_timeout(std::time::Duration::from_secs(123)).map_err(|_|"已发送启动请求，未能确认窗口。保留当前配置，请先检查实例列表。")??;
                    pid=Some(actual);
                    message.push_str(&format!("。已核对客户端 PID {actual}、创建时间 {birth} 和调度"));
                }else{message.push_str(&format!("。已派发 {}，入口 PID {}，客户端待确认", path.display(), c.id()))}
            }
            Err(e) => {
                if let Err(recovery) = rollback(&base, &done) {
                    return Err(format!(
                        "启动失败 {e}。请检查恢复点 {}。{recovery}",
                        done.display()
                    )
                    .into());
                }
                return Err(format!("启动失败，已恢复原配置。{e}").into());
            }
        }
    }
    Ok(json!({"ok":true,"pid":pid,"text":message}))
}
pub fn dispatch(req: &V) -> R<V> {
    // Reject unsupported operations before inspecting a game, creating backup
    // directories, or running any recovery. Only the current profile API is exposed.
    let op = req["op"].as_str().ok_or("缺少操作")?;
    if !matches!(op, "status" | "log" | "folder" | "apply" | "restore" | "factory" | "archive" | "clean" | "scale") {
        return Err("无效操作".into());
    }
    if op != "status" && super::hub::test() {
        return Err("测试模式只读".into());
    }
    let _guard = ACTION.try_lock().map_err(|_| "操作进行中")?;
    if req["op"]=="log" {
        Command::new("notepad.exe").arg(super::runtime_dir().join(format!("{}.log",std::process::id()))).spawn()?;
        return Ok(json!({"ok":true,"text":"已打开运行日志"}));
    }
    let s = business::load("settings.json").ok_or("请先选游戏目录")?;
    let active = s["active"].as_str().ok_or("请先选择包体")?;
    if req["root"] != active {
        return Err("游戏目录有变化，请重新选择".into());
    }
    let info = business::inspect(active).ok_or("当前包体不可用")?;
    let root = Path::new(active);
    if !root.is_absolute() {
        return Err("无效路径".into());
    }
    if op == "status" {
        return Ok(json!({"ok":true,"data":status(root)?}));
    }
    let dir = backup_dir(root)?;
    if op == "folder" {
        Command::new("explorer.exe").arg(dir).spawn()?;
        return Ok(json!({"ok":true,"text":"已打开"}));
    }
    if matches!(op,"apply"|"scale") {
        crate::maintenance::check("graphics",root)?;
        super::hub::online::require_current()?
    }
    let exe = if op == "apply" && req["launch"] == true {
        Some(executable(
            root,
            info["platformId"] == "fever",
            req["perf"] == true,
        )?)
    } else {
        None
    };
    let mut detected = None;
    let mut result = execute(root, &dir, req, exe, || {
        let v = status(root)?;
        let n = native(&v)?;
        detected = Some(v);
        Ok(n)
    });
    if let (Ok(v), Some(info)) = (&mut result, detected) {
        v["fps"] = info
    }
    result
}
#[cfg(test)]
mod tests;
#[cfg(test)]
use std::time::{Duration, Instant};

pub fn repair_frame(root: &Path) -> R<String> {
    let dir = backup_dir(root)?;
    let r = execute(root, &dir, &json!({"op":"repair-frame"}), None, || {
        Ok(Native::default())
    })?;
    Ok(if r["ok"] == true {
        "已备份配置并恢复官方帧率档位"
    } else {
        "当前帧率档位正常"
    }
    .into())
}


