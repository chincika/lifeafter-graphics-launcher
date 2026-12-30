use super::*;
#[derive(Default)]
pub(super) struct ConsentMemory {asset:V, serial:u64, held:bool}
impl ConsentMemory {
    pub(super) fn offer(&mut self,data:&mut V,manual:bool,now:u64) {
        let asset=&data["verifiedAsset"];
        if !asset.is_object() || data["updateAvailable"]!=true {return}
        if manual || &self.asset!=asset || self.serial==0 {
            self.asset=asset.clone();self.serial=now.max(self.serial.saturating_add(1));self.held=false;
        }
        data["updatePromptSerial"]=json!(self.serial);data["awaitingConsent"]=json!(!self.held);data["updatePostponed"]=json!(self.held);
    }
    pub(super) fn hold(&mut self,v:&V) {self.asset=v["verifiedAsset"].clone();self.serial=v["updatePromptSerial"].as_u64().unwrap_or(self.serial);self.held=true;}
}
pub(super) fn matches_offer(v:&V,token:&V)->bool {token.as_u64().is_some() && token.as_u64()==release_stamp(v)}
pub(super) fn release_stamp(v: &V) -> Option<u64> {
    (v["awaitingConsent"] == true && v["updateAvailable"] == true && v["verifiedAsset"].is_object())
        .then(||v["updatePromptSerial"].as_u64()).flatten().filter(|n| *n>0)
}
pub(super) fn copy_update_prefs(old:&V,settings:&mut V)->bool {
    let mut n=0;
    if matches!(old["updateFrequency"].as_str(),Some("startup"|"daily"|"weekly"|"monthly")){settings["frequency"]=old["updateFrequency"].clone();n+=1}
    if matches!(old["updateSource"].as_str(),Some("auto"|"github"|"cnb"|"gitee")){settings["updateSource"]=old["updateSource"].clone();n+=1}
    if matches!(old["cnbThreads"].as_u64(),Some(1|2|4|8|16)){settings["cnbThreads"]=old["cnbThreads"].clone();n+=1}
    n>0
}
fn stable_str(s: &str) -> Option<Version> {
    Version::parse(s).ok().filter(|v|v.pre.is_empty() && v.build.is_empty())
}
pub(super) fn pick_release(list:&V)->Option<(Version,&V)> {
    list.as_array()?.iter().filter(|r|r["draft"]!=true && r["prerelease"]!=true)
      .filter_map(|r|Some((stable_str(r["tag_name"].as_str()?.trim_start_matches('v'))?,r)))
      .filter(|(v,_)|v.major==5).max_by_key(|(v,_)|v.clone())
}
pub(super) fn validate_notices(v:&V)->bool {
    let Some(rows)=v["messages"].as_array() else {return false};
    let identity=|s:&str,version:bool| (1..=80).contains(&s.len()) && s.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_'||b==b'-'||(version&&b==b'.'));
    let valid_date=|v:&V|v.as_str().and_then(|s|chrono::DateTime::parse_from_rfc3339(s).ok()).is_some();
    let mut seen=HashSet::new();
    if !v["updatePolicy"].is_null() {
        let p=&v["updatePolicy"];
        if p["minimumVersion"].as_str().and_then(stable_str).is_none() || !p["minimumBuild"].as_u64().is_some_and(|b|b<=9_007_199_254_740_991){return false}
    }
    rows.len()<=50 && rows.iter().all(|m|{
        let (Some(id),Some(ver))=(m["id"].as_str(),m["version"].as_str()) else{return false};
        id!="__security_update" && identity(id,false) && identity(ver,true) && seen.insert((id,ver)) &&
        matches!(m["type"].as_str(),Some("notice"|"risk"|"disclaimer")) &&
        m["title"].as_str().is_some_and(|s|s.encode_utf16().count()<=120) &&
        m["body"].as_str().is_some_and(|s|s.encode_utf16().count()<=12000) &&
        valid_date(&m["expiresAt"]) && (m["startsAt"].is_null() || valid_date(&m["startsAt"])) &&
        ["minVersion","maxVersion"].iter().all(|&k|m[k].is_null() || m[k].as_str().and_then(stable_str).is_some())
    })
}
pub(super) fn security_message(feed:&V,version:&str,build:u64)->Option<V> {
    let p=&feed["updatePolicy"];
    let min=stable_str(p["minimumVersion"].as_str()?)?;
    let floor=p["minimumBuild"].as_u64()?;
    let now=Version::parse(version).ok()?;
    if now>min || (now==min && build>=floor) {return None}
    Some(json!({"id":"__security_update","version":format!("{min}-{floor}"),"digest":format!("native-policy-{min}-{floor}"),"type":"notice","title":"必须安装安全更新","body":format!("当前启动器 {version} 未满足已验证安全策略（最低 v{min}，安全修订 {floor}）。请在「消息与更新」确认并完成兼容更新；仍可恢复官方配置。"),"active":true,"sequence":feed["sequence"]}))
}
pub(super) fn available_notice(m:&V,archive:bool,index:usize,now:chrono::DateTime<chrono::Utc>,v:&Version)->Option<bool> {
    let time=|k:&str|m[k].as_str().and_then(|s|chrono::DateTime::parse_from_rfc3339(s).ok());
    let bound=|k:&str|m[k].as_str().and_then(stable_str);
    if time("startsAt").is_some_and(|t|t>now) {return None}
    let active=index==0 && time("expiresAt").is_some_and(|t|t>now) && bound("maxVersion").is_none_or(|n|&n>=v) && bound("minVersion").is_none_or(|n|&n<=v);
    (active || archive).then_some(active)
}
pub(super) struct PartialFile(pub(super) PathBuf);
impl Drop for PartialFile {
    fn drop(&mut self) {let _=fs::remove_file(&self.0);}
}
#[cfg(test)]
mod tests {
 use super::*;
 fn item()->V{json!({"id":"welcome","version":"a.1","type":"notice","title":"标题","body":"正文","expiresAt":"2099-01-01T00:00:00+08:00"})}
 #[test] fn reject_broken_feed_before_cache_replace(){let a=item();assert!(validate_notices(&json!({"messages":[a]})));assert!(!validate_notices(&json!({"messages":[a,a]})));for (k,x) in [("id",json!("bad id")),("id",json!("__security_update")),("type",json!("bad")),("expiresAt",json!("bad")),("minVersion",json!("abc")),("body",json!(false))]{let mut a=item();a[k]=x;assert!(!validate_notices(&json!({"messages":[a]})))}assert!(!validate_notices(&json!({"messages":[],"updatePolicy":{"minimumVersion":"5.0.0","minimumBuild":-1}}))); }
 #[test] fn future_not_leaked_expired_only_archived(){let n=chrono::Utc::now();let ver=Version::new(5,0,0);let mut a=item();a["startsAt"]=json!("2098-01-01T00:00:00Z");assert_eq!(available_notice(&a,true,0,n,&ver),None);a["startsAt"]=V::Null;a["expiresAt"]=json!("2000-01-01T00:00:00Z");assert_eq!(available_notice(&a,true,0,n,&ver),Some(false));assert_eq!(available_notice(&a,false,0,n,&ver),None);}
 #[test] fn security_policy_honors_version_and_equal_build(){let f=json!({"updatePolicy":{"minimumVersion":"5.0.0","minimumBuild":3}});assert!(security_message(&f,"5.0.0-preview",4).is_some());assert!(security_message(&f,"5.0.0",2).is_some());assert!(security_message(&f,"5.0.0",3).is_none());assert!(security_message(&f,"5.1.0",0).is_none());}
 #[test] fn independent_major_release_selection(){let l=json!([{"tag_name":"v6.0.0"},{"tag_name":"v5.1.0"},{"tag_name":"v5.2.0","draft":true},{"tag_name":"v5.3.0-alpha"},{"tag_name":"v4.1.0"}]);assert_eq!(pick_release(&l).unwrap().0,Version::new(5,1,0));assert!(pick_release(&json!([{"tag_name":"v4.1.0"}])).is_none());}
 #[test] fn legacy_import_is_whitelisted_and_preserves_user_state(){
    let mut p=json!({"theme":"dark","read":{"x":true}});assert!(copy_update_prefs(&json!({"updateFrequency":"weekly","updateSource":"gitee","cnbThreads":4,"trustedDevices":[1],"read":{},"theme":"light"}),&mut p));assert_eq!(p,json!({"theme":"dark","read":{"x":true},"frequency":"weekly","updateSource":"gitee","cnbThreads":4}));assert!(!copy_update_prefs(&json!({"updateSource":"untrusted","cnbThreads":0}),&mut p));
 }
 #[test] fn preference_and_postpone_route_roundtrip_in_isolated_bench_data() {
    assert!(crate::hub::test());
    let old=prefs();
    let prev=biz::load("release.json");
    let run=(||->R<()> {
      crate::hub::checked("setUpdateFrequency",&json!(["weekly"]),"")?;
      assert_eq!(crate::hub::checked("getUpdateState",&json!([]),"")?["data"]["frequency"],"weekly");
      assert!(crate::hub::checked("setUpdateFrequency",&json!(["invalid"]),"").is_err());
      biz::save("release.json",&json!({"phase":"available","awaitingConsent":true,"updateAvailable":true,"verifiedAsset":{"version":"5.1.0"},"updatePromptSerial":123}))?;
      assert!(crate::hub::checked("postponeInstalledUpdate",&json!([112]),"").is_err());
      assert!(crate::hub::checked("postponeInstalledUpdate",&json!([123]),"")?["data"]["awaitingConsent"]==false);
      assert!(crate::hub::checked("confirmInstalledUpdate",&json!([]),"").is_err());
      Ok(())
    })();
    biz::save("preferences.json",&old).unwrap();biz::save("release.json",&prev.unwrap_or_else(||json!({"phase":"idle"}))).unwrap();run.unwrap();
 }
 #[test] fn periodic_offer_keeps_serial_and_respects_postpone_but_manual_reopens(){
    let mut state=ConsentMemory::default();let mut v=json!({"verifiedAsset":{"version":"5.2.0","digest":"a"},"updateAvailable":true});
    state.offer(&mut v,false,10);assert_eq!(release_stamp(&v),Some(10));state.offer(&mut v,false,20);assert_eq!(release_stamp(&v),Some(10));
    state.hold(&v);state.offer(&mut v,false,21);assert_eq!(release_stamp(&v),None);
    state.offer(&mut v,true,22);assert_eq!(release_stamp(&v),Some(22));
    v["verifiedAsset"]["digest"]=json!("b");state.offer(&mut v,false,23);assert_eq!(release_stamp(&v),Some(23));assert!(!matches_offer(&v,&json!(22)));
 }
 #[test] fn consent_requires_verified_current_offer(){let mut v=json!({"updateAvailable":true,"verifiedAsset":{},"awaitingConsent":true,"updatePromptSerial":8});assert_eq!(release_stamp(&v),Some(8));v["awaitingConsent"]=json!(false);assert_eq!(release_stamp(&v),None);}
}
