use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{
    net::{IpAddr, UdpSocket},
    sync::Arc,
};
use tiny_http::{Header, Request, Response, Server};
use uuid::Uuid;
// Keep original V4 Run registrations when the executable remains in-place. Never
// adopt arbitrary names/commands or touch a value belonging to a different app.
mod login_item {
    use super::*;
    use std::path::{Component,Path};
    use std::ptr::{null,null_mut};
    use windows_sys::Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND,ERROR_SUCCESS,ERROR_MORE_DATA},
        System::Registry::*,
    };
    use std::os::windows::fs::MetadataExt;
    const PRODUCT_KEY:&str=r"Software\Microsoft\Windows\CurrentVersion\Uninstall\07122ce9-2e69-568a-b86c-28b264da7299";
    const RUN_KEY:&str=r"Software\Microsoft\Windows\CurrentVersion\Run";
    const EXE:&str="明日之后画质启动器.exe";
    // Electron defaults may use application name or AUMID. The legacy 09 name
    // is also recognized if and only if its command targets this exact image.
    const NAMES:[&str;6]=["org.lifeafter.graphicslauncher","明日之后画质启动器","lifeafter-graphics-launcher","electron.app.lifeafter-graphics-launcher","com.squirrel.lifeafter-graphics-launcher.lifeafter-graphics-launcher","LifeAfterNativeV5"];
    #[derive(Debug,Clone,PartialEq,Eq)]
    enum Value {Raw(u32,Vec<u8>), Opaque}
    impl Value {
        fn text(&self)->Option<String>{
            let Self::Raw(t,b)=self else{return None};
            if *t!=REG_SZ||b.len()<2||b.len()%2!=0{return None}
            let mut units=b.chunks_exact(2).map(|p|u16::from_le_bytes([p[0],p[1]])).collect::<Vec<_>>();
            if units.last()!=Some(&0){return None}
            units.pop();
            if units.contains(&0){return None}
            String::from_utf16(&units).ok()
        }
        fn string(s:&str)->Self{Self::Raw(REG_SZ,s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect())}
    }
    fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain([0]).collect()}
    fn err(s:&str)->Box<dyn std::error::Error+Send+Sync>{s.to_owned().into()}
    struct Key(HKEY);
    impl Drop for Key{fn drop(&mut self){unsafe{RegCloseKey(self.0);}}}
    fn open_key(name:&str,write:bool,create:bool)->R<Option<Key>>{
        let mut h=null_mut();let w=wide(name);let access=KEY_QUERY_VALUE|if write{KEY_SET_VALUE}else{0};
        let rc=unsafe{RegOpenKeyExW(HKEY_CURRENT_USER,w.as_ptr(),0,access,&mut h)};
        if rc==ERROR_SUCCESS{return Ok(Some(Key(h)))}
        if rc!=ERROR_FILE_NOT_FOUND{return Err(err("无法读取该产品的注册信息"))}
        if !create{return Ok(None)}
        let rc=unsafe{RegCreateKeyExW(HKEY_CURRENT_USER,w.as_ptr(),0,null(),REG_OPTION_NON_VOLATILE,access,null(),&mut h,null_mut())};
        if rc!=ERROR_SUCCESS{return Err(err("无法创建本用户启动项键"))}
        Ok(Some(Key(h)))
    }
    trait Store {
        fn get(&self,name:&str)->R<Option<Value>>;
        fn apply(&self,name:&str,value:&Option<Value>)->R<()>;
    }
    impl Store for Key {
        fn get(&self,name:&str)->R<Option<Value>>{
            let n=wide(name);let mut kind=0;let mut count=0u32;
            let rc=unsafe{RegQueryValueExW(self.0,n.as_ptr(),null(),&mut kind,null_mut(),&mut count)};
            if rc==ERROR_FILE_NOT_FOUND{return Ok(None)}
            if rc!=ERROR_SUCCESS{return Err(err("无法读取该产品的启动项值"))}
            if count>65536{return Ok(Some(Value::Opaque))}
            let mut data=vec![0u8;count as usize];
            let rc=unsafe{RegQueryValueExW(self.0,n.as_ptr(),null(),&mut kind,data.as_mut_ptr(),&mut count)};
            if rc==ERROR_MORE_DATA{return Err(err("启动项正在改变，未修改"))}
            if rc!=ERROR_SUCCESS{return Err(err("无法读取该产品的启动项数据"))}
            data.truncate(count as usize);Ok(Some(Value::Raw(kind,data)))
        }
        fn apply(&self,name:&str,value:&Option<Value>)->R<()>{
            let n=wide(name);
            let rc=unsafe{match value{
                None=>RegDeleteValueW(self.0,n.as_ptr()),
                Some(Value::Raw(t,b))=>RegSetValueExW(self.0,n.as_ptr(),0,*t,b.as_ptr(),b.len() as u32),
                Some(Value::Opaque)=>return Err(err("拒绝改写未知启动项")),
            }};
            if rc==ERROR_SUCCESS || (value.is_none()&&rc==ERROR_FILE_NOT_FOUND){Ok(())}else{Err(err("无法更改本产品启动项"))}
        }
    }
    fn normal_path(s:&str)->Option<String>{
        let s=s.replace('/',"\\");
        let s=s.strip_prefix(r"\\?\").unwrap_or(&s);
        let b=s.as_bytes();
        if b.len()<4||!b[0].is_ascii_alphabetic()||b[1]!=b':'||b[2]!=b'\\'||s[2..].contains(':'){return None}
        let p=Path::new(s);
        if p.components().any(|c|matches!(c,Component::ParentDir|Component::CurDir)){return None}
        Some(s.trim_end_matches('\\').to_lowercase())
    }
    fn same_path(a:&str,b:&str)->bool{normal_path(a).zip(normal_path(b)).is_some_and(|(a,b)|a==b)}
    fn command_path(s:&str)->Option<&str>{
        let s=s.trim();
        let (p,args)=if let Some(q)=s.strip_prefix('"'){q.split_once('"')?}
        else{let n=s.find(char::is_whitespace)?;s.split_at(n)};
        // Extra arguments, shell commands, malformed quotes, or ambiguous
        // unquoted paths with spaces are deliberately not owned.
        if args.trim()!="--background"||p.contains('"'){return None}
        Some(p)
    }
    fn owned(v:&Option<Value>,exe:&str)->bool{
        v.as_ref().and_then(Value::text).as_deref().and_then(command_path).is_some_and(|p|same_path(p,exe))
    }
    fn actual_exe()->R<String>{
        let p=crate::logical_exe()?;
        if !p.file_name().and_then(|n|n.to_str()).is_some_and(|n|n.eq_ignore_ascii_case(EXE)){return Err(err("当前程序不是原位安装版"))}
        for (i,a) in p.ancestors().enumerate(){let m=fs::symlink_metadata(a)?;if m.file_attributes()&0x400!=0||if i==0{!m.is_file()}else{!m.is_dir()}{return Err(err("安装路径不安全"))}}
        let path=p.to_str().ok_or("安装路径编码无效")?.to_owned();
        let key=open_key(PRODUCT_KEY,false,false)?.ok_or("未找到正式安装信息")?;
        let icon=key.get("DisplayIcon")?.and_then(|v|v.text()).ok_or("安装路径注册信息缺失")?;
        let icon=icon.trim().trim_end_matches(",0").trim().trim_matches('"');
        if !same_path(icon,&path){return Err(err("安装路径与注册信息不一致"))}
        if let Some(loc)=key.get("InstallLocation")?{
            let loc=loc.text().ok_or("安装目录注册信息无效")?;
            if !loc.is_empty()&&!same_path(loc.trim_matches('"'),p.parent().and_then(Path::to_str).ok_or("安装目录无效")?){return Err(err("安装目录与注册信息不一致"))}
        }
        Ok(path)
    }
    #[derive(Debug)]
    struct Change {name:&'static str,before:Option<Value>,after:Option<Value>}
    fn snapshot(s:&impl Store)->R<Vec<Option<Value>>>{NAMES.iter().map(|n|s.get(n)).collect()}
    fn plan(old:&[Option<Value>],exe:&str,enable:bool)->R<Vec<Change>>{
        if old.len()!=NAMES.len(){return Err(err("启动项快照不完整"))}
        let chosen=if enable{
            Some(old.iter().position(|v|owned(v,exe)).or_else(||old.iter().position(Option::is_none)).ok_or("启动项保留名称均被其他程序占用")?)
        }else{None};
        let mut changes=Vec::new();
        // Create before removing any duplicate, then rollback on partial failure.
        if let Some(i)=chosen{
            if old[i].is_none(){changes.push(Change{name:NAMES[i],before:None,after:Some(Value::string(&format!("\"{exe}\" --background")))})}
        }
        for (i,v) in old.iter().enumerate(){
            if Some(i)!=chosen&&owned(v,exe){changes.push(Change{name:NAMES[i],before:v.clone(),after:None})}
        }
        Ok(changes)
    }
    fn reconcile(s:&impl Store,exe:&str,enable:bool,persist:impl FnOnce()->R<()>)->R<()>{
        let old=snapshot(s)?;let changes=plan(&old,exe,enable)?;
        let mut completed:Vec<&Change>=Vec::new();
        let result=(||->R<()>{
            for c in &changes{
                if s.get(c.name)?!=c.before{return Err(err("启动项正在改变，未覆盖其他进程的设置"))}
                s.apply(c.name,&c.after)?;
                completed.push(c);
            }
            let after=snapshot(s)?;
            let n=after.iter().filter(|v|owned(v,exe)).count();
            if n!=usize::from(enable){return Err(err("启动项回读验证失败"))}
            persist()
        })();
        if let Err(e)=result{
            let mut rollback_ok=true;
            for c in completed.into_iter().rev(){
                match s.get(c.name){
                    Ok(v) if v==c.after=>if s.apply(c.name,&c.before).is_err(){rollback_ok=false},
                    _=>rollback_ok=false,
                }
            }
            if !rollback_ok{return Err(err("启动项更改失败且未能完整还原，请在 Windows 启动应用中检查本启动器"))}
            return Err(e)
        }
        Ok(())
    }
    static SERIAL:Mutex<()>=Mutex::new(());
    pub(super) fn state()->Option<bool>{
        if test(){return None}
        if crate::PORTABLE{return Some(false)}
        let exe=actual_exe().ok()?;
        let _g=SERIAL.lock().ok()?;
        let key=open_key(RUN_KEY,false,false).ok()?;
        if let Some(key)=key{Some(snapshot(&key).ok()?.iter().any(|v|owned(v,&exe)))}else{Some(false)}
    }
    pub(super) fn set(enable:bool)->R<()>{
        // Hard guard: no real registry writes in tests or local preview/review.
        if test()||crate::PORTABLE{return Err(err("仅正式安装版可更改系统启动项"))}
        let exe=actual_exe()?;
        let _g=SERIAL.lock().unwrap();
        let key=open_key(RUN_KEY,true,enable)?;
        if let Some(key)=key{reconcile(&key,&exe,enable,||put("autoStart",json!(enable)))}
        else{put("autoStart",json!(false))}
    }
    #[cfg(test)]
    mod tests{
        use super::*;
        use std::{cell::{Cell,RefCell},collections::BTreeMap};
        const P:&str=r"D:\Program Files (x86)\lal\lifeafter-graphics-launcher\明日之后画质启动器.exe";
        fn cmd(p:&str)->Value{Value::string(&format!("\"{p}\" --background"))}
        #[derive(Default)]struct Mem{
            vals:RefCell<BTreeMap<String,Value>>,
            calls:Cell<usize>,fail:Cell<usize>,
        }
        impl Mem{
            fn add(&self,n:&str,v:Value){self.vals.borrow_mut().insert(n.into(),v);}
        }
        impl Store for Mem{
            fn get(&self,n:&str)->R<Option<Value>>{Ok(self.vals.borrow().get(n).cloned())}
            fn apply(&self,n:&str,v:&Option<Value>)->R<()>{
                self.calls.set(self.calls.get()+1);
                if self.calls.get()==self.fail.get(){return Err(err("injected failure"))}
                match v{Some(v)=>self.add(n,v.clone()),None=>{self.vals.borrow_mut().remove(n);}}
                Ok(())
            }
        }
        #[test]fn exact_legacy_match_only(){
            assert!(owned(&Some(cmd(P)),P));assert!(owned(&Some(cmd(&P.to_lowercase())),P));
            assert!(!owned(&Some(cmd(r"D:\other\明日之后画质启动器.exe")),P));
            assert!(!owned(&Some(Value::string(&format!("\"{P}\" --background --something"))),P));
            assert!(!owned(&Some(Value::string(&format!("{P} --background"))),P));
            assert!(!owned(&Some(Value::Opaque),P));
        }
        #[test]fn take_over_and_disable_without_unrelated_mutation(){
            let m=Mem::default();
            m.add("明日之后画质启动器",cmd(P));m.add("LifeAfterNativeV5",cmd(P));
            m.add("org.lifeafter.graphicslauncher",cmd(r"D:\Other\App.exe"));
            m.add("UnrelatedProgram",cmd(P)); // unknown name retained even same command
            reconcile(&m,P,true,||Ok(())).unwrap();
            assert_eq!(m.get("明日之后画质启动器").unwrap(),Some(cmd(P)));
            assert_eq!(m.get("LifeAfterNativeV5").unwrap(),None);
            assert_eq!(m.get("org.lifeafter.graphicslauncher").unwrap(),Some(cmd(r"D:\Other\App.exe")));
            reconcile(&m,P,false,||Ok(())).unwrap();
            assert_eq!(m.get("明日之后画质启动器").unwrap(),None);
            assert_eq!(m.get("UnrelatedProgram").unwrap(),Some(cmd(P)));
            assert_eq!(m.get("org.lifeafter.graphicslauncher").unwrap(),Some(cmd(r"D:\Other\App.exe")));
            let count=m.calls.get();reconcile(&m,P,false,||Ok(())).unwrap();assert_eq!(m.calls.get(),count);
        }
        #[test]fn collision_never_clobbered(){
            let m=Mem::default();m.add(NAMES[0],Value::Opaque);
            reconcile(&m,P,true,||Ok(())).unwrap();
            assert_eq!(m.get(NAMES[0]).unwrap(),Some(Value::Opaque));assert_eq!(m.get(NAMES[1]).unwrap(),Some(cmd(P)));
            for n in NAMES{m.add(n,Value::Opaque)}
            let old=m.vals.borrow().clone();assert!(reconcile(&m,P,true,||Ok(())).is_err());assert_eq!(*m.vals.borrow(),old);
        }
        #[test]fn rollback_on_partial_failure_and_persist_failure(){
            let m=Mem::default();m.add(NAMES[0],cmd(P));m.add(NAMES[1],cmd(P));m.add(NAMES[2],cmd(P));
            let old=m.vals.borrow().clone();m.fail.set(2);assert!(reconcile(&m,P,false,||Ok(())).is_err());assert_eq!(*m.vals.borrow(),old);
            m.fail.set(0);assert!(reconcile(&m,P,false,||Err(err("preferences failed"))).is_err());assert_eq!(*m.vals.borrow(),old);
        }
    }
}

