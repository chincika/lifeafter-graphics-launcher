use super::*;
use backend::*;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{io::Read, os::windows::process::CommandExt, process::Command};
fn choose_history(h:isize)->Option<PathBuf>{
 use windows_sys::Win32::UI::Controls::Dialogs::*;
 let mut buf=vec![0u16;32768];let filter=wide("V4 启动记录\0*.json\0");let title=wide("选择旧版的 launch-history.json");
 let mut of=OPENFILENAMEW::default();of.lStructSize=std::mem::size_of_val(&of) as _;of.hwndOwner=h as HWND;
 of.lpstrFile=buf.as_mut_ptr();of.nMaxFile=buf.len() as _;of.lpstrFilter=filter.as_ptr();of.lpstrTitle=title.as_ptr();
 of.Flags=OFN_FILEMUSTEXIST|OFN_NOCHANGEDIR|OFN_PATHMUSTEXIST;
 if unsafe{GetOpenFileNameW(&mut of)}==0{return None}
 Some(String::from_utf16_lossy(&buf[..buf.iter().position(|c|*c==0)?]).into())
}
fn choose_csv(h:isize,range:&str)->Option<PathBuf>{
 use windows_sys::Win32::UI::Controls::Dialogs::*;
 let label=match range{"day"=>"日","week"=>"周","month"=>"月",_=>"总"};
 let default=wide(&format!("启动记录-{}-{}.csv",label,chrono::Local::now().format("%F")));
 let mut buf=vec![0u16;32768];buf[..default.len()].copy_from_slice(&default);
 let filter=wide("CSV 表格\0*.csv\0");let ext=wide("csv");let title=wide("导出启动记录");
 let mut of=OPENFILENAMEW::default();
 of.lStructSize=std::mem::size_of_val(&of) as _;of.hwndOwner=h as HWND;of.lpstrFile=buf.as_mut_ptr();
 of.nMaxFile=buf.len() as _;of.lpstrFilter=filter.as_ptr();of.lpstrDefExt=ext.as_ptr();of.lpstrTitle=title.as_ptr();
 of.Flags=OFN_NOCHANGEDIR|OFN_OVERWRITEPROMPT|OFN_PATHMUSTEXIST;
 if unsafe{GetSaveFileNameW(&mut of)}==0{return None}
 Some(String::from_utf16_lossy(&buf[..buf.iter().position(|c|*c==0)?]).into())
}
pub(crate) fn pick(h: isize, video: bool) -> Option<PathBuf> {
    unsafe {
        use windows_sys::Win32::UI::Controls::Dialogs::*;
        let mut buf = [0u16; 4096];
        let filter = wide(if video {
            "视频\0*.mp4;*.mov;*.m4v\0"
        } else {
            "图片\0*.jpg;*.jpeg;*.png;*.webp\0"
        });
        let mut of = OPENFILENAMEW::default();
        of.lStructSize = std::mem::size_of_val(&of) as _;
        of.hwndOwner = h as HWND;
        of.lpstrFilter = filter.as_ptr();
        of.lpstrFile = buf.as_mut_ptr();
        of.nMaxFile = buf.len() as _;
        of.Flags = OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST;
        if GetOpenFileNameW(&mut of) == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..buf.iter().position(|&v| v == 0)?]).into())
    }
}
fn valid_segment(start:f64,length:f64,total:f64)->bool {
    start.is_finite() && length.is_finite() && total.is_finite() && total>0. &&
    start>=0. && length>=0.1 && length<=300. && start+length<=total+0.01
}
pub(crate) fn choose_export(h:isize,video:bool)->Option<PathBuf>{
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let ext=if video{"mp4"}else{"jpg"}; let title=wide("另存为素材"); let suffix=wide(ext);
    let filter=wide(if video{"MP4 视频\0*.mp4\0"}else{"JPEG 图片\0*.jpg\0"});
    let mut buf=[0u16;32768];let suggest=wide(&format!("LifeAfter-media.{ext}"));buf[..suggest.len()].copy_from_slice(&suggest);
    let mut of=OPENFILENAMEW::default();of.lStructSize=std::mem::size_of_val(&of) as _;of.hwndOwner=h as HWND;
    of.lpstrFilter=filter.as_ptr();of.lpstrFile=buf.as_mut_ptr();of.nMaxFile=buf.len() as _;of.lpstrDefExt=suffix.as_ptr();of.lpstrTitle=title.as_ptr();
    of.Flags=OFN_NOCHANGEDIR|OFN_PATHMUSTEXIST|OFN_EXPLORER;
    if unsafe{GetSaveFileNameW(&mut of)}==0{return None;}
    Some(String::from_utf16_lossy(&buf[..buf.iter().position(|&v|v==0)?]).into())
}
fn choose_clip(h:isize,path:&std::path::Path)->Option<(f64,f64)>{
    let mp4=path.extension().is_some_and(|v|v.eq_ignore_ascii_case("mp4"));
    let choices=["保留 MP4 原片","转码前 15 秒（不足时取全片）","转码前 30 秒（不足时取全片）","转码前 60 秒（不足时取全片）","转码前 300 秒（不足时取全片）","自定义选段…"];
    let offset=usize::from(!mp4);
    let i=menu(h,&choices[offset..])?+offset;
    if i==5 { flyout::trim_range(h) } else {
        // Negative length marks a preset to be limited to the probed source duration.
        Some((0.,[0.,-15.,-30.,-60.,-300.][i]))
    }
}
#[cfg(test)]
#[test]
fn media_selection_bounds(){
    assert!(valid_segment(0.,15.,15.));assert!(valid_segment(0.3,0.7,1.));
    assert!(!valid_segment(0.,30.,15.));assert!(!valid_segment(-0.1,1.,10.));assert!(!valid_segment(0.,0.,1.));assert!(!valid_segment(0.,301.,450.));assert!(!valid_segment(f64::NAN,1.,3.));
}
#[derive(Clone,Copy,PartialEq,Eq)]
struct Work16Identity([u32;10]);
fn work16_identity(f:&fs::File)->std::io::Result<Work16Identity>{
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle,BY_HANDLE_FILE_INFORMATION,FILE_ATTRIBUTE_REPARSE_POINT};
    let mut i=BY_HANDLE_FILE_INFORMATION::default();
    if unsafe{GetFileInformationByHandle(f.as_raw_handle().cast(),&mut i)}==0{return Err(std::io::Error::last_os_error())}
    if i.dwFileAttributes&FILE_ATTRIBUTE_REPARSE_POINT!=0||i.nNumberOfLinks!=1{return Err(std::io::Error::other("不接受链接工作图"))}
    Ok(Work16Identity([i.dwVolumeSerialNumber,i.nFileIndexHigh,i.nFileIndexLow,
      i.ftCreationTime.dwHighDateTime,i.ftCreationTime.dwLowDateTime,i.ftLastWriteTime.dwHighDateTime,
      i.ftLastWriteTime.dwLowDateTime,i.nFileSizeHigh,i.nFileSizeLow,i.dwFileAttributes]))
}
static WORK16_FILES:std::sync::Mutex<(bool,Vec<(PathBuf,Work16Identity)>)>=std::sync::Mutex::new((false,Vec::new()));
fn track_work16(paths:[&std::path::Path;2])->R<()>{
    let mut both=Vec::with_capacity(2);
    for p in paths {both.push((p.to_owned(),work16_identity(&fs::File::open(p)?)?));}
    let mut registry=WORK16_FILES.lock().unwrap_or_else(|e|e.into_inner());
    if registry.0 {return Err("预览窗口正在关闭".into())}
    registry.1.extend(both); Ok(())
}
pub(crate) fn cleanup_preview16(){
    use std::os::windows::{fs::OpenOptionsExt,io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{SetFileInformationByHandle,FileDispositionInfo,FILE_FLAG_OPEN_REPARSE_POINT,FILE_SHARE_READ};
    let entries={let mut r=WORK16_FILES.lock().unwrap_or_else(|e|e.into_inner());r.0=true;std::mem::take(&mut r.1)};
    for (p,stamp) in entries{
        // No directory walk. Verify that the UUID path still identifies the very
        // same unmodified ordinary file. Delete *by the verified handle*, not by a later path lookup.
        let Ok(f)=fs::OpenOptions::new().read(true).access_mode(0x00010080).share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(p) else{continue};
        if work16_identity(&f).ok()!=Some(stamp){continue}
        let disposition=[1u8]; // FILE_DISPOSITION_INFO = { BOOLEAN DeleteFile; }
        unsafe{SetFileInformationByHandle(f.as_raw_handle().cast(),FileDispositionInfo,disposition.as_ptr().cast(),1);}
    }
}

fn preview16_size(stderr: &str, marker: &str) -> R<[u32;2]> {
    let line=stderr.lines().find(|line|line.contains(marker)&&line.contains(" s:")).ok_or("预览未返回图片尺寸")?;
    let (w,h)=line.split_once(" s:").and_then(|(_,s)|s.split_ascii_whitespace().next()).and_then(|s|s.split_once('x')).ok_or("无效预览尺寸")?;
    let dims=[w.parse::<u32>()?,h.parse::<u32>()?];
    if dims.iter().any(|&d|d==0||d>1_000_000){return Err("异常预览尺寸".into())} Ok(dims)
}
fn make_preview16(path:&std::path::Path, k:&str, a:&mut V) -> R<()> {
    let (w,h)=match k{"avatar"=>(272,272),"photo"=>(1600,900),"camp"=>(1920,1080),_=>return Err("此类型不支持图片预览".into())};
    let id=uuid::Uuid::parse_str(a["id"].as_str().ok_or("缺少工作图编号")?)?;
    let folder=business::folder().join("media");let front=folder.join(format!("{id}-work16.png"));let back=folder.join(format!("{id}-back16.jpg"));
    // A single import-time decode of the same oriented image used by the export filter.
    // Reserve both fresh UUID files; never overwrite or remove pre-existing data.
    struct Reserved(Vec<PathBuf>);
    impl Drop for Reserved {fn drop(&mut self){for p in &self.0{let _=fs::remove_file(p);}}}
    let mut owned=Reserved(Vec::new());
    for p in [&front,&back]{drop(fs::File::create_new(p)?);owned.0.push(p.clone());}
    let codec=if cfg!(test){PathBuf::from(crate::ROOT).join("ffmpeg.exe")}else{crate::logical_exe()?.with_file_name("media-tools").join("ffmpeg.exe")};
    let bounded="scale=w='max(1,round(iw*min(1,1600/max(iw,ih))))':h='max(1,round(ih*min(1,1600/max(iw,ih))))'";
    let graph=format!("[0:v]showinfo@work16src=checksum=0,split[full][bg];[full]{bounded},setsar=1,format=rgba,showinfo@work16out=checksum=0[f];[bg]scale={}:{}:force_original_aspect_ratio=increase,crop={w}:{h},gblur=sigma={},scale={}:{},setsar=1,format=yuvj444p[b]",w*115/100,h*115/100,(w+49)/50,w.min(960),if w>960{h*960/w}else{h});
    let mut cmd=Command::new(codec);
    cmd.creation_flags(0x08000000).args(["-nostdin","-hide_banner","-loglevel","info","-y","-filter_complex_threads","1","-protocol_whitelist","file","-f","image2pipe","-i"]).arg(path).args(["-filter_complex",&graph]);
    for (label,p) in [("[f]",&front),("[b]",&back)]{
        cmd.args(["-map",label,"-frames:v","1","-threads","1"]); if label=="[f]"{cmd.args(["-c:v","png","-compression_level","2"]);}else{cmd.args(["-q:v","2","-c:v","mjpeg"]);} cmd.args(["-f","image2","-update","1"]).arg(p);
    }
    let o=cmd.output()?;
    if !o.status.success(){return Err("无法生成全图预览，请重新选择图片".into())}
    let info=String::from_utf8_lossy(&o.stderr);
    let source=preview16_size(&info,"showinfo@work16src")?; let work=preview16_size(&info,"showinfo@work16out")?;
    if work.iter().any(|&d|d>1600)||fs::metadata(&front)?.len()==0||fs::metadata(&back)?.len()==0 {return Err("工作预览尺寸或内容无效".into())}
    let m=fs::metadata(path)?;let stamp=format!("{}:{:?}",m.len(),m.modified()?);
    if a["stamp"].as_str()!=Some(stamp.as_str()){return Err("源图片已更改，请重新导入".into())}
    a["inputSize"]=json!(source);a["workSize16"]=json!(work);a["workPreview16"]=json!(true);
    track_work16([&front,&back])?;owned.0.clear();Ok(())
}
pub(crate) fn prepare(path: PathBuf, k: &str, root: &str, zoom: i32, duration: u32) -> R<V> {
    let mut result=prepare_at(
        path.clone(), k, root, zoom, (0., duration as f64), 0.5, 0.5,
        if k == "camp" { "fit" } else { "fill" }, false,
    )?;
    if k!="video"{make_preview16(&path,k,&mut result["data"])?} Ok(result)
}

fn prepare_at(
    path: PathBuf,
    k: &str,
    root: &str,
    zoom: i32,
    clip: (f64, f64),
    x: f64,
    y: f64,
    mode: &str,
    cache: bool,
) -> R<V> {
    let (start, duration) = clip;
    let meta = fs::metadata(&path)?;
    if !meta.is_file() || meta.len()==0 || meta.len()>512*1024*1024 {return Err("请选择不超过 512 MiB 的非空本地素材".into());}
    let stamp = format!("{}:{:?}", meta.len(), meta.modified()?);
    let media = |op: &str, value: V| call("media", json!([op, value]), root);
    let mut input_dimensions=None;
    let mut out = if k == "video" {
        let ext = path
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or("")
            .to_lowercase();
        let t = media("upload", json!({"ext":ext}))?["data"].clone();
        let mut f = fs::File::open(&path)?;
        let mut buf = vec![0; 1024 * 1024];
        loop {
            let n = f.read(&mut buf)?;
            if n == 0 {
                break;
            }
            media(
                "upload",
                json!({"token":t,"chunk":STANDARD.encode(&buf[..n])}),
            )?;
        }
        let probe = media(
            "video",
            json!({"token":t,"options":{"probe":true,"start":start}}),
        )?;
        let total=probe["data"]["duration"].as_f64().ok_or("无法确认源视频时长")?;
        let duration=if duration<0.{(-duration).min(total)}else{duration};
        if duration!=0. && !valid_segment(start,duration,total)
        {
            return Err("选段超出视频时长，请调整。".into());
        }
        let mut video = media(
            "video",
            json!({"token":t,"options":{"original":duration==0.,"duration":duration,"start":start}}),
        )?;
        let id = video["data"]["id"].as_str().ok_or("视频准备失败")?;
        let img = STANDARD.decode(probe["data"]["image"].as_str().ok_or("视频预览失败")?)?;
        fs::write(
            business::folder()
                .join("media")
                .join(format!("{id}-preview.jpg")),
            img,
        )?;
        video["data"]["dimensions"] = probe["data"]["dimensions"].clone();
        video["data"]["sourceDuration"]=json!(total);
        video["data"]["clipStart"]=json!(start);
        video["data"]["clipLength"]=json!(duration);
        video
    } else {
        let (w, h) = match k {
            "avatar" => (272, 272),
            "photo" => (1600, 900),
            _ => (1920, 1080),
        };
        let area = if k == "camp" && mode != "wide" {
            1052
        } else {
            w
        };
        let fit = if mode == "fit" {
            "decrease"
        } else {
            "increase"
        };
        let (sw, sh) = (area * zoom / 100, h * zoom / 100);
        let scale=format!("split[base][picture];[base]scale={}:{}:force_original_aspect_ratio=increase,crop={w}:{h},gblur=sigma={},split[left][canvas];[left]crop={area}:{h}:0:0[region];[picture]scale={sw}:{sh}:force_original_aspect_ratio={fit},setsar=1[front];[region][front]overlay=(W-w)*{x}:(H-h)*{y}[merged];[canvas][merged]overlay=0:0",w*115/100,h*115/100,(w+49)/50);
        let o = Command::new(if cfg!(test) {
            PathBuf::from(crate::ROOT).join("ffmpeg.exe")
        } else {
            crate::logical_exe()?
                .with_file_name("media-tools")
                .join("ffmpeg.exe")
        })
        .creation_flags(0x08000000)
        .args([
            "-nostdin",
            "-loglevel",
            "info",
            "-protocol_whitelist",
            "file",
            "-f",
            "image2pipe",
            "-i",
        ])
        .arg(&path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            &scale,
            "-q:v",
            "2",
            "-vcodec",
            "mjpeg",
            "-f",
            "image2pipe",
            "pipe:1",
        ])
        .output()?;
        if !o.status.success() {
            return Err("图片解码失败".into());
        }
        if !cache {
            let info=String::from_utf8_lossy(&o.stderr);
            if let Some(c)=regex::Regex::new(r"Video:[^\r\n]*?\b(\d{1,5})x(\d{1,5})\b")?.captures(&info) {
                input_dimensions=Some(json!([c[1].parse::<u32>()?,c[2].parse::<u32>()?]));
            }
        }
        if cache {
            let id = format!("crop-{}", std::process::id());
            let file = business::folder()
                .join("media")
                .join(format!("{id}-{k}.jpg"));
            let tmp = file.with_extension("writing");
            fs::write(&tmp, &o.stdout)?;
            fs::rename(tmp, file)?;
            json!({"data":{"id":id}})
        } else {
            media("image", json!({"kind":k,"bytes":STANDARD.encode(o.stdout)}))?
        }
    };
    if let Some(d)=input_dimensions{out["data"]["inputSize"]=d;}
    out["data"]["mode"] = json!(mode);
    out["data"]["stamp"] = json!(stamp);
    out["data"]["expectedRoot"] = json!(root);
    out["data"]["original"] = json!(k == "video" && duration == 0.);
    out["data"]["kind"] = json!(k);
    out["data"]["name"] = json!(path.file_name().unwrap().to_string_lossy());
    out["data"]["path"] = json!(path);
    Ok(out)
}
pub(crate) fn prepared_request(asset: V, zoom: usize, r: &str) -> R<V> {
    render_asset(asset, zoom, r, false)
}
fn render_asset(mut asset: V, zoom: usize, r: &str, cache: bool) -> R<V> {
    if asset["expectedRoot"] != r {
        return Err("素材与当前目录不一致，请重新选择素材".into());
    }
    let k = asset["kind"].as_str().ok_or("请选择素材")?.to_string();
    if k != "video" {
        let src = PathBuf::from(asset["path"].as_str().ok_or("请重新选择素材")?);
        let scaled = prepare_at(
            src,
            &k,
            r,
            zoom.clamp(100, 400) as i32,
            (0., 0.),
            asset["panX"].as_f64().unwrap_or(0.5),
            asset["panY"].as_f64().unwrap_or(0.5),
            asset["mode"].as_str().unwrap_or("fill"),
            cache,
        )?;
        if scaled["data"]["stamp"] != asset["stamp"] {
            return Err("源图片已更改，请重新导入".into());
        }
        asset = scaled["data"].clone();
    }
    asset["confirmed"] = json!(true);
    Ok(asset)
}
fn change(root: String, op: &str, p: usize, launch: bool, perf: bool, value: i32) -> R<V> {
    let main=launch && monitor::clients().is_ok_and(|p|p.is_empty());
    profiles::dispatch(
        &json!({"root":root,"op":op,"preset":PRESETS[p],"launch":launch,"perf":perf,"value":value as f64/10.0,"role":if main {"main"}else{""}}),
    )
}
fn options(h: isize, names: &[&str], i: &mut usize) {
    if let Some(v) = menu(h, names) {
        *i = v
    }
}
impl App {
    pub fn notice_rows(
        &self,
        c: &mut Canvas,
        archive: bool,
        x: i32,
        y: i32,
        w: i32,
        ink: u32,
        sub: u32,
        blue: u32,
    ) {
        let list = self.core.list(archive);
        let offset = if archive {
            self.core.page * 6
        } else {
            self.notice_offset.min(list.len().saturating_sub(6))
        };
        if list.is_empty() {
            c.text(
                if archive {"暂无公告记录。收到并验证公告后会保存在本机。"}else{"暂无有效公告。离线时会显示上次验证通过的内容。"},
                x,
                y,
                16,
                sub,
                false,
            )
        }
        for (i, v) in list.iter().skip(offset).take(6).enumerate() {
            let yy = y + i as i32 * 94;
            c.rect(
                (x, yy - 24, 47, 47),
                14,
                if self.dark { 0xaa334963 } else { 0xccf5faff },
                0,
            );
            c.icon(notice13::icon(v), x + 23, yy, 19, blue);
            c.text(
                &trim(v["title"].as_str().unwrap_or("公告"), ((w - 85) / 18) as _),
                x + 63,
                yy - 18,
                17,
                ink,
                true,
            );
            c.text(
                &trim(
                    &rich::summary(v["body"].as_str().unwrap_or("")),
                    ((w - 78) / 15) as _,
                ),
                x + 63,
                yy + 7,
                15,
                sub,
                false,
            );
            let meta=notice13::meta(v,archive,&self.core.state["unread"]);
            c.text(&meta,x+63,yy+32,13,if v["active"]==false{sub}else{blue},false);
            c.rect((x, yy + 49, w, 1), 0, 0x74ffffff, 0);
        }
    }
    pub fn route(&mut self, id: usize) -> bool {
        if id == 181 && PORTABLE {
            self.status = "便携版不写入系统启动项".into();
            return true;
        }
        let h = self.core.owner;
        if (matches!(id,220..=226) && !upgrade_ui::release_allowed(self.core.updates())) || (id==303 && upgrade_ui::local_test(self.core.updates())){
            self.status="本地测试或未识别正式安装，不执行在线更新。".into();return true;
        }
        if self.core.hotfix_modal() { hotfix_ui::route(self,id); return true; }
        if self.panel!=0{panels14::route(self,id);return true}
        if !self.core.modal() && !self.core.busy && matches!(id,10|11|244){panels14::open(self,id);return true}
        if self.core.modal() {
            match id {
                401 => self.core.agreed = !self.core.agreed,
                402 => self.close_notice(true),
                403 => self.close_notice(false),
                195 | 196 => self.act(id),
                303 if self.core.details => self.service(id, "hotfixDetails", json!([true])), // job closes details, preserves busy safety while live hotfix HUD owns input
                5000..=8583 => {
                    if let Some(url) = rich::link(self, id) {
                        if !self.qa && msg(h, "打开外部链接", &url, true) {
                            self.service(id, "openRichLink", json!([url]))
                        }
                    }
                }
                _ => {}
            }
            return true;
        }
        if self.core.install_exit_pending {self.status="更新助手已就绪，正在等待安全退出。".into();return true;}
        let protected=match id {
            7|8|152|156..=159|215=>Some("graphics"),230=>Some("fps"),
            308=>Some(if self.core.capture{"capture"}else{"avatar"}),
            16110|16121 if self.tab==16=>Some("falcon"),
            _=>None
        };
        if let Some(reason)=protected.and_then(|key|self.maintenance(key)){
            self.open_notice(json!({"title":"功能维护中","body":reason}),true);return true;
        }
        if (16100..=16179).contains(&id) {if self.tab==16 {self.falcon_action(id);} return true;}
        if id==46 {self.go(16);return true;}
        if self.qa && id==455 {
            self.open_notice(rich::sample(4), false);
            return true;
        }
        if self.qa && id==456 {
            flyout::msg(h,"恢复完成","已恢复原版备份。游戏内已上传的内容不会改变。",false);
            return true;
        }
        if matches!(id,220..=223) && !self.release_check_enabled() {
            self.status="更新任务正在进行，请稍后再检查。".into();
            return true;
        }
        if !self.media_control_enabled(id) {
            self.status=media_ui::reason(&self.core.state).into();
            return true;
        }
        if id==250 {
            return self.route(10);
        }
        if self.qa && (450..=454).contains(&id) {
            self.open_notice(rich::sample([0, 3, 0, 1, 2][id - 450]), id >= 452);
            return true;
        }
        if (190..196).contains(&id) || (260..266).contains(&id) {
            let arch = id < 200;
            let pos = if arch {
                id - 190 + 6 * self.core.page
            } else {
                id - 260
                    + self
                        .notice_offset
                        .min(self.core.list(false).len().saturating_sub(6))
            };
            if let Some(m) = self.core.list(arch).get(pos).cloned() {
                let archived = m["hotfix"] == true || (arch && m["active"] != true);
                self.open_notice(m, archived)
            }
            return true;
        }
        match id {
            153 => {
                options(h, &PRESETS[..6], &mut self.core.main);
                return true;
            }
            154 => {
                if let Some(i) = menu(h, &["挂机画质", "540p 60", "720p 60", "900p 60"]) {
                    self.core.other = 8 - i
                }
                return true;
            }
            155 => {
                if let Some(i) = menu(
                    h,
                    &["5 秒", "10 秒", "20 秒", "30 秒", "60 秒", "自定义间隔…"],
                ) {
                    if let Some(seconds) = [5, 10, 20, 30, 60]
                        .get(i)
                        .copied()
                        .or_else(|| flyout::interval(h))
                    {
                        self.core.delay = seconds
                    }
                }
                return true;
            }
            150 => {
                if let Some(i) = menu(h, &["分步确认", "自动启动"]) {
                    self.flags[0] = i == 1;
                }
                return true;
            }
            151 => {
                if let Some(i) = menu(h, &["0", "1", "2", "3"]) {
                    self.count = i;
                }
                self.go(1);
                return true;
            }
            300 => {
                self.core.developer = !self.core.developer;
                self.tool_scroll = 0;
                self.go(6);
                self.surface = None;
                return true;
            }
            302 => {
                self.scroll=0;
                self.core.details = true;
                return true;
            }
            307 => {
                if let Some(i) = menu(h, &["头像", "主页 / 营地"]) {
                    self.core.capture = i == 1;
                }
                return true;
            }
            266 => {
                self.core.page = self.core.page.saturating_sub(1);
                return true;
            }
            267 => {
                if 6 * (1 + self.core.page) < self.core.list(true).len() {
                    self.core.page += 1
                }
                return true;
            }
            170..=173 => {
                if self.media != id - 170 {
                    if media_ui::stoppable() && self.media == 2 {
                        let _ = call("media", json!(["cancelWait", {}]), &self.core.root());
                    }
                    if self.core.busy {self.status="请先完成或停止当前素材任务".into();return true;}
                    self.switch_media_kind(id-170);
                }
                return true;
            }
            1..=5 | 12 | 14 | 30..=38 | 20..=24 | 100..=108 | 160..=163 | 199 => return false,
            _ => {}
        }
        if self.qa && id == 237 && self.media == 1 && media_ui::confirm_write(h, self.media) {
            let choice = flyout::wait_choice(h);
            self.status = match choice {
                Some(3) => "只读演示 · 帮我关闭游戏（未结束任何进程）",
                Some(0) => "只读演示 · 后台等待",
                _ => "只读演示 · 停止等待",
            }
            .into();
            return true;
        }
        if self.qa && id == 237 && self.media == 1 {
            return true;
        }
        if self.qa && id == 237 && self.media == 2 {
            flyout::msg(h,"等待下一段新录像？","启动器会备份现有录像，临时切换录像目录。\n\n请在 15 分钟内进入游戏相册，用「智能成片」录制一段新视频。替换完成后，请在游戏内确认预览再上传。\n\n只读演示 · Documents\\Record\\Record",true);
            return true;
        }
        if self.qa && id == 237 {
            if self.media != 2 && media_ui::confirm_write(h, self.media) {
                if self.media == 0 {
                    flyout::msg(h,"请进入游戏拍照","头像脚本已就绪。请在 15 分钟内进入游戏，拍一张新照片。等启动器提示已替换后再上传。",false);
                }
                self.media_done(&json!({"kind":KINDS[self.media]}));
            }
            return true;
        }
        if self.qa && id != 236 && id != 235 && !matches!(id, 224..=226 | 245 | 247..=249) {
            if matches!(id, 6..=9 | 180 | 181) {
                return false;
            }
            if (310..=314).contains(&id) {
                self.core.state["boot"]["update"]["cnbThreads"] = json!(1u32 << (id - 310));
                return true;
            }
            if (315..=317).contains(&id) {
                self.core.state["boot"]["update"]["noticeMode"] =
                    json!(["daily", "never", "always"][id - 315]);
                return true;
            }
            if id == 303 {
                self.core.details = true;
                return true;
            }
            self.status = "隔离测试 · 已阻止外部操作".into();
            return true;
        }
        if self.core.busy {
            self.status = "请等待当前任务完成".into();
            if matches!(id, 242 | 237) && media_ui::stoppable() {
                let _ = call("media", json!(["cancelWait", {}]), &self.core.root());
            }
            return true;
        }
        let root = self.core.root();
        let p = self.p;
        let perf = self.perf;
        let k = KINDS[self.media];
        let selected = if self.core.capture { "photo" } else { "avatar" };
        let confirm = |s: &str| msg(h, "明日之后画质启动器", &format!("{s}\n\n{root}"), true);
        let range = ["day", "week", "month", "total"][self.period];
        match id {
            6 => self.job(id, move |_| {
                Ok(business::handle(
                    "performance",
                    if perf { "false" } else { "true" },
                )?)
            }),
            7 | 8 => {
                if confirm(&format!(
                    "{} · {}？",
                    PRESETS[p],
                    if id == 7 {
                        "仅应用"
                    } else {
                        "应用并启动"
                    }
                )) {
                    self.job(id, move |r| change(r, "apply", p, id == 8, perf, 10))
                }
            }
            9 => self.job(id, |_| Ok(business::handle("read", "")?)),
            13 => self.job(id, |_| {
                monitor::refresh();
                Ok(V::Null)
            }),

            152 | 156..=159 => {
                let (main, idle, delay, count, auto) = (
                    self.core.main,
                    self.core.other,
                    self.core.delay,
                    self.count,
                    self.flags[0],
                );
                let plan = launch_plan(id, main, idle, count);
                if plan.is_empty() {
                    self.status = "该窗口不在当前多开方案中".into();
                    return true;
                }
                let wait = if auto {
                    format!("等待 {delay} 秒")
                } else {
                    "等待你确认".into()
                };
                let accepted = if id == 152 {
                    msg(h,"启动多开方案",&format!("将启动 1 个主号（{}）和 {count} 个小号（{}）。\n每个窗口之间将{wait}。",PRESETS[main],if idle==8{"挂机画质"}else{PRESETS[idle]}),true)
                } else {
                    confirm("应用预设并启动所选实例？")
                };
                if accepted {
                    let tx = self.core.tx.clone();
                    self.job(id,move |r|{
                        struct Guard;
                        impl Drop for Guard{fn drop(&mut self){profiles::plan(false)}}
                        profiles::plan(true);
                        let _guard=Guard;
                        let total=plan.len();
                        let progress=|text:String|{let _=tx.send((994,Ok(json!(text))));};
                        for (i,(preset,role)) in plan.into_iter().enumerate(){
                            if i>0{
                                if auto{
                                    for seconds in (1..=delay).rev(){
                                        progress(format!("窗口 {i} 已确认，{seconds} 秒后继续"));
                                        std::thread::sleep(std::time::Duration::from_secs(1));
                                    }
                                }else if !msg(h,&format!("窗口 {i} 已确认"),&format!("请确认当前窗口画质显示正确，再继续写入 {preset} 并启动下一个窗口。"),true){
                                    return Ok(json!({"text":format!("已停止后续多开，已发送 {i}/{total} 个启动请求")}))
                                }
                            }
                            progress(format!("正在启动窗口 {}/{total} · {preset}",i+1));
                            progress(format!("窗口 {}/{total} · {preset} · 等待客户端和调度确认",i+1));
                            let v=profiles::dispatch(&json!({"op":"apply","preset":preset,"root":r,"launch":true,"role":role,"perf":perf,"waitClient":true})).map_err(|e|format!("窗口 {} 未完成确认，已停止后续多开。{e}",i+1))?;
                            progress(format!("窗口 {} 已确认，客户端 PID {}",i+1,v["pid"]));
                        }
                        Ok(json!({"text":format!("已确认 {total} 个游戏窗口及调度状态")}))
                    })
                }
            }
            164 => {if let Some(path)=choose_csv(h,range){self.service(id,"exportHistory",json!([range,path]));}else{self.status="已取消导出".into();}},
            165 => self.service(id, "openHistoryFolder", json!([])),
            167 => {if let Some(path)=choose_history(h){if msg(h,"导入旧版启动记录",&format!("合并以下文件的启动记录？旧文件不会更改，合并前会备份当前记录。\n{}",path.display()),true){self.service(id,"importLegacyHistory",json!([path]));}}},
            166 => self.job(id, |_| {
                let b = monitor::dispatch("state".into(), 0)?["enabled"] != true;
                Ok(monitor::dispatch("record".into(), b as u64)?)
            }),
            180..=182 => {
                let key = ["minimizeToTray", "autoStart", "lanEnabled"][id - 180];
                let val = if id == 182 {
                    self.core.bg()["server"]["enabled"] != true
                } else {
                    self.core.bg()[key] != true
                };
                if id == 180
                    || confirm(&format!(
                        "确认{}{}？",
                        if val { "开启" } else { "关闭" },
                        if id == 181 {
                            "随系统启动"
                        } else {
                            "局域网只读服务"
                        }
                    ))
                {
                    self.service(id, "setBackgroundOption", json!([key, val]))
                }
            }
            186 | 187 => {
                let server = &self.core.bg()["server"];
                let t = server[if id == 186 { "url" } else { "pairingCode" }]
                    .as_str()
                    .unwrap_or("");
                if id==187 && (t.is_empty() || server["pairingExpiresAt"].as_u64().unwrap_or(0)<=business::now()) {self.status="配对码不可用，请刷新".into();return true}
                if server["running"] == true && !t.is_empty() {
                    self.status = if copy_text(h, t) {
                        "已复制"
                    } else {
                        "无法写入剪贴板"
                    }
                    .into()
                }
            }
            188 => {
                if let Some(devices) = self.core.bg()["server"]["devices"].as_array() {
                    let labels: Vec<_> = devices
                        .iter()
                        .map(|it| {
                            format!("{} · {} · 最近访问 {} · {}",backend::trim(it["name"].as_str().unwrap_or("设备"),15),it["address"].as_str().unwrap_or("未知地址"),it["lastSeenAt"].as_i64().and_then(chrono::DateTime::from_timestamp_millis).map(|t|t.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string()).unwrap_or_default(),it["id"])
                        })
                        .collect();
                    if !labels.is_empty() {
                        if let Some(i) =
                            menu(h, &labels.iter().map(String::as_str).collect::<Vec<_>>())
                        {
                            if msg(h, "撤销设备？", &labels[i], true) {
                                self.service(id, "revokeRemoteDevice", json!([devices[i]["id"]]))
                            }
                        }
                    }
                }
            }
            183 => self.service(id, "rotatePairingCode", json!([])),
            184 => {
                if confirm("撤销所有配对设备？") {
                    self.service(id, "revokeAllRemoteDevices", json!([]))
                }
            }
            185 => self.service(id, "openRemotePage", json!([])),
            214=>{
                let mut logs=vec![crate::runtime_dir().join(format!("{}.log",std::process::id()))];
                if let Some(dir)=profiles::installed_data(){logs.push(dir.join("logs/LifeAfterLauncher.log"))}
                if !root.is_empty(){logs.push(PathBuf::from(&root).join("Documents/configs/launcher_data/LifeAfterLauncher.log"))}
                logs.retain(|p|p.is_file());
                let list=logs.iter().map(|p|p.display().to_string()).collect::<Vec<_>>();
                if logs.is_empty(){self.status="未找到可读取的运行日志".into()}
                else if let Some(i)=menu(h,&list.iter().map(String::as_str).collect::<Vec<_>>()){
                    let path=logs[i].clone();
                    self.job(214,move |_|{Command::new("notepad.exe").arg(path).spawn()?;Ok(json!({"text":"已打开运行日志"}))})
                }
            }
            210..=215 => {
                let op = if id==212 {
                    match menu(h,&["仅归档，保留首次与最近三份","清理 V5 普通备份，释放磁盘空间"]){
                        Some(0)=>"archive",Some(1)=>"clean",_=>return true
                    }
                }else{["restore","factory","archive","folder","log","scale"][id-210]};
                let scale = self.core.scale;
                if id == 213
                    || id == 214
                    || (if id <= 211 {
                        msg(
                            h,
                            "恢复配置",
                            "配置文件将被替换，当前文件会先自动备份。",
                            true,
                        )
                    } else {
                        confirm(if op=="clean" {
                            "永久删除本包体的 V5 普通备份和归档（保留首次恢复点）。不删除任何旧版、FPS、媒体或待恢复备份。此操作不可撤销。"
                        } else if id == 212 {
                            "归档普通备份，保留首次与最近三份。"
                        } else {
                            "确认应用跳字缩放？"
                        })
                    })
                {
                    self.job(id, move |r| change(r, op, p, false, perf, scale))
                }
            }
            216=>{if let Some(v)=flyout::scale_value(h,self.core.scale){self.core.scale=v;}}
            220 => self.service(id, "checkForUpdates", json!([])),
            221 => {
                if let Some(i) = menu(
                    h,
                    &["仅启动时", "启动时及每天", "启动时及每周", "启动时及每月"],
                ) {
                    self.service(
                        id,
                        "setUpdateFrequency",
                        json!([(["startup", "daily", "weekly", "monthly"][i])]),
                    )
                }
            }
            222 => {
                if let Some(i) = menu(h, &["自动选择", "CNB 国内 CDN", "GitHub", "Gitee","导入 4.1 安装版的更新设置…"]) {
                    if i==4 {
                        if confirm("用 4.1 安装版的检查频率、下载源和 CNB 线程数替换当前三项设置？不会导入账号、授权设备或免责声明。") {
                            self.service(id,"importLegacyUpdatePrefs",json!([]));
                        }
                        return true;
                    }
                    self.service(
                        id,
                        "setUpdateSource",
                        json!([(["auto", "cnb", "github", "gitee"][i])]),
                    )
                }
            }
            223 => {
                hub::online::probe_routes();
                self.status = "正在检测下载线路…".into()
            }
            224 => {
                let v=self.core.updates().clone();
                if let Some(stamp)=hub::online::release_stamp(&v){
                    self.core.last_release_prompt=stamp;
                    self.release_offer(&v,false);
                }
            }
            268 if self.tab==7=>{
                let notes=self.core.updates()["releaseNotes"].as_str().unwrap_or("暂无版本说明。");
                self.open_notice(json!({"title":"版本说明","body":format!("[rich]\n{}",notes.trim_start_matches("[rich]"))}),true);
            }
            230..=233 => {
                if id==230 && !self.qa {
                    if let Err(e)=hub::online::require_current(){msg(h,"需要安全更新",&e.to_string(),false);return true}
                    if let Some(m)=hub::online::pending_terms(){self.open_notice(m,false);self.resume_fps=true;return true}
                }
                let op = [
                    "applyNativeFps",
                    "restoreNativeFps",
                    "repairNativeFpsStartup",
                    "openNativeFpsBackups",
                ][id - 230];
                if id == 233
                    || confirm(match id {
                        230=>"请先退出游戏。启用会备份并修改游戏包体，存在处罚风险。确认启用游戏内高帧档位？",
                        231=>"请先退出游戏。恢复前会先备份，使用新增帧率档位的配置将切回 120 帧。确认恢复官方帧率？",
                        _=>"请先退出游戏。启动修复将检查帧率配置，必要时备份并恢复官方模块，新增档位将切回 120 帧。确认修复？"
                    })
                {
                    self.job(id, move |r| {
                        if id == 230 && data("getFpsConsent", json!([]), &r)["accepted"] != true {
                            return Err("请先阅读并接受游戏内帧率使用提示".into());
                        }
                        call(op, json!([]), &r)
                    })
                }
            }
            234 => self.job(id, |r| {
                let status = profiles::dispatch(&json!({"op":"status","root":r}))?;
                Ok(json!({"text":status["data"]["message"]}))
            }),
            226 => {
                if let Some(path)=upgrade_ui::manual_file(self.core.updates()).map(str::to_owned) {
                    self.open_notice(json!({"title":if self.core.updates()["installKind"]=="portable"{"已校验便携更新包位置"}else{"已校验安装包位置"},"body":format!("尚未更新当前程序。请按需要手动处理。\n{path}")}),true);
                }
            },
            225 => {
                let v=self.core.updates().clone();
                if let Some(stamp)=hub::online::release_stamp(&v) {
                    self.core.last_release_prompt=stamp;
                    self.release_offer(&v,true)
                }
            },
            235 => {}
            247..=249 => {
                if self.core.upload.is_object() {
                    self.core.upload["mode"] = json!(["fit", "fill", "wide"][id - 247]);
                    self.core.upload["panX"] = json!(0.5);
                    self.core.upload["panY"] = json!(0.5);
                    self.core.edits = 100;
                }
            }
            245 => {
                self.core.edits = 100;
                if self.core.upload.is_object() {
                    if self.media==2 {
                        if let Some(s)=self.core.upload["path"].as_str(){
                            let path=PathBuf::from(s);let duration=if path.extension().is_some_and(|s|s.eq_ignore_ascii_case("mp4")){0.}else{-15.};
                            self.job(236,move|r|prepare_at(path,"video",&r,100,(0.,duration),0.5,0.5,"fill",false));
                        }
                        return true;
                    }
                    self.core.upload["mode"]=json!(if self.media==3{"fit"}else{"fill"});
                    self.core.upload["panX"] = json!(0.5);
                    self.core.upload["panY"] = json!(0.5);
                }
            }
            236 => {
                let path = self.dropped.take().or_else(|| pick(h, k == "video"));
                if let Some(path) = path {
                    let ext = path
                        .extension()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_ascii_lowercase();
                    if !(if k == "video" {
                        matches!(ext.as_str(), "mp4" | "mov" | "m4v")
                    } else {
                        matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp")
                    }) {
                        self.status = "素材格式与当前分类不匹配".into();
                        return true;
                    }
                    let clip = if k == "video" {
                        let Some(range)=choose_clip(h,&path) else{return true;};
                        range
                    } else {
                        (0., 0.)
                    };
                    self.core.edits = 100;
                    self.core.upload = V::Null;
                    self.job(236, move |r| {
                        if k == "video" {
                            prepare_at(path, k, &r, 100, clip, 0.5, 0.5, "fill", false)
                        } else {
                            prepare(path, k, &r, 100, 0)
                        }
                    });
                    self.status = if k == "video" {
                        "正在解码视频… 正在准备首帧预览，请稍候"
                    } else {
                        "正在准备素材…"
                    }
                    .into()
                }
            }
            237 | 243 => {
                if self.core.upload["id"].is_null() {
                    self.status = "请先选择素材".into()
                } else if k == "video" || media_ui::confirm_write(h, self.media) {
                    let asset = self.core.upload.clone();
                    let zoom = self.core.edits;
                    self.job(237,move|r|{
                        let mut v=prepared_request(asset,zoom,&r)?;
                        v["waitForNew"]=json!(id==237 && matches!(k,"avatar"|"video"));
                        if k=="video"{
                            let d=call("media",json!(["videoTarget",v]),&r)?;
                            let (title,body)=if id==237{
                                ("等待下一段新录像？","启动器会备份现有录像，临时切换录像目录。\n\n请在 15 分钟内进入游戏相册，用「智能成片」录制一段新视频。替换完成后，请在游戏内确认预览再上传。")
                            }else{("替换这段本地录像？","启动器会先备份下方录像，再用所选视频替换它。你可以在「媒体备份」中恢复原录像。")};
                            if !msg(h,title,&format!("{body}\n\n{}",d["data"]["path"].as_str().unwrap_or("")),true){
                                return Ok(json!({"text":"已取消替换。"}))
                            }
                            v["videoToken"]=d["data"]["token"].clone()
                        }
                        let result=call("media",json!(["apply",v]),&r);
                        media_ui::phase("");
                        result
                    })
                }
            }
            238 | 240 => {
                let rows = data("media", json!(["list", {}]), &root);
                let Some(rows) = rows.as_array() else {
                    msg(
                        h,
                        "个性化任务已停止",
                        rows["error"].as_str().unwrap_or("无法读取媒体备份"),
                        false,
                    );
                    return true;
                };
                let mut choices: Vec<_> = rows
                    .iter()
                    .filter(|row| id == 240 || row["kind"] == k)
                    .collect();
                choices.sort_by_key(|row| std::cmp::Reverse(row["time"].as_u64()));
                if choices.is_empty() {
                    msg(h, "媒体备份", "当前安装没有待恢复的媒体。", false);
                    return true;
                }
                let labels: Vec<_> = choices
                    .iter()
                    .map(|row| {
                        let i = KINDS.iter().position(|k| row["kind"] == *k).unwrap_or(0);
                        let note = if row["copies"] == 3 {
                            "（三处同步）"
                        } else if row["paired"] == true {
                            "（含关联副本）"
                        } else if i == 1 || i == 3 {
                            "（旧版单文件，请先恢复）"
                        } else {
                            ""
                        };
                        format!(
                            "{} · {}{} · {}",
                            media_ui::NAMES[i],
                            row["file"].as_str().unwrap_or(""),
                            note,
                            row["time"]
                        )
                    })
                    .collect();
                let Some(idx) = menu(h, &labels.iter().map(String::as_str).collect::<Vec<_>>())
                else {
                    return true;
                };
                let Some(row) = choices.get(idx).copied() else {
                    return true;
                };
                let mut opts = vec!["恢复备份"];
                if row["kind"] != "video" {
                    opts.push(if row["kind"] == "camp" {
                        "已更新，恢复原版"
                    } else {
                        "已上传"
                    })
                }
                match menu(h, &opts) {
                    Some(1) => self.restore_media(row.clone()),
                    Some(0)
                        if msg(
                            h,
                            "恢复本地备份？",
                            "将恢复写入前的文件。游戏内已提交的内容会保留。",
                            true,
                        ) =>
                    {
                        self.restore_media(row.clone())
                    }
                    _ => {}
                }
            }
            253=>{
                self.playback=None;
                let file=self.core.upload["path"].as_str().map(PathBuf::from).filter(|p|p.is_file()).or_else(||pick(h,true));
                if let Some(path)=file {
                    let dark=self.dark;
                    self.job(236,move|root|{
                        let Some(result)=editor15::launch(path,dark,&root)? else{return Ok(json!({"text":"已关闭剪辑器，未更改主页素材。"}))};
                        let mut v=prepare_at(result,"video",&root,100,(0.,0.),0.5,0.5,"fill",false)?;
                        v["data"]["name"]=json!("剪辑成片.mp4");
                        Ok(v)
                    });
                    self.status="剪辑器已打开，完成后可将成片带回此页。".into();
                }
            }
            254=>self.seek_video(0.),
            251 => {
                self.playback=None;
                if let Some(s)=self.core.upload["path"].as_str(){
                    let path=PathBuf::from(s);
                    if let Some(clip)=choose_clip(h,&path){self.job(236,move|r|prepare_at(path,"video",&r,100,clip,0.5,0.5,"fill",false));}
                }
            }
            252 => {
                // Only a generated, validated local MP4 is playable; never open the source string/URL.
                if let Some(s)=self.core.upload["id"].as_str() {
                    if let Ok(id)=uuid::Uuid::parse_str(s){
                        let p=business::folder().join("media").join(format!("{id}-video.mp4"));
                        if p.is_file() {
                            if let Some(v)=self.playback.as_mut(){v.paused=!v.paused;}
                            else{
                                match playback14::Preview::open(id,&p){
                                    Ok(player)=>{self.playback=Some(player);unsafe{SetTimer(h as HWND,1414,50,None);}}
                                    Err(e)=>self.status=format!("内嵌播放失败，{e}"),
                                }
                            }
                        } else {self.status="预览副本不存在，请重新选择素材".into();}
                    }
                }
            }
            239 => {
                if self.core.upload["id"].is_null(){self.status="请先选择素材".into();return true;}
                let Some(output)=choose_export(h,k=="video") else {self.status="已取消另存".into();return true;};
                let asset = self.core.upload.clone();
                let zoom = self.core.edits;
                self.job(id, move |r| {
                    let mut v = prepared_request(asset, zoom, &r)?;
                    v["output"]=json!(output);
                    call("media", json!(["exportAsset", v]), &r)
                })
            }
            303 => self.service(id, "hotfixDetails", json!([true])),
            310..=314 => self.service(id, "setCnbThreads", json!([1u32 << (id - 310)])),
            315..=317 => self.service(
                id,
                "noticeMode",
                json!([(["daily", "never", "always"][id - 315])]),
            ),
            308|309 if !self.media_control_enabled(id)=>{self.status=self.patch_controls().2.into();}
            308 => {
                if let Some(auth) = crate::shell::confirm_phrase(
                    h,
                    if self.core.capture {
                        "主页照片与营地名片"
                    } else {
                        "头像"
                    },
                ) {
                    self.service(id,"media",json!(["patchApply",{"expectedRoot":root,"kind":selected,"authorization":auth}]))
                }
            }
            309 => {
                if msg(
                    h,
                    "手动还原脚本？",
                    "请先退出游戏客户端和官方启动器。手动操作只修改所选脚本，不处理媒体文件。",
                    true,
                ) {
                    self.service(
                        id,
                        "media",
                        json!(["patchRestore",{"expectedRoot":root,"kind":selected}]),
                    )
                }
            }
            _ => return false,
        }
        true
    }
}

