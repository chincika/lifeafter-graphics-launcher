use super::*;
pub const QUICK: [usize; 5] = [0, 1, 2, 4, 8];
pub const NAV: [&str; 9] = [
    "启动",
    "多开",
    "记录",
    "帧率解锁",
    "个性化",
    "后台与远程",
    "设置",
    "消息与更新",
    "关于与设置",
];
pub fn buttons() -> Vec<(usize, Box4)> {
    let mut v = vec![
        (1, (1179, 11, 91, 42)),
        (2, (1428, 0, 57, 65)),
        (3, (1485, 0, 57, 65)),
        (4, (1542, 0, 58, 65)),
        (5, (844, 314, 162, 43)),
        (6, (946, 547, 67, 58)),
        (7, (312, 618, 110, 45)),
        (8, (432, 618, 439, 45)),
        (9, (881, 618, 125, 45)),
        (10, (286, 190, 745, 79)),
        (11, (1389, 106, 170, 45)),
        (12, (1430, 214, 100, 52)),
        (13, (965, 720, 48, 48)),
        (14, (1480, 980, 120, 45)),
    ];
    for i in 0..5 {
        v.push((20 + i, (323 + i as i32 * 135, 498, 130, 41)))
    }
    for i in (0..9).chain(std::iter::once(16)) {
        v.push((
            30 + i,
            (
                15,
                if i == 8 { 861 } else { 95 + nav_slot(i) as i32 * 60 },
                215,
                if i == 8 { 110 } else { 55 },
            ),
        ))
    }
    v
}
impl App {
    pub fn draw(&self, c: &mut Canvas) {
        let dark = self.dark;
        let (ink, muted, accent, edge, select, control) = if dark {
            (
                0xf4f7fb, 0xbecddd, 0x77ccff, 0x99bdccda, 0x99587594, 0xdc314255,
            )
        } else {
            (
                0x191d22, 0x405063, 0x0066ae, 0xaa344655, 0xbff6fbff, 0xbff5faff,
            )
        };
        let border = if dark { 0x66ffffff } else { 0xddffffff };
        let btn = |id| self.buttons.iter().find(|a| a.0 == id).unwrap().1;
        for &(id, b) in &self.buttons {
            if id == 30 + if self.tab == 9 { 7 } else { self.tab } {
                c.rect(b, 16, select, border);
            }
            if self.hover == id {
                c.rect(
                    b,
                    if (2..5).contains(&id) { 0 } else { 14 },
                    if id == 4 { 0xffc42b1c } else { 0x43ffffff },
                    0,
                );
            }
            if self.focus == id {
                c.rect(b, 12, 0, 0xff000000 | accent);
            }
        }
        c.text("明日之后画质启动器", 74, 32, 16, ink, false);
        c.rect(btn(1), 15, control, edge);
        c.icon(0xeb9f, 1205, 32, 16, ink);
        c.text(if dark { "浅色" } else { "深色" }, 1225, 32, 15, ink, false);
        c.icon(0xea18, 1311, 32, 16, if dark { 0x69e5ae } else { 0x087437 });
        c.text(
            if self.qa {
                "只读测试"
            } else if self.core.root().is_empty() {
                "等待配置"
            } else {
                "游戏已就绪"
            },
            1330,
            32,
            14,
            muted,
            false,
        );
        for (i, u) in [0xe921, 0xe922, 0xe8bb].iter().enumerate() {
            c.icon(
                *u,
                1456 + 57 * i as i32,
                32,
                13,
                if i == 2 && self.hover == 4 {
                    0xffffff
                } else {
                    ink
                },
            );
        }
        c.rect(
            (
                15,
                if self.tab == 8 {
                    908
                } else {
                    113 + 60 * nav_slot(self.tab) as i32
                },
                4,
                19,
            ),
            2,
            0xff0078d4,
            0,
        );
        for (i, u) in [
            0xe768, 0xe81e, 0xe823, 0xec4a, 0xeb9f, 0xe701, 0xe90f, 0xe713, 0xea8f,
        ]
        .iter()
        .enumerate()
        {
            let y = 122 + 60 * i as i32;
            c.icon(*u, 47, y, 19, ink);
            c.text(if ORDER[i]==16 {"工具"} else { NAV[ORDER[i]] }, 74, y, 18, ink, false);
        }
        c.icon(0xe946, 78, 892, 20, muted);
        c.text(NAV[8], 38, 932, 16, muted, false);
        c.text(if PORTABLE || upgrade_ui::local_test(self.core.updates()){"v5 本地测试版"}else if upgrade_ui::release_allowed(self.core.updates()){"v5 安装版"}else{"v5 未识别安装"}, 30, 954, 14, muted, false);
        if self.tab != 0 {
            self.other(c)
        } else {
            c.text("启动", 286, 111, 35, ink, true);
            c.text(
                "选择画质预设，准备好后进入明日之后。",
                286,
                159,
                16,
                muted,
                false,
            );
            c.rect(btn(11), 8, control, edge);
            c.icon(0xe950, 1414, 128, 16, ink);
            c.text(
                &format!("调度：{}", views::schedule_label(&self.core.state, self.p)),
                1428,
                128,
                14,
                ink,
                false,
            );
            c.stroke(
                &[
                    (322, 222),
                    (324, 220),
                    (330, 220),
                    (332, 222),
                    (340, 222),
                    (342, 224),
                    (342, 235),
                    (340, 237),
                    (324, 237),
                    (322, 235),
                    (322, 222),
                ],
                accent,
            );
            c.text("当前游戏包体", 362, 215, 15, muted, false);
            c.text(
                self.core.state["game"]["installation"]["platformLabel"]
                    .as_str()
                    .unwrap_or("尚未选择"),
                462,
                215,
                18,
                ink,
                true,
            );
            c.text(
                &backend::trim(&self.core.root(), 61),
                362,
                245,
                14,
                muted,
                false,
            );
            c.icon(0xe76c, 993, 229, 11, muted);
            c.text("当前预设", 312, 335, 20, ink, true);
            c.rect(btn(5), 14, control, edge);
            let p = self.p;
            let name = PRESETS[p];
            let (w, h, _) = preset(name, 4, Native::default()).unwrap();
            c.text(
                if p == 8 { "挂机画质" } else { name },
                864,
                335,
                16,
                ink,
                false,
            );
            c.icon(0xe70d, 994, 335, 12, ink);
            let fps = fps_label(p, &self.core.state["fps"]);
            if p == 0 {
                c.rect((317, 367, 53, 52), 14, select, 0);
                c.stroke(
                    &[
                        (333, 387),
                        (338, 390),
                        (343, 384),
                        (349, 390),
                        (354, 387),
                        (352, 399),
                        (335, 399),
                        (333, 387),
                    ],
                    accent,
                );
                c.stroke(&[(336, 403), (351, 403)], accent);
                c.text(name, 388, 392, 37, ink, true);
                c.rect((596, 387, 42, 28), 11, select, 0);
                c.center("推荐", (596, 387, 42, 28), 14, accent, true);
            } else {
                let label = if w == 2560 {
                    "2K".into()
                } else {
                    format!("{h}p")
                };
                c.text(&label, 317, 393, 37, ink, true);
                c.text(fps, if w == 2560 { 385 } else { 455 }, 396, 29, ink, false);
            }
            c.text("分辨率", 317, 440, 14, muted, false);
            c.text("帧率上限", 674, 440, 14, muted, false);
            c.text(&format!("{w} × {h}"), 317, 470, 15, muted, false);
            c.text(
                if p == 0 && fps == "120 FPS" {
                    "未启用四档，配置 120 FPS"
                } else if matches!(p, 1 | 2 | 4)
                    && self.core.state["fps"]["state"] == "native"
                    && self.core.state["fps"]["updatePending"] != true
                {
                    "120 预设 · 优先保留游戏内高帧选择"
                } else {
                    fps
                },
                674,
                470,
                15,
                muted,
                false,
            );
            c.rect(
                (317, 493, 684, 51),
                20,
                if dark { 0x70132232 } else { 0x70dce9f5 },
                border,
            );
            for (i, s) in ["超极致画质", "极致画质", "高清画质", "均衡画质", "挂机画质"]
                .iter()
                .enumerate()
            {
                let b = btn(i + 20);
                if QUICK[i] == p {
                    c.rect(b, 15, select, border);
                }
                c.center(s, b, 15, if QUICK[i] == p { ink } else { muted }, false);
            }
            c.text("性能优先", 312, 570, 15, ink, true);
            c.text(
                if self.core.state["game"]["installation"]["performanceAvailable"]!=true {
                    "未找到 x64-3，使用标准通道"
                } else if self.perf {
                    "性能通道 · x64-3"
                } else {
                    "标准通道"
                },
                312,
                596,
                14,
                muted,
                false,
            );
            c.rect(
                (956, 558, 50, 25),
                12,
                if self.perf { 0xff0078d4 } else { 0x77445566 },
                0,
            );
            c.rect(
                (if self.perf { 986 } else { 961 }, 563, 15, 15),
                7,
                0xffffffff,
                0,
            );
            for (id, t) in [(7, "仅应用"), (9, "读取当前")] {
                c.rect(btn(id), 15, 0, edge);
                if id == 9 {
                    c.icon(0xe72c, 906, 640, 16, ink);
                    c.text(t, 927, 640, 16, ink, false);
                } else {
                    c.center(t, btn(id), 16, ink, false);
                }
            }
            c.rect(
                btn(8),
                15,
                if self.hover == 8 {
                    0xff1686d2
                } else {
                    0xff0078d4
                },
                0,
            );
            c.icon(0xe768, 606, 640, 15, 0xffffff);
            c.text("应用并启动", 627, 640, 16, 0xffffff, true);
            c.text("实例运行详情", 312, 745, 20, ink, true);
            c.rect((874, 727, 80, 36), 5, control, 0);
            let items = self.core.state["instances"]
                .as_array()
                .map(|x| x.as_slice())
                .unwrap_or_default();
            c.center(
                &format!("{} 运行中", items.len()),
                (874, 727, 80, 36),
                15,
                ink,
                false,
            );
            c.icon(0xe72c, 988, 745, 17, muted);
            if items.is_empty() {
                c.icon(0xe7f4, 659, 791, 26, muted);
                c.center(
                    "启动游戏后将自动显示",
                    (286, 807, 745, 40),
                    18,
                    muted,
                    false,
                );
                c.center(
                    "检测到的实例会显示在这里",
                    (286, 840, 745, 35),
                    15,
                    muted,
                    false,
                );
            } else {
                c.text("查看更多", 780, 745, 16, ink, true);
                let selected=items.iter().find(|r|r["isPrimary"]==true).or_else(||(items.len()==1).then_some(&items[0]));
                if let Some(row)=selected{
                    c.text(&format!("{}  ·  {}  ·  PID {}",backend::trim(row["name"].as_str().unwrap_or("游戏实例"),22),if row["isPrimary"]==true{"主号"}else{"当前实例"},row["pid"]),325,802,17,ink,true);
                    let lines=instance_metrics(row);
                    c.text(&lines[0],325,841,16,ink,false);
                    c.text(&lines[1],325,880,15,muted,false);
                }else{
                    c.text("尚未指定主号",325,810,18,ink,true);
                    c.text("点击「查看更多」查看每个实例及其指标，或指定主号。",325,855,16,muted,false);
                }
            }
            c.text("公告通知", 1093, 240, 20, ink, true);
            c.text("查看全部", 1434, 240, 17, accent, false);
            c.icon(0xe76c, 1517, 240, 11, accent);
            self.notice_rows(c, false, 1093, 332, 430, ink, muted, accent);
        }
        c.icon(0xe73e, 40, 1003, 15, 0x29b990);
        let mut t = SYSTEMTIME::default();
        local_time(&mut t);
        c.text(
            &format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond),
            60,
            1003,
            14,
            muted,
            false,
        );
        c.text(
            &backend::trim(&self.status, 76),
            126,
            1003,
            14,
            muted,
            false,
        );
        c.text("查看详情", 1502, 1003, 15, accent, false);
    }
}
fn local_time(t: &mut SYSTEMTIME) {
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(t) }
}

