//! V5 renderer assets. No filesystem paths, command handlers or native code are supplied by a feed.
use super::*;
use std::ffi::c_void;
use windows_core::{Interface, IUnknown};
pub const NAMES: [&str;9]=["cover.png","lifeafter-logo.png","app-icon.png","installed-background.png","support-coffee.png","app.ico","remote-index.html","remote-app.js","remote-styles.css"];
pub fn limit(n:&str)->u64 { match n {
    "installed-background.png"|"cover.png"=>8*1024*1024, "app-icon.png"|"support-coffee.png"|"lifeafter-logo.png"=>2*1024*1024,
    "app.ico"=>1024*1024, "remote-index.html"|"remote-app.js"|"remote-styles.css"=>512*1024, _=>0
} }
pub fn png(n:&str)->bool { matches!(n,"cover.png"|"lifeafter-logo.png"|"installed-background.png"|"app-icon.png"|"support-coffee.png") }
fn png_dimensions(b:&[u8])->R<(u32,u32)> {
    if b.len()<33 || &b[..16]!=b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" {return Err("无效 PNG 头".into());}
    let w=u32::from_be_bytes(b[16..20].try_into()?); let h=u32::from_be_bytes(b[20..24].try_into()?);
    if !(1..=4096).contains(&w)||!(1..=4096).contains(&h)||u64::from(w)*u64::from(h)>8_000_000 {return Err("PNG 尺寸超限".into())} Ok((w,h))
}
fn u16le(b:&[u8])->usize{u16::from_le_bytes([b[0],b[1]]) as usize}
fn u32le(b:&[u8])->usize{u32::from_le_bytes([b[0],b[1],b[2],b[3]]) as usize}
fn frames(b:&[u8])->R<Vec<(usize,usize,&[u8])>>{
    if b.len()<6 || b[..4]!=[0,0,1,0] {return Err("无效 ICO 头".into())}
    let cnt=u16le(&b[4..]); if !(1..=64).contains(&cnt)||b.len()<6+cnt*16{return Err("无效 ICO 目录".into())}
    let mut out=vec![];
    for e in b[6..6+cnt*16].chunks_exact(16){
        let dim=|v|if v==0{256}else{usize::from(v)}; let w=dim(e[0]);let h=dim(e[1]);
        let len=u32le(&e[8..]);let off=u32le(&e[12..]); let end=off.checked_add(len).ok_or("ICO 长度溢出")?;
        if off<6+cnt*16||end>b.len()||len<16{return Err("ICO 边界超限".into())}
        let p=&b[off..end];
        if p.starts_with(b"\x89PNG") {if png_dimensions(p)?!=(w as u32,h as u32){return Err("ICO PNG 尺寸不符".into())}}
        else {
            if len<40||u32le(p)!=40||u32le(&p[4..])!=w||u32le(&p[8..])!=h*2||u16le(&p[12..])!=1||u32le(&p[16..])!=0{return Err("不支持的 ICO 位图".into())}
            let bp=u16le(&p[14..]); if !matches!(bp,1|4|8|16|24|32){return Err("ICO 色深不支持".into())}
            let used=u32le(&p[32..]);let max=if bp<=8 {1usize<<bp}else{0}; if used>max{return Err("ICO 色表超限".into())}
            let colors=if used==0{max}else{used}; let min=40+4*colors+(w*bp).div_ceil(32)*4*h;
            if len<min{return Err("ICO 位图不完整".into())}
        }
        out.push((w,h,p));
    }
    Ok(out)
}
pub fn icon(b:&[u8])->R<HICON>{
    if b.len() as u64>limit("app.ico"){return Err("图标过大".into())}
    let entries=frames(b)?; let (_,_,p)=entries.into_iter().min_by_key(|(w,h,_)|w.abs_diff(32)+h.abs_diff(32)).ok_or("ICO 缺少图像")?;
    let ico=unsafe{CreateIconFromResourceEx(p.as_ptr(),p.len() as u32,1,0x0003_0000,32,32,0)};
    if ico.is_null(){Err("Windows 无法解码图标".into())}else{Ok(ico)}
}
pub fn validate(n:&str,b:&[u8])->R<()> {
    if b.is_empty() || b.len() as u64>limit(n) {return Err("界面资源大小或文件名无效".into())}
    if png(n){png_dimensions(b)?;}else if n=="app.ico"{unsafe{DestroyIcon(icon(b)?);}}else {
        let text=std::str::from_utf8(b)?; if text.trim().is_empty()||text.contains('\0'){return Err("网页资源必须是有效 UTF-8 文本".into())}
    }
    Ok(())
}
// Hold the memory stream until AFTER GDI+ disposes the image. Never reopen a verified path.
pub unsafe fn decode_image(b:&[u8])->Option<(*mut GpImage,IUnknown)>{
    let n=u32::try_from(b.len()).ok()?;let raw=windows_sys::Win32::UI::Shell::SHCreateMemStream(b.as_ptr(),n);
    if raw.is_null(){return None}
    let stream=IUnknown::from_raw(raw as *mut c_void);let mut i=null_mut();
    if GdipLoadImageFromStream(Interface::as_raw(&stream),&mut i)!=0||i.is_null(){if !i.is_null(){GdipDisposeImage(i);}return None}
    Some((i,stream))
}
pub unsafe fn window_icon()->HICON{
    if let Some(i)=crate::hub::online::hotfix_frontend_bytes("app.ico").and_then(|b|icon(&b).ok()){return i}
    LoadImageW(null_mut(),wide(&asset("app.ico")).as_ptr(),IMAGE_ICON,32,32,LR_LOADFROMFILE).cast()
}
pub fn web(path:&str,read:impl FnOnce(&str)->Option<Vec<u8>>)->Option<(&'static str,String)>{
    let (name,mime,builtin)=match path{
        "/" => ("remote-index.html","text/html; charset=utf-8",include_str!("../renderer/remote/index.html")),
        "/app.js" => ("remote-app.js","application/javascript; charset=utf-8",include_str!("../renderer/remote/app.js")),
        "/styles.css" => ("remote-styles.css","text/css; charset=utf-8",include_str!("../renderer/remote/styles.css")),
        _=>return None
    };
    Some((mime,read(name).and_then(|b|String::from_utf8(b).ok()).unwrap_or_else(||builtin.to_owned())))
}

