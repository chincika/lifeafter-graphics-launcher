//! Signed native data and tightly versioned Win64 component slots; legacy JS/DLL is not a native ABI.
//! V4 WebView/Node/Powershell/DLL payloads have no native ABI and are never loaded.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;
const FORMAT: &str = "native-v5-data-1";
const MAX_JSON: u64 = 4096;
const JOURNAL: &str = "native-hotfix-results-v1.json";
type Slots = BTreeMap<String, V>;
fn profile(i: usize) -> &'static str {
    if i == 2 {
        "updater"
    } else {
        "components"
    }
}
fn active_file(i: usize) -> String {
    format!("native-hotfix-active-{i}.json")
}
fn storage() -> PathBuf {
    biz::folder().join("native-hotfix")
}
fn err(s: &str) -> Box<dyn std::error::Error + Send + Sync> {
    s.to_owned().into()
}
fn seq(feed: &V) -> u64 {
    feed["sequence"].as_u64().unwrap_or(0)
}
#[derive(Default)]
struct Queue {
    jobs: Vec<V>,
    tray: bool,
    last_failed: BTreeMap<String, (u64, String)>,
    acknowledged_recovery: Vec<String>,
    muted_check: bool,
}
impl Queue {
    fn visible(&self) -> Vec<V> {
        self.jobs
            .iter()
            .filter(|j| j["finished"] == true || j["background"] != true)
            .cloned()
            .collect()
    }
    fn report(&mut self, mut j: V) {
        let profile=j["profile"].as_str().unwrap();
        let p=if j["kind"]=="check"{format!("check-{profile}")}else{profile.to_owned()};
        if j["kind"]=="recovery"{
            let key=j["key"].as_str().unwrap_or("");
            if self.acknowledged_recovery.iter().any(|k|k==key)||self.jobs.iter().any(|old|old["key"]==j["key"]){return}
        }
        let n = j["sequence"].as_u64().unwrap_or(0);
        let pos = self.jobs.iter().position(|old| old["key"] == j["key"]);
        let retry = j["manual"]!=true&&self.last_failed.get(&p).is_some_and(|(prev, _)| *prev == n);
        j["background"] =
            json!(self.tray || retry || j["background"]==true || self.muted_check || pos.is_some_and(|i| self.jobs[i]["background"] == true));
        if j["phase"] == "failed" && j["kind"]!="recovery" {
            let reason = j["error"].as_str().unwrap_or("").to_string();
            if j["manual"]!=true && self
                .last_failed
                .get(&p)
                .is_some_and(|(prev, why)| *prev == n && why == &reason)
            {
                if let Some(i) = pos {
                    self.jobs.remove(i);
                }
                return;
            }
            self.last_failed.insert(p, (n, reason));
        } else if j["phase"] == "done" {
            self.last_failed.remove(&p);
        }
        if let Some(i) = pos {
            self.jobs[i] = j
        } else {
            self.jobs.push(j)
        }
        while self.jobs.iter().filter(|j| j["finished"] == true).count() > 16 {
            if let Some(i) = self.jobs.iter().position(|j| j["finished"] == true) {
                self.jobs.remove(i);
            }
        }
    }
    fn apply(&mut self, key: &V, op: &str) -> R<()> {
        match op {
            "sync" => self.tray = false,
            "hide" => {
                self.tray = true;
                for j in self.jobs.iter_mut().filter(|j| j["finished"] != true) {
                    j["background"] = json!(true);
                }
            }
            "background" | "dismiss" => {
                if let Some(i) = self.jobs.iter().position(|j| &j["key"] == key) {
                    if op == "dismiss" && self.jobs[i]["finished"] == true {
                                                if self.jobs[i]["kind"]=="recovery"{
                            if let Some(k)=self.jobs[i]["key"].as_str(){self.acknowledged_recovery.push(k.to_owned());}
                            if self.acknowledged_recovery.len()>64{self.acknowledged_recovery.remove(0);}
                        }
                        self.jobs.remove(i);
                    } else if op == "background" && self.jobs[i]["finished"] != true {
                        if self.jobs[i]["kind"]=="check"{self.muted_check=true;} self.jobs[i]["background"] = json!(true);
                    }
                }
            }
            _ => return Err("无效热更新操作".into()),
        }
        Ok(())
    }
}
fn queue() -> &'static Mutex<Queue> {
    static Q: OnceLock<Mutex<Queue>> = OnceLock::new();
    Q.get_or_init(|| {
        let mut q = Queue::default();
        if let Some(saved) = biz::load(JOURNAL) {
            if let Some(rows) = saved["jobs"].as_array().or_else(|| saved.as_array()) {
                for j in rows.iter().take(16) {
                    if matches!(j["profile"].as_str(), Some("components" | "updater"))
                        && j["finished"] == true
                        && matches!(j["phase"].as_str(), Some("done" | "failed"))
                        && j["key"].is_string()
                    {
                        q.jobs.push(j.clone());
                    }
                }
            }
                        if let Some(a)=saved["acknowledgedRecovery"].as_array(){
                q.acknowledged_recovery=a.iter().filter_map(|k|k.as_str()).filter(|k|k.len()<=180).take(64).map(str::to_owned).collect();
            }
            for p in ["components", "updater","check-components","check-updater"] {
                let f = &saved["failed"][p];
                if let (Some(n), Some(s)) = (f[0].as_u64(), f[1].as_str()) {
                    q.last_failed
                        .insert(p.into(), (n, s.chars().take(1024).collect()));
                }
            }
        }
        Mutex::new(q)
    })
}
fn persist(q: &Queue) -> R<()> {
    let done: Vec<_> = q.jobs.iter().filter(|j| j["finished"] == true).collect();
    biz::save(JOURNAL, &json!({"jobs":done,"failed":q.last_failed,"acknowledgedRecovery":q.acknowledged_recovery}))?;
    Ok(())
}
pub(super) fn jobs() -> V {
    json!(queue().lock().unwrap().visible())
}
pub(super) fn action(x: &V, y: &V) -> R {
    let op = y.as_str().ok_or("缺少热更新操作")?;
    let mut q = queue().lock().unwrap();
    q.apply(x, op)?;
    if op == "dismiss" {
        persist(&q)?;
    }
    // The consumer is an independent inbox; publish while holding the queue's
    // mutation lock so a worker's older snapshot cannot overwrite this one.
    emit("hotfix", &json!(q.visible()));
    Ok(json!(true))
}
pub(super) fn announce(j: V) {
    let mut q = queue().lock().unwrap();
    let finished = j["finished"] == true;
    q.report(j);
    if finished {
        if let Err(e) = persist(&q) {
            crate::log(&format!("热更新结果记录未保存: {e}"));
        }
    }
    emit("hotfix", &json!(q.visible()));
}

pub(super) fn reset_check_visibility(){queue().lock().unwrap().muted_check=false;}
pub(super) fn promote_check(){
    let mut q=queue().lock().unwrap();q.muted_check=false;
    if !q.tray{for j in &mut q.jobs{if j["finished"]!=true{j["background"]=json!(false);j["manual"]=json!(true);}}}
    emit("hotfix",&json!(q.visible()));
}
pub(super) fn drop_check(key:&str){
    let mut q=queue().lock().unwrap();q.jobs.retain(|j|j["key"]!=key||j["kind"]!="check");emit("hotfix",&json!(q.visible()));
}
pub(super) fn clear_check_failure(p:&str){
    let mut q=queue().lock().unwrap();
    if q.last_failed.remove(&format!("check-{p}")).is_some(){let _=persist(&q);}
}
// Recovery records are observations only: they do not authorize code execution.
// Stable identifiers make a confirmation durable without suppressing a new revision.
pub(super) fn recover_jobs(items:&[V]){
    if crate::PORTABLE||test(){return}
    for item in items{
        let Some(key)=item["recoveryKey"].as_str()else{continue};
        let mut q=queue().lock().unwrap();
        if q.jobs.iter().any(|j|j["key"]==key)||q.acknowledged_recovery.iter().any(|k|k==key){continue}
        q.report(json!({"key":key,"profile":if item["id"]=="native-updater"{"updater"}else{"components"},"kind":"recovery","sequence":item["sequence"],"phase":"failed","finished":true,"items":[item],"error":item["error"],"message":item["state"]}));
        if let Err(e)=persist(&q){crate::log(&format!("热更新恢复记录未保存：{e}"));}
        emit("hotfix",&json!(q.visible()));
    }
}