pub fn fps_label(p: usize, f: &V) -> &'static str {
    let active = f["state"] == "native" && f["updatePending"] != true;
    match p {
        0 if f["state"] == "partial" => "需先恢复",
        0 if active => "360 FPS",
        0 if f["state"].is_null() => "最高 360 FPS",
        8 if active && f["idleFrameAvailable"] == true => "5 FPS",
        8 => "25 FPS",
        3 | 5 | 6 | 7 => "60 FPS",
        _ => "120 FPS",
    }
}

pub fn instance_metrics(row:&V)->[String;2]{
 let(w,h)=(row["width"].as_i64().unwrap_or(0),row["height"].as_i64().unwrap_or(0));
 let res=if w>0&&h>0{format!("{w} × {h}")}else{"等待窗口".to_owned()};
 let sec=row["runningSeconds"].as_u64().unwrap_or(0);let cpu=row["cpuPercent"].as_f64().map(|p|format!("{:.0}%",p.clamp(0.,100.))).unwrap_or_else(||"采样中".into());
 let mem=row["workingSetBytes"].as_u64().map(|n|format!("{:.2} GiB",n as f64/1073741824.)).unwrap_or_else(||"不可用".into());
 let s=&row["scheduling"];let schedule=if s["ok"]==false{"调度失败".to_owned()}else if s.is_object(){format!("{} / {}",s["priorityLabel"].as_str().unwrap_or(""),s["cpuModeLabel"].as_str().unwrap_or(""))}else{"未应用启动策略".into()};
 [format!("窗口：{res}    CPU：{cpu}    内存：{mem}"),format!("运行：{:02}:{:02}:{:02}    调度：{schedule}",sec/3600,sec/60%60,sec%60)]
}
#[test] fn runtime08_instance_card_metrics(){let f=instance_metrics(&json!({"width":1920,"height":1080,"workingSetBytes":1073741824,"runningSeconds":3662,"scheduling":{"ok":false}}));assert!(f[0].contains("1920 × 1080"));assert!(f[0].contains("1.00 GiB"));assert!(f[1].contains("01:01:02"));assert!(f[1].contains("调度失败"));}

pub const ORDER:[usize;9]=[0,1,2,3,4,5,16,6,7];
pub fn nav_slot(t:usize)->usize{ORDER.iter().position(|&i|i==if t==9{7}else{t}).unwrap_or(7)}
pub fn nav_step(t:usize, d:isize)->usize { 30+ORDER[(nav_slot(t) as isize+d).rem_euclid(ORDER.len() as isize) as usize] }
