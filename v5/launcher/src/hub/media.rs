use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        process::CommandExt,
    },
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
};
use uuid::Uuid;
mod bridge;
mod patch;
mod legacy;
const CAP: [&str; 3] = [
    "Documents/capture_ovr1.jpg",
    "capture_ovr1.jpg",
    "Documents/g66discrete/capture_ovr1.jpg",
];
const MAX: u64 = 512 * 1024 * 1024;
static CANCEL: AtomicBool = AtomicBool::new(false);
static PICK: Mutex<Option<(String, PathBuf, V, std::time::Instant)>> = Mutex::new(None);
fn dir() -> PathBuf {
    biz::folder().join("media")
}
fn records(root: &Path) -> PathBuf {
    profiles::native_dir(root).join("media")
}
fn codec() -> PathBuf {
    if cfg!(test) {
        Path::new(crate::ROOT).join("ffmpeg.exe")
    } else {
        crate::logical_exe()
            .unwrap()
            .with_file_name("media-tools")
            .join("ffmpeg.exe")
    }
}
fn token(v: &V) -> R<String> {
    Ok(Uuid::parse_str(v.as_str().ok_or("素材编号缺失")?)?.to_string())
}
fn kind(v: &V) -> R<&str> {
    match v["kind"].as_str() {
        Some(s @ ("avatar" | "photo" | "camp" | "video")) => Ok(s),
        _ => Err("素材类型错误".into()),
    }
}
fn source(id: &str, k: &str) -> PathBuf {
    dir().join(format!(
        "{id}-{k}.{}",
        if k == "video" { "mp4" } else { "jpg" }
    ))
}
fn bytes(v: &V) -> R<Vec<u8>> {
    let s = v.as_str().ok_or("缺少文件内容")?;
    if s.len() > 24000000 {
        return Err("文件过大".into());
    }
    Ok(STANDARD.decode(s)?)
}
fn valid(data: &[u8], video: bool) -> bool {
    if video {
        data.get(4..8) == Some(b"ftyp")
    } else {
        data.starts_with(&[255, 216]) && data.ends_with(&[255, 217])
    }
}
fn create(p: &Path, b: &[u8]) -> R<()> {
    let mut f = File::create_new(p)?;
    f.write_all(b)?;
    f.sync_all()?;
    Ok(())
}
fn asset(op: &str, v: &V) -> R {
    fs::create_dir_all(dir())?;
    let id = Uuid::new_v4().to_string();
    if op == "image" {
        let k = kind(v)?;
        let b = bytes(&v["bytes"])?;
        if k == "video" || !valid(&b, false) {
            return Err("需要 JPEG 图片".into());
        }
        create(&source(&id, k), &b)?;
        return Ok(ok(json!({"id":id})));
    }
    if op == "upload" && v["token"].is_null() {
        if !matches!(v["ext"].as_str(), Some("mp4" | "m4v" | "mov")) {
            return Err("请选择 MP4、MOV 或 M4V".into());
        }
        create(&dir().join(&id), &[])?;
        return Ok(ok(json!(id)));
    }
    let input = dir().join(token(&v["token"])?);
    if op == "upload" {
        let b = bytes(&v["chunk"])?;
        let mut f = OpenOptions::new().append(true).share_mode(0).open(input)?;
        if b.len() > 1048576 || f.metadata()?.len() + b.len() as u64 > MAX {
            return Err("视频过大".into());
        }
        f.write_all(&b)?;
        return Ok(ok(V::Null));
    }
    let opts = &v["options"];
    let probe = opts["probe"] == true;
    let output = source(&id, "video");
    if opts["original"] == true && !probe {
        let mut buf = [0; 12];
        File::open(&input)?.read_exact(&mut buf)?;
        if !valid(&buf, true) || &buf[8..] == b"qt  " {
            return Err("仅允许 MP4 原片".into());
        }
        fs::copy(&input, &output)?;
    } else {
        let mut cmd = Command::new(codec());
        cmd.creation_flags(0x08000000)
            .args([
                "-nostdin",
                "-hide_banner",
                "-protocol_whitelist",
                "file",
                "-f",
                "mov",
                "-ss",
                &opts["start"]
                    .as_f64()
                    .unwrap_or(0.)
                    .clamp(0., 86400.)
                    .to_string(),
                "-i",
            ])
            .arg(&input)
            .args([
                "-map",
                "0:V:0",
                "-map_metadata",
                "-1",
                "-map_chapters",
                "-1",
            ]);
        if probe {
            cmd.args([
                "-frames:v",
                "1",
                "-vf",
                "scale=832:468:force_original_aspect_ratio=decrease,pad=832:468:(ow-iw)/2:(oh-ih)/2,setsar=1",
                "-f",
                "image2pipe",
                "-c:v",
                "mjpeg",
                "pipe:1",
            ]);
        } else {
            cmd.args(["-t",&opts["duration"].as_f64().unwrap_or(15.).clamp(0.1,300.).to_string(),"-map","0:a:0?","-vf","scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2,setsar=1","-c:v","libx264","-pix_fmt","yuv420p","-preset","veryfast","-c:a","aac","-movflags","+faststart","-fs","536870912"]).arg(&output);
        }
        let r = cmd.output()?;
        if !r.status.success() {
            return Err("无法解码视频，请检查格式或转码器".into());
        }
        if probe {
            let text = String::from_utf8_lossy(&r.stderr);
            let m = regex::Regex::new(r"Duration: (\d+):(\d+):([\d.]+)")?
                .captures(&text)
                .ok_or("视频时长无效")?;
            let duration =
                m[1].parse::<f64>()? * 3600. + m[2].parse::<f64>()? * 60. + m[3].parse::<f64>()?;
            let dimensions = regex::Regex::new(r"Video:.*?(\d{2,5}x\d{2,5})")?
                .captures(&text)
                .map(|a| a[1].to_owned());
            return Ok(ok(
                json!({"duration":duration,"dimensions":dimensions,"image":STANDARD.encode(r.stdout)}),
            ));
        }
    }
    if !(64..=MAX).contains(&output.metadata()?.len()) {
        return Err("视频大小无效".into());
    }
    Ok(ok(json!({"id":id})))
}
fn folder(k: &str) -> &'static str {
    if k == "video" {
        "Documents/Record/Record"
    } else {
        "Documents/g66discrete"
    }
}
fn safe(root: &Path, k: &str, s: &str) -> R<PathBuf> {
    let legal = match k {
        "avatar" => {
            regex::Regex::new(r"(?i)^Documents/g66discrete/(g66discrete_)?mrzh_[a-z0-9._-]+\.jpg$")?
                .is_match(s)
        }
        "video" => {
            regex::Regex::new(r"(?i)^Documents/Record/Record/[a-z0-9._-]+\.mp4$")?.is_match(s)
        }
        "photo" | "camp" => CAP.contains(&s),
        _ => false,
    };
    if !legal {
        return Err("目标不属于指定游戏的媒体目录".into());
    }
    let p = root.join(s);
    for parent in p.ancestors() {
        match parent.symlink_metadata() {
            Ok(m) if m.file_attributes() & 1024 != 0 => return Err("媒体路径存在重解析点".into()),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => (),
        }
        if parent == root {
            break;
        }
    }
    if p.is_file() && p.metadata()?.len() > MAX {
        return Err("目标过大".into());
    }
    Ok(p)
}
// A camera wait installs the script before the game creates its first file.
// Until commit transfers ownership to a media record the pending marker owns rollback.
fn camera_marker(root: &Path) -> PathBuf {
    profiles::native_dir(root).join("camera-pending.json")
}
fn resume_camera(root: &Path) -> R<()> {
    let marker = camera_marker(root);
    if !marker.exists() {
        return Ok(());
    }
    let info: V = serde_json::from_slice(&fs::read(&marker)?)?;
    if info["root"] != json!(root) {
        return Err("头像脚本恢复记录不匹配".into());
    }
    if !rows(root)?
        .iter()
        .any(|r| r["kind"] == "avatar" && r["patch"] == true)
    {
        match patch::state(root, "avatar").as_str() {
            "patched" => {
                patch::set(root, "avatar", false)?;
            }
            "original" => (),
            _ => return Err("头像脚本状态异常，已保留恢复点".into()),
        }
    }
    fs::rename(
        marker,
        profiles::native_dir(root).join(format!("camera-{}.done", Uuid::new_v4())),
    )?;
    Ok(())
}
fn identity(p: &Path) -> R<V> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    };
    let f = File::open(p)?;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(json!([
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.nFileSizeHigh,
        info.nFileSizeLow,
        info.ftLastWriteTime.dwHighDateTime,
        info.ftLastWriteTime.dwLowDateTime
    ]))
}
fn select_avatar(root: &Path, file: &str, prior: &[String], source: &Path) -> R<Vec<String>> {
    let mut list = vec![file.to_owned()];
    let Some((dir, name)) = file.rsplit_once('/') else {
        return Err("头像路径无效".into());
    };
    let pair = format!("{dir}/g66discrete_{name}");
    if prior.iter().any(|s| s.eq_ignore_ascii_case(&pair)) {
        return Ok(list);
    }
    let companion = safe(root, "avatar", &pair)?;
    if companion.try_exists()? {
        let current = safe(root, "avatar", file)?;
        if companion
            .metadata()?
            .last_write_time()
            .abs_diff(current.metadata()?.last_write_time())
            < 30_000_000
            && !same(&companion, source)?
        {
            validate(&companion, "avatar")?;
            list.push(pair)
        }
    }
    Ok(list)
}
fn choose(root: &Path, k: &str, fresh: bool) -> R<(String, V, Vec<String>)> {
    let d = root.join(folder(k));
    if fresh && !d.is_dir() {
        return Err("请先进入游戏生成一次照片或录像，再开始等待".into());
    }
    if !fresh {
        use windows_sys::Win32::UI::Controls::Dialogs::*;
        let mut buf = [0u16; 32768];
        let mut dlg: OPENFILENAMEW = unsafe { std::mem::zeroed() };
        let initial: Vec<_> = d
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain([0])
            .collect();
        dlg.lStructSize = std::mem::size_of_val(&dlg) as u32;
        dlg.lpstrInitialDir = initial.as_ptr();
        dlg.lpstrFile = buf.as_mut_ptr();
        dlg.nMaxFile = buf.len() as u32;
        dlg.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER;
        if unsafe { GetOpenFileNameW(&mut dlg) } == 0 {
            return Err("已取消".into());
        }
        let p = PathBuf::from(String::from_utf16(
            &buf[..buf.iter().position(|x| *x == 0).unwrap()],
        )?);
        let file = p.strip_prefix(root)?.to_string_lossy().replace('\\', "/");
        let stamp = identity(&safe(root, k, &file)?)?;
        return Ok((file, stamp, vec![]));
    }
    let list = || -> R<Vec<String>> {
        Ok(fs::read_dir(&d)?
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().into_string().ok()?;

                let s = format!("{}/{n}", folder(k));
                safe(root, k, &s).ok().filter(|p| p.is_file()).map(|_| s)
            })
            .collect())
    };
    let old = list()?;
    CANCEL.store(false, Ordering::SeqCst);
    if k == "avatar" {
        emit("media", &json!("camera"));
    }
    let mut last = None;
    let mut count = 0;
    for _ in 0..if cfg!(test) {
        16
    } else if k == "avatar" {
        1800
    } else {
        600
    } {
        crate::maintenance::check(k,root)?;
        if CANCEL.load(Ordering::SeqCst) {
            return Err("已取消等待".into());
        }
        thread::sleep(Duration::from_millis(500));
        let mut new = list()?;
        new.retain(|s| {
            !old.iter().any(|p| p.eq_ignore_ascii_case(s))
                && s.rsplit_once('/')
                    .is_some_and(|(_, name)| name.to_ascii_lowercase().starts_with("mrzh_"))
        });
        if new.len() > 1 {
            return Err("检测到多个新文件，请手动选择".into());
        }
        if let Some(s) = new.first() {
            let m = root.join(s).metadata()?;
            let stamp = (s.clone(), identity(&root.join(s))?);
            if last.as_ref() == Some(&stamp) && m.len() > 0 {
                count += 1;
                if count >= if k == "video" { 6 } else { 2 } {
                    return Ok((s.to_owned(), stamp.1, old));
                }
            } else {
                count = 0;
                last = Some(stamp)
            }
        }
    }
    Err("等待新文件超时".into())
}
fn rows(root: &Path) -> R<Vec<V>> {
    let mut out = vec![];
    let base = records(root);
    if base.exists() {
        for e in fs::read_dir(base)? {
            let d = e?.path();
            if d.join("done").exists() || !d.join("record.json").exists() {
                continue;
            }
            let v: V = serde_json::from_slice(&fs::read(d.join("record.json"))?)?;
            if token(&v["id"])? != d.file_name().unwrap().to_string_lossy()
                || v["game"] != json!(root)
            {
                return Err("媒体记录目录不一致".into());
            }
            out.push(v)
        }
    }
    Ok(out)
}
fn same(a: &Path, b: &Path) -> R<bool> {
    let mut x = File::open(a)?;
    let mut y = File::open(b)?;
    let mut left = x.metadata()?.len();
    if y.metadata()?.len() != left || left > MAX {
        return Ok(false);
    }
    let (mut p, mut q) = (vec![0; 131072], vec![0; 131072]);
    while left > 0 {
        let n = left.min(p.len() as u64) as usize;
        x.read_exact(&mut p[..n])?;
        y.read_exact(&mut q[..n])?;
        if p[..n] != q[..n] {
            return Ok(false);
        }
        left -= n as u64
    }
    Ok(x.metadata()?.len() == y.metadata()?.len())
}
fn copy_verified(a: &Path, b: &Path) -> R<()> {
    let mut input = OpenOptions::new().read(true).share_mode(1).open(a)?;
    let mut output = File::create_new(b)?;
    if input.metadata()?.len() > MAX {
        return Err("媒体文件过大".into());
    }
    std::io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    drop(output);
    if !same(a, b)? {
        return Err("备份回读失败".into());
    }
    Ok(())
}
fn validate(p: &Path, k: &str) -> R<()> {
    let mut f = File::open(p)?;
    let n = f.metadata()?.len();
    if n > MAX || n < 4 {
        return Err("文件长度不符".into());
    }
    if k == "video" {
        let mut buf = [0; 12];
        f.read_exact(&mut buf)?;
        if !valid(&buf, true) {
            return Err("需要 MP4 文件".into());
        }
    } else {
        use std::io::{Seek, SeekFrom};
        let mut b = [0; 4];
        f.read_exact(&mut b[..2])?;
        f.seek(SeekFrom::End(-2))?;
        f.read_exact(&mut b[2..])?;
        if !valid(&b, false) {
            return Err("需要 JPEG 图片".into());
        }
    }
    Ok(())
}
// Operate on the opened local inode, never follow a link to relax permissions.
fn attr_handle(p:&Path)->R<File>{
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle,BY_HANDLE_FILE_INFORMATION};
    let f=OpenOptions::new().access_mode(0x80|0x100).share_mode(7).custom_flags(0x00200000).open(p)?;
    let mut info:BY_HANDLE_FILE_INFORMATION=unsafe{std::mem::zeroed()};
    if unsafe{GetFileInformationByHandle(f.as_raw_handle(),&mut info)}==0{return Err(std::io::Error::last_os_error().into());}
    if info.nNumberOfLinks!=1 || info.dwFileAttributes&(0x400|0x10)!=0{return Err("不支持更改链接或目录的只读属性".into());}
    Ok(f)
}
fn set_ro(f:&File,ro:bool)->R<()>{
    let mut perms=f.metadata()?.permissions();if perms.readonly()!=ro{perms.set_readonly(ro);f.set_permissions(perms)?;}Ok(())
}
fn replace(p:&Path,src:&Path,restore_ro:bool)->R<()>{
    let temp=p.with_file_name(format!(".{}.tmp",Uuid::new_v4()));
    copy_verified(src,&temp)?;
    let result=(||->R<()>{
        if restore_ro{set_ro(&attr_handle(&temp)?,true)?;}
        let was_ro=match p.symlink_metadata(){Ok(m)=>m.permissions().readonly(),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>false,Err(e)=>return Err(e.into())};
        let old=if was_ro{let f=attr_handle(p)?;set_ro(&f,false)?;Some(f)}else{None};
        if let Err(e)=fs::rename(&temp,p){if let Some(f)=old{set_ro(&f,true)?;}return Err(e.into());}
        if !same(p,src)?{return Err("媒体写入校验失败".into());}Ok(())
    })();
    if result.is_err()&&temp.exists(){if let Ok(f)=attr_handle(&temp){let _=set_ro(&f,false);}let _=fs::remove_file(&temp);}
    result
}
pub(crate) fn export_copy(game:&Path,vault:&Path,file:&Path,output:&Path,k:&str)->R<()> {
    let suffix=if k=="video"{"mp4"}else{"jpg"};
    if !output.is_absolute() || !output.extension().is_some_and(|v|v.eq_ignore_ascii_case(suffix)) {
        return Err("请选择正确扩展名的绝对导出路径".into());
    }
    let leaf=output.file_name().and_then(|s|s.to_str()).ok_or("导出文件名无效")?;
    if leaf.contains(':') || leaf.trim_end_matches([' ','.'])!=leaf {return Err("导出文件名无效".into());}
    let parent=output.parent().ok_or("导出目录无效")?.canonicalize()?;
    for r in [game,vault]{
        let protected=r.canonicalize()?;
        let low=PathBuf::from(parent.to_string_lossy().to_lowercase());
        if low.starts_with(PathBuf::from(protected.to_string_lossy().to_lowercase())) {return Err("请另存到游戏和启动器数据目录之外".into());}
    }
    let current=parent.join(leaf);
    if fs::symlink_metadata(&current).is_ok(){return Err("请为导出副本选择新文件名".into());}
    validate(file,k)?;
    copy_verified(file,&current)
}
#[cfg(test)]
#[test]
fn media_save_as_guards()->R<()> {
    let temp=Path::new(crate::ROOT).join(format!("saveas-{}",Uuid::new_v4()));
    let game=temp.join("game");let vault=temp.join("vault");fs::create_dir_all(&game)?;fs::create_dir_all(&vault)?;
    let src=vault.join("source.jpg");let out=temp.join("selected.jpg");fs::write(&src,[255,216,1,255,217])?;
    export_copy(&game,&vault,&src,&out,"photo")?;assert!(same(&out,&src)?);
    assert!(export_copy(&game,&vault,&src,&out,"photo").is_err());
    for bad in [game.join("x.jpg"),vault.join("x.jpg"),temp.join("x.mp4"),PathBuf::from("relative.jpg")] {
        assert!(export_copy(&game,&vault,&src,&bad,"photo").is_err());
    }
    Ok(())
}
fn backup_crc(path: &Path) -> R<u32> {
    let mut f = OpenOptions::new().read(true).share_mode(1).open(path)?;
    if f.metadata()?.len() > MAX {
        return Err("备份过大".into());
    }
    let mut buf = vec![0u8; 131072];
    let mut crc = crc32fast::Hasher::new();
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        crc.update(&buf[..n])
    }
    Ok(crc.finalize())
}
fn restore(root: &Path, row: &V) -> R<()> {
    let d = records(root).join(token(&row["id"])?);
    let k = kind(row)?;
    let paths = row["paths"].as_array().ok_or("恢复记录损坏")?;
    let originals = row["originals"]
        .as_array()
        .ok_or("旧记录缺少备份清单，请从原预览版恢复")?;
    if row["game"] != json!(root)
        || paths.is_empty()
        || paths.len() != originals.len()
        || row["copies"] != paths.len()
    {
        return Err("恢复记录与当前游戏不符".into());
    }
    let applied = d.join("applied");
    if row["appliedCRC"] != backup_crc(&applied)? {
        return Err("备份或素材已损坏".into());
    }
    if row["patch"] == true && !matches!(patch::state(root, k).as_str(), "original" | "patched") {
        return Err("脚本状态已变化，已保留恢复记录".into());
    }
    // Validate the entire set before changing even the first destination.
    let mut work = Vec::new();
    for (i, s) in paths.iter().enumerate() {
        let p = safe(root, k, s.as_str().ok_or("路径损坏")?)?;
        let backup = d.join(i.to_string());
        let had = !originals[i].is_null();
        if had {
            validate(&backup, k)?;
            if originals[i] != backup_crc(&backup)? {
                return Err("备份或素材已损坏".into());
            }
            if p.try_exists()? && same(&p, &backup)? {
                if let Some(ro)=row["originalReadOnly"][i].as_bool(){if fs::metadata(&p)?.permissions().readonly()!=ro{work.push((i,p,backup,had,true));}}
                continue;
            }
        } else if backup.try_exists()? || matches!(k, "avatar" | "video") {
            return Err("备份状态不符".into());
        }
        let present = p.try_exists()?;
        if present && !same(&p, &applied)? {
            return Err("游戏已生成其他内容，保留恢复点，未覆盖".into());
        }
        if present || had {
            work.push((i, p, backup, had, present))
        }
    }
    for (i,p,backup,had,present) in work {
        if had && p.try_exists()? && same(&p,&backup)?{
            if let Some(ro)=row["originalReadOnly"][i].as_bool(){set_ro(&attr_handle(&p)?,ro)?;}continue;
        }
        if p.try_exists()? != present || present && !same(&p, &applied)? {
            return Err("目标已发生变化，已保留恢复点".into());
        }
        if had {
            replace(&p, &backup,row["originalReadOnly"][i].as_bool().unwrap_or(false))?
        } else {
            fs::rename(p, d.join(format!("replaced-{i}")))?
        }
    }
    if row["patch"] == true && patch::state(root, k) != "original" {
        patch::set(root, k, false)?;
    }
    create(&d.join("done"), b"restored")?;
    Ok(())
}
#[cfg(test)]
fn commit(root: &Path, k: &str, id: &str, paths: Vec<String>, install: bool) -> R {
    commit_checked(root, k, id, paths, install, false)
}
fn commit_checked(
    root: &Path,
    k: &str,
    id: &str,
    paths: Vec<String>,
    install: bool,
    idle: bool,
) -> R {
    if rows(root)?.iter().any(|r| {
        r["kind"] == k
            || matches!(k, "photo" | "camp") && matches!(r["kind"].as_str(), Some("photo" | "camp"))
            || r["paths"]
                .as_array()
                .is_some_and(|a| paths.iter().any(|s| a.contains(&json!(s))))
    }) {
        return Err("请先恢复上次写入".into());
    }
    let data = source(id, k);
    validate(&data, k)?;
    if matches!(k, "avatar" | "video") && same(&safe(root, k, &paths[0])?, &data)? {
        return Err("内容相同，无需替换".into());
    }
    let rid = Uuid::new_v4().to_string();
    let d = records(root).join(&rid);
    fs::create_dir_all(&d)?;
    copy_verified(&data, &d.join("applied"))?;
    for (i, s) in paths.iter().enumerate() {
        let p = safe(root, k, s)?;
        fs::create_dir_all(p.parent().unwrap())?;
        if p.exists() {
            validate(&p, k)?;
            copy_verified(&p, &d.join(i.to_string()))?
        } else if matches!(k, "avatar" | "video") {
            return Err("目标已变化".into());
        }
    }
    let mut original_ro=Vec::new();
    let mut originals = vec![];
    for i in 0..paths.len() {
        let file = d.join(i.to_string());
        original_ro.push(if file.exists(){Some(fs::metadata(safe(root,k,&paths[i])?)?.permissions().readonly())}else{None});
        originals.push(if file.try_exists()? {
            json!(backup_crc(&file)?)
        } else {
            V::Null
        });
    }
    ensure_ready(root, idle,k)?;
    let row = json!({"originalReadOnly":original_ro,"originals":originals,"appliedCRC":backup_crc(&d.join("applied"))?,"game":root,"id":rid,"file":paths[0],"paths":paths,"kind":k,"copies":paths.len(),"paired":paths.len()==2,"time":biz::now(),"patch":install,"ownerSession":session_id()});
    create(&d.join("record.json"), row.to_string().as_bytes())?;
    let result = (|| -> R<()> {
        if install && patch::state(root, k) != "patched" {
            patch::set(root, k, true)?;
        }
        for (i, s) in paths.iter().enumerate() {
            let p = safe(root, k, s)?;
            let backup = d.join(i.to_string());
            if p.exists() != backup.exists() || p.exists() && !same(&p, &backup)? {
                return Err("目标已发生变化".into());
            }
            ensure_ready(root, idle,k)?;
            replace(&p, &d.join("applied"),false)?
        }
        Ok(())
    })();
    if let Err(e) = result {
        if idle && monitor::occupied() {
            create(&d.join("deferred"), b"wait")?;
            return Err(format!("{e}。游戏退出后自动还原，已保留恢复点。").into());
        }
        restore(root, &row).map_err(|r| format!("{e}，恢复未完成 {r}"))?;
        return Err(e);
    }
    Ok(ok(row))
}
// Personalization is supported only by the explicitly validated Fever bundle.
// Recovery operations remain reachable for existing records, even if an update
// makes creation of new records unsupported.
fn support(root: &Path) -> (&'static str, &'static str) {
    let Some(game) = biz::inspect(&root.to_string_lossy()) else {
        return ("no_game","请先选择有效的发烧平台包体。");
    };
    if game["platformId"] != "fever" {
        return ("old_pc","个性化仅支持最新发烧平台包体，请切换游戏包体。");
    }
    if !patch::supported(root) {
        return ("unsupported_version","当前发烧平台包体版本未适配，请更新到已支持的最新版后重试。");
    }
    ("available","")
}
fn video_platform(root:&Path)->bool {
    biz::inspect(&root.to_string_lossy()).is_some_and(|v|v["platformId"]=="fever")
}
fn require_video(root:&Path)->R<()> {
    if !video_platform(root){return Err(support(root).1.into())}
    if root.join("Documents/update.ini.tmp").try_exists()? || root.join("update.ini.tmp").try_exists()? {
        return Err("游戏正在更新，请完成后再替换录像。".into())
    }
    Ok(())
}
fn require_video_write(root:&Path)->R<()> {
    crate::maintenance::check("video",root)?;
    require_video(root)?;
    if biz::load("settings.json").unwrap_or_default()["active"]!=json!(root){
        return Err("当前游戏已变化，已停止录像替换".into())
    }
    Ok(())
}
fn require_supported(root:&Path)->R<()> {
    let (code, reason)=support(root);
    if code!="available" {return Err(reason.into());}
    Ok(())
}
fn new_operation(op: &str) -> bool {
    matches!(op,"image"|"upload"|"video"|"exportAsset"|"videoTarget"|"apply"|"patchApply"|"closeForWrite")
}
#[cfg(test)]
fn fixture_platform(root:&Path, fever: bool)->R<()> {
    let cfg=root.join("Documents/configs");
    fs::create_dir_all(&cfg)?;
    fs::write(cfg.join("pcconfig"),"{}")?;
    fs::write(cfg.join("qualityconfig"),"{}")?;
    fs::write(root.join(if fever{"mingrizhihou.exe"}else{"lifeafter.exe"}),b"fixture")?;
    if fever {fs::write(root.join("FeverGamesLauncher.exe"),b"fixture")?;}
    Ok(())
}
#[cfg(test)]
fn fixture_supported_layout(root:&Path)->R<()> {
    fixture_platform(root,true)?;
    let docs=root.join("Documents");
    fs::write(docs.join("update.ini"),"version = 0.261215214.7")?;
    File::create_new(docs.join("script.py314.lc.npk"))?.set_len(38574812)?;
    File::create_new(root.join("script.py314.lc.npk"))?.set_len(476413372)?;
    Ok(())
}
#[test]
fn package_gate_rejects_old_and_unvalidated_fever() -> R<()> {
    let root=Path::new(crate::ROOT).join(format!("dot-pkg-gate-{}",Uuid::new_v4()));
    let old=root.join("old");let future=root.join("fever");
    fixture_platform(&old,false)?;
    fixture_platform(&future,true)?;
    fs::write(future.join("Documents/update.ini"),"version = 0.999999999.9")?;
    for (p,code) in [(&old,"old_pc"),(&future,"unsupported_version")] {
        assert_eq!(support(p).0,code);
        let info=request(p,"info",&V::Null)?;
        assert_eq!(info["data"]["available"],false);
        assert_eq!(info["data"]["reasonCode"],code);
        assert_eq!(info["data"]["videoAvailable"],p==&future);
        if p==&future {
            assert!(request(p,"upload",&json!({"ext":"mp4"})).is_ok());
            require_video(p)?;
            fs::write(p.join("Documents/update.ini.tmp"),"pending")?;
            assert!(require_video(p).is_err());
        }else{assert!(request(p,"upload",&json!({"ext":"mp4"})).is_err());}
        for op in ["image","exportAsset","apply","patchApply","closeForWrite"] {
            let err=request(p,op,&V::Null).unwrap_err().to_string();
            assert_eq!(err,support(p).1,"{op}");
        }
        assert!(request(p,"list",&V::Null)?["data"].as_array().unwrap().is_empty());
    }
    assert_eq!(support(&root.join("missing")).0,"no_game");
    Ok(())
}

