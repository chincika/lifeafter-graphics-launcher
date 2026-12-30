//! Authenticated native-code component profile. No script interpreter, DLL loader,
//! generic exec path, arbitrary command line, release signing key, or installer.
//! This module yields a verified candidate; only the installed supervisor may run it.
use super::*;
pub(crate) const FORMAT:&str="native-v5-pe-1";
pub(crate) const RUNTIME:&str="native-win32-v5-hf12";
pub(crate) const LIMIT:u64=64*1024*1024;
pub(crate) const STAMP:&str=env!("LA5_HF_STAMP");
pub(crate) fn running_build()->u64 {
    let compiled=env!("LA5_HF_BUILD").parse::<u32>().unwrap_or(0) as u64;
    if compiled==0{return 0}
    if let Some((_,signed))=installer::hot12::running_revision(){return if signed==compiled{compiled}else{0}}
    if installer::automatic_supported(){compiled}else{0}
}
pub(crate) fn base_version()->Version {
    let v=Version::parse(VERSION).expect("compiled release version");
    Version::new(v.major,v.minor,v.patch)
}
pub(crate) fn name(id:&str)->Option<&'static str>{match id{
    "native-runtime"=>Some("launcher-runtime.exe"),
    "native-updater"=>Some("launcher-updater.exe"),_=>None
}}
fn slot(i:usize,id:&str)->bool { matches!((i,id),(1,"native-runtime")|(2,"native-updater")) }
fn u16le(b:&[u8],n:usize)->Option<u16>{Some(u16::from_le_bytes(b.get(n..n.checked_add(2)?)?.try_into().ok()?))}
fn u32le(b:&[u8],n:usize)->Option<u32>{Some(u32::from_le_bytes(b.get(n..n.checked_add(4)?)?.try_into().ok()?))}
pub(super) fn pe64(b:&[u8])->bool {
    if !(1024..=LIMIT as usize).contains(&b.len()) || b.get(..2)!=Some(b"MZ") {return false;}
    let Some(pe)=u32le(b,60).map(|n|n as usize).filter(|p|*p>=64&&*p<=(b.len()-24)) else{return false};
    if b.get(pe..pe+4)!=Some(b"PE\0\0") || u16le(b,pe+4)!=Some(0x8664) {return false}
    let Some(n)=u16le(b,pe+6).filter(|n|(1..=96).contains(n)) else{return false};
    let Some(h)=u16le(b,pe+20).filter(|n|*n>=112) else{return false};
    let Some(flags)=u16le(b,pe+22) else{return false};
    let opt=pe+24; let seg=opt+h as usize;
    flags&2!=0 && flags&0x2000==0 && u16le(b,opt)==Some(0x20b)
        && matches!(u16le(b,opt+68),Some(2|3))
        && u32le(b,opt+16).is_some_and(|x|x>0)
        && seg+n as usize*40<=b.len()
}
fn expected_stamp(id:&str,version:&str,sb:u64)->String{
    format!("LA5-HF12|org.lifeafter.graphicslauncher|win64-1|{}|{version}|{sb}|END12",if id=="native-runtime"{"runtime"}else{"updater"})
}
pub(super) fn check_image(c:&V,b:&[u8])->R<()> {
    let id=c["id"].as_str().ok_or("缺少组件名")?;
    let v=c["baseVersion"].as_str().ok_or("缺少基础版本")?;
    let s=c["securityBuild"].as_u64().ok_or("缺少安全构建号")?;
    if !pe64(b){return Err("仅接受 Windows x64 原生应用映像".into())}
    let marker=expected_stamp(id,v,s);
    if !b.windows(marker.len()).any(|w|w==marker.as_bytes()) {
        return Err("签名清单与应用内嵌的产品、角色、版本或安全构建不一致".into());
    }
    Ok(())
}
pub(super) fn metadata(i:usize,c:&V)->R<()>{
    let id=c["id"].as_str().ok_or("组件缺少标识")?;
    let b=base_version().to_string();
    let fields=["id","format","runtime","revision","action","minVersion","maxVersion","files","abi","baseVersion","securityBuild"];
    if !c.as_object().is_some_and(|o|o.len()==fields.len()+usize::from(o.contains_key("minimumFallbackRevision"))&&fields.iter().all(|k|o.contains_key(*k)))
        || c.get("minimumFallbackRevision").is_some_and(|x|x.as_u64().zip(c["revision"].as_u64()).is_none_or(|(v,r)|v>r))
        || !slot(i,id) || c["runtime"]!=RUNTIME || c["format"]!=FORMAT
        || c["abi"]!="win64-1" || c["baseVersion"]!=b || c["minVersion"]!=b || c["maxVersion"]!=b
        || c["revision"].as_u64().is_none_or(|x|x==0||x>i32::MAX as u64)
        || c["securityBuild"].as_u64().is_none_or(|x|x>i32::MAX as u64||(id=="native-updater" && x!=0))
        || !matches!(c["action"].as_str(),Some("apply"|"disable")) {
        return Err("原生组件的通道、产品版本、ABI、修订或操作不匹配".into());
    }
    if c["action"]=="disable" {return if c["files"].as_array().is_some_and(|a|a.is_empty()){Ok(())}else{Err("签名撤回指令不得包含文件".into())};}
    let files=c["files"].as_array().filter(|a|a.len()==1).ok_or("原生组件只允许一个固定入口")?;
    let f=&files[0];
    if !f.as_object().is_some_and(|o|o.len()==4&&["name","size","sha256","url"].iter().all(|k|o.contains_key(*k)))
        || f["name"].as_str()!=name(id) || !f["size"].as_u64().is_some_and(|n|(1024..=LIMIT).contains(&n))
        || !f["sha256"].as_str().is_some_and(|s|s.len()==64&&s.bytes().all(|c|c.is_ascii_hexdigit())) {
        return Err("原生组件文件名、长度或摘要不符合协议".into());
    }
    let slug=f["url"].as_str().and_then(|s|s.strip_prefix(&format!("{GH}/launcher-components/"))).ok_or("原生组件来源不可信")?;
    if slug.is_empty()||slug.len()>128||!slug.as_bytes()[0].is_ascii_alphanumeric()||!slug.bytes().all(|b|b.is_ascii_alphanumeric()||b"._-".contains(&b)){
        return Err("原生组件文件地址无效".into())
    }
    Ok(())
}

#[derive(Clone,Debug)]
pub(crate) struct NativePayload12 {pub(crate) path:PathBuf,pub(crate) sha256:String,pub(crate) size:u64,pub(crate) revision:u64,pub(crate) security_build:u64,pub(crate) proof:V}
