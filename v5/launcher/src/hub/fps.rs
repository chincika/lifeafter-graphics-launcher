use super::*;
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
};
const FILE: &str = "script.py314.lc.npk";
const LEN: [usize; 2] = [112811, 164405];
const STOCK: [&str; 2] = [
    "74e8d24b98cfc50d12211a48d71efbfabfd99281369c3f859645db3202ee3528",
    "310c3a0d9fc96ea1b16f160b0378a0c00b335f894ebab00a0a443368772de8a8",
];
const EXTRA: [&str; 2] = [
    "f868245a7659db9eec4a77c220e6c59647a3a07cade96cd25e452294f396c9d0",
    "fe80bb5e7387bc0697b1e4421cc9b34d25c4602f406ab5101e3ba608d4f0a2d6",
];
const DELTA:u64=121647896;
const DEC4:[u64;2]=[306229944,306350788];
const DEC_STOCK:[&str;2]=["d431503e9d74334fd4100a4e67f4f736e1dd21987e6f51d639a54d3faf06e366","5f5e31099ae72ffd101b8aa0775f81c2a9421edaf86854ee7e461b0ce3c61e2d"];
const DEC_OLD:[&str;2]=["258a1b7d639a1c9ef25ac1374229bbddd27625f1d46c94d83c1b96df8a4a9d69","1c09773032a38f208262a122de444ccc4163460aaa7674f11f35965c9a9a6f65"];
const DELTA_STOCK:[&str;2]=["bf5697b23c285e1727656cb8b29aa6af117c6e43e0202219af716bf39dc606e9","7758d6d5acaf34e2174ffac367057c03a9267466a81c5efd221d98ea1552af05"];
const DELTA_HIGH:[&str;2]=["56328f06dfe80dc5c53cd4c6404fb6dc54bccb9aae8ea0fb3fa7fafb28481951","bbb5ba92d9c4400d05d654c1e9fbf7d2ff7e66f5fa784640d4fd9ad7363a60fb"];
impl Layout{
    fn sizes(&self)->[usize;2]{match self.length{DELTA=>[113542,164550],306229944|306350788=>[112047,164991],_=>LEN}}
    fn hashes(&self,high:bool)->[&'static str;2]{
        match (self.length,high){
            (DELTA,true)=>DELTA_HIGH,(DELTA,false)=>DELTA_STOCK,
            (306229944|306350788,false)=>DEC_STOCK,(306229944,true)=>DEC_OLD,
            (306350788,true)=>["",""],
            (_,true)=>EXTRA,(_,false)=>STOCK,
        }
    }
    fn folder(&self,root:&Path)->PathBuf{
        let base=profiles::native_dir(root);
        match self.length{476413372=>base,n=>base.join(format!("layout-{n}"))}
    }
}
struct Layout {
    path: PathBuf,
    offset: [u64; 2],
    length: u64,
    fever: bool,
}
fn layout(root: &Path) -> R<Layout> {
    let docs = root.join("Documents");
    let version = fs::read_to_string(docs.join("update.ini"))?;
    let v = version.lines().find_map(|s| {
        s.split_once('=')
            .filter(|(k, _)| k.trim() == "version")
            .map(|(_, v)| v.trim())
    });
    let l = match v {
        Some("0.261223233.0") if docs.join(FILE).metadata()?.len()==DELTA && root.join(FILE).metadata()?.len()==476413372 &&
            !docs.join("script.py3.npk").try_exists()? && !root.join("script.py3.npk").try_exists()? =>{
            let mut base=File::open(root.join(FILE))?;
            let full=Layout{path:root.join(FILE),offset:[395346720,423363816],length:476413372,fever:true};
            if full.path.symlink_metadata()?.file_attributes()&1024!=0 || classify(&full,&slots(&mut base,&full)?)!="official"{return Err("完整包仍有旧修改或不匹配，请先恢复原版".into())}
            Layout{path:docs.join(FILE),offset:[43884224,48865308],length:DELTA,fever:true}
        }
        Some("0.261202161.3")=>{
            let path=docs.join(FILE);let length=path.metadata()?.len();
            let offset=match length{306229944=>[208866464,243620244],306350788=>[208165536,241547004],_=>return Err("历史版本包体未匹配，禁止写入".into())};
            Layout{path,offset,length,fever:false}
        }
        Some("0.261215214.7")
            if docs.join(FILE).metadata()?.len() == 38574812
                && !docs.join("script.py3.npk").exists() =>
        {
            Layout {
                path: root.join(FILE),
                offset: [395346720, 423363816],
                length: 476413372,
                fever: true,
            }
        }
        Some("0.261118203.1") if docs.join("script.py3.npk").is_file() => Layout {
            path: docs.join(FILE),
            offset: [285235412, 292410896],
            length: 378438848,
            fever: false,
        },
        _ => return Err("当前版本未匹配已验证的帧率模块，需先完成适配".into()),
    };
    for p in [root, &docs, &l.path] {
        if p.symlink_metadata()?.file_attributes() & 1024 != 0 {
            return Err("包体路径为重解析点".into());
        }
    }
    Ok(l)
}
fn valid(l:&Layout,b: &[u8], i: usize, high: bool) -> bool {
    b.len() == l.sizes()[i]
        && Sha256::digest(b)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            == l.hashes(high)[i]
}
fn slots(f: &mut File, l: &Layout) -> R<Vec<Vec<u8>>> {
    if f.metadata()?.len() != l.length {
        return Err("包体长度变化".into());
    }
    let mut v = vec![];
    for i in 0..2 {
        f.seek(SeekFrom::Start(l.offset[i]))?;
        let mut b = vec![0; l.sizes()[i]];
        f.read_exact(&mut b)?;
        v.push(b)
    }
    Ok(v)
}
fn classify(l:&Layout,b: &[Vec<u8>]) -> &'static str {
    if (0..2).all(|i| valid(&l,&b[i], i, true)) {
        "native"
    } else if (0..2).all(|i| valid(&l,&b[i], i, false)) {
        "official"
    } else {
        "partial"
    }
}
fn classify_file(f:&mut File,l:&Layout,b:&[Vec<u8>])->R<&'static str>{
    let state=classify(l,b);
    if l.length!=306350788 || state=="official"{return Ok(state)}
    // The fixed-layout legacy snapshot was recorded with an entire-package
    // identity only. A similar-looking module is insufficient to permit repair.
    f.seek(SeekFrom::Start(0))?;
    let mut h=Sha256::new();let mut buf=vec![0u8;1024*1024];
    loop{let n=f.read(&mut buf)?;if n==0{break}h.update(&buf[..n])}
    let id=h.finalize().iter().map(|b|format!("{b:02x}")).collect::<String>();
    Ok(if id=="b0232feeb8f810f790b797438ff87f74f589b11183180cd0afae8c98d17dea58"{"native"}else{"partial"})
}
fn target(l:&Layout,root: &Path, high: bool) -> R<Vec<Vec<u8>>> {
    let local = l.folder(root).join(if high { "native" } else { "official" });
    let mut dirs = vec![local];
    if !high {
        if let Some(d) = profiles::installed_native(root) {
            dirs.extend(fs::read_dir(d)?.flatten().map(|e| e.path()))
        }
    }
    for dir in dirs {
        let mut out = vec![];
        for i in 0..2 {
            let p = dir.join(format!("original-{i}.bin"));
            if p.metadata().map(|m| m.len()).ok() != Some(l.sizes()[i] as u64) {
                break;
            }
            let b = fs::read(p)?;
            if !valid(l,&b, i, high) {
                break;
            }
            out.push(b)
        }
        if out.len() == 2 {
            return Ok(out);
        }
    }
    Err("没有与当前模块完全匹配的备份".into())
}
pub fn warning_seen(root:&str,message:&str)->bool{
    static SEEN:std::sync::Mutex<Vec<(String,String)>>=std::sync::Mutex::new(Vec::new());
    let mut seen=SEEN.lock().unwrap();
    let entry=(root.to_owned(),message.to_owned());
    if seen.contains(&entry){return true}seen.push(entry);false
}
pub fn status(root: &Path) -> R {
    let l = layout(root)?;
    let mut file=File::open(&l.path)?;
    let b = slots(&mut file, &l)?;
    let state = classify_file(&mut file,&l,&b)?;
    let can = if state=="official"{l.fever}else if l.length==306350788&&state=="native"{target(&l,root,false).is_ok()}else{target(&l,root, false).is_ok()
                && (0..2).all(|i| valid(&l,&b[i], i, true) || valid(&l,&b[i], i, false))};
    let pending = root.join("Documents/update.ini.tmp").try_exists()?;
    let legacy=DEC4.contains(&l.length);
    let repair=state=="partial"&&!can;
    let folder=l.folder(root);
    let follow=state=="official"&&l.fever&&profiles::native_dir(root).join("official").is_dir() && !folder.join("official").is_dir();
    let warning=if pending{"游戏正在更新，请先完成更新并重新检查。"}
        else if legacy && state!="official"{"检测到旧高帧模块，可能导致启动黑屏。请先退出游戏并恢复官方档位，再检查游戏更新。"}
        else if repair{"游戏模块已变化或备份缺失。请使用游戏官方修复，不要直接套用其他包体的备份。"}
        else if follow{"游戏已更新，原高帧修改未自动应用。请先正常启动游戏，再按需手动启用当前已审核版本。"}
        else{""};
    let message = match state {
        "native" if legacy=>"旧高帧可能导致黑屏，请先恢复官方档位",
        "native" => "已识别游戏内高帧与 5 FPS 档位",
        "official" if can => "当前版本可启用游戏内档位",
        "official" => "官方帧率。当前版本未适配首次安装",
        _ => "模块不一致，请先修复游戏",
    };
    Ok(
        json!({"ok":true,"state":state,"needsOfficialRepair":repair,"backupDirectory":folder,"legacyRepair":legacy&&state!="official","followAvailable":follow,"warning":warning,"root":root,"idleFrameAvailable":l.fever&&state=="native","gameRunning":monitor::occupied(),"updatePending":pending,"restoreAvailable":state!="official"&&can,"applyAvailable":state=="official"&&can,"message":message}),
    )
}
fn write_slots(f: &mut File, l: &Layout, data: &[Vec<u8>]) -> R<()> {
    for i in 0..2 {
        f.seek(SeekFrom::Start(l.offset[i]))?;
        f.write_all(&data[i])?
    }
    f.sync_all()?;
    if slots(f, l)? != data {
        return Err("帧率模块回读失败".into());
    }
    Ok(())
}
// Only close an exact restore intent once both actual slots and frame have been verified.
fn reconcile_restore(root:&Path,d:&Path,length:u64)->R<()> {
    let bytes=fs::read(root.join("Documents/configs/qualityconfig"))?;
    let q:V=serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))?;
    if !q["frame"].as_u64().is_some_and(|f|f<7){return Err("恢复后配置未核实".into())}
    for item in fs::read_dir(d)? {
        let path=item?.path();
        if path.extension().is_none_or(|s|s!="json") || !path.file_stem().and_then(|s|s.to_str()).is_some_and(|s|uuid::Uuid::parse_str(s).is_ok_and(|id|id.to_string()==s)){continue}
        let meta=path.symlink_metadata()?;
        if !meta.is_file()||meta.file_attributes()&1024!=0||meta.len()>65536{continue}
        let mut f=OpenOptions::new().read(true).append(true).share_mode(0).custom_flags(0x00200000).open(path)?;
        let mut raw=String::new();f.read_to_string(&mut raw)?;
        let Ok(v)=serde_json::from_str::<V>(&raw) else{continue};
        let matches=["native","partial"].iter().any(|before|{
            let mut expected=json!({"root":root,"before":before,"target":"official","phase":"prepared"});
            if length==476413372 && v==expected{return true}
            expected["layout"]=json!(length);v==expected
        });
        if matches{
            if !raw.ends_with('\n'){writeln!(f)?}
            writeln!(f,"{}",json!({"phase":"verified","outcome":"confirmed_on_retry"}))?;f.sync_all()?;
        }
    }
    Ok(())
}
fn change(root: &Path, high: bool) -> R {
    if high{crate::maintenance::check("fps",root)?;}
    monitor::refresh();
    let v = status(root)?;
    if v["gameRunning"] == true
        || v["updatePending"] == true
        || v[if high {
            "applyAvailable"
        } else {
            "restoreAvailable"
        }] != true
    {
        return Err("当前无法安全修改，请关闭游戏并确认备份与版本".into());
    }
    let l = layout(root)?;

    let mut f = OpenOptions::new()
        .read(true)
        .write(true)
        .share_mode(0)
        .custom_flags(0x00200000)
        .open(&l.path)?;
    let before = slots(&mut f, &l)?;
    let state = classify_file(&mut f,&l,&before)?;
    if high&&!l.fever{return Err("此历史包体只开放恢复".into())}
    if state != v["state"] || root.join("Documents/update.ini.tmp").try_exists()? ||
        !(l.length==306350788&&state=="native") && (0..2).any(|i|!valid(&l,&before[i],i,true)&&!valid(&l,&before[i],i,false)) {
        return Err("包体已改变".into());
    }
    let d = profiles::native_dir(root);
    let next = if high {
        generate(&l,&before)?
    } else {
        target(&l,root, false)?
    };
    let backup = l.folder(root).join(if state == "partial" {
        uuid::Uuid::new_v4().to_string()
    } else {
        state.into()
    });
    fs::create_dir_all(&backup)?;
    for (i, b) in before.iter().enumerate() {
        let p = backup.join(format!("original-{i}.bin"));
        if !p.exists() {
            let mut file = File::create_new(&p)?;
            file.write_all(b)?;
            file.sync_all()?
        }
        if fs::read(p)? != *b {
            return Err("恢复点冲突".into());
        }
    }
    // Repair uses its own transaction. Start the package journal only after success.
    if !high { profiles::repair_frame(root)?; }
    if root.join("Documents/update.ini.tmp").try_exists()? {return Err("游戏正在更新，已停止写入".into())}
    let journal = d.join(format!("{}.json", uuid::Uuid::new_v4()));
    let mut log = File::create_new(&journal)?;
    writeln!(
        log,
        "{}",
        json!({"root":root,"before":state,"target":classify(&l,&next),"phase":"prepared","layout":l.length})
    )?;
    log.sync_all()?;
    if let Err(e) = write_slots(&mut f, &l, &next) {
        write_slots(&mut f, &l, &before).map_err(|_| "回滚失败，请勿启动游戏，保留备份")?;
        writeln!(log,"{}",json!({"phase":"verified","outcome":"rolledback","state":state}))?;
        log.sync_all()?;
        return Err(e);
    }
    writeln!(log, "{}", json!({"phase":"verified"}))?;
    log.sync_all()?;
    drop(log);
    if !high && classify(&l,&next)=="official" {
        reconcile_restore(root,&d,l.length)?;
    }
    drop(f);
    Ok(ok(status(root)?))
}
pub(super) fn request(root: &Path, op: &str, x: &V) -> R {
    const TERMS: &str = "2026-10-06-v1";
    match op {
        "getFpsConsent" => Ok(ok(json!({"accepted":prefs()["fpsTerms"]==TERMS}))),
        "acceptFpsConsent" if x == TERMS => {
            put("fpsTerms", x.clone())?;
            Ok(ok(json!({"accepted":true})))
        }
        "openNativeFpsBackups" => {
            let d = layout(root).map(|l|l.folder(root)).unwrap_or_else(|_|profiles::native_dir(root));
            fs::create_dir_all(&d)?;
            open(d.to_str().unwrap())
        }
        "applyNativeFps" if prefs()["fpsTerms"] == TERMS => {
            online::authorize()?;
            change(root, true)
        }
        "restoreNativeFps" => change(root, false),
        "repairNativeFpsStartup" => {
            monitor::refresh();
            let s = status(root)?;
            if s["gameRunning"] == true || s["updatePending"] == true {
                return Err("请先退出游戏及更新器".into());
            }
            if s["state"] == "partial" || s["state"]=="native" {
                return change(root, false);
            }
            let text = profiles::repair_frame(root)?;
            let d=profiles::native_dir(root);
            if d.is_dir() && status(root)?["state"]=="official" {reconcile_restore(root,&d,layout(root)?.length)?;}
            Ok(ok(json!({"message":text})))
        }
        _ => Err("需要确认免责声明或当前功能尚未适配".into()),
    }
}