pub(crate) fn copy_text(h: isize, s: &str) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(h: isize) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(format: u32, mem: isize) -> isize;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(flags: u32, len: usize) -> isize;
        fn GlobalLock(mem: isize) -> *mut u16;
        fn GlobalUnlock(mem: isize) -> i32;
        fn GlobalFree(mem: isize) -> isize;
    }
    unsafe {
        let text = wide(s);
        let m = GlobalAlloc(2, text.len() * 2);
        if m == 0 {
            return false;
        }
        let p = GlobalLock(m);
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
            GlobalUnlock(m);
            if OpenClipboard(h) != 0 {
                let ok = EmptyClipboard() != 0 && SetClipboardData(13, m) != 0;
                CloseClipboard();
                if ok {
                    return true;
                }
            }
        }
        GlobalFree(m);
        false
    }
}

fn launch_plan(
    id: usize,
    main: usize,
    idle: usize,
    count: usize,
) -> Vec<(&'static str, &'static str)> {
    (0..=count)
        .filter(|&i| id == 152 || id == 156 + i)
        .map(|i| {
            if i == 0 {
                (PRESETS[main], "main")
            } else {
                (PRESETS[idle], "idle")
            }
        })
        .collect()
}
#[test]
fn launch_order() {
    for main in 0..6 {
        for idle in 5..9 {
            for count in 0..=3 {
                let all = launch_plan(152, main, idle, count);
                assert_eq!(all.len(), count + 1);
                assert_eq!(all[0], (PRESETS[main], "main"));
                for i in 1..=count {
                    assert_eq!(all[i], (PRESETS[idle], "idle"))
                }
                for i in 0..4 {
                    assert_eq!(
                        launch_plan(156 + i, main, idle, count),
                        all.get(i).into_iter().copied().collect::<Vec<_>>()
                    )
                }
            }
        }
    }
}
