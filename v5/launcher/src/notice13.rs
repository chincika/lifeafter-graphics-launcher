//! Metadata from already verified notice feeds. Never turn archived text into an approval.
use super::*;
fn day(v:&V)->Option<String>{
    let t=chrono::DateTime::parse_from_rfc3339(v.as_str()?).ok()?;
    Some(t.with_timezone(&chrono::Local).format("%Y/%m/%d").to_string())
}
fn stamp(v:&V)->Option<String>{
    let ms=v.as_u64().and_then(|s|i64::try_from(s).ok())?;
    if ms==0{return None}
    Some(chrono::DateTime::from_timestamp_millis(ms)?.with_timezone(&chrono::Local).format("%Y/%m/%d").to_string())
}
pub fn tag(m:&V)->String{
    if m["hotfix"]==true{
        let prefix=if m["profile"]=="updater"{"更新器"}else{"热更新"};
        return m["version"].as_u64().map_or_else(||prefix.to_owned(),|n|format!("{prefix} #{n}"))
    }
    if m["id"]=="__security_update"{return "安全更新".into()}
    match m["type"].as_str(){Some("risk")=>"风险提示",Some("disclaimer")=>"免责声明",_=>"公告"}.into()
}
pub fn meta(m:&V,archive:bool,unread:&V)->String{
    let mut parts=vec![tag(m)];
    if archive && m["active"]==false{
        parts.push("已结束".into());
    }else if m["hotfix"]!=true && m["id"]!="__security_update"{
        if let Some(d)=m["digest"].as_str(){
            if unread.as_array().is_some_and(|a|a.iter().any(|o|o["digest"].as_str()==Some(d))){parts.push("未读".into());}
        }
    }
    if let Some(date)=day(&m["startsAt"]){parts.push(date)}
    else if let Some(date)=day(&m["expiresAt"]){parts.push(format!("有效至 {date}"))}
    else if m["hotfix"]==true{if let Some(date)=stamp(&m["at"]){parts.push(format!("收录于 {date}"))}}
    parts.join(" · ")
}
pub fn icon(m:&V)->u32{
    if m["hotfix"]==true{0xe72c}else if m["id"]=="__security_update"||matches!(m["type"].as_str(),Some("risk"|"disclaimer")){0xea18}else{0xea8f}
}
pub fn headline(m:&V)->String{
    let s=m["title"].as_str().unwrap_or("公告");
    if m["hotfix"]==true{format!("{} · {s}",tag(m))}else{s.into()}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test] fn notice13_download_route_reports_live_not_configured_concurrency(){
        let mut v=json!({"installKind":"installed","phase":"downloading","activeSource":"cnb","activeThreads":4,"downloadMode":"ranged","transferAttempt":1,"cnbThreads":16,"downloadRoute":{"source":"cnb"}});
        let (a,b)=crate::upgrade_ui::route_used(&v);assert_eq!(a,"CNB 国内 CDN");assert!(b.contains("4 线程")&&b.contains("第 1 路")&&b.contains("分段")&&!b.contains("16 线程"));
        v["activeSource"]=json!("gitee");v["activeThreads"]=json!(1);v["downloadMode"]=json!("parts");v["transferAttempt"]=json!(2);
        let (a,b)=crate::upgrade_ui::route_used(&v);assert_eq!(a,"Gitee");assert!(b.contains("已切换源")&&b.contains("第 2 路")&&b.contains("分卷")&&b.contains("1 线程"));
        v["phase"]=json!("current");assert_eq!(crate::upgrade_ui::route_used(&v).0,"CNB 国内 CDN");
    }
    #[test] fn notice13_meta_matches_signed_state_and_never_invents_dates(){
        let plain=json!({"type":"risk","digest":"a","active":true,"startsAt":"2026-12-28T15:00:00+08:00","expiresAt":"2026-12-30T15:00:00+08:00"});
        let unread=json!([{"digest":"a"}]);let p=meta(&plain,false,&unread);
        assert!(p.contains("风险提示 · 未读") && p.contains("2026/12/"));assert!(!p.contains("有效至"));
        let mut ended=plain.clone();ended["active"]=json!(false);ended["startsAt"]=V::Null;let e=meta(&ended,true,&unread);
        assert!(e.contains("已结束 · 有效至 2026/12/")&&!e.contains("未读"));
        let sec=json!({"id":"__security_update","type":"notice"});assert_eq!(meta(&sec,false,&V::Null),"安全更新");assert_ne!(icon(&sec),icon(&json!({})));
        let h=json!({"title":"更换下载器","hotfix":true,"profile":"updater","version":47,"at":1798513200000u64,"active":true});
        assert!(meta(&h,false,&V::Null).starts_with("更新器 #47 · 收录于 "));assert_eq!(headline(&h),"更新器 #47 · 更换下载器");
        assert_eq!(tag(&json!({"type":"disclaimer"})),"免责声明");assert_eq!(tag(&json!({"hotfix":true,"profile":"components","version":2})),"热更新 #2");
    }
}