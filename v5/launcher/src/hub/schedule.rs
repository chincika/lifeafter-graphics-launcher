use super::*;
use windows_sys::Win32::{
    Foundation::*,
    System::{Registry::*, SystemInformation::GetSystemCpuSetInformation, Threading::*},
};
const PRESETS: [&str; 9] = [
    "超极致画质",
    "2K 120",
    "1080p 120",
    "1080p 60",
    "900p 120",
    "900p 60",
    "720p 60",
    "540p 60",
    "540p 25",
];
const PRIORITIES: [(&str, &str, u32); 5] = [
    ("idle", "低", IDLE_PRIORITY_CLASS),
    ("belowNormal", "低于正常", BELOW_NORMAL_PRIORITY_CLASS),
    ("normal", "正常", NORMAL_PRIORITY_CLASS),
    ("aboveNormal", "高于正常", ABOVE_NORMAL_PRIORITY_CLASS),
    ("high", "高", HIGH_PRIORITY_CLASS),
];
const MODES: [(&str, &str); 5] = [
    ("all", "全部核心"),
    ("system", "系统管理"),
    ("performance", "性能核心"),
    ("efficiency", "能效核心"),
    ("custom", "自定义"),
];
static ACTIVE: Mutex<Vec<(u32, u64, V)>> = Mutex::new(vec![]);
pub(super) fn topology() -> &'static V {
    static TOPO: OnceLock<V> = OnceLock::new();
    TOPO.get_or_init(||unsafe{
 let mut model=[0u16;256];let mut len=512;
 RegGetValueW(HKEY_LOCAL_MACHINE,windows_sys::core::w!("HARDWARE\\DESCRIPTION\\System\\CentralProcessor\\0"),windows_sys::core::w!("ProcessorNameString"),RRF_RT_REG_SZ,std::ptr::null_mut(),model.as_mut_ptr().cast(),&mut len);
 let mut n=0;GetSystemCpuSetInformation(std::ptr::null_mut(),0,&mut n,std::ptr::null_mut(),0);
 let mut buf=vec![0u64;n.div_ceil(8) as usize];
 if n==0||GetSystemCpuSetInformation(buf.as_mut_ptr().cast(),n,&mut n,std::ptr::null_mut(),0)==0{return json!({"ok":false,"error":"系统未提供 CPU Sets","cpuSets":[]})}
 let b=std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(),n as usize);
 let mut pos=0;let mut rows=vec![];let mut cores=std::collections::HashSet::new();let mut max=0;let mut min=255;
 while pos+20<=b.len(){
 let row=&b[pos..];let size=u32::from_le_bytes(row[..4].try_into().unwrap()) as usize;
 if size<20||size>row.len(){break}
 if row[4..8]==[0,0,0,0]{
 let g=u16::from_le_bytes([row[12],row[13]]);let ec=row[18];cores.insert((g,row[15]));max=max.max(ec);min=min.min(ec);
 rows.push(json!({"id":u32::from_le_bytes(row[8..12].try_into().unwrap()),"group":g,"logicalProcessorIndex":row[14],"coreIndex":row[15],"efficiencyClass":ec}));
 }
 pos+=size;
 }
 for i in &mut rows{i["coreType"]=json!(if max==min{"uniform"}else if i["efficiencyClass"]==max{"performance"}else{"efficiency"})}
 json!({"ok":!rows.is_empty(),"model":String::from_utf16_lossy(&model).trim_end_matches('\0').trim(),"heterogeneous":max!=min,"physicalCoreCount":cores.len(),"logicalProcessorCount":rows.len(),"cpuSets":rows})
 })
}
pub(super) fn recommended(p:&str)->V {
    let (pri,mode)=if p=="540p 25"{("idle","efficiency")}else if p.ends_with("120")||p=="超极致画质"{("high","all")}else{("normal","system")};
    json!({"priority":pri,"cpuMode":mode,"cpuSetIds":[],"excludeCpu0":false})
}
pub(super) fn policies() -> V {
    let mut out = prefs()["policies"].clone();
    if !out.is_object() {
        out = json!({})
    }
    for p in PRESETS {
        if !out[p].is_object() {
            out[p]=recommended(p);
        }
    }
    out
}
fn resolve(p: &V) -> R<(u32, Vec<u32>, V)> {
    let (_, label, flag) = PRIORITIES
        .iter()
        .find(|x| p["priority"] == x.0)
        .ok_or("无效优先级")?;
    let (mode, desc) = MODES
        .iter()
        .find(|x| p["cpuMode"] == x.0)
        .ok_or("无效核心模式")?;
    let ids = p["cpuSetIds"].as_array().ok_or("无效 CPU 列表")?;
    let mut chosen = vec![];
    for i in topology()["cpuSets"].as_array().ok_or("无 CPU 拓扑")? {
        if p["excludeCpu0"] == true
            && matches!(*mode, "all" | "custom")
            && i["group"] == 0
            && i["logicalProcessorIndex"] == 0
        {
            continue;
        }
        if *mode == "all" || i["coreType"] == *mode || *mode == "custom" && ids.contains(&i["id"]) {
            chosen.push(i["id"].as_u64().unwrap() as u32)
        }
    }
    if *mode == "custom" && chosen.is_empty() {
        return Err("自定义核心至少要选中一个可用 CPU".into());
    }
    let mut info = p.clone();
    if chosen.is_empty(){info["cpuMode"]=json!("system");info["excludeCpu0"]=json!(false);}
    info["priorityLabel"] = json!(label);
    info["cpuModeLabel"] = json!(if chosen.is_empty() {
        "系统管理"
    } else {
        *desc
    });
    Ok((*flag, chosen, info))
}
pub(super) fn save(x: &V, p: &V) -> R {
    let preset = x
        .as_str()
        .filter(|n| PRESETS.contains(n))
        .ok_or("无效预设")?;
    let (_, _, mut policy) = resolve(p)?;
    policy["cpuMode"]=p["cpuMode"].clone();policy["excludeCpu0"]=p["excludeCpu0"].clone();
    let mut all = policies();
    all[preset] = policy.clone();
    put("policies", all)?;
    Ok(json!({"ok":true,"preset":preset,"policy":policy}))
}
#[cfg(test)]
pub(super) fn apply(preset:&str,pid:u32)->R<()>{apply_checked(preset,pid,None)}
pub(super) fn apply_checked(preset:&str,pid:u32, expected:Option<(u64,&std::path::Path)>)->R<()>{
    let (flag, ids, mut info) = resolve(&policies()[preset])?;
    unsafe {
        let h = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SET_INFORMATION,
            0,
            pid,
        );
        if h.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut created = FILETIME::default();
        let mut a = created;
        let mut b = a;
        let mut c = b;
        let timed = GetProcessTimes(h, &mut created, &mut a, &mut b, &mut c) != 0;
        let start = (((created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64)
            / 10000)
            .saturating_sub(11644473600000);
        let mut n = 0;
        let mut actual = vec![0u32; ids.len().max(1)];
        let valid = timed
            && expected.map_or_else(||biz::now().saturating_sub(start)<15000,|(raw,path)|crate::monitor::verify_handoff_target(h,raw,path))
            && SetPriorityClass(h, flag) != 0
            && GetPriorityClass(h) == flag
            && SetProcessDefaultCpuSets(
                h,
                if ids.is_empty() {
                    std::ptr::null()
                } else {
                    ids.as_ptr()
                },
                ids.len() as u32,
            ) != 0
            && GetProcessDefaultCpuSets(h, actual.as_mut_ptr(), actual.len() as u32, &mut n) != 0
            && n as usize == ids.len()
            && ids.iter().all(|v| actual[..n as usize].contains(v));
        CloseHandle(h);
        info["ok"] = json!(valid);
        info["preset"] = json!(preset);
        info["cpuSetIds"] = json!(ids);
        if !valid {
            info["error"] = json!("Windows 调度回读不一致")
        }
        ACTIVE.lock().unwrap().push((pid, start, info));
        if !valid {
            return Err("Windows 调度回读不一致".into());
        }
    }
    Ok(())
}
pub fn decorate(items: &mut [V]) {
    let mut map = ACTIVE.lock().unwrap();
    map.retain(|(pid, start, v)| {
        if let Some(i) = items
            .iter_mut()
            .find(|i| i["pid"] == *pid && i["startedAt"] == *start)
        {
            i["scheduling"] = v.clone();
            true
        } else {
            biz::now().saturating_sub(*start) < 15000
        }
    })
}
#[test]
fn process_policy() -> R<()> {
    let dir = Path::new(crate::ROOT).join("policy/Documents/configs");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("pcconfig"), b"{}")?;
    let mut child = std::process::Command::new(Path::new(crate::ROOT).join("stub.exe"))
        .current_dir(Path::new(crate::ROOT).join("policy"))
        .spawn()?;
    let r = apply("2K 120", child.id()).and_then(|_| apply("900p 60", child.id()));
    assert!(child.wait()?.success());
    r?;
    println!(
        "topology: {} threads, {} physical",
        topology()["logicalProcessorCount"],
        topology()["physicalCoreCount"]
    );
    Ok(())
}

#[test] fn runtime08_recommended_policy(){assert_eq!(recommended("540p 25")["priority"],"idle");assert_eq!(recommended("2K 120")["cpuMode"],"all");assert_eq!(recommended("900p 60")["cpuMode"],"system");}
