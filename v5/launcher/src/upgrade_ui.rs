//! Presentation/exit gating for the full-package updater. Actual install eligibility and outcome are backend-owned.
use super::*;

pub fn local_test(v:&V)->bool{
    v["installKind"]=="portable" || v["phase"]=="local_test"
}
pub fn release_allowed(v:&V)->bool{
    !local_test(v) && v["installKind"]=="installed"
}
pub fn auto(v:&V)->bool{
    release_allowed(v) && v["automaticInstallSupported"]==true
}
pub fn offer_label(v:&V)->&'static str{
    if !release_allowed(v){"仅本地测试"}else if auto(v){"下载并安装"}else{"下载已验证更新"}
}
pub fn offer_body(v:&V)->&'static str{
    if local_test(v){"便携版仅供本地测试，不提供正式在线升级。正式版通过安装程序发行。"}
    else if auto(v) && v["upgradeFromVersion"].as_str().or(v["currentVersion"].as_str()).is_some_and(|s|s.trim_start_matches('v').starts_with("4.")) {
        "首次由 V4 升级：在原安装目录升级，旧数据原位保留。合法设置、游戏目录和启动记录按规则迁移。其他数据不冒充迁移成功。完成后自动启动 V5，无需另行卸载 V4。"
    }
    else if auto(v){"确认后下载并校验正式安装包。修改任务结束后，启动器将退出并在原安装目录升级，保留已有数据，再自动启动。不需要另行卸载旧版。"}
    else{"当前安装不满足自动升级条件。仅下载并校验正式安装包；请查看下载结果并手动处理。"}
}
pub fn manual_file(v:&V)->Option<&str>{
    if release_allowed(v) && v["phase"]=="downloaded" && v["awaitingConsent"]!=true{v["filePath"].as_str().filter(|p|!p.is_empty())}else{None}
}
pub fn install_busy(v:&V)->bool{
    matches!(v["phase"].as_str(),Some("checking"|"downloading"|"preparing"|"install_preparing"|"installing_preparing"|"handoff"|"waiting"|"awaiting_exit"|"installing"|"verifying"|"restarting"))
}
pub fn outcome(v:&V)->Option<&V>{
    let r=&v["installedUpdateResult"];
    if r.is_object() && matches!(r["phase"].as_str(),Some("done"|"error"|"failed"|"install_succeeded"|"install_failed")) {Some(r)}else{None}
}
pub fn outcome_success(r:&V)->bool{
    matches!(r["phase"].as_str(),Some("done"|"install_succeeded"))
}
pub fn phase_title(v:&V)->&'static str{
    if local_test(v){return "本地测试版";}
    if !release_allowed(v){return "未识别正式安装";}
    match v["phase"].as_str(){
        Some("preparing"|"install_preparing"|"installing_preparing")=>"正在准备安装",
        Some("handoff"|"waiting"|"awaiting_exit")=>"等待安全退出",
        Some("installing")=>"正在安装更新",
        Some("verifying")=>"正在验证安装",
        Some("restarting")=>"正在重新启动",
        Some("install_succeeded")=>"更新已安装",
        Some("install_failed")=>"安装未完成",
        Some("downloaded")=>"更新包已校验",
        Some("error") if outcome(v).is_some()=>"安装未完成",
        Some("error") if v["mandatory"]==true=>"安全更新未完成",
        Some("error")=>"更新未完成",
        Some("downloading") if v["mandatory"]==true=>"下载安全更新中",
        Some("downloading")=>"正在下载更新",
        Some("checking")=>"正在检查更新",
        _ if outcome(v).is_some()=>if outcome_success(outcome(v).unwrap()){"上次更新已安装"}else{"上次安装未完成"},
        _ if v["mandatory"]==true=>"需要安全更新",
        Some("current")=>"已是最新版本",
        Some("available")=>"发现新版本",
        _=>"等待检查更新",
    }
}
pub fn phase_detail(v:&V)->String{
    if local_test(v){return "不提供正式在线升级。".into();}
    if !release_allowed(v){return "请使用正式安装版进行升级。".into();}
    let msg=|fallback:&str| backend::trim(v["message"].as_str().unwrap_or(fallback),32);
    match v["phase"].as_str(){
        Some("downloading")=>format!("正在下载 {}% · {}",meter(v).unwrap_or(0),speed(v["bytesPerSecond"].as_f64())),
        Some("handoff"|"waiting"|"awaiting_exit")=>"当前任务安全结束后退出并安装。".into(),
        Some("preparing"|"install_preparing"|"installing_preparing")=>msg("正在核验安装条件和启动安装助手。"),
        Some("installing")=>msg("由独立安装助手执行，请勿关闭电源。"),
        Some("verifying")=>msg("安装后检查版本和程序完整性。"),
        Some("restarting")=>msg("正在重新打开启动器。"),
        Some("downloaded")=>msg("已校验安装包，尚未安装。"),
        Some("error"|"install_failed")=>backend::trim(v["error"].as_str().or(v["message"].as_str()).unwrap_or("请重新检查更新后重试。"),32),
        _ if outcome(v).is_some()=>{let r=outcome(v).unwrap();backend::trim(r["message"].as_str().or(r["error"].as_str()).unwrap_or(if outcome_success(r){"安装助手已确认完成。"}else{"安装未完成；可重新检查更新后重试。"}),32)},
        _ if v["mandatory"]==true=>"受限操作暂停，仍可恢复官方配置".into(),
        _=>msg("只接受适用于 v5 的已验证更新"),
    }
}
fn speed(bps:Option<f64>)->String{
    let Some(n)=bps.filter(|n|n.is_finite()&&*n>=0.) else{return "正在测量速度".into()};
    if n<1024.{format!("{n:.0} B/s")}else if n<1_048_576.{format!("{:.1} KiB/s",n/1024.)}else{format!("{:.2} MiB/s",n/1_048_576.)}
}
pub fn info_line(v:&V)->String{
    let Some(ver)=v["currentVersion"].as_str().filter(|s|!s.is_empty())else{return "查看版本状态与更新内容".into()};
    let time=v["lastCheckedAt"].as_u64().and_then(|ms|i64::try_from(ms).ok()).filter(|ms|*ms>0)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|dt|dt.with_timezone(&chrono::Local).format("%Y/%m/%d %H:%M:%S").to_string());
    if let Some(t)=time{format!("当前版本 v{ver} · 上次检查 {t}")}else{format!("当前版本 v{ver}")}
}
pub fn check_label(v:&V)->String{
    if let Some(p)=meter(v){return format!("{p}%")}
    match v["phase"].as_str(){Some("checking")=>"正在检查",Some("preparing"|"install_preparing"|"installing_preparing")=>"准备安装",
    Some("installing"|"verifying"|"restarting"|"handoff"|"awaiting_exit"|"waiting")=>"升级中",_=>"立即检查"}.into()
}
pub fn meter(v:&V)->Option<u64>{
    (release_allowed(v) && v["phase"]=="downloading").then(||v["progress"].as_u64().unwrap_or(0).min(100))
}
pub fn route_used(v:&V)->(String,String){
    let probed=&v["downloadRoute"];let source=v["activeSource"].as_str();
    let known=source.is_some_and(|s|matches!(s,"github"|"gitee"|"cnb"));
    if known && matches!(v["phase"].as_str(),Some("downloading"|"downloaded"|"preparing"|"install_preparing"|"installing_preparing"|"handoff"|"installing")){
        let name=hub::online::route_title(&json!({"source":source}));
        let switched=probed["source"].as_str().is_some_and(|s|matches!(s,"github"|"gitee"|"cnb")&&Some(s)!=source);
        let mut bits=Vec::new();
        if let Some(n)=v["transferAttempt"].as_u64().filter(|n|(1..=3).contains(n)){bits.push(format!("第 {n} 路"))}
        if switched{bits.push("已切换源".into())}
        let live_mode=match v["downloadMode"].as_str(){Some("ranged")=>Some("分段"),Some("stream")=>Some("单连接"),Some("parts")=>Some("分卷"),_=>None};
        if let Some(m)=live_mode{bits.push(m.into())}
        if let Some(n)=v["activeThreads"].as_u64().filter(|n|(1..=16).contains(n)){
            // Never use the configured/preferred thread count. Show the actual reported concurrency cap.
            bits.push(format!("{n} 线程"));
        }
        return(name,if bits.is_empty(){"当前安装包实际使用的下载源。".into()}else{bits.join(" · ")})
    }
    (hub::online::route_title(probed),probed["detail"].as_str().unwrap_or("点击重新检测以测试线路").into())
}
pub fn ready_exit(qa:bool,pending:bool,busy:bool,refreshing:bool,modal:bool)->bool{
    !qa && pending && !busy && !refreshing && !modal
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn consent_fails_closed_and_status_is_not_download_success(){
        let installed=json!({"installKind":"installed","automaticInstallSupported":true});
        assert!(auto(&installed));assert_eq!(offer_label(&installed),"下载并安装");
        assert!(offer_body(&installed).contains("原安装目录"));assert!(offer_body(&installed).contains("保留已有数据"));
        let mut first=installed.clone();first["upgradeFromVersion"]=json!("4.1.0");assert!(offer_body(&first).contains("旧数据原位保留"));assert!(offer_body(&first).contains("按规则迁移"));
        for v in [json!({}),json!({"installKind":"portable","automaticInstallSupported":true,"verifiedAsset":{"kind":"portable"},"awaitingConsent":true}),json!({"installKind":"portable","phase":"local_test"})]{
            assert!(!auto(&v));assert!(!release_allowed(&v));assert_eq!(offer_label(&v),"仅本地测试");
            assert!(manual_file(&v).is_none());
        }
        let manual=json!({"installKind":"installed","automaticInstallSupported":false});assert!(!auto(&manual));assert_eq!(offer_label(&manual),"下载已验证更新");
        let d=json!({"phase":"downloaded","installKind":"installed"});assert_eq!(phase_title(&d),"更新包已校验");assert!(outcome(&d).is_none());
        assert_eq!(phase_title(&json!({"phase":"current","installKind":"installed","installedUpdateResult":{"phase":"done"}})),"上次更新已安装");
        assert_eq!(phase_title(&json!({"phase":"current","installKind":"installed","installedUpdateResult":{"phase":"error"}})),"上次安装未完成");
        assert_eq!(phase_title(&json!({"installKind":"portable","phase":"available"})),"本地测试版");
    }
    #[test]fn handoff_requires_all_idle_and_never_qa(){
        assert!(ready_exit(false,true,false,false,false));
        assert!(!ready_exit(true,true,false,false,false));assert!(!ready_exit(false,false,false,false,false));assert!(!ready_exit(false,true,true,false,false));assert!(!ready_exit(false,true,false,true,false));assert!(!ready_exit(false,true,false,false,true));
        for p in ["preparing","handoff","installing","verifying","restarting"]{assert!(install_busy(&json!({"phase":p})));}
    }
}

