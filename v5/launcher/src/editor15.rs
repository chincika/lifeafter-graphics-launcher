//! Invoked only as a standalone child. No launcher startup or background services.
use super::*;
use std::{process::{Command,Child,Stdio},os::windows::process::CommandExt,path::Path,sync::mpsc::{self,Receiver},time::{Duration,Instant}};
use uuid::Uuid;
use video15::clock;
const LIMIT:u64=512*1024*1024;
fn dest(id:Uuid)->PathBuf{runtime_dir().join(format!("cut-{id}.mp4"))}
pub fn launch(path:PathBuf,dark:bool,root:&str)->R<Option<PathBuf>>{
    let id=Uuid::new_v4();
    let status=Command::new(logical_exe()?).arg("--clip15").arg(id.to_string()).arg(if dark{"dark"}else{"light"}).arg(path).arg(root).status()?;
    match status.code(){
        Some(0)=>Ok(None),
        Some(15) if dest(id).is_file()=>Ok(Some(dest(id))),
        _=>Err("剪辑器未能完成，保留之前的素材。".into())
    }
}
fn decoder(p:&Path,start:f64)->R<Command>{
    let codec=if cfg!(test){PathBuf::from(ROOT).join("ffmpeg.exe")}else{logical_exe()?.with_file_name("media-tools").join("ffmpeg.exe")};
    let mut c=Command::new(codec);
    c.creation_flags(0x08000000).stdin(Stdio::null()).args(["-nostdin","-hide_banner","-n","-protocol_whitelist","file,pipe","-f","mov","-ss",&start.to_string(),"-i"]).arg(p).args(["-map","0:V:0","-map_metadata","-1","-map_chapters","-1","-sn","-dn"]);
    Ok(c)
}
#[derive(Clone)]
struct Cut{
    file:PathBuf,total:f64,start:f64,end:f64,pos:f64,w:f64,h:f64,turn:u8,mirror:bool,
    ratio:u8,zoom:f64,free_h:f64,x:f64,y:f64,fit:bool,audio:bool,has_audio:bool,
    size:u64,modified:std::time::SystemTime,
}
fn probe(file:PathBuf)->R<Cut>{
    let meta=file.symlink_metadata()?;
    if !file.is_absolute()|| !meta.is_file() || meta.len()>LIMIT || !file.extension().is_some_and(|e|matches!(e.to_string_lossy().to_ascii_lowercase().as_str(),"mp4"|"mov"|"m4v")){return Err("请选择不超过 512 MB 的本地 MP4、MOV 或 M4V。".into())}
    let o=decoder(&file,0.)?.args(["-an","-frames:v","1","-vf","showinfo","-f","null","-"]).output()?;
    if !o.status.success(){return Err("视频解码失败".into())}
    let msg=String::from_utf8_lossy(&o.stderr);
    let time=regex::Regex::new(r"Duration: (\d+):(\d+):([\d.]+)")?.captures(&msg).ok_or("无法读取时长")?;
    let d=time[1].parse::<f64>()?*3600.+time[2].parse::<f64>()?*60.+time[3].parse::<f64>()?;
    let wh=regex::Regex::new(r"\bs:(\d+)x(\d+)")?.captures(&msg).ok_or("无法识别视频宽高")?;
    let (w,h)=(wh[1].parse::<f64>()?,wh[2].parse::<f64>()?);
    if !(0.1..=86400.).contains(&d)||w<16.||h<16.{return Err("视频时长或画面尺寸不适用".into())}
    let audio=msg.contains("Audio:");
    Ok(Cut{file,total:d,start:0.,end:d.min(300.),pos:0.,w,h,turn:0,mirror:false,ratio:1,zoom:1.,free_h:1.,x:0.5,y:0.5,fit:false,audio,has_audio:audio,size:meta.len(),modified:meta.modified()?})
}
impl Cut{
    fn reset(&mut self){self.zoom=1.;self.free_h=1.;self.x=0.5;self.y=0.5;}
    fn dims(&self)->(f64,f64){if self.turn%2==0{(self.w,self.h)}else{(self.h,self.w)}}
    fn transform(&self)->String{
        let mut f=["","transpose=clock,","hflip,vflip,","transpose=cclock,"][self.turn as usize].to_owned();
        if self.mirror{f.push_str("hflip,")}f
    }
    fn crop(&self)->Box4{
        let (w,h)=self.dims();
        let (a,b)=if self.fit{(w,h)}else{
            let (mw,mh)=if self.ratio==1{(w.min(h*16./9.),h.min(w*9./16.))}else{(w,h)};
            (mw/self.zoom,mh/if self.ratio==2{self.free_h}else{self.zoom})
        };
        let even=|n:f64|(n as i32/2)*2;
        let (cw,ch)=(even(a).max(2),even(b).max(2));
        (even((w-cw as f64)*self.x),even((h-ch as f64)*self.y),cw,ch)
    }
    fn filter(&self)->String{
        let (x,y,w,h)=self.crop();
        format!("{}crop={w}:{h}:{x}:{y},",self.transform())
    }
    fn export(&self,out:&Path)->R<Child>{
        let m=self.file.metadata()?;
        if self.size!=m.len()||self.modified!=m.modified()?{return Err("源视频发生变化，请重新选择".into())}
        if self.start<0.||self.end>self.total+0.001||self.end-self.start<0.0999||self.end-self.start>300.001{return Err("选段应为 0.1 至 300 秒".into())}
        let mut c=decoder(&self.file,self.start)?;
        if self.audio{c.args(["-map","0:a:0?","-c:a","aac"]);}else{c.arg("-an");}
        Ok(c.args(["-t",&(self.end-self.start).to_string(),"-vf",&format!("{}scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2,setsar=1",self.filter()),"-c:v","libx264","-preset","veryfast","-pix_fmt","yuv420p","-movflags","+faststart","-fs","536870912"]).arg(out).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?)
    }
    fn view(&self)->Box4{
        let (w,h)=self.dims();let scale=(960./w).min(540./h);
        let (x,y,cw,ch)=self.crop();
        (548-(w*scale/2.) as i32+(x as f64*scale) as i32,366-(h*scale/2.) as i32+(y as f64*scale) as i32,(cw as f64*scale)as i32,(ch as f64*scale)as i32)
    }
}
fn thumbs(c:Cut)->Receiver<(usize,Vec<u8>)>{
    let (tx,rx)=mpsc::channel();
    std::thread::spawn(move||{
        for i in 0..15{
            let Ok(mut cmd)=decoder(&c.file,c.total*(i as f64+0.25)/15.) else{break};
            let Ok(o)=cmd.args(["-an","-frames:v","1","-vf","scale=112:80:force_original_aspect_ratio=increase,crop=112:80","-pix_fmt","bgra","-f","rawvideo","pipe:1"]).output() else{break};
            if tx.send((i,o.stdout)).is_err(){break}
        }
    });rx
}
struct Editor{
    cut:Cut,dark:bool,id:Uuid,game:PathBuf,player:Option<playback14::Preview>,playing:bool,looped:bool,
    rx:Receiver<(usize,Vec<u8>)>,tiles:Vec<Vec<u8>>,drag:u8,anchor:(i32,i32,f64,f64),pending:Option<Instant>,
    notice:String,task:Option<(Child,PathBuf,Option<PathBuf>)>,returned:bool,preview:bool,modal:bool,
}
const VIEW:Box4=(68,96,960,540);
fn inside((x,y,w,h):Box4,a:i32,b:i32)->bool{a>=x&&a<x+w&&b>=y&&b<y+h}
fn px(c:&Cut,t:f64)->i32{48+(1504.*t/c.total).round() as i32}
fn controls(e:&Editor)->Vec<(u8,Box4,&'static str,bool)>{
    let c=&e.cut;
    let mut v=vec![
        (1,(1308,10,132,44),"更换视频",false),(2,(1450,10,109,44),if e.dark{"浅色"}else{"深色"},false),
        (3,(1450,105,80,36),"重置",false),
        (7,(1150,306,184,44),"裁剪填满",!c.fit),(8,(1347,306,184,44),"完整显示",c.fit),
        (9,(1150,449,184,44),"旋转 90°",false),(10,(1347,449,184,44),"水平镜像",c.mirror),
        (11,(1465,552,68,40),if c.audio{"开启"}else{"关闭"},c.audio),
        (12,(414,649,64,44),"− 0.1",false),(13,(491,649,112,44),if e.playing{"暂停"}else{"播放"},e.playing),(14,(616,649,64,44),"+ 0.1",false),
        (15,(753,649,130,44),"循环选段",e.looped),(16,(895,649,138,44),if e.preview{"返回裁剪"}else{"预览成片"},e.preview),
        (17,(172,712,408,40),"",false),
        (18,(1086,952,110,46),"取消",false),(19,(1210,952,146,46),"另存为…",false),(20,(1370,952,182,46),"用作主页视频",true)];
    for (i,t) in ["原始","16 : 9","自由"].iter().enumerate(){v.push((4+i as u8,(1150+i as i32*131,200,119,44),*t,c.ratio==i as u8))}
    v
}

