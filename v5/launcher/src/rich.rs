use super::*;
use crate::views::Ui;
use regex::Regex;
use std::sync::LazyLock;
pub const EXAMPLES:[(&str,&str);3]=[
("画质预设与备份说明","[rich]\n## 先检查预设，再启动游戏\n> info **仅应用** 会保存画质设置，不会启动游戏。\n1. 在启动页选择 [color=accent]超极致画质[/color]，再点击 **仅应用**。\n2. 点击 __读取当前__，确认分辨率和帧率上限。\n---\n> success 已保留原始备份，可在工具页查看。\n> warn 游戏更新后，请先确认 *官方版本* 能正常启动。\n[font=mono]2560 x 1440[/font]   [size=20]120 FPS[/size]   [color=#0078d4]高清画质[/color]\n[查看项目说明](https://github.com/chincika/lifeafter-graphics-launcher)\n![启动器图标](assets/app-icon.png)"),
("长公告与滚动测试","[rich]\n## 更新前的准备\n1. 完成游戏更新，关闭游戏及更新器。\n2. 核对当前安装目录。\n3. 检查启动器中的备份状态。\n> info 切换安装目录时，请核对对应游戏版本。\n## 画质与调度\n- 主号可以使用较高的画质预设。\n- 小号可单独设置画质和处理器调度。\n- 等待游戏完全启动后，再打开下一个实例。\n---\n## 个性化素材\n准备 [font=serif]头像、主页照片、视频和营地名片[/font]。\n应用素材之前请先确认游戏已经退出。长公告需要在不同分辨率下正确换行，不能让标题栏、返回入口或底部按钮跟随正文移出画面。这里增加一段说明，检查长行的连续显示和滚动效果。\n> warn 请保留原版文件和备份。\n## 完成检查\n> success 已到达长公告末尾。"),
("普通文本公告","此条公告没有富文本标记。\n**星号**、__下划线__ 和 [color=warn]颜色标签[/color] 应按原文显示。\n<示例> 不会被当成 HTML 执行。")];
static TOK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\*\*([^*\n]+)\*\*|\*([^*\n]+)\*|__([^_\n]+)__|\[(color|size|font)=([a-zA-Z0-9#-]+)\]([^\[\]\n]+)\[/(color|size|font)\]|(!?)\[([^\]\n]{1,100})\]\(([^()\s]{1,2048})\)|:icon-([a-z]+):").unwrap()
});
static ASSET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^assets/[a-zA-Z0-9_-]+\.(png|jpe?g|webp)$").unwrap());
#[derive(Clone, Default)]
struct Part {
    v: String,
    fmt: u8,
    size: i32,
    color: Option<u32>,
    bold: bool,
    image: bool,
    asset:String,
    link: Option<String>,
}
fn runs(s: &str, dark: bool) -> Vec<Part> {
    let mut out = vec![];
    let mut start = 0;
    let plain = |v: &str| Part {
        v: v.to_string(),
        ..Default::default()
    };
    for m in TOK.captures_iter(s) {
        let a = m.get(0).unwrap();
        if start < a.start() {
            out.push(plain(&s[start..a.start()]))
        }
        start = a.end();
        let mut p = plain(a.as_str());
        if let Some(v) = m.get(1) {
            p.v = v.as_str().into();
            p.bold = true
        } else if let Some(v) = m.get(2) {
            p.v = v.as_str().into();
            p.fmt = 1
        } else if let Some(v) = m.get(3) {
            p.v = v.as_str().into();
            p.fmt = 2
        } else if m.get(4).is_some() && m[4] == m[7] {
            p.v = m[6].into();
            let arg = &m[5];
            match &m[4] {
                "color" => {
                    p.color = match arg {
                        "accent" => Some(if dark { 0x78cfff } else { 0x0066ae }),
                        "warn" => Some(if dark { 0xffcb78 } else { 0x985400 }),
                        "success" => Some(if dark { 0x91ecc6 } else { 0x007b59 }),
                        v if v.len() == 7 && v.starts_with('#') => {
                            u32::from_str_radix(&v[1..], 16).ok()
                        }
                        _ => None,
                    }
                }
                "size" => {
                    if let Ok(12..=24) = arg.parse::<i32>() {
                        p.size = arg.parse::<i32>().unwrap() * 5 / 4
                    }
                }
                "font" => {
                    p.fmt = match arg {
                        "mono" => 8,
                        "serif" => 4,
                        _ => 0,
                    }
                }
                _ => {}
            }
        } else if m.get(9).is_some() {
            if &m[8] == "!" {
                if ASSET.is_match(&m[10]) {
                    p.v = m[9].into();
                    p.asset=m[10].trim_start_matches("assets/").into();
                    p.image=crate::frontend12::png(&p.asset)
                }
            } else if let Ok(url) = url::Url::parse(&m[10]) {
                if url.scheme() == "https"
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.has_host()
                {
                    p.v = format!("{}  ↗  {}", &m[9], url.host_str().unwrap());
                    p.link=Some(url.as_str().to_owned());
                    p.fmt = 2;
                    p.color = Some(if dark { 0x82d5ff } else { 0x0066ae });
                }
            }
        } else if let Some(k) = m.get(11) {
            if let Some(u) = match k.as_str() {
                "info" => Some(0xe946),
                "shield" => Some(0xea18),
                "check" => Some(0xe73e),
                "layers" => Some(0xe81e),
                "refresh" => Some(0xe72c),
                _ => None,
            } {
                p.v = char::from_u32(u).unwrap().to_string()
            }
        }
        out.push(p)
    }
    if start < s.len() {
        out.push(plain(&s[start..]))
    }
    out
}
fn split(s: &str) -> (bool, &str) {
    s.strip_prefix("[rich]\r\n")
        .or_else(|| s.strip_prefix("[rich]\n"))
        .map_or((false, s), |v| (true, v))
}
pub fn summary(s: &str) -> String {
    let (rich, s) = split(s);
    let first = s.lines().next().unwrap_or("");
    if !rich {
        return first.into();
    }
    runs(first.trim_start_matches("## "), false)
        .into_iter()
        .map(|p| p.v)
        .collect()
}
#[derive(Default)]
struct Row {
    kind: usize,
    block: usize,
    parts: Vec<(i32, Part)>,
}
fn advance(p:&Part,c:char)->i32 {
    let n=p.size;
    let ratio=if c==' ' && p.fmt&8==0 {34} else if p.fmt&8!=0 && c.is_ascii() {62} else if matches!(c,'m'|'w'|'M'|'W'|'@'|'%'|'&') {100} else if c.is_ascii_uppercase() {80} else if c.is_ascii() {65} else {100};
    (n*ratio+99)/100
}
fn layout(text: &str, dark: bool) -> Vec<Row> {
    let (rich, body) = split(text);
    let mut out = vec![];
    for (block,line) in body.lines().enumerate() {
        if rich && line.trim().is_empty() {
            continue;
        }
        let (kind, s) = if !rich {
            (0, line)
        } else if line == "---" {
            (5, "")
        } else {
            [
                ("## ", 1),
                ("> info ", 2),
                ("> warn ", 3),
                ("> success ", 4),
            ]
            .iter()
            .find_map(|(pre, k)| line.strip_prefix(pre).map(|s| (*k, s)))
            .unwrap_or((0, line))
        };
        let list = rich && s.starts_with("- ");
        let mut row = Row {
            kind,
            block,
            ..Default::default()
        };
        let mut x = if (2..=4).contains(&kind) { 535 } else { 483 };
        let parts = if rich {
            runs(s, dark)
        } else {
            vec![Part {
                v: s.into(),
                ..Default::default()
            }]
        };
        for mut p in parts {
            if p.size == 0 {
                p.size = if kind == 1 { 23 } else { 18 }
            }
            p.bold |= kind == 1;
            if p.image {
                if x+48>1090 {
                    out.push(row);
                    row=Row {kind,block,..Default::default()};
                    x=if (2..=4).contains(&kind){535}else{483};
                }
                row.parts.push((x, p));
                x += 48;
                continue;
            }
            if list && p.v.starts_with("- ") {
                p.v.replace_range(..2, "• ")
            }
            let mut run = String::new();
            let mut left = x;
            let mut chars = p.v.chars().peekable();
            while let Some(ch) = chars.next() {
                let w=advance(&p,ch);
                let reserve = if chars
                    .peek()
                    .is_some_and(|next| "。！？，、：；）】》”".contains(*next))
                {
                    p.size
                } else {
                    0
                };
                if x + w + reserve > 1090 {
                    if !run.is_empty() {
                        row.parts.push((
                            left,
                            Part {
                                v: std::mem::take(&mut run),
                                ..p.clone()
                            },
                        ))
                    }
                    out.push(row);
                    row = Row {
                        kind,
                        block,
                        ..Default::default()
                    };
                    x = if (2..=4).contains(&kind) { 535 } else { 483 };
                    left = x;
                }
                x += w;
                run.push(ch)
            }
            if !run.is_empty() {
                row.parts.push((left, Part { v: run, ..p }))
            }
        }
        out.push(row)
    }
    out
}
const VISIBLE: usize = 14;
fn row_gap(r:&Row)->bool{r.kind==0 && r.parts.is_empty()}
fn row_height(r:&Row)->i32{if row_gap(r){22}else{45}}
fn row_offset(rows:&[Row],start:usize,count:usize)->i32{
    rows.iter().skip(start).take(count).map(row_height).sum()
}
fn visible_height(rows:&[Row])->i32{
    let n=VISIBLE.min(rows.len());
    if n==0{return 0;}
    rows.windows(n).map(|w|w.iter().map(row_height).sum()).max().unwrap_or(0)
}
fn banner_runs(rows: &[Row], scroll: usize) -> Vec<(usize, usize, usize)> {
    let shown: Vec<_> = rows.iter().skip(scroll).take(VISIBLE).collect();
    let mut groups = vec![];
    let mut i=0;
    while i < shown.len() {
        let r=shown[i];
        if !(2..=4).contains(&r.kind) { i+=1; continue; }
        let mut end=i+1;
        while end<shown.len() && shown[end].kind==r.kind && shown[end].block==r.block { end+=1; }
        groups.push((i,end-i,r.kind));
        i=end;
    }
    groups
}

#[cfg(test)]
fn limit(i: usize) -> usize {
    layout(EXAMPLES[i].1, false).len().saturating_sub(VISIBLE)
}
pub fn sample(i: usize) -> V {
    if i == 4 {
        return json!({"title":"4.0版本更新公告","type":"notice","body":"[rich]\n## 明日之后画质启动器 4.0\n[color=accent]把喜欢的画面带进游戏。[/color]\n感谢大家一直以来的支持与陪伴！本次 4.0 版本正式推出全新的个性化功能，同时对热更新体验和界面进行了优化。\n---\n## 一、全新个性化功能\n现在，你可以自由定制以下内容：\n- **自定义头像**\n- **自定义主页照片**\n- **自定义主页视频**\n- **自定义营地名片**\n图片支持自由缩放与构图，视频支持保留原片或选段转码。\n> info 首次使用主页视频功能，请先在游戏相册中使用「智能成片」录制一次。"});
    }

    if i == 3 {
        return json!({"title":"风险告知","body":"本功能会修改本地游戏配置，请先退出游戏并确认已备份。","type":"disclaimer"});
    }
    let (t, b) = EXAMPLES[i];
    json!({"title":t,"body":if i==0{b.lines().take(8).collect::<Vec<_>>().join("\n")}else{b.into()},"type":"notice"})
}
fn lengths(v: &V) -> (i32, i32, usize) {
    let rows=layout(v["body"].as_str().unwrap_or(""),false);
    let n=rows.len();
    let h=if v["type"]=="disclaimer"{217}else{182}+visible_height(&rows);
    ((1028 - h) / 2, h, n.saturating_sub(VISIBLE))
}
pub fn bound(a: &App) -> usize {
    if a.core.details {hotfix_ui::details_bound(&a.core.state["hot"])} else {a.core.popup.as_ref().map_or(0, |v| lengths(v).2)}
}
pub fn hit(a: &App, x: i32, y: i32) -> usize {
    if a.core.hotfix_modal() { return hotfix_ui::hit(&a.core.hf,x,y); }
    if a.panel!=0{return panels14::hit(a,x,y)}
    if a.core.details {return hotfix_ui::details_hit(a,x,y);}
    let Some(v) = &a.core.popup else { return 0 };
    let (top, h, _) = lengths(v);
    let bottom = top + h;
    if (bottom - 76..bottom - 31).contains(&y) {
        if a.core.archive {
            return if (990..1120).contains(&x) { 403 } else { 0 };
        }
        if (482..793).contains(&x) {
            return 403;
        }
        if (808..1119).contains(&x) {
            return 402;
        }
    }
    if !a.core.archive
        && v["type"] == "disclaimer"
        && (482..1119).contains(&x)
        && (bottom - 120..bottom - 78).contains(&y)
    {
        return 401;
    }
    if (482..1107).contains(&x) && y >= top + 77 && y < bottom - 95 {
        let rows=layout(v["body"].as_str().unwrap_or(""),a.dark);
        let mut offset=0;
        for (i,row) in rows.iter().skip(a.scroll).take(VISIBLE).enumerate(){
            let start=top+77+offset;
            let ht=row_height(row);
            if !row_gap(row) && (start..start+ht).contains(&y){
                if let Some(part)=link_part_at(row,x,y-(top+99+offset)){
                    return 5000+i*256+part;
                }
                break;
            }
            offset+=ht;
        }
    }
    0
}
fn link_part_at(row:&Row,x:i32,dy:i32)->Option<usize> {
    row.parts.iter().enumerate().find(|(i,(left,p))| {
        *i<256 && p.link.is_some() && dy.abs()<=p.size && x>=*left
            && x < *left+p.v.chars().map(|c|advance(p,c)).sum::<i32>()
    }).map(|(i,_)|i)
}
pub fn link(a: &App, id: usize) -> Option<String> {
    let slot=id.checked_sub(5000)?;
    if slot>=VISIBLE*256 {return None;}
    let body=a.core.popup.as_ref()?["body"].as_str()?;
    let rows=layout(body,a.dark);
    rows.get(a.scroll+slot/256)?.parts.get(slot%256)?.1.link.clone()
}
pub fn focus_next(a:&mut App,reverse:bool){
    let Some(v)=a.core.popup.as_ref() else{return};
    let mut items=Vec::new();
    for (i,row) in layout(v["body"].as_str().unwrap_or(""),a.dark).iter().skip(a.scroll).take(VISIBLE).enumerate(){
        for (j,(_,p)) in row.parts.iter().take(256).enumerate(){if p.link.is_some(){items.push(5000+i*256+j)}}
    }
    if !a.core.archive && v["type"]=="disclaimer"{items.push(401)}
    items.push(403);
    if !a.core.archive{items.push(402)}
    if reverse {items.reverse()}
    let index=items.iter().position(|&n|n==a.notice_focus).map_or(0,|i|(i+1)%items.len());
    a.notice_focus=items[index];
}
pub unsafe fn popup(f: &Bitmap, a: &App) {
    let small = Bitmap::new(f.dc, (f.w / 8).max(1), (f.h / 8).max(1));
    for (src, dst) in [(f, &small), (&small, f)] {
        SetStretchBltMode(dst.dc, HALFTONE);
        StretchBlt(
            dst.dc, 0, 0, dst.w, dst.h, src.dc, 0, 0, src.w, src.h, SRCCOPY,
        );
    }
    let mut c = Canvas::new(f);
    let dark = a.dark;
    let mut u = Ui {
        c: &mut c,
        ink: if dark { 0xf4f7fb } else { 0x191d22 },
        sub: if dark { 0xbecddd } else { 0x405063 },
        blue: if dark { 0x77ccff } else { 0x0066ae },
        bg: if dark { 0x99445d78 } else { 0x55f5faff },
        line: if dark { 0x80ffffff } else { 0x95586b7b },
        dark,
    };
    u.c.rect(
        (0, 0, 1600, 1025),
        0,
        if dark { 0x60091a28 } else { 0x23091828 },
        0,
    );
    if a.core.hotfix_modal() { hotfix_ui::paint(&mut u,&a.core.hf); c.finish();return; }
    if a.panel!=0{panels14::paint(&mut u,a);c.finish();return;}
    if a.core.details {hotfix_ui::paint_details(&mut u,a);c.finish();return;}
    let (top,h,max)=lengths(a.core.popup.as_ref().unwrap());
    for i in 1..=6 {
        u.c.rect(
            (451 - i, top + 6 - i, 700 + 2 * i, h + 2 * i),
            24 + i,
            0x05051b35,
            0,
        )
    }
    u.c.rect(
        (451, top, 700, h),
        25,
        if dark { 0xeb1e3043 } else { 0xd1deedf9 },
        0xbaffffff,
    );
    {
        let m = a.core.popup.as_ref().unwrap();
        let risk = m["type"] == "disclaimer" && !a.core.archive;
        u.c.text(
            &backend::trim(&notice13::headline(m), 24),
            482,
            top + 47,
            25,
            u.ink,
            false,
        );
        let rows = layout(m["body"].as_str().unwrap_or(""), dark);
        for (first, count, kind) in banner_runs(&rows,a.scroll) {
            let y=top+99+row_offset(&rows,a.scroll,first);
            let (bg, icon, color) = match kind {
                2 => (0x240078d4, 0xe946, u.blue),
                3 => (0x28f2a334, 0xea18, if dark { 0xffca77 } else { 0x995100 }),
                _ => (0x24009e75, 0xe73e, if dark { 0x8aeccc } else { 0x006849 }),
            };
            u.c.rect((482,y-19,622,39+45*(count as i32-1)),10,bg,0);
            u.c.icon(icon,508,y,17,color);
        }

        for (i, r) in rows.iter().skip(a.scroll).take(VISIBLE).enumerate() {
            let y=top+99+row_offset(&rows,a.scroll,i);
            if row_gap(r){continue;}
            if r.kind == 5 {
                u.hr(483, y, 622);
                continue;
            }
            for (j,(x,p)) in r.parts.iter().enumerate() {
                if p.link.is_some() && a.notice_focus==5000+i*256+j {
                    u.c.rect((*x,y+15,p.v.chars().map(|c|advance(p,c)).sum(),3),1,u.blue,0);
                }
                if p.image {
                    if !u.c.notice_image(&p.asset, *x, y-18) { u.c.text(&p.v.chars().take(2).collect::<String>(),*x,y,14,u.sub,false); }
                } else {
                    u.c.span(&p.v, *x, y, crate::flyout::fit_font(p.size,f.w,f.h,1600,1025), p.color.unwrap_or(u.ink), p.bold, p.fmt)
                }
            }
        }
        if max > 0 {
            let ht=visible_height(&rows);
            let thumb = (ht * VISIBLE as i32 / rows.len() as i32).max(20);
            u.c.rect(
                (
                    1115,
                    top + 77 + (ht - thumb) * a.scroll as i32 / max as i32,
                    5,
                    thumb,
                ),
                2,
                0x9963829f,
                0,
            );
        }
        let y = top + h - 76;
        let ring=match a.notice_focus {
            401=>Some((478,y-42,647,31)),403 if a.core.archive=>Some((986,y-4,138,52)),
            403=>Some((478,y-4,319,52)),402=>Some((804,y-4,319,52)),_=>None};
        if let Some(b)=ring{u.c.rect(b,15,0,u.blue)}
        if a.core.release_dialog!=0 {
            u.btn(482,y,311,if a.core.release_dialog==1{"稍后再说"}else{"返回更新"},false);
            u.btn(808,y,311,if a.core.release_dialog==1{upgrade_ui::offer_label(a.core.updates())}else{"确认暂缓"},true);
        } else if a.core.archive {
            u.btn(990, y, 130, "关闭", true)
        } else {
            if risk {
                u.c.rect(
                    (483, y - 36, 18, 18),
                    4,
                    if a.core.agreed { 0xff0078d4 } else { u.bg },
                    u.line,
                );
                if a.core.agreed {
                    u.c.icon(0xe73e, 492, y - 27, 14, 0xffffff)
                }
                u.t(514, y - 27, "我已阅读并同意上述风险告知");
            }
            u.btn(482, y, 311, "稍后处理", false);
            if risk && !a.core.agreed {
                u.c.rect((808, y, 311, 45), 14, 0x777090af, 0);
                u.c.center("同意并继续", (808, y, 311, 45), 16, 0xffffff, true)
            } else {
                u.btn(
                    808,
                    y,
                    311,
                    if risk {
                        "同意并继续"
                    } else {
                        "我知道了"
                    },
                    true,
                )
            }
        }
    }
    c.finish();
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrapped_notice_has_one_banner_per_source_block() {
        let text="[rich]\n> info 首次使用主页视频功能，请先在游戏相册中使用「智能成片」录制一次。请确保长句换行仍属于同一条提示。\n> info 第二条提示";
        let rows=layout(text,false);
        assert!(rows.len()>2);
        let runs=banner_runs(&rows,0);
        assert_eq!(runs.len(),2);
        assert!(runs[0].1>1);
        assert_eq!(runs[1].1,1);
        let clipped=banner_runs(&rows,1);
        assert_eq!(clipped.len(),2);
        assert_eq!(clipped[0].1,runs[0].1-1);
        assert_eq!(rows.iter().filter(|r|r.block==0).count(),runs[0].1);
    }

    #[test]
    fn wide_runs_and_inline_images_remain_inside_card() {
        let text=format!("[rich]\n> info **{}** ![icon](assets/app-icon.png)\n{}", "W".repeat(100),"w".repeat(90));
        let rows=layout(&text,false);
        assert!(rows.len()>4);
        for row in &rows {
            let mut previous=if (2..=4).contains(&row.kind){535}else{483};
            for (x,p) in &row.parts {
                assert!(*x>=previous);
                let width=if p.image {48}else{p.v.chars().map(|c|advance(p,c)).sum()};
                previous=*x+width;
                assert!(previous<=1090, "row part extends past card");
            }
        }
    }
    #[test]
    fn syntax() {
        assert_eq!(split("[rich]\r\nA"), (true, "A"));
        assert_eq!(split("**abc**"), (false, "**abc**"));
        assert_eq!(summary("[rich]\n## **更新**"), "更新");
        assert_eq!(runs("[a](http://example.org)", false)[0].fmt, 0);
        assert_eq!(runs("[a](https://bad@example.org)", false)[0].fmt, 0);
        assert_eq!(runs("[a](https://example.org)", false)[0].fmt, 2);
        assert!(!runs("![a](assets/../x.png)", false)[0].image);
        assert_eq!(
            runs("[color=#a01234]测试[/color]", false)[0].color,
            Some(0xa01234)
        );
        assert!(limit(1) > 0);
        assert!(layout(EXAMPLES[1].1, true).iter().all(|row| row
            .parts
            .first()
            .is_none_or(|(_, p)| !p.v.starts_with('。'))));
        assert_eq!(limit(0), 0);
        assert_eq!(limit(2), 0);
        assert_eq!(
            runs("[color=warn]测试[/font]", false)[0].v,
            "[color=warn]测试[/font]"
        );
    }
}

#[test]
fn links_are_hit_only_in_their_own_text_range() {
    let rows=layout("[rich]\n[a](https://a.co) plain [b](https://b.co)",false);
    let row=&rows[0];
    let links:Vec<_>=row.parts.iter().enumerate().filter(|(_,(_,p))|p.link.is_some()).collect();
    assert_eq!(links.len(),2);
    for (i,(x,_)) in &links {assert_eq!(link_part_at(row,*x+1,0),Some(*i));}
    let (_,plain)=row.parts.iter().find(|(_,p)|p.link.is_none()).unwrap();
    let plain_x=row.parts.iter().find(|(_,p)|std::ptr::eq(p,plain)).unwrap().0;
    assert_eq!(link_part_at(row,plain_x+1,0),None);
    assert_eq!(link_part_at(row,links[0].1.0+1,30),None);
    let long=layout("[rich]\n[这是特别长的链接文字，足以让它跨越不止一行，点击后仍应该打开原先的链接而不是第一行链接。继续检查换行后的文字是否保持链接。](https://example.org/long)",false);
    assert!(long.len()>1);
    assert!(long.iter().all(|r|r.parts.iter().any(|(_,p)|p.link.as_deref()==Some("https://example.org/long"))));
}
#[test]
fn plain_notice_paragraph_gaps_compact_without_shifting_link_hit(){
    let rows=layout("第一段\n\n第二段",false);
    assert_eq!(rows.len(),3);
    assert!(row_gap(&rows[1]));
    assert_eq!(visible_height(&rows),112);
    assert_eq!(row_offset(&rows,0,2),67);
    let sample=layout("[rich]\n> info 第一行\n\n> info 第二行",false);
    assert_eq!(sample.len(),2); // existing rich syntax already trims empty input lines
    assert_eq!(banner_runs(&sample,0).len(),2);
}

#[test] fn review14_notice_image_parity(){
 let images=["app-icon.png","cover.png","installed-background.png","lifeafter-logo.png","support-coffee.png"];
 let mut missing=vec![];for file in images {let s=format!("![test](assets/{file})");if !runs(&s,false).iter().any(|r|r.image){missing.push(file)}}
 assert!(missing.is_empty(),"alt only: {missing:?}");
}
#[test] fn review14_long_notice_scroll(){
 let v=json!({"type":"disclaimer","body":"字".repeat(12000)});let (_,h,last)=lengths(&v);
 let rows=layout(v["body"].as_str().unwrap(),false);
 assert_eq!(last+VISIBLE,rows.len());assert!(h<=1025);
 assert_eq!(rows.iter().flat_map(|r| &r.parts).map(|(_,p)|p.v.chars().count()).sum::<usize>(),12000);
 println!("rows={} last={last} height={h}",rows.len());
}
