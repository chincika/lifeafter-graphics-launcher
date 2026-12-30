use super::*;
use std::collections::BTreeMap;

fn bounded(path: &Path) -> R<Vec<u8>> {
    plain(path)?;
    let f=File::open(path)?;
    if !f.metadata()?.is_file() || f.metadata()?.len()>MAX {return Err("旧备份大小或类型异常".into());}
    let mut bytes=Vec::new(); f.take(MAX+1).read_to_end(&mut bytes)?;
    if bytes.len() as u64>MAX {return Err("旧备份过大".into());}
    parse(&bytes)?; Ok(bytes)
}
fn safe_directory(anchor:&Path, child:&Path)->R<bool>{
    if !child.starts_with(anchor){return Err("备份目录不属于所选包体".into());}
    let mut p=anchor.to_path_buf();
    for comp in std::iter::once(None).chain(child.strip_prefix(anchor)?.components().map(Some)){
        if let Some(c)=comp{p.push(c.as_os_str());}
        match fs::symlink_metadata(&p){
            Ok(m) if m.is_dir() && m.file_attributes() & 0x400 == 0=>{},
            Ok(_)=>return Err("拒绝读取链接或异常的备份目录".into()),
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(false),
            Err(e)=>return Err(e.into()),
        }
    }
    Ok(true)
}
fn verify_shape(i:usize,b:&[u8])->R<()> {
    let v=parse(b)?;
    if i==0 && !v["resolution"].as_array().is_some_and(|a|a.len()==2 && a.iter().all(|n|n.as_u64().is_some_and(|n|n>0))) {return Err("旧备份分辨率无效".into());}
    if i==1 && !v["frame"].as_u64().is_some_and(|n|n<=11){return Err("旧备份帧率非受支持档位".into());}
    Ok(())
}
// Only complete co-timestamped sets belonging to this installation. Never merge
// different backups, adopt executable files or write anywhere in old stores.
fn newest(anchor:&Path,dir:&Path)->R<Option<(String,Vec<Vec<u8>>)>>{
    if !safe_directory(anchor,dir)?{return Ok(None);}
    let pattern=regex::Regex::new(r"(?i)^(pcconfig|qualityconfig|optconfig)\.(\d{8}-\d{6}(?:-\d{7}-[a-f0-9]{32})?)\.bak$")?;
    let mut groups=BTreeMap::<String,[Option<PathBuf>;3]>::new();
    for (i,item) in fs::read_dir(dir)?.enumerate(){
        if i>=16384{return Err("旧备份文件过多，请先人工整理".into());}
        let item=item?; let name=item.file_name(); let name=name.to_string_lossy();
        let Some(c)=pattern.captures(&name) else {continue};
        let slot=NAMES.iter().position(|n|n.eq_ignore_ascii_case(&c[1])).unwrap();
        let part=&mut groups.entry(c[2].to_lowercase()).or_default()[slot];
        if part.is_some(){return Err("同一次旧备份存在重复文件".into());}
        *part=Some(item.path());
    }
    let Some((id,files))=groups.pop_last() else{return Ok(None)};
    let journal=dir.join(format!("super-extreme-{id}.json"));
    if fs::symlink_metadata(&journal).is_ok(){
        let j=parse(&bounded(&journal)?)?;
        if !matches!(j["state"].as_str(),Some("committed"|"rolled-back")){return Err("旧版备份有未完成事务，已停止；请先在原版本检查".into());}
        if files[2].is_none(){return Err("旧版三文件备份缺少 optconfig，不自动恢复".into());}
    }
    if files[0].is_none()||files[1].is_none(){return Err("最近旧版备份缺少同批次的 pcconfig 或 qualityconfig；不会拼接不同时间的文件".into());}
    let mut out=vec![];
    for (i,path) in files.into_iter().enumerate(){if let Some(p)=path{let b=bounded(&p)?;verify_shape(i,&b)?;out.push(b);}}
    Ok(Some((id,out)))
}
pub(super) fn restore(root:&Path,installed:Option<PathBuf>)->R<Vec<Vec<u8>>>{
    let p=root.join("Documents/configs/profile_backups");
    let mut best=newest(root,&p)?;
    if let Some(data)=installed{
        use sha2::{Digest,Sha256};
        let key=root.to_string_lossy().trim_end_matches('\\').to_lowercase();
        let hash=Sha256::digest(key.as_bytes());let id=hash[..12].iter().map(|b|format!("{b:02x}")).collect::<String>();
        let d=data.join("game-backups").join(id).join("profile_backups");
        if let Some(other)=newest(&data,&d)?{
            match &best{Some((stamp,v)) if *stamp==other.0 && *v!=other.1=>return Err("两个位置的同名备份内容不同，请人工选择".into()),
                Some((stamp,_)) if *stamp>=other.0=>{}, _=>best=Some(other)}
        }
    }
    best.map(|(_,files)|files).ok_or_else(||"此包体没有 V5 备份，也没有可安全恢复的完整 4.1 配置备份".into())
}
fn proof(root:&Path,path:&Path)->R<Vec<PathBuf>>{
    plain(path)?;
    if !path.is_dir(){return Err("不是托管备份目录".into());}
    let manifest=parse(&bounded(&path.join("transaction.json"))?)?;
    if manifest["root"]!=json!(root) || !matches!(manifest["count"].as_u64(),Some(2|3)){return Err("备份归属或清单不一致".into());}
    let mut allowed=vec![path.join("transaction.json")];
    for name in NAMES.iter().take(manifest["count"].as_u64().unwrap() as usize){for ext in ["new","bak"]{allowed.push(path.join(format!("{name}.{ext}")));}}
    for f in &allowed{bounded(f)?;}
    for v in fs::read_dir(path)?{if !allowed.contains(&v?.path()){return Err("发现清单外文件，保留该目录".into());}}
    Ok(allowed)
}
pub(super) fn clean(root:&Path,dir:&Path)->R<V>{
    let managed=regex::Regex::new(r"^\d{20}-\d+\.(?:archive|done)$")?;
    let mut candidates=list(dir,"done")?;candidates.extend(list(dir,"archive")?);candidates.sort();
    if candidates.iter().any(|c|!managed.is_match(&c.file_name().unwrap().to_string_lossy())){return Err("备份名无法识别；不清理".into());}
    let mut plan=vec![];
    for j in candidates.iter().skip(1){ plan.push((j,proof(root,j)?)); }
    let count=plan.len(); let mut done=0usize;
    for (j,files) in plan{
        for f in files{if let Err(e)=fs::remove_file(&f){return Err(format!("已清理 {done} 组；清理 {} 时停止，剩余文件保留。{e}",j.display()).into());}}
        fs::remove_dir(j)?;done+=1;
    }
    Ok(json!({"text":format!("已清理 {count} 组 V5 普通备份。保留首次恢复点、内置默认预设及所有旧版备份。"),"ok":true,"removed":count}))
}
