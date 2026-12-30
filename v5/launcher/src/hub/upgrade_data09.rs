//! Conservative, read-only check before handing off the live installation to Setup.
use super::*;
use std::{io::{ErrorKind,Read},os::windows::fs::MetadataExt};
const BLOCK:&str="有未完成或无法核实的帧率、媒体或脚本事务。请先在当前版本处理恢复记录后重试；不会自动删除记录。";
type Check<T=()> = Result<T,String>;
fn meta(p:&Path)->Check<Option<fs::Metadata>>{
    match fs::symlink_metadata(p){
        Ok(m) if m.file_attributes()&0x400!=0=>Err(BLOCK.into()),
        Ok(m)=>Ok(Some(m)),
        Err(e) if e.kind()==ErrorKind::NotFound=>Ok(None),
        Err(_)=>Err(BLOCK.into())
    }
}
fn safe_tree(p:&Path,depth:usize,count:&mut usize)->Check{
    if depth>10||*count>100_000{return Err(BLOCK.into());}
    let Some(m)=meta(p)? else{return Err(BLOCK.into())};
    *count+=1;
    if m.is_dir(){
        for child in fs::read_dir(p).map_err(|_|BLOCK)?{safe_tree(&child.map_err(|_|BLOCK)?.path(),depth+1,count)?;}
    }else if !m.is_file(){return Err(BLOCK.into())}
    Ok(())
}
fn read_small(p:&Path,limit:u64)->Check<Vec<u8>>{
    let m=meta(p)?.ok_or(BLOCK)?;
    if !m.is_file()||m.len()>limit{return Err(BLOCK.into())}
    let mut bytes=Vec::new();
    fs::File::open(p).map_err(|_|BLOCK)?.take(limit+1).read_to_end(&mut bytes).map_err(|_|BLOCK)?;
    if bytes.len()as u64>limit{return Err(BLOCK.into())}Ok(bytes)
}
fn uuid(s:&str)->bool{uuid::Uuid::parse_str(s).is_ok_and(|u|u.to_string()==s)}
fn read_record(p:&Path)->Check<V>{serde_json::from_slice(&read_small(p,65536)?).map_err(|_|BLOCK.into())}
fn root_id(game:&str)->Option<String>{
    use sha2::{Digest,Sha256};
    let units=game.as_bytes();
    if units.len()<3||!units[0].is_ascii_alphabetic()||units[1]!=b':'||!matches!(units[2],b'\\'|b'/')||Path::new(game).components().any(|c|matches!(c,std::path::Component::ParentDir)){return None;}
    Some(Sha256::digest(game.trim_end_matches('\\').to_lowercase().as_bytes()).iter().take(12).map(|b|format!("{b:02x}")).collect())
}
fn media_records(root:&Path)->Check{
    let p=root.join("media");
    let Some(m)=meta(&p)? else{return Ok(())};
    if !m.is_dir(){return Err(BLOCK.into());}
    for item in fs::read_dir(&p).map_err(|_|BLOCK)?{
        let e=item.map_err(|_|BLOCK)?;let d=e.path();let name=e.file_name();let n=name.to_str().ok_or(BLOCK)?;
        if !uuid(n)||!meta(&d)?.is_some_and(|m|m.is_dir()){return Err(BLOCK.into());}
        let r=read_record(&d.join("record.json"))?;
        if r["id"]!=n || !r["game"].as_str().and_then(root_id).is_some_and(|x|root.file_name().is_some_and(|n|n==x.as_str())) || !matches!(r["kind"].as_str(),Some("avatar"|"photo"|"camp"|"video")){return Err(BLOCK.into());}
        if read_small(&d.join("done"),64)?!=b"restored"{return Err(BLOCK.into());}
    }
    Ok(())
}
pub(super) fn native_root(path:&Path)->Check{
    for n in ["video-swap.json","camera-pending.json"]{if meta(&path.join(n))?.is_some(){return Err(BLOCK.into());}}
    media_records(path)?;
    // Media patch writes use a .json journal until verified. FPS journals retain
    // a JSONL "prepared" + "verified" history; archived successful writes are fine.
    for item in fs::read_dir(path).map_err(|_|BLOCK)?{
        let e=item.map_err(|_|BLOCK)?;let p=e.path();let name=e.file_name();let n=name.to_str().ok_or(BLOCK)?;
        if let Some(stem)=n.strip_suffix(".json"){
            if ["avatar-","capture-"].iter().any(|prefix|stem.strip_prefix(prefix).is_some_and(uuid)){return Err(BLOCK.into());}
            if uuid(stem){
                let data=read_small(&p,65536)?;
                let text=std::str::from_utf8(&data).map_err(|_|BLOCK)?;
                let mut rows=text.lines();
                let prepared:V=serde_json::from_str(rows.next().ok_or(BLOCK)?).map_err(|_|BLOCK)?;
                let verified:V=serde_json::from_str(rows.next().ok_or(BLOCK)?).map_err(|_|BLOCK)?;
                if prepared["phase"]!="prepared"||!prepared["root"].is_string()||verified["phase"]!="verified"||rows.any(|l|!l.trim().is_empty()){return Err(BLOCK.into());}
            }else{
                // No recognized active journal schema can be assumed safe.
                return Err(BLOCK.into());
            }
        }
    }
    Ok(())
}
pub(super) fn inspect(data:&Path)->Check{
    if !data.is_absolute(){return Err(BLOCK.into())}
    for a in data.ancestors(){if meta(a)?.is_some_and(|m|!m.is_dir()){return Err(BLOCK.into());}}
    let profiles=data.join("profiles");
    if let Some(m)=meta(&profiles)? {
        const WAIT:&str="画质配置存在待恢复记录或无法读取。请在对应游戏目录完成配置恢复后重试。";
        if !m.is_dir(){return Err(WAIT.into())}
        for root in fs::read_dir(profiles).map_err(|_|WAIT)? {
            let dir=root.map_err(|_|WAIT)?.path();
            if !meta(&dir)?.is_some_and(|m|m.is_dir()){return Err(WAIT.into())}
            for entry in fs::read_dir(dir).map_err(|_|WAIT)? {
                let file=entry.map_err(|_|WAIT)?.path();
                if file.file_name().and_then(|s|s.to_str()).ok_or(WAIT)?.to_ascii_lowercase().ends_with(".pending"){return Err(WAIT.into())}
            }
        }
    }
    let native=data.join("native");
    let Some(m)=meta(&native)? else{return Ok(())};
    if !m.is_dir(){return Err(BLOCK.into());}
    safe_tree(&native,0,&mut 0)?;
    for item in fs::read_dir(&native).map_err(|_|BLOCK)?{
        let e=item.map_err(|_|BLOCK)?;let p=e.path();
        let n=e.file_name();let n=n.to_str().ok_or(BLOCK)?;
        // This location is exclusively the per-root transaction namespace.
        if n.len()!=24 || !n.bytes().all(|b|b.is_ascii_digit()||matches!(b,b'a'..=b'f')) || !meta(&p)?.is_some_and(|m|m.is_dir()){return Err(BLOCK.into());}
        native_root(&p)?;
    }
    Ok(())
}
#[test]
fn upgrade09_all_roots_and_pending(){
    let base=Path::new(crate::ROOT).join(format!("ug-{}",uuid::Uuid::new_v4()));
    let p=base.join("native").join(root_id(r"C:\fixture").unwrap());
    fs::create_dir_all(p.join("official")).unwrap();
    fs::write(p.join("official/original-0.bin"),b"archive").unwrap();
    assert!(inspect(&base).is_ok());
    for n in ["camera-pending.json","video-swap.json"]{
        let f=p.join(n);fs::write(&f,b"{}").unwrap();assert!(inspect(&base).is_err());fs::remove_file(f).unwrap();
    }
    let id=uuid::Uuid::new_v4().to_string();let d=p.join("media").join(&id);fs::create_dir_all(&d).unwrap();
    assert!(inspect(&base).is_err());let rec=json!({"id":id,"kind":"photo","game":"C:\\fixture"}).to_string();
    fs::write(d.join("record.json"),&rec).unwrap();assert!(inspect(&base).is_err());
    fs::write(d.join("done"),b"restored").unwrap();assert!(inspect(&base).is_ok());
    fs::write(d.join("record.json"),b"bad").unwrap();assert!(inspect(&base).is_err());
    fs::write(d.join("record.json"),rec).unwrap();
    let log=p.join(format!("{}.json",uuid::Uuid::new_v4()));
    fs::write(&log,b"{\"root\":\"C:\\\\fixture\",\"phase\":\"prepared\"}\n").unwrap();
    assert!(inspect(&base).is_err());
    fs::write(&log,b"{\"root\":\"C:\\\\fixture\",\"phase\":\"prepared\"}\n{\"phase\":\"verified\"}\n").unwrap();
    assert!(inspect(&base).is_ok());
    let f=p.join(format!("capture-{}.json",uuid::Uuid::new_v4()));
    fs::write(&f,b"{}").unwrap();assert!(inspect(&base).is_err());fs::rename(&f,f.with_extension("verified")).unwrap();
    assert!(inspect(&base).is_ok());
}
#[test]
fn upgrade09_reparse_guard(){
    let base=Path::new(crate::ROOT).join(format!("ug-link-{}",uuid::Uuid::new_v4()));
    let root=base.join("native/0123456789abcdef01234567");
    let out=base.join("separate");
    fs::create_dir_all(&root).unwrap();fs::create_dir_all(&out).unwrap();
    assert!(inspect(&base).is_ok());
    let link=root.join("archive-link");
    // A Windows directory junction requires no symlink developer-mode privilege.
    let quote=|p:&Path|format!("'{}'",p.to_string_lossy().replace('\'',"''"));
    let script=format!("$ErrorActionPreference='Stop';New-Item -ItemType Junction -Path {} -Target {} | Out-Null",quote(&link),quote(&out));
    let status=std::process::Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command",&script]).output().unwrap();
    assert!(status.status.success(),"fixture-only junction could not be created: {}",String::from_utf8_lossy(&status.stderr));
    assert!(inspect(&base).is_err());
    // Preserve the junction and fixtures for inspection; never recurse through it.
    assert!(out.is_dir());
}
