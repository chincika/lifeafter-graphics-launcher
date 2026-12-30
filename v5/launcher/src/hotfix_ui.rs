//! Event-driven native overlay. Only display backend jobs; a successful feed scan is NOT an install.
use super::*;
use crate::views::Ui;
use std::sync::Mutex;
use std::collections::VecDeque;
static INBOX: Mutex<Option<V>> = Mutex::new(None);
pub const OK:usize=870;
pub const MORE:usize=871;
pub const UP:usize=872;
pub const DOWN:usize=873;
const ROWS:usize=4;
pub fn event(v:&V) { if v.is_array() { if let Ok(mut p)=INBOX.lock(){*p=Some(v.clone());} } }
fn take()->Option<V>{INBOX.lock().ok()?.take()}
fn text(v:&V)->&str{v.as_str().unwrap_or("")}
fn phase(j:&V)->&str{text(&j["phase"])}
fn terminal(j:&V)->bool{matches!(phase(j),"done"|"failed")}
fn ident(j:&V)->String{j.get("key").map(V::to_string).unwrap_or_default()}
fn valid(j:&V)->bool{!j["key"].is_null() && matches!(phase(j),"check"|"prepare"|"download"|"verify"|"apply"|"done"|"failed") && (terminal(j)||j["background"]!=true)}
fn title(j:&V)->&'static str {if j["kind"]=="recovery"{return "热更新生效结果"}if j["kind"]=="check"{return match phase(j){"done"=>"热更新检查已完成","failed"=>"热更新检查未完成",_=>"正在检查热更新"}}if phase(j)=="check"{return "正在检查热更新"}if phase(j)=="done"&&j["items"].as_array().is_some_and(|items|items.iter().any(|c|matches!(c["id"].as_str(),Some("native-runtime"|"native-updater")))){return "热更新已准备，等待生效"}match phase(j){
    "prepare"=>"正在准备热更新","download"=>"正在下载热更新","verify"=>"正在校验文件","apply"=>"正在应用更新","failed"=>"热更新未完成","done" if j["background"]==true=>"后台热更新已完成","done"=>"热更新已完成",_=>"热更新"}}
