use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use ed25519_dalek::{Signature, VerifyingKey};
use semver::Version;
use sha2::{Digest, Sha256};
use std::{collections::HashSet, io::Read, sync::Arc};
mod release_notice08;
mod pe12;
mod check13;
mod cdn13;
pub(crate) use pe12::NativePayload12;
pub(crate) fn native_payload12_at(root:&Path)->Option<NativePayload12>{ ui::pe_at_root(root,1,"native-runtime") }
pub(crate) fn updater_payload12_at(root:&Path)->Option<NativePayload12>{ ui::pe_at_root(root,2,"native-updater") }
pub(crate) fn previous_payload12_at(root:&Path)->Option<NativePayload12>{ ui::previous_pe_at(root) }
pub(crate) fn linked_stamp12()->&'static str{pe12::STAMP}
pub mod installer;
// Retained solely for local protocol regression fixtures; not linked in formal builds.
#[cfg(test)]
mod portable;
pub(crate) fn release_stamp(v:&V)->Option<u64>{release_notice08::release_stamp(v)}
static RELEASE_PROGRESS: Mutex<Option<V>> = Mutex::new(None);
pub(crate) fn take_release_progress()->Option<V>{RELEASE_PROGRESS.lock().unwrap().take()}
fn emit_download(v:&V){*RELEASE_PROGRESS.lock().unwrap()=Some(v.clone());emit("update",v)}
// Security policy uses the build embedded in the running verified PE, never a staged JSON claim.
pub(crate) const VERSION: &str = match option_env!("LA5_RELEASE_VERSION"){Some(v)=>v,None=>"5.0.0-preview"};
const GH: &str = "https://github.com/chincika/lifeafter-graphics-launcher/releases/download";
const GE: &str = "https://gitee.com/byssfz04/lifeafter-graphics-launcher/releases/download";
const CNB: &str = "https://cnb.cool/chincika/lifeafter-graphics-launcher/-/releases/download";
const FEEDS: [&str; 3] = [
    "launcher-notices/notices.json",
    "launcher-components/components-v5.json",
    "launcher-components/updater-v5.json",
];
static SEEN: Mutex<Vec<V>> = Mutex::new(vec![]);
static CHECK: Mutex<()> = Mutex::new(());
static SCAN: Mutex<()> = Mutex::new(());
fn verify(env: &V, i: usize) -> R {
    let key = STANDARD.decode(if i == 0 {
        "MCowBQYDK2VwAyEABxX0AGMCaJ/04WAA5l5m+yRYkf6fbfWLbGWrJb+sY2U="
    } else {
        "MCowBQYDK2VwAyEAyLA7Dl2HW1h/otkg1SvmuZuyCXBeG8K/WKKtn1KlvI8="
    })?;
    verify_key(env,i,key[12..].try_into()?)
}
fn verify_key(env:&V,i:usize,key:&[u8;32])->R{
    let encoded=env["payload"].as_str().ok_or("缺少已签名内容")?;
    if encoded.len()>if i==0{1048576}else{349528} || env["signature"].as_str().is_none_or(|s|s.len()>128) {return Err("签名清单超限".into());}
    let data=STANDARD.decode(encoded)?;
    let sig = STANDARD.decode(env["signature"].as_str().ok_or("缺少签名")?)?;
    VerifyingKey::from_bytes(key)?
        .verify_strict(&data, &Signature::from_slice(&sig)?)?;
    let v: V = serde_json::from_slice(&data)?;
    if v["schema"] != 1
        || v["sequence"].as_u64().unwrap_or(0) == 0
        || if i == 0 {
            !release_notice08::validate_notices(&v)
        } else {
            v["kind"]
                != if i == 1 {
                    "lifeafter-component-feed"
                } else {
                    "lifeafter-updater-feed"
                }
        }
    {
        return Err("频道格式错误".into());
    }
    Ok(v)
}
fn fit_archive(c:&mut V)->R<()> {
    let mut bytes=serde_json::to_vec(c)?.len();
    while bytes>4194304 {
        let a=c["archive"].as_array_mut().ok_or("当前公告超过缓存容量")?;
        let entry=a.pop().ok_or("当前公告超过缓存容量")?;
        bytes-=serde_json::to_vec(&entry)?.len()+usize::from(!a.is_empty());
    }
    Ok(())
}
fn read_old() -> R {
    let p = profiles::installed_data()
        .ok_or("未安装旧版")?
        .join("remote-notices.json");
    if p.metadata()?.len() > 8388608 {
        return Err("缓存过大".into());
    }
    let old: V = serde_json::from_slice(&fs::read(p)?)?;
    let seq = verify(&old["envelope"], 0)?["sequence"].as_u64().unwrap();
    let arr: Vec<_> = old["archive"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .take(20)
        .filter(|e| verify(e, 0).is_ok_and(|x| x["sequence"].as_u64().unwrap() < seq))
        .collect();
    Ok(json!({"envelope":old["envelope"],"archive":arr}))
}
pub fn automatic() -> Vec<V> {
    let p = prefs();
    let seen = SEEN.lock().unwrap().clone();
    let day = chrono::Local::now().format("%F").to_string();
    messages(false)
        .into_iter()
        .filter(|m| {
            let k = m["digest"].as_str().unwrap_or("");
            if seen.contains(&m["digest"]) {
                return false;
            }
            if p["read"][k] != true
                || m["alwaysShow"] == true
                || m["id"] == "__security_update"
                || m["hotfix"] == true
            {
                return true;
            }
            m["type"] == "notice"
                && match p["noticeMode"].as_str() {
                    Some("never") => false,
                    Some("always") => true,
                    _ => p["dateSeen"][k] != day,
                }
        })
        .collect()
}
pub fn load_previous() -> R<()> {
    // Installed V5 may inherit only the independently verified signed notice
    // envelope from the original V4 data root; local preview never reads it.
    if !installer::automatic_supported(){return Ok(())}
    if cache(0).is_null() {
        if let Ok(mut c) = read_old() {
            fit_archive(&mut c)?;
            biz::save("feed-0.json", &c)?;
        }
    }
    if let Ok(f)=verify(&cache(0)["envelope"],0){crate::maintenance::accept(&f);}
    Ok(())
}
fn cache(i: usize) -> V {
    let name=format!("feed-{i}.json");
    if let Some(c)=biz::load(&name){return c}
    if i==0{
        let p=biz::folder().join(name);
        if p.symlink_metadata().is_ok_and(|m|m.is_file()&&m.len()>4194304&&m.len()<=25165824){
            if let Some(mut c)=fs::read(&p).ok().and_then(|b|serde_json::from_slice::<V>(&b).ok()){
                if verify(&c["envelope"],0).is_ok() && fit_archive(&mut c).is_ok(){return c}
            }
        }
    }
    V::Null
}
fn messages(archive: bool) -> Vec<V> {
    let c = cache(0);
    let mut seen = HashSet::new();
    let mut result = vec![];
    let now = chrono::Utc::now();
    let ver = Version::parse(VERSION).unwrap();
    if !archive {
        if let Ok(f)=verify(&c["envelope"],0) {
            if let Some(m)=release_notice08::security_message(&f,VERSION,pe12::running_build()){result.push(m);}
        }
    }
    for (index, e) in std::iter::once(&c["envelope"])
        .chain(c["archive"].as_array().into_iter().flatten())
        .enumerate()
    {
        if !archive && index > 0 {
            break;
        }
        let Ok(feed) = verify(e, 0) else { continue };
        for item in feed["messages"].as_array().unwrap() {
            if !item["id"].is_string() || !item["title"].is_string() {
                continue;
            }
            let hash = Sha256::digest(item.to_string())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            if !seen.insert(hash.clone()) {
                continue;
            }
            if let Some(active)=release_notice08::available_notice(item,archive,index,now,&ver) {
                let mut m = item.clone();
                m["active"] = json!(active);
                m["digest"] = json!(hash);
                m["sequence"] = feed["sequence"].clone();
                result.push(m);
                if archive && result.len()>=100 {return result;}
            }
        }
    }
    result
}
fn required_policy()->bool {
    verify(&cache(0)["envelope"],0).ok().and_then(|f|release_notice08::security_message(&f,VERSION,pe12::running_build())).is_some()
}
pub fn pending_terms()->Option<V>{
    let p=prefs();
    messages(false).into_iter().find(|m|m["type"]=="disclaimer" && p["read"][m["digest"].as_str().unwrap_or("")]!=true)
}
pub fn require_current() -> R<()> {
    if let Ok(f) = verify(&cache(0)["envelope"], 0) {
        if release_notice08::security_message(&f,VERSION,pe12::running_build()).is_some() {
            return Err("签名策略要求更新启动器".into());
        }
    }
    Ok(())
}
pub fn authorize()->R<()>{
    require_current()?;
    let p = prefs();
    if messages(false)
        .iter()
        .any(|m| m["type"] == "disclaimer" && p["read"][m["digest"].as_str().unwrap()] != true)
    {
        return Err("请先阅读并同意免责声明".into());
    }
    Ok(())
}
fn agent() -> R<ureq::Agent> {
    Ok(ureq::AgentBuilder::new()
        .tls_connector(Arc::new(native_tls::TlsConnector::new()?))
        .timeout(Duration::from_secs(ui::timeout()))
        .user_agent("LifeAfter-V5/5.0-preview")
        .build())
}
fn get(url: &str) -> R {
    if test() || crate::PORTABLE || std::env::args().any(|a|a=="--channel-test") {
        return Err("本地测试环境网络隔离".into());
    }
    let mut data = vec![];
    agent()?
        .get(url)
        .call()?
        .into_reader()
        .take(4194305)
        .read_to_end(&mut data)?;
    if data.len() > 4194304 {
        return Err("响应过大".into());
    }
    Ok(serde_json::from_slice(&data)?)
}
fn scan(i:usize)->R<()>{check13::scan(i).map(|_|()).map_err(|r|r.error.into())}
pub mod ui;
pub fn hotfix_frontend_bytes(name:&str)->Option<Vec<u8>>{ui::asset_bytes(name)}
fn details(force: bool) -> V {
    if force {check13::run(true);}
    check13::details()
}
pub(super) fn state() -> V {
    let p = prefs();
    let mut v = biz::load("release.json").unwrap_or(json!({"phase":"idle"}));
    v["currentVersion"] = json!(VERSION);
    v["mandatory"]=json!(required_policy());
    v["installKind"]=json!(installer::install_kind());
    v["automaticInstallSupported"]=json!(installer::automatic_supported());
    let result=installer::state_result();
    if result.is_object(){
        if v["phase"]=="handoff"||result["acknowledged"]!=true{
            match result["phase"].as_str(){
                Some("done")=>{v["phase"]=json!("install_succeeded");v["message"]=result["message"].clone();v["awaitingConsent"]=json!(false);}
                Some("error")=>{v["phase"]=json!("install_failed");v["message"]=result["message"].clone();v["awaitingConsent"]=json!(false);}
                _=>{}
            }
        }
        v["installedUpdateResult"]=result;
    }
    if RELEASE_CHECKING.load(std::sync::atomic::Ordering::Acquire){v["phase"]=json!("checking");}
    for (k, default) in [
        ("noticeMode", json!("daily")),
        ("frequency", json!("startup")),
        ("updateSource", json!("auto")),
        ("cnbThreads", json!(8)),
        ("downloadRoute", V::Null),
    ] {
        v[k] = if p[k].is_null() {
            default
        } else {
            p[k].clone()
        }
    }
    if crate::PORTABLE || (!test() && !installer::automatic_supported()){
        disabled_release_state(&mut v,crate::PORTABLE);
    }
    v
}
fn disabled_release_state(v:&mut V,portable:bool){
    v["phase"]=json!(if portable{"local_test"}else{"unregistered"});
    v["message"]=json!(if portable{"本地测试版·不提供正式在线升级"}else{"未识别为已注册的正式安装版，不提供在线升级"});
    v["automaticInstallSupported"]=json!(false);v["updateAvailable"]=json!(false);v["awaitingConsent"]=json!(false);
    v["verifiedAsset"]=V::Null;v["installedUpdateResult"]=V::Null;v["filePath"]=V::Null;
}
static ROUTE: Mutex<u64> = Mutex::new(0);
pub fn route_title(v: &V) -> String {
    match v["source"].as_str() {
        Some("cnb") => "CNB 国内 CDN",
        Some("github") => "GitHub",
        Some("gitee") => "Gitee",
        Some("checking") => "正在检测下载线路",
        Some("failed") => "下载线路检测失败",
        _ => "下载线路",
    }
    .into()
}
pub fn probe_routes() { cdn13::probe() }
fn detect() -> R {
    probe_routes();
    Ok(state())
}
fn official_releases()->R{
    if test() || crate::PORTABLE || std::env::args().any(|a|a=="--channel-test"){return Err("本地测试环境网络隔离".into())}
    github_releases().or_else(|a|cdn13::mirror_index().map_err(|b|format!("GitHub 发行 API 不可用（{a}），Gitee 签名发行清单也不可用（{b}）").into()))
}
fn github_releases()->R{
    // The installed worker runs before normal app initialization; it independently
    // proves its parent/install identity before calling this. A portable build never calls the API.
    if crate::PORTABLE || std::env::args().any(|a|a=="--channel-test"){return Err("本地测试版不提供正式在线升级".into())}
    // The official API and the pinned-key signed fallback supply expected digests. Mirrors may
    // transport bytes, never independently supply the expected digest.
    const URL:&str="https://api.github.com/repos/chincika/lifeafter-graphics-launcher/releases?per_page=100";
    if test(){return Err("测试网络隔离".into())}
    let response=agent()?.get(URL).call()?;
    if response.get_url()!=URL{return Err("官方发行API重定向，未采用摘要".into())}
    let mut data=Vec::new();response.into_reader().take(4194305).read_to_end(&mut data)?;
    if data.len()>4194304{return Err("发行列表过大".into())}
    let list:V=serde_json::from_slice(&data)?;
    if !list.is_array(){return Err("发行列表无效".into())}Ok(list)
}
fn policy_allows(v:&Version,feed:&V,current:&Version,running:u64)->bool{
    // A local build number proves nothing about a different release.
    let build=if v==current{running}else{0};
    release_notice08::security_message(feed,&v.to_string(),build).is_none()
}
// Only a signed policy can bind a higher build to this exact official Setup.
fn approved_asset(v:&Version,r:&V,policy:&V,current:&Version,running:u64)->Option<V>{
    if v<current{return None}
    let mut a=official_asset(v,r,"installed")?;
    let binding=&policy["updatePolicy"]["setup"];
    let build=binding["securityBuild"].as_u64().filter(|b|*b<=i32::MAX as u64 && *b>0
        && binding["version"]==v.to_string() && binding["sha256"]==a["digest"]);
    if v==current && (!build.is_some_and(|b|b>running)
        || release_notice08::security_message(policy,&current.to_string(),running).is_none()){return None}
    if release_notice08::security_message(policy,&v.to_string(),build.unwrap_or(0)).is_some(){return None}
    if let Some(b)=build {a["securityBuild"]=json!(b);}
    Some(a)
}
fn release_for_installed_worker(root:&Path,running:u64)->R{
    let list=official_releases()?;
    let (v,r)=release_notice08::pick_release(&list).ok_or("没有正式V5发行版")?;
    let file=root.join("data").join("v5").join("feed-0.json");
    let mut policy=V::Null;
    if file.exists(){
        use std::os::windows::fs::MetadataExt;
        let m=fs::symlink_metadata(&file)?;
        if !m.is_file()||m.file_attributes()&0x400!=0||m.len()>8_388_608{return Err("安全策略缓存不安全".into())}
        let data:V=serde_json::from_slice(&fs::read(&file)?)?;
        policy=verify(&data["envelope"],0)?;
    }
    approved_asset(&v,r,&policy,&Version::parse(VERSION)?,running).ok_or_else(||"没有可验证的V5安装包".into())
}
fn releases() -> R {
    if !installer::automatic_supported(){return Err("仅正式安装版提供在线升级".into())}
    let list=official_releases()?;
    let kind=installer::install_kind();
    let can_install=installer::automatic_supported();
    let Some((version,r))=release_notice08::pick_release(&list) else {
        return Ok(json!({"phase":"current","message":"尚无适用于当前版本的 V5 正式发行版","lastCheckedAt":biz::now(),"updateAvailable":false,"awaitingConsent":false,"installKind":kind,"automaticInstallSupported":can_install}));
    };
    let policy=verify(&cache(0)["envelope"],0).unwrap_or_default();
    let current=Version::parse(VERSION)?;
    let running=pe12::running_build();
    let asset=approved_asset(&version,r,&policy,&current,running);
    let valid_policy=asset.is_some()||policy_allows(&version,&policy,&current,running);
    let new=version.major==5&&(version>current||asset.is_some());
    Ok(json!({"phase":if new{"available"}else{"current"},
       "message":if !valid_policy{format!("v{version} 尚不满足签名安全策略，未启用下载")}
         else if new&&asset.is_none(){format!("发现 v{version}，但无对应的可信发行包")}
          else if new&&version==current{format!("发现 v{version} 安全修复整包（构建 {}），确认后同版本重装并重启",asset.as_ref().unwrap()["securityBuild"])}
         else if new&&can_install{format!("发现 v{version}，确认后将自动安装并重启")}
         else if new{format!("发现 v{version}，当前运行方式仅下载校验")}
         else{format!("当前已是最新正式版 v{version}")},
       "lastCheckedAt":biz::now(),"latestVersion":version.to_string(),"releaseNotes":r["body"],
       "updateAvailable":new,"verifiedAsset":asset,"installKind":kind,"automaticInstallSupported":can_install,
       "awaitingConsent":asset.is_some(),"updatePromptSerial":biz::now()}))
}
static RELEASE_CHECKING:std::sync::atomic::AtomicBool=std::sync::atomic::AtomicBool::new(false);
struct CheckingRelease;
impl Drop for CheckingRelease {fn drop(&mut self){ RELEASE_CHECKING.store(false,std::sync::atomic::Ordering::Release); }}
static OFFER_MEMORY:OnceLock<Mutex<release_notice08::ConsentMemory>>=OnceLock::new();
fn offer_memory()->&'static Mutex<release_notice08::ConsentMemory>{OFFER_MEMORY.get_or_init(Default::default)}
fn downloaded_file_present(asset:&V)->bool{
    let Some(version)=asset["version"].as_str().and_then(|s|Version::parse(s).ok())else{return false};
    if version.major!=5 || !version.pre.is_empty() || !version.build.is_empty(){return false}
    if asset["kind"]!="installed"{return false}
    let name=format!("LifeAfterLauncher-Setup-{version}.exe");
    if asset["name"]!=name{return false}
    let Some(size)=asset["size"].as_u64().filter(|n|(1024..=536870912).contains(n)) else{return false};
    use std::os::windows::fs::MetadataExt;
    let folder=biz::folder().join("downloads");
    fs::symlink_metadata(&folder).is_ok_and(|m|m.is_dir()&&m.file_attributes()&0x400==0)
       && fs::symlink_metadata(folder.join(name)).is_ok_and(|m|m.is_file()&&m.file_attributes()&0x400==0&&m.len()==size)
}
fn check(manual:bool) -> R {
    if !installer::automatic_supported(){return Err("仅正式安装版提供在线升级".into())}
    let _g = CHECK.try_lock().map_err(|_| "正在检查更新")?;
    if installer::pending(){return Err("正在进行安装交接".into())}
    let previous = state();
    RELEASE_CHECKING.store(true,std::sync::atomic::Ordering::Release);
    let checking=CheckingRelease;
    let mut v = previous.clone();
    v["phase"] = json!("checking");
    emit("update", &v);
    let mut data = releases().unwrap_or_else(
        |e| json!({"phase":"error","message":"检查更新失败","error":e.to_string()}),
    );
    let mut memory=offer_memory().lock().unwrap();
    let historical = if previous["lastDownloadedAsset"].is_object(){ &previous["lastDownloadedAsset"] }
        else if previous["phase"]=="downloaded"{ &previous["verifiedAsset"] }
        else { &V::Null };
    if historical.is_object(){ data["lastDownloadedAsset"]=historical.clone(); }
    // Consult only a server-derived, verified asset name. A regular file of the
    // expected size is not a fresh digest verification; the UI expressly says so.
    let matching=historical.is_object() && historical==&data["verifiedAsset"];
    let local_present=matching && downloaded_file_present(&data["verifiedAsset"]);
    let restore_completed=!manual && !previous["awaitingConsent"].as_bool().unwrap_or(false) && matching && !installer::automatic_supported();
    memory.offer(&mut data,manual || (restore_completed && !local_present),biz::now());
    if restore_completed && local_present {
        memory.hold(&data);
        data["phase"]=json!("downloaded");
        data["message"]=json!("此前下载并校验；本次未复验");
        data["awaitingConsent"]=json!(false);
        data["updatePostponed"]=json!(false);
    }
    drop(memory);
    biz::save("release.json", &data)?;
    drop(checking);
    if data["verifiedAsset"]["version"].is_string() && previous["downloadRoute"]["version"]!=data["verifiedAsset"]["version"] { probe_routes(); }
    let s = state();
    emit("update", &s);
    Ok(
        json!({"ok":data["phase"]!="error","error":data["error"],"data":s,"updateAvailable":data["updateAvailable"]}),
    )
}
const NOTICE_POLL_SECONDS: u64 = 60;
const COMPONENT_POLL_SECONDS: u64 = 15 * 60;
fn release_due(frequency: &str, last: u64, now: u64) -> bool {
    let days = match frequency {
        "daily" => 1,
        "weekly" => 7,
        "monthly" => 30,
        _ => return false,
    };
    now.saturating_sub(last) >= days * 86400000
}
pub(super) fn start() {
    // Local portable test builds cannot contact live release or hotfix channels.
    if !installer::automatic_supported(){return}
    // Announcements and signed component/updater policy must be refreshed
    // even when optional release checks are configured as "startup only".
    if cache(0).is_null() {
        if let Ok(c) = read_old() {
            let _ = biz::save("feed-0.json", &c);
            emit("notices", &json!(true))
        }
    }

    thread::spawn(|| loop {
        let _ = scan(0);
        // Re-evaluate cached notices even if the signed sequence is unchanged.
        emit("notices", &json!(true));
        thread::sleep(Duration::from_secs(NOTICE_POLL_SECONDS));
    });
    thread::spawn(|| loop {
        check13::run(false);
        emit("notices", &json!(true));
        thread::sleep(Duration::from_secs(COMPONENT_POLL_SECONDS));
    });
    probe_routes();
    let _ = check(false);
    let mut last = biz::now();
    loop {
        thread::sleep(Duration::from_secs(NOTICE_POLL_SECONDS));
        let last_checked = state()["lastCheckedAt"].as_u64().unwrap_or(0);
        if required_policy() || release_due(prefs()["frequency"].as_str().unwrap_or("startup"), last.max(last_checked), biz::now()) {
            last = biz::now();
            let _ = check(false);
        }
    }
}
#[test]
fn dot_poll_policy_is_independent_of_release_preference() {
    let day=86400000;
    assert_eq!(NOTICE_POLL_SECONDS,60);
    assert_eq!(COMPONENT_POLL_SECONDS,900);
    assert!(!release_due("startup",0,100*day));
    assert!(!release_due("daily",100,100+day-1));
    assert!(release_due("daily",100,100+day));
    assert!(!release_due("weekly",100,100+6*day));
    assert!(release_due("weekly",100,100+7*day));
    assert!(release_due("monthly",100,100+30*day));
    assert!(!release_due("daily",day,0));
}

pub(super) fn request(op: &str, x: &V, y: &V) -> R {
    match op {
        "getNotices" | "getNoticeArchive" => {
            let archive = op == "getNoticeArchive";
            let mut a = messages(archive);
            if !archive && x != true {
                let p = prefs();
                let seen = SEEN.lock().unwrap();
                a.retain(|m| {
                    if y == true {
                        m["id"]!="__security_update" && p["read"][m["digest"].as_str().unwrap()] != true
                    } else {
                        !seen.contains(&m["digest"])
                    }
                })
            }
            return Ok(json!({"ok":true,"messages":a}));
        }
        "noticePresented" | "acknowledgeNotice" => {
            let m = messages(false)
                .into_iter()
                .find(|m| ["id", "version", "digest"].iter().all(|k| m[*k] == x[*k]))
                .ok_or("公告已变化")?;
            if m["id"]=="__security_update" {
                if op=="noticePresented" {SEEN.lock().unwrap().push(m["digest"].clone());}
                return Ok(ok(V::Null));
            }
            if op == "acknowledgeNotice" || prefs()["read"][m["digest"].as_str().unwrap()] == true {
                let mut seen = prefs()["dateSeen"].clone();
                seen[m["digest"].as_str().unwrap()] =
                    json!(chrono::Local::now().format("%F").to_string());
                put("dateSeen", seen)?;
            }
            if op == "acknowledgeNotice" {
                if m["type"] == "disclaimer" && x["agreed"] != true {
                    return Err("请先同意免责声明".into());
                }
                let mut r = prefs()["read"].clone();
                r[m["digest"].as_str().unwrap()] = json!(true);
                put("read", r)?
            }
            SEEN.lock().unwrap().push(m["digest"].clone());
            return Ok(ok(V::Null));
        }
        "hotfixDetails" => return Ok(details(x == true)),
        "hotfixNotices" => return Ok(hotfix_notices()),
        "hotfixJobs" => return Ok(ui::jobs()),
        "hotfixAction" => return ui::action(x, y),
        "checkForUpdates" => return check(true),
        "detectDownload" if !test() && installer::automatic_supported() => return detect(),
        "importLegacyUpdatePrefs" => {
            let folder=profiles::installed_data().ok_or("未找到 4.1 安装版的数据目录")?;
            let path=folder.join("background-settings.json");
            use std::os::windows::fs::MetadataExt;
            if fs::symlink_metadata(&folder)?.file_attributes()&0x400!=0
              || fs::symlink_metadata(&path)?.file_attributes()&0x400!=0 || !path.is_file() || path.metadata()?.len()>1_048_576 {
                return Err("旧设置不是安全的普通文件".into());
            }
            let legacy:V=serde_json::from_slice(&fs::read(&path)?)?;
            let _g=SETTINGS.lock().unwrap();
            let mut p=prefs();
            if !release_notice08::copy_update_prefs(&legacy,&mut p){return Err("未发现可迁移的更新设置".into());}
            biz::save("preferences.json",&p)?;drop(_g);
            probe_routes();
        }
        "setUpdateFrequency"
            if matches!(x.as_str(), Some("startup" | "daily" | "weekly" | "monthly")) =>
        {
            put("frequency", x.clone())?
        }
        "setUpdateSource" if matches!(x.as_str(), Some("auto" | "github" | "gitee" | "cnb")) => {
            put("updateSource", x.clone())?;
            probe_routes()
        }
        "setCnbThreads" if matches!(x.as_u64(), Some(1 | 2 | 4 | 8 | 16)) => {
            put("cnbThreads", x.clone())?
        }
        "acknowledgeInstalledUpdateResult"=>return installer::acknowledge(x),
        "confirmInstalledUpdate" => return download(x),
        "postponeInstalledUpdate" => {
            if crate::PORTABLE || (!test() && !installer::automatic_supported()){return Err("仅正式安装版提供在线升级".into())}
            let _guard=CHECK.try_lock().map_err(|_|"正在检查或下载更新，请稍后重试")?;
            if installer::pending(){return Err("正在进行安装交接".into())}
            let mut v = state();
            if !release_notice08::matches_offer(&v,x){return Err("更新信息已变化，请重新检查".into())}
            offer_memory().lock().unwrap().hold(&v);v["updatePostponed"]=json!(true);
            v["awaitingConsent"] = json!(false);
            biz::save("release.json", &v)?;
            emit("update", &v)
        }
        "noticeMode" if matches!(x.as_str(), Some("daily" | "never" | "always")) => {
            put("noticeMode", x.clone())?
        }
        "getUpdateState" => (),
        _ => return Err("当前版本尚不支持该操作".into()),
    }
    Ok(ok(state()))
}
#[test]
fn signed_cache() -> R<()> {
    if profiles::installed_data().is_some_and(|d| d.join("remote-notices.json").exists()) {
        let mut c = read_old()?;
        let v = verify(&c["envelope"], 0)?;
        println!(
            "verified notices #{} archive {}",
            v["sequence"],
            c["archive"].as_array().unwrap().len()
        );
        c["envelope"]["payload"] = json!("AAAA");
        assert!(verify(&c["envelope"], 0).is_err())
    }
    Ok(())
}
#[cfg(test)]
fn verified_asset_for(v:&Version,r:&V,kind:&str)->Option<V>{
    if kind!="installed"{return None}
    approved_asset(v,r,&V::Null,&Version::parse(VERSION).ok()?,0)
}
fn official_asset(v: &Version, r: &V, kind:&str) -> Option<V> {
    if kind!="installed"{return None}
    if v.major != 5
        || !v.pre.is_empty()
        || !v.build.is_empty()

    {
        return None;
    }
    if r["tag_name"]!=format!("v{v}")||r["draft"]==true||r["prerelease"]==true{return None}
    let name=format!("LifeAfterLauncher-Setup-{v}.exe");
    let mut matching=r["assets"].as_array()?.iter().filter(|a|a["name"]==name);
    let a=matching.next()?;
    if matching.next().is_some(){return None}
    if a["browser_download_url"] != format!("{GH}/v{v}/{name}")
        || !(1024..=536870912).contains(&a["size"].as_u64()?)
    {
        return None;
    }
    let digest = a["digest"].as_str()?.strip_prefix("sha256:")?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(
        json!({"size":a["size"],"name":name,"digest":digest.to_ascii_lowercase(),"version":v.to_string(),"kind":kind}),
    )
}
fn download(token:&V) -> R {
    if !installer::automatic_supported(){return Err("仅正式安装版提供在线升级".into())}
    let _g = CHECK.try_lock().map_err(|_| "正在检查或下载更新，请稍后重试")?;
    let mut v = state();
    if test() || installer::pending() || !release_notice08::matches_offer(&v,token) {
        return Err("请重新检查更新".into());
    }
    installer::ensure_handoff_host()?;
    let current = releases()?;
    let a = &current["verifiedAsset"];
    if a.is_null() || v["verifiedAsset"] != *a || v["installKind"]!=current["installKind"] || v["automaticInstallSupported"]!=current["automaticInstallSupported"] {
        return Err("更新信息变化，请重新检查".into());
    }
    v["awaitingConsent"]=json!(false);
    let name = a["name"].as_str().unwrap();
    let dir=installer::download_dir()?;
    let dest = dir.join(name);
    let src = v["updateSource"].as_str().unwrap_or("auto").to_owned();
    let ver=a["version"].as_str().unwrap();
    let route=if src=="auto" && (v["downloadRoute"]["version"]!=ver||v["downloadRoute"]["preference"]!="auto"){cdn13::measure("auto",ver)}else{v["downloadRoute"].clone()};
    if route.is_object(){let _=put("downloadRoute",route.clone());v["downloadRoute"]=route.clone();}
    let chosen=route["source"].as_str().unwrap_or("cnb");
    let mut error=String::new();
    for (i,(k,base)) in cdn13::order(&src,chosen).into_iter().enumerate(){
        let url=format!("{base}/v{ver}/{name}");
        let (max_parallel,max_chunk)=ui::transfer();
        let n=if k=="cnb"{v["cnbThreads"].as_u64().unwrap_or(8).clamp(1,max_parallel)}else{1};
        v["activeSource"]=json!(k);v["transferAttempt"]=json!(i+1);v["activeThreads"]=json!(n);v["phase"]=json!("downloading");
        v["message"]=json!(if i>0{"原线路未完成，切换到备用线路"}else{"准备下载已确认的安装包"});
        v["progress"]=json!(0);v["bytesPerSecond"]=json!(0);emit_download(&v);
        let run=cdn13::transfer(k,&url,a,&dir,&dest,&mut v,n as usize,max_chunk);
        take_release_progress();
        match run {
            Ok(()) => {
                v["progress"]=json!(100);v["receivedBytes"]=a["size"].clone();v["expectedBytes"]=a["size"].clone();v["bytesPerSecond"]=json!(0);
                offer_memory().lock().unwrap().hold(&v);
                v["phase"] = json!("downloaded");
                v["message"] = json!("已下载并校验，当前运行方式不自动安装");
                v["lastDownloadedAsset"]=a.clone();
                v["filePath"]=json!(dest);
                v["updatePostponed"]=json!(false);
                v["awaitingConsent"] = json!(false);
                biz::save("release.json", &v)?;
                if current["automaticInstallSupported"]==true && a["kind"]=="installed"{
                    v["phase"]=json!("install_preparing");
                    v["message"]=json!("已校验发行包，正在准备独立升级工作器");
                    emit_download(&v);
                    if let Err(e)=installer::prepare(a,&dest){
                        v["phase"]=json!("install_failed");v["error"]=json!(e.to_string());v["message"]=json!("升级工作器未就绪，启动器保持运行");
                        biz::save("release.json",&v)?;emit("update",&v);return Err(e);
                    }
                    v["phase"]=json!("handoff");
                    v["message"]=json!("升级工作器已就绪，等待启动器安全退出");
                    if let Err(e)=biz::save("release.json",&v){installer::cancel_handoff();return Err(e.into())}
                    emit("update",&v);
                    return Ok(json!({"ok":true,"restartRequired":true,"path":dest,"data":v}));
                }
                v["phase"]=json!("install_failed");v["message"]=json!("安装身份已经变化，未自动安装");
                biz::save("release.json",&v)?;emit("update",&v);
                return Err("安装身份已经变化，请修复或重新检查".into());
            }
            Err(e) => { if !error.is_empty(){error.push_str("；")} error.push_str(&format!("{k}: {e}")); },
        }
    }
    v["phase"] = json!("error");
    v["message"] = json!("下载失败");
    v["error"] = json!(error);
    v["awaitingConsent"] = json!(false);
    biz::save("release.json", &v)?;
    emit("update", &v);
    Err(error.into())
}
fn applicable(c: &V) -> bool {
    let parse = |k: &str| {
        c[k].as_str()
            .and_then(|s| Version::parse(s).ok())
            .filter(|v| v.major == 5)
    };
    let v = pe12::base_version();
    matches!(c["runtime"].as_str(), Some("native-win32-v5" | pe12::RUNTIME))
        && parse("minVersion").is_some_and(|n| n <= v)
        && parse("maxVersion").is_some_and(|n| n >= v)
}
fn hotfix_notices() -> V { ui::notices() }
#[test]
fn local_test_build_has_no_formal_release_offer(){
    let mut v=json!({"phase":"available","awaitingConsent":true,"updateAvailable":true,"automaticInstallSupported":true,"verifiedAsset":{"kind":"portable"}});
    disabled_release_state(&mut v,true);
    assert_eq!(v["phase"],"local_test");assert_eq!(v["awaitingConsent"],false);assert_eq!(v["automaticInstallSupported"],false);assert!(v["verifiedAsset"].is_null());
    let r=json!({"tag_name":"v5.1.0","assets":[{"name":"LifeAfterLauncher-Portable-5.1.0.zip","browser_download_url":format!("{GH}/v5.1.0/LifeAfterLauncher-Portable-5.1.0.zip"),"size":2048,"digest":format!("sha256:{}","c".repeat(64))}]});
    assert!(verified_asset_for(&Version::new(5,1,0),&r,"portable").is_none());
}
#[test]
fn update_isolation() {
    let running=Version::parse(VERSION).unwrap();
    // Tests run against both preview and actual formal-version builds. The
    // candidate must always be strictly newer than the compiled runtime.
    let target=Version::new(5,running.minor.checked_add(1).unwrap(),0);
    let name=format!("LifeAfterLauncher-Setup-{target}.exe");
    let mut r=json!({"tag_name":format!("v{target}"),"assets":[{"name":name,"size":2048,
        "browser_download_url":format!("{GH}/v{target}/{name}"),"digest":format!("sha256:{}","a".repeat(64))}]});
    assert!(verified_asset_for(&Version::new(4,1,0),&r,"installed").is_none());
    let accepted=verified_asset_for(&target,&r,"installed").expect("newer exact setup asset must be accepted");
    assert_eq!(accepted["kind"],"installed");assert_eq!(accepted["version"],target.to_string());
    assert_eq!(accepted["name"],name);assert_eq!(accepted["size"],2048);assert_eq!(accepted["digest"],"a".repeat(64));
    assert!(verified_asset_for(&target,&r,"portable").is_none());
    let mut duplicate=r.clone();duplicate["assets"].as_array_mut().unwrap().push(r["assets"][0].clone());
    assert!(verified_asset_for(&target,&duplicate,"installed").is_none());
    // Exact same formal version is not a permitted target without authenticated
    // security-revision metadata; explicitly reject even correct name + digest.
    if running.pre.is_empty(){
        let n=format!("LifeAfterLauncher-Setup-{running}.exe");
        let same=json!({"tag_name":format!("v{running}"),"assets":[{"name":n,"size":2048,"browser_download_url":format!("{GH}/v{running}/{n}"),"digest":format!("sha256:{}","a".repeat(64))}]});
        assert!(verified_asset_for(&running,&same,"installed").is_none());
    }
    r["assets"][0]["browser_download_url"] = json!("https://invalid.invalid/");
    assert!(verified_asset_for(&target,&r,"installed").is_none());
    assert!(!applicable(
        &json!({"minVersion":"4.1.0","maxVersion":"5.0.0"})
    ))
}
pub fn probe() {
    let report = thread::scope(|scope| {
        let release = scope.spawn(|| {
            releases()
                .map(|r| r["latestVersion"].clone())
                .unwrap_or_else(|e| json!(e.to_string()))
        });
        let route = scope.spawn(|| {
            detect()
                .map(|s| s["downloadRoute"].clone())
                .unwrap_or_else(|e| json!(e.to_string()))
        });
        let jobs: Vec<_> = (0..3)
            .map(|i| {
                scope.spawn(move || {
                    let result = scan(i);
                    let mut v = json!({"network":result.is_ok()});
                    if i == 0 && result.is_err() {
                        if let Ok(c) = read_old() {
                            let _ = biz::save("feed-0.json", &c);
                        }
                    }
                    v["sequence"] =
                        verify(&cache(i)["envelope"], i).unwrap_or_default()["sequence"].clone();
                    v
                })
            })
            .collect();
        let feeds: Vec<_> = jobs.into_iter().map(|t| t.join().unwrap()).collect();
        json!({"latest":release.join().unwrap(),"route":route.join().unwrap(),"feeds":feeds,"active":messages(false).len(),"archive":messages(true).len()})
    });
    let _ = biz::save("report.json", &report);
}

#[test]
fn same_version_setup14_requires_binding(){
    let v=Version::new(5,0,0);
    let name="LifeAfterLauncher-Setup-5.0.0.exe";
    let r=json!({"tag_name":"v5.0.0","assets":[{"name":name,"size":2048,"digest":format!("sha256:{}","a".repeat(64)),"browser_download_url":format!("{GH}/v5.0.0/{name}")}]});
    let mut f=json!({"updatePolicy":{"minimumVersion":"5.0.0","minimumBuild":8,"setup":{"version":"5.0.0","securityBuild":8,"sha256":"a".repeat(64)}}});
    assert!(!policy_allows(&v,&f,&v,7));
    assert!(policy_allows(&v,&f,&v,8));
    assert!(policy_allows(&v,&f,&v,9));
    assert!(!policy_allows(&v,&f,&Version::parse("5.0.1").unwrap(),9));
    assert_eq!(approved_asset(&v,&r,&f,&v,7).unwrap()["securityBuild"],8);
    assert!(approved_asset(&v,&r,&f,&v,8).is_none());
    assert!(approved_asset(&v,&r,&V::Null,&v,0).is_none());
    f["updatePolicy"]["setup"]["sha256"]=json!("b".repeat(64));
    assert!(approved_asset(&v,&r,&f,&v,1).is_none());
}
