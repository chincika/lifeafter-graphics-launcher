//! In-place V4 → V5 namespace initialization. The installer runs the same gate
//! with --migration-probe before accepting the new payload. Never rewrite V4 data.
use super::*;
use std::io::{Read,Write,ErrorKind};
const MARKER:&str=".v5-data-schema.json";
const ACTIVE:&str="检测到旧版未完成的媒体、脚本或录像事务，或其记录无法验证。请回到 V4 完成还原后再升级；保留所有旧数据。";
type R<T=()> = Result<T,String>;
fn meta(p:&Path)->R<Option<fs::Metadata>>{
    match fs::symlink_metadata(p){
        Ok(m) if m.file_attributes()&0x400!=0=>Err("数据路径含重解析点，未自动迁移".into()),
        Ok(m)=>Ok(Some(m)),
        Err(e) if e.kind()==ErrorKind::NotFound=>Ok(None),
        Err(e)=>Err(format!("数据路径不可读取：{}",e.kind()))
    }
}
fn file(p:&Path,max:u64)->R<Option<Vec<u8>>>{
    for d in p.ancestors().skip(1){
        if meta(d)?.is_some_and(|m|!m.is_dir()){return Err("旧数据路径异常".into());}
    }
    let Some(m)=meta(p)? else{return Ok(None)};
    if !m.is_file()||m.len()>max{return Err("旧数据文件类型不符或过大".into());}
    let mut v=Vec::new();fs::File::open(p).map_err(|_|"旧数据不可读取")?.take(max+1).read_to_end(&mut v).map_err(|_|"旧数据不可读取")?;
    if v.len()as u64>max{return Err("旧数据文件过大".into())}
    Ok(Some(v))
}
fn parse(b:&[u8])->R<V>{serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b)).map_err(|_|"旧数据 JSON 无法解析".into())}
fn uuid(s:&str)->bool{uuid::Uuid::parse_str(s).is_ok_and(|u|u.to_string()==s)}
fn journal_name(n:&str,prefix:&str)->bool{
    n.strip_prefix(prefix).and_then(|s|s.strip_suffix(".json")).is_some_and(|s|s.len()==64&&s.bytes().all(|b|b.is_ascii_hexdigit()))
}
pub(super) fn preflight(data:&Path)->R{

    let v=data.join("personal-media-v1");
    let Some(m)=meta(&v)? else{return Ok(())};
    if !m.is_dir(){return Err(ACTIVE.into());}
    for item in fs::read_dir(&v).map_err(|_|ACTIVE)?{
        let e=item.map_err(|_|ACTIVE)?;let p=e.path();let leaf=e.file_name();let n=leaf.to_str().ok_or(ACTIVE)?;
        if journal_name(n,"restore-avatar-")||journal_name(n,"restore-capture-"){return Err(ACTIVE.into());}
        if n=="video-swap"{
            let m=meta(&p)?.ok_or(ACTIVE)?;if !m.is_dir(){return Err(ACTIVE.into());}
            for item in fs::read_dir(&p).map_err(|_|ACTIVE)?{
                let item=item.map_err(|_|ACTIVE)?;let name=item.file_name();
                if name.to_string_lossy().ends_with(".json"){return Err(ACTIVE.into());}
            }
        }
        if uuid(n){
            if !meta(&p)?.is_some_and(|m|m.is_dir()){return Err(ACTIVE.into());}
            let intent=p.join("intent.json");
            if let Some(bytes)=file(&intent,65536)?{
                let j=parse(&bytes).map_err(|_|ACTIVE)?;
                if !matches!(j["version"].as_u64(),Some(1|2))||j["id"]!=n||!j["game"].is_string()||!j["original"].is_boolean()||!matches!(j["kind"].as_str(),Some("avatar"|"photo"|"camp"|"video"))||!meta(&p.join("closed"))?.is_some_and(|m|m.is_file()){return Err(ACTIVE.into());}
            }
            // No intent.json means an abandoned asset/cache UUID; do not treat ordinary
            // untouched backup files as an active V4 script transaction.
        }
    }
    Ok(())
}
fn write(p:&Path,value:&V)->R{
    let mut f=fs::File::create_new(p).map_err(|_|"生成 V5 数据失败")?;
    let body=serde_json::to_vec(value).map_err(|_|"V5 数据编码失败")?;
    f.write_all(&body).and_then(|_|f.sync_all()).map_err(|_|"写入 V5 数据失败")?;
    if fs::read(p).map_err(|_|"V5 数据回读失败")?!=body{return Err("V5 数据回读不一致".into())}
    Ok(())
}
fn safe_policy(value:&V)->Option<V>{
    let priority=value["priority"].as_str()?;
    let mode=value["cpuMode"].as_str()?;
    if !matches!(priority,"idle"|"belowNormal"|"normal"|"aboveNormal"|"high")||!matches!(mode,"system"|"all"|"performance"|"efficiency"|"custom"){return None}
    let ids=value["cpuSetIds"].as_array()?;
    if ids.len()>256||ids.iter().any(|v|!v.as_u64().is_some_and(|n|n<=u32::MAX as u64)){return None}
    let mut ids:Vec<u32>=ids.iter().filter_map(|v|v.as_u64().map(|n|n as u32)).collect();ids.sort_unstable();ids.dedup();
    if mode=="custom"&&ids.is_empty(){return None}
    Some(json!({"priority":priority,"cpuMode":mode,"cpuSetIds":ids,"excludeCpu0":value["excludeCpu0"]==true&&matches!(mode,"all"|"custom")}))
}
fn prefs(old:&V,catalog:&mut V)->(V,V,V){
    let mut p=json!({});
    if let Some(v)=old["performanceMode"].as_bool(){catalog["performance"]=json!(v)}
    if let Some(v)=old["minimizeToTray"].as_bool(){p["minimizeToTray"]=json!(v)}
    if let Some(v)=old["trayTipShown"].as_bool(){p["trayTipShown"]=json!(v)}
    if let Some(v)=old["updateFrequency"].as_str().filter(|v|matches!(*v,"startup"|"daily"|"weekly"|"monthly")){p["frequency"]=json!(v)}
    if let Some(v)=old["updateSource"].as_str().filter(|v|matches!(*v,"auto"|"cnb"|"github"|"gitee")){p["updateSource"]=json!(v)}
    if let Some(v)=old["cnbThreads"].as_u64().filter(|v|matches!(*v,1|2|4|8|16)){p["cnbThreads"]=json!(v)}
    let mut policies=json!({});
    for name in ["超极致画质","2K 120","1080p 120","1080p 60","900p 120","900p 60","720p 60","540p 60","540p 25"]{
        if let Some(v)=safe_policy(&old["processPolicies"][name]){policies[name]=v;}
    }
    if !policies.as_object().unwrap().is_empty(){p["policies"]=policies;}
    // No old auth, network listening, trusted devices, auto-start registry or remote
    // update state is copied. Explicit security actions must be made in V5.
    let record=old["historyEnabled"].as_bool().unwrap_or(true);
    let name=old["primaryAccount"].as_str().unwrap_or("").trim().chars().take(80).collect::<String>();
    (p,json!(record),json!(name))
}
fn local_path_text(r:&str)->Option<String>{
    let r=r.trim().trim_end_matches(['\\','/']);
    let units=r.as_bytes();
    if units.len()<3||units.len()>2048||!units[0].is_ascii_alphabetic()||units[1]!=b':'||!matches!(units[2],b'\\'|b'/')||r.contains('\0')||r[2..].contains(':')||Path::new(r).components().any(|c|matches!(c,std::path::Component::ParentDir)){return None;}
    Some(r.to_owned())
}
fn defer_catalog(catalog:&mut V,previous:&V,fallback:&str){
    // Installer probe cannot inspect game files. Persist only a typed, bounded
    // list of candidate paths. Standard business init validates each local,
    // canonical bundle path before offering it, and never writes to the game here.
    if !previous.is_object()&&fallback.is_empty(){return}
    let mut rows=Vec::new();
    for row in previous["installations"].as_array().into_iter().flatten().take(128){
        if let Some(root)=row["root"].as_str().and_then(local_path_text){
            rows.push(json!({"root":root,"source":if row["source"]=="manual"{"manual"}else{"auto"},"addedAt":row["addedAt"].as_u64().unwrap_or_else(now),"lastUsedAt":row["lastUsedAt"].as_u64().unwrap_or(0)}));
        }
    }
    catalog["legacyCatalog10"]=json!({"activeRoot":previous["activeRoot"].as_str().and_then(local_path_text).unwrap_or_default(),"installations":rows,"fallback":local_path_text(fallback).unwrap_or_default()});
}
fn marker_ok(dir:&Path)->R<bool>{
    let Some(m)=meta(dir)? else{return Ok(false)};
    if !m.is_dir(){return Err("已存在的 V5 数据位置不是普通目录".into())}
    let marker=file(&dir.join(MARKER),65536)?.ok_or("V5 数据目录非空或缺失迁移标记，请备份后人工核实；未覆盖")?;
    let value=parse(&marker)?;
    if value["schema"]!=1 || value["product"]!="lifeafter-native-v5" || value["completed"]!=true{return Err("V5 数据迁移标记无法核实，请保留原目录".into())}
    for n in ["settings.json","preferences.json","record.json","primary.json","history.json"]{
        let limit=if n=="history.json"{64*1024*1024}else{4_194_304};
        let value=parse(&file(&dir.join(n),limit)?.ok_or("V5 数据缺少初始化记录，未覆盖")?)?;
        let valid=match n{"settings.json"|"preferences.json"=>value.is_object(),"record.json"=>value.is_boolean(),"primary.json"=>value.is_string(),"history.json"=>value.as_array().is_some_and(|v|v.iter().all(|s|s.is_object()&&s["from"].is_u64()&&s["startedAt"].is_u64()&&s["pid"].is_u64())),_=>false};
        if !valid{return Err("V5 数据初始化记录格式无法核实，保持原文件".into())}
    }
    Ok(true)
}
// Reads the specific stable V4 file snapshots before publication. Other original
// files stay untouched in the data root.
fn migrate(data:&Path)->R{
    if !data.is_absolute(){return Err("数据目录无效".into())}
    let parent=data.parent().ok_or("数据目录无效")?;
    if !legacy_data_path(parent){return Err("原安装目录无法安全识别".into())}
    if let Some(m)=meta(data)?{if !m.is_dir(){return Err("旧 data 目录异常".into())}}
    else{fs::create_dir(data).map_err(|_|"无法建立数据根目录")?;}
    if !legacy_data_path(data){return Err("旧 data 目录无法安全识别".into())}
    let target=data.join("v5");
    if std::env::args_os().any(|arg|arg=="--migration-probe"){crate::hub::migration_ready(data)?;}
    preflight(data)?;
    if marker_ok(&target)?{return Ok(())}
    let sources=[("background-settings.json",4_194_304),("game-installations.json",4_194_304),("game-root.txt",8192),("history/launch-history.json",64*1024*1024)];
    let mut snap=Vec::new();for (name,limit) in sources{snap.push(file(&data.join(name),limit)?);}
    let old=match &snap[0]{Some(x)=>{let v=parse(x)?;if !v.is_object(){return Err("V4 设置格式不对".into())}v},None=>V::Null};
    let previous=match &snap[1]{Some(x)=>{let v=parse(x)?;if v["version"]!=1||!v["installations"].is_array()||!v["activeRoot"].is_string(){return Err("V4 包体列表格式不对".into())}v},None=>V::Null};
    let fallback=match &snap[2]{Some(x)=>std::str::from_utf8(x).map_err(|_|"V4 游戏目录文本编码异常")?.trim_start_matches('\u{feff}').trim(),None=>""};
    let mut catalog=json!({"roots":[]});
    defer_catalog(&mut catalog,&previous,fallback);
    let (preferences,record,primary)=prefs(&old,&mut catalog);
    let mut history=match &snap[3]{Some(x)=>crate::hub::normalize_legacy_history(&parse(x)?,now())?,None=>vec![]};
    // Stable identity deduplication follows the V5 manual import contract.
    history.sort_by(|a,b| a["v4id"].as_str().cmp(&b["v4id"].as_str()).then_with(||b["endedAt"].as_u64().cmp(&a["endedAt"].as_u64())));
    history.dedup_by(|a,b|a["v4id"]==b["v4id"]);
    if serde_json::to_vec(&history).map_err(|_|"记录编码错误")?.len()>64*1024*1024{return Err("旧历史转换超过容量限制".into())}
    let stage=data.join(format!(".v5-migration-{}",uuid::Uuid::new_v4()));
    fs::create_dir(&stage).map_err(|_|"无法建立 V5 数据临时目录")?;
    for (n,v) in [("settings.json",catalog),("preferences.json",preferences),("record.json",record),("primary.json",primary),("history.json",json!(history))]{write(&stage.join(n),&v)?;}
    let source_names:Vec<&str>=sources.iter().zip(&snap).filter_map(|((name,_),v)|v.as_ref().map(|_|*name)).collect();
    write(&stage.join(MARKER),&json!({"schema":1,"product":"lifeafter-native-v5","completed":true,"converted":source_names,"completedAt":now()}))?;
    // Do not publish a stale snapshot if V4 started/still writes in this interval.
    preflight(data)?;
    for (i,(name,limit)) in sources.iter().enumerate(){if file(&data.join(name),*limit)?!=snap[i]{return Err("旧启动器数据正在变化，请退出旧版再试。保留旧文件和临时转换记录".into());}}
    if meta(&target)?.is_some(){return Err("V5 数据目录在迁移期间出现，未覆盖".into());}
    fs::rename(&stage,&target).map_err(|_|"无法原子提交 V5 数据，原数据未改动")?;
    if marker_ok(&target)?{Ok(())}else{Err("迁移后数据目录验证失败".into())}
}
pub(super) fn init()->R{
    if crate::PORTABLE||cfg!(test){return Ok(())}
    let exe=crate::logical_exe().map_err(|_|"无法确认当前程序位置")?;
    let data=exe.parent().ok_or("当前安装路径无效")?.join("data");
    migrate(&data)
}
#[test]
fn migration10_fixture_in_place(){
    let root=Path::new(crate::ROOT).join(format!("migration10-{}",uuid::Uuid::new_v4()));
    let data=root.join("data");fs::create_dir_all(data.join("history")).unwrap();
    let old=json!({"version":1,"performanceMode":false,"historyEnabled":false,"primaryAccount":" Alice ","updateFrequency":"daily","updateSource":"cnb","cnbThreads":16,"minimizeToTray":false,"autoStart":true,"lanEnabled":true,"trustedDevices":[{"id":"private","tokenHash":"NEVER-COPY"}],"fpsTerms":"old","processPolicies":{"2K 120":{"priority":"normal","cpuMode":"custom","cpuSetIds":[7,7],"excludeCpu0":true}}});
    let bg=data.join("background-settings.json");write(&bg,&old).unwrap();
    let history=data.join("history/launch-history.json");
    write(&history,&json!({"version":4,"sessions":[{"pid":42,"account":"Alice","startedAt":1,"endedAt":2}]})).unwrap();
    let game=root.join("game");let cfg=game.join("Documents/configs");fs::create_dir_all(&cfg).unwrap();
    for f in [game.join("mingrizhihou.exe"),cfg.join("pcconfig"),cfg.join("qualityconfig")]{fs::write(f,b"{}").unwrap();}
    let catalog= data.join("game-installations.json");
    write(&catalog,&json!({"version":1,"activeRoot":game,"installations":[{"root":game,"source":"manual","addedAt":10,"lastUsedAt":20}]})).unwrap();
    let catalog_before=fs::read(&catalog).unwrap();
    let old_name=data.join("settings.json");fs::write(&old_name,b"never overwrite").unwrap();
    let before=fs::read(&bg).unwrap();let h=fs::read(&history).unwrap();migrate(&data).unwrap();
    let v5=data.join("v5");assert_eq!(fs::read(&bg).unwrap(),before);assert_eq!(fs::read(&history).unwrap(),h);assert_eq!(fs::read(old_name).unwrap(),b"never overwrite");
    let p=parse(&fs::read(v5.join("preferences.json")).unwrap()).unwrap();
    assert_eq!(p["frequency"],"daily");assert_eq!(p["cnbThreads"],16);assert_eq!(p["policies"]["2K 120"]["cpuSetIds"],json!([7]));assert!(p["lanEnabled"].is_null()&&p["autoStart"].is_null()&&p["devices"].is_null()&&p["fpsTerms"].is_null());
    let mut settings=parse(&fs::read(v5.join("settings.json")).unwrap()).unwrap();
    assert_eq!(settings["performance"],false);assert!(settings["active"].is_null());assert_eq!(settings["legacyCatalog10"]["activeRoot"],json!(game));assert_eq!(fs::read(catalog).unwrap(),catalog_before);
    assert!(apply_staged_catalog(&mut settings));assert_eq!(settings["active"],json!(game));assert!(settings["legacyCatalog10"].is_null());
    assert_eq!(parse(&fs::read(v5.join("history.json")).unwrap()).unwrap()[0]["active"],false);
    assert_eq!(parse(&fs::read(v5.join("primary.json")).unwrap()).unwrap(),"Alice");
    let prior=fs::read(v5.join(MARKER)).unwrap();migrate(&data).unwrap();assert_eq!(fs::read(v5.join(MARKER)).unwrap(),prior);
}
#[test]
fn migration10_blocks_old_pending_without_touching(){
    let root=Path::new(crate::ROOT).join(format!("migration10-pending-{}",uuid::Uuid::new_v4()));let data=root.join("data");
    let vault=data.join("personal-media-v1");fs::create_dir_all(vault.join("video-swap")).unwrap();
    let p=vault.join("video-swap").join(format!("{}.json","a".repeat(64)));
    fs::write(&p,b"{}").unwrap();assert!(migrate(&data).is_err());assert!(!data.join("v5").exists());assert_eq!(fs::read(&p).unwrap(),b"{}");fs::remove_file(&p).unwrap();
    let id=uuid::Uuid::new_v4().to_string();let d=vault.join(&id);fs::create_dir_all(&d).unwrap();
    write(&d.join("intent.json"),&json!({"version":2,"id":id,"game":"C:\\fixture","kind":"photo","original":true})).unwrap();
    assert!(preflight(&data).is_err());fs::write(d.join("closed"),b"restored").unwrap();assert!(preflight(&data).is_ok());
    fs::create_dir_all(data.join("v5")).unwrap();fs::write(data.join("v5/unknown"),b"x").unwrap();assert!(migrate(&data).is_err());assert_eq!(fs::read(data.join("v5/unknown")).unwrap(),b"x");
}
#[test]
fn migration10_empty_data_and_malformed(){
    let root=Path::new(crate::ROOT).join(format!("migration10-empty-{}",uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();let empty=root.join("data");migrate(&empty).unwrap();assert!(marker_ok(&empty.join("v5")).unwrap());
    let other=root.join("other");fs::create_dir_all(&other).unwrap();fs::write(other.join("background-settings.json"),b"{").unwrap();
    assert!(migrate(&other).is_err());assert_eq!(fs::read(other.join("background-settings.json")).unwrap(),b"{");assert!(!other.join("v5").exists());
}