fn generate(l:&Layout,stock: &[Vec<u8>]) -> R<Vec<Vec<u8>>> {
    if classify(l,stock) != "official" {
        return Err("模块未匹配原始版本".into());
    }
    let edits: [Vec<(usize, u8)>; 2] =
        serde_json::from_str(if l.length==DELTA{include_str!("delta-261223233.json")}else{include_str!("fever-261215214-7.json")})?;
    let mut out = vec![];
    for i in 0..2 {
        let mut b = super::slots::decode(&stock[i])?;
        for &(at, value) in &edits[i] {
            *b.get_mut(at).ok_or("适配数据越界")? = value
        }
        let new = super::slots::encode(&b, l.sizes()[i])?;
        if !valid(l,&new, i, true) {
            return Err("生成结果与审查样本不符".into());
        }
        out.push(new)
    }
    Ok(out)
}
#[test]
fn roundtrip() -> R<()> {
    let root = Path::new(crate::ROOT).join(format!("fps-{}", uuid::Uuid::new_v4()));
    let docs = root.join("Documents");
    let cfg = docs.join("configs");
    fs::create_dir_all(&cfg)?;
    let Some(base)=std::env::var_os("LA14_DELTA") else{return Ok(())};
    let game=PathBuf::from(base).join("game");
    fs::write(docs.join("update.ini"), "version = 0.261215214.7")?;
    File::create_new(docs.join(FILE))?.set_len(38574812)?;
    let mut f = File::create_new(root.join(FILE))?;
    f.set_len(476413372)?;
    let l = layout(&root)?;
    let orig=slots(&mut File::open(game.join(FILE))?,&l)?;
    write_slots(&mut f, &l, &orig)?;
    drop(f);
    fs::write(cfg.join("pcconfig"), "{}")?;
    fs::write(cfg.join("qualityconfig"), r#"{"frame":11,"other":8}"#)?;
    assert_eq!(change(&root, true)?["data"]["state"], "native");
    let mut f = OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join(FILE))?;
    let mut b = slots(&mut f, &l)?;
    b[1] = orig[1].clone();
    write_slots(&mut f, &l, &b)?;
    drop(f);
    assert_eq!(status(&root)?["state"], "partial");
    let orphan=profiles::native_dir(&root).join(format!("{}.json",uuid::Uuid::new_v4()));
    fs::write(&orphan,json!({"root":root,"before":"partial","target":"official","phase":"prepared"}).to_string())?;
    assert!(super::upgrade_data09::native_root(&profiles::native_dir(&root)).is_err());
    let locked=OpenOptions::new().read(true).share_mode(0).open(cfg.join("qualityconfig"))?;
    assert!(change(&root,false).is_err());
    drop(locked);
    assert_eq!(change(&root, false)?["data"]["state"], "official");
    assert_eq!(
        serde_json::from_slice::<V>(&fs::read(cfg.join("qualityconfig"))?)?,
        json!({"frame":4,"other":8})
    );
    assert_eq!(slots(&mut File::open(root.join(FILE))?, &l)?, orig);
    super::upgrade_data09::native_root(&profiles::native_dir(&root))?;
    assert!(fs::read_to_string(orphan)?.contains("confirmed_on_retry"));
    println!("14: locked restore retry returned official with verified journal");
    assert_eq!(change(&root,true)?["data"]["applyAvailable"],false);
    assert!(change(&root,true).is_err());
    assert_eq!(request(&root,"repairNativeFpsStartup",&V::Null)?["data"]["applyAvailable"],true);
    assert_eq!(change(&root,true)?["data"]["state"],"native");
    assert_eq!(change(&root,false)?["data"]["applyAvailable"],true);
    println!("duplicate blocked, re-enable after repair and restore verified");
    Ok(())
}
#[test]
fn reviewed_delta14()->R<()>{
    let Some(base)=std::env::var_os("LA14_DELTA") else{return Ok(())};
    let base=PathBuf::from(base);
    let root=base.join("game");
    if !root.starts_with(crate::ROOT)||root.file_name().unwrap()!="game"{return Err("测试目录不匹配".into())}
    let l=layout(&root)?;
    let read=|p:&Path|slots(&mut File::open(p)?,&l);
    let stock=read(&l.path)?;
    let high=read(&base.join("verified-delta.npk"))?;
    assert_eq!(classify(&l,&stock),"official");assert_eq!(classify(&l,&high),"native");
    let new=generate(&l,&stock)?;
    assert!(new==high);
    assert_eq!(change(&root,true)?["data"]["state"],"native");
    assert!(read(&l.path)?==high);
    assert_eq!(change(&root,false)?["data"]["state"],"official");
    assert!(read(&l.path)?==stock);
    println!("14: 261223233.0 two slots match V4.1 apply and recovery");
    Ok(())
}

