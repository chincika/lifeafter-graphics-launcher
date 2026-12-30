use super::*;
use views::Ui;
pub const BUTTONS:[(usize,Box4);12]=[
(236,(1202,360,161,44)),(236,(307,360,832,468)),(253,(1374,360,165,44)),
(245,(1030,310,108,38)),(251,(1370,503,169,42)),(252,(307,836,48,40)),
(254,(430,836,535,40)),(237,(1202,724,337,48)),(243,(1202,785,161,44)),
(239,(1374,785,165,44)),(240,(1240,913,151,44)),(238,(1405,913,132,44))];
pub fn clock(t:f64)->String{let v=(t*10.).round() as u64;format!("{:02}:{:02}.{}",v/600,v/10%60,v%10)}
fn duration(a:&V)->f64{
    let length=a["clipLength"].as_f64().unwrap_or(0.);
    if length>0.{length}else{a["sourceDuration"].as_f64().unwrap_or(0.)}
}
impl App {
    pub fn seek_video(&mut self,fraction:f64){
        let v=&self.core.upload;
        if self.qa || self.tab!=4 || self.media!=2 || self.core.modal(){return}
        if let Some(id)=v["id"].as_str().and_then(|s|uuid::Uuid::parse_str(s).ok()){
            let p=business::folder().join("media").join(format!("{id}-video.mp4"));
            self.playback=None;
            let start=(duration(v)*fraction.clamp(0.,1.)).min((duration(v)-0.1).max(0.));
            match playback14::Preview::start(id,&p,start,None,None){
                Ok(player)=>{self.playback=Some(player);unsafe{SetTimer(self.core.owner as HWND,1414,50,None);}}
                Err(e)=>self.status=format!("定位失败，{e}")
            }
        }
    }
}
pub fn paint(u:&mut Ui,a:&App){
    let v=&a.core.upload;
    let loaded=v["kind"]=="video";
    let active=loaded&&!a.core.busy;
    let (ink,sub,blue)=(u.ink,u.sub,u.blue);
    let tint=if a.dark{0xff203f59}else{0xffe0f1fe};
    u.c.rect((286,202,1276,82),17,tint,u.line);
    u.c.icon(0xe714,331,243,29,blue);
    u.c.text("首次使用前，",369,230,16,blue,true);
    u.c.text("请先确认录像目录已生成",369,256,19,ink,true);
    u.c.rect((638,219,1,48),0,u.line,0);
    for (i,t) in ["如果从未用游戏相册里的「智能成片」录制过视频，请先进入游戏录制一次。","回到这里选择本地视频，通过目录桥接替换新录像，再在游戏内确认上传。"].iter().enumerate(){
        let y=228+i as i32*30;
        u.c.rect((668,y-11,23,23),11,0x3376bbef,0);
        u.c.center(if i==0{"1"}else{"2"},(668,y-11,23,23),14,blue,true);
        u.c.text(t,705,y,17,ink,false);
    }
    u.h(308,329,"视频预览");u.t(411,329,"16 : 9");
    u.c.center("↶  重置",(1030,310,108,38),16,if active{blue}else{sub},false);
    let frame=(307,360,832,468);
    u.c.rect(frame,12,if loaded{0xff0b1520}else if a.dark{0xbf102538}else{0xbfe5effa},0);
    if loaded{
        if let Some(p)=a.playback.as_ref().filter(|p|!p.frame.is_empty()){u.c.video_frame(&p.frame,frame)}
        else if let Some(id)=v["id"].as_str().and_then(|s|uuid::Uuid::parse_str(s).ok()){
            let path=business::folder().join("media").join(format!("{id}-preview.jpg"));
            u.c.file_image(&path,frame,100,&V::Null);
        }
    }else{
        u.c.rect((329,382,788,424),12,0,if a.dark{0x55d1efff}else{0x66457896});
        u.c.icon(0xe714,723,551,48,blue);
        u.c.center("选择主页视频",(315,586,816,40),23,ink,true);
        u.c.center("点击或拖入本地视频，也可从右侧打开剪辑器",(315,631,816,32),17,sub,false);
        u.c.center("MP4  ·  MOV  ·  M4V      /      最大 512 MB",(315,664,816,28),15,sub,false);
    }
    let t=a.playback.as_ref().map_or(0.,|p|p.start+p.index as f64/20.);
    let len=duration(v);
    u.c.icon(if a.playback.as_ref().is_some_and(|p|!p.paused){0xe769}else{0xe768},331,857,20,ink);
    u.c.text(&clock(t),355,857,15,sub,false);
    u.c.rect((430,854,535,5),3,0x6493adbf,0);
    let w=(535.*(t/len.max(0.001)).min(1.)) as i32;
    if loaded{
        if w>0{u.c.rect((430,854,w,5),3,0xff000000|blue,0)}
        u.c.rect((423+w,849,15,15),7,0xff000000|blue,0);
    }
    u.c.text(&clock(len),984,857,15,sub,false);u.c.icon(0xe74f,1109,857,18,sub);
    u.h(1202,329,"视频素材");
    u.btn(1202,360,161,if loaded{"更换视频"}else{"选择视频"},false);
    u.c.rect((1374,360,165,44),11,tint,0xff000000|blue);
    u.c.icon(0xe8c6,1406,382,18,blue);u.c.text("剪辑视频",1430,382,17,blue,true);
    u.c.icon(0xe714,1226,450,24,blue);
    u.b(1263,438,&backend::trim(v["name"].as_str().unwrap_or("尚未选择素材"),15));
    let dims=if v["original"]==false{"1280 × 720".into()}else{v["dimensions"].as_str().unwrap_or("—").replace("x"," × ")};
    let description=if loaded{format!("{}   ·   {}",dims,clock(len))}else{"可直接打开剪辑器导入视频".into()};
    u.t(1263,466,&description);u.hr(1202,493,337);
    u.t(1203,525,"处理方式");
    u.c.center(if !loaded{"选择后设置"}else if v["original"]==true{"保留 MP4 原片  ▾"}else{"转码选段  ▾"},(1364,503,175,42),16,ink,false);
    u.t(1203,564,"输出尺寸");u.c.center(&dims,(1364,543,175,42),16,ink,false);
    u.c.text(if !loaded{"按原比例预览。剪辑时可选段或裁剪。"}else if v["original"]==true{"按原比例复制，预览黑边不会写入视频。"}else{"选段等比缩放至 16∶9，空白处补黑边。"},1203,602,15,sub,false);
    u.hr(1202,628,337);
    u.h(1203,655,"游戏录像");
    let waiting=media_ui::stoppable();
    let done=a.status.starts_with("已完成录像替换");
    u.c.text(if done{"已完成录像替换，请在游戏内确认预览。"}else if waiting{"请在 15 分钟内回到游戏录制一段新视频。"}else{"开始等待后，请在游戏相册中使用「智能成片」"},1203,686,15,sub,false);
    if !waiting && !done{u.c.text("录制一段新视频。",1203,707,15,sub,false)}
    if waiting||active{u.btn(1202,724,337,if waiting{"停止等待"}else{"等待新录像"},true)}
    else{u.update_control(1202,724,337,if a.core.busy{"处理中…"}else{"等待新录像"},false)}
    u.btn(1202,785,161,"选择已有文件",false);u.update_control(1374,785,165,"另存为素材",active);
    u.c.icon(0xe72c,328,935,24,blue);
    u.b(369,923,"媒体备份");u.t(369,950,"只恢复当前游戏目录的媒体文件，保留帧率设置和解锁记录。");
    u.btn(1240,913,151,"查看恢复记录",false);u.btn(1405,913,132,"恢复原版",false);
}
