use super::*;
use chrono::{Datelike, Days, Local, Months, TimeZone};
fn union(mut spans: Vec<(u64, u64)>) -> u64 {
    spans.sort_unstable();
    let mut last = 0;
    let mut total = 0;
    for (a, b) in spans {
        total += b.saturating_sub(a.max(last));
        last = last.max(b)
    }
    total
}
fn stats(rows: &[V], a: u64, b: u64) -> V {
    let mut groups = std::collections::BTreeMap::<String, (u64, Vec<_>)>::new();
    let mut all = vec![];
    let mut recent = vec![];
    let mut launches = 0;
    let mut launched_duration = 0u64;
    for row in rows.iter().rev() {
        let from = row["from"].as_u64().unwrap_or(0);
        let launch = from >= a && from < b && row["countsAsLaunch"] != false;
        if launch {
            launches += 1;
        }
        let s = from.max(a);
        let active = row["active"] == true;
        let e = if active { b } else { row["endedAt"].as_u64().unwrap_or(0).min(b) };
        if e <= s {
            continue;
        }
        let name = row["account"].as_str().unwrap_or("未知");
        let g = groups.entry(name.into()).or_default();
        if launch {
            g.0 += 1;
            launched_duration += e-s;
        }
        all.push((s, e));
        g.1.push((s, e));
        recent.push(json!({"account":name,"pid":row["pid"],"startedAt":from,"endedAt":if active{V::Null}else{row["endedAt"].clone()},"durationMs":e-s,"active":active}));
    }
    recent.sort_by_key(|v|std::cmp::Reverse(v["startedAt"].as_u64().unwrap_or(0)));
    let total = union(all);
    let mut accounts: Vec<_> = groups
        .into_iter()
        .map(|(account, (n, v))| json!({"account":account,"launches":n,"durationMs":union(v)}))
        .collect();
    accounts.sort_by_key(|v| std::cmp::Reverse(v["durationMs"].as_u64()));
    let top = accounts.first().cloned().unwrap_or_default();
    json!({"accounts":accounts,"mostUsedAccount":top["account"].as_str().unwrap_or("暂无"),"mostUsedShare":top["durationMs"].as_f64().unwrap_or(0.)/total.max(1) as f64,"recent":recent,"generatedAt":b,"launchCount":launches,"totalDurationMs":total,"averageDurationMs":launched_duration/launches.max(1)})
}

