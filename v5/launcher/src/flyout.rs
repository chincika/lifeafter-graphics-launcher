use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
thread_local! {pub static ANCHOR:std::cell::Cell<Option<(Box4,Option<usize>)>>=const{std::cell::Cell::new(None)};}
pub static DARK: AtomicBool = AtomicBool::new(false);
fn text_units(ch: char) -> usize {
    if ch.is_ascii() && !ch.is_ascii_uppercase() && !matches!(ch, 'm' | 'w' | '@' | '%' | '&' | '#') { 1 } else { 2 }
}
// All drawing coordinates use a logical width/height; GDI fonts normally scale
// vertically. Limit the font on narrow windows so labels never overrun cards.
pub(crate) fn fit_font(size:i32, actual_w:i32, actual_h:i32, logical_w:i32, logical_h:i32)->i32 {
    let ratio=(actual_w.max(1) as f64 * logical_h.max(1) as f64)/(actual_h.max(1) as f64 * logical_w.max(1) as f64);
    ((size as f64 * ratio.min(1.0)).floor() as i32).clamp(1,size.max(1))
}
pub fn wrap(text: &str, max: usize) -> Vec<String> {
    let max=max.max(2);
    let mut lines=vec![];
    for line in text.lines() {
        let mut width=0;
        let mut s=String::new();
        for c in line.chars() {
            let n=text_units(c);
            if width+n>max {
                if let Some(at)=s.rfind(' ').filter(|i| *i>s.len()/2) {
                    let rest=s.split_off(at+1);
                    s.truncate(at);
                    lines.push(s);
                    s=rest;
                    width=s.chars().map(text_units).sum();
                } else {
                    lines.push(std::mem::take(&mut s));
                    width=0;
                }
            }
            if width+n>max && !s.is_empty() {
                lines.push(std::mem::take(&mut s));
                width=0;
            }
            width+=n;
            s.push(c);
        }
        lines.push(s);
    }
    lines
}
fn menu_label(text:&str, max:usize)->String {
    if text.chars().map(text_units).sum::<usize>()<=max {return text.to_owned();}
    let half=(max.saturating_sub(2))/2;
    let mut head=String::new(); let mut used=0;
    for ch in text.chars() {let n=text_units(ch); if used+n>half {break;} head.push(ch);used+=n;}
    let mut tail=vec![]; used=0;
    for ch in text.chars().rev() {let n=text_units(ch); if used+n>half {break;} tail.push(ch);used+=n;}
    head.push('…');head.extend(tail.into_iter().rev());head
}
fn media_dialog(title: &str) -> bool {
    matches!(
        title,
        "等待游戏退出"
            | "请先退出游戏客户端"
            | "游戏仍在运行"
            | "营地名片已写入"
            | "头像已写入"
            | "主页照片已写入"
            | "等待下一段新录像？"
            | "替换这段本地录像？"
    )
}
pub fn msg(h: isize, title: &str, s: &str, ask: bool) -> bool {
    show(
        h,
        title,
        wrap(s, if media_dialog(title) { 78 } else { 51 }),
        ask,
        false,
        false,
    )
    .is_some()
}
pub fn menu(h: isize, labels: &[&str]) -> Option<usize> {
    show(
        h,
        "选择",
        labels.iter().map(|x| x.to_string()).collect(),
        false,
        true,
        false,
    )
}
const SCALE:&str="跳字倍率";
pub fn scale_value(h:isize,current:i32)->Option<i32>{
    show(h,SCALE,vec![format!("当前 {:.1} 倍。请输入 0.1 到 8.0，最多一位小数。",current as f64/10.)],true,false,true).map(|v|v as i32)
}
const INTERVAL: &str = "多开间隔（秒）";
pub fn interval(h: isize) -> Option<u64> {
    show(
        h,
        INTERVAL,
        vec!["输入 5 到 180 之间的整数。".into()],
        true,
        false,
        true,
    )
    .map(|v| v as u64)
}
fn interval_value(text: &str) -> Option<usize> {
    text.trim()
        .parse::<usize>()
        .ok()
        .filter(|n| (5..=180).contains(n))
}
const START: &str = "开始（秒）";
const LENGTH: &str = "时长（秒）";
pub fn trim_range(h: isize) -> Option<(f64, f64)> {
    let start = show(
        h,
        START,
        vec!["从第几秒开始？可精确到 0.1 秒。".into()],
        true,
        false,
        true,
    )?;
    let duration = show(
        h,
        LENGTH,
        vec!["选段时长为 0.1 到 300 秒。".into()],
        true,
        false,
        true,
    )?;
    Some((start as f64 / 10., duration as f64 / 10.))
}
pub fn confirm_phrase(h: isize, label: &str) -> Option<String> {
    show(
        h,
        "确认手动安装补丁？",
        vec![
            "使用对应功能时会自动安装补丁，无需手动安装。随意安装可能造成游戏运行异常。".into(),
            format!("目标：{label}。请先完全退出游戏客户端和官方启动器。"),
            "请完整输入下方确认文字，输入一致后才能安装。".into(),
            backend::DISCLAIMER.into(),
        ],
        true,
        false,
        true,
    )
    .map(|_| backend::DISCLAIMER.into())
}
const FPS: &str = "帧率解锁 · 风险告知与免责声明";
pub fn fps(h: isize) -> bool {
    show(h,FPS,wrap("帧率解锁功能自 2026 年 7 月 28 日 v2.3.0 版本更新推出以来，作者一直使用主力账号测试。\n截至 2026 年 12 月 31 日，作者尚未收到来自官方的警告或其他处罚。\n\n但修改帧率属于对游戏包体的修改，历史测试结果不代表未来没有处罚风险。作者不承担因此造成的任何后果；如果担心被处罚，请勿使用本功能。\n\n不同意不会影响恢复官方帧率及使用其他功能。",70),true,false,false).is_some()
}
fn modal_buttons(card: Box4, ask: bool) -> (Option<Box4>, Box4) {
    let (x,y,w,h)=card;
    let row=y+h-76;
    if ask {
        (Some((x+30,row,w/2-38,45)),(x+w/2+8,row,w/2-38,45))
    } else {
        (None,(x+30,row,w-60,45))
    }
}
// Keep the established 30px text rhythm; explicit paragraph gaps use 15px.
fn line_height(line:&str)->i32 { if line.trim().is_empty(){15}else{30} }
fn pack_height(lines:&[String],limit:usize)->i32{
    let n=limit.min(lines.len());
    if n==0{return 30;}
    // A scrolling dialog keeps a stable card height for its tallest visible window.
    lines.windows(n).map(|window|window.iter().map(|l|line_height(l)).sum()).max().unwrap_or(30)
}
fn inside(rect:Box4,x:i32,y:i32)->bool {
    x>=rect.0 && x<rect.0+rect.2 && y>=rect.1 && y<rect.1+rect.3
}