static CLIENTS: AtomicUsize = AtomicUsize::new(0);
pub(super) fn client_count()->usize {CLIENTS.load(Ordering::Relaxed)}
#[derive(Default)]
struct Pair {
    addr: String,
    code: String,
    expires: u64,
    bad: u8,
    qr: String,
}
impl Pair {
    fn rotate(&mut self) {
        self.code = format!("{:06}", Uuid::new_v4().as_u128() % 1000000);
        self.expires = biz::now() + 300000;
        self.bad = 0
    }
    fn check(&mut self, s: &str) -> bool {
        if self.bad >= 8 || biz::now() >= self.expires {
            return false;
        }
        if self.code == s {
            self.rotate();
            true
        } else {
            self.bad += 1;
            false
        }
    }
}
fn pair() -> &'static Mutex<Pair> {
    static S: OnceLock<Mutex<Pair>> = OnceLock::new();
    S.get_or_init(Default::default)
}
fn devices() -> Vec<V> {
    prefs()["devices"].as_array().cloned().unwrap_or_default()
}
fn digest(s: &str) -> String {
    STANDARD.encode(Sha256::digest(s.as_bytes()))
}
fn public_snapshot(mut v:V)->V {
    v["appVersion"]=json!(super::online::VERSION);
    v["generatedAt"]=json!(biz::now());
    if let Some(rows) = v["instances"].as_array_mut() {
        for r in rows {
            if let Some(m) = r.as_object_mut() {
                if let Some(policy)=m.get_mut("scheduling").and_then(V::as_object_mut){
                    policy.retain(|k,_|matches!(k.as_str(),"ok"|"preset"|"priority"|"priorityLabel"|"cpuMode"|"cpuModeLabel"));
                }
                m.retain(|k, _| {
                    matches!(
                        k.as_str(),
                        "pid" | "scheduling"
                            | "name"
                            | "startedAt"
                            | "workingSetBytes"
                            | "cpuPercent"
                            | "primary"
                            | "isPrimary"
                            | "durationMs"
                            | "runningSeconds"
                            | "width"
                            | "height"
                            | "responding"
                    )
                })
            }
        }
    }
    v
}
fn snap()->V {public_snapshot(monitor::dispatch("snapshot".into(),0).unwrap_or_default()["data"].clone())}
fn range_for(url:&str)->&str{
    let Some((_,q))=url.split_once('?')else{return "day"};
    q.split('&').filter_map(|p|p.split_once('=')).find(|(k,_)|*k=="range").map(|(_,v)|v).filter(|v|matches!(*v,"day"|"week"|"month"|"total")).unwrap_or("day")
}
pub(super) fn state() -> V {
    let s = pair().lock().unwrap();
    let mut d = devices();
    for i in &mut d {
        if let Some(m)=i.as_object_mut(){m.retain(|k,_|matches!(k.as_str(),"id"|"name"|"address"|"createdAt"|"lastSeenAt"));}
    }
    let running = !s.addr.is_empty();
    let back = monitor::BACK.load(std::sync::atomic::Ordering::Relaxed);
    let auto=login_item::state();
    json!({"minimizeToTray":tray(),"autoStart":auto.unwrap_or_else(||test() && prefs()["autoStart"]==true),"autoStartStateKnown":auto.is_some()||test(),"qrDataUrl":s.qr,"monitor":{"visible":!back,"intervalMs":monitor::interval_ms(),"remoteClientCount":client_count(),"instanceCount":snap()["instances"].as_array().map_or(0,Vec::len)},"server":{"enabled":prefs()["lanEnabled"]==true,"running":running,"address":s.addr.split(':').next(),"port":s.addr.rsplit_once(':').and_then(|(_,p)|p.parse::<u16>().ok()).unwrap_or(17667),"url":if running{format!("http://{}/",s.addr)}else{String::new()},"devices":d,"clientCount":CLIENTS.load(Ordering::Relaxed),"pairingCode":if biz::now()<s.expires && s.bad<8{s.code.as_str()}else{""},"pairingExpiresAt":s.expires}})
}
fn reply(req: Request, code: u16, mime: &str, data: String, cookie: String) {
    let mut r = Response::from_string(data).with_status_code(code);
    for (k, v) in [
        ("Content-Type", mime),
        ("Cache-Control", "no-store"),
        ("Content-Security-Policy","default-src 'self'; img-src 'self' data:; style-src 'self'; script-src 'self'; connect-src 'self'; object-src 'none'; frame-src 'none'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'"),
        ("X-Frame-Options", "DENY"),
        ("X-Content-Type-Options", "nosniff"),
        ("Set-Cookie", &cookie),
    ] {
        if !v.is_empty() {
            r.add_header(Header::from_bytes(k, v).unwrap())
        }
    }
    let _ = req.respond(r);
}
const JSON: &str = "application/json; charset=utf-8";
fn serve(req: Request) { serve_with(req, crate::hub::online::hotfix_frontend_bytes) }
fn serve_with(mut req: Request, signed_asset:impl FnOnce(&str)->Option<Vec<u8>>) {
    let url = req.url().to_owned();
    let path = url.split('?').next().unwrap();
    let header = |k: &'static str| {
        req.headers()
            .iter()
            .find(|h| h.field.equiv(k))
            .map_or("", |h| h.value.as_str())
            .to_owned()
    };
    let host = header("Host");
    let origin = header("Origin");
    let cookies = header("Cookie");
    let mut s = pair().lock().unwrap();
    let deny = |req| {
        reply(
            req,
            403,
            JSON,
            json!({"ok":false,"error":"配对无效或已过期"}).to_string(),
            String::new(),
        )
    };
    if !req
        .remote_addr()
        .is_some_and(|a| matches!(a.ip(),IpAddr::V4(ip) if ip.is_private()||ip.is_loopback()))
        || s.addr.is_empty()
        || host != s.addr
        || (!origin.is_empty() && origin != format!("http://{}", host))
    {
        return deny(req);
    }
    let peer = req
        .remote_addr()
        .map(|a| a.ip().to_string())
        .unwrap_or_default();
    let mut rows = devices();
    let token = cookies
        .split(';')
        .find_map(|v| v.trim().strip_prefix("la_remote_session="))
        .unwrap_or("");
    let key = digest(token);
    let now = biz::now();
    let found = rows.iter_mut().find(|x| {
        !token.is_empty()
            && x["digest"] == key
            && now.saturating_sub(x["createdAt"].as_u64().unwrap_or(0)) < 2592000000
    });
    let auth = found.is_some();
    if let Some(d) = found {
        if now.saturating_sub(d["lastSeenAt"].as_u64().unwrap_or(0)) > 30000 {
            d["lastSeenAt"] = json!(now);
            d["address"] = json!(peer);
            let _ = put("devices", json!(rows));
        }
    }
    let mut cookie = String::new();
    let mime = JSON;
    let body = if path == "/api/v1/pair" && req.method() == &tiny_http::Method::Post {
        if !matches!(req.body_length(), Some(1..=1024))
            || !header("Content-Type").starts_with("application/json")
            || rows.iter().filter(|d|now.saturating_sub(d["createdAt"].as_u64().unwrap_or(0))<2592000000).count() >= 32
        {
            return deny(req);
        }
        drop(s);
        let v: V = serde_json::from_reader(req.as_reader()).unwrap_or_default();
        s = pair().lock().unwrap();
        if s.addr != host || !s.check(v["code"].as_str().unwrap_or("").trim()) {
            return deny(req);
        }
        let token = Uuid::new_v4().simple().to_string();
        let t = biz::now();
        rows = devices();
        rows.retain(|d|now.saturating_sub(d["createdAt"].as_u64().unwrap_or(0))<2592000000);
        if rows.len()>=32{return deny(req)}
        rows.push(json!({"id":Uuid::new_v4().to_string(),"digest":digest(&token),"name":v["name"].as_str().unwrap_or("浏览器").chars().take(48).collect::<String>(),"address":peer,"createdAt":t,"lastSeenAt":t}));
        if put("devices", json!(rows)).is_err() {
            return deny(req);
        }
        cookie = format!(
            "la_remote_session={token}; HttpOnly; Path=/; SameSite=Strict; Max-Age=2592000"
        );
        json!({"ok":true,"authenticated":true}).to_string()
    } else {
        if req.method()!=&tiny_http::Method::Get{return reply(req,405,JSON,json!({"ok":false,"error":"不支持的请求方式"}).to_string(),String::new())}
        match path {
            "/" | "/app.js" | "/styles.css" => {
                // Fixed routes only. This is reached only after origin/host/method guards.
                drop(s);
                let (kind,data)=crate::frontend12::web(path,signed_asset).unwrap();
                return reply(req,200,kind,data,String::new())
            }
            "/api/v1/session" => json!({"ok":true,"authenticated":auth,"pairingRequired":true}).to_string(),
            _ if !auth => return reply(req,401,JSON,json!({"ok":false,"error":"设备尚未配对"}).to_string(),String::new()),
            "/api/v1/status" => ok(snap()).to_string(),
            "/api/v1/events" => {
                if CLIENTS.load(Ordering::Relaxed) >= 32 {
                    return deny(req);
                }
                CLIENTS.fetch_add(1, Ordering::Relaxed); monitor::wake();
                drop(s);
                thread::spawn(move || {
                    let _ = events(req, host, key);
                    CLIENTS.fetch_sub(1, Ordering::Relaxed); monitor::wake();
                    emit("background", &state())
                });
                return;
            }
            "/api/v1/history" => ok(history::aggregate(
                range_for(&url),
            ))
            .to_string(),
            _ => return deny(req),
        }
    };
    drop(s);
    if !cookie.is_empty() {
        emit("background", &state())
    }
    reply(req, 200, mime, body, cookie)
}
fn listen(addr: &str) -> R<()> {
    let mut s = pair().lock().unwrap();
    if !s.addr.is_empty() {
        return Ok(());
    }
    let server = Arc::new(Server::http(addr)?);
    s.addr = server.server_addr().to_string();
    let code = qrcode::QrCode::new(format!("http://{}/", s.addr))?;
    s.qr = format!(
        "data:image/svg+xml;base64,{}",
        STANDARD.encode(code.render::<qrcode::render::svg::Color>().build())
    );
    s.rotate();
    for _ in 0..3 {
        let server = server.clone();
        let at = s.addr.clone();
        thread::spawn(move || {
            while pair().lock().unwrap().addr == at {
                match server.recv_timeout(Duration::from_millis(400)) {
                    Ok(Some(req)) => serve(req),
                    Ok(None) => (),
                    Err(_) => break,
                }
            }
        });
    }
    Ok(())
}
pub(super) fn start() -> R<()> {
    let sock = UdpSocket::bind("0.0.0.0:0")?;
    sock.connect("192.0.2.1:80")?;
    match sock.local_addr()?.ip() {
        IpAddr::V4(ip) if ip.is_private() => listen(&format!("{ip}:17667")),
        _ => Err("未发现可用的局域网 IPv4 地址".into()),
    }
}
pub(super) fn request(op: &str, x: &V, y: &V) -> R {
    match op {
        "setBackgroundOption" => {
            let key = x.as_str().ok_or("缺少设置")?;
            let enable = y.as_bool().ok_or("无效开关")?;
            match key {
                "minimizeToTray" => (),
                "lanEnabled" if !test() => {
                    if enable {
                        start()?
                    } else {
                        *pair().lock().unwrap() = Pair::default()
                    }
                }
                "autoStart" => { login_item::set(enable)?; return Ok(ok(state())); }
                _ => return Err("无法更改此设置".into()),
            }
            put(key, y.clone())?
        }
        "rotatePairingCode" => pair().lock().unwrap().rotate(),
        "revokeRemoteDevice" | "revokeAllRemoteDevices" => {
            let _g = pair().lock().unwrap();
            let mut d = devices();
            d.retain(|v| op == "revokeRemoteDevice" && v["id"] != *x);
            put("devices", json!(d))?
        }
        "openRemotePage" => {
            let addr = pair().lock().unwrap().addr.clone();
            if addr.is_empty() {
                return Err("局域网服务未启动".into());
            }
            return open(&format!("http://{addr}/"));
        }
        _ => (),
    }
    Ok(ok(state()))
}
#[cfg(test)]
pub(crate) fn frontend12_http_probe<F:Fn(&str)->Option<Vec<u8>>+Send+'static>(reader:F)->R<()> {
    let server=Server::http("127.0.0.1:0")?;let addr=server.server_addr().to_string();
    let old={let mut p=pair().lock().unwrap();std::mem::replace(&mut p.addr,addr.clone())};
    struct Reset(String);impl Drop for Reset {fn drop(&mut self){pair().lock().unwrap().addr=std::mem::take(&mut self.0)}}
    let _restore=Reset(old);
    let worker=std::thread::spawn(move||{for _ in 0..7{
        let req=server.recv_timeout(Duration::from_secs(6)).unwrap().expect("loopback request timeout");
        serve_with(req,&reader)
    }});
    for (route,marker,mime) in [("/","HOT12-HTML","text/html"),("/app.js","HOT12-JS","application/javascript"),("/styles.css","HOT12-CSS","text/css")] {
        let r=ureq::get(&format!("http://{addr}{route}")).call()?;assert!(r.header("Content-Type").unwrap().starts_with(mime));assert!(r.header("Content-Security-Policy").unwrap().contains("script-src 'self'"));assert_eq!(r.header("X-Content-Type-Options"),Some("nosniff"));assert_eq!(r.header("Cache-Control"),Some("no-store"));assert!(r.into_string()?.contains(marker));
    }
    let status=|r:Result<ureq::Response,ureq::Error>|->u16 {r.err().and_then(|e|e.into_response()).map_or(0,|r|r.status())};
    assert_eq!(status(ureq::get(&format!("http://{addr}/api/v1/status")).call()),401);
    assert_eq!(status(ureq::get(&format!("http://{addr}/app.js")).set("Origin","http://invalid.example").call()),403);
    assert_eq!(status(ureq::get(&format!("http://{addr}/private.js")).call()),401);
    assert_eq!(status(ureq::post(&format!("http://{addr}/app.js")).send_string("not-an-update")),405);
    worker.join().unwrap();Ok(())
}