fn manual_patch_gate(op:&str, authorize:impl FnOnce()->R<()>)->R<()>{
    if op=="patchApply"{authorize()?;}
    Ok(())
}
#[test]
fn media_manual_patch_install_requires_current_authorization(){
    assert!(manual_patch_gate("patchApply",||Err("fixture denied".into())).is_err());
    assert!(manual_patch_gate("patchRestore",||panic!("recovery must not call authorization")).is_ok());
    let mut called=0;
    manual_patch_gate("patchApply",||{called+=1;Ok(())}).unwrap();
    assert_eq!(called,1);
}
pub(super) fn request(root: &Path, op: &str, v: &V) -> R {
    let video=matches!(op,"upload"|"video"|"videoTarget") || matches!(op,"exportAsset"|"apply") && v["kind"]=="video";
    if video {
        if !video_platform(root){return Err(support(root).1.into())}
        if matches!(op,"apply"|"videoTarget"){require_video(root)?;}
    } else if new_operation(op) {require_supported(root)?;}
    if matches!(op,"apply"|"videoTarget"|"patchApply"){
        let key=if op=="videoTarget"{"video"}else{kind(v)?};
        crate::maintenance::check(if op=="patchApply"&&key!="avatar"{"capture"}else{key},root)?;
    }
    if matches!(op,"apply"|"videoTarget"|"closeForWrite"){online::require_current()?;}
    if matches!(op, "apply"|"patchApply"|"videoTarget"){legacy::guard(root)?;}
    manual_patch_gate(op,online::require_current)?;
    match op {
        "info" => {
            let (reason_code,reason)=support(root);
            let mut patches=patch::info(root);
            let active=rows(root);
            for k in ["avatar","capture"]{
                patches[k]["pending"]=json!(active.as_ref().map_or(true,|v|v.iter().any(|r|r["kind"]!="video"&&(r["kind"]=="avatar")== (k=="avatar"))) || k=="avatar"&&camera_marker(root).exists());
            }
            let recovery=rows(root).is_ok_and(|v|!v.is_empty())||camera_marker(root).exists()||bridge::journal(root).exists()||patches["avatar"]["state"]=="patched"||patches["capture"]["state"]=="patched";
            return Ok(ok(
                json!({"game":root,"encoder":codec().exists(),"patches":patches,"videoAvailable":video_platform(root),"available":reason_code=="available","reasonCode":reason_code,"reason":reason,"recoveryAvailable":recovery,"layout":if reason_code=="available"{"sample"}else{"unknown"},"deferred":deferred(root)}),
            ))
        }
        "list" => return Ok(ok(json!(rows(root)?))),
        "image" | "upload" | "video" => return asset(op, v),
        "closeForWrite"
            if v["confirmed"] == true
                && v["expectedRoot"] == json!(root)
                && !test()
                && WAIT.load(Ordering::SeqCst) =>
        {
            FORCE.store(true, Ordering::SeqCst);
            return Ok(ok(V::Null));
        }
        "cancelWait" => {
            CANCEL.store(true, Ordering::SeqCst);
            return Ok(ok(V::Null));
        }
        "exportAsset" => {
            let file = source(&token(&v["id"])?, kind(v)?);
            let output=PathBuf::from(v["output"].as_str().ok_or("请选择导出位置")?);
            export_copy(root,&biz::folder(),&file,&output,kind(v)?)?;
            return Ok(ok(json!({"output":output})));
        }
        "restore" if v["confirmed"] == true => {
            let r = rows(root)?
                .into_iter()
                .find(|r| r["id"] == v["id"])
                .ok_or("找不到该记录")?;
            if r["kind"] != "video" && monitor::occupied() {
                let mut current = CLOSE.lock().unwrap();
                if current.as_ref().is_none_or(|(id, t, game, when)| {
                    v["closeToken"] != *t
                        || v["id"] != *id
                        || game != root
                        || when.elapsed() >= Duration::from_secs(300)
                }) {
                    let t = Uuid::new_v4().to_string();
                    *current = Some((
                        v["id"].clone(),
                        t.clone(),
                        root.to_owned(),
                        std::time::Instant::now(),
                    ));
                    return Ok(ok(json!({"needsExit":true,"token":t})));
                }
                *current = None;
                drop(current);
                let marker = records(root).join(token(&r["id"])?).join("deferred");
                if !marker.exists() {
                    create(&marker, b"wait")?
                }
                let failed = v["waitForExitOnly"] == false && close_clients().is_err();
                if !failed && v["waitForExitOnly"] == false {
                    thread::sleep(Duration::from_millis(500));
                }
                if monitor::occupied() {
                    return Ok(ok(json!({"deferred":true,"closeFailed":failed})));
                }
            }
            restore(root, &r)?;
            return Ok(ok(json!({"restored":true})));
        }
        _ => (),
    }
    if v["expectedRoot"] != json!(root) {
        return Err("游戏目录已改变".into());
    }
    let k = if op == "videoTarget" {
        "video"
    } else {
        kind(v)?
    };
    let fresh = v["waitForNew"] == true;
    if op == "patchRestore"
        || op == "patchApply"
            && v["authorization"] == "我已知晓随意安装补丁可能造成游戏异常，确认手动安装补丁"
    {
        if rows(root)?
            .iter()
            .any(|r| r["kind"] != "video" && (r["kind"] == "avatar") == (k == "avatar"))
            || k == "avatar" && camera_marker(root).exists()
        {
            return Err("请先恢复上次写入".into());
        }
        return patch::set(root, k, op == "patchApply").map(ok);
    }
    let id = token(&v["id"])?;
    if op == "videoTarget" {
        let (path, stamp, _prior) = if fresh {
            (folder(k).into(), V::Null, vec![])
        } else {
            choose(root, k, false)?
        };
        let t = Uuid::new_v4().to_string();
        *PICK.lock().unwrap() = Some((
            t.clone(),
            root.to_path_buf(),
            json!({"id":id,"path":path,"fresh":fresh,"stamp":stamp}),
            std::time::Instant::now(),
        ));
        return Ok(ok(json!({"path":root.join(path),"token":t})));
    }
    if op != "apply" || v["confirmed"] != true {
        return Err("请确认写入".into());
    }
    online::require_current()?;
    validate(&source(&id, k), k)?;
    if fresh && k != "video" && !root.join(folder(k)).is_dir() {
        return Err("请先在游戏中生成一次照片或录像".into());
    }
    let mut preinstalled = false;
    if k != "video" {
        if rows(root)?.iter().any(|r| r["kind"] != "video") {
            return Err("上一轮图片写入尚未恢复，请先在媒体备份中恢复原版。".into());
        }
        if camera_marker(root).exists() {
            return Err("请先完成上一轮脚本还原。".into());
        }
        await_exit(root,k)?;
        ensure_ready(root, true,k)?;
        emit("media", &json!("writing"));
        if k == "avatar"
            && fresh
            && !matches!(patch::state(root, k).as_str(), "original" | "patched")
        {
            return Err("当前包体媒体脚本未匹配，已阻止写入".into());
        }
        if k == "avatar" && fresh && patch::state(root, k) == "original" {
            fs::create_dir_all(profiles::native_dir(root))?;
            create(
                &camera_marker(root),
                json!({"root":root}).to_string().as_bytes(),
            )?;
            patch::set(root, k, true)?;
            preinstalled = true;
        }
    }
    let result = (|| -> R {
        let paths = match k {
            "video" => {
                let (t, r, a, issued) = PICK.lock().unwrap().take().ok_or("请重新确认录像")?;
                if issued.elapsed() >= Duration::from_secs(300)
                    || v["videoToken"] != t
                    || root != r
                    || a["id"] != id
                    || a["fresh"] != fresh
                {
                    return Err("录像目标已变化".into());
                }
                if fresh {
                    return bridge::run(root, &source(&id, k));
                }
                let selected = a["path"].as_str().ok_or("录像路径无效")?;
                if a["stamp"] != identity(&safe(root, k, selected)?)? {
                    return Err("选中的媒体已经变化".into());
                }
                vec![selected.into()]
            }
            "avatar" => {
                let (s, stamp, prior) = choose(root, k, fresh)?;
                emit("media", &json!("writing"));
                if stamp != identity(&safe(root, k, &s)?)? {
                    return Err("选中的媒体已经变化".into());
                }
                if fresh {
                    select_avatar(root, &s, &prior, &source(&id, k))?
                } else {
                    vec![s]
                }
            }
            _ => CAP.iter().map(|s| s.to_string()).collect(),
        };
        let idle = k != "video" && !(k == "avatar" && fresh);
        ensure_ready(root, idle,k)?;
        let mut install = false;
        if k != "video" {
            match patch::state(root, k).as_str() {
                "original" => install = true,
                "patched" => (),
                _ => return Err("当前包体媒体脚本未匹配，已阻止写入".into()),
            }
        }
        commit_checked(root, k, &id, paths, install || preinstalled, idle)
    })();
    if preinstalled && resume_camera(root).is_err() {
        return Err("头像脚本还原未完成，已保留记录。请退出游戏，启动器会自动重试。".into());
    }
    result
}