struct Panel {
    back: Option<Bitmap>,
    card: Box4,
    agree: bool,
    title: String,
    lines: Vec<String>,
    ask: bool,
    list: bool,
    phrase: bool,
    edit: HWND,
    off: usize,
    limit: usize,
    selected: Option<usize>,
    hover: i32,
    result: Option<usize>,
    done: bool,
    w: i32,
    h: i32,
    dark: bool,
}
impl Panel {
    unsafe fn tenths(&self) -> Option<usize> {
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(self.edit, buf.as_mut_ptr(), 256);
        if self.title == INTERVAL {
            return interval_value(&String::from_utf16_lossy(&buf[..n as usize]));
        }
        let x = String::from_utf16_lossy(&buf[..n as usize])
            .trim()
            .parse::<f64>()
            .ok()?;
        let range = if self.title==SCALE{0.1..=8.0}else if self.title == START {
            0.0..=86400.0
        } else {
            0.1..=300.0
        };
        if !range.contains(&x) || (x * 10. - (x * 10.).round()).abs() > 1e-6 {
            return None;
        }
        Some((x * 10.).round() as usize)
    }
    unsafe fn valid(&self) -> bool {
        if matches!(self.title.as_str(), START | LENGTH | INTERVAL | SCALE) {
            return self.tenths().is_some();
        }
        if self.title == FPS {
            return self.agree;
        }
        if !self.phrase {
            return true;
        }
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(self.edit, buf.as_mut_ptr(), 256);
        String::from_utf16_lossy(&buf[..n as usize]) == backend::DISCLAIMER
    }
    fn target(&self, x: i32, y: i32) -> i32 {
        if x < 0 || x >= self.w {
            return -1;
        }
        if self.list {
            if y >= 8 && y < self.h - 8 {
                let i=(y-8)/42 + self.off as i32; return if i<self.lines.len() as i32 && x < self.w-7 {i} else {-1};
            }
            return -1;
        }
        let (left, top, width, height) = self.card;
        let bottom = top + height;
        if self.title == FPS
            && (bottom - 136..bottom - 87).contains(&y)
            && (left + 28..left + width - 28).contains(&x)
        {
            return 2;
        }
        if self.title == "等待游戏退出"
            && (bottom - 133..bottom - 88).contains(&y)
            && (left + 30..left + width - 30).contains(&x)
        {
            return 3;
        }
        let (cancel,accept)=modal_buttons(self.card,self.ask);
        if inside(accept,x,y) {return 0;}
        if cancel.is_some_and(|b|inside(b,x,y)) {return 1;}
        -1
    }
    unsafe fn paint(&self, h: HWND, output: HDC) {
        let mut ps = PAINTSTRUCT::default();
        let dc = if output.is_null() {
            BeginPaint(h, &mut ps)
        } else {
            output
        };
        let mut r = RECT::default();
        GetClientRect(h, &mut r);
        let buf = Bitmap::new(dc, r.right, r.bottom);
        if let Some(back) = &self.back {
            back.copy(buf.dc);
        }
        let mut c = Canvas::sized(&buf, self.w as f32, self.h as f32);
        let font=|size|fit_font(size,r.right,r.bottom,self.w,self.h);
        let (base, ink, bg, muted, accent) = if self.dark {
            (0xff192b3c, 0xf1f7ff, 0xff283d50, 0xbed1e2, 0x75c5ff)
        } else {
            (0xffe6f1fb, 0x162433, 0xfff8fbff, 0x526576, 0x006cbf)
        };
        let (w, b) = (self.w, self.h);
        if self.list || self.back.is_none() {
            c.rect((0, 0, w, b), 0, base, 0);
        }
        if self.list {
            for (i, line) in self
                .lines
                .iter()
                .skip(self.off)
                .take(self.limit)
                .enumerate()
            {
                let y = 8 + i as i32 * 42;
                let on = self.hover == (i + self.off) as i32 || self.selected == Some(i + self.off);
                if on {
                    c.rect((7, y, w - 14, 41), 10, bg, 0);
                    c.rect((8, y + 9, 4, 23), 2, 0xff0078d4, 0)
                }
                c.text(&menu_label(line,((w-42).max(24)/8) as usize), 22, y + 21, font(16), if on { accent } else { ink }, on);
            }
        } else {
            let (x, y, cw, ch) = self.card;
            c.rect(
                (0, 0, w, b),
                0,
                if self.dark { 0x65081828 } else { 0x24071a2b },
                0,
            );
            for d in 1..6 {
                c.rect(
                    (x - d, y + 6 - d, cw + 2 * d, ch + 2 * d),
                    30 + d,
                    0x07031526,
                    0,
                );
            }
            c.rect(
                self.card,
                30,
                if self.dark { 0xdd172b40 } else { 0x9ef1f8ff },
                if self.dark { 0x50ffffff } else { 0xe0ffffff },
            );
            c.icon(
                if self.ask { 0xe72e } else { 0xe81e },
                800,
                y + 51,
                24,
                accent,
            );
            c.center(&self.title, (x + 15, y + 83, cw - 30, 45), font(25), ink, false);
            let mut body_y=y+133;
            for line in self.lines.iter().skip(self.off).take(self.limit) {
                let yy=body_y;
                body_y+=line_height(line);
                if line.trim().is_empty(){continue;}
                if line.starts_with("如更新失败")
                    || line.starts_with("仅市长")
                    || line.starts_with("点击“")
                    || (matches!(self.title.as_str(), "游戏仍在运行" | "等待游戏退出")
                        && line.contains("未保存的进度"))
                    || line.starts_with("使用对应功能")
                    || line.starts_with("更换后预计")
                {
                    c.text(line, x + 34, yy + 15, font(16), ink, true)
                } else if media_dialog(&self.title) || self.title == FPS || self.lines.len() > 5 {
                    c.text(line, x + 34, yy + 15, font(16), ink, false)
                } else {
                    c.center(line, (x + 23, yy, cw - 46, 30), font(17), muted, false)
                }
            }
            let row = y + ch - 76;
            if self.title == FPS {
                c.rect(
                    (x + 35, row - 47, 20, 20),
                    5,
                    if self.agree { 0xff0078d4 } else { bg },
                    0x99556978,
                );
                if self.agree {
                    c.icon(0xe73e, x + 45, row - 37, 13, 0xffffff);
                }
                c.text(
                    "我已阅读并理解上述风险，同意使用本功能",
                    x + 66,
                    row - 37,
                    16,
                    ink,
                    false,
                );
            }
            if self.phrase {
                c.rect((x + 30, row - 68, cw - 60, 49), 11, 0xffffffff, 0x806e97b5);
            }
            if self.title == "等待游戏退出" {
                let b = (x + 30, row - 57, cw - 60, 45);
                c.rect(
                    b,
                    14,
                    if self.hover == 3 {
                        0xff096b38
                    } else {
                        0xff107c41
                    },
                    0,
                );
                c.center("帮我关闭游戏", b, font(16), 0xffffff, true);
            }
            let (cancel,accept)=modal_buttons(self.card,self.ask);
            if let Some(cancel)=cancel {
            c.rect(
                cancel,
                15,
                if self.hover == 1 { bg } else { 0x33b3cae2 },
                0xcc50657a,
            );
            c.center(
                if self.title == "游戏仍在运行" {
                    "我自行退出"
                } else if self.title == "等待游戏退出" {
                    "停止等待"
                } else if self.title.ends_with("已写入") {
                    "稍后确认"
                } else if self.title == FPS {
                    "暂不使用"
                } else {
                    "取消"
                },
                cancel,
                font(16),
                ink,
                false,
            );
            }
            c.rect(
                accept,
                15,
                if !self.valid() {
                    0x888199ad
                } else if self.hover == 0 {
                    0xff0068bc
                } else {
                    0xff0078d4
                },
                0,
            );
            c.center(
                if self.title == FPS {
                    "同意并继续"
                } else if matches!(self.title.as_str(), START | LENGTH | INTERVAL | SCALE) {
                    "确定"
                } else if self.phrase {
                    "确定并手动安装"
                } else if self.ask {
                    match self.title.as_str() {
                        "启动多开方案" => "开始启动",
                        "请先退出游戏客户端" => "备份并写入",
                        "等待游戏退出" => "后台等待",
                        "游戏仍在运行" => "确认恢复原版",
                        "恢复本地备份？" => "恢复备份",
                        "移除目录记录？" => "移除记录",
                        "等待下一段新录像？" => "开始录像替换",
                        "替换这段本地录像？" => "备份并替换",
                        "营地名片已写入" => "已更新，恢复原版",
                        "头像已写入" | "主页照片已写入" => "已上传",
                        "手动还原脚本？" => "继续",
                        _ => "确认",
                    }
                } else {
                    "知道了"
                },
                accept,
                font(16),
                0xffffff,
                true,
            );
            if self.lines.len() > self.limit {
                c.rect(
                    (
                        x + cw - 18,
                        y + 135
                            + (self.off * ((pack_height(&self.lines,self.limit) as usize).saturating_sub(46)) / (self.lines.len() - self.limit))
                                as i32,
                        4,
                        46,
                    ),
                    2,
                    0x998198a9,
                    0,
                );
            }
        }
        if self.list && self.lines.len() > self.limit {
            let (y, height) = if self.list {
                (10, b - 20)
            } else {
                (82, b - 184)
            };
            let len = (height * self.limit as i32 / self.lines.len() as i32).max(28);
            c.rect(
                (
                    if self.list { w - 6 } else { w - 34 },
                    y + (height - len) * self.off as i32 / (self.lines.len() - self.limit) as i32,
                    4,
                    len,
                ),
                2,
                0x9974899c,
                0,
            )
        }
        c.finish();
        buf.copy(dc);
        if output.is_null() {
            EndPaint(h, &ps);
        }
    }
}
unsafe extern "system" fn dispatch(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let raw = GetWindowLongPtrW(h, GWLP_USERDATA) as *mut Panel;
    if raw.is_null() {
        return DefWindowProcW(h, m, w, l);
    }
    let p = &mut *raw;
    match m {
        WM_PAINT => p.paint(h, null_mut()),
        WM_PRINTCLIENT => p.paint(h, w as HDC),
        WM_ERASEBKGND => return 1,
        WM_MOUSEMOVE | WM_LBUTTONUP => {
            let mut r = RECT::default();
            GetClientRect(h, &mut r);
            let i = p.target(
                l as i16 as i32 * p.w / r.right.max(1),
                (l >> 16) as i16 as i32 * p.h / r.bottom.max(1),
            );
            if i != p.hover {
                p.hover = i;
                repaint(h)
            }
            if m == WM_LBUTTONUP && i >= 0 {
                if !p.list && i == 2 {
                    p.agree = !p.agree;
                    repaint(h)
                } else if !p.list && i == 1 {
                    p.done = true
                } else if p.valid() {
                    p.result = if p.phrase && matches!(p.title.as_str(), START | LENGTH | INTERVAL | SCALE)
                    {
                        p.tenths()
                    } else {
                        Some(i as usize)
                    };
                    p.done = true
                }
            }
        }
        WM_COMMAND => repaint(h),
        WM_CLOSE => p.done = true,
        WM_ACTIVATE if p.list && w & 65535 == 0 => p.done = true,
        WM_MOUSEWHEEL | WM_KEYDOWN => {
            if m == WM_KEYDOWN && w == 32 && p.title == FPS {
                p.agree = !p.agree;
                repaint(h)
            } else if m == WM_KEYDOWN && w == 27 {
                p.done = true
            } else if m == WM_KEYDOWN && w == 13 {
                if p.list && p.hover >= 0 {
                    p.result = Some(p.hover as usize);
                    p.done = true
                } else if !p.ask && !p.list {
                    p.result = Some(0);
                    p.done = true
                }
            } else if m == WM_MOUSEWHEEL || matches!(w, 33 | 34 | 38 | 40) {
                let up = if m == WM_MOUSEWHEEL {
                    ((w >> 16) as i16) > 0
                } else {
                    w == 33 || w == 38
                };
                if p.list && m == WM_KEYDOWN && !p.lines.is_empty() {
                    p.hover =
                        (p.hover + if up { -1 } else { 1 }).clamp(0, p.lines.len() as i32 - 1);
                    p.off = p
                        .off
                        .min(p.hover as usize)
                        .max((p.hover as usize + 1).saturating_sub(p.limit))
                } else {
                    let step = if m == WM_KEYDOWN && matches!(w, 33 | 34) {
                        p.limit
                    } else {
                        2
                    };
                    p.off = if up {
                        p.off.saturating_sub(step)
                    } else {
                        (p.off + step).min(p.lines.len().saturating_sub(p.limit))
                    };
                    p.hover = -1
                }
                repaint(h)
            }
        }
        _ => return DefWindowProcW(h, m, w, l),
    }
    0
}
fn show(
    owner: isize,
    title: &str,
    lines: Vec<String>,
    ask: bool,
    list: bool,
    phrase: bool,
) -> Option<usize> {
    unsafe {
        let parent = owner as HWND;
        let class = wide("LA5Flyout02");
        let instance = GetModuleHandleW(null_mut());
        let wc = WNDCLASSW {
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            lpfnWndProc: Some(dispatch),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let mut r = RECT::default();
        if parent.is_null() {
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut r as *mut RECT).cast(), 0);
        } else {
            GetWindowRect(parent, &mut r);
        }
        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        let anchor = ANCHOR.take().filter(|_| list);
        let mut min_width = 0;
        let mut above = pt.y;
        if let Some(((x, y, width, height), _)) = anchor {
            let mut client = RECT::default();
            GetClientRect(parent, &mut client);
            pt = POINT {
                x: x * client.right / 1600,
                y: (y + height) * client.bottom / 1025 + 5,
            };
            ClientToScreen(parent, &mut pt);
            above = pt.y - height * client.bottom / 1025 - 10;
            min_width = width.min(480);
        }
        if !list && !parent.is_null() {
            pt = POINT {
                x: (r.left + r.right) / 2,
                y: (r.top + r.bottom) / 2,
            };
        }
        let mut mi = MONITORINFO::default();
        mi.cbSize = std::mem::size_of_val(&mi) as _;
        GetMonitorInfoW(MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST), &mut mi);
        let a = mi.rcWork;
        let max = if media_dialog(title) || phrase || title==FPS {78} else {51};
        let lines = if list {lines} else {
            lines.into_iter().flat_map(|line|if line.is_empty(){vec![line]}else{wrap(&line,max)}).collect()
        };
        let limit = lines.len().clamp(1, if list { 12 } else { 13 });
        let w = if list {
            (lines
                .iter()
                .map(|x| {
                    x.chars()
                        .map(|c| if c.is_ascii() { 10 } else { 17 })
                        .sum::<i32>()
                })
                .max()
                .unwrap_or(0)
                + 56)
                .clamp(224, 800)
                .max(min_width)
        } else {
            738
        };
        let b = if list {
            16 + 42 * limit as i32
        } else {
            188 + pack_height(&lines,limit) + if phrase { 68 } else { 0 }
        };
        let scale = (if parent.is_null() {
            GetDpiForSystem()
        } else {
            GetDpiForWindow(parent)
        } as f32
            / 120.)
            .clamp(0.75, 2.)
            .min((a.right - a.left - 12) as f32 / w as f32)
            .min((a.bottom - a.top - 12) as f32 / b as f32);
        let px = |v: i32| (v as f32 * scale).round() as i32;
        let x = if list {
            if anchor.is_some() {
                pt.x
            } else {
                pt.x - px(24)
            }
        } else {
            (r.left + r.right - px(w)) / 2
        };
        let y = if list {
            if pt.y + px(b) > a.bottom && above - px(b) > a.top {
                above - px(b)
            } else {
                pt.y + 3
            }
        } else {
            (r.top + r.bottom - px(b)) / 2
        };
        let cw = if media_dialog(title) {
            806
        } else if phrase || title == FPS {
            754
        } else {
            550
        };
        let ch = 238
            + pack_height(&lines,limit)
            + if phrase {
                88
            } else if title == FPS || title == "等待游戏退出" {
                60
            } else {
                0
            };
        let card = ((1600 - cw) / 2, (1025 - ch) / 2, cw, ch);
        let (left, top, pw, ph) = if list {
            (
                x.clamp(a.left, a.right - px(w)),
                y.clamp(a.top, a.bottom - px(b)),
                px(w),
                px(b),
            )
        } else if parent.is_null() {
            (a.left, a.top, a.right - a.left, a.bottom - a.top)
        } else {
            (r.left, r.top, r.right - r.left, r.bottom - r.top)
        };
        let back = if !list && !parent.is_null() {
            let dc = GetDC(parent);
            let frame = Bitmap::new(dc, pw, ph);
            ReleaseDC(parent, dc);
            SendMessageW(parent, WM_PRINTCLIENT, frame.dc as _, 0);
            let small = Bitmap::new(frame.dc, (pw / 8).max(1), (ph / 8).max(1));
            for (src, dst) in [(&frame, &small), (&small, &frame)] {
                SetStretchBltMode(dst.dc, HALFTONE);
                StretchBlt(
                    dst.dc, 0, 0, dst.w, dst.h, src.dc, 0, 0, src.w, src.h, SRCCOPY,
                );
            }
            Some(frame)
        } else {
            None
        };
        let win = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide(title).as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN,
            left,
            top,
            pw,
            ph,
            parent,
            null_mut(),
            instance,
            null_mut(),
        );
        if win.is_null() {
            return None;
        }
        let mut p = Panel {
            title: title.into(),
            card,
            back,
            agree: false,
            lines,
            ask,
            list,
            phrase,
            edit: null_mut(),
            off: 0,
            limit,
            selected: anchor.and_then(|v| v.1),
            hover: -1,
            result: None,
            done: false,
            w: if list { w } else { 1600 },
            h: if list { b } else { 1025 },
            dark: DARK.load(Ordering::Relaxed),
        };
        let mut font = null_mut();
        if phrase {
            p.edit = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                wide(match title {
                    START => "0",
                    LENGTH => "15",
                    _ => "",
                })
                .as_ptr(),
                WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
                (card.0 + 43) * pw / 1600,
                (card.1 + card.3 - 134) * ph / 1025,
                (cw - 86) * pw / 1600,
                30 * ph / 1025,
                win,
                null_mut(),
                instance,
                null_mut(),
            );
            font = CreateFontW(
                -px(18),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                wide("Microsoft YaHei UI").as_ptr(),
            );
            SendMessageW(p.edit, WM_SETFONT, font as _, 1);
        }
        SetWindowLongPtrW(win, GWLP_USERDATA, (&mut p as *mut Panel) as _);
        DwmSetWindowAttribute(win, 33, (&2u32 as *const u32).cast(), 4);
        if !list && !parent.is_null() {
            EnableWindow(parent, 0);
        }
        ShowWindow(win, SW_SHOW);
        SetForegroundWindow(win);
        if phrase {
            SetFocus(p.edit);
        }
        let mut m = MSG::default();
        while !p.done {
            if title == "等待游戏退出" && !crate::hub::test() && !crate::media_ui::waiting() {
                break;
            }
            let res = GetMessageW(&mut m, null_mut(), 0, 0);
            if res <= 0 {
                if res == 0 {
                    PostQuitMessage(m.wParam as _)
                }
                break;
            }
            if list
                && m.hwnd != win
                && matches!(
                    m.message,
                    WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_NCLBUTTONDOWN
                )
            {
                break;
            }
            if m.message == WM_KEYDOWN && m.wParam == 27 {
                break;
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        SetWindowLongPtrW(win, GWLP_USERDATA, 0);
        if !list && !parent.is_null() {
            EnableWindow(parent, 1);
        }
        DestroyWindow(win);
        if !font.is_null() {
            DeleteObject(font);
        }
        if !list {
            SetForegroundWindow(parent);
        }
        p.result
    }
}