#[test]
fn pairing() -> R<()> {
    listen("127.0.0.1:0")?;
    let url = state()["server"]["url"].as_str().unwrap().to_string();
    let code = state()["server"]["pairingCode"].clone();
    let auth = || {
        ureq::post(&format!("{url}api/v1/pair"))
            .set("Content-Type", "application/json")
            .send_string(&json!({"code":code}).to_string())
    };
    let response = auth()?;
    let cookie = response
        .header("Set-Cookie")
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    let get = || {
        ureq::get(&format!("{url}api/v1/status"))
            .set("Cookie", cookie)
            .call()
    };
    assert!(auth().is_err());
    get()?;
    let stream = ureq::get(&format!("{url}api/v1/events"))
        .set("Cookie", cookie)
        .timeout(Duration::from_secs(8))
        .call()?;
    use std::io::BufRead;
    let mut lines = std::io::BufReader::new(stream.into_reader()).lines();
    for _ in 0..2 {
        assert_eq!(lines.next().unwrap()?, "event: snapshot");
        assert!(lines.next().unwrap()?.starts_with("data: "));
        assert_eq!(lines.next().unwrap()?, "")
    }
    assert_eq!(state()["server"]["clientCount"], 1);
    request("revokeAllRemoteDevices", &V::Null, &V::Null)?;
    assert!(get().is_err());
    assert!(lines.next().is_none());
    *pair().lock().unwrap() = Pair::default();
    Ok(())
}