fn report(range: &str) -> V {
    let day = Local::now().date_naive();
    let monday = day - Days::new(day.weekday().num_days_from_monday() as u64);
    let m = day.with_day(1).unwrap();
    let time = |d: chrono::NaiveDate| {
        Local
            .from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap())
            .earliest()
            .map_or(0, |x| x.timestamp_millis() as u64)
    };
    let (a, p) = match range {
        "day" => (time(day), time(day - Days::new(1))),
        "week" => (time(monday), time(monday - Days::new(7))),
        "month" => (time(m), time(m - Months::new(1))),
        _ => (0, 0),
    };
    let rows = monitor::sessions();
    let mut v = stats(&rows, a, biz::now());
    v["range"]=json!(range);
    let prev = stats(&rows, p, a);
    for (k, out) in [
        ("totalDurationMs", "durationDeltaMs"),
        ("launchCount", "launchDelta"),
    ] {
        v[out] = json!(v[k].as_i64().unwrap() - prev[k].as_i64().unwrap())
    }
    v
}
pub(super) fn aggregate(range: &str) -> V {
    let mut v = report(range);
    v["recent"].as_array_mut().unwrap().truncate(12);
    v
}
fn csv_text(rows:&[V])->String{
    let dt=|x:&V| x.as_i64().and_then(|n|Local.timestamp_millis_opt(n).single()).map(|t|t.format("%F %T").to_string()).unwrap_or_default();
    let cell=|s:&str| format!("\"{}\"",s.replace('"',"\"\""));
    let mut result=vec!["\u{feff}\"账号 ID\",\"PID\",\"开始时间\",\"结束时间\",\"时长（秒）\",\"状态\"".to_string()];
    for row in rows.iter().rev(){
        let mut name=row["account"].as_str().unwrap_or("").trim().to_owned();
        if name.starts_with(['=','+','-','@']){name.insert(0,'\'');}
        let active=row["active"]==true;
        let end=if active{String::new()}else{dt(&row["endedAt"])};
        let sec=row["durationMs"].as_u64().unwrap_or(0).saturating_add(500)/1000;
        result.push([name,row["pid"].to_string(),dt(&row["startedAt"]),end,sec.to_string(),if active{"运行中"}else{"已结束"}.to_string()].iter().map(|s|cell(s)).collect::<Vec<_>>().join(","));
    }
    result.join("\r\n")
}
pub(super) fn normalize_v4(v:&V,now:u64)->R<Vec<V>>{
    if v["version"].as_u64()!=Some(4){return Err("请选择 V4 产生的 launch-history.json（记录格式 4）。".into())}
    let mut out=Vec::new();
    for row in v["sessions"].as_array().filter(|v|v.len()<=150000).ok_or("记录列表无效或过大")?{
        let pid=row["pid"].as_u64().filter(|p|(1..=u32::MAX as u64).contains(p)).ok_or("记录 PID 无效")?;
        let from=row["startedAt"].as_u64().filter(|t|*t>0&&*t<=now).ok_or("开始时间无效")?;
        let start=row["processStartedAt"].as_u64().filter(|v|*v>0).unwrap_or(from);
        let end=row["endedAt"].as_u64().or(row["lastSeenAt"].as_u64()).filter(|v|*v>=from&&*v<=now).ok_or("结束时间无效")?;
        let mut name=row["account"].as_str().unwrap_or("").trim().to_string();
        if let Some((title,_))=row["title"].as_str().unwrap_or("").split_once(" - "){
            let title=title.trim();
            if (2..=32).contains(&title.chars().count())&&(name.is_empty()||name=="主号"||name.starts_with("实例_")||name==format!("小号")||name.strip_prefix("小号").is_some_and(|n|n.trim().chars().all(|c|c.is_ascii_digit()))||name.starts_with(&format!("{title} "))) {name=title.into();}
        }
        if name.is_empty(){name=format!("实例_{pid}");}
        if name.chars().count()>256{return Err("账号字段过长，未执行导入".into())}
        out.push(json!({"v4id":format!("{pid}:{from}:{start}"),"pid":pid,"account":name,"startedAt":start,"from":from,"endedAt":end,"durationMs":end-from,"active":false,"countsAsLaunch":row["countsAsLaunch"]!=false}));
    }
    Ok(out)
}
pub(super) fn import_file(path:&Path)->R{
    use std::io::Read;
    const MAX:u64=64*1024*1024;
    if !path.is_absolute() || !path.extension().and_then(|v|v.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("json")){return Err("请选择本地历史 JSON 文件".into())}
    let f=fs::File::open(path)?;let m=f.metadata()?;if !m.is_file()||m.len()>MAX{return Err("历史文件过大或类型不正确".into())}
    let mut data=vec![];f.take(MAX+1).read_to_end(&mut data)?;if data.len()as u64>MAX{return Err("历史文件过大".into())}
    let raw:V=serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data))?;
    let rows=normalize_v4(&raw,biz::now())?;Ok(monitor::merge_v4(rows)?)
}
#[test] fn runtime08_import_validates_all_before_merge(){
 let source=json!({"version":4,"sessions":[{"pid":12,"account":"实例_12","title":"Alpha - 明日之后","startedAt":1000,"lastSeenAt":2500,"processStartedAt":500,"active":true,"countsAsLaunch":false}]});
 let rows=normalize_v4(&source,3000).unwrap();assert_eq!(rows[0]["account"],"Alpha");assert_eq!(rows[0]["active"],false);assert_eq!(rows[0]["endedAt"],2500);assert_eq!(rows[0]["countsAsLaunch"],false);
 let mut bad=source.clone();bad["sessions"].as_array_mut().unwrap().push(json!({"pid":0}));assert!(normalize_v4(&bad,3000).is_err());
}
pub(super) fn request(op:&str,range:&str,destination:&V)->R{
    if op=="getHistory"{return Ok(ok(aggregate(range)))}
    if op=="openHistoryFolder"{let dir=biz::folder();fs::create_dir_all(&dir)?;return open(dir.to_str().ok_or("目录无效")?)}
    let path=Path::new(destination.as_str().ok_or("请先选择 CSV 的保存位置")?);
    if !path.is_absolute() || !path.extension().and_then(|s|s.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("csv")){return Err("请选择有效的 CSV 文件路径".into())}
    fs::write(path,csv_text(report(range)["recent"].as_array().ok_or("记录格式无效")?))?;
    Ok(json!({"ok":true,"path":path}))
}
#[test]
fn runtime08_csv_parity_and_safe_cells(){
 let t=stats(&[json!({"account":"=A1","pid":42,"from":1000,"endedAt":9999,"active":true})],2000,5300);
 let rows=t["recent"].as_array().unwrap();
 assert_eq!(rows[0]["startedAt"],1000);assert_eq!(rows[0]["durationMs"],3300);assert!(rows[0]["endedAt"].is_null());
 let csv=csv_text(rows);assert!(csv.starts_with('\u{feff}'));assert!(csv.contains("时长（秒）"));assert!(csv.contains("\"'=A1\",\"42\""));assert!(csv.ends_with("\"\",\"3\",\"运行中\""));
}
#[test]
fn overlap() {
    let v = stats(
        &[
            json!({"account":"a","from":2,"endedAt":6}),
            json!({"account":"b","from":4,"endedAt":10}),
        ],
        3,
        9,
    );
    assert_eq!(v["totalDurationMs"], 6);
    assert_eq!(v["launchCount"], 1);
    assert_eq!(v["mostUsedAccount"], "b")
}

#[test]
fn dot_v4_average_parallel_windows() {
    let v=stats(&[
        json!({"account":"A","from":1000,"endedAt":3000,"countsAsLaunch":true}),
        json!({"account":"B","from":2000,"endedAt":4000,"countsAsLaunch":true})
    ],0,5000);
    assert_eq!(v["totalDurationMs"],3000);
    assert_eq!(v["averageDurationMs"],2000);
}
#[test]
fn dot_v4_active_and_zero_length_launch() {
    let v=stats(&[
        json!({"account":"A","from":1000,"endedAt":1000,"active":true,"countsAsLaunch":true}),
        json!({"account":"B","from":4000,"endedAt":4000,"active":false,"countsAsLaunch":true})
    ],0,5000);
    assert_eq!(v["launchCount"],2);
    assert_eq!(v["totalDurationMs"],4000);
    assert_eq!(v["averageDurationMs"],2000);
}
#[test]
fn dot_v4_resume_no_average_inflation() {
    let v=stats(&[
        json!({"account":"A","from":1000,"endedAt":2000,"countsAsLaunch":true}),
        json!({"account":"A","from":3000,"endedAt":5000,"countsAsLaunch":false})
    ],0,6000);
    assert_eq!(v["launchCount"],1);
    assert_eq!(v["totalDurationMs"],3000);
    assert_eq!(v["averageDurationMs"],1000);
}