fn check_game(root: &Path) -> R<()> {
    if !test(){require_supported(root)?;}
    if !test() && biz::load("settings.json").unwrap_or_default()["active"] != json!(root) {
        return Err("当前游戏已变化，已停止写入".into());
    }
    Ok(())
}
fn ensure_ready(root: &Path, idle: bool, k:&str) -> R<()> {
    crate::maintenance::check(k,root)?;
    if k=="video" {
        if !test(){require_video_write(root)?;}
    } else {check_game(root)?;}
    if idle && !monitor::clients()?.is_empty() {
        return Err("游戏已重新启动，请退出游戏后重试".into());
    }
    Ok(())
}
fn await_exit(root: &Path,k:&str) -> R<()> {
    CANCEL.store(false, Ordering::SeqCst);
    FORCE.store(false, Ordering::SeqCst);
    let mut waiting = None;
    loop {
        crate::maintenance::check(k,root)?;
        if CANCEL.load(Ordering::SeqCst) {
            return Err("已停止等待".into());
        }
        check_game(root)?;
        if monitor::clients()?.is_empty() {
            // A launcher can exit and hand off to the game between polls.
            thread::sleep(Duration::from_millis(500));
            crate::maintenance::check(k,root)?;
            check_game(root)?;
            if CANCEL.load(Ordering::SeqCst) {
                return Err("已停止等待".into());
            }
            if monitor::clients()?.is_empty() {
                return Ok(());
            }
        }
        if waiting.is_none() {
            waiting = Some(Waiting::new());
            emit("media", &json!("waiting"))
        }
        if FORCE.swap(false, Ordering::SeqCst) {
            crate::maintenance::check(k,root)?;
            if close_clients().is_err() && monitor::occupied() {
                emit("media", &json!("closeFailed"))
            }
            continue;
        }
        thread::sleep(Duration::from_millis(350))
    }
}
static WAIT: AtomicBool = AtomicBool::new(false);
struct Waiting;
impl Waiting {
    fn new() -> Self {
        WAIT.store(true, Ordering::SeqCst);
        Self
    }
}
impl Drop for Waiting {
    fn drop(&mut self) {
        WAIT.store(false, Ordering::SeqCst)
    }
}
static FORCE: AtomicBool = AtomicBool::new(false);
static CLOSE: Mutex<Option<(V, String, PathBuf, std::time::Instant)>> = Mutex::new(None);
fn close_clients() -> R<()> {
    if test() {
        return Err("测试不关闭游戏".into());
    }
    close_selected(|| {
        Ok(monitor::clients()?
            .into_iter()
            .map(|pid| (pid, None))
            .collect())
    })
}
fn close_selected(mut snapshot: impl FnMut() -> R<Vec<(u32, Option<PathBuf>)>>) -> R<()> {
    use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::*};
    #[link(name = "kernel32")]
    extern "system" {
        fn ProcessIdToSessionId(pid: u32, id: *mut u32) -> i32;
    }
    let mut own = 0;
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut own) } == 0 {
        return Err("无法确认登录会话".into());
    }
    for _ in 0..3 {
        let targets = snapshot()?;
        if targets.is_empty() {
            return Ok(());
        }
        for (pid, expected) in targets {
            unsafe {
                let h = OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
                    0,
                    pid,
                );
                if h.is_null() {
                    continue;
                }
                let mut session = 0;
                let mut path = [0u16; 32768];
                let mut n = path.len() as u32;
                if ProcessIdToSessionId(pid, &mut session) != 0
                    && own == session
                    && QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut n) != 0
                {
                    let image = PathBuf::from(String::from_utf16_lossy(&path[..n as usize]));
                    let name = image
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_ascii_lowercase();
                    if matches!(
                        name.as_str(),
                        "mrzh_launcher.exe" | "lifeafter.exe" | "mingrizhihou.exe"
                    ) && expected.as_ref().is_none_or(|p| p == &image)
                    {
                        TerminateProcess(h, 1);
                    }
                }
                CloseHandle(h);
            }
        }
        thread::sleep(Duration::from_millis(400));
    }
    if !snapshot()?.is_empty() {
        return Err("仍检测到游戏进程，请手动关闭所有游戏客户端和官方启动器。".into());
    }
    Ok(())
}
#[test]
fn close_only_fixture_clients() -> R<()> {
    let dir = Path::new(crate::ROOT).join(format!("close-{}", Uuid::new_v4()));
    let config = dir.join("Documents/configs");
    fs::create_dir_all(&config)?;
    create(&config.join("pcconfig"), b"{}")?;
    let mut children = vec![];
    for name in [
        "lifeafter.exe",
        "mingrizhihou.exe",
        "mrzh_launcher.exe",
        "unrelated.exe",
    ] {
        let path = dir.join(name);
        fs::copy(Path::new(crate::ROOT).join("stub.exe"), &path)?;
        children.push((
            Command::new(&path)
                .current_dir(&dir)
                .creation_flags(0x08000000)
                .spawn()?,
            path,
        ))
    }
    // Test never enumerates real processes. Both PID and exact test path are mandatory.
    let result = close_selected(|| {
        let mut targets = vec![];
        for (child, path) in &mut children {
            if child.try_wait()?.is_none() {
                targets.push((child.id(), Some(path.clone())))
            }
        }
        Ok(targets)
    });
    assert!(result.is_err()); // the unrelated process remains, so a write must stay blocked
    for (i, (mut child, _)) in children.into_iter().enumerate() {
        if i == 3 {
            assert!(child.try_wait()?.is_none());
            child.kill()?;
            child.wait()?;
        } else {
            assert_eq!(child.try_wait()?.and_then(|s| s.code()), Some(1));
        }
    }
    Ok(())
}
fn session_id()->&'static str{
    static ID:std::sync::OnceLock<String>=std::sync::OnceLock::new();
    ID.get_or_init(|| Uuid::new_v4().to_string()).as_str()
}
fn recovery_due(row:&V,explicit:bool,closing:bool)->bool{
    explicit || (row["kind"]!="video" && row["ownerSession"].as_str().is_some_and(|x|closing || x!=session_id()))
}
#[test]
fn media_recovery_session_rules(){
    let live=json!({"kind":"photo","ownerSession":session_id()});
    assert!(!recovery_due(&live,false,false));assert!(recovery_due(&live,true,false));assert!(recovery_due(&live,false,true));
    assert!(recovery_due(&json!({"kind":"avatar","ownerSession":"prior"}),false,false));
    assert!(!recovery_due(&json!({"kind":"photo"}),false,true));
    assert!(!recovery_due(&json!({"kind":"video","ownerSession":"prior"}),false,true));
}
fn deferred(root: &Path) -> Vec<String> {deferred_when(root,false)}
fn deferred_when(root: &Path,closing:bool) -> Vec<String> {
    rows(root)
        .unwrap_or_default()
        .into_iter()
        .filter(|r| {
            recovery_due(r,records(root).join(r["id"].as_str().unwrap()).join("deferred").exists(),closing)
        })
        .map(|r| {
            if r["kind"] == "avatar" {
                "avatar".into()
            } else {
                "capture".into()
            }
        })
        .collect()
}
pub fn resume(){resume_when(false)}
pub(super) fn resume_when(closing:bool) {
    if test() {
        return;
    }
    let Some(s) = biz::load("settings.json") else {
        return;
    };
    for path in s["roots"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(V::as_str)
    {
        let root = Path::new(path);
        if bridge::journal(root).exists() && !profiles::planning() {
            if let Ok(_g) = profiles::ACTION.try_lock() {
                if biz::inspect(path).is_some() {
                    if let Err(e) = bridge::recover(root) {
                        crate::log(&e.to_string())
                    }
                }
            }
        }
        if camera_marker(root).exists() && !monitor::occupied() && !profiles::planning() {
            if let Ok(_g) = profiles::ACTION.try_lock() {
                if biz::inspect(path).is_some() {
                    if let Err(e) = resume_camera(root) {
                        crate::log(&e.to_string())
                    }
                }
            }
        }
        if deferred_when(root,closing).is_empty() || monitor::occupied() || profiles::planning() {
            continue;
        }
        if let Ok(_g) = profiles::ACTION.try_lock() {
            if biz::inspect(path).is_some() {
                if let Err(e) = resume_root_when(root,closing) {
                    crate::log(&format!("媒体恢复失败 {e}"))
                }
            }
        }
    }
}
fn resume_root(root:&Path)->R<bool>{resume_root_when(root,false)}
fn resume_root_when(root: &Path,closing:bool) -> R<bool> {
    let mut restored = false;
    for r in rows(root)? {
        if recovery_due(&r,records(root).join(token(&r["id"])?).join("deferred").exists(),closing) {
            if monitor::occupied() || profiles::planning() {
                break;
            }
            restore(root, &r)?;
            restored = true;
            emit("media", &json!("restored"));
        }
    }
    Ok(restored)
}
#[test]
fn files_and_codec() -> R<()> {
    let root = Path::new(crate::ROOT).join(format!("asset-{}", Uuid::new_v4()));
    fs::create_dir_all(root.join("Documents/g66discrete"))?;
    let old = [255u8, 216, 0, 255, 217];
    let new = [255u8, 216, 23, 255, 217];
    fs::write(root.join(CAP[0]), old)?;
    let id = asset(
        "image",
        &json!({"kind":"photo","bytes":STANDARD.encode(new)}),
    )?;
    let input = token(&id["data"]["id"])?;
    let paths = || CAP.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let record = commit(&root, "photo", &input, paths(), false)?;
    for s in CAP {
        assert_eq!(fs::read(root.join(s))?, new)
    }
    assert!(commit(&root, "photo", &input, paths(), false).is_err());
    assert!(safe(&root, "avatar", "Documents/g66discrete/../other.jpg").is_err());
    restore(&root, &record["data"])?;
    assert_eq!(fs::read(root.join(CAP[0]))?, old);
    assert!(!root.join(CAP[1]).exists());
    assert!(rows(&root)?.is_empty());
    let avatar = asset(
        "image",
        &json!({"kind":"avatar","bytes":STANDARD.encode(new)}),
    )?;
    let avatar_id = token(&avatar["data"]["id"])?;
    let pair = vec![
        "Documents/g66discrete/mrzh_1.jpg".to_string(),
        "Documents/g66discrete/g66discrete_mrzh_1.jpg".to_string(),
    ];
    for path in &pair {
        create(&root.join(path), &old)?
    }
    let row = commit(&root, "avatar", &avatar_id, pair.clone(), false)?;
    for path in &pair {
        assert_eq!(fs::read(root.join(path))?, new)
    }
    restore(&root, &row["data"])?;
    for path in &pair {
        assert_eq!(fs::read(root.join(path))?, old)
    }
    fixture_supported_layout(&root)?;
    let clip = root.join("in.mp4");
    let g = Command::new(codec())
        .creation_flags(0x08000000)
        .args([
            "-f",
            "lavfi",
            "-i",
            "color=red:s=320x180:d=1",
            "-c:v",
            "libx264",
        ])
        .arg(&clip)
        .output()?;
    if !g.status.success() {
        return Err(String::from_utf8_lossy(&g.stderr)
            .chars()
            .rev()
            .take(130)
            .collect::<String>()
            .chars()
            .rev()
            .collect::<String>()
            .into());
    }
    let t = asset("upload", &json!({"ext":"mp4"}))?["data"].clone();
    let prepared = crate::action::prepare(clip.clone(), "video", root.to_str().unwrap(), 100, 0)?
        ["data"]
        .clone();
    let prepared_id = token(&prepared["id"])?;
    assert!(dir().join(format!("{prepared_id}-preview.jpg")).is_file());
    assert!(same(&clip, &source(&prepared_id, "video"))?);
    let data = fs::read(&clip)?;
    asset("upload", &json!({"token":t,"chunk":STANDARD.encode(&data)}))?;
    let probe = asset("video", &json!({"token":t,"options":{"probe":true}}))?;
    assert_eq!(probe["data"]["duration"], 1.0);
    let video = asset("video", &json!({"token":t,"options":{"duration":0.5}}))?;
    let id = token(&video["data"]["id"])?;
    let path = "Documents/Record/Record/test.mp4";
    fs::create_dir_all(root.join(folder("video")))?;
    fs::write(root.join(path), &data)?;
    let r = commit(&root, "video", &id, vec![path.into()], false)?;
    assert_ne!(fs::read(root.join(path))?, data);
    restore(&root, &r["data"])?;
    assert_eq!(fs::read(root.join(path))?, data);
    Ok(())
}

#[test]
fn media_readonly_roundtrip()->R<()>{
    let root=Path::new(crate::ROOT).join(format!("media-ro-{}",Uuid::new_v4()));
    fs::create_dir_all(root.join("Documents/g66discrete"))?;
    let mut paths=vec![];let original=[255,216,9,255,217];let after=[255,216,7,255,217];
    let id=Uuid::new_v4().to_string();fs::create_dir_all(dir())?;create(&source(&id,"camp"),&after)?;
    for path in CAP {let p=root.join(path);create(&p,&original)?;set_ro(&attr_handle(&p)?,true)?;paths.push(path.to_string());}
    let row=commit(&root,"camp",&id,paths,false)?["data"].clone();
    for path in CAP{let p=root.join(path);assert_eq!(fs::read(&p)?,after);assert!(!p.metadata()?.permissions().readonly());}
    restore(&root,&row)?;
    for path in CAP{let p=root.join(path);assert_eq!(fs::read(&p)?,original);assert!(p.metadata()?.permissions().readonly());set_ro(&attr_handle(&p)?,false)?;}
    Ok(())
}
#[test]
fn group_preflight() -> R<()> {
    let root = Path::new(crate::ROOT).join(format!("group-{}", Uuid::new_v4()));
    fs::create_dir_all(root.join("Documents/g66discrete"))?;
    let original = [255u8, 216, 4, 255, 217];
    let changed = [255u8, 216, 5, 255, 217];
    let conflict = [255u8, 216, 9, 255, 217];
    let id = Uuid::new_v4().to_string();
    fs::create_dir_all(dir())?;
    create(&source(&id, "camp"), &changed)?;
    for p in CAP {
        create(&root.join(p), &original)?
    }
    let row = commit(
        &root,
        "camp",
        &id,
        CAP.iter().map(|s| s.to_string()).collect(),
        false,
    )?["data"]
        .clone();
    let second = records(&root).join(token(&row["id"])?).join("1");
    fs::write(root.join(CAP[1]), conflict)?;
    assert!(restore(&root, &row).is_err());
    assert_eq!(
        fs::read(root.join(CAP[0]))?,
        changed,
        "first member changed before checking the second"
    );
    fs::write(root.join(CAP[1]), changed)?;
    fs::write(&second, conflict)?;
    assert!(restore(&root, &row).is_err());
    fs::rename(&second, second.with_extension("corrupt"))?;
    assert!(restore(&root, &row).is_err());
    for p in CAP {
        assert_eq!(fs::read(root.join(p))?, changed)
    }
    create(&second, &original)?;
    restore(&root, &row)?;
    for p in CAP {
        assert_eq!(fs::read(root.join(p))?, original)
    }
    Ok(())
}

#[test]
fn avatar_pair_ownership() -> R<()> {
    let root = Path::new(crate::ROOT).join(format!("pair-{}", Uuid::new_v4()));
    fs::create_dir_all(root.join(folder("avatar")))?;
    let first = "Documents/g66discrete/mrzh_a.jpg";
    let second = "Documents/g66discrete/g66discrete_mrzh_a.jpg";
    for p in [first, second] {
        create(&root.join(p), &[255, 216, 4, 255, 217])?
    }
    let src = root.join("input.jpg");
    create(&src, &[255, 216, 1, 255, 217])?;
    assert_eq!(
        select_avatar(&root, first, &[second.to_uppercase()], &src)?.len(),
        1
    );
    assert_eq!(select_avatar(&root, first, &[], &src)?.len(), 2);
    let old = identity(&root.join(first))?;
    fs::rename(root.join(first), root.join("old.jpg"))?;
    fs::copy(root.join(second), root.join(first))?;
    assert_ne!(old, identity(&root.join(first))?);
    Ok(())
}