fn valid_slot(i: usize, id: &str) -> bool {
    matches!((i, id), (1, "backend" | "renderer") | (2, "updater"))
}
fn allowed_name(id: &str, s: &str) -> bool {
    if pe12::name(id)==Some(s){return true;}
    (id=="renderer" && crate::frontend12::limit(s)>0) || matches!((id,s),("backend","network-policy.json")|("updater","download-policy.json"))
}
fn schema(v: &V, keys: &[&str]) -> bool {
    v.as_object()
        .is_some_and(|o| o.len() == keys.len() && keys.iter().all(|k| o.contains_key(*k)))
}
fn bounded(v: &V, k: &str, lo: u64, hi: u64) -> R<u64> {
    v[k].as_u64()
        .filter(|x| (lo..=hi).contains(x))
        .ok_or_else(|| err("原生策略字段超出允许范围"))
}
fn validate_data(id: &str, name:&str, b: &[u8]) -> R<()> {
    if pe12::name(id).is_some(){ return if pe12::pe64(b){Ok(())}else{Err("组件不是有效的 x64 原生 PE".into())} }
    match id {
        "backend" | "updater" => {
            if b.is_empty() || b.len() > MAX_JSON as usize {
                return Err("策略数据大小不符".into());
            }
            let v: V = serde_json::from_slice(b)?;
            if v["schema"] != 1 {
                return Err("策略格式不受支持".into());
            }
            if id == "backend" && schema(&v, &["schema", "requestTimeoutSeconds"]) {
                bounded(&v, "requestTimeoutSeconds", 4, 20)?;
            } else if id == "updater"
                && schema(&v, &["schema", "maxParallelDownloads", "maxChunkKiB"])
            {
                bounded(&v, "maxParallelDownloads", 1, 16)?;
                bounded(&v, "maxChunkKiB", 256, 4096)?;
            } else {
                return Err("策略含未知或缺失字段".into());
            }
        }
        "renderer" => return crate::frontend12::validate(name,b),
        _ => return Err("未知原生组件".into()),
    }
    Ok(())
}
fn validate_item(i: usize, c: &V) -> R<()> {
    let id = c["id"].as_str().ok_or("组件缺少标识")?;
    if pe12::name(id).is_some() || c["runtime"]==pe12::RUNTIME {return pe12::metadata(i,c);}
    if !valid_slot(i, id)
        || !applicable(c)
        || c["format"] != FORMAT
        || c["revision"].as_u64().is_none_or(|x| x == 0)
    {
        return Err("非兼容原生数据包；程序代码需整包更新".into());
    }
    let files = c["files"].as_array();
    if c["action"] == "disable" {
        if !c["files"].is_null() && files.is_none_or(|a| !a.is_empty()) {
            return Err("停用包不能携带文件".into());
        }
        return Ok(());
    }
    if c["action"] != "apply" {
        return Err("热更新操作未知".into());
    }
    let a = files
        .filter(|a| !a.is_empty() && a.len() <= if id == "renderer" { crate::frontend12::NAMES.len() } else { 1 })
        .ok_or("包文件数无效")?;
    let mut names = BTreeSet::new();
    for f in a {
        let n = f["name"].as_str().ok_or("组件文件缺少名称")?;
        if !allowed_name(id, n) || !names.insert(n) {
            return Err("不支持此原生资源名称，禁止加载代码".into());
        }
        let size = f["size"].as_u64().unwrap_or(0);
        if !(1..=if id == "renderer" {
            crate::frontend12::limit(n)
        } else {
            MAX_JSON
        })
            .contains(&size)
        {
            return Err("文件大小超限".into());
        }
        let h = f["sha256"].as_str().unwrap_or("");
        if h.len() != 64 || !h.bytes().all(|x| x.is_ascii_hexdigit()) {
            return Err("缺少有效 SHA-256 摘要".into());
        }
        let slug = f["url"]
            .as_str()
            .and_then(|s| s.strip_prefix(&format!("{GH}/launcher-components/")))
            .ok_or("组件来源不在项目发布目录")?;
        if slug.is_empty()
            || slug.len() > 128
            || !slug.as_bytes()[0].is_ascii_alphanumeric()
            || !slug
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err("组件地址无效".into());
        }
    }
    Ok(())
}
fn plan(i: usize, v: &V) -> R<Vec<V>> {
    let arr = v["components"]
        .as_array()
        .filter(|a| a.len() <= 64)
        .ok_or("组件清单无效")?;
    let mut ids = BTreeSet::new();
    let mut result = vec![];
    for c in arr.iter().filter(|c| applicable(c)) {
        validate_item(i, c)?;
        if !ids.insert(c["id"].as_str().unwrap()) {
            return Err("原生组件标识重复".into());
        }
        result.push(c.clone());
    }
    Ok(result)
}
fn digest(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}
fn validate_bytes(id: &str, f: &V, b: &[u8]) -> R<()> {
    if Some(b.len() as u64) != f["size"].as_u64()
        || !digest(b).eq_ignore_ascii_case(f["sha256"].as_str().unwrap_or(""))
    {
        return Err("原生资源长度或 SHA-256 校验失败".into());
    }
    validate_data(id, f["name"].as_str().ok_or("缺少资源名称")?, b)
}
fn no_link(path: &Path) -> R<()> {
    use std::os::windows::fs::MetadataExt;
    let m = fs::symlink_metadata(path)?;
    if m.file_attributes() & 0x400 != 0 {
        return Err("拒绝使用重解析点作为更新存储".into());
    }
    Ok(())
}
fn safe_root(root: &Path) -> R<()> {
    if root.file_name() != Some(std::ffi::OsStr::new("native-hotfix")) {
        return Err("更新存储目录无效".into());
    }
    fs::create_dir_all(root)?;
    no_link(root)?;
    Ok(())
}
fn local_path(root: &Path, id: &str, dir: &str, name: &str) -> R<PathBuf> {
    if !allowed_name(id, name) || uuid::Uuid::parse_str(dir)?.to_string() != dir {
        return Err("原生包路径无效".into());
    }
    let d = root.join(dir);
    let p = d.join(name);
    no_link(root)?;
    no_link(&d)?;
    no_link(&p)?;
    Ok(p)
}
fn read_asset(root: &Path, id: &str, dir: &str, f: &V) -> R<(PathBuf, Vec<u8>)> {
    let p = local_path(root, id, dir, f["name"].as_str().ok_or("文件缺少名称")?)?;
    let mut b = vec![];
    fs::File::open(&p)?
        .take(f["size"].as_u64().ok_or("缺少长度")? + 1)
        .read_to_end(&mut b)?;
    validate_bytes(id, f, &b)?;
    Ok((p, b))
}

fn effective_at<T>(
    i: usize,
    id: &str,
    name: &str,
    root: &Path,
    r: &V,
    trust: T,
) -> Option<(PathBuf, Vec<u8>)>
where
    T: Fn(&V, usize) -> R,
{
    let s = &r["slots"][id];
    let f = trust(&s["envelope"], i).ok()?;
    let c = plan(i, &f)
        .ok()?
        .into_iter()
        .find(|c| c["id"] == id && c["action"] == "apply")?;
    let file = c["files"].as_array()?.iter().find(|v| v["name"] == name)?;
    read_asset(root, id, s["dir"].as_str()?, file).ok()
}
// Resolve from a supervisor-verified installed root, not the current PE directory.
pub(super) fn pe_at_root(root:&Path,i:usize,id:&str)->Option<pe12::NativePayload12> {
    let data=root.join("data").join("v5");
    if !root.is_absolute() || data.ancestors().any(|p|no_link(p).is_err()){return None}
    let state=read_proof_json(&data.join(active_file(i)))?;
    selected_pe(i,id,&data.join("native-hotfix"),&state,verify)
}
fn read_proof_json(p:&Path)->Option<V>{
    no_link(p).ok()?;let mut b=Vec::new();fs::File::open(p).ok()?.take(4_194_305).read_to_end(&mut b).ok()?;
    if b.len()>4_194_304{return None}serde_json::from_slice(&b).ok()
}
pub(super) fn previous_pe_at(root:&Path)->Option<pe12::NativePayload12>{
    let data=root.join("data").join("v5");
    if !root.is_absolute() || data.ancestors().any(|p|no_link(p).is_err()){return None}
    let state=read_proof_json(&data.join(active_file(1)))?;
    let prior=read_proof_json(&data.join("native12-known-good.json"))?;
    previous_pe(&data.join("native-hotfix"),&state,&prior,verify)
}
fn previous_pe<T>(root:&Path,state:&V,prior:&V,trust:T)->Option<pe12::NativePayload12>
where T:Fn(&V,usize)->R+Copy{
    let i=1;let id="native-runtime";
    let current_slot=&state["slots"][id];let cur=trust(&current_slot["envelope"],i).ok()?;
    let head=trust(&state["head"],i).ok()?;if seq(&cur)>seq(&head)||seq(&cur)==seq(&head)&&state["head"]["payload"]!=current_slot["envelope"]["payload"]{return None}
    let cc=plan(i,&cur).ok()?.into_iter().find(|c|c["id"]==id&&c["action"]=="apply")?;
    if plan(i,&head).ok()?.iter().any(|h|h["id"]==id&&h!=&cc){return None}
    let old=trust(&prior["envelope"],i).ok()?;
    if seq(&old)>=seq(&cur){return None}
    let local=json!({"head":prior["envelope"],"slots":{"native-runtime":prior}});
    let candidate=selected_pe(i,id,root,&local,trust)?;
    if candidate.revision<cc["minimumFallbackRevision"].as_u64().unwrap_or(0) || candidate.revision>=cc["revision"].as_u64()? || candidate.sha256.eq_ignore_ascii_case(cc["files"][0]["sha256"].as_str()?){return None}
    let rv=&state["nativeWithdrawals"][id];
    if !rv.is_null(){
        let w=trust(rv,i).ok()?;let off=plan(i,&w).ok()?.into_iter().find(|c|c["id"]==id&&c["action"]=="disable")?;
        if seq(&w)>seq(&cur)||candidate.revision<=off["revision"].as_u64()?{return None}
    }
    Some(candidate)
}
fn selected_pe<T>(i:usize,id:&str,root:&Path,state:&V,trust:T)->Option<pe12::NativePayload12>
where T:Fn(&V,usize)->R {
    let slot=&state["slots"][id];
    let head=trust(&state["head"],i).ok()?;
    let signed=trust(&slot["envelope"],i).ok()?;
    if seq(&signed)>seq(&head) || (seq(&signed)==seq(&head)&&slot["envelope"]["payload"]!=state["head"]["payload"]){return None}
    let c=plan(i,&signed).ok()?.into_iter().find(|c|c["id"]==id)?;
    if plan(i,&head).ok()?.iter().any(|h|h["id"]==id && h!=&c){return None}
    pe12::metadata(i,&c).ok()?;
    let f=c["files"].as_array()?.first()?;
    let (path,bytes)=read_asset(root,id,slot["dir"].as_str()?,f).ok()?;
    pe12::check_image(&c,&bytes).ok()?;
    Some(pe12::NativePayload12{path,sha256:f["sha256"].as_str()?.to_ascii_lowercase(),
        size:f["size"].as_u64()?,revision:c["revision"].as_u64()?,security_build:c["securityBuild"].as_u64()?,proof:json!({"envelope":slot["envelope"],"dir":slot["dir"]})})
}
fn effective(i: usize, id: &str, name: &str) -> Option<(PathBuf, Vec<u8>)> {
    effective_at(
        i,
        id,
        name,
        &storage(),
        &biz::load(&active_file(i))?,
        verify,
    )
}