fn name(item:&V)->&str {match text(&item["id"]){"native-runtime"=>"原生启动器","native-updater"=>"原生更新工作器","backend"=>"后台组件","renderer"=>"原生界面资源","updater"=>"更新器",_=>"原生组件"}}
fn format_bytes(n:u64)->String{if n<1024{format!("{n} B")}else if n<1048576{format!("{:.1} KiB",n as f64/1024.)}else{format!("{:.1} MiB",n as f64/1048576.)}}
fn percent(j:&V)->Option<u64>{let t=j["total"].as_u64()?;if t==0{return None;}Some(((j["bytes"].as_u64()? as u128 * 100)/(t as u128)).min(100) as u64)}
fn wrap(s:&str,limit:usize)->Vec<String>{
    let mut rows=Vec::new();
    for line in s.lines(){
        let mut row=String::new();let mut n=0;
        let mut chars=line.chars().filter(|c|!c.is_control()).peekable();
        while let Some(c)=chars.next() {
            let mut token=c.to_string();
            // Keep short ASCII words, numbers, revisions and versions intact.
            // A very long URL/hash can still wrap to fit inside the dialog.
            if c.is_ascii_graphic(){while chars.peek().is_some_and(|c|c.is_ascii_graphic()){token.push(chars.next().unwrap());}}
            let width=token.chars().map(|c|if c.is_ascii(){1}else{2}).sum::<usize>();
            if width<=limit && n+width>limit && n>0{rows.push(std::mem::take(&mut row));n=0;}
            for c in token.chars(){let size=if c.is_ascii(){1}else{2};
                if n+size>limit && n>0{rows.push(std::mem::take(&mut row));n=0;}
                if n==0&&c==' '{continue;}
                row.push(c);n+=size;
            }
        }
        if !row.is_empty(){rows.push(row);}
    }
    rows
}
fn rows(j:&V,more:bool)->Vec<String>{
    let mut v=Vec::new();
    if let Some(message)=j["message"].as_str().filter(|s|!s.trim().is_empty()){v.extend(wrap(message,61));}
    if phase(j)=="failed" {
        if more {let e=text(&j["error"]);v.extend(wrap(if e.is_empty(){"没有返回详细错误。"}else{e},61));}
        else {v.push("此次热更新没有完成。可查看详情了解原因。".into());}
    }
    if let Some(items)=j["items"].as_array(){for item in items {
        let rev=item["revision"].as_u64().map(|n|format!(" · 修订 {n}")).unwrap_or_default();
        if more {let z=item["size"].as_u64().map(|n|format!(" · {}",format_bytes(n))).unwrap_or_default();v.extend(wrap(&format!("{}{rev}{z}",name(item)),61));}
        if phase(j)=="done" {let effect=text(&item["effect"]);let result=if !effect.is_empty(){effect}else if item["action"]=="disable"{"已停用该修复"}else{"已完成，未提供生效时间"};v.extend(wrap(&format!("{}：{}",name(item),result),61));}
    }}
    if v.is_empty() {v.push(if phase(j)=="failed"{"未返回错误详情。"}else{"没有更多组件明细。"} .to_string());}
    v
}
#[derive(Default)]
pub struct State{
    jobs:Vec<V>, current:String, pub expanded:bool, focus_more:bool, offset:usize, pub seen_balloon:VecDeque<String>,
}
impl State{
    pub fn sync(&mut self,v:&V){
        let prev=self.job().map(|j|(ident(j),terminal(j)));
        self.jobs=v.as_array().into_iter().flatten().filter(|j|valid(j)).cloned().collect();
        // A manifest-check job must not conceal the actual download/verify/apply job.
        // Keep a real update/error receipt until acknowledged; a no-change check receipt may yield to live progress.
        let live=self.jobs.iter().find(|j|matches!(phase(j),"prepare"|"download"|"verify"|"apply"));
        if !self.jobs.iter().any(|j|ident(j)==self.current){self.current=live.or_else(||self.jobs.first()).map(ident).unwrap_or_default();}
        else if self.job().is_some_and(|j|phase(j)=="check" || j["kind"]=="check" && phase(j)=="done"){if let Some(j)=live{self.current=ident(j);}}
        if self.job().map(|j|(ident(j),terminal(j)))!=prev{self.expanded=false;self.offset=0;self.focus_more=false;}
        self.offset=self.offset.min(self.limit());
    }
    fn job(&self)->Option<&V>{self.jobs.iter().find(|j|ident(j)==self.current)}
    pub fn present(&self)->bool{self.job().is_some()}
    pub fn limit(&self)->usize{self.job().filter(|j|terminal(j)).map_or(0,|j|rows(j,self.expanded).len().saturating_sub(ROWS))}
    pub fn scroll(&mut self,delta:isize){self.offset=self.offset.saturating_add_signed(delta).min(self.limit());}
    fn command(&mut self,id:usize)->Option<(V,&'static str)>{
        let j=self.job()?;let finished=terminal(j);
        match id{
            OK=>Some((j["key"].clone(),if finished{"dismiss"}else{"background"})),
            MORE if finished=>{self.expanded=!self.expanded;self.offset=0;None},
            UP=>{self.scroll(-1);None}, DOWN=>{self.scroll(1);None},_=>None
        }
    }
    pub fn key(&mut self,w:usize)->usize{
        match w{27=>OK,13|32=>if self.focus_more{MORE}else{OK},9=>{if self.job().is_some_and(terminal){self.focus_more=!self.focus_more;}0},33|38=>UP,34|40=>DOWN,_=>0}
    }
}
const PRIMARY:Box4=(818,670,300,44);
const SECOND:Box4=(482,670,311,44);
fn contains(b:Box4,x:i32,y:i32)->bool{x>=b.0&&y>=b.1&&x<b.0+b.2&&y<b.1+b.3}
pub fn hit(s:&State,x:i32,y:i32)->usize{
    let Some(j)=s.job() else{return 0;};
    if contains(PRIMARY,x,y){OK}
    else if terminal(j)&&contains(SECOND,x,y){MORE}
    else if s.limit()>0&&contains((1010,614,50,36),x,y){UP}
    else if s.limit()>0&&contains((1068,614,50,36),x,y){DOWN}
    else{0}
}
pub fn paint(u:&mut Ui<'_>,s:&State){
    let Some(j)=s.job() else{return;};
    u.c.rect((450,278,700,462),24,if u.dark{0xfc203346}else{0xfcf4f8fb},u.line);
    u.t(482,316, &format!("{}  ·  清单 #{}",if j["profile"]=="updater"{"更新器热更新"}else{"组件热更新"},j["sequence"].as_u64().map(|n|n.to_string()).unwrap_or_else(||"—".into())));
    u.c.text(title(j),482,363,25,u.ink,true);
    if terminal(j){
        let lines=rows(j,s.expanded);
        u.b(482,422,if s.expanded{"任务详情"}else if phase(j)=="failed"{"未完成"}else{"组件及生效时间"});
        for (i,line) in lines.iter().skip(s.offset).take(ROWS).enumerate(){u.t(482,466+i as i32*34,line);}
        if s.limit()>0{
            u.t(482,632,&format!("第 {}–{} 行，共 {} 行",s.offset+1,(s.offset+ROWS).min(lines.len()),lines.len()));
            for (x,label) in [(1010,"↑"),(1068,"↓")]{u.c.rect((x,614,50,36),8,u.bg,u.line);u.c.center(label,(x,614,50,36),17,u.ink,true);}
        }
        u.btn(SECOND.0,SECOND.1,SECOND.2,if s.expanded{"收起详情"}else{"查看详情"},false);
    }else{
        if phase(j)=="check"{
            u.b(482,428,"正在获取并校验发布清单");
            u.t(482,480,"完成检查后，才会下载适用的组件。");
            u.t(482,535,"可转入后台，不影响检查过程。");
        } else {
        let items=j["items"].as_array();let idx=j["index"].as_u64().unwrap_or(0) as usize;
        if let Some((item,n))=items.and_then(|a|a.get(idx).map(|i|(i,a.len()))){u.b(482,435,&format!("{}  ·  第 {} 项，共 {} 项",name(item),idx+1,n));}
        let p=percent(j);
        if let Some(n)=p{
            u.c.rect((482,505,636,8),4,u.bg,0);
            let w=636*n as i32/100;if w>0{u.c.rect((482,505,w,8),4.min(w/2),0xff0078d4,0);}
        }
        let mut label=Vec::new();if let Some(n)=p {label.push(format!("{n}%"));}
        if phase(j)=="download"{if let Some(n)=j["bytesPerSecond"].as_f64().filter(|n|*n>0.){label.push(format!("{}/s",format_bytes(n as u64)));}if let (Some(b),Some(t))=(j["bytes"].as_u64(),j["total"].as_u64().filter(|n|*n>0)){label.push(format!("{} / {}",format_bytes(b.min(t)),format_bytes(t)));}}
        if label.is_empty(){label.push("等待组件报告进度".into());}
        u.t(482,476,&label.join("  ·  "));
        for (i,(id,word)) in [("prepare","准备"),("download","下载"),("verify","校验"),("apply","应用")].iter().enumerate(){let x=482+158*i as i32;u.c.text(word,x,568,17,if phase(j)==*id{u.blue}else{u.sub},phase(j)==*id);}
        }
    }
    u.btn(PRIMARY.0,PRIMARY.1,PRIMARY.2,if terminal(j){"知道了"}else{"转入后台"},true);
    let b=if s.focus_more {SECOND}else{PRIMARY};u.c.rect((b.0-3,b.1-3,b.2+6,b.3+6),14,0,if u.dark{0xff90d8ff}else{0xff28465f});
}
fn op(key:V,s:&str)->bool{match backend::call("hotfixAction",json!([key,s]),""){Ok(_)=>true,Err(e)=>{log(&format!("热更新操作失败：{e}"));false}}}
pub fn visibility(hidden:bool){if !hub::test(){op(V::Null,if hidden{"hide"}else{"sync"});}}
pub fn route(app:&mut App,id:usize){
    if let Some((key,opname))=app.core.hf.command(id){
        if app.qa{
            let mut next=app.core.hf.jobs.clone();next.retain(|j|j["key"]!=key);app.core.hf.sync(&json!(next));
        }else if !op(key,opname){app.status="未能更新热修复任务状态，请重试。".into();}
        if let Some(v)=take(){app.core.hf.sync(&v);}
    }
}
pub fn tick(app:&mut App)->bool{
    let Some(v)=take()else{return false};
    app.core.hf.sync(&v);
    let hwnd=app.core.owner as HWND;
    if !app.qa && !hwnd.is_null() && unsafe{IsWindowVisible(hwnd)==0}{
        let jobs=app.core.hf.jobs.iter().filter(|j|terminal(j)).cloned().collect::<Vec<_>>();
        for j in jobs{let k=ident(&j);if !app.core.hf.seen_balloon.contains(&k){
            unsafe{balloon(hwnd,title(&j));}
            app.core.hf.seen_balloon.push_back(k);if app.core.hf.seen_balloon.len()>32{app.core.hf.seen_balloon.pop_front();}
        }}
    }
    true
}
pub(crate) unsafe fn balloon(h:HWND,title:&str){
    use windows_sys::Win32::UI::Shell::*;
    let mut n=NOTIFYICONDATAW::default();n.cbSize=std::mem::size_of_val(&n) as _;n.hWnd=h;n.uID=1;n.uFlags=NIF_INFO;n.dwInfoFlags=NIIF_INFO;
    for (d,c) in n.szInfoTitle.iter_mut().zip(title.encode_utf16()){*d=c;}
    for (d,c) in n.szInfo.iter_mut().zip("打开启动器查看任务结果。".encode_utf16()){*d=c;}
    Shell_NotifyIconW(NIM_MODIFY,&n);
}
// Rich native component details: each data line is wrapped before painting, and
// the full list is reachable via wheel, Page Up/Down, and the two scroll buttons.
const DETAIL_ROWS:usize=18;
const DETAIL_BUTTON_CLOSE:Box4=(330,882,452,44);
const DETAIL_BUTTON_CHECK:Box4=(818,882,452,44);
fn nlabel(v:&V)->String{v.as_u64().filter(|n|*n>0).map_or_else(||"—".to_string(),|n|format!("#{n}"))}
fn local_time(v:&V)->String{
    v.as_i64().filter(|t|*t>0).and_then(chrono::DateTime::from_timestamp_millis)
      .map(|t|t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_else(||"尚未检查".into())
}
fn info(v:&V,k:&str)->String{v[k].as_str().filter(|s|!s.is_empty()).unwrap_or("—").into()}
fn label_phase(c:&V)->&str{match c["phase"].as_str(){Some("checking")=>"检查中",Some("ok")=>"检查完成",Some("failed")=>"检查未完成",Some("disabled")=>"未启用",_=>"尚未检查"}}
fn label_status(c:&V)->&str{match c["status"].as_str(){Some("verified")=>"已验证",Some("pending")=>"待生效",Some("active")=>"已生效",Some("withdrawn")=>"已撤回",Some("rollback")=>"已回退",Some("rejected")=>"已拒载",Some("invalid")=>"无效",Some("builtin")=>"内置",_=>if c["builtin"]==true{"内置"}else{""}}}
fn details_rows(v:&V)->Vec<(bool,String)>{
    let mut out=vec![];
    let mut add=|b:bool,s:String|{out.extend(wrap(&s,100).into_iter().map(|line|(b,line)))};
    add(true,"检测通道 · 两个独立签名清单".into());
    for (id,cap,latest,active) in [("components","组件通道","latest","sequence"),("updater","更新器通道","updaterSequence","updaterActiveSequence")]{
        let c=v["checks"].as_array().and_then(|a|a.iter().find(|x|x["profile"]==id)).unwrap_or(&V::Null);
        add(true,format!("{cap} · {} · 已验证 {} / 已应用 {}",label_phase(c),nlabel(&v[latest]),nlabel(&v[active])));
        // Both fields are explicit even when the last check failed or is offline.
        let (t,s)=if id=="components" && c.is_null(){(&v["checkedAt"],&v["source"])}else{(&c["checkedAt"],&c["source"])};
        let src=s.as_str().filter(|x|!x.is_empty()).unwrap_or("无已验证来源");
        let signature=match c["signature"].as_str(){Some("verified"|"valid")=>"签名已验证",Some("failed"|"invalid"|"rejected")=>"签名校验失败",Some("not_checked")=>"签名尚未校验（未获取有效清单）",Some("cached")=>"沿用已验证缓存",_=>if c["signature"]==true{"签名已验证"}else{"签名状态见清单"}};
        add(false,format!("上次检查 {} · {signature}",local_time(t)));
        add(false,format!("来源：{src}"));
        if let Some(e)=c["error"].as_str().filter(|s|!s.is_empty()){add(false,format!("检查错误：{e}"));}
    }
    if v["checks"].as_array().is_none_or(|a|a.is_empty()){
        if let Some(e)=v["error"].as_str().filter(|s|!s.is_empty()){add(false,format!("检查错误：{e}"));}
    }
    add(true,"组件状态 · 内置 / 修订 / 已运行 / 生效结果".into());
    for (id,title) in [("backend","后台策略"),("renderer","原生界面资源"),("native-runtime","原生启动器"),("updater","更新器策略"),("native-updater","原生更新工作器")]{
        let item=v["items"].as_array().and_then(|a|a.iter().find(|x|x["id"]==id)).unwrap_or(&V::Null);
        let mut tags=vec![title.to_owned()];if !label_status(item).is_empty(){tags.push(label_status(item).into());}
        if let Some(rev)=item["revision"].as_u64(){tags.push(format!("清单修订 {rev}"));}
        else if item["builtin"]==true{tags.push("内置版本".into())}
        if let Some(rev)=item["runningRevision"].as_u64(){tags.push(format!("运行修订 {rev}"));}
        if let Some(n)=item["securityBuild"].as_u64(){tags.push(format!("安全构建 {n}"));}
        add(true,tags.join(" · "));
        add(false,item["state"].as_str().filter(|s|!s.is_empty()).unwrap_or("尚无状态").into());
        if let Some(e)=item["effect"].as_str().filter(|s|!s.is_empty()&&Some(*s)!=item["state"].as_str()){add(false,format!("生效：{e}"));}
        if let Some(e)=item["error"].as_str().filter(|s|!s.is_empty()){add(false,format!("结果：{e}"));}
    }
    out
}
pub fn details_bound(v:&V)->usize{details_rows(v).len().saturating_sub(DETAIL_ROWS)}
pub fn details_hit(a:&App,x:i32,y:i32)->usize{
    if contains(DETAIL_BUTTON_CLOSE,x,y){403}
    else if contains(DETAIL_BUTTON_CHECK,x,y){if upgrade_ui::local_test(a.core.updates())||a.core.busy{0}else{303}}
    else if details_bound(&a.core.state["hot"])>0 && contains((1154,829,54,38),x,y){196}
    else if details_bound(&a.core.state["hot"])>0 && contains((1216,829,54,38),x,y){195}
    else{0}
}
pub fn paint_details(u:&mut Ui<'_>,a:&App){
    let d=&a.core.state["hot"];let rows=details_rows(d);let offset=a.scroll.min(rows.len().saturating_sub(DETAIL_ROWS));
    u.c.rect((300,70,1000,891),26,if u.dark{0xfc203346}else{0xfcf4f8fb},u.line);
    u.c.text("热更新详情",330,122,27,u.ink,true);
    u.t(330,168,&format!("启动器 v{}  ·  {}",info(d,"version"),if d["checking"]==true||a.core.manual_hotfix{"正在检查热更新"}else{"签名验证后应用，不替换用户数据"}));
    u.hr(330,193,940);
    for (i,(head,text)) in rows.iter().skip(offset).take(DETAIL_ROWS).enumerate(){
        let y=222+i as i32*32;
        u.c.text(text,330+if *head{0}else{15},y,17,if *head{u.ink}else{u.sub},*head);
    }
    u.hr(330,806,940);
    let summary=if rows.len()>DETAIL_ROWS{format!("第 {}–{} 行，共 {} 行 · 滚轮或 ↑ ↓ 查看",offset+1,(offset+DETAIL_ROWS).min(rows.len()),rows.len())}else{"已显示全部组件与检测详情".into()};
    u.t(330,847,&summary);
    if rows.len()>DETAIL_ROWS{
        for (x,text) in [(1154,"↑"),(1216,"↓")]{u.c.rect((x,829,54,38),8,u.bg,u.line);u.c.center(text,(x,829,54,38),18,u.ink,true);}
    }
    u.btn(DETAIL_BUTTON_CLOSE.0,DETAIL_BUTTON_CLOSE.1,DETAIL_BUTTON_CLOSE.2,"关闭",false);
    if upgrade_ui::local_test(a.core.updates())||a.core.busy{
        let b=DETAIL_BUTTON_CHECK;u.c.rect(b,13,0x5591a6bb,0);u.c.center(if a.core.busy{"正在处理其他任务"}else{"本地测试版不联网检查"},b,16,u.sub,false)
    }else{u.btn(DETAIL_BUTTON_CHECK.0,DETAIL_BUTTON_CHECK.1,DETAIL_BUTTON_CHECK.2,"检查热更新",true)}
}

// Review-only details specimen; contains no live network endpoint, user data or authority.
pub fn details_fixture()->V{
    json!({"version":"5.0.0-preview","sequence":14,"latest":15,"updaterSequence":7,"updaterActiveSequence":6,"checks":[
        {"profile":"components","phase":"ok","checkedAt":1798520000000u64,"source":"https://example.invalid/fixture","signature":"verified"},
        {"profile":"updater","phase":"failed","checkedAt":1798520030000u64,"source":"https://example.invalid/cache","signature":"cached","error":"本次更新器清单读取失败。保留上次已验证的清单。"}
    ],"items":[
        {"id":"backend","builtin":true,"status":"builtin","state":"当前使用内置网络策略。"},
        {"id":"renderer","revision":2,"status":"verified","state":"刷新局域网页后采用签名资源；桌面图标和图片下次打开启动器生效。"},
        {"id":"native-runtime","revision":9,"runningRevision":8,"securityBuild":3,"status":"rollback","state":"本次运行修订 8；修订 9 窗口初始化失败，已经隔离。"},
        {"id":"updater","revision":2,"status":"verified","state":"下次下载读取已验证并发参数。"},
        {"id":"native-updater","revision":7,"status":"pending","state":"升级交接前再次验证，确认工作器身份后启用。","error":format!("{}末尾唯一错误标记","示例长错误文字。".repeat(20))}
    ]})
}

// Isolated --review fixtures only: these never install anything or touch product update state.
pub fn fixture(phase:&str)->V{json!([{"key":"review","profile":"components","sequence":8,"phase":phase,"finished":matches!(phase,"done"|"failed"),"background":phase=="done","bytes":32768,"total":65536,"bytesPerSecond":14080,"index":0,"items":[{"id":"renderer","revision":3,"size":65536,"effect":"重开界面后生效"}],"error":if phase=="failed"{"校验未通过，未应用更新。"}else{""}}])}
#[cfg(test)]mod tests{
    use super::*;
#[test]fn ui13_manual_check_is_visible_without_unlocking_other_jobs(){
        let mut s=State::default();s.sync(&json!([{"key":"scan","kind":"check","phase":"check"}]));assert!(s.present());assert_eq!(title(s.job().unwrap()),"正在检查热更新");assert_eq!(s.command(OK).unwrap().1,"background");
        s.sync(&json!([{"key":"scan","kind":"check","phase":"done","message":"检查完成，未发现需要更新的组件"}, fixture("download")[0]]));assert_eq!(phase(s.job().unwrap()),"download");
        let mut c=backend::Core::from_state(json!({}),vec![json!({"id":"queued"})]);c.hf=s;c.busy=true;
        assert!(!c.hotfix_modal());c.manual_hotfix=true;assert!(c.hotfix_modal()&&c.busy);
        c.popup=Some(json!({"title":"已打开公告"}));assert!(!c.hotfix_modal());c.popup=None;c.details=true;assert!(!c.hotfix_modal());
    }
    #[test]fn ui13_full_details_and_scroll(){
        let d=details_fixture();
        let lines=details_rows(&d);let joined=lines.iter().map(|(_,s)|s.as_str()).collect::<Vec<_>>().join("");
        for name in ["后台策略","原生界面资源","原生启动器","更新器策略","原生更新工作器","清单修订 9","运行修订 8","安全构建 3","来源：","已验证 #15","已应用 #14","末尾唯一错误标记"]{assert!(joined.contains(name),"{name} absent");}
        assert!(details_bound(&d)>0);assert!(lines.iter().all(|(_,s)|s.chars().map(|c|if c.is_ascii(){1}else{2}).sum::<usize>()<=100));
    }
    #[test]fn ui13_recovery_no_false_success(){
        let mut v=json!({"key":"r","kind":"recovery","phase":"failed","message":"已恢复此前健康修订","error":"窗口初始化未通过，修订9未生效"});
        assert_eq!(title(&v),"热更新生效结果");assert!(rows(&v,false).join("").contains("已恢复此前健康修订"));
        v["kind"]=json!("check");v["phase"]=json!("done");v["message"]=json!("没有需要更新的组件");assert_eq!(title(&v),"热更新检查已完成");assert!(rows(&v,false).join("").contains("没有需要更新"));
    }
    #[test]fn ui13_manual_terminal_reply_does_not_cover_receipt(){
        let state=json!({"game":{"root":"fixture","installation":{"platformId":"fever"}},"media":{"available":true},"boot":{"update":{"installKind":"installed"}},"active":[],"archive":[],"history":[]});
        let mut a=App::initial(PathBuf::from(ROOT),true,backend::Core::from_state(state.clone(),vec![]));
        a.core.busy=true;a.core.manual_hotfix=true;a.core.details=false;
        event(&fixture("done"));
        a.core.tx.send((303,Ok(json!({"result":{"items":[],"error":""},"state":state})))).unwrap();
        assert!(a.tick());assert!(!a.core.details);assert!(!a.core.busy);assert!(a.core.hotfix_modal());assert_eq!(a.control_at(968,692),OK);
    }
    #[test]fn ui13_signature_failure_and_numeric_wrap_are_explicit(){
        let mut d=details_fixture();d["checks"][0]["signature"]=json!("failed");d["checks"][1]["signature"]=json!("not_checked");
        let joined=details_rows(&d).iter().map(|(_,s)|s.as_str()).collect::<Vec<_>>().join(" ");
        assert!(joined.contains("签名校验失败"));assert!(joined.contains("签名尚未校验"));
        let lines=wrap("已恢复此前签名修订 210",20);assert!(lines.iter().any(|s|s.contains("210")));assert!(!lines.iter().any(|s|s.ends_with("2")));
        let word="x".repeat(150);assert_eq!(wrap(&word,61).concat(),word);
    }
    #[test]fn queue_and_modes(){
        let mut s=State::default();s.sync(&fixture("download"));assert!(s.present());assert_eq!(percent(s.job().unwrap()),Some(50));
        assert_eq!(s.command(OK).unwrap().1,"background");
        s.sync(&json!([{"key":"other","phase":"prepare"},fixture("verify")[0]]));assert_eq!(ident(s.job().unwrap()),"\"review\"");
        s.sync(&fixture("failed"));assert_eq!(s.key(9),0);assert_eq!(s.key(13),MORE);s.command(MORE);assert!(s.expanded);
        assert!(rows(s.job().unwrap(),true).iter().any(|x|x.contains("未应用")));assert_eq!(s.key(27),OK);assert_eq!(s.command(OK).unwrap().1,"dismiss");
        s.sync(&json!([]));assert!(!s.present());
    }
    #[test]fn no_phantom_success_and_valid_geometry(){
        let mut s=State::default();s.sync(&json!([{"key":"empty","phase":"current"},{"key":"hidden","phase":"download","background":true}]));assert!(!s.present());
        s.sync(&fixture("done"));assert_eq!(title(s.job().unwrap()),"后台热更新已完成");assert_eq!(hit(&s,820,671),OK);assert_eq!(hit(&s,484,672),MORE);assert_eq!(hit(&s,484,716),0);
        assert_eq!(percent(&json!({"total":0,"bytes":15})),None);assert_eq!(percent(&json!({"total":5})),None);assert_eq!(percent(&json!({"total":5,"bytes":30})),Some(100));
    }
}


#[cfg(test)]
#[test]
fn hotfix_all_phases_and_long_error_scroll() {
    let jobs=["prepare","download","verify","apply","done","failed"];
    for (phase,expected) in jobs.iter().zip(["正在准备热更新","正在下载热更新","正在校验文件","正在应用更新","后台热更新已完成","热更新未完成"]) {
        let mut state=State::default(); state.sync(&fixture(phase));
        let j=state.job().unwrap();assert_eq!(title(j),expected);assert_eq!(terminal(j),matches!(*phase,"done"|"failed"));
        assert_eq!(hit(&state,520,679)==MORE,terminal(j));
    }
    let mut v=fixture("failed");v[0]["error"]=json!("文件未替换 / 行尾仍可读。".repeat(90));
    let mut s=State::default();s.sync(&v);s.command(MORE);assert!(s.limit()>ROWS);
    s.scroll(999);assert_eq!(s.offset,s.limit());assert_eq!(hit(&s,1030,625),UP);
    s.command(UP);assert_eq!(s.offset+1,s.limit());s.command(MORE);assert_eq!(s.offset,0);
}