pub fn wait_choice(h: isize) -> Option<usize> {
    show(h,"等待游戏退出",wrap("退出游戏后将自动备份并写入。也可以选择后台等待。\n点击“帮我关闭游戏”将立即强制结束所有安装目录下的游戏客户端和官方启动器，包括多开窗口。未保存的进度可能丢失。",78),true,false,false)
}

#[test]
fn interval_limits() {
    for n in 5..=180 {
        assert_eq!(interval_value(&n.to_string()), Some(n))
    }
    for n in ["", "0", "4", "181", "10.5", "-5"] {
        assert_eq!(interval_value(n), None)
    }
}


#[test]
fn information_and_confirmation_share_hit_geometry() {
    for width in [550,754,806] {
        let card=((1600-width)/2,300,width,300);
        let (cancel,ok)=modal_buttons(card,false);
        assert!(cancel.is_none());
        assert!(inside(ok,card.0+30,card.1+card.3-76));
        assert!(!inside(ok,ok.0+ok.2,ok.1));
        let (cancel,confirm)=modal_buttons(card,true);
        let cancel=cancel.unwrap();
        assert!(cancel.0+cancel.2<confirm.0);
        assert!(!inside(confirm,cancel.0+cancel.2/2,cancel.1+22));
        assert!(inside(confirm,confirm.0+confirm.2/2,confirm.1+22));
    }
}
#[test]
fn every_information_line_fits_card() {
    for max in [51,78] {
        let s="已恢复原版备份。游戏内已上传的内容不会改变。\n\nLong Windows file paths and English text can wrap without losing content. wwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwww";
        for line in wrap(s,max) {
            let width:usize=line.chars().map(text_units).sum();
            assert!(width<=max);
        }
    }
}

#[test]
fn narrow_dialog_font_fits_and_menu_elides() {
    assert_eq!(fit_font(16,1600,1025,1600,1025),16);
    assert_eq!(fit_font(16,800,1025,1600,1025),8);
    assert_eq!(fit_font(16,1600,512,1600,1025),16);
    let path="E:\\SomeVeryLongWindowsFolder\\some-other-directory\\example-file.exe";
    let label=menu_label(path,32);
    assert!(label.contains('…'));
    assert!(label.starts_with("E:\\"));
    assert!(label.ends_with("file.exe"));
    assert!(label.chars().map(text_units).sum::<usize>()<=32);
}
#[test]
fn explicit_paragraph_gap_is_half_a_line_and_scroll_height_stable(){
    let v=wrap("第一段\n\n第二段",51);
    assert_eq!(v.len(),3);
    assert_eq!(pack_height(&v,3),75);
    assert_eq!(pack_height(&v,2),45);
    let v=vec!["a".into(),"b".into(),"".into(),"c".into()];
    assert_eq!(pack_height(&v,2),60);
}