pub(super) fn asset_bytes(name: &str) -> Option<Vec<u8>> {
    if !allowed_name("renderer", name) {
        None
    } else {
        effective(1, "renderer", name).map(|x| x.1)
    }
}
pub(super) fn timeout() -> u64 {
    effective(1, "backend", "network-policy.json")
        .and_then(|(_, b)| serde_json::from_slice::<V>(&b).ok())
        .and_then(|v| v["requestTimeoutSeconds"].as_u64())
        .unwrap_or(9)
}
pub(super) fn transfer() -> (u64, u64) {
    effective(2, "updater", "download-policy.json")
        .and_then(|(_, b)| serde_json::from_slice::<V>(&b).ok())
        .and_then(|v| {
            Some((
                v["maxParallelDownloads"].as_u64()?,
                v["maxChunkKiB"].as_u64()? * 1024,
            ))
        })
        .unwrap_or((16, 4194304))
}
fn item_ui(c: &V) -> V {
    if let Some(id)=c["id"].as_str().filter(|id|pe12::name(id).is_some()) {return json!({"id":id,"revision":c["revision"],"size":c["files"][0]["size"],"action":c["action"],"effect":if c["action"]=="disable"{if id=="native-runtime"{"签名撤回已接受；下次打开启动器使用内置程序"}else{"签名撤回已接受；下次升级交接使用内置工作器"}}else if id=="native-runtime"{"已下载；下次打开启动器并通过窗口健康检查后生效"}else{"已下载；下次安装版升级交接时复核生效"}})}
    let id = c["id"].as_str().unwrap_or("unknown");
    let size: u64 = c["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x["size"].as_u64())
        .sum();
    json!({"id":id,"revision":c["revision"],"action":c["action"],"size":size,"effect":if c["action"]=="disable" && id=="renderer"{"局域网页刷新后恢复内置，桌面图片和图标重启后恢复"} else if c["action"]=="disable"{"已切回内置策略"}else if id=="renderer"{"已下载；刷新局域网页、重启启动器分别载入新资源"}else{"下次网络请求或下载时采用新策略"}})
}
// Injectable IO keeps offline tests on the same commit/verify path as production.
fn apply_transaction<F, E, S>(
    i: usize,
    feed: &V,
    envelope: &V,
    old: &V,
    root: &Path,
    reusable:&BTreeSet<String>,
    mut fetch: F,
    mut event: E,
    mut save: S,
) -> R<()>
where
    F: FnMut(&V, &mut dyn FnMut(u64)) -> R<Vec<u8>>,
    E: FnMut(V),
    S: FnMut(&V) -> R<()>,
{
    let items = plan(i, feed)?;
    if items.is_empty() {
        return Ok(());
    }
    let seq = seq(feed);
    let head = &old["head"];
    if head["payload"] == envelope["payload"]
        && !head.is_null()
        && intact(root, &items, old, envelope)
    {
        return Ok(());
    }
    let changed:Vec<_>=items.iter().filter(|c|!reusable.contains(c["id"].as_str().unwrap())).collect();
    let mut slots:Slots=serde_json::from_value(old["slots"].clone()).unwrap_or_default();
    for id in reusable {if let Some(s)=slots.get_mut(id){s["envelope"]=envelope.clone();}}
    if changed.is_empty(){let mut next=old.clone();next["head"]=envelope.clone();next["slots"]=json!(slots);next["history"]=json!(applied_history(old,envelope,feed));return save(&next)}
    let mut job = json!({"key":uuid::Uuid::new_v4().to_string(),"profile":profile(i),"sequence":seq,"items":changed.iter().map(|c|item_ui(c)).collect::<Vec<_>>(),"index":0,"phase":"prepare","finished":false,"background":false,"bytes":0,"bytesPerSecond":0,"total":0});
    let total = changed
        .iter()
        .flat_map(|c| c["files"].as_array().into_iter().flatten())
        .filter_map(|f| f["size"].as_u64())
        .sum::<u64>();
    job["total"] = json!(total);
    event(job.clone());
    let mut owned: Vec<PathBuf> = vec![];
    let mut new_dir: Option<PathBuf> = None;
    let run = (|| -> R<()> {
        safe_root(root)?;
        let token = uuid::Uuid::new_v4().to_string();
        let d = root.join(&token);
        fs::create_dir(&d)?;
        no_link(&d)?;
        new_dir = Some(d.clone());
        // Unchanged authenticated slots keep their existing checked files.
        let mut bytes = 0_u64;
        let t = Instant::now();
        for (idx, c) in changed.iter().enumerate() {
            let id = c["id"].as_str().unwrap();
            job["index"] = json!(idx);
            for f in c["files"].as_array().into_iter().flatten() {
                job["phase"] = json!("download");
                event(job.clone());
                let data = fetch(f, &mut |received| {
                    job["bytes"] = json!(bytes + received.min(f["size"].as_u64().unwrap()));
                    job["bytesPerSecond"] = json!(
                        job["bytes"].as_u64().unwrap() as f64 / t.elapsed().as_secs_f64().max(0.01)
                    );
                    event(job.clone());
                })?;
                bytes += data.len() as u64;
                job["bytes"] = json!(bytes);
                job["phase"] = json!("verify");
                event(job.clone());
                validate_bytes(id, f, &data)?;
                if pe12::name(id).is_some(){pe12::check_image(c,&data)?;}
                let dest = d.join(f["name"].as_str().unwrap());
                let mut w = fs::File::create_new(&dest)?;
                owned.push(dest);
                std::io::Write::write_all(&mut w, &data)?;
                w.sync_all()?;
                drop(w);
                let (path, _) = read_asset(root, id, &token, f)?;
                if id == "renderer" && crate::frontend12::png(f["name"].as_str().unwrap_or("")) {
                    decoded_png(&path)?;
                }
            }
            slots.insert(id.to_string(), json!({"envelope":envelope,"dir":token}));
        }
        job["phase"] = json!("apply");
        event(job.clone());
        let mut withdrawals=old["nativeWithdrawals"].as_object().cloned().unwrap_or_default();
        for c in &items{if c["action"]=="disable"{if let Some(id)=c["id"].as_str().filter(|id|pe12::name(id).is_some()){withdrawals.insert(id.to_string(),envelope.clone());}}}
        let next =
            json!({"head":envelope,"slots":slots,"history":applied_history(old,envelope,feed),"nativeWithdrawals":withdrawals});
        save(&next)?;
        retire_dirs(root, old, &next);
        Ok(())
    })();
    if run.is_err() {
        for p in owned.iter().rev() {
            let _ = fs::remove_file(p);
        }
        if let Some(d) = new_dir {
            let _ = fs::remove_dir(d);
        }
    }
    job["phase"] = json!(if run.is_ok() { "done" } else { "failed" });
    job["finished"] = json!(true);
    job["error"] = json!(run.as_ref().err().map(|e| e.to_string()));
    event(job);
    run
}

fn from_mirrors<F>(f: &V, mut read: F) -> R<Vec<u8>>
where
    F: FnMut(&str) -> R<Vec<u8>>,
{
    let first = f["url"].as_str().ok_or("缺少下载地址")?;
    let slug = first
        .strip_prefix(&format!("{GH}/launcher-components/"))
        .ok_or("不可信资源地址")?;
    if slug.is_empty()
        || slug.len() > 128
        || !slug.as_bytes()[0].is_ascii_alphanumeric()
        || !slug
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err("资源地址无效".into());
    }
    let mirror = format!("{GE}/launcher-components/{slug}");
    let mut last = String::new();
    for url in [first, mirror.as_str()] {
        match read(url) {
            Ok(b)
                if f["size"].as_u64() == Some(b.len() as u64)
                    && digest(&b).eq_ignore_ascii_case(f["sha256"].as_str().unwrap_or("")) =>
            {
                return Ok(b)
            }
            Ok(_) => last = "镜像返回的文件与签名清单不一致".into(),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last.into())
}
fn fetch_file(f: &V, progress: &mut dyn FnMut(u64)) -> R<Vec<u8>> {
    if test() {
        return Err("测试不允许联网".into());
    }
    let n = f["size"].as_u64().ok_or("文件大小缺失")?;
    from_mirrors(f, |url| {
        progress(0);
        let response = agent()?
            .get(url)
            .set("Accept-Encoding", "identity")
            .call()?;
        if !response.get_url().starts_with("https://") {
            return Err("拒绝非 HTTPS 资源".into());
        }
        let mut b = Vec::with_capacity(n as usize);
        let mut reader = response.into_reader().take(n + 1);
        let mut buf = [0u8; 65536];
        let mut last = Instant::now();
        loop {
            let got = reader.read(&mut buf)?;
            if got == 0 {
                break;
            }
            b.extend_from_slice(&buf[..got]);
            if last.elapsed() >= Duration::from_millis(150) || b.len() as u64 >= n {
                progress(b.len() as u64);
                last = Instant::now();
            }
        }
        Ok(b)
    })
}

pub(super) fn stage(i: usize,event:impl FnMut(V)) -> R<()> {
    let cached = cache(i);
    if cached.is_null() {
        return Ok(());
    }
    let env = &cached["envelope"];
    let old = biz::load(&active_file(i)).unwrap_or_default();
    stage_with(
        i,
        env,
        &old,
        &storage(),
        verify,
        fetch_file,
        event,
        |v| installer::commit_hotfix(||{
            biz::save(&active_file(i), v)?;
            Ok(())
        }),
    )
}

// Metadata reports a verified *selection*, not execution. The actual consumers
// still independently check every file. No unsigned state can claim activation.
fn summary_slot<T>(i:usize,id:&str,root:&Path,r:&V,trust:T,running:Option<(u64,u64)>,observation:&V)->V
where T:Fn(&V,usize)->R+Copy{
    let slot=&r["slots"][id];
    let mut row=json!({"id":id,"revision":null,"runningRevision":running.map(|v|v.0),"securityBuild":running.map(|v|v.1),"builtin":true,"status":"builtin","state":"使用内置资源或程序","effect":"当前使用安装时内置版本","error":null,"time":null});
    if running.is_some(){row["builtin"]=json!(false);row["status"]=json!("active");row["state"]=json!("本次启动已运行签名修订");}
    if slot.is_null(){return row}
    let selected=(||->Option<(V,u64)>{
        let head=trust(&r["head"],i).ok()?;let signer=trust(&slot["envelope"],i).ok()?;
        if seq(&signer)>seq(&head)||seq(&signer)==seq(&head)&&slot["envelope"]["payload"]!=r["head"]["payload"]{return None}
        let c=plan(i,&signer).ok()?.into_iter().find(|c|c["id"]==id)?;
        if plan(i,&head).ok()?.iter().any(|h|h["id"]==id&&h!=&c){return None}
        Some((c,seq(&head)))
    })();
    let Some((c,n))=selected else{
        row["status"]=json!("invalid");row["state"]=json!("本地清单验证失败；未将此记录视为已生效");
        row["error"]=json!("组件清单签名、版本或顺序不匹配");return row
    };
    row["revision"]=c["revision"].clone();row["sequence"]=json!(n);
    let native=pe12::name(id).is_some();
    let runtime=id=="native-runtime";
    let sha=c["files"][0]["sha256"].as_str().unwrap_or("");
    if runtime && c["action"]=="apply" && c["securityBuild"].as_u64().is_some_and(|b|b<env!("LA5_HF_BUILD").parse::<u64>().unwrap_or(0)){
        row["status"]=json!("superseded");row["state"]=json!("安装版安全构建更高，旧运行时不再启用");row["builtin"]=json!(true);return row
    }
    if c["action"]=="disable"{
        row["status"]=json!("withdrawn");row["state"]=json!("已签名撤回");
        row["effect"]=json!(if runtime{"下次打开启动器将使用内置程序"}else if id=="native-updater"{"下次安装升级时使用内置工作器"}else if id=="renderer"{"刷新网页或重启启动器后恢复内置"}else{"下次使用时恢复内置策略"});
        return row
    }
    row["effect"]=json!(if runtime{"关闭后重新打开启动器，验证窗口健康后生效"}else if id=="native-updater"{"下一次安装版升级交接时验证启用"}else if id=="renderer"{"网页刷新、桌面重启时分别验证载入"}else{"下次对应网络请求或下载时验证载入"});
    let verified=if native{selected_pe(i,id,root,r,trust).is_some()}else{
        slot["dir"].as_str().is_some_and(|d|c["files"].as_array().is_some_and(|files|files.iter().all(|f|read_asset(root,id,d,f).is_ok())))
    };
    let observed=observation["sha256"].as_str().is_some_and(|s|s.eq_ignore_ascii_case(sha));
    let recovery=observed&&(observation["phase"]=="rejected"||observation["phase"]=="starting"&&!running.is_some_and(|(rev,_)|c["revision"]==rev));
    if observed{row["time"]=observation["time"].clone();}
    if recovery{
        row["status"]=json!(if runtime&&running.is_some_and(|(rev,_)|rev!=c["revision"]){ "rollback" }else{"rejected"});
        let reason=observation["reason"].as_str().unwrap_or("未通过健康确认").chars().filter(|c|!c.is_control()).take(800).collect::<String>();
                let validating=runtime&&running.is_some()&&observation["rollbackPhase"]=="starting";
                let restored=if runtime{running.map(|(rev,_)|
            if c["revision"]==rev{"当前签名进程仍在运行，但尚未通过独立监督确认".into()}
            else if validating{format!("正在确认先前签名修订 {rev} 的界面健康")}
            else{format!("已恢复此前签名修订 {rev}")}).unwrap_or_else(||"当前使用内置程序".into())}else{"下次安装升级将使用内置工作器".into()};
        row["state"]=json!(format!("修订 {} 未通过确认；{}",c["revision"],restored));
                let mut error=format!("{reason}。{restored}；不会强制再次启动此映像。");
        if observation["revision"]!=c["revision"]{error.push_str("此清单修订与先前被隔离的程序字节摘要相同。");}
        if observation["rollbackPhase"]=="failed"{if let Some(e)=observation["rollbackReason"].as_str(){error.push_str(&format!("此前修订恢复失败：{}",e.chars().filter(|c|!c.is_control()).take(500).collect::<String>()));}}
        row["error"]=json!(error);
        if !validating{row["recoveryKey"]=json!(format!("recovery:{id}:{}:{}",c["revision"],sha.to_ascii_lowercase()));}
        return row
    }
    if !verified{
        row["status"]=json!("invalid");row["state"]=json!("本地资源验证失败；不会启用此修订");
        row["error"]=json!("已签名选择的组件文件丢失、摘要/大小、路径或类型校验失败；继续使用可验证的当前/内置版本");
        row["recoveryKey"]=json!(format!("invalid:{id}:{}:{}",c["revision"],sha.to_ascii_lowercase()));
        return row
    }
    if runtime&&running.is_some_and(|(rev,build)|c["revision"]==rev&&c["securityBuild"]==build){
                if observed&&observation["phase"]=="starting"{
            row["status"]=json!("pending");row["state"]=json!("本次已启动签名修订；等待窗口健康确认");row["effect"]=json!("等待独立宿主确认");
        }else{row["status"]=json!("active");row["state"]=json!("本次启动已运行签名修订");row["effect"]=json!("已验证运行");}
    }else if id=="native-updater"&&observed&&observation["phase"]=="healthy"{
        row["status"]=json!("verified");row["lastUsedRevision"]=observation["revision"].clone();row["state"]=json!("此前升级交接已通过工作器就绪确认；下次仍将复核");
    }else{
        row["status"]=json!(if native{"pending"}else{"verified"});
        if !native{row["builtin"]=json!(false);}
        row["state"]=json!(if runtime{"已校验并暂存；尚未在本次启动生效"}else if id=="native-updater"{"已校验并暂存；尚未进行新版升级交接"}else if id=="renderer"{"已校验资源；局域网页刷新或桌面重启时采用"}else{"已校验策略；下一次请求时采用"});
    }
    row
}
pub(super) fn summary() -> Vec<V> {
    let root=storage();
    let components=biz::load(&active_file(1)).unwrap_or_default();
    let updater=biz::load(&active_file(2)).unwrap_or_default();
    let running=installer::hot12::running_revision();
    let runtime_log=installer::hot12::observation("native-runtime");
    let updater_log=installer::hot12::observation("native-updater");
    [(1,"backend"),(1,"renderer"),(2,"updater"),(1,"native-runtime"),(2,"native-updater")].into_iter().map(|(i,id)|{
        let obs=if id=="native-runtime"{&runtime_log}else if id=="native-updater"{&updater_log}else{&V::Null};
        summary_slot(i,id,&root,if i==1{&components}else{&updater},verify,if id=="native-runtime"{running}else{None},obs)
    }).collect()
}

fn decoded_png(p: &Path) -> R<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Graphics::{
        Gdi::DeleteObject,
        GdiPlus::{
            GdipCreateHBITMAPFromBitmap, GdipDisposeImage, GdipLoadImageFromFile, GdiplusShutdown,
            GdiplusStartup, GdiplusStartupInput,
        },
    };
    let path: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let mut token = 0;
        let init = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        if GdiplusStartup(&mut token, &init, std::ptr::null_mut()) != 0 {
            return Err("无法启动 PNG 校验解码器".into());
        }
        let mut image = std::ptr::null_mut();
        let mut bitmap = std::ptr::null_mut();
        let good = GdipLoadImageFromFile(path.as_ptr(), &mut image) == 0
            && !image.is_null()
            && GdipCreateHBITMAPFromBitmap(image.cast(), &mut bitmap, 0) == 0
            && !bitmap.is_null();
        if !bitmap.is_null() {
            DeleteObject(bitmap.cast());
        }
        if !image.is_null() {
            GdipDisposeImage(image);
        }
        GdiplusShutdown(token);
        if !good {
            return Err("原生图片实际解码失败，保留先前版本".into());
        }
    }
    Ok(())
}
fn check_progression(head: Option<&V>, feed: &V, old: &V, new: &V) -> R<()> {
    if head.is_some_and(|h| {
        seq(feed) < seq(h) || (seq(feed) == seq(h) && old["payload"] != new["payload"])
    }) {
        return Err("拒绝倒退或冲突的原生清单".into());
    }
    Ok(())
}
fn stage_with<F, E, S, T>(
    i: usize,
    env: &V,
    old: &V,
    dir: &Path,
    trust: T,
    fetch: F,
    event: E,
    save: S,
) -> R<()>
where
    F: FnMut(&V, &mut dyn FnMut(u64)) -> R<Vec<u8>>,
    E: FnMut(V),
    S: FnMut(&V) -> R<()>,
    T: Fn(&V, usize) -> R,
{
    let feed = trust(env, i)?;
    let previous = trust(&old["head"], i).ok();
    for c in plan(i,&feed)?.iter().filter(|c|pe12::name(c["id"].as_str().unwrap_or("")).is_some()){
        let id=c["id"].as_str().unwrap();
        if let Ok(previous_slot)=trust(&old["slots"][id]["envelope"],i){
            if let Some(last)=plan(i,&previous_slot)?.into_iter().find(|x|x["id"]==id){
                let r=c["revision"].as_u64().unwrap();let l=last["revision"].as_u64().unwrap_or(0);
                let prev_floor=last["minimumFallbackRevision"].as_u64().unwrap_or(0);
                let new_floor=c["minimumFallbackRevision"].as_u64().unwrap_or(0);
                if r<l || (r==l && *c!=last) || c["securityBuild"].as_u64()<last["securityBuild"].as_u64() || new_floor<prev_floor
                    || (last["action"]=="disable" && c["action"]=="apply" && new_floor<=l) {
                    return Err("拒绝倒退/冲突的原生组件修订或安全构建".into());
                }
            }
        }
    }
    check_progression(previous.as_ref(), &feed, &old["head"], env)?;
    let mut reusable=BTreeSet::new();
    if old["head"]["payload"]!=env["payload"]{
        for c in plan(i,&feed)?{
            let id=c["id"].as_str().unwrap();let slot=&old["slots"][id];
            let Ok(v)=trust(&slot["envelope"],i)else{continue};
            let Some(prior)=plan(i,&v)?.into_iter().find(|r|r["id"]==id)else{continue};
            if prior!=c || c["action"]!="apply"{continue}
            let Some(d)=slot["dir"].as_str()else{continue};
            if c["files"].as_array().is_some_and(|files|files.iter().all(|f|read_asset(dir,id,d,f)
                .is_ok_and(|(_,b)|pe12::name(id).is_none() || pe12::check_image(&c,&b).is_ok()))) {
                reusable.insert(id.to_owned());
            }
        }
    }
    apply_transaction(i, &feed, env, old, dir, &reusable, fetch, event, save)
}

