use super::*;
use std::sync::atomic::{AtomicBool,Ordering};
const CHECKS:&str="native-hotfix-checks13.json";
static MANUAL:AtomicBool=AtomicBool::new(false);
static RECORD:OnceLock<Mutex<V>>=OnceLock::new();
fn records()->&'static Mutex<V>{RECORD.get_or_init(||{
    let mut s=biz::load(CHECKS).unwrap_or(json!({})); 
    if !s.is_object(){s=json!({})}
    for i in 1..=2{let p=profile(i);if s[p]["phase"]=="checking"{s[p]["phase"]=json!("unknown");s[p]["error"]=json!("上次检查未完成");}}
    Mutex::new(s)
})}
fn profile(i:usize)->&'static str{if i==2{"updater"}else{"components"}}
fn source(base:&str)->&'static str{if base==GH{"GitHub"}else{"Gitee"}}
fn bounded(s:&str)->String{s.chars().filter(|c|!c.is_control()).take(480).collect()}
#[derive(Debug)]
pub(super) struct Scan{
    source:Option<String>,sequence:u64,signature:&'static str,attempts:Vec<V>,pub(super) error:String,
}
fn verified_seq(i:usize,c:&V)->u64{verify(&c["envelope"],i).ok().and_then(|v|v["sequence"].as_u64()).unwrap_or(0)}
fn scan_with<F,T,S>(i:usize,old:&V,mut fetch:F,trust:T,mut save:S)->Result<Scan,Scan>
where F:FnMut(&str)->R, T:Fn(&V,usize)->R, S:FnMut(&V)->R<()>{
    let seq=trust(&old["envelope"],i).ok().and_then(|v|v["sequence"].as_u64()).unwrap_or(0);
    let mut r=Scan{source:None,sequence:seq,signature:"not_checked",attempts:vec![],error:String::new()};
    for base in [GH,GE] {
        let label=source(base);
        let env=match fetch(&format!("{base}/{}",FEEDS[i])){
            Ok(e)=>e,Err(e)=>{r.attempts.push(json!({"source":label,"phase":"network","error":bounded(&e.to_string())}));continue}
        };
        let feed=match trust(&env,i){
            Ok(f)=>f,Err(e)=>{if r.signature!="verified"{r.signature="failed"}r.attempts.push(json!({"source":label,"phase":"signature","error":bounded(&e.to_string())}));continue}
        };
        r.signature="verified";
        let n=feed["sequence"].as_u64().unwrap_or(0);
        if n<seq||(n==seq&&old["envelope"]["payload"]!=env["payload"]){
            r.attempts.push(json!({"source":label,"phase":"sequence","error":"清单序号倒退或内容冲突"}));continue
        }
        if n>seq{
            let mut c=json!({"envelope":env,"at":biz::now(),"source":base});
            if i==0&&seq>0{let mut h=vec![&old["envelope"]];h.extend(old["archive"].as_array().into_iter().flatten().take(19));c["archive"]=json!(h)}
            if let Err(e)=fit_archive(&mut c).and_then(|_|save(&c)){r.attempts.push(json!({"source":label,"phase":"cache","error":bounded(&e.to_string())}));break}
        }
        r.source=Some(label.into());r.sequence=n;r.attempts.push(json!({"source":label,"phase":"verified","sequence":n}));return Ok(r)
    }
    let lines=r.attempts.iter().map(|a|format!("{}：{}",a["source"].as_str().unwrap_or("镜像"),a["error"].as_str().unwrap_or("检查失败"))).collect::<Vec<_>>();
    r.error=if lines.is_empty(){"无可用签名清单".into()}else{lines.join("；")};
    Err(r)
}
pub(super) fn scan(i:usize)->Result<Scan,Scan>{
    scan_with(i,&cache(i),get,verify,|v|{biz::save(&format!("feed-{i}.json"),v)?;if i==0{if let Ok(f)=verify(&v["envelope"],0){crate::maintenance::accept(&f);}emit("notices",&json!(true))}Ok(())})
}
fn put(i:usize,row:V,persist:bool){
    let mut s=records().lock().unwrap();s[profile(i)]=row;
    if persist {if let Err(e)=biz::save(CHECKS,&s){crate::log(&format!("热更新检查结果未保存：{e}"));}}
}
fn current(i:usize)->V{
    let s=records().lock().unwrap();let r=s[profile(i)].clone();if r.is_object(){return r}
    let cached=cache(i);let n=verified_seq(i,&cached);
    json!({"profile":profile(i),"phase":"unknown","signature":if n>0{"cached"}else{"not_checked"},"sequence":n,"source":cached["source"].as_str().map(|s|if s==GH||s==GE{source(s)}else{s}),"checkedAt":null,"error":null,"attempts":[]})
}
fn start_row(i:usize)->V{
    let mut r=current(i);r["phase"]=json!("checking");r["startedAt"]=json!(biz::now());r
}
fn end_row(i:usize,r:Scan,stage_error:Option<String>)->V{
    let mut row=current(i);
    if let Some(s)=r.source{row["source"]=json!(s);row["lastVerifiedAt"]=json!(biz::now())}
    let e=stage_error.unwrap_or(r.error);
    row["phase"]=json!(if e.is_empty(){"ok"}else{"failed"});
    row["profile"]=json!(profile(i));row["checkedAt"]=json!(biz::now());row["signature"]=json!(r.signature);row["sequence"]=json!(r.sequence);
    row["attempts"]=json!(r.attempts);row["error"]=json!(if e.is_empty(){None}else{Some(e)});row
}
fn supported()->bool{!test()&&installer::automatic_supported()}
fn check_job(key:&str,i:usize,background:bool)->V{json!({"key":key,"profile":profile(i),"kind":"check","phase":"check","sequence":verified_seq(i,&cache(i)),"items":[],"index":0,"finished":false,"background":background,"bytes":0,"total":0,"message":"正在检查签名热更新清单"})}
pub(super) fn run(manual:bool){
    if !supported(){return}
    let _g=match SCAN.try_lock(){
        Ok(g)=>g,
        Err(_) if manual=>{
            MANUAL.store(true,Ordering::Release);ui::promote_check();
            let Ok(g)=SCAN.lock()else{return};
            // Join the ongoing check. If it ended before noticing this request
            // perform a new one, instead of leaking the manual request to the
            // next 15-minute background poll.
            if !MANUAL.swap(false,Ordering::AcqRel){return}
            g
        },
        Err(_)=>return,
    };
    ui::reset_check_visibility();
    let key=uuid::Uuid::new_v4().to_string();
    let mut had_changes=false;let mut failed=false;let mut manual_seen=manual;
    for i in 1..=2{
        manual_seen|=MANUAL.load(Ordering::Acquire);
        put(i,start_row(i),true);
        ui::announce(check_job(&key,i,!manual_seen));
        let (report,stage_error,has_transaction)=match scan(i){
            Ok(r)=>{
                let mut emitted=false;
                let result=ui::stage(i,|mut j|{if !emitted{emitted=true;ui::drop_check(&key);}j["manual"]=json!(manual_seen||MANUAL.load(Ordering::Acquire));ui::announce(j);});
                (r,result.err().map(|e|bounded(&e.to_string())),emitted)
            },
            Err(r)=>(r,None,false),
        };
        let row=end_row(i,report,stage_error);had_changes|=has_transaction;
        let bad=row["phase"]=="failed";failed|=bad;
        put(i,row.clone(),true);
        ui::drop_check(&key);
        if bad&&!has_transaction {
            let explicit=manual_seen||MANUAL.load(Ordering::Acquire);
            ui::announce(json!({"key":uuid::Uuid::new_v4().to_string(),"profile":profile(i),"kind":"check","phase":"failed","sequence":row["sequence"],"items":[],"finished":true,"background":!explicit,"manual":explicit,"error":row["error"],"message":"签名热更新检查未完成，保留先前组件"}));
        }
        if !bad{ui::clear_check_failure(profile(i));}
    }
    manual_seen|=MANUAL.swap(false,Ordering::AcqRel);
    if manual_seen&&!had_changes&&!failed{
        ui::announce(json!({"key":uuid::Uuid::new_v4().to_string(),"profile":"components","kind":"check","phase":"done","items":[],"finished":true,"background":false,"manual":true,"message":"检查完成，未发现需要更新的组件"}));
    }
    ui::reset_check_visibility();
    emit("notices",&json!(true));
}
pub(super) fn details()->V{
    let enabled=supported();let checking=SCAN.try_lock().is_err();
    let mut checks:Vec<_>=(1..=2).map(current).collect();
    if !enabled{for r in &mut checks{r["phase"]=json!("disabled");r["error"]=V::Null;}}
    let error=checks.iter().filter_map(|r|r["error"].as_str().filter(|s|!s.is_empty()).map(|e|format!("{}：{}",if r["profile"]=="updater"{"更新器"}else{"组件"},e))).collect::<Vec<_>>().join("；");
    let checked=checks.iter().filter_map(|r|r["checkedAt"].as_u64()).max();
    let latest=|i|verified_seq(i,&cache(i));
    let source=checks[0]["source"].clone();
    let items=ui::summary();
    ui::recover_jobs(&items);
    json!({"version":VERSION,"sequence":ui::active_seq(1),"updaterActiveSequence":ui::active_seq(2),"latest":latest(1),"updaterSequence":latest(2),"source":source,"checkedAt":checked,"checks":checks,"items":items,"jobs":ui::jobs(),"error":error,"checking":checking,"supported":enabled})
}
#[cfg(test)]
mod tests{
    use super::*;
    fn trust(env:&V,_i:usize)->R{if env["valid"]==true{Ok(env.clone())}else{Err("invalid signature fixture".into())}}
    #[test] fn source_sequence_and_errors_are_distinct(){
        let old=json!({"envelope":{"valid":true,"sequence":3,"payload":"x"},"source":GH});
        let mut saves=0;let r=scan_with(1,&old,|url|{
            if url.starts_with(GH){Ok(json!({"valid":false}))}else{Ok(old["envelope"].clone())}
        },trust,|_|{saves+=1;Ok(())}).unwrap();
        assert_eq!(saves,0);assert_eq!(r.source.as_deref(),Some("Gitee"));assert_eq!(r.signature,"verified");assert_eq!(r.attempts[0]["phase"],"signature");
        let r=scan_with(1,&old,|url|if url.starts_with(GH){Err("TLS fixture".into())}else{Ok(json!({"valid":true,"sequence":2,"payload":"stale"}))},trust,|_|panic!("must not save")).unwrap_err();
        assert!(r.error.contains("TLS fixture")&&r.error.contains("倒退"));assert_eq!(r.sequence,3);assert!(r.source.is_none());assert_eq!(r.signature,"verified");
        let r=scan_with(1,&old,|_|Ok(json!({"valid":true,"sequence":4,"payload":"new"})),trust,|_|Err("write failed".into())).unwrap_err();
        assert!(r.error.contains("write failed"));assert_eq!(r.sequence,3);
    }
}
#[test] fn review14_notice_size_roundtrip(){
 use ed25519_dalek::{Signer,SigningKey};
 let key=SigningKey::from_bytes(&[42;32]);let pk=key.verifying_key().to_bytes();let mut c=V::Null;
 for seq in 1..=21 {
 let rows:Vec<_>=(0..7).map(|i|json!({"id":format!("n{i}"),"type":"notice","title":"t","version":"1","body":"字".repeat(11000),"expiresAt":"2030-05-30T00:00:00Z"})).collect();
 let bytes=serde_json::to_vec(&json!({"schema":1,"sequence":seq,"messages":rows})).unwrap();
 let env=json!({"payload":STANDARD.encode(&bytes),"signature":STANDARD.encode(key.sign(&bytes).to_bytes())});
 assert!(scan_with(0,&c,|_|Ok(env.clone()),|e,i|verify_key(e,i,&pk),|v|{biz::save("audit-feed.json",v)?;Ok(())}).is_ok());
 let sz=fs::metadata(biz::folder().join("audit-feed.json")).unwrap().len();
 c=biz::load("audit-feed.json").unwrap_or_else(||panic!("saved but unreadable at seq={seq} bytes={sz} payload={}",bytes.len()));
 }
}
