//! Isolated, bounded decoder. No source URL, output file or shell association.
use std::{io::Read,process::{Stdio,Command,Child},os::windows::process::CommandExt,sync::mpsc::{sync_channel,Receiver,TryRecvError},path::Path};
pub struct Preview{
    child:Child,rx:Receiver<Vec<u8>>,pub frame:Vec<u8>,pub paused:bool,pub start:f64,pub index:u64,pub id:String
}
impl Preview{
    pub fn open(id:uuid::Uuid,path:&Path)->std::io::Result<Self>{
        Self::start(id,path,0.,None,None)
    }
    pub fn start(id:uuid::Uuid,path:&Path,start:f64,length:Option<f64>,filter:Option<&str>)->std::io::Result<Self>{
        let codec=if cfg!(test){Path::new(crate::ROOT).join("ffmpeg.exe")}else{crate::logical_exe()?.with_file_name("media-tools").join("ffmpeg.exe")};
        let mut cmd=Command::new(codec);cmd.creation_flags(0x08000000)
            .args(["-nostdin","-v","error","-protocol_whitelist","file,pipe","-f","mov","-ss",&start.to_string(),"-i"]).arg(path);
        if let Some(s)=length{cmd.args(["-t",&s.to_string()]);}
        let mut child=cmd
            .args(["-map","0:V:0","-an","-sn","-dn","-vf",&format!("fps=20,{}scale=640:360:force_original_aspect_ratio=decrease,pad=640:360:(ow-iw)/2:(oh-ih)/2,setsar=1",filter.unwrap_or("")),"-pix_fmt","bgra","-f","rawvideo","pipe:1"])
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let mut pipe=child.stdout.take().unwrap();
        let (tx,rx)=sync_channel(2);
        std::thread::spawn(move||loop{
            let mut bytes=vec![0u8;640*360*4];
            if pipe.read_exact(&mut bytes).is_err() || tx.send(bytes).is_err(){break}
        });
        Ok(Self{start,child,rx,frame:vec![],paused:false,index:0,id:id.to_string()})
    }
    pub fn advance(&mut self)->Result<(),String>{
        match self.rx.try_recv(){
            Ok(v)=>{self.frame=v;self.index+=1;Ok(())}
            Err(TryRecvError::Empty)=>Ok(()),
            Err(TryRecvError::Disconnected)=>Err(if self.index>0 && self.child.wait().is_ok_and(|v|v.success()){"预览播放结束"}else{"无法解码此视频，请尝试转码选段"}.into())
        }
    }
}
impl Drop for Preview{fn drop(&mut self){let _=self.child.kill();let _=self.child.wait();}}
#[test]
fn embedded_playback14()->std::io::Result<()>{
    let dir=Path::new(crate::ROOT);
    let id=uuid::Uuid::new_v4();
    let path=dir.join(format!("{id}-preview.mp4"));
    assert!(Command::new(dir.join("ffmpeg.exe")).creation_flags(0x08000000)
        .args(["-nostdin","-v","error","-f","lavfi","-i","testsrc2=size=180x320:rate=20","-t","0.6","-c:v","mpeg4"]).arg(&path).status()?.success());
    let mut player=Preview::open(id,&path)?;
    let mut first=vec![];
    for _ in 0..200{
        if player.advance().is_err(){break}
        if first.is_empty(){first=player.frame.clone()}
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert_eq!(player.index,12);assert_ne!(first,player.frame);Ok(())
}