#[test]
fn historical_restore14()->R<()>{
    let Some(base)=std::env::var_os("LA14_HISTORY") else{return Ok(())};
    let base=PathBuf::from(base);
    let root=std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let docs=root.join("Documents");
    fs::create_dir_all(docs.join("configs"))?;
    fs::write(docs.join("update.ini"),"version = 0.261202161.3")?;
    fs::write(docs.join("configs/qualityconfig"),r#"{"frame":11,"other":8}"#)?;
    fs::write(docs.join("configs/pcconfig"),"{}")?;
    let mut f=File::create_new(docs.join(FILE))?;
    f.set_len(306229944)?;
    let l=layout(&root)?;
    let high=slots(&mut File::open(base.join("script.py314.lc.npk.before"))?,&l)?;
    assert_eq!(classify(&l,&high),"native");
    write_slots(&mut f,&l,&high)?;drop(f);
    assert_eq!(status(&root)?["restoreAvailable"],false);
    let dir=l.folder(&root).join("official");
    fs::create_dir_all(&dir)?;
    for i in 0..2{let name=format!("original-{i}.bin");fs::copy(base.join(&name),dir.join(name))?;}
    assert_eq!(change(&root,false)?["data"]["state"],"official");
    assert!(change(&root,true).is_err());
    println!("14: 261202161.3 legacy slots restored, missing backup and reapply blocked");
    Ok(())
}