#[cfg(test)]
mod native_hotfix_tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    const DATA: &[u8] = br#"{"schema":1,"requestTimeoutSeconds":12}"#;
    const UPD: &[u8] = br#"{"schema":1,"maxParallelDownloads":4,"maxChunkKiB":1024}"#;
    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Self {
            let d =
                std::env::temp_dir().join(format!("native-hotfix-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&d).unwrap();
            Self(d)
        }
        fn root(&self) -> PathBuf {
            self.0.join("native-hotfix")
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            if self.0.parent() == Some(std::env::temp_dir().as_path())
                && self
                    .0
                    .file_name()
                    .is_some_and(|s| s.to_string_lossy().starts_with("native-hotfix-test-"))
            {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
    }
    fn sk() -> SigningKey {
        SigningKey::from_bytes(&[42; 32])
    } // deterministic offline fixture; never accepted by the production verifier
    fn trust(e: &V, i: usize) -> R {
        verify_key(e, i, sk().verifying_key().as_bytes())
    }
    fn signed(v: &V) -> V {
        let b = serde_json::to_vec(v).unwrap();
        json!({"payload":STANDARD.encode(&b),"signature":STANDARD.encode(sk().sign(&b).to_bytes())})
    }
    fn file(n: &str, b: &[u8]) -> V {
        json!({"name":n,"size":b.len(),"sha256":digest(b),"url":format!("{GH}/launcher-components/fixture.bin")})
    }
    fn item(id: &str, n: &str, b: &[u8]) -> V {
        json!({"id":id,"runtime":"native-win32-v5","format":FORMAT,"minVersion":"5.0.0","maxVersion":"5.0.9","revision":2,"action":"apply","files":[file(n,b)]})
    }
    fn feed(i: usize, n: u64, items: Vec<V>) -> V {
        json!({"schema":1,"kind":if i==2{"lifeafter-updater-feed"}else{"lifeafter-component-feed"},"sequence":n,"components":items})
    }
    fn round(i: usize, envelope: &V, old: &V, root: &Path, payload: &[u8]) -> (R<()>, Vec<V>, V) {
        let mut events = vec![];
        let mut current = old.clone();
        let res = stage_with(
            i,
            envelope,
            old,
            root,
            trust,
            |_, progress| {
                progress(payload.len() as u64);
                Ok(payload.to_vec())
            },
            |v| events.push(v),
            |v| {
                current = v.clone();
                Ok(())
            },
        );
        (res, events, current)
    }
    // Synthetic structural PE for the admission pipeline only; Windows process/GUI health
    // and the independent installer worker are exercised by separate E2E fixtures.
    fn pe_fixture(id:&str,build:u64)->Vec<u8>{
        let mut b=vec![0u8;2048];b[0..2].copy_from_slice(b"MZ");b[60..64].copy_from_slice(&128u32.to_le_bytes());
        b[128..132].copy_from_slice(b"PE\0\0");b[132..134].copy_from_slice(&0x8664u16.to_le_bytes());
        b[134..136].copy_from_slice(&1u16.to_le_bytes());b[148..150].copy_from_slice(&240u16.to_le_bytes());
        b[150..152].copy_from_slice(&2u16.to_le_bytes());b[152..154].copy_from_slice(&0x20bu16.to_le_bytes());
        b[168..172].copy_from_slice(&4096u32.to_le_bytes());b[220..222].copy_from_slice(&2u16.to_le_bytes());
        let stamp=format!("LA5-HF12|org.lifeafter.graphicslauncher|win64-1|{}|{}|{}|END12",if id=="native-runtime"{"runtime"}else{"updater"},pe12::base_version(),build);
        b[1024..1024+stamp.len()].copy_from_slice(stamp.as_bytes());b
    }
    fn native_item(id:&str,rev:u64,build:u64,b:&[u8])->V{
        let host=pe12::base_version().to_string();
        json!({"id":id,"runtime":pe12::RUNTIME,"format":pe12::FORMAT,"abi":"win64-1","baseVersion":host,"minVersion":host,"maxVersion":host,"revision":rev,"securityBuild":build,"action":"apply","files":[file(pe12::name(id).unwrap(),b)]})
    }
    #[test]fn summary13_never_confuses_stage_running_and_quarantine(){
        let t=Tmp::new();let id="native-runtime";let b=pe_fixture(id,7);
        let item=native_item(id,9,7,&b);let e=signed(&feed(1,11,vec![item.clone()]));
        let(r,_,st)=round(1,&e,&V::Null,&t.root(),&b);r.unwrap();
        let report=|running,obs:&V|summary_slot(1,id,&t.root(),&st,trust,running,obs);
        let staged=report(None,&V::Null);
        assert_eq!(staged["status"],"pending");assert!(staged["runningRevision"].is_null());assert_eq!(staged["builtin"],true);
        let live=report(Some((9,7)),&json!({"phase":"starting","sha256":digest(&b),"revision":9}));
        assert_eq!(live["status"],"pending");assert_eq!(report(Some((9,7)),&json!({"phase":"healthy","sha256":digest(&b),"revision":9}))["status"],"active");assert_eq!(live["runningRevision"],9);assert_eq!(live["securityBuild"],7);
        let rejected=json!({"phase":"rejected","sha256":digest(&b),"revision":9,"reason":"exit 23","time":1});
        let back=report(Some((8,6)),&rejected);assert_eq!(back["status"],"rollback");assert_eq!(back["runningRevision"],8);assert!(back["error"].as_str().unwrap().contains("exit 23"));
        let key=back["recoveryKey"].as_str().unwrap();assert!(key.contains(&digest(&b)));
        let builtin=report(None,&rejected);assert_eq!(builtin["status"],"rejected");assert_eq!(builtin["builtin"],true);
                let same_old=json!({"phase":"rejected","sha256":digest(&b),"revision":8,"reason":"prior revision same image"});
        assert_eq!(report(None,&same_old)["status"],"rejected");assert!(report(None,&same_old)["error"].as_str().unwrap().contains("字节摘要相同"));
        let wronglog=json!({"phase":"rejected","sha256":"other","revision":9});
        assert_eq!(report(None,&wronglog)["status"],"pending");
        let p=selected_pe(1,id,&t.root(),&st,trust).unwrap().path;fs::write(p,b"tampered").unwrap();
        assert_eq!(report(None,&V::Null)["status"],"invalid");
        let mut off=item;off["action"]=json!("disable");off["files"]=json!([]);off["revision"]=json!(10);
        let(r,_,gone)=round(1,&signed(&feed(1,12,vec![off])),&st,&t.root(),&[]);r.unwrap();
        assert_eq!(summary_slot(1,id,&t.root(),&gone,trust,Some((9,7)),&rejected)["status"],"withdrawn");
    }
    #[test]fn queue13_confirmation_background_and_independent_channel_errors(){
        let mut q=Queue::default();
        let failure=|kind:&str,profile:&str,key:&str,manual:bool|json!({"key":key,"kind":kind,"profile":profile,"sequence":7,"phase":"failed","error":"fixture","finished":true,"manual":manual});
        q.report(failure("check","components","a",false));
        q.report(failure("check","updater","b",false));
        q.report(failure("transaction","components","c",false));assert_eq!(q.visible().len(),3);
        q.report(failure("check","components","retry",false));assert_eq!(q.visible().len(),3);
        q.report(failure("check","components","manual",true));assert_eq!(q.visible().len(),4);
        q.report(failure("recovery","components","recover",false));q.report(failure("recovery","components","recover",false));assert_eq!(q.visible().len(),5);
        q.apply(&json!("recover"),"dismiss").unwrap();q.report(failure("recovery","components","recover",false));assert_eq!(q.visible().len(),4);
        q.report(json!({"key":"scan","kind":"check","profile":"components","phase":"check","finished":false}));
        q.apply(&json!("scan"),"background").unwrap();assert!(q.muted_check);
        q.report(json!({"key":"next","profile":"updater","phase":"download","sequence":8,"finished":false}));
        assert!(!q.visible().iter().any(|j|j["key"]=="next"));
        q.report(json!({"key":"next","profile":"updater","phase":"done","sequence":8,"finished":true}));
        assert!(q.visible().iter().any(|j|j["key"]=="next"&&j["background"]==true));
    }
    #[test]fn runtime12_signed_stage_and_reopen_by_exact_role(){
        for (i,id,build) in [(1,"native-runtime",7),(2,"native-updater",0)]{
            let t=Tmp::new();let b=pe_fixture(id,build);
            let item=native_item(id,3,build,&b);let f=signed(&feed(i,7,vec![item.clone()]));
            let(r,ev,state)=round(i,&f,&V::Null,&t.root(),&b);r.unwrap();
            assert!(ev.last().unwrap()["items"][0]["effect"].as_str().unwrap().contains("已下载"));
            let allow=selected_pe(i,id,&t.root(),&state,trust).unwrap();
            assert_eq!((allow.revision,allow.size,allow.security_build),(3,2048,build));
            assert_eq!(allow.sha256,digest(&b));
            let mut b2=b;b2[1100]^=1;fs::write(allow.path,b2).unwrap();
            assert!(selected_pe(i,id,&t.root(),&state,trust).is_none());
            assert!(selected_pe(i,id,&t.root(),&state,verify).is_none());
        }
    }
    #[test]fn runtime12_known_good_is_signed_older_distinct_and_not_withdrawn(){
        let t=Tmp::new();let id="native-runtime";let b=pe_fixture(id,3);
        let c=native_item(id,1,3,&b);let env=signed(&feed(1,1,vec![c.clone()]));
        let(r,_,old)=round(1,&env,&V::Null,&t.root(),&b);r.unwrap();let prior=selected_pe(1,id,&t.root(),&old,trust).unwrap();
        let proof=prior.proof.clone();
        fs::write(t.0.join("native12-known-good.json"),serde_json::to_vec(&proof).unwrap()).unwrap();
        let b2=pe_fixture(id,4);let c2=native_item(id,2,4,&b2);
        let(r,_,new)=round(1,&signed(&feed(1,2,vec![c2.clone()])),&old,&t.root(),&b2);r.unwrap();
        assert_eq!(previous_pe(&t.root(),&new,&proof,trust).unwrap().sha256,prior.sha256);
        let mut tamper=proof.clone();tamper["dir"]=json!("../outside");assert!(previous_pe(&t.root(),&new,&tamper,trust).is_none());
        let mut off=c2.clone();off["action"]=json!("disable");off["files"]=json!([]);off["revision"]=json!(3);
        let(r,_,disabled)=round(1,&signed(&feed(1,3,vec![off])),&new,&t.root(),&[]);r.unwrap();
        assert!(previous_pe(&t.root(),&disabled,&proof,trust).is_none());
        let mut c4=c2;c4["revision"]=json!(4);c4["minimumFallbackRevision"]=json!(4);
        let(r,_,again)=round(1,&signed(&feed(1,4,vec![c4])),&disabled,&t.root(),&b2);r.unwrap();
        assert!(previous_pe(&t.root(),&again,&proof,trust).is_none());
        let mut missed=again;missed["nativeWithdrawals"]=V::Null;assert!(previous_pe(&t.root(),&missed,&proof,trust).is_none(),"signed new head still carries the floor for clients that missed the withdrawal");
    }
    #[test]fn runtime12_signed_withdrawal_keeps_revision_floor_for_both_slots(){
        for (i,id,sb) in [(1,"native-runtime",8),(2,"native-updater",0)]{
            let t=Tmp::new();let b=pe_fixture(id,sb);let c=native_item(id,4,sb,&b);
            let first=signed(&feed(i,10,vec![c.clone()]));let(r,_,active)=round(i,&first,&V::Null,&t.root(),&b);r.unwrap();
            let mut off=c.clone();off["action"]=json!("disable");off["files"]=json!([]);off["revision"]=json!(5);
            let withdraw=signed(&feed(i,11,vec![off]));let(r,ev,disabled)=round(i,&withdraw,&active,&t.root(),&[]);r.unwrap();
            assert!(ev.last().unwrap()["items"][0]["effect"].as_str().unwrap().contains("撤回"));
            assert!(selected_pe(i,id,&t.root(),&disabled,trust).is_none());
            assert!(round(i,&first,&disabled,&t.root(),&b).0.is_err());
            assert!(round(i,&signed(&feed(i,13,vec![c.clone()])),&disabled,&t.root(),&b).0.is_err());
            let mut new=native_item(id,6,sb,&b);new["minimumFallbackRevision"]=json!(6);assert!(round(i,&signed(&feed(i,14,vec![new])),&disabled,&t.root(),&b).0.is_ok());
        }
    }
    #[test]fn unchanged_signed_component_is_not_downloaded_again(){
        let t=Tmp::new();let b=pe_fixture("native-runtime",2);let c=native_item("native-runtime",4,2,&b);
        let(r,_,st)=round(1,&signed(&feed(1,1,vec![c.clone()])),&V::Null,&t.root(),&b);r.unwrap();
        let next=signed(&feed(1,2,vec![c]));let mut state=V::Null;
        stage_with(1,&next,&st,&t.root(),trust,|_,_|panic!("unchanged binary must not be downloaded"),|_|panic!("no fake progress dialog"),|v|{state=v.clone();Ok(())}).unwrap();
        assert_eq!(state["slots"]["native-runtime"]["dir"],st["slots"]["native-runtime"]["dir"]);assert_eq!(selected_pe(1,"native-runtime",&t.root(),&state,trust).unwrap().revision,4);
    }
    #[test]fn runtime12_rejects_incorrect_role_build_identity_or_architecture(){
        let t=Tmp::new();let id="native-runtime";
        let original=pe_fixture(id,7);let mut invalid=original.clone();invalid[132..134].copy_from_slice(&0x14cu16.to_le_bytes());
        for (b,declared) in [(invalid,7),(pe_fixture("native-updater",0),0),(original.clone(),8)]{
            let c=native_item(id,4,declared,&b);let f=signed(&feed(1,9,vec![c]));
            assert!(round(1,&f,&V::Null,&t.root(),&b).0.is_err());
        }
        let mut mismatch=native_item(id,4,7,&original);mismatch["baseVersion"]=json!("5.0.1");
        assert!(validate_item(1,&mismatch).is_err());
        let b=pe_fixture("native-updater",0);let c=native_item("native-updater",2,0,&b);
        assert!(validate_item(1,&c).is_err());
    }
    #[test]fn runtime12_rejects_replay_or_component_security_downgrade(){
        let t=Tmp::new();let id="native-runtime";let b=pe_fixture(id,7);
        let c=native_item(id,8,7,&b);let e=signed(&feed(1,20,vec![c.clone()]));
        let(_,_,state)=round(1,&e,&V::Null,&t.root(),&b);assert!(!state.is_null());
        for (rev,sb) in [(7,7),(8,8),(9,6)]{
            let next_bytes=pe_fixture(id,sb);let next=native_item(id,rev,sb,&next_bytes);
            let f=signed(&feed(1,21,vec![next]));let(r,_,same)=round(1,&f,&state,&t.root(),&next_bytes);
            assert!(r.is_err());assert_eq!(state,same);
        }
        let f=signed(&feed(1,25,vec![native_item(id,9,7,&b)]));let(r,_,new)=round(1,&f,&state,&t.root(),&b);r.unwrap();
        // A valid but older slot cannot supersede a newer signed head declaring a replacement.
        let mut spliced=new;spliced["slots"][id]=state["slots"][id].clone();
        assert!(selected_pe(1,id,&t.root(),&spliced,trust).is_none());
    }
    #[test]
    fn signed_native_apply_and_disable_both_channels() {
        for (i, id, name, data) in [
            (1, "backend", "network-policy.json", DATA),
            (2, "updater", "download-policy.json", UPD),
        ] {
            let t = Tmp::new();
            let c = item(id, name, data);
            let env = signed(&feed(i, 4, vec![c.clone()]));
            let (r, ev, state) = round(i, &env, &V::Null, &t.root(), data);
            r.unwrap();
            assert!(ev
                .iter()
                .any(|j| j["phase"] == "download" && j["bytes"] == data.len() as u64));
            for p in ["prepare", "verify", "apply", "done"] {
                assert!(ev.iter().any(|j| j["phase"] == p));
            }
            let slot = &state["slots"][id];
            let actual = read_asset(&t.root(), id, slot["dir"].as_str().unwrap(), &c["files"][0])
                .unwrap()
                .1;
            assert_eq!(actual, data);
            let (r, e, unchanged) = round(i, &env, &state, &t.root(), data);
            r.unwrap();
            assert!(e.is_empty());
            assert_eq!(unchanged, state);
            let mut off = c;
            off["action"] = json!("disable");
            off["files"] = json!([]);
            let dis = signed(&feed(i, 5, vec![off]));
            let (r, e, next) = round(i, &dis, &state, &t.root(), &[]);
            r.unwrap();
            assert_eq!(e.last().unwrap()["phase"], "done");
            assert_eq!(
                trust(&next["slots"][id]["envelope"], i).unwrap()["components"][0]["action"],
                "disable"
            );
            assert!(
                round(i, &env, &next, &t.root(), data).0.is_err(),
                "signed stale sequence"
            );
        }
    }
    #[test]
    fn signature_replay_and_runtime_gate() {
        let t = Tmp::new();
        let c = item("backend", "network-policy.json", DATA);
        let base = signed(&feed(1, 7, vec![c.clone()]));
        assert!(
            verify(&base, 1).is_err(),
            "production public key remains pinned"
        );
        let mut invalid = base.clone();
        invalid["signature"] = json!(STANDARD.encode([0u8; 64]));
        let (r, ev, st) = round(1, &invalid, &V::Null, &t.root(), DATA);
        assert!(r.is_err() && ev.is_empty() && st.is_null());
        let (_, _, st) = round(1, &base, &V::Null, &t.root(), DATA);
        assert!(!st.is_null());
        let mut altered = c.clone();
        altered["revision"] = json!(3);
        assert!(
            round(1, &signed(&feed(1, 7, vec![altered])), &st, &t.root(), DATA)
                .0
                .is_err(),
            "same sequence different content"
        );
        let mut legacy = c.clone();
        legacy["runtime"] = json!("webview2");
        let (r, e, st) = round(
            1,
            &signed(&feed(1, 8, vec![legacy])),
            &V::Null,
            &t.root(),
            DATA,
        );
        assert!(r.is_ok() && e.is_empty() && st.is_null());
        let mut foreign = c;
        foreign["files"][0]["name"] = json!("update-service.js");
        assert!(round(
            1,
            &signed(&feed(1, 8, vec![foreign])),
            &V::Null,
            &t.root(),
            DATA
        )
        .0
        .is_err());
    }
    #[test]
    fn signed_bad_content_failed_no_partial_commit() {
        let t = Tmp::new();
        let c = item("backend", "network-policy.json", DATA);
        let e = signed(&feed(1, 3, vec![c.clone()]));
        let (_, _, old) = round(1, &e, &V::Null, &t.root(), DATA);
        let mut changed=c.clone();changed["revision"]=json!(3);
        let (r, events, st) = round(
            1,
            &signed(&feed(1, 4, vec![changed])),
            &old,
            &t.root(),
            b"corrupt",
        );
        assert!(r.is_err() && st == old);
        assert_eq!(events.last().unwrap()["phase"], "failed");
        let mut url = c;
        url["files"][0]["url"] = json!("https://example.invalid/not-in-project.json");
        assert!(
            round(1, &signed(&feed(1, 4, vec![url])), &old, &t.root(), DATA)
                .0
                .is_err()
        );
        let bad = br#"{"schema":1,"requestTimeoutSeconds":9,"newUrl":"https://invalid"}"#;
        let (r, e, st) = round(
            1,
            &signed(&feed(
                1,
                4,
                vec![item("backend", "network-policy.json", bad)],
            )),
            &old,
            &t.root(),
            bad,
        );
        assert!(r.is_err() && st == old);
        assert_eq!(e.last().unwrap()["phase"], "failed");
        let slot = &old["slots"]["backend"];
        let file = &trust(&slot["envelope"], 1).unwrap()["components"][0]["files"][0];
        let (path, _) =
            read_asset(&t.root(), "backend", slot["dir"].as_str().unwrap(), file).unwrap();
        fs::write(path, b"bad").unwrap();
        assert!(read_asset(&t.root(), "backend", slot["dir"].as_str().unwrap(), file).is_err());
    }
    #[test]
    fn no_partial_activation_on_storage_failure() {
        let t = Tmp::new();
        let env = signed(&feed(
            2,
            9,
            vec![item("updater", "download-policy.json", UPD)],
        ));
        let mut events = vec![];
        let r = stage_with(
            2,
            &env,
            &V::Null,
            &t.root(),
            trust,
            |_, f| {
                f(0);
                Ok(UPD.to_vec())
            },
            |v| events.push(v),
            |_| Err("fixture save failed".into()),
        );
        assert!(r.is_err());
        assert_eq!(events.last().unwrap()["phase"], "failed");
        assert_eq!(fs::read_dir(t.root()).unwrap().count(), 0);
    }
    #[test]
    fn signed_native_png_actually_decodes() {
        let bytes=STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAFUlEQVR4nGM0imr6z8DAwMAEIkAYAB64AhHUAevyAAAAAElFTkSuQmCC").unwrap();
        let t = Tmp::new();
        let c = item("renderer", "app-icon.png", &bytes);
        let (r, ev, state) = round(
            1,
            &signed(&feed(1, 10, vec![c])),
            &V::Null,
            &t.root(),
            &bytes,
        );
        r.unwrap();
        assert_eq!(ev.last().unwrap()["phase"], "done");
        assert!(state["slots"]["renderer"].is_object());
        let mut invalid = bytes[..32].to_vec();
        invalid.extend_from_slice(&[0; 16]);
        let c = item("renderer", "app-icon.png", &invalid);
        let (r, ev, st) = round(
            1,
            &signed(&feed(1, 11, vec![c])),
            &state,
            &t.root(),
            &invalid,
        );
        assert!(r.is_err() && st == state);
        assert_eq!(ev.last().unwrap()["phase"], "failed");
    }

    fn frontend12_ico()->Vec<u8> {
        let mut b=vec![0;22+40+16+8]; b[2]=1;b[4]=1;b[6]=2;b[7]=2;b[10]=1;b[12]=32;
        b[14]=64;b[18]=22;b[22]=40;b[26]=2;b[30]=4;b[34]=1;b[36]=32;
        b[62..78].fill(0xbb);b
    }
    fn frontend12_assets()->BTreeMap<String,Vec<u8>> {
        let png=STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAYAAABytg0kAAAAFUlEQVR4nGM0imr6z8DAwMAEIkAYAB64AhHUAevyAAAAAElFTkSuQmCC").unwrap();
        crate::frontend12::NAMES.into_iter().map(|n|(n.to_string(),match n{
            "remote-index.html"=>b"<!doctype html><title>HOT12-HTML</title>".to_vec(),
            "remote-app.js"=>b"/* HOT12-JS */".to_vec(),"remote-styles.css"=>b"/* HOT12-CSS */".to_vec(),
            "app.ico"=>frontend12_ico(),_=>png.clone()
        })).collect()
    }
    fn frontend12_stage(t:&Tmp)->V {
        let bytes=frontend12_assets(); let mut c=item("renderer","app.ico",&bytes["app.ico"]);
        c["files"]=json!(bytes.iter().map(|(k,v)|file(k,v)).collect::<Vec<_>>());
        let env=signed(&feed(1,12,vec![c]));let mut record=V::Null;
        stage_with(1,&env,&V::Null,&t.root(),trust,|f,p|{
            let b=bytes[f["name"].as_str().unwrap()].clone();p(b.len() as u64);Ok(b)
        },|_|{},|x|{record=x.clone();Ok(())}).unwrap();record
    }
    #[test] fn frontend12_real_lan_http_signed_assets_and_disable() {
        let t=Tmp::new();let state=frontend12_stage(&t);let dir=t.root();let rec=state.clone();
        crate::hub::lan::frontend12_http_probe(move|n|effective_at(1,"renderer",n,&dir,&rec,trust).map(|x|x.1)).unwrap();
        let (p,_)=effective_at(1,"renderer","remote-app.js",&t.root(),&state,trust).unwrap();fs::write(p,b"changed").unwrap();
        let body=|rec:&V|crate::frontend12::web("/app.js",|n|effective_at(1,"renderer",n,&t.root(),rec,trust).map(|x|x.1)).unwrap().1;
        assert_eq!(body(&state),include_str!("../../../renderer/remote/app.js"));
        let mut off=item("renderer","app.ico",&frontend12_ico());off["action"]=json!("disable");off["files"]=json!([]);
        let(r,_,next)=round(1,&signed(&feed(1,13,vec![off])),&state,&t.root(),&[]);r.unwrap();
        for n in crate::frontend12::NAMES {assert!(effective_at(1,"renderer",n,&t.root(),&next,trust).is_none())}
        assert_eq!(body(&next),include_str!("../../../renderer/remote/app.js"))
    }
    #[test] fn frontend12_real_win32_images_and_icon() {
        use windows_sys::Win32::Graphics::{Gdi::DeleteObject,GdiPlus::*};
        use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon,GetIconInfo,ICONINFO};
        let t=Tmp::new();let state=frontend12_stage(&t);
        unsafe{
            let mut token=0;let init=GdiplusStartupInput{GdiplusVersion:1,..Default::default()};assert_eq!(GdiplusStartup(&mut token,&init,std::ptr::null_mut()),0);
            for n in crate::frontend12::NAMES.into_iter().filter(|n|crate::frontend12::png(n)){
                let b=effective_at(1,"renderer",n,&t.root(),&state,trust).unwrap().1;
                let(im,stream)=crate::frontend12::decode_image(&b).unwrap();let(mut w,mut h)=(0,0);assert_eq!(GdipGetImageWidth(im,&mut w),0);assert_eq!(GdipGetImageHeight(im,&mut h),0);assert_eq!((w,h),(2,2));GdipDisposeImage(im);drop(stream);
            }GdiplusShutdown(token);
            let b=effective_at(1,"renderer","app.ico",&t.root(),&state,trust).unwrap().1;
            let ico=crate::frontend12::icon(&b).unwrap();let mut info:ICONINFO=std::mem::zeroed();assert_ne!(GetIconInfo(ico,&mut info),0);assert_ne!(info.fIcon,0);DeleteObject(info.hbmColor.cast());DeleteObject(info.hbmMask.cast());DestroyIcon(ico);
        }
    }
    #[test] fn frontend12_reject_names_malformed_assets_and_limits(){
        use crate::frontend12::{limit,validate};
        for n in ["../remote-app.js","remote/app.js","remote-index.html:alternate","settings.js","main.js","app.EXE","remote-APP.js"]{assert_eq!(limit(n),0);assert!(validate_item(1,&item("renderer",n,b"x")).is_err())}
        assert_eq!(limit("cover.png"),8<<20); assert_eq!(limit("installed-background.png"),8<<20);
        for b in [Vec::new(),vec![0],vec![0xff;4],b"A\0B".to_vec(),vec![b'a';(512<<10)+1]] {assert!(validate("remote-app.js",&b).is_err())}
        let mut bad=frontend12_ico(); bad[4]=255; assert!(validate("app.ico",&bad).is_err());
        let mut bad=frontend12_ico();bad[18]=200;assert!(validate("app.ico",&bad).is_err());
        let mut bad=frontend12_ico();bad[26]=100;assert!(validate("app.ico",&bad).is_err());
        assert!(validate("support-coffee.png",b"bad").is_err());
    }

    #[test]
    fn retain_order_cap_and_no_duplicate_failed_retries() {
        let mut q = Queue::default();
        let f = |key: &str, n: u64| json!({"key":key,"profile":"components","sequence":n,"phase":"failed","error":"fixture","finished":true});
        q.report(f("first", 1));
        q.report(f("repeat", 1));
        assert_eq!(q.visible().len(), 1);
        q.apply(&json!("first"), "dismiss").unwrap();
        q.report(f("again", 1));
        assert!(
            q.visible().is_empty(),
            "acknowledged same failure not re-prompted"
        );
        for n in 2..22 {
            q.report(f(&format!("F{n}"), n));
        }
        let rows = q.visible();
        assert_eq!(rows.len(), 16);
        assert_eq!(rows[0]["sequence"], 6);
        assert_eq!(rows[15]["sequence"], 21);
    }
    #[test]
    fn announcement_archive_bounded_after_real_activation() {
        let t = Tmp::new();
        let mut record = V::Null;
        for n in 1..=23 {
            let mut v = feed(1, n, vec![item("backend", "network-policy.json", DATA)]);
            v["announcement"] = json!({"title":format!("公告{n}"),"body":"已签名并实装的数据更新"});
            let (r, _, next) = round(1, &signed(&v), &record, &t.root(), DATA);
            r.unwrap();
            record = next;
        }
        let h = record["history"].as_array().unwrap();
        assert_eq!(h.len(), 20);
        assert_eq!(trust(&h[0]["envelope"], 1).unwrap()["sequence"], 23);
        assert_eq!(trust(&h[19]["envelope"], 1).unwrap()["sequence"], 4);
    }

    #[test]
    fn runtime_consumer_revalidates_corruption_and_repairs_same_sequence() {
        let t = Tmp::new();
        let c = item("backend", "network-policy.json", DATA);
        let e = signed(&feed(1, 8, vec![c]));
        let (r, _, old) = round(1, &e, &V::Null, &t.root(), DATA);
        r.unwrap();
        let (p, b) =
            effective_at(1, "backend", "network-policy.json", &t.root(), &old, trust).unwrap();
        assert_eq!(
            serde_json::from_slice::<V>(&b).unwrap()["requestTimeoutSeconds"],
            12
        );
        fs::write(p, b"broken").unwrap();
        assert!(
            effective_at(1, "backend", "network-policy.json", &t.root(), &old, trust).is_none(),
            "consumer uses builtin after corruption"
        );
        let (r, ev, new) = round(1, &e, &old, &t.root(), DATA);
        r.unwrap();
        assert_eq!(ev.last().unwrap()["phase"], "done");
        assert_eq!(
            effective_at(1, "backend", "network-policy.json", &t.root(), &new, trust)
                .unwrap()
                .1,
            DATA
        );
        assert!(
            effective_at(1, "backend", "network-policy.json", &t.root(), &new, verify).is_none(),
            "arbitrary local record cannot grant trust"
        );
    }
    #[test]
    fn real_job_dispatcher_returns_download_then_stored_terminal() {
        let t = Tmp::new();
        let e = signed(&feed(
            1,
            44,
            vec![item("backend", "network-policy.json", DATA)],
        ));
        let mut captured = V::Null;
        let read = || crate::hub::checked("hotfixJobs", &json!([]), "").unwrap();
        stage_with(
            1,
            &e,
            &V::Null,
            &t.root(),
            trust,
            |_, f| {
                f(DATA.len() as u64);
                Ok(DATA.to_vec())
            },
            |j| {
                captured = j["key"].clone();
                announce(j.clone());
                if j["phase"] == "download" && j["bytes"] == 0 {
                    crate::hub::checked("hotfixAction", &json!([j["key"], "background"]), "")
                        .unwrap();
                }
            },
            |_| Ok(()),
        )
        .unwrap();
        let result = read();
        let j = result
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["key"] == captured)
            .unwrap();
        assert!(j["finished"] == true && j["background"] == true && j["phase"] == "done");
        assert!(biz::load(JOURNAL).unwrap()["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|j| j["key"] == captured));
        crate::hub::checked("hotfixAction", &json!([captured, "dismiss"]), "").unwrap();
        assert!(!read()
            .as_array()
            .unwrap()
            .iter()
            .any(|j| j["key"] == captured));
    }

    #[test]
    fn signed_digest_mirror_fallback_and_path_boundaries() {
        let f = file("network-policy.json", DATA);
        let mut hosts = vec![];
        let b = from_mirrors(&f, |url| {
            hosts.push(url.to_owned());
            Ok(if url.starts_with(GH) {
                b"wrong".to_vec()
            } else {
                DATA.to_vec()
            })
        })
        .unwrap();
        assert_eq!(b, DATA);
        assert_eq!(hosts.len(), 2);
        assert!(hosts[1].starts_with(GE));
        for name in [
            "../app-icon.png",
            "assets/../app-icon.png",
            "evil.js",
            "plugin.dll",
            "app-icon.PNG",
        ] {
            assert!(validate_item(1, &item("renderer", name, DATA)).is_err());
        }
        let mut bad = f;
        bad["url"] = json!(format!("{GH}/launcher-components/../x"));
        assert!(from_mirrors(&bad, |_| panic!("must not get to network")).is_err());
    }

    #[test]
    fn hide_sync_dismiss_and_keep_independent_channels() {
        let mut q = Queue::default();
        q.jobs
            .push(json!({"key":"U","phase":"download","finished":false}));
        q.jobs
            .push(json!({"key":"C","phase":"done","finished":true}));
        q.apply(&json!("U"), "background").unwrap();
        assert_eq!(q.visible().len(), 1);
        q.apply(&V::Null, "hide").unwrap();
        assert!(q.tray);
        q.jobs.iter_mut().find(|j| j["key"] == "U").unwrap()["finished"] = json!(true);
        q.apply(&V::Null, "sync").unwrap();
        assert!(!q.tray && q.visible().len() == 2);
        q.apply(&json!("C"), "dismiss").unwrap();
        assert_eq!(q.visible()[0]["key"], "U");
        assert!(q.apply(&json!("U"), "unknown").is_err());
    }
}

