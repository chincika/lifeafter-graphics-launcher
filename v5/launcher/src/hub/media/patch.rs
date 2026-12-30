use super::*;
use crate::hub::slots;
use std::io::{Seek, SeekFrom};
const NAME: &str = "script.py314.lc.npk";
const SLOTS: [(u64, usize, u32, &str); 3] = [
    (
        367458788,
        10291,
        43179202,
        "PlayerAvatarEdit.do_change_avatar",
    ),
    (
        321052440,
        45864,
        1318259976,
        "PlayerAvatarEditCombine.do_change_avatar",
    ),
    (345729336, 94591, 3693327414, ""),
];
fn group(k: &str) -> &'static str {
    if k == "avatar" {
        "avatar"
    } else {
        "capture"
    }
}
fn ids(k: &str) -> &'static [usize] {
    if k == "avatar" {
        &[0, 1]
    } else {
        &[2]
    }
}
fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}
fn tag(s: &str) -> Vec<u8> {
    [&[211, s.len() as u8][..], s.as_bytes()].concat()
}
fn find(raw: &[u8], s: &[u8]) -> R<usize> {
    raw.windows(s.len())
        .position(|v| v == s)
        .ok_or_else(|| "脚本特征不匹配".into())
}
fn patched(slot: &[u8], i: usize) -> R<Vec<u8>> {
    let (_, len, crc, name) = SLOTS[i];
    if crc32fast::hash(slot) != crc {
        return Err("媒体模块版本不符".into());
    }
    let mut raw = slots::decode(slot)?;
    if i < 2 {
        let at = find(&raw, &tag("upload_data"))?;
        let t = tag("taken_photo_data");
        let pos = raw[..at]
            .windows(t.len())
            .rposition(|v| v == t)
            .ok_or("缺少头像字段")?;
        let qual = find(&raw, &tag(name))?;
        let mut changes = [
            (at, tag("upload_data"), tag("upload")),
            (pos, t, tag("taken_photo_path")),
            (qual, tag(name), tag(&format!("{name}     "))),
        ];
        changes.sort_by_key(|e| std::cmp::Reverse(e.0));
        for (at, old, new) in changes {
            raw.splice(at..at + old.len(), new);
        }
    } else {
        let off = find(
            &raw,
            &hex(
                "0000000000000000000056010000000000000700310b3f5500000000000000000000000000000000",
            ),
        )?
        .checked_sub(1500)
        .ok_or("拍照模块不匹配")?;
        let b = raw.get_mut(off..off + 1865).ok_or("模块长度不符")?;
        if b[1847..] != tag("on_after_capture")
            || b[1130..1132] != [122, 66]
            || b[1200..1202] != [7, 0]
        {
            return Err("拍照字段不匹配".into());
        }
        for at in [998, 1064, 1098] {
            if b[at..at + 2] != [49, 3] {
                return Err("拍照指令不匹配".into());
            }
            b[at..at + 2].copy_from_slice(&[68, 5])
        }
        b[1130..1202].copy_from_slice(&hex("310a3f470000000000000000000000000000000000005600000000000000760222002200220022002200220022002200220022002200220022002200220022002200220022002200"));
        b[1847..].copy_from_slice(&tag("capture_ovr1.jpg"))
    }
    slots::encode(&raw, len)
}
pub fn supported(root: &Path) -> bool {
    let docs = root.join("Documents");
    [root, &docs, &root.join(NAME), &docs.join(NAME)]
        .iter()
        .all(|p| {
            p.symlink_metadata()
                .is_ok_and(|m| m.file_attributes() & 1024 == 0)
        })
        && root
            .join(NAME)
            .metadata()
            .is_ok_and(|m| m.len() == 476413372)
        && docs
            .join(NAME)
            .metadata()
            .is_ok_and(|m| m.len() == 38574812)
        && fs::read_to_string(docs.join("update.ini"))
            .is_ok_and(|s| s.lines().any(|l| l.trim() == "version = 0.261215214.7"))
}
fn read(f: &mut File, i: usize) -> R<Vec<u8>> {
    let (pos, len, ..) = SLOTS[i];
    f.seek(SeekFrom::Start(pos))?;
    let mut b = vec![0; len];
    f.read_exact(&mut b)?;
    Ok(b)
}
fn backup(root: &Path, i: usize) -> PathBuf {
    profiles::native_dir(root).join(format!("module-{i}.bin"))
}
const MODULE_NAMES:[&str;3]=["ui.PanelPlayerAvatarEdit","ui.PanelPlayerAvatarEditCombine","components.avatar.CaptureComp"];
// Approved 4.1 clean.npk slots. Never trust the JSON's own hashes alone.
const ORIGINAL:[&str;3]=[
"1FD4793176697F0BF26FBE7F31CB484CD18B46EE73F35B9C4E6D30E7C8AA7E53",
"695BF7F6443EE1FF6312AEF14FC15F40581CF5AD8F1AFD159675488DC1911188",
"CEE38E9F3E18B26FC245FB46073E4EDA92B6FA7BBCFCED16B06A2DAFD1FA29D1"];
fn canonical_key(p:&Path)->String{p.to_string_lossy().replace('/',"\\").trim_start_matches(r"\\?\").trim_end_matches('\\').to_lowercase()}
fn legacy_name(root:&Path,k:&str)->String{
    use sha2::{Digest,Sha256};
    let key=Sha256::digest(canonical_key(&root.join(NAME)).as_bytes()).iter().map(|b|format!("{b:02x}")).collect::<String>();
    format!("{}-{}.json",group(k),&key[..16])
}
fn verified_legacy(root:&Path,k:&str,file:&Path)->R<Vec<(usize,Vec<u8>)>>{
    use sha2::{Digest,Sha256};
    let bad="4.1 脚本备份不匹配，已保留原文件";
    if !supported(root)||root.join("Documents/update.ini.tmp").try_exists()?{return Err(bad.into())}
    for dir in file.ancestors().skip(1){let m=dir.symlink_metadata()?;if !m.is_dir()||m.file_attributes()&1024!=0{return Err(bad.into())}}
    let m=file.symlink_metadata()?;
    if !m.is_file()||m.len()>524288||m.file_attributes()&1024!=0{return Err(bad.into())}
    let b=fs::read(file)?;
    let v:V=serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b))?;
    let ini=fs::read_to_string(root.join("Documents/update.ini"))?;
    let build=ini.trim_start_matches('\u{feff}').lines().filter_map(|s|s.split_once('=')).filter_map(|(a,b)|{
        let a=a.trim().to_lowercase();matches!(a.as_str(),"version"|"subversion").then(||format!("{a}={}",b.trim()))
    }).collect::<Vec<_>>().join("|");
    if !matches!(v["version"].as_u64(),Some(1|2)) || v["kind"]!=group(k)||v["fileLength"]!=476413372
        || canonical_key(Path::new(v["root"].as_str().ok_or(bad)?))!=canonical_key(root)
        || canonical_key(Path::new(v["package"].as_str().ok_or(bad)?))!=canonical_key(&root.join(NAME))
        || v["version"]==2 && v["build"]!=build{return Err(bad.into())}
    let a=v["modules"].as_array().ok_or(bad)?;
    if a.len()!=ids(k).len(){return Err(bad.into())}
    let mut slots=Vec::new();
    for &i in ids(k){
        let row=a.iter().find(|x|x["module"]==MODULE_NAMES[i]).ok_or(bad)?;
        let raw=STANDARD.decode(row["originalSlot"].as_str().ok_or(bad)?)?;
        if row["offset"]!=SLOTS[i].0||row["length"]!=SLOTS[i].1||raw.len()!=SLOTS[i].1
            || !row["slotSha256"].as_str().is_some_and(|s|s.eq_ignore_ascii_case(ORIGINAL[i]))
            || Sha256::digest(&raw).iter().map(|b|format!("{b:02X}")).collect::<String>()!=ORIGINAL[i]{return Err(bad.into())}
        slots.push((i,raw));
    }
    Ok(slots)
}
fn saved_slot(root:&Path,i:usize)->R<Vec<u8>>{
    let p=backup(root,i);
    if p.try_exists()?{return Ok(fs::read(p)?)}
    let k=if i==2{"photo"}else{"avatar"};
    let mut dirs=vec![root.join("个性化备份/脚本补丁")];
    if let Some(d)=profiles::installed_data(){dirs.insert(0,d.join("personal-media-v1/script-backups"))}
    for d in dirs{
        let path=d.join(legacy_name(root,k));
        if path.try_exists()?{
            return verified_legacy(root,k,&path)?.into_iter().find(|(j,_)|*j==i).map(|(_,b)|b).ok_or_else(||"缺少旧模块".into())
        }
    }
    Err("找不到对应模块的恢复备份".into())
}
fn classify(root: &Path, f: &mut File, i: usize) -> R<&'static str> {
    let b = read(f, i)?;
    if crc32fast::hash(&b) == SLOTS[i].2 {
        return Ok("original");
    }
    let old = saved_slot(root,i)?;
    if patched(&old, i)? == b {
        Ok("patched")
    } else {
        Err("未知修改".into())
    }
}
pub fn state(root: &Path, k: &str) -> String {
    if !supported(root) {
        return "missing".into();
    }
    let Ok(mut f) = File::open(root.join(NAME)) else {
        return "missing".into();
    };
    let v: Vec<_> = ids(k)
        .iter()
        .map(|&i| classify(root, &mut f, i).unwrap_or("missing"))
        .collect();
    if v.iter().all(|s| s == &v[0]) {
        v[0]
    } else if v.contains(&"missing") {
        "missing"
    } else {
        "partial"
    }
    .into()
}
pub fn info(root: &Path) -> V {
    json!({"gameRunning":monitor::occupied(),"avatar":{"state":state(root,"avatar")},"capture":{"state":state(root,"photo")}})
}
fn write(f: &mut File, ids: &[usize], data: &[Vec<u8>]) -> R<()> {
    for (&i, v) in ids.iter().zip(data) {
        f.seek(SeekFrom::Start(SLOTS[i].0))?;
        f.write_all(v)?
    }
    f.sync_all()?;
    for (&i, v) in ids.iter().zip(data) {
        if read(f, i)? != *v {
            return Err("媒体脚本回读失败".into());
        }
    }
    Ok(())
}
pub fn set(root: &Path, k: &str, enable: bool) -> R {
    if enable{crate::maintenance::check(k,root)?;}
    if enable {
        if !test(){require_supported(root)?;}
        online::require_current()?
    }
    monitor::refresh();
    if monitor::occupied() || !supported(root) || k == "video" {
        return Err("请退出游戏并确认媒体脚本版本".into());
    }
    let mut f = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(0x00200000)
        .share_mode(0)
        .open(root.join(NAME))?;
    let dir = profiles::native_dir(root);
    fs::create_dir_all(&dir)?;
    let mut old = vec![];
    let mut next = vec![];
    for &i in ids(k) {
        let s = classify(root, &mut f, i)?;
        let b = read(&mut f, i)?;
        let p = backup(root, i);
        if enable && s != "original" {
            return Err("脚本已安装或不完整".into());
        }
        if s == "original" && !p.exists() {
            create(&p, &b)?
        }
        let stock=saved_slot(root,i)?;
        if !enable && !p.try_exists()? {
            if patched(&stock,i)?!=b{return Err("旧补丁无法复现当前模块".into())}
            create(&p,&stock)?;
        }
        if crc32fast::hash(&stock) != SLOTS[i].2 || s == "original" && b != stock {
            return Err("恢复点不匹配".into());
        }
        next.push(if enable { patched(&stock, i)? } else { stock });
        old.push(b)
    }
    let journal = dir.join(format!("{}-{}.json", group(k), Uuid::new_v4()));
    create(
        &journal,
        json!({"root":root,"kind":k,"enable":enable})
            .to_string()
            .as_bytes(),
    )?;
    if let Err(e) = write(&mut f, ids(k), &next) {
        write(&mut f, ids(k), &old)?;
        return Err(e);
    }
    drop(f);
    fs::rename(&journal, journal.with_extension("verified"))?;
    Ok(json!({"state":if enable{"patched"}else{"original"}}))
}
#[test]
fn modules() -> R<()> {
    let real = Path::new(r"E:\FeverGames\mrzh");
    if !supported(real) {
        return Ok(());
    }
    let mut game = File::open(real.join(NAME))?;
    let root = Path::new(crate::ROOT).join(format!("media-{}", Uuid::new_v4()));
    let docs = root.join("Documents");
    fixture_platform(&root,true)?;
    fs::write(docs.join("update.ini"), "version = 0.261215214.7")?;
    File::create_new(docs.join(NAME))?.set_len(38574812)?;
    let mut f = File::create_new(root.join(NAME))?;
    f.set_len(476413372)?;
    for i in 0..3 {
        write(&mut f, &[i], &[read(&mut game, i)?])?
    }
    drop(f);
    assert_eq!(support(&root).0,"available");
    for k in ["avatar", "photo"] {
        assert_eq!(state(&root, k), "original");
        set(&root, k, true)?;
        assert_eq!(state(&root, k), "patched");
        let old=root.join("个性化备份/脚本补丁");
        fs::create_dir_all(&old)?;
        let mut modules=Vec::new();
        for &i in ids(k){
            let b=fs::read(backup(&root,i))?;
            modules.push(json!({"module":MODULE_NAMES[i],"offset":SLOTS[i].0,"length":SLOTS[i].1,"slotSha256":ORIGINAL[i],"originalSlot":STANDARD.encode(&b)}));
            fs::rename(backup(&root,i),old.join(format!("fixture-{i}.bak")))?;
        }
        let path=old.join(legacy_name(&root,k));
        let mut record=json!({"version":2,"package":root.join(NAME),"root":root,"fileLength":476413372,"build":"version=0.261215214.7","kind":group(k),"modules":modules});
        fs::write(&path,record.to_string())?;
        assert_eq!(state(&root,k),"patched");
        record["modules"][0]["offset"]=json!(1);
        fs::write(&path,record.to_string())?;
        assert!(set(&root,k,false).is_err());
        record["modules"][0]["offset"]=json!(SLOTS[ids(k)[0]].0);
        fs::write(&path,record.to_string())?;
        set(&root, k, false)?;
        println!("14: legacy JSON {k} restoration and incorrect offset rejection");
        assert_eq!(state(&root, k), "original")
    }
    if !monitor::occupied() {
        let r = root.to_str().unwrap();
        let image = PathBuf::from(crate::ROOT).join("installed-background.png");
        fs::create_dir_all(docs.join("g66discrete"))?;
        let old = [255, 216, 4, 255, 217];
        fs::write(root.join(CAP[0]), old)?;
        let prepared = crate::action::prepare(image.clone(), "avatar", r, 100, 0)?["data"].clone();
        let mut v = crate::action::prepared_request(prepared, 135, r)?;
        v["waitForNew"] = json!(true);
        let folder = docs.join("g66discrete");
        let target = folder.join("mrzh_camera.jpg");
        let pair = folder.join("g66discrete_mrzh_camera.jpg");
        let (raw, copy) = (target.clone(), pair.clone());
        crate::media_ui::phase("");
        let writer = thread::spawn(move || {
            for _ in 0..150 {
                if crate::media_ui::stoppable() {
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            fs::write(raw, old).unwrap();
            fs::write(copy, old).unwrap();
        });
        let row = request(&root, "apply", &v)?["data"].clone();
        writer.join().unwrap();
        assert_eq!(state(&root, "avatar"), "patched");
        assert!(!camera_marker(&root).exists());
        assert!(same(&target, &source(v["id"].as_str().unwrap(), "avatar"))?);
        assert!(same(&pair, &target)?);
        request(&root, "restore", &json!({"id":row["id"],"confirmed":true}))?;
        assert_eq!(state(&root, "avatar"), "original");
        assert_eq!(fs::read(target)?, old);
        assert_eq!(fs::read(pair)?, old);
        println!("avatar camera wait, paired write and script restoration verified");
        background_write_fixture(&root, &image)?;
        for k in ["photo", "camp"] {
            let input = crate::action::prepare(image.clone(), k, r, 100, 0)?["data"].clone();
            assert!(crate::action::prepared_request(input.clone(), 137, "wrong").is_err());
            let v = crate::action::prepared_request(input, 137, r)?;
            let mut mismatch = v.clone();
            mismatch["expectedRoot"] = json!("wrong");
            assert!(request(&root, "apply", &mismatch).is_err());
            let row = request(&root, "apply", &v)?["data"].clone();
            assert_eq!(state(&root, k), "patched");
            for file in CAP {
                assert!(same(
                    &source(v["id"].as_str().unwrap(), k),
                    &root.join(file)
                )?);
            }
            assert_eq!(
                request(&root, "restore", &json!({"id":row["id"],"confirmed":true}))?["data"]
                    ["restored"],
                true
            );
            assert_eq!(state(&root, k), "original");
            assert_eq!(fs::read(root.join(CAP[0]))?, old);
            println!("{k} 137% applied, verified 3 copies and restored");
        }
    }
    Ok(())
}

#[cfg(test)]
fn background_write_fixture(root: &Path, image: &Path) -> R<()> {
    let r = root.to_str().unwrap();
    let input = crate::action::prepare(image.to_owned(), "photo", r, 100, 0)?["data"].clone();
    let v = crate::action::prepared_request(input, 100, r)?;
    let config = root.join("Documents/configs");
    fs::create_dir_all(&config)?;
    if !config.join("pcconfig").exists(){create(&config.join("pcconfig"),b"{}")?;}
    let spawn = |name: &str| -> R<std::process::Child> {
        let exe = root.join(name);
        // This is the isolated fixture root created by modules(), not a real install.
        if !exe.exists() || exe.metadata()?.len()==7 {
            fs::copy(Path::new(crate::ROOT).join("stub.exe"), &exe)?;
        }
        Ok(Command::new(exe)
            .current_dir(root)
            .creation_flags(0x08000000)
            .spawn()?)
    };
    let before = fs::read(root.join(CAP[0]))?;
    let launch = || {
        let game = root.to_path_buf();
        let args = v.clone();
        thread::spawn(move || request(&game, "apply", &args))
    };
    let wait = || {
        for _ in 0..100 {
            if WAIT.load(Ordering::SeqCst) && crate::media_ui::waiting() {
                return;
            }
            thread::sleep(Duration::from_millis(20))
        }
        panic!("未检测到后台等待")
    };
    let mut launcher = spawn("mrzh_launcher.exe")?;
    let mut first = spawn("lifeafter.exe")?;
    let mut second = spawn("mingrizhihou.exe")?;
    let cancelled = launch();
    wait();
    request(root, "cancelWait", &json!({}))?;
    assert!(cancelled
        .join()
        .unwrap()
        .unwrap_err()
        .to_string()
        .contains("停止等待"));
    assert!(
        launcher.try_wait()?.is_none()
            && first.try_wait()?.is_none()
            && second.try_wait()?.is_none()
    );
    assert_eq!(state(root, "photo"), "original");
    assert_eq!(fs::read(root.join(CAP[0]))?, before);
    assert!(rows(root)?.is_empty());
    assert!(ensure_ready(root, true,"avatar").is_err());
    println!("cancel leaves clients, scripts, images and records untouched; restart blocks write");
    let job = launch();
    wait();
    for child in [&mut first, &mut second] {
        child.kill()?;
        child.wait()?;
        thread::sleep(Duration::from_millis(520));
        assert!(!job.is_finished());
        assert!(WAIT.load(Ordering::SeqCst));
        assert_eq!(state(root, "photo"), "original");
        assert_eq!(fs::read(root.join(CAP[0]))?, before);
        assert!(rows(root)?.is_empty())
    }
    launcher.kill()?;
    launcher.wait()?;
    thread::sleep(Duration::from_millis(140));
    let mut handoff = spawn("lifeafter.exe")?;
    thread::sleep(Duration::from_millis(940));
    assert!(!job.is_finished());
    assert_eq!(state(root, "photo"), "original");
    assert!(rows(root)?.is_empty());
    assert_eq!(fs::read(root.join(CAP[0]))?, before);
    handoff.kill()?;
    handoff.wait()?;
    println!("short launcher-to-client gap did not trigger a write");
    for _ in 0..100 {
        if job.is_finished() {
            break;
        }
        thread::sleep(Duration::from_millis(50))
    }
    if !job.is_finished() {
        CANCEL.store(true, Ordering::SeqCst);
        panic!("最后一个进程退出后未自动继续")
    }
    let row = job.join().unwrap()?["data"].clone();
    assert_eq!(state(root, "photo"), "patched");
    for file in CAP {
        assert!(same(
            &source(v["id"].as_str().unwrap(), "photo"),
            &root.join(file)
        )?)
    }

    assert!(request(root, "apply", &v)
        .unwrap_err()
        .to_string()
        .contains("上一轮图片"));
    let mut restarted = spawn("lifeafter.exe")?;
    assert!(ensure_ready(root, true,"avatar").is_err());
    let challenge = request(root, "restore", &json!({"id":row["id"],"confirmed":true}))?;
    assert_eq!(challenge["data"]["needsExit"], true);
    let res = request(
        root,
        "restore",
        &json!({"id":row["id"],"confirmed":true,"closeToken":challenge["data"]["token"],"waitForExitOnly":true}),
    )?;
    assert_eq!(res["data"]["deferred"], true);
    assert!(restarted.try_wait()?.is_none());
    assert_eq!(state(root, "photo"), "patched");
    restarted.kill()?;
    restarted.wait()?;
    assert!(resume_root(root)?);
    assert_eq!(state(root, "photo"), "original");
    assert_eq!(fs::read(root.join(CAP[0]))?, before);
    assert!(rows(root)?.is_empty());
    println!("two clients and launcher: partial exits blocked; last exit auto-applied 3 files; deferred restore completed");
    Ok(())
}
