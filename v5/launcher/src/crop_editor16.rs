use super::*;
pub const STAGE: Box4=(317,292,860,411);
pub fn layout_for(a:&V,zoom:usize,sx:f64,sy:f64)->Option<crop_view::Layout>{
    if a["workPreview16"]!=true{return None}
    let dims=&a["inputSize"];
    let kind=a["kind"].as_str()?;
    let mode=a["mode"].as_str().unwrap_or(if kind=="camp"{"fit"}else{"fill"});
    crop_view::layout(STAGE,sx,sy,kind,mode,(dims[0].as_u64()?.try_into().ok()?,dims[1].as_u64()?.try_into().ok()?),
        zoom,(a["panX"].as_f64().unwrap_or(0.5),a["panY"].as_f64().unwrap_or(0.5)))
}
// The same signed room drives painting, pointer motion and keyboard nudges. An
// axis with no room to pan does not oscillate or force a needless repaint.
pub fn pan(a:&mut V,z:usize,sx:f64,sy:f64,dx:f64,dy:f64)->bool{
    let Some(g)=layout_for(a,z,sx,sy) else{return false};
    let (x,y)=g.drag_delta(dx,dy);let mut changed=false;
    for (key,d) in [("panX",x),("panY",y)]{
        let old=a[key].as_f64().unwrap_or(0.5);
        let v=(old+d).clamp(0.,1.);
        if (old-v).abs()>1e-12{a[key]=json!(v);changed=true}
    }
    changed
}
pub fn transient_rect(w:i32,h:i32)->RECT{
    let (x,y,a,b)=STAGE;
    RECT{left:(x as i64*w as i64/1600) as i32-2,
         top:(y as i64*h as i64/1025) as i32-2,
         right:(((x+a) as i64*w as i64+1599)/1600) as i32+2,
         bottom:(((y+b) as i64*h as i64+1024)/1025) as i32+2}
}
thread_local!{static MEDIA_DIR:std::cell::OnceCell<PathBuf>=std::cell::OnceCell::new();}
pub fn paint(c:&mut Canvas,a:&V,zoom:usize){
    let (sx,sy)=c.editor_scale();
    c.rect(STAGE,0,0xff222b36,0);
    let Some(g)=layout_for(a,zoom,sx,sy) else{ c.center("请重新选择原图以显示完整构图",STAGE,18,0xffe6edf4,false);return };
    let Some(id)=a["id"].as_str().filter(|id|!id.is_empty()&&id.len()<=160&&id.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'-'||b==b'_'))else{return};
    let frame=g.frame.box4();
    let ok=MEDIA_DIR.with(|cell|{
        let media=cell.get_or_init(||business::folder().join("media"));
        let back=media.join(format!("{id}-back16.jpg"));
        let work=media.join(format!("{id}-work16.png"));
        let rev=a["stamp"].as_str().unwrap_or(id);
        c.cached_media16(1,&back,rev,frame,frame) &&
        c.cached_media16(0,&work,rev,g.front.box4(),g.fg_clip.box4())
    });
    if !ok{c.rect(STAGE,0,0xff222b36,0);c.center("构图预览未能读取，请重新选择图片",STAGE,18,0xffe6edf4,false);return}
    if a["kind"]=="avatar"{
        for mask in g.mask{let b=mask.box4();if b.2>0&&b.3>0{c.rect(b,0,0x750b1119,0)}}
        c.rect(frame,0,0,0xffedf3f9);
    }else if a["kind"]=="camp"&&a["mode"]!="wide"{
        let (x,y,w,h)=g.region.box4();
        for off in (0..h).step_by(11){c.rect((x+w-1,y+off,2,6.min(h-off)),0,0xffeeeeee,0)}
    }
}
#[cfg(test)]
mod tests{
 use super::*;
 #[test] fn repeated_pointer_delta_and_edge_do_not_repaint(){let mut a=json!({"id":"a","kind":"camp","mode":"fit","workPreview16":true,"inputSize":[400,800]});
 assert!(!pan(&mut a,100,1.,1.,0.,0.));assert!(pan(&mut a,100,1.,1.,1000.,0.));assert_eq!(a["panX"],1.0);assert!(!pan(&mut a,100,1.,1.,12.,0.));}
}