pub(super) fn active_seq(i: usize) -> u64 {
    biz::load(&active_file(i))
        .and_then(|r| verify(&r["head"], i).ok())
        .map(|f| seq(&f))
        .unwrap_or(0)
}
fn applied_history(old: &V, envelope: &V, feed: &V) -> Vec<V> {
    let mut rows = vec![];
    let mut bytes = 0usize;
    let a = &feed["announcement"];
    if a["title"]
        .as_str()
        .is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= 100)
        && a["body"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= 12_000)
    {
        rows.push(json!({"at":biz::now(),"envelope":envelope}));
        bytes += envelope["payload"].as_str().map(str::len).unwrap_or(0);
    }
    for row in old["history"].as_array().into_iter().flatten() {
        if rows.len() >= 20 {
            break;
        }
        let Some(payload) = row["envelope"]["payload"].as_str() else {
            continue;
        };
        if row["envelope"]["payload"] == envelope["payload"] {
            continue;
        }
        if bytes + payload.len() > 1_500_000 {
            break;
        }
        bytes += payload.len();
        rows.push(row.clone());
    }
    rows
}
pub(super) fn notices() -> V {
    let mut out = vec![];
    for i in 1..3 {
        let r = biz::load(&active_file(i)).unwrap_or_default();
        let Ok(current) = verify(&r["head"], i) else {
            continue;
        };
        let highest = seq(&current);
        let mut seen = BTreeSet::new();
        for row in r["history"].as_array().into_iter().flatten().take(20) {
            let Ok(f) = verify(&row["envelope"], i) else {
                continue;
            };
            let n = seq(&f);
            if n > highest || !seen.insert(n) || !plan(i, &f).is_ok_and(|v| !v.is_empty()) {
                continue;
            }
            let a = &f["announcement"];
            if !a["title"].is_string() || !a["body"].is_string() {
                continue;
            }
            out.push(json!({"id":format!("hotfix-{i}-{n}"),"version":n,"title":a["title"],"body":a["body"],"digest":format!("verified-{i}-{n}"),"active":n==highest,"type":"notice","at":row["at"],"profile":profile(i)}));
        }
    }
    out.sort_by_key(|r| std::cmp::Reverse(r["at"].as_u64().unwrap_or(0)));
    json!(out)
}

