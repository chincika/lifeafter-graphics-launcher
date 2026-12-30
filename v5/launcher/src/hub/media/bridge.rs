//! v4 personal-video-swap.js. Keep the directory transaction separate from manual media backups.
use super::*;
use regex::Regex;
use std::{
    io::{Seek, SeekFrom},
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    time::Instant,
};
#[link(name = "kernel32")]
extern "system" {
    fn DeviceIoControl(
        h: *mut std::ffi::c_void,
        code: u32,
        input: *const u8,
        n: u32,
        out: *mut u8,
        size: u32,
        used: *mut u32,
        overlap: *mut u8,
    ) -> i32;
    fn MoveFileW(src: *const u16, dst: *const u16) -> i32;
}
fn move_new(a: &Path, b: &Path) -> R<()> {
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    if unsafe { MoveFileW(wide(a).as_ptr(), wide(b).as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
fn exists(p: &Path) -> R<bool> {
    match p.symlink_metadata() {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}
fn plain(p: &Path, dir: bool) -> R<()> {
    let m = p.symlink_metadata()?;
    if m.file_attributes() & 0x400 != 0 || (if dir { !m.is_dir() } else { !m.is_file() }) {
        return Err(format!("录像路径异常，已保留现场：{}", p.display()).into());
    }
    Ok(())
}
fn junction(link: &Path, swap: &Path) -> R<()> {
    let path = swap.canonicalize()?;
    let name = path
        .to_str()
        .and_then(|s| s.strip_prefix(r"\\?\"))
        .ok_or("录像目录不是本地路径")?;
    if name.as_bytes().get(1) != Some(&b':') {
        return Err("录像目录不是本地路径".into());
    }
    let sub: Vec<_> = format!(r"\??\{name}").encode_utf16().collect();
    let print: Vec<_> = name.encode_utf16().collect();
    let n = sub.len() * 2;
    let m = print.len() * 2;
    if n + m + 20 > 16384 {
        return Err("录像路径过长".into());
    }
    let mut buf = vec![
        3u16,
        0xa000,
        (n + m + 12) as u16,
        0,
        0,
        n as u16,
        (n + 2) as u16,
        m as u16,
    ];
    buf.extend(sub);
    buf.push(0);
    buf.extend(print);
    buf.push(0);
    fs::create_dir(link)?;
    let result = (|| -> R<()> {
        let f = OpenOptions::new()
            .write(true)
            .custom_flags(0x02200000)
            .open(link)?;
        let mut used = 0;
        if unsafe {
            DeviceIoControl(
                f.as_raw_handle(),
                0x900a4,
                buf.as_ptr().cast(),
                (buf.len() * 2) as u32,
                std::ptr::null_mut(),
                0,
                &mut used,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    })();
    if result.is_err() && plain(link, true).is_ok() {
        let _ = fs::remove_dir(link);
    }
    result
}
const PAT: &str = r"^mrzh-record-[0-9]{8}-[0-9]{2}-[0-9]{2}-[0-9]{2}\.mp4$";
pub fn journal(root: &Path) -> PathBuf {
    profiles::native_dir(root).join("video-swap.json")
}
struct Tx {
    base: PathBuf,
    link: PathBuf,
    swap: PathBuf,
    saved: PathBuf,
    originals: PathBuf,
    stage: PathBuf,
    log: PathBuf,
    j: V,
}
impl Tx {
    fn new(root: &Path, j: V, log: PathBuf) -> R<Self> {
        let base = root.join("Documents/Record");
        plain(root, true)?;
        plain(&root.join("Documents"), true)?;
        plain(&base, true)?;
        let id = token(&j["id"])?;
        if j["game"] != json!(root)
            || !j["had"].is_boolean()
            || (!j["name"].is_null()
                && !Regex::new(PAT)?.is_match(j["name"].as_str().unwrap_or("")))
        {
            return Err("录像恢复记录不匹配，已保留现场".into());
        }
        Ok(Self {
            link: base.join("Record"),
            swap: base.join("swap4"),
            saved: base.join(format!(".media-{id}")),
            originals: base.join(format!(".media-{id}.originals")),
            stage: base.join(format!(".media-{id}.mp4")),
            base,
            log,
            j,
        })
    }
    fn save(&self) -> R<()> {
        let tmp = self.log.with_extension(Uuid::new_v4().to_string());
        create(&tmp, self.j.to_string().as_bytes())?;
        fs::rename(tmp, &self.log)?;
        Ok(())
    }
    fn check(&self) -> R<()> {
        plain(&self.swap, true)?;
        if self.link.symlink_metadata()?.file_attributes() & 0x400 == 0
            || self.link.canonicalize()? != self.swap.canonicalize()?
        {
            return Err("录像联接已变化，未操作外部目录".into());
        }
        Ok(())
    }
    fn prepare(&mut self) -> R<()> {
        plain(&self.base.join("data"), true)?;
        if exists(&self.swap)? {
            return Err("检测到已有 swap4 目录，请先核实旧录像，未移动文件。".into());
        }
        if exists(&self.link)? {
            plain(&self.link, true)?;
            let re = Regex::new(&PAT.replace(r"\.mp4", r"\.(?:mp4|(?i:jpg))"))?;
            for e in fs::read_dir(&self.link)? {
                let p = e?.path();
                plain(&p, false)?;
                if !re.is_match(p.file_name().unwrap().to_str().unwrap_or("")) {
                    return Err(format!(
                        "录制目录含有其他文件或文件夹，已取消操作。请检查 {}",
                        p.display()
                    )
                    .into());
                }
            }
            self.j["had"] = json!(true);
        }
        fs::create_dir_all(self.log.parent().unwrap())?;
        self.save()?;
        fs::create_dir(&self.swap)?;
        if self.j["had"] == true {
            move_new(&self.link, &self.saved)?
        }
        junction(&self.link, &self.swap)?;
        self.check()
    }
    fn restore_dir(&self) -> R<()> {
        if exists(&self.link)? && self.link.symlink_metadata()?.file_attributes() & 0x400 != 0 {
            self.check()?;
            fs::remove_dir(&self.link)?;
        }
        if exists(&self.saved)? {
            plain(&self.saved, true)?;
            if exists(&self.link)? {
                return Err(
                    format!("录像目录有冲突，原录像保留在 {}", self.saved.display()).into(),
                );
            }
            move_new(&self.saved, &self.link)?;
        } else if self.j["had"] == false && !exists(&self.link)? {
            fs::create_dir(&self.link)?
        }
        plain(&self.link, true)
    }
    fn archive(&self, p: &Path, name: &str) -> R<()> {
        if !exists(&self.originals)? {
            fs::create_dir(&self.originals)?
        }
        plain(&self.originals, true)?;
        let mut dest = self.originals.join(name);
        if exists(&dest)? {
            dest = self.originals.join(format!("{}_{name}", Uuid::new_v4()))
        }
        move_new(p, &dest)
    }
    fn finish(&self) -> R<()> {
        self.restore_dir()?;
        if exists(&self.swap)? {
            plain(&self.swap, true)?;
            for e in fs::read_dir(&self.swap)? {
                let p = e?.path();
                plain(&p, false)?;
                let name = p.file_name().unwrap().to_str().ok_or("录像文件名异常")?;
                let to = self.link.join(name);
                if exists(&to)? {
                    plain(&to, false)?;
                    if self.j["confirmed"] != true
                        && self.j["name"] == name
                        && exists(&self.stage)?
                        && {
                            plain(&self.stage, false)?;
                            same(&to, &self.stage)?
                        }
                    {
                        self.archive(&to, &format!("cancelled_{name}"))?;
                    } else {
                        self.archive(&p, name)?;
                        continue;
                    }
                }
                move_new(&p, &to)?;
            }
            fs::remove_dir(&self.swap)?;
        }
        let ready = self.stage.with_extension("placing");
        if exists(&ready)? {
            plain(&ready, false)?;
            self.archive(&ready, "unfinished.mp4")?
        }
        if exists(&self.stage)? {
            plain(&self.stage, false)?;
            fs::remove_file(&self.stage)?
        }
        move_new(
            &self.log,
            &self
                .log
                .with_extension(format!("{}.done", self.j["id"].as_str().unwrap())),
        )?;
        Ok(())
    }
    fn watch(&mut self, src: &Path, timeout: Duration) -> R<String> {
        let lib = self.base.join("data/recordlib.txt");
        let mut mark = if exists(&lib)? {
            plain(&lib, false)?;
            lib.metadata()?.len()
        } else {
            0
        };
        let re = Regex::new(PAT)?;
        let start = Instant::now();
        let mut candidate = String::new();
        let mut first = start;
        emit("media", &json!("video"));
        let name = loop {
            if CANCEL.load(Ordering::SeqCst) {
                return Err("已停止等待".into());
            }
            if start.elapsed() > timeout {
                return Err("等待新录像超时".into());
            }
            if !test(){require_video_write(Path::new(self.j["game"].as_str().ok_or("录像目录无效")?))?;}
            self.check()?;
            let mut pick = String::new();
            for entry in fs::read_dir(&self.swap)? {
                let n = entry?.file_name().to_string_lossy().into_owned();
                if re.is_match(&n) && n > pick {
                    pick = n
                }
            }
            if !pick.is_empty() {
                if candidate != pick {
                    candidate = pick;
                    first = Instant::now()
                }
                let raw = self.swap.join(&candidate);
                plain(&raw, false)?;
                let size = raw.metadata()?.len();
                if size >= 65536 || size > 0 && first.elapsed() > Duration::from_secs(3) {
                    break candidate;
                }
            }
            thread::sleep(Duration::from_millis(120));
        };
        self.check()?;
        if !test(){require_video_write(Path::new(self.j["game"].as_str().ok_or("录像目录无效")?))?;}
        self.restore_dir()?;
        let dest = self.link.join(&name);
        if exists(&dest)? {
            return Err("录像文件异常或与已有录像重名，已停止。".into());
        }
        copy_verified(src, &self.stage)?;
        self.j["name"] = json!(name);
        self.save()?;
        // Keep an independent reference copy for interrupted transaction recovery.
        let ready = self.stage.with_extension("placing");
        copy_verified(&self.stage, &ready)?;
        if !test(){require_video_write(Path::new(self.j["game"].as_str().ok_or("录像目录无效")?))?;}
        if CANCEL.load(Ordering::SeqCst){return Err("已停止等待".into())}
        move_new(&ready, &dest)?;
        crate::log("主页视频已投放，等待游戏录像完成通知");
        let placed = Instant::now();
        let notify = Regex::new(&format!(
            r#""filePath"\s*:\s*"[^"]*?{}""#,
            regex::escape(&name)
        ))?;
        let mut tail = String::new();
        loop {
            if CANCEL.load(Ordering::SeqCst) {
                return Err("已停止等待".into());
            }
            if start.elapsed() > timeout {
                return Err("等待新录像超时".into());
            }
            if !test(){require_video_write(Path::new(self.j["game"].as_str().ok_or("录像目录无效")?))?;}
            plain(&self.link, true)?;
            plain(&dest, false)?;
            plain(&self.base.join("data"), true)?;
            if exists(&lib)? {
                plain(&lib, false)?;
                let mut f = File::open(&lib)?;
                if f.metadata()?.len() < mark {
                    mark = 0;
                    tail.clear()
                }
                f.seek(SeekFrom::Start(mark))?;
                let mut buf = [0; 65536];
                let n = f.read(&mut buf)?;
                mark += n as u64;
                tail.push_str(&String::from_utf8_lossy(&buf[..n]));
                if notify.is_match(&tail) {
                    if !same(src, &dest)? {
                        return Err("目标录像丢失或内容已变化，未完成替换".into());
                    }
                    if CANCEL.load(Ordering::SeqCst) {
                        return Err("已停止等待".into());
                    }
                    self.j["confirmed"] = json!(true);
                    self.save()?;
                    return Ok(name);
                }
                if tail.len() > 8192 {
                    let mut i = tail.len() - 8192;
                    while !tail.is_char_boundary(i) {
                        i += 1
                    }
                    tail.drain(..i);
                }
            }
            if placed.elapsed() > Duration::from_secs(180) {
                return Err("未收到录像完成通知，请检查游戏相册后重试".into());
            }
            thread::sleep(Duration::from_millis(120));
        }
    }
}
fn recover_at(root: &Path, log: PathBuf) -> R<()> {
    if !exists(&log)? {
        return Ok(());
    }
    plain(&log, false)?;
    let tx = Tx::new(root, serde_json::from_slice(&fs::read(&log)?)?, log)?;
    tx.finish().map_err(|e| {
        format!("录像恢复未完成，已保留记录，请解除占用后重新进入个性化页面。{e}").into()
    })
}
pub fn recover(root: &Path) -> R<()> {
    recover_at(root, journal(root))
}
fn run_at(root: &Path, src: &Path, log: PathBuf, timeout: Duration) -> R<String> {
    recover_at(root, log.clone())?;
    let mut t = Tx::new(
        root,
        json!({"id":Uuid::new_v4().to_string(),"game":root,"had":false}),
        log.clone(),
    )?;
    crate::log("开始主页视频目录桥接");
    let result = t.prepare().and_then(|_| t.watch(src, timeout));
    if let Err(e)=&result{crate::log(&format!("录像桥接中止 {e}"));}
    recover_at(root, log).inspect_err(|e|crate::log(&format!("录像恢复失败 {e}")))?;
    crate::log("录像目录恢复完成");
    let name = result?;
    let target = t.link.join(&name);
    plain(&target, false)?;
    if !same(src, &target)? {
        return Err("原录像目录已恢复。新录像已被移除或更改，请在游戏相册确认结果。".into());
    }
    crate::log("录像完成通知与替换结果已核对");
    Ok(name)
}
pub fn run(root: &Path, src: &Path) -> R {
    crate::maintenance::check("video",root)?;
    require_video(root)?;
    CANCEL.store(false, Ordering::SeqCst);
    let name = run_at(root, src, journal(root), Duration::from_secs(900))?;
    Ok(ok(
        json!({"kind":"video","file":name,"cover":name.replace(".mp4",".jpg")}),
    ))
}

#[test]
fn video_transactions() -> R<()> {
    const NAME: &str = "mrzh-record-20261229-10-01-02.mp4";
    for mode in [
        "success", "cancel", "timeout", "crash", "foreign", "conflict", "occupied",
    ] {
        let root = Path::new(crate::ROOT).join(format!("bridge-{mode}-{}", Uuid::new_v4()));
        let base = root.join("Documents/Record");
        let link = base.join("Record");
        let swap = base.join("swap4");
        fs::create_dir_all(&link)?;
        fs::create_dir(base.join("data"))?;
        let log = root.join("tx.json");
        let src = root.join("input.mp4");
        let old = link.join("mrzh-record-20260101-00-00-00.mp4");
        create(&old, b"original")?;
        create(&src, b"replacement")?;
        let lib = base.join("data/recordlib.txt");
        let notify = json!({"filePath":format!("dir/{NAME}")}).to_string();
        create(&lib, notify.as_bytes())?;
        CANCEL.store(false, Ordering::SeqCst);
        if mode == "crash" {
            let mut t = Tx::new(
                &root,
                json!({"game":root,"id":Uuid::new_v4().to_string(),"had":false}),
                log.clone(),
            )?;
            t.prepare()?;
            create(&link.join(NAME), b"preserve")?;
            recover_at(&root, log.clone())?;
            assert_eq!(fs::read(link.join(NAME))?, b"preserve");
        } else if mode == "foreign" || mode == "occupied" {
            if mode == "foreign" {
                create(&link.join("private.txt"), b"keep")?
            } else {
                fs::create_dir(&swap)?
            }
            assert!(run_at(&root, &src, log.clone(), Duration::ZERO).is_err());
            assert!(if mode == "occupied" {
                swap.is_dir()
            } else {
                link.join("private.txt").exists()
            });
        } else if mode == "timeout" {
            assert!(run_at(&root, &src, log.clone(), Duration::ZERO)
                .unwrap_err()
                .to_string()
                .contains("超时"));
        } else {
            if mode == "conflict" {
                create(&link.join(NAME), b"older")?
            }
            let dir = link.clone();
            let writer = thread::spawn(move || {
                for _ in 0..300 {
                    if dir
                        .symlink_metadata()
                        .is_ok_and(|m| m.file_attributes() & 0x400 != 0)
                    {
                        fs::write(dir.join(NAME), vec![7; 65536]).unwrap();
                        if mode == "conflict" {
                            return;
                        }
                        for _ in 0..300 {
                            if fs::read(dir.join(NAME)).is_ok_and(|v| v == b"replacement") {
                                if mode == "cancel" {
                                    CANCEL.store(true, Ordering::SeqCst)
                                } else {
                                    OpenOptions::new()
                                        .append(true)
                                        .open(lib)
                                        .unwrap()
                                        .write_all(notify.as_bytes())
                                        .unwrap()
                                }
                                return;
                            }
                            thread::sleep(Duration::from_millis(10))
                        }
                        break;
                    }
                    thread::sleep(Duration::from_millis(10))
                }
                panic!("未投放录像")
            });
            let result = run_at(&root, &src, log.clone(), Duration::from_secs(6));
            writer.join().unwrap();
            assert_eq!(result.is_ok(), mode == "success", "{result:?}");
            let got = fs::read(link.join(NAME))?;
            match mode {
                "success" => assert_eq!(got, b"replacement"),
                "cancel" => assert_eq!(got, vec![7; 65536]),
                _ => assert_eq!(got, b"older"),
            }
        }
        plain(&link, true)?;
        assert_eq!(fs::read(old)?, b"original");
        assert!(!log.exists());
        crate::media_ui::phase("");
        if mode != "occupied" {
            assert!(!swap.exists())
        }
    }
    Ok(())
}

#[test]
fn video15_new_fever_without_image_patch()->R<()>{
    let root=Path::new(crate::ROOT).join(format!("bridge15-{}",Uuid::new_v4()));
    fixture_platform(&root,true)?;
    let docs=root.join("Documents");
    fs::write(docs.join("update.ini"),"version = 0.261223233.0")?;
    let media=docs.join("Record");let link=media.join("Record");
    fs::create_dir_all(&link)?;fs::create_dir_all(media.join("data"))?;
    assert_eq!(request(&root,"info",&V::Null)?["data"]["available"],false);
    assert_eq!(request(&root,"info",&V::Null)?["data"]["videoAvailable"],true);
    assert!(request(&root,"patchApply",&json!({"kind":"avatar"})).is_err());
    let film=root.join("sample.mp4");
    let status=Command::new(codec()).creation_flags(0x08000000).args(["-nostdin","-v","error","-f","lavfi","-i","color=blue:s=320x180:d=1","-c:v","libx264"]).arg(&film).status()?;
    assert!(status.success());
    let mut req=crate::action::prepare(film.clone(),"video",root.to_str().unwrap(),100,0)?["data"].clone();
    req["waitForNew"]=json!(true);req["confirmed"]=json!(true);
    req["videoToken"]=request(&root,"videoTarget",&req)?["data"]["token"].clone();
    let name="mrzh-record-20261230-10-15-00.mp4";
    let dest=link.join(name);
    let original=film.clone();let check=dest.clone();
    let writer=thread::spawn(move||->R<()>{
        
        for _ in 0..300{
            if link.symlink_metadata().is_ok_and(|m|m.file_attributes()&1024!=0){
                fs::write(&check,vec![4;65536])?;
                for _ in 0..300{
                    if same(&original,&check).unwrap_or(false){
                        fs::write(media.join("data/recordlib.txt"),json!({"filePath":name}).to_string())?;
                        
                        return Ok(())
                    }
                    thread::sleep(Duration::from_millis(15));
                }
                break
            }
            thread::sleep(Duration::from_millis(15));
        }
        CANCEL.store(true,Ordering::SeqCst);Err("未检测到录像投放".into())
    });
    let outcome=request(&root,"apply",&req);
    writer.join().unwrap()?;
    assert_eq!(outcome?["data"]["file"],name);
    assert!(same(&dest,&film)?);
    assert!(request(&root,"apply",&req).is_err());
    assert!(!journal(&root).exists());
    println!("15: independent video import, one-use token, directory junction, recordlib notification, restored directory and MP4 readback passed");
    Ok(())
}