impl Editor{
fn paint(&self,g:&mut Canvas){
    let c=&self.cut;
    let (ink,sub,accent,body,card,button,border)=if self.dark{
        (0xf5f9ff,0xc0d1e1,0x80d6ff,0xff172b40,0xff233b52,0xff314a62,0xff496078)
    }else{(0x12263a,0x425d74,0x0065a2,0xffe6eff7,0xfff8fbff,0xffedf4fc,0xffbfcede)};
    g.rect((0,0,1600,1025),0,body,0);
    g.rect((0,0,1600,66),0,card,0);
    g.icon(0xe8c6,43,32,24,accent);
    g.text("视频剪辑",74,32,21,ink,true);
    g.text(&backend::trim(&c.file.file_name().unwrap().to_string_lossy(),32),213,32,17,sub,false);
    g.text(&format!("{} × {}    ·    {}",c.w,c.h,clock(c.total)),835,32,16,sub,false);
    g.rect((40,86,1016,560),15,0xff0b1623,0);
    if let Some(p)=&self.player{g.video_frame(&p.frame,VIEW)}
    if !self.preview{
        let (x,y,w,h)=c.view();
        for b in [(68,96,960,y-96),(68,y,x-68,h),(x+w,y,1028-x-w,h),(68,y+h,960,636-y-h)]{if b.2>0&&b.3>0{g.rect(b,0,0x99030c15,0)}}
        g.rect((x,y,w,h),0,0,0xffffffff);
        for i in 1..3{g.rect((x+i*w/3,y,1,h),0,0x77ffffff,0);g.rect((x,y+i*h/3,w,1),0,0x77ffffff,0)}
        for a in [x,x+w-20]{for b in [y,y+h-4]{g.rect((a,b,20,4),0,0xffffffff,0)}}
        for a in [x,x+w-4]{for b in [y,y+h-20]{g.rect((a,b,4,20),0,0xffffffff,0)}}
        if c.ratio==2{g.rect((x+w-8,y+h-8,16,16),5,0xff74cbff,0xffffffff)}
    }
    g.rect((1124,86,431,609),20,card,border);
    g.text("画面裁剪",1150,124,22,ink,true);
    for (y,t) in [(176,"裁剪比例"),(282,"画面适配"),(382,"缩放"),(571,"保留原声"),(612,"输出尺寸"),(654,"视频格式")]{g.text(t,1150,y,17,sub,false)}
    g.text("导出设置",1150,532,21,ink,true);
    g.text("1280 × 720",1416,612,17,ink,false);
    g.text("MP4 · H.264",1416,654,17,ink,false);
    g.rect((1150,411,283,5),2,border,0);
    let z=((c.zoom-1.)/3.*283.)as i32;
    if z>0{g.rect((1150,411,z,5),2,0xff000000|accent,0)}
    g.rect((1141+z,404,19,19),9,0xff000000|accent,card);
    g.text(&format!("{:.0}%",c.zoom*100.),1463,414,17,ink,true);
    g.text(&format!("{}    /    {}",clock(c.pos),clock(c.total)),56,670,18,ink,false);
    g.text("截取片段",48,731,21,ink,true);
    for (id,b,label,selected) in controls(self){
        let text=if id==17{format!("开始   {}       结束   {}    ✎",clock(c.start),clock(c.end))}else{label.to_owned()};
        let (bg,fg)=if id==20{(if self.dark{0xff78d3ff}else{0xff0078d4},if self.dark{0x10263a}else{0xffffff})}else if selected{(if self.dark{0xff274e6c}else{0xffd9eeff},accent)}else{(button,ink)};
        g.rect(b,10,bg,if selected{0xff000000|accent}else{border});
        g.center(&text,b,17,fg,selected);
    }
    g.text(&format!("已选 {:.1} 秒",(c.end-c.start)),1410,731,18,accent,true);
    for i in 0..=10{g.center(&clock(c.total*i as f64/10.),(9+i*150,769,83,26),14,sub,false)}
    for i in 0..=40{g.rect((48+i*1504/40,if i%4==0{795}else{800},1,if i%4==0{11}else{6}),0,border,0)}
    g.rect((48,814,1504,85),8,card,0);
    for (i,t) in self.tiles.iter().enumerate(){
        let x=i as i32*1504/15;
        g.bgra(t,112,80,(48+x,814,(i as i32+1)*1504/15-x,85));
    }
    let (a,b,head)=(px(c,c.start),px(c,c.end),px(c,c.pos));
    if a>48{g.rect((48,814,a-48,85),0,0xac071524,0)}
    if b<1552{g.rect((b,814,1552-b,85),0,0xac071524,0)}
    for y in [814,895]{g.rect((a,y,(b-a).max(1),4),0,0xff6ccaff,0)}
    for x in [a,b]{g.rect((x-10,814,20,85),5,0xff6ccaff,0);g.center("Ⅱ",(x-10,814,20,85),15,0x13354a,true)}
    g.rect((head-1,805,3,105),1,0xffffffff,0xff446580);
    g.rect((head-6,804,13,12),3,0xffffffff,0xff446580);
    g.rect((0,928,1600,1),0,border,0);
    let note=if self.task.is_some(){"正在生成视频，请稍候…"}else if !self.notice.is_empty(){&self.notice}else if self.preview{"预览成片 · 播放时静音，导出按右侧设置保留或移除原声。"}else if c.ratio==2{"拖动框内调整选区，拖动右下角改变宽高。点击开始或结束时间可精确输入。"}else{"拖动选区调整位置，滚轮缩放。拖动蓝色手柄选段，点击时间精确输入。预览时静音。"};
    g.text(&backend::trim(note,54),46,976,17,sub,false);
}
fn seek(&mut self){
    self.player=None;
    let c=&self.cut;
    let start=c.pos.min((c.total-0.05).max(0.));
    let f=if self.preview{c.filter()}else{c.transform()};
    match playback14::Preview::start(self.id,&c.file,start,None,Some(&f)){
        Ok(p)=>self.player=Some(p),
        Err(e)=>{self.notice=e.to_string();self.playing=false}
    }
    self.pending=None;
}
fn schedule(&mut self){self.pending=Some(Instant::now()+Duration::from_millis(105));}
fn tick(&mut self)->bool{
    let mut dirty=false;
    while let Ok((i,t))=self.rx.try_recv(){self.tiles[i]=t;dirty=true;}
    if let Some((child,_,_))=&mut self.task{
        let result=child.try_wait();
        if !matches!(result,Ok(None)){
            let (_,file,output)=self.task.take().unwrap();
            let finish=(||->R<()>{
                if !result?.is_some_and(|s|s.success())||file.metadata()?.len()>=LIMIT{return Err("生成失败或成片达到 512 MB 上限，请缩短选段。".into())}
                let probe=probe(file.clone())?;
                if (probe.total-(self.cut.end-self.cut.start)).abs()>0.25 || probe.w!=1280.||probe.h!=720.{return Err("成片时长或尺寸不匹配，请重试".into())}
                if let Some(out)=output{
                    hub::media::export_copy(&self.game,&business::folder(),&file,&out,"video")?;
                    self.notice=format!("已另存为 {}",out.display());
                }else{self.returned=true}
                Ok(())
            })();
            if let Err(e)=finish{self.notice=e.to_string()}
            dirty=true;
        }
    }
    if let Some(deadline)=self.pending{
        if deadline>Instant::now(){return dirty}
        self.seek();dirty=true;
    }
    if let Some(p)=self.player.as_mut(){
        if self.playing||p.frame.is_empty(){
            let index=p.index;
            let stop=p.advance().is_err();
            if index!=p.index{dirty=true;}
            if self.playing{
                self.cut.pos=(p.start+(p.index.saturating_sub(1)) as f64/20.).min(self.cut.total);
                if stop||self.cut.pos>=self.cut.end{
                    if self.looped&&!p.frame.is_empty(){self.cut.pos=self.cut.start;self.seek()}
                    else{self.playing=false;self.cut.pos=self.cut.end}
                    dirty=true;
                }
            }else if stop && p.frame.is_empty(){self.player=None;self.notice="此处无法取得画面，请移动播放位置。".into();dirty=true}
        }
    }
    dirty
}
fn play(&mut self){
    self.playing=!self.playing;
    if self.playing{
        if self.cut.pos<self.cut.start||self.cut.pos>=self.cut.end-0.01{self.cut.pos=self.cut.start;}
        self.seek();
    }
}
fn command(&mut self,h:HWND,id:u8)->R<()>{
    if self.task.is_some(){return Ok(())}
    self.notice.clear();
    let c=&mut self.cut;
    match id{
        1=>{if let Some(path)=action::pick(h as isize,true){
            let next=probe(path)?;
            self.rx=thumbs(next.clone());self.tiles=vec![vec![];15];*c=next;self.preview=false;self.playing=false;self.seek()
        }}
        2=>{self.dark=!self.dark;flyout::DARK.store(self.dark,std::sync::atomic::Ordering::Relaxed);unsafe{let on=self.dark as i32;DwmSetWindowAttribute(h,20,(&on as *const i32).cast(),4);}}
        3=>{c.reset();c.fit=false;c.ratio=1;c.turn=0;c.mirror=false;self.preview=false;self.seek()}
        4..=6=>{c.ratio=id-4;c.fit=false;c.reset();if self.preview{self.preview=false;self.seek()}}
        7|8=>{c.fit=id==8;if c.fit{c.reset();}self.preview=false;self.seek()}
        9|10=>{if id==9{c.turn=(c.turn+1)%4;c.reset()}else{c.mirror=!c.mirror;c.x=1.-c.x}self.seek()}
        11=>{if c.has_audio{c.audio=!c.audio}else{self.notice="源视频没有音轨。".into()}}
        12|14=>{self.playing=false;c.pos=(c.pos+if id==12{-0.1}else{0.1}).clamp(0.,c.total);self.seek()}
        13=>self.play(),
        15=>self.looped=!self.looped,
        16=>{self.preview=!self.preview;c.pos=c.start;self.seek()}
        17=>{self.playing=false;
            if let Some((start,length))=flyout::trim_range(h as isize){
                if start+length>c.total+0.001||!(0.1..=300.).contains(&length){return Err("选段超出视频时长，或不在 0.1 到 300 秒内。".into())}
                c.start=start;c.end=start+length;c.pos=start;self.seek()
            }}
        18=>unsafe{PostMessageW(h,WM_CLOSE,0,0);},
        19|20=>{
            self.playing=false;
            let output=if id==19{
                let Some(path)=action::choose_export(h as isize,true)else{return Ok(())};
                if path.try_exists()?{return Err("请选择新文件名，原文件不会被覆盖。".into())}Some(path)
            }else{None};
            let file=dest(if id==20{self.id}else{Uuid::new_v4()});
            let child=c.export(&file)?;
            self.task=Some((child,file,output))
        }
        _=>{}
    }
    Ok(())
}

fn pointer(&mut self,x:i32,y:i32,down:bool){
    if self.task.is_some(){return}
    let c=&mut self.cut;
    if down{
        self.anchor=(x,y,c.x,c.y);
        let (a,b,w,h)=c.view();
        self.drag=if y>=792&&y<=916{
            let (l,r)=(px(c,c.start),px(c,c.end));
            if (x-l).abs()<=12 && (x-l).abs()<=(x-r).abs(){1}else if (x-r).abs()<=12{2}else{3}
        }else if !self.preview&&inside((1134,394,319,39),x,y){4}
        else if !self.preview&&!c.fit&&c.ratio==2&&inside((a+w-16,b+h-16,32,32),x,y){self.anchor=(a,b,0.,0.);6}
        else if !self.preview&&!c.fit&&inside(VIEW,x,y){5}else{0};
    }
    let t=(((x-48)as f64/1504.*c.total*10.).round()/10.).clamp(0.,c.total);
    let (w,h)=c.dims();let s=(960./w).min(540./h);
    let (a,b,ox,oy)=self.anchor;
    match self.drag{
        1|2|3=>{
            self.playing=false;
            if self.drag==1{c.start=t.min((c.end-0.1).max(0.));if c.end-c.start>300.{c.end=c.start+300.}c.pos=c.start;}
            if self.drag==2{c.end=t.max(c.start+0.1).min(c.total);if c.end-c.start>300.{c.start=c.end-300.}c.pos=c.end;}
            if self.drag==3{c.pos=t}
            self.schedule();
        }
        4=>{c.fit=false;c.zoom=1.+3.*((x-1150)as f64/283.).clamp(0.,1.);c.free_h=c.zoom;}
        5=>{
            let (_,_,cw,ch)=c.crop();
            c.x=(ox+(x-a)as f64/((w-cw as f64)*s).max(1.)).clamp(0.,1.);
            c.y=(oy+(y-b)as f64/((h-ch as f64)*s).max(1.)).clamp(0.,1.);
        }
        6=>{
            let (fw,fh)=(w*s,h*s);
            let (left,top)=((a as f64-548.+fw/2.).max(0.),(b as f64-366.+fh/2.).max(0.));
            let dw=((x-a)as f64).max(fw/4.).min(fw-left);
            let dh=((y-b)as f64).max(fh/4.).min(fh-top);
            c.zoom=(fw/dw).clamp(1.,4.);c.free_h=(fh/dh).clamp(1.,4.);
            c.x=(left/(fw-dw).max(1.)).clamp(0.,1.);c.y=(top/(fh-dh).max(1.)).clamp(0.,1.);
        }
        _=>{}
    }
}
}
unsafe extern "system" fn proc(h:HWND,m:u32,w:usize,l:isize)->isize{
    let ptr=GetWindowLongPtrW(h,GWLP_USERDATA) as *mut Editor;
    if ptr.is_null(){return DefWindowProcW(h,m,w,l)}
    if (*ptr).modal && !matches!(m,WM_ERASEBKGND|WM_PAINT){return DefWindowProcW(h,m,w,l)}
    let mut rc=RECT::default();GetClientRect(h,&mut rc);
    let (width,height)=(rc.right.max(1),rc.bottom.max(1));
    let x=(l as i16 as i32)*1600/width;let y=((l>>16)as i16 as i32)*1025/height;
    let e=&mut *ptr;
    match m{
        WM_ERASEBKGND=>return 1,
        WM_PAINT=>{
            let mut ps=PAINTSTRUCT::default();let dc=BeginPaint(h,&mut ps);
            let b=Bitmap::new(dc,width,height);let mut c=Canvas::new(&b);
            e.paint(&mut c);c.finish();b.copy(dc);EndPaint(h,&ps);return 0
        }
        WM_TIMER=>{
            if e.modal{return 0}
            if !e.tick(){return 0}
            if e.returned{DestroyWindow(h);return 0}
        }
        WM_LBUTTONDOWN=>{
            let hit=controls(e).into_iter().find(|(_,b,_,_)|inside(*b,x,y));
            if let Some((id,..))=hit{
                e.modal=true;
                if let Err(err)=e.command(h,id){e.notice=err.to_string()}
                e.modal=false;
            }else{e.pointer(x,y,true);if e.drag!=0{SetCapture(h);}}
        }
        WM_MOUSEMOVE if e.drag!=0=>e.pointer(x,y,false),
        WM_LBUTTONUP if e.drag!=0=>{e.drag=0;ReleaseCapture();}
        WM_CAPTURECHANGED=>{e.drag=0;}
        WM_MOUSEWHEEL if !e.preview&&e.task.is_none()=>{
            let c=&mut e.cut;c.fit=false;c.zoom=(c.zoom+if (w>>16)as i16>0{0.05}else{-0.05}).clamp(1.,4.);c.free_h=c.zoom;
        }
        WM_KEYDOWN if w==VK_ESCAPE as usize=>{PostMessageW(h,WM_CLOSE,0,0);}
        WM_KEYDOWN if e.task.is_none() =>{let key=match w as u16{VK_SPACE=>13,VK_LEFT=>12,VK_RIGHT=>14,_=>0};let _=e.command(h,key);}
        WM_CLOSE=>{if e.task.is_some(){e.notice="请等待导出结束".into()}else{DestroyWindow(h);return 0}}
        WM_DESTROY=>{KillTimer(h,15);SetWindowLongPtrW(h,GWLP_USERDATA,0);PostQuitMessage(0);return 0}
        _=>return DefWindowProcW(h,m,w,l)
    }
    InvalidateRect(h,null_mut(),0);0
}
pub fn run(args:&[String])->i32{
    if args.len()!=6{return 2}
    let Ok(id)=Uuid::parse_str(&args[2])else{return 2};
    let dark=args[3]=="dark";
    let Ok(c)=probe(PathBuf::from(&args[4]))else{
        unsafe{MessageBoxW(null_mut(),wide("无法打开视频，请检查格式、时长及大小（最大 512 MB）。").as_ptr(),wide("视频剪辑").as_ptr(),MB_OK|MB_ICONERROR);}
        return 2
    };
    if fs::create_dir_all(runtime_dir()).is_err(){return 2}
    let mut app=Box::new(Editor{dark,id,game:PathBuf::from(&args[5]),rx:thumbs(c.clone()),cut:c,tiles:vec![vec![];15],task:None,notice:String::new(),playing:false,looped:true,drag:0,anchor:(0,0,0.,0.),pending:None,player:None,preview:false,returned:false,modal:false});
    flyout::DARK.store(dark,std::sync::atomic::Ordering::Relaxed);
    unsafe{
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut token=0;let config=GdiplusStartupInput{GdiplusVersion:1,DebugEventCallback:0,SuppressBackgroundThread:0,SuppressExternalCodecs:1};
        if GdiplusStartup(&mut token,&config,null_mut())!=0{return 2}
        let instance=GetModuleHandleW(null_mut());let class=wide("LA5Clip15");
        let wc=WNDCLASSW{hInstance:instance,lpfnWndProc:Some(proc),hCursor:LoadCursorW(null_mut(),IDC_ARROW),hIcon:frontend12::window_icon(),lpszClassName:class.as_ptr(),..Default::default()};
        RegisterClassW(&wc);
        let mut r=RECT::default();SystemParametersInfoW(SPI_GETWORKAREA,0,(&mut r as *mut RECT).cast(),0);
        let s=((r.right-r.left-32)as f64/1600.).min((r.bottom-r.top-74)as f64/1025.).min(1.15);
        let mut boxr=RECT{left:0,top:0,right:(1600.*s)as i32,bottom:(1025.*s)as i32};
        let style=WS_CAPTION|WS_SYSMENU|WS_MINIMIZEBOX;
        AdjustWindowRect(&mut boxr,style,0);
        let (w,h)=(boxr.right-boxr.left,boxr.bottom-boxr.top);
        let win=CreateWindowExW(0,class.as_ptr(),wide("主页视频剪辑").as_ptr(),style,(r.left+r.right-w)/2,(r.bottom+r.top-h)/2,w,h,null_mut(),null_mut(),instance,null_mut());
        if win.is_null(){return 2}
        let on=dark as i32;DwmSetWindowAttribute(win,20,(&on as *const i32).cast(),4);
        SetWindowLongPtrW(win,GWLP_USERDATA,app.as_mut() as *mut _ as isize);
        app.seek();SetTimer(win,15,50,None);ShowWindow(win,SW_SHOW);UpdateWindow(win);
        let mut msg=MSG::default();while GetMessageW(&mut msg,null_mut(),0,0)>0{TranslateMessage(&msg);DispatchMessageW(&msg);}
        GdiplusShutdown(token);
    }
    if app.returned{15}else{0}
}
#[test]
fn editor15_exports()->R<()>{
    let p=PathBuf::from(ROOT).join(format!("{}-测试.mp4",Uuid::new_v4()));
    let f=Command::new(PathBuf::from(ROOT).join("ffmpeg.exe")).creation_flags(0x08000000).args(["-nostdin","-v","error","-f","lavfi","-i","testsrc2=size=360x640:rate=20","-f","lavfi","-i","anullsrc","-t","1.8","-c:v","mpeg4","-c:a","aac"]).arg(&p).status()?;
    assert!(f.success());
    let mut c=probe(p.clone())?;assert!(c.has_audio);
    c.start=0.3;c.end=1.3;
    for i in 0..3{
        c.turn=i;c.mirror=i==1;c.fit=i==0;c.ratio=i;c.zoom=1.4;c.free_h=1.8;c.audio=i!=1;
        let out=dest(Uuid::new_v4());assert!(c.export(&out)?.wait()?.success());
        let test=probe(out)?;
        assert_eq!(test.has_audio,c.audio);assert_eq!((test.w,test.h),(1280.,720.));assert!((test.total-1.).abs()<0.1);
    }
    assert_eq!(p.metadata()?.len(),c.size);Ok(())
}