fn intact(root: &Path, items: &[V], state: &V, env: &V) -> bool {
    items.iter().all(|c| {
        let id = c["id"].as_str().unwrap();
        let slot = &state["slots"][id];
        if slot["envelope"]["payload"] != env["payload"] {
            return false;
        }
        if c["action"] == "disable" {
            return true;
        }
        let Some(dir) = slot["dir"].as_str() else {
            return false;
        };
        c["files"]
            .as_array()
            .is_some_and(|a| a.iter().all(|f| read_asset(root, id, dir, f).is_ok()))
    })
}
fn retire_dirs(root: &Path, old: &V, next: &V) {
    if no_link(root).is_err() {
        return;
    }
    let used: BTreeSet<&str> = next["slots"]
        .as_object()
        .into_iter()
        .flat_map(|o| o.values())
        .filter_map(|s| s["dir"].as_str())
        .collect();
    let previous: BTreeSet<&str> = old["slots"]
        .as_object()
        .into_iter()
        .flat_map(|o| o.values())
        .filter_map(|s| s["dir"].as_str())
        .collect();
    let known_good=root.parent().and_then(|d|read_proof_json(&d.join("native12-known-good.json")));
    for token in previous.difference(&used) {
        if known_good.as_ref().and_then(|v|v["dir"].as_str())==Some(*token){continue}
        if !uuid::Uuid::parse_str(token).is_ok_and(|id| id.to_string() == **token) {
            continue;
        }
        let d = root.join(token);
        if no_link(&d).is_err() {
            continue;
        }
        for n in [
            "network-policy.json",
            "download-policy.json","launcher-runtime.exe","launcher-updater.exe",
        ].into_iter().chain(crate::frontend12::NAMES) {
            let p = d.join(n);
            if no_link(&p).is_ok() {
                let _ = fs::remove_file(p);
            }
        }
        // Never recursively delete, and never remove any unrecognized filename.
        let _ = fs::remove_dir(&d);
    }
}