fn events(req: Request, host: String, key: String) -> R<()> {
    use std::io::Write;
    let mut writer = req.into_writer();
    writer.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nTransfer-Encoding: chunked\r\n\r\n")?;
    emit("background", &state());
    loop {
        if pair().lock().unwrap().addr != host
            || !devices().iter().any(|x| {
                x["digest"] == key
                    && biz::now().saturating_sub(x["createdAt"].as_u64().unwrap_or(0)) < 2592000000
            })
        {
            break;
        }
        let data = format!("event: snapshot\ndata: {}\n\n", snap());
        write!(writer, "{:x}\r\n{}\r\n", data.len(), data)?;
        writer.flush()?;
        thread::sleep(Duration::from_secs(2))
    }
    writer.write_all(b"0\r\n\r\n")?;
    writer.flush()?;
    Ok(())
}



#[test] fn runtime08_lan_schema(){
 let v=public_snapshot(json!({"capturedAt":42,"instances":[{"pid":7,"name":"假账号","imagePath":"LOCAL_ONLY","ticks":151,"scheduling":{"ok":true,"preset":"900p 60","cpuMode":"system","cpuSetIds":[1],"error":"LOCAL_ONLY"}}]}));
 assert_eq!(v["instances"][0]["scheduling"]["preset"],"900p 60");assert!(v.get("appVersion").is_some());assert!(!v.to_string().contains("LOCAL_ONLY"));
 assert_eq!(range_for("/api/v1/history"),"day");assert_eq!(range_for("/api/v1/history?q=x&range=month&k=y"),"month");assert_eq!(range_for("/api/v1/history?range=other"),"day");
}
