//! V4 journals are not V5 records. Read metadata only; never import or repair them.
use super::*;
use sha2::{Digest,Sha256};
fn key(p:&Path)->String{
    p.to_string_lossy().replace('/',"\\").trim_start_matches(r"\\?\").trim_end_matches('\\').to_lowercase()
}
fn regular(p:&Path,is_dir:bool)->bool {
    fs::symlink_metadata(p).is_ok_and(|m|m.file_attributes()&0x400==0 && if is_dir {m.is_dir()}else{m.is_file() && m.len()<=65536})
}
fn local_vault(p:&Path)->bool{
    p.is_absolute() && !key(p).starts_with(r"\\") && p.ancestors().all(|a|regular(a,true))
}
fn journal(p:&Path)->Option<V>{
    if !regular(p,false){return None;}
    let mut b=Vec::new();File::open(p).ok()?.take(65537).read_to_end(&mut b).ok()?;
    if b.len()>65536{return None}
    serde_json::from_slice(&b).ok()
}
fn matched(j:&V,root:&str)->bool{
    j["game"].as_str().is_some_and(|x|Path::new(x).is_absolute() && key(Path::new(x))==root)
}
fn inspect(data:&Path,root:&Path)->Option<&'static str>{
    let v=data.join("personal-media-v1");
    if !local_vault(&v){return None;}
    let root=key(root);
    let hash=Sha256::digest(root.as_bytes()).iter().map(|b|format!("{b:02x}")).collect::<String>();
    for group in ["avatar","capture"]{
        if let Some(j)=journal(&v.join(format!("restore-{group}-{hash}.json"))){
            if matched(&j,&root) && j["group"]==group{return Some("待还原脚本")}
        }
    }
    let swap=v.join("video-swap");
    if regular(&swap,true){
        if let Some(j)=journal(&swap.join(format!("{hash}.json"))){
            if matched(&j,&root)&&j["had"].is_boolean()&&token(&j["id"]).is_ok(){return Some("录像目录桥接")}
        }
    }
    for item in fs::read_dir(&v).ok()?.flatten(){
        let entry=item.path();let name=item.file_name();let s=name.to_string_lossy();
        if !Uuid::parse_str(&s).is_ok_and(|id|id.to_string()==s)||!regular(&entry,true){continue;}
        if fs::symlink_metadata(entry.join("closed")).is_ok(){continue;}
        if let Some(j)=journal(&entry.join("intent.json")){
            if matched(&j,&root)&&matches!(j["version"].as_u64(),Some(1|2))&&j["id"]==s.as_ref()&&j["original"].is_boolean()
               && kind(&j).is_ok()&&j["file"].as_str().is_some_and(|f|!f.is_empty()){return Some("未关闭的媒体备份")}
        }
    }
    None
}
pub(super) fn guard(root:&Path)->R<()>{
    // Never enumerate user volumes or follow stored game paths from a journal.
    let mut candidates=Vec::new();
    candidates.extend(profiles::installed_data());
    if let Some(roam)=std::env::var_os("APPDATA"){
        for n in ["明日之后画质启动器","lifeafter-graphics-launcher"]{candidates.push(Path::new(&roam).join(n));}
    }
    if let Some(local)=std::env::var_os("LOCALAPPDATA"){candidates.push(Path::new(&local).join("LifeAfterGraphicsLauncher"));}
    candidates.sort();candidates.dedup();
    for d in candidates{
        if let Some(reason)=inspect(&d,root){return Err(format!("检测到此游戏目录有 4.1 的{reason}。请先回到原 4.1 启动器，退出游戏并完成还原，再重试。V5 不会改动旧备份；仍可预览、导出或恢复 V5 自己的记录。").into());}
    }
    Ok(())
}
#[cfg(test)]
#[test]
fn v4_media_journal_preflight()->R<()>{
    let home=Path::new(crate::ROOT).join(format!("v4-test-{}",Uuid::new_v4()));
    let data=home.join("data");let root=home.join("game");let other=home.join("other");
    let v=data.join("personal-media-v1");let id=Uuid::new_v4().to_string();let e=v.join(&id);
    fs::create_dir_all(&e)?;fs::create_dir_all(v.join("script-backups"))?;
    let record=json!({"version":2,"game":root,"original":true,"kind":"photo","id":id,"file":"capture_ovr1.jpg"});
    fs::write(e.join("intent.json"),record.to_string())?;
    assert_eq!(inspect(&data,&root),Some("未关闭的媒体备份"));assert_eq!(inspect(&data,&other),None);
    fs::write(e.join("closed"),b"ok")?;assert_eq!(inspect(&data,&root),None);
    let hash=Sha256::digest(key(&root).as_bytes()).iter().map(|b|format!("{b:02x}")).collect::<String>();
    let marker=v.join(format!("restore-avatar-{hash}.json"));
    fs::write(&marker,json!({"game":other,"group":"avatar"}).to_string())?;assert_eq!(inspect(&data,&root),None);
    fs::write(&marker,json!({"game":root,"group":"avatar"}).to_string())?;
    assert_eq!(inspect(&data,&root),Some("待还原脚本"));fs::remove_file(marker)?;
    fs::create_dir_all(v.join("video-swap"))?;
    let swap=v.join("video-swap").join(format!("{hash}.json"));
    fs::write(&swap,json!({"game":root,"id":id,"had":false}).to_string())?;
    let bytes=fs::read(&swap)?;assert_eq!(inspect(&data,&root),Some("录像目录桥接"));assert_eq!(fs::read(&swap)?,bytes);
    Ok(())
}
