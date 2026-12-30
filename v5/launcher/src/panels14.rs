use super::*;
use views::Ui;
use backend::trim;
const PR:[&str;5]=["idle","belowNormal","normal","aboveNormal","high"];
const MODES:[&str;5]=["system","all","performance","efficiency","custom"];
fn rows(a:&App)->&[V]{
    let s=&a.core.state;
    match a.panel{10=>&s["game"]["installations"]["installations"],11=>&s["policy"]["topology"]["cpuSets"],_=>&s["instances"]}.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn size(a:&App)->usize{match a.panel{10=>4,11=>12,_=>5}}
fn pages(a:&App)->usize{if a.panel==11 && a.draft["expanded"]!=true{return 1}rows(a).len().div_ceil(size(a)).max(1)}
pub fn open(a:&mut App,id:usize){
    a.panel=id;a.scroll=0;a.notice_focus=0;a.resume_fps=false;
    a.core.popup=Some(json!({}));a.core.archive=true;
    a.draft=a.core.state["policy"]["policies"][PRESETS[a.p]].clone();
    if !a.draft.is_object(){a.draft=hub::recommendation(PRESETS[a.p])}
    a.draft["expanded"]=json!(a.draft["cpuMode"]=="custom");
}
fn close(a:&mut App){a.panel=0;a.core.popup=None;a.scroll=0;a.core.archive=false;a.draft=V::Null;}
fn bounds(a:&App)->Box4{
    match a.panel{
        11=>(1168,65,420,912),
        10=>(858,148,718,254+128*rows(a).len().clamp(1,4) as i32),
        _=>{let h=258+107*rows(a).len().min(5) as i32;(490,(1025-h)/2,620,h)}
    }
}
fn controls(a:&App)->Vec<(usize,Box4,String,bool)>{
    let (x,y,w,h)=bounds(a);
    let d=&a.draft;
    let mut items=vec![];
    let mut push=|i,b,label:&str,on|items.push((i,b,label.to_string(),on));
    let page=a.scroll.min(pages(a)-1);
    let start=page*size(a);
    if a.panel==11{
        push(9000,(1191,89,34,34),"‹",false);
        for (i,t) in ["低","低于正常","正常","高于正常","高"].iter().enumerate(){
            push(9100+i,(1193+i as i32*74,284,72,34),t,d["priority"]==PR[i]);
        }
        for (i,t) in ["系统管理","全部核心","性能核心","能效核心","自定义"].iter().enumerate(){
            push(9110+i,(1193+(i%2)as i32*189,360+(i/2)as i32*66,if i==4{369}else{180},57),t,d["cpuMode"]==MODES[i]);
        }
        if matches!(d["cpuMode"].as_str(),Some("all"|"custom")){
            push(9120,(1193,602,369,38),if d["excludeCpu0"]==true{"✓  为系统保留 CPU 0"}else{"为系统保留 CPU 0"},d["excludeCpu0"]==true)
        }
        push(9121,(1193,if d["expanded"]==true{646}else{787},369,34),if d["expanded"]==true{"收起逻辑处理器明细    ∧"}else{"查看逻辑处理器明细    ∨"},false);
        if d["expanded"]!=true{
            let mut j=0;
            for (i,kind) in ["performance","efficiency","uniform"].iter().enumerate(){
                if rows(a).iter().any(|r|r["coreType"]==*kind){
                    push(9140+i,(1193,666+j*60,369,55),["性能核心","能效核心","全部核心"][i],d["cpuMode"]=="all"||d["cpuMode"]==*kind);
                    j+=1;
                }
            }
        }
        for (i,r) in rows(a).iter().skip(start).take(if d["expanded"]==true{12}else{0}).enumerate(){
            let t=match r["coreType"].as_str(){Some("performance")=>"P",Some("efficiency")=>"E",_=>"核"};
            let on=match d["cpuMode"].as_str(){Some("custom")=>d["cpuSetIds"].as_array().is_some_and(|ids|ids.contains(&r["id"])),Some("all")=>true,_=>d["cpuMode"]==r["coreType"]};
            let skip=d["excludeCpu0"]==true&&r["group"]==0&&r["logicalProcessorIndex"]==0;
            push(9200+i,(1193+(i%3)as i32*124,686+(i/3)as i32*40,120,36),&format!("{}{} · G{}:{}",t,r["coreIndex"],r["group"],r["logicalProcessorIndex"]),on&&!skip)
        }
        push(9130,(1193,925,144,36),"恢复推荐",false);
        push(9131,(1345,925,217,36),&format!("保存到 {}",PRESETS[a.p]),true)
    }else{
        if a.panel==10{
            push(9010,(1290,178,121,40),"扫描全部磁盘",false);
            push(9011,(1418,178,126,40),"＋ 添加目录",false);
        }else{push(9000,(x+w-128,y+h-61,104,37),"关闭",true)}
        push(9000,(x+w-35,y+8,26,28),"×",false);
        for (i,r) in rows(a).iter().skip(start).take(size(a)).enumerate(){
            if a.panel==10{
                let yy=353+i as i32*128;
                if r["active"]!=true{
                    if r["valid"]!=false{push(9300+i,(1436,yy,108,34),"切换到此包体",false)}
                    push(9310+i,(1436,yy+40,108,32),"移除记录",false)
                }
                push(9320+i,(888,yy+9,40,40),"◫",false);
            }else if r["isPrimary"]!=true {push(9400+i,(986,y+133+i as i32*107,96,34),"设为主号",false)}
        }
    }
    if pages(a)>1{
        let xx=if a.panel==11{1193}else{x+24};
        let yy=if a.panel==11{849}else{y+h-52};
        push(9001,(xx,yy,75,30),"上一页",false);
        push(9002,(xx+82,yy,96,30),&format!("{}/{}  ›",page+1,pages(a)),false);
    }
    items
}
pub fn hit(a:&App,x:i32,y:i32)->usize{
    let (l,t,w,h)=bounds(a);
    if !(l..l+w).contains(&x)||!(t..t+h).contains(&y){return 9000}
    controls(a).into_iter().find(|(_, (l,t,w,h),_,_)|(*l..*l+*w).contains(&x)&&(*t..*t+*h).contains(&y)).map_or(0,|c|c.0)
}
pub fn paint(u:&mut Ui,a:&App){
    let b=bounds(a);let(x,y,_,h)=b;
    u.c.rect(b,24,if a.dark{0xfa1e3042}else{0xfaf3f8fd},u.line);
    let items=rows(a);
    let start=a.scroll.min(pages(a)-1)*size(a);
    let visible=items.iter().skip(start).take(size(a));
    match a.panel{
        11=>{
            let t=&a.core.state["policy"]["topology"];
            u.h(1236,106,"进程调度高级配置");u.hr(1169,147,418);
            u.c.icon(0xe950,1207,195,20,u.blue);
            u.t(1234,174,"CPU 信息");
            let model=t["model"].as_str().unwrap_or("未能读取处理器信息").trim();
            u.c.text(&trim(model,47),1234,196,if model.chars().count()>38{12}else{14},u.ink,true);
            u.t(1234,219,&format!("{} 核心 · {} 逻辑处理器 · {}",t["physicalCoreCount"],t["logicalProcessorCount"],if t["heterogeneous"]==true{"混合架构"}else{"统一架构"}));
            u.b(1193,264,"进程优先级");u.b(1193,342,"核心策略");u.b(1193,577,"核心拓扑");
            if !matches!(a.draft["cpuMode"].as_str(),Some("all"|"custom")){u.t(1193,622,"当前核心策略由系统或处理器类型决定。");}
            u.hr(1169,880,418);u.t(1193,902,"仅保存到当前画质预设，不与其他预设共用");
        },
        10=>{
            u.h(890,197,"游戏包体");u.t(890,225,"切换后，画质、启动通道和帧率状态会重新检测。");
            u.hr(873,248,682);u.b(890,281,"自动检测已完成");
            let scan=&a.core.state["game"]["installations"]["scan"];
            u.t(890,306,&format!("已检查 {}   当前记录 {} 个有效游戏包体",trim(&scan["drives"].as_array().into_iter().flatten().filter_map(V::as_str).collect::<Vec<_>>().join("、"),32),items.iter().filter(|r|r["valid"]!=false).count()));
            if items.is_empty(){u.t(890,380,"未检测到游戏包体，请添加游戏目录。")}
            for(i,r) in visible.enumerate(){
                let yy=335+i as i32*128;
                if r["active"]==true{u.c.center("正在使用",(1436,yy+35,108,35),15,if a.dark{0x7edec3}else{0x007758},true);}
                u.c.rect((885,yy,3,116),1,if r["active"]==true{0xff000000|u.blue}else{0xffefac62},0);
                u.b(942,yy+22,&format!("{}   {}   {}",r["platformLabel"].as_str().unwrap_or("游戏目录"),if r["platformId"]=="fever"{"MRZH"}else{"LIFEAFTER"},if r["active"]==true{"当前使用"}else{""}));
                u.c.text(&trim(r["root"].as_str().unwrap_or(""),53),942,yy+44,14,u.ink,false);
                let last=r["lastUsedAt"].as_i64().filter(|n|*n>0).and_then(chrono::DateTime::from_timestamp_millis).map(|t|t.with_timezone(&chrono::Local).format("%m/%d %H:%M").to_string()).unwrap_or_else(||"尚未使用".into());
                u.c.text(&format!("版本 {}   {} · {}   最后使用 {last}",trim(r["version"].as_str().unwrap_or("未知"),17),r["sourceLabel"].as_str().unwrap_or(""),r["folderHint"].as_str().unwrap_or("")),942,yy+66,13,u.sub,false);
                u.t(942,yy+92,&format!("{}    {}    {}",if r["valid"]==false{"无效目录"}else{"画质配置"},if r["performanceAvailable"]==true{"性能 x64-3"}else{""},if r["fpsAvailable"]==true{"帧率可用"}else{""}));
                u.hr(892,yy+119,650)
            }
            u.c.text("自动扫描只读取目录结构，移除记录不会删除任何游戏文件。",if pages(a)>1{1070}else{890},y+h-30,14,u.sub,false);
        },
        _=>{
            u.h(x+25,y+38,"全部实例");u.t(x+25,y+66,&format!("共 {} 个实例",items.len()));
            if items.is_empty(){u.t(x+25,y+136,"当前没有运行中的游戏实例。")}
            for (i,r) in visible.enumerate(){
                let yy=y+107*i as i32+117;
                u.b(x+25,yy,&format!("{}   PID {}   {}",trim(r["name"].as_str().unwrap_or("游戏实例"),20),r["pid"],if r["isPrimary"]==true{"主号"}else{""}));
                for(j,line)in page::instance_metrics(r).iter().enumerate(){u.t(x+25,yy+27+26*j as i32,line)}
                u.hr(x+25,yy+79,560)
            }
        }
    }
    for (id,b,t,on) in controls(a){
        if id==9120{
            u.b(1193,616,"为系统保留 CPU 0   ·   实验性");
            u.c.text(&format!("当前系统共 {} 个逻辑处理器",items.len()),1193,638,14,u.sub,false);
            u.toggle(1512,624,on);continue
        }
        if (9320..9324).contains(&id){let (x,y)=(b.0+6,b.1+9);
            u.c.rect((x,y,14,8),3,0xff000000|u.blue,0);
            u.c.rect((x,y+4,28,18),3,if a.dark{0xff295679}else{0xffd9edff},u.blue);continue}
        if matches!(id,9131) || id==9000 && t=="关闭"{
            u.c.rect(b,12,if a.dark{0xff60ccff}else{0xff0078d4},0);
            u.c.center(&t,b,16,if a.dark{0x0d2638}else{0xffffff},true);continue
        }
        if (9140..=9142).contains(&id){
            let kind=["performance","efficiency","uniform"][id-9140];
            let group=items.iter().filter(|r|r["coreType"]==kind).collect::<Vec<_>>();
            let cores=group.iter().map(|r|(r["group"].as_u64(),r["coreIndex"].as_u64())).collect::<std::collections::HashSet<_>>().len();
            u.c.rect(b,6,if on{0x2652c4fb}else{u.bg},0);
            u.c.icon(if on{0xe73e}else{0xe739},1210,b.1+27,16,u.blue);
            u.c.text(&t,1230,b.1+18,15,u.ink,true);
            let cpus=group.iter().map(|r|r["logicalProcessorIndex"].as_u64().unwrap_or(0)).collect::<Vec<_>>();
            let cpulist=if cpus.windows(2).all(|p|p[0]+1==p[1]){format!("{}–{}",cpus[0],cpus.last().unwrap())}else{trim(&cpus.iter().map(u64::to_string).collect::<Vec<_>>().join(","),22)};
            u.c.text(&format!("CPU {cpulist}"),1230,b.1+39,14,u.blue,false);
            u.c.text(&format!("{cores} 核心 · {} 线程",group.len()),1430,b.1+27,14,u.blue,false);
            continue
        }
        if (9110..=9114).contains(&id){
            u.c.rect(b,11,if on{0x3058b9ed}else{u.bg},if on{0xff000000|u.blue}else{0x304a708a});
            u.c.center(&t,(b.0,b.1+5,b.2,23),15,if on{u.blue}else{u.ink},true);
            u.c.center(["由 Windows 分配","主力高帧推荐","优先主力实例","适合挂机实例","自由选择核心"][id-9110],(b.0,b.1+28,b.2,23),14,if on{u.blue}else{u.sub},false);continue
        }
        u.c.rect(b,10,if on{if a.dark{0xff285471}else{0xffcfeaff}}else{u.bg},if on{u.blue}else{u.line});
        u.c.center(&t,b,if b.2<130{14}else{16},if on{u.blue}else{u.ink},on);
    }
}
pub fn route(a:&mut App,id:usize){
    if id==9000{close(a);return}
    if id==9001{a.scroll=a.scroll.saturating_sub(1);return}
    if id==9002{a.scroll=(a.scroll+1).min(pages(a)-1);return}
    if !controls(a).iter().any(|c|c.0==id){return}
    let start=a.scroll.min(pages(a)-1)*size(a);
    let h=a.core.owner;
    match id{
        9100..=9104=>a.draft["priority"]=json!(PR[id-9100]),
        9110..=9114=>{
            a.draft["cpuMode"]=json!(MODES[id-9110]);
            a.draft["expanded"]=json!(id==9114);a.scroll=0;
            if !matches!(id,9111|9114){a.draft["excludeCpu0"]=json!(false)}
        },
        9121=>{a.draft["expanded"]=json!(a.draft["expanded"]!=true);a.scroll=0;}
        9140..=9142=>{a.draft["cpuMode"]=json!(["performance","efficiency","all"][id-9140]);a.draft["excludeCpu0"]=json!(false);}
        9120=>a.draft["excludeCpu0"]=json!(a.draft["excludeCpu0"]!=true),
        9200..=9211=>{
            let r=rows(a)[start+id-9200].clone();
            let key=&r["id"];
            let mut ids=a.draft["cpuSetIds"].as_array().cloned().unwrap_or_default();
            if ids.contains(key){ids.retain(|v|v!=key)}else{ids.push(key.clone())}
            a.draft["cpuSetIds"]=json!(ids);a.draft["cpuMode"]=json!("custom");
        },
        9130=>a.draft=hub::recommendation(PRESETS[a.p]),
        9131=>{
            if a.draft["cpuMode"]=="custom" && !rows(a).iter().any(|r|a.draft["cpuSetIds"].as_array().is_some_and(|ids|ids.contains(&r["id"]))&&!(a.draft["excludeCpu0"]==true && r["group"]==0 && r["logicalProcessorIndex"]==0)){
                if !a.qa{backend::msg(h,"核心策略","自定义核心至少要选中一个可用 CPU。",false);}return
            }
            let mut policy=a.draft.clone();policy.as_object_mut().unwrap().remove("expanded");close(a);
            if !a.qa{a.service(11,"saveProcessPolicy",json!([PRESETS[a.p],policy]))}
        },
        9010|9011 if !a.qa=>{
            let (op,path)=if id==9010{("scan",String::new())}else if let Some(s)=business::pick(h){("choose",s)}else{return};
            close(a);a.job(10,move |_|Ok(business::handle(op,&path)?))
        }
        9300..=9323 if !a.qa=>{
            let path=rows(a)[start+id%10]["root"].as_str().unwrap_or("").to_owned();
            if id>=9320{backend::msg(h,"完整游戏目录",&path,false);return}
            let op=if id>=9310{if !backend::msg(h,"移除目录记录？",&format!("只会从启动器列表移除该记录，不会删除任何游戏文件。\n{path}"),true){return}"remove"}else{"switch"};
            close(a);a.job(10,move |_|Ok(business::handle(op,&path)?))
        }
        9400..=9404 if !a.qa=>{
            let r=&rows(a)[start+id-9400];
            let pid=r["pid"].as_u64().unwrap_or(0);let birth=r["startedAt"].as_u64().unwrap_or(0);
            if backend::msg(h,"设为主号",&format!("确认将 PID {pid} 设为主号？"),true){
                close(a);a.job(244,move |_|Ok(monitor::select_instance(pid,birth)?))
            }
        }
        _=>{}
    }
}
