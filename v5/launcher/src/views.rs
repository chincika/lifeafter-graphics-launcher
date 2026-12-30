use super::*;
pub fn panels(t: usize) -> Vec<Box4> {
    match t {
        16=>vec![],
        15=>vec![(286,202,1276,82),(286,298,874,590),(1180,298,382,590),(286,900,1276,70)],
        0 => vec![
            (286, 190, 745, 79),
            (286, 288, 745, 402),
            (286, 709, 745, 236),
            (1062, 190, 497, 755),
        ],
        1 => vec![(286, 186, 1276, 96), (286, 299, 1276, 518)],
        2 => vec![
            (286, 214, 319, 120),
            (605, 214, 319, 120),
            (924, 214, 319, 120),
            (1243, 214, 319, 120),
            (286, 395, 534, 478),
            (850, 395, 712, 478),
        ],
        3 => vec![
            (286, 189, 737, 302),
            (286, 521, 737, 413),
            (1053, 189, 509, 746),
        ],
        4 => vec![
            (286, 217, 921, 557),
            (1227, 217, 335, 557),
            (286, 831, 1276, 94),
        ],
        5 => vec![
            (286, 198, 685, 581),
            (286, 793, 685, 179),
            (1001, 198, 548, 775),
        ],
        6 => vec![(286, 154, 871, 765), (1187, 154, 375, 765)],
        8 => vec![(286, 68, 858, 909), (1174, 68, 375, 909)],
        _ => vec![(286, 189, 656, 753), (972, 189, 590, 753)],
    }
}
pub struct Ui<'a> {
    pub c: &'a mut Canvas,
    pub ink: u32,
    pub sub: u32,
    pub blue: u32,
    pub bg: u32,
    pub line: u32,
    pub dark: bool,
}
impl Ui<'_> {
    pub fn t(&mut self, x: i32, y: i32, s: &str) {
        self.c.text(s, x, y, 16, self.sub, false)
    }
    pub fn h(&mut self, x: i32, y: i32, s: &str) {
        self.c.text(s, x, y, 20, self.ink, true)
    }
    pub fn b(&mut self, x: i32, y: i32, s: &str) {
        self.c.text(s, x, y, 17, self.ink, true)
    }
    pub fn hr(&self, x: i32, y: i32, w: i32) {
        self.c.rect((x, y, w, 1), 0, self.line, 0)
    }
    pub fn btn(&mut self, x: i32, y: i32, w: i32, s: &str, on: bool) {
        let b = (x, y, w, 44);
        self.c.rect(
            b,
            13,
            if on { 0xff0078d4 } else { self.bg },
            if on { 0 } else { self.line },
        );
        self.c
            .center(s, b, 16, if on { 0xffffff } else { self.ink }, on)
    }
    pub fn update_control(&mut self,x:i32,y:i32,w:i32,text:&str,enabled:bool){
        if enabled{self.btn(x,y,w,text,false)}else{
            let b=(x,y,w,44);self.c.rect(b,13,0x5591a6bb,0);self.c.center(text,b,16,self.sub,false);
        }
    }
    pub fn row(&mut self, x: i32, y: i32, w: i32, i: u32, s: &str, d: &str) {
        self.c.rect((x, y - 24, 48, 48), 14, self.bg, 0);
        self.c.icon(i, x + 24, y, 20, self.blue);
        self.b(x + 64, y - 13, s);
        self.t(x + 64, y + 16, d);
        self.hr(x, y + 47, w)
    }
    pub fn toggle(&mut self, x: i32, y: i32, v: bool) {
        self.c.rect(
            (x, y - 12, 50, 25),
            12,
            if v { 0xff0078d4 } else { 0x77445566 },
            0,
        );
        self.c.rect(
            (x + if v { 30 } else { 5 }, y - 7, 15, 15),
            7,
            0xffffffff,
            0,
        )
    }
}
impl App {
    pub fn release_check_enabled(&self)->bool {
        upgrade_ui::release_allowed(self.core.updates()) && !self.core.busy && !self.core.install_exit_pending && !upgrade_ui::install_busy(self.core.updates())
    }
    pub fn fps_enabled(&self, id: usize) -> bool {
        let f = &self.core.state["fps"];
        if self.core.busy {
            return false;
        }
        if id == 234 {
            return true;
        }
        if id == 233 {
            return !self.core.root().is_empty();
        }
        if f["gameRunning"] == true || f["updatePending"] == true {
            return false;
        }
        match id {
            230 => f["state"] == "official" && f["applyAvailable"] == true,
            231 => {
                matches!(
                    f["state"].as_str(),
                    Some("native" | "partial" | "prototype")
                ) && f["restoreAvailable"] == true
            }
            232 => f["state"].is_string() && f["needsOfficialRepair"] != true,
            _ => false,
        }
    }
    pub fn go(&mut self, t: usize) {
        if self.tab == 4 && t != 4 && !self.qa && self.media == 2 && media_ui::stoppable() {
            let _ = backend::call("media", json!(["cancelWait", {}]), &self.core.root());
        }
        self.tab = t;
        if t == 16 { self.falcon_enter(); }
        if matches!(t, 2 | 3 | 4 | 5) && !self.qa {
            backend::DIRTY.store(true, std::sync::atomic::Ordering::Relaxed)
        }
        self.hover = 0;
        self.focus = 0;
        self.scroll = 0;
        self.buttons = buttons();
        if t != 0 {
            self.buttons.retain(|(i, _)| *i < 5 || *i == 14 || *i >= 30);
        }
        let b = &mut self.buttons;
        match t {
            0 => {
                b.push((244, (310, 785, 690, 132)));
                b.push((244, (760, 722, 108, 46)));
                for i in 0..6 {
                    b.push((260 + i, (1090, 285 + i as i32 * 94, 439, 93)))
                }
            }
            1 => {
                b.extend([
                    (10, (286, 186, 1276, 96)),
                    (11, (1389, 106, 170, 45)),
                    (150, (1247, 326, 124, 45)),
                    (151, (1456, 326, 72, 45)),
                    (152, (1392, 747, 137, 46)),
                    (153, (357, 747, 125, 46)),
                    (154, (555, 747, 128, 46)),
                    (155, (742, 747, 108, 46)),
                ]);
                for i in 0..=self.count {
                    b.push((156 + i, (1490, 402 + 86 * i as i32, 40, 50)))
                }
            }
            2 => {
                for i in 0..4 {
                    b.push((160 + i, (1292 + 65 * i as i32, 91, 62, 44)))
                }
                b.extend([
                    (164, (290, 884, 134, 44)),
                    (165, (438, 884, 180, 44)),
                    (167, (632, 884, 180, 44)),
                    (166, (460, 90, 200, 46)),
                ])
            }
            3 => {
                b.push((234, (1372, 219, 152, 44)));
                for i in 0..4 {
                    b.push((230 + i, (1076, 672 + i as i32 * 57, 449, 44)))
                }
            }
            4 => {
                b.push((10, (1020, 105, 538, 44)));
                for i in 0..4 {
                    b.push((170 + i, (286 + i as i32 * 114, 151, 110, 46)))
                }
                if self.media==2 {
                    b.extend(video15::BUTTONS);
                }else{b.extend([
                    (236, (1250, 297, 289, 45)),
                    (236, (310, 285, 874, 425)),
                    (235, (1250, 422, 289, 55)),
                    (243, (1250, 582, 289, 44)),
                    (237, (1250, 638, 289, 44)),
                    (239, (1250, 699, 137, 47)),
                    (238, (1395, 699, 144, 47)),
                    (240, (1350, 852, 170, 48)),
                    (247, (1250, 480, 93, 44)),
                    (248, (1348, 480, 100, 44)),
                    (249, (1453, 480, 86, 44)),
                    (245, (1082, 231, 100, 41)),

                    (250, (575, 504, 345, 44)),
                ]);}
            }
            5 => b.extend([
                (180, (316, 329, 625, 82)),
                (181, (316, 421, 625, 82)),
                (182, (1019, 213, 500, 57)),
                (186, (1031, 430, 482, 44)),
                (187, (1173, 570, 235, 44)),
                (183, (1412, 570, 71, 44)),
                (188, (1032, 722, 480, 63)),
                (184, (1380, 655, 125, 47)),
                (185, (1032, 893, 484, 44)),
            ]),
            6 => {
                b.push((10, (1120, 91, 442, 44)));
                let start = b.len();
                let y = 219;
                for i in 0..5 {
                    b.push((
                        210 + i,
                        (309 + (i % 2) as i32 * 408, y + (i / 2) as i32 * 93, 404, 91),
                    ))
                }
                b.extend([
                    (216, (778, y + 258, 93, 43)),
                    (215, (882, y + 258, 224, 43)),
                    (300, (307, y + 315, 818, 63)),
                ]);
                if self.core.developer {
                    b.extend([
                        (302, (865, 524, 113, 43)),
                        (303, (986, 524, 119, 43)),
                        (307, (722, 771, 122, 43)),
                        (308, (855, 771, 130, 43)),
                        (309, (994, 771, 112, 43)),
                    ]);
                    for i in 0..5 {
                        b.push((310 + i, (869 + i as i32 * 47, 606, 46, 41)))
                    }
                    for i in 0..3 {
                        b.push((315 + i, (808 + i as i32 * 99, 685, 98, 42)))
                    }
                }
                for (id, (_, y, _, _)) in &mut b[start..] {
                    if *id >= 302 {
                        *y += 83;
                    }
                    *y -= self.tool_scroll;
                }
            }
            7 => {
                for i in 0..6 {
                    b.push((190 + i, (998, 295 + i as i32 * 94, 546, 93)))
                }
                b.extend([
                    (220, (775, 319, 127, 45)),
                    (221, (317, 437, 270, 45)),
                    (222, (611, 437, 297, 45)),
                    (223, (797, 518, 109, 42)),
                    (224, (317, 834, 275, 45)),
                    (225, (609, 834, 152, 45)),
                    (226, (317, 834, 275, 45)),
                    (266, (1265, 877, 114, 42)),
                    (267, (1394, 877, 118, 42)),
                ]);
            }
            _ => {}
        }
        self.status = if self.tab==4 && self.maintenance(backend::KINDS[self.media]).is_some() {"正在维护 · 可恢复原版"} else if self.tab == 4 && !self.media_available() {
            media_ui::reason(&self.core.state)
        } else if self.tab==4 && self.media==2 {"请确认预览后再开始等待新录像。"} else if self.tab == 4 && !self.qa {
            "已识别适配的发烧平台媒体模块。游戏内显示效果请以提交前的预览为准。"
        } else if self.qa {
            "隔离测试 · 只读游戏目录"
        } else {
            "已连接本机 Rust 后台"
        }
        .into();
    }
    pub fn other(&self, c: &mut Canvas) {
        let t = self.tab;
        if t==16 {let model=self.falcon_model(); self.tool_ui.borrow_mut().paint(c,&model,self.dark,self.hover,self.focus);return;}
        let mut u = if self.dark {
            Ui {
                c,
                ink: 0xf4f7fb,
                sub: 0xbecddd,
                blue: 0x77ccff,
                bg: 0xb3314255,
                line: 0x52ffffff,
                dark: true,
            }
        } else {
            Ui {
                c,
                ink: 0x191d22,
                sub: 0x405063,
                blue: 0x0066ae,
                bg: 0xaef5faff,
                line: 0xb0ffffff,
                dark: false,
            }
        };
        let (title, desc) = match t {
            1 => ("多开", "为主号与挂机账号分别选择画质和调度策略。"),
            2 => (
                "启动记录",
                "按游戏 ID 统计每个账号的运行时长，数据仅保存在本机。",
            ),
            3 => ("帧率解锁", "保留原有低帧与中帧配置，独立选择高帧目标。"),
            4 => ("个性化", "自定义头像、主页和营地名片。"),
            5 => (
                "后台记录与局域网副屏",
                "关闭窗口后继续统计游戏时长，远端只查看。",
            ),
            6 => ("设置", "配置备份、运行日志与恢复工具。"),
            7 => ("消息与更新", "查看公告、版本状态与更新内容。"),
            8 => ("关于与设置", "查看启动器信息与本机设置。"),
            _ => ("消息与更新", "公告记录  /  详情预览"),
        };
        {
            u.c.text(title, 286, 111, 35, u.ink, true);
            if t == 6 {
                let root = self.core.root();
                u.btn(
                    1120,
                    91,
                    442,
                    if root.is_empty() {
                        "选择游戏目录"
                    } else {
                        &root
                    },
                    false,
                );
            }
            if t != 4 && t != 6 {
                u.t(286, 159, desc);
            }
        }
        let core = &self.core;
        let state = &core.state;
        let game = &state["game"];
        let current = |p| schedule_label(state, p);
        match t {
            1 => {
                u.btn(1389, 106, 170, &format!("调度：{}", current(self.p)), false);
                u.c.icon(0xe838, 332, 232, 21, u.blue);
                u.t(362, 215, "当前游戏包体");
                u.b(
                    476,
                    215,
                    game["installation"]["platformLabel"]
                        .as_str()
                        .unwrap_or("未选择"),
                );
                u.t(362, 246, &backend::trim(&core.root(), 95));
                u.h(318, 349, "多开方案");
                u.t(1194, 348, "模式");
                u.btn(
                    1247,
                    326,
                    124,
                    if self.flags[0] {
                        "自动倒计时 ▾"
                    } else {
                        "分步确认 ▾"
                    },
                    false,
                );
                u.t(1377, 348, "小号数量");
                u.btn(1456, 326, 72, &format!("{} ▾", self.count), false);
                for i in 0..=self.count {
                    let y = 429 + i as i32 * 86;
                    let p = if i == 0 { core.main } else { core.other };
                    let (w, h, _) = preset(PRESETS[p], 4, Native::default()).unwrap();
                    u.c.icon(0xe7f4, 332, y, 19, u.blue);
                    u.b(
                        360,
                        y - 12,
                        &if i == 0 {
                            "主号方案".into()
                        } else {
                            format!("小号方案 {i}")
                        },
                    );
                    u.t(360, y + 13, &format!("{} · {}", PRESETS[p], current(p)));
                    u.t(1270, y, &format!("{w} × {h}"));
                    u.t(1400, y, fps_label(p, &state["fps"]));
                    u.c.icon(0xe768, 1510, y, 17, u.ink);
                    u.hr(318, y + 42, 1210);
                }
                u.t(314, 769, "主号");
                u.btn(357, 747, 125, PRESETS[core.main], false);
                u.t(510, 769, "小号");
                u.btn(
                    555,
                    747,
                    128,
                    if core.other == 8 {
                        "挂机画质"
                    } else {
                        PRESETS[core.other]
                    },
                    false,
                );
                u.t(697, 769, "间隔");
                u.btn(742, 747, 108, &format!("{} 秒", core.delay), false);
                u.btn(1392, 747, 137, "稳定多开", false);
            }
            2 => {
                let d = &state["history"][self.period];
                let time = |v: &V| {
                    let ms=v.as_u64().unwrap_or(0);
                    if ms>0 && ms<60000{return "不足1分钟".to_string()}
                    let m = ms / 60000;
                    format!("{}小时{}分", m / 60, m % 60)
                };
                u.toggle(472, 112, state["record"] != false);
                u.t(
                    535,
                    112,
                    if state["record"] != false {
                        "自动记录已开启"
                    } else {
                        "自动记录已关闭"
                    },
                );
                for (i, s) in ["日", "周", "月", "总"].iter().enumerate() {
                    u.btn(1292 + i as i32 * 65, 91, 62, s, self.period == i)
                }
                for (i, (k, v)) in [
                    ("总运行时长", time(&d["totalDurationMs"])),
                    ("启动次数", format!("{}次", d["launchCount"])),
                    (
                        "最常用账号",
                        d["mostUsedAccount"].as_str().unwrap_or("暂无").into(),
                    ),
                    ("平均单次", time(&d["averageDurationMs"])),
                ]
                .iter()
                .enumerate()
                {
                    let x = 310 + i as i32 * 319;
                    u.t(x, 241, k);
                    u.c.text(&backend::trim(v, 11), x, 277, 25, u.blue, false);
                    u.c.text(
                        &match i {
                            0 if self.period!=3=>{let delta=d["durationDeltaMs"].as_i64().unwrap_or(0);format!("较上期 {}{}",if delta<0{"−"}else{"+"},time(&json!(delta.unsigned_abs())))},
                            1 if self.period!=3=>format!("较上期 {:+} 次",d["launchDelta"].as_i64().unwrap_or(0)),
                            2=>format!("时长占比 {:.1}%",100.*d["mostUsedShare"].as_f64().unwrap_or(0.)),
                            0=>"按窗口重叠时间去重".into(),
                            1=>"累计启动".into(),
                            _=>"按已记录会话计算".into()
                        },
                        x,
                        310,
                        14,
                        u.sub,
                        false,
                    )
                }
                let ac = d["accounts"]
                    .as_array()
                    .map(|a| a.as_slice())
                    .unwrap_or_default();
                u.h(317, 441, "账号时长排行");
                u.t(705, 441, &format!("{} 个账号", ac.len()));
                u.h(880, 441, "最近启动会话");
                if ac.is_empty() {
                    u.c.icon(0xe823, 553, 593, 38, u.blue);
                    u.c.center("暂无账号记录", (286, 621, 534, 52), 18, u.sub, false);
                    u.c.center(
                        "启动游戏后，记录会显示在这里",
                        (850, 613, 712, 52),
                        17,
                        u.sub,
                        false,
                    )
                }
                for (i, r) in ac.iter().take(8).enumerate() {
                    let y = 504 + i as i32 * 47;
                    u.b(
                        319,
                        y,
                        &backend::trim(r["account"].as_str().unwrap_or("未知账号"), 15),
                    );
                    let fraction=r["durationMs"].as_f64().unwrap_or(0.)/ac[0]["durationMs"].as_f64().unwrap_or(1.).max(1.);
                    if fraction>0. {u.c.rect((319,y+17,(265.*fraction.min(1.)) as i32,3),1,u.blue,0);}
                    u.t(618, y, &time(&r["durationMs"]))
                }
                for (i, s) in ["账号 ID", "开始时间", "结束时间", "时长"]
                    .iter()
                    .enumerate()
                {
                    u.t(878 + i as i32 * 169, 494, s)
                }
                let count = d["recent"].as_array().map_or(0, Vec::len);
                let offset = self.recent_offset.min(count.saturating_sub(7));
                if count > 7 {
                    u.t(
                        1284,
                        441,
                        &format!("滚轮翻看   {}–{} / {count}", offset + 1, offset + 7),
                    );
                }
                for (i, r) in d["recent"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .skip(offset)
                    .take(7)
                    .enumerate()
                {
                    let y = 540 + i as i32 * 45;
                    u.t(
                        878,
                        y,
                        &backend::trim(r["account"].as_str().unwrap_or("未知账号"), 9),
                    );
                    for (j, k) in ["startedAt", "endedAt"].iter().enumerate() {
                        if j == 1 && r["active"] == true {
                            u.t(1216, y, "运行中");
                            continue;
                        }
                        if let Some(dt) = chrono::DateTime::from_timestamp_millis(
                            r[*k].as_i64().unwrap_or_default(),
                        ) {
                            u.t(
                                1047 + j as i32 * 169,
                                y,
                                &dt.with_timezone(&chrono::Local)
                                    .format("%m-%d %H:%M")
                                    .to_string(),
                            )
                        }
                    }
                    u.t(1385, y, &time(&r["durationMs"]))
                }
                u.btn(290, 884, 134, "导出 CSV", false);
                u.btn(438, 884, 180, "打开记录目录", false);
                u.btn(632, 884, 180, "导入旧版记录", false);
                u.t(
                    860,
                    906,
                    "切换游戏 ID 会自动分段，总时长按多个窗口共同覆盖的时间去重。",
                );
            }
            3 => {
                u.h(318, 241, "“真”帧率解锁");
                u.t(
                    318,
                    285,
                    "启用后，可在游戏内选择 180、240、300 或 360 FPS。已验证的发烧版还支持 5 FPS。",
                );
                for (i, f) in [180, 240, 300, 360].iter().enumerate() {
                    let x = 318 + i as i32 * 167;
                    u.c.rect((x, 335, 151, 104), 16, u.bg, 0);
                    u.t(x + 20, 365, "游戏内档位");
                    u.c.text(&format!("{f} FPS"), x + 20, 406, 23, u.ink, true)
                }
                u.h(318, 555, "使用方式");
                for (i, (s, d)) in [
                    (
                        "更新完成后退出游戏和更新器",
                        "点击启用或重新适配，启动器会先备份当前包体。",
                    ),
                    (
                        "进入显示设置",
                        "在帧数设置中选择所需档位，使用 120 帧预设启动时会保留高帧选择。",
                    ),
                    ("按需恢复", "原有 120 帧及其他官方档位仍可使用。"),
                ]
                .iter()
                .enumerate()
                {
                    let y = 625 + i as i32 * 94;
                    u.c.rect((318, y - 22, 44, 44), 22, u.bg, 0);
                    u.c.center(
                        &(i + 1).to_string(),
                        (318, y - 22, 44, 44),
                        18,
                        u.blue,
                        true,
                    );
                    u.b(382, y - 12, s);
                    u.t(382, y + 18, d)
                }
                u.t(
                    318,
                    878,
                    "游戏更新后不会自动写入帧率补丁，请先确认游戏可正常启动，再按需手动适配。",
                );
                u.t(318, 905, "黑屏时可一键恢复官方帧率。");
                if let Some(dir)=state["fps"]["backupDirectory"].as_str(){
                    u.c.text(&backend::trim(&format!("恢复位置   {dir}"),76),318,938,14,u.sub,false);
                }
                u.h(1075, 241, "状态与恢复");
                u.btn(1372, 219, 152, "刷新状态", false);
                u.row(
                    1075,
                    333,
                    445,
                    0xea18,
                    &backend::trim(
                        state["fps"]["message"].as_str().unwrap_or("请先选择目录"),
                        20,
                    ),
                    if state["fps"]["gameRunning"] == true {
                        "请先退出游戏和官方启动器"
                    } else if state["fps"]["updatePending"] == true {
                        "请先完成游戏更新"
                    } else {
                        match state["fps"]["state"].as_str() {
                            Some("native") => "游戏内切换帧率，原有档位保留",
                            Some("official") => "当前使用官方帧率档位",
                            _ => "请检查游戏版本与文件完整性",
                        }
                    },
                );
                for (i, (s, d)) in [
                    ("更新处理", "手动检查后适配"),
                    ("原有档位", "保留"),
                    ("备份位置", "点击下方打开目录"),
                    ("写入保护", "备份及校验"),
                ]
                .iter()
                .enumerate()
                {
                    u.t(1076, 428 + i as i32 * 55, s);
                    u.b(1310, 428 + i as i32 * 55, d)
                }
                for (i, s) in [
                    "启用 / 重新适配",
                    "恢复官方帧率",
                    "修复高帧黑屏",
                    "打开备份文件夹",
                ]
                .iter()
                .enumerate()
                {
                    let yy = 672 + i as i32 * 57;
                    if !self.fps_enabled(230 + i) {
                        let rect = (1076, yy, 449, 44);
                        u.c.rect(rect, 13, 0x5591a6bb, 0);
                        u.c.center(
                            if i == 0 && state["fps"]["state"] == "native" {
                                "已启用游戏内档位"
                            } else {
                                s
                            },
                            rect,
                            16,
                            u.sub,
                            false,
                        );
                    } else {
                        u.btn(1076, yy, 449, s, i == 0)
                    }
                }
            }
            4 => {
                for (i, s) in ["头像", "主页照片", "主页视频", "营地名片"]
                    .iter()
                    .enumerate()
                {
                    let x = 286 + 114 * i as i32;
                    u.c.text(s, x, 175, 18, if self.media_control_enabled(170+i) {u.ink} else {u.sub}, self.media_available() && self.media == i);
                    if (self.media_available() || self.maintenance(backend::KINDS[self.media]).is_some()) && self.media == i {
                        u.c.rect((x, 196, s.chars().count() as i32 * 18, 4), 2, 0xff0078d4, 0)
                    }
                }
                u.btn(
                    1020,
                    105,
                    538,
                    &if core.root().is_empty() {
                        "选择游戏目录".to_string()
                    } else {
                        backend::trim(&core.root(), 43)
                    },
                    false,
                );
                if let Some(reason)=self.maintenance(backend::KINDS[self.media]){
                    let amber=if self.dark{0xfffcbd71}else{0xff9a4d08};
                    let tint=if self.dark{0x7a62401c}else{0xfaffefd9};
                    let all=backend::KINDS.iter().all(|k|self.maintenance(k).is_some());
                    u.c.rect((310,270,874,438),16,if self.dark{0x88212e40}else{0xb9f7faff},u.line);
                    u.c.rect((707,320,80,80),24,tint,0);
                    u.c.icon(0xe90f,747,360,35,amber);
                    let title=if all{"个性化功能维护中".to_owned()}else{format!("{}维护中",media_ui::NAMES[self.media])};
                    u.c.center(&title,(332,419,830,45),28,u.ink,true);
                    let letters:Vec<char>=reason.chars().collect();
                    for (i,line) in letters.chunks(32).enumerate(){
                        u.c.center(&line.iter().collect::<String>(),(332,484+32*i as i32,830,32),19,u.sub,false);
                    }
                    u.hr(526,607,442);
                    u.c.center("维护结束后将自动恢复，无需重新安装。",(332,628,830,32),17,u.blue,false);
                    u.h(1250,253,"功能状态");
                    for (i,label) in media_ui::NAMES.iter().enumerate(){
                        let y=320+i as i32*70;
                        let off=self.maintenance(backend::KINDS[i]).is_some();
                        u.c.text(label,1250,y,18,u.ink,false);
                        u.c.rect((1440,y-17,96,34),17,if off{tint}else{if self.dark{0x77335848}else{0xffdcf4eb}},0);
                        u.c.center(if off{"维护中"}else{"未限制"},(1440,y-17,96,34),16,if off{amber}else if self.dark{0xff7ae3b1}else{0xff177453},true);
                        if i<3{u.hr(1250,y+35,287);}
                    }
                    if media_ui::stoppable(){u.btn(1250,638,289,"停止等待",false);}
                    u.c.rect((286,782,1276,42),10,if self.dark{0xdc163a55}else{0xe2e4f3ff},0);
                    u.c.icon(0xe946,311,803,18,u.blue);
                    u.t(335,804,"维护期间暂停新的替换操作，已有备份和恢复功能不受影响。");
                    u.c.icon(0xe72c,330,878,24,u.blue);
                    u.b(376,864,"媒体备份");
                    if media_ui::recovery_available(state){
                        u.t(376,895,"可查看备份记录并恢复原版。");u.btn(1350,852,170,"查看恢复记录",false);
                    }else{u.t(376,895,"当前包体没有待恢复的媒体记录。");}
                    return;
                }
                if self.media==2 && self.media_available(){video15::paint(&mut u,self);return;}
                if !self.media_available() {
                    let platform=game["installation"]["platformLabel"].as_str().unwrap_or("尚未选择");
                    let old=game["installation"]["platformId"]=="netease" || state["media"]["reasonCode"]=="old_pc";
                    let muted=if self.dark {0xa9b9cb} else {0x63768a};
                    u.c.rect((310,285,874,425),12,if self.dark {0x70213242} else {0xc2eef4fb},u.line);
                    u.c.rect((710,342,74,74),20,if self.dark {0x70445466} else {0xd5dbe8f4},0);
                    u.c.icon(0xea18,747,379,30,u.blue);
                    u.c.center(if self.video_available(){"图片功能暂不可用，可切换至主页视频"}else{"个性化暂不可用"},(335,420,824,44),26,u.ink,true);
                    u.c.center(if old {"老 PC 包体不支持个性化功能。"}
                        else if core.root().is_empty() {"请先选择游戏安装目录。"}
                        else {"当前包体版本尚未适配。"},(335,463,824,30),17,u.sub,false);
                    u.btn(575,504,345,"切换到发烧平台包体  ▾",true);
                    u.c.center("仅支持已适配的最新发烧平台包体。",(335,565,824,35),16,u.sub,false);
                    u.c.center("切换包体不会修改游戏文件。",(335,606,824,33),15,u.sub,false);
                    u.h(1250,251,"当前包体");
                    u.c.center(platform,(1250,291,289,38),19,u.ink,true);
                    u.hr(1250,345,289);
                    u.b(1250,380,"个性化功能");
                    for (i,label) in ["头像","主页照片","主页视频","营地名片"].iter().enumerate() {
                        let yy=424+i as i32*43;
                        u.c.icon(0xe946,1261,yy,15,muted);
                        u.c.text(label,1281,yy,17,muted,false);
                        u.c.text("不可用",1470,yy,15,muted,false);
                    }
                    if media_ui::stoppable() {u.btn(1250,638,289,"停止等待",false);}
                    u.c.rect((286,782,1276,42),10,if self.dark {0xdc163a55}else{0xe2e4f3ff},0);
                    u.c.icon(0xe946,311,803,18,u.blue);
                    u.t(335,804,media_ui::reason(state));
                    u.c.icon(0xe72c,330,878,24,u.blue);
                    u.b(376,864,"媒体备份");
                    if media_ui::recovery_available(state) {
                        u.t(376,895,"如有尚未恢复的旧记录，可在此安全处理。");
                        u.btn(1350,852,170,"查看恢复记录",false);
                    } else {
                        u.t(376,895,"当前包体没有待恢复的媒体记录。");
                    }
                    return;
                }
                u.h(310, 251, "预览");
                u.btn(1082, 231, 100, "重置", false);
                if self.media == 3 {
                    u.c.rect(
                        (365, 231, 685, 40),
                        9,
                        if self.dark { 0xee64451a } else { 0xeeffebb3 },
                        0,
                    );
                    u.c.center(media_ui::PERMISSION, (376, 236, 662, 30), 16, u.ink, true);
                }
                if self.media == 2 {
                    u.c.rect(
                        (310, 281, 874, 100),
                        12,
                        if self.dark { 0xee183553 } else { 0xeed9efff },
                        0,
                    );
                    u.b(328, 302, "首次使用前，请先确认录像目录已生成");
                    u.t(
                        328,
                        329,
                        "如果从未用游戏相册里的「智能成片」录制过视频，请先进入游戏录制一次。",
                    );
                    u.c.center("回到这里选择本地视频，通过目录桥接替换新录像，再在游戏内确认上传。",(328,340,835,32),16,u.sub,false);
                }
                let b = if self.media == 2 {
                    (310, 392, 874, 318)
                } else {
                    (310, 285, 874, 425)
                };
                u.c.rect(b, 12, 0x90081727, 0);
                if let (Some(id), Some(k)) =
                    (core.upload["id"].as_str(), core.upload["kind"].as_str())
                {
                    if k != "video" {
                        crop_editor16::paint(u.c,&core.upload,core.edits);
                    } else {
                        let path = business::folder()
                            .join("media")
                            .join(format!("{id}-preview.jpg"));
                        let ratio = core.upload["dimensions"]
                            .as_str()
                            .and_then(|v| v.split_once('x'))
                            .and_then(|(w, h)| {
                                Some(w.parse::<f64>().ok()? / h.parse::<f64>().ok()?)
                            })
                            .unwrap_or(16. / 9.);
                        let w = (298. * ratio).min(874.) as i32;
                        let height = (874. / ratio).min(298.) as i32;
                        if let Some(player)=&self.playback {
                            u.c.video_frame(&player.frame,(483,413,528,297));
                            u.c.text(&format!("{:.1} 秒 · 静音预览",player.index as f64/20.),1024,688,14,u.sub,false);
                        }else{u.c.file_image(
                            &path,
                            (747 - w / 2, 561 - height / 2, w, height),
                            100,
                            &V::Null,
                        )}
                    }
                } else {
                    u.c.icon(
                        if self.media == 2 { 0xe714 } else { 0xeb9f },
                        747,
                        467,
                        43,
                        0xffffff,
                    );
                    u.c.center(
                        [
                            "选择头像图片",
                            "选择主页照片",
                            "选择主页视频",
                            "选择营地名片",
                        ][self.media],
                        (310, 492, 874, 55),
                        20,
                        0xffffff,
                        true,
                    );
                }
                u.t(310,744,["亮框内为头像，框外为原图参考 · 拖动构图，滚轮缩放","16∶9 全幅预览 · 拖动调整位置，滚轮缩放","开始等待新录像前，请确认素材预览。",if core.upload["mode"]=="wide"{"更换后预计 15 分钟内生效。 全幅按 16∶9 裁剪，游戏界面可能遮住右侧。"}else{"更换后预计 15 分钟内生效。 营地名片预计显示虚线左侧。虚线不会写入图片。"}][self.media]);
                if matches!(self.media, 0 | 2) {
                    u.btn(1250, 582, 289, "选择已有文件", false);
                }
                u.h(1250, 251, "素材");
                u.btn(
                    1250,
                    297,
                    289,
                    if self.media == 2 {
                        "选择视频"
                    } else {
                        "选择图片"
                    },
                    false,
                );
                u.t(
                    1250,
                    372,
                    &backend::trim(core.upload["name"].as_str().unwrap_or("尚未选择素材"), 16),
                );
                u.t(
                    1250,
                    412,
                    if self.media == 2 {
                        "保留 MP4 原片或转码"
                    } else {
                        "缩放"
                    },
                );
                if self.media != 2 {
                    u.t(1489, 412, &format!("{}%", core.edits.max(100)));
                    u.c.rect((1250, 455, 289, 5), 2, u.bg, 0);
                    u.c.rect(
                        (
                            1250,
                            455,
                            9 + (core.edits.max(100) as i32 - 100) * 271 / 300,
                            5,
                        ),
                        2,
                        0xff0078d4,
                        0,
                    );
                    let m = core.upload["mode"].as_str().unwrap_or(if self.media == 3 {
                        "fit"
                    } else {
                        "fill"
                    });
                    u.btn(1250, 480, 93, "完整显示", m == "fit");
                    u.btn(
                        1348,
                        480,
                        100,
                        if self.media == 3 {
                            "铺满左侧"
                        } else if self.media == 0 {
                            "铺满方框"
                        } else {
                            "铺满全幅"
                        },
                        m == "fill",
                    );
                    if self.media == 3 {
                        u.btn(1453, 480, 86, "全幅", m == "wide");
                    }
                    u.c.rect(
                        (
                            1250 + (core.edits.max(100) as i32 - 100) * 271 / 300,
                            449,
                            18,
                            18,
                        ),
                        9,
                        0xff0078d4,
                        0,
                    )
                }
                if self.media == 2 {
                    if core.upload["kind"]=="video"{
                        u.btn(1250,430,139,"调整选段",false);
                        u.btn(1396,430,143,match &self.playback{None=>"播放预览",Some(p) if p.paused=>"继续播放",_=>"暂停播放"},false);
                    }else{u.t(1250,452,"选择视频后可调整选段、播放预览");}
                    u.t(
                        1250,
                        481,
                        if core.upload["original"] == false {
                            "选段将等比缩放至 16∶9，"
                        } else {
                            "按原片比例复制，"
                        },
                    );
                    u.t(
                        1250,
                        508,
                        if core.upload["original"] == false {
                            "空白处补黑边。"
                        } else {
                            "预览黑边不会写入。"
                        },
                    );
                }
                u.t(1250, 550, "输出尺寸");
                u.c.center(
                    if self.media == 2 && core.upload["original"] == true {
                        core.upload["dimensions"].as_str().unwrap_or("原片尺寸")
                    } else {
                        ["272 × 272", "1600 × 900", "1280 × 720", "1920 × 1080"][self.media]
                    }, (1360,534,179,32),15,u.sub,false,
                );
                u.btn(
                    1250,
                    638,
                    289,
                    if media_ui::stoppable() {
                        "停止等待"
                    } else if core.busy {
                        "处理中…"
                    } else if self.media == 0 && core.upload["id"].is_null() {
                        "请选择头像照片"
                    } else {
                        ["写入新照片", "写入本地照片", "等待新录像", "写入营地名片"][self.media]
                    },
                    true,
                );
                u.btn(1250, 699, 137, "另存为素材", false);
                u.btn(1395, 699, 144, "恢复原版", false);
                u.c.rect(
                    (286, 782, 1276, 42),
                    10,
                    if self.dark { 0xdc163a55 } else { 0xe2e4f3ff },
                    0,
                );
                u.c.icon(0xe946, 311, 803, 18, u.blue);
                u.t(
                    335,
                    804,
                    if media_ui::stoppable()
                        || self.status.starts_with("原版尚未恢复")
                        || self.status.starts_with("已完成录像替换")
                    {
                        &self.status
                    } else if self.media == 2 {
                        "开始等待后，请在游戏相册中使用「智能成片」录制一段新视频。"
                    } else {
                        "确认写入后将等待游戏退出，自动备份并写入脚本。"
                    },
                );
                u.c.icon(0xe72c, 330, 878, 24, u.blue);
                u.b(376, 864, "媒体备份");
                u.t(
                    376,
                    895,
                    "只恢复当前游戏目录的媒体文件，保留帧率设置和解锁记录。",
                );
                u.btn(1350, 852, 170, "查看恢复记录", false);
            }
            5 => {
                let server = &core.bg()["server"];
                let running = server["running"] == true;
                u.h(318, 241, "托盘常驻");
                u.t(318, 282, "隐藏界面后释放绘制缓冲，继续监控与记录。");
                for (i, (s, d)) in [
                    (
                        "关闭窗口时收至托盘",
                        "最小化始终进入托盘，关闭按钮可按此设置处理",
                    ),
                    (
                        "随系统静默启动",
                        if PORTABLE {
                            "便携版不写入系统启动项"
                        } else {
                            "登录 Windows 后直接驻留托盘，不弹出主窗口"
                        },
                    ),
                ]
                .iter()
                .enumerate()
                {
                    let y = 368 + i as i32 * 92;
                    u.b(370, y - 13, s);
                    u.t(370, y + 17, d);
                    u.c.icon(if i == 0 { 0xe7f4 } else { 0xe768 }, 337, y, 20, u.ink);
                    u.toggle(878, y, self.flags[i + 1]);
                    u.hr(318, y + 50, 615)
                }
                u.b(370, 547, "后台采样策略");
                u.t(370, 580, "有游戏或远端连接时加快，无游戏时自动降频");
                u.btn(793, 538, 142, "自适应 · 推荐", false);
                u.hr(318, 625, 615);
                u.t(318, 666, "当前模式");
                u.t(644, 666, "渲染窗口");
                let mon=&core.bg()["monitor"];
                u.b(318,697,&format!("{} · 每 {} 秒采样",if mon["instanceCount"].as_u64().unwrap_or(0)>0{"游戏运行"}else{"等待游戏"},mon["intervalMs"].as_u64().unwrap_or(2000)/1000));
                u.b(644, 697, "原生窗口");
                u.t(318, 744, "记录落盘 · 状态变化 / 60 秒");
                u.t(
                    644,
                    744,
                    &format!("远端连接 · {} 台设备", server["clientCount"]),
                );
                u.h(318, 833, "状态只向外读，不接受远程控制");
                u.t(
                    318,
                    913,
                    "本机监控核心         →         局域网接口         →         远端浏览器",
                );
                u.h(1030, 241, "局域网只读访问");
                u.t(1030, 281, "只监听自动识别的家庭或专用网络 IPv4。");
                u.toggle(1465, 239, running);
                u.row(
                    1031,
                    361,
                    478,
                    0xe701,
                    if running {
                        "服务已开启"
                    } else {
                        "服务未开启"
                    },
                    "开启后生成本机访问地址与临时配对码",
                );
                u.btn(
                    1031,
                    430,
                    482,
                    if running {
                        server["url"].as_str().unwrap_or("")
                    } else {
                        "等待开启局域网服务"
                    },
                    false,
                );
                u.c.rect((1031, 508, 124, 124), 14, 0xffffffff, 0);
                if running {
                    if let Ok(code) =
                        qrcode::QrCode::new(server["url"].as_str().unwrap_or("").as_bytes())
                    {
                        let n = code.width();
                        let step = 124 / (n as i32 + 8);
                        for y in 0..n {
                            for x in 0..n {
                                if code[(x, y)] == qrcode::Color::Dark {
                                    u.c.rect(
                                        (
                                            1093 - step * n as i32 / 2 + step * x as i32,
                                            570 - step * n as i32 / 2 + step * y as i32,
                                            step,
                                            step,
                                        ),
                                        0,
                                        0xff101010,
                                        0,
                                    )
                                }
                            }
                        }
                    }
                } else {
                    u.c.center("等待服务", (1031, 508, 124, 124), 15, 0x415468, false);
                }
                u.b(1173, 514, "连接新设备");
                u.t(1173, 544, "扫码后输入五分钟内有效的配对码");
                u.btn(
                    1173,
                    570,
                    235,
                    if running {
                        if server["pairingExpiresAt"].as_u64().unwrap_or(0)>business::now(){server["pairingCode"].as_str().filter(|s|!s.is_empty()).unwrap_or("请刷新配对码")}else{"已过期，请刷新"}
                    } else {
                        "服务开启后可配对"
                    },
                    false,
                );
                u.btn(1412, 570, 71, "刷新", false);
                if running {
                    u.t(1173, 634, "点击地址或配对码复制");
                }
                let devices = server["devices"]
                    .as_array()
                    .map(|a| a.as_slice())
                    .unwrap_or_default();
                u.b(1032, 679, &format!("已授权设备   {} 台", devices.len()));
                u.btn(1380, 655, 125, "全部撤销", false);
                u.t(
                    1032,
                    754,
                    devices
                        .first()
                        .and_then(|x| x["name"].as_str())
                        .unwrap_or("还没有已授权设备"),
                );
                if !devices.is_empty() {
                    u.btn(1360, 732, 142, "管理设备", false);
                }
                u.c.text("旧书签请改用 17667 端口并重新配对。最多 32 台，授权 30 天。",1032,803,14,u.sub,false);
                u.t(1032, 842, "本功能不经过云端，仅公开实例状态与运行记录。");
                u.btn(1032, 893, 484, "在浏览器中预览远端页面", false)
            }
            6 => {
                let dev = core.developer;
                let y = 219;
                u.c.tools_start(-self.tool_scroll);
                let right = 1187;
                u.h(310, y - 32, "安全与工具");
                for (i, (icon, s, d)) in [
                    (0xe777, "恢复最近备份", "回到上一次配置状态"),
                    (0xea18, "恢复默认 2K120", "使用内置安全恢复点"),
                    (0xe8fd, "整理普通备份", "归档或清理，保留恢复点"),
                    (0xe838, "打开备份目录", "查看所有配置备份"),
                    (0xe946, "打开运行日志", "诊断启动与写入记录"),
                    (0xe9e9, "跳字缩放", "建议范围 0.5–1.8"),
                ]
                .iter()
                .enumerate()
                {
                    let x = 309 + (i % 2) as i32 * 408;
                    let yy = y + (i / 2) as i32 * 93;
                    u.c.icon(*icon, x + 29, yy + 39, 20, u.ink);
                    u.b(x + 63, yy + 26, s);
                    u.t(x + 63, yy + 54, d);
                    if i < 4 {
                        u.hr(x, yy + 91, 400)
                    }
                }
                u.btn(
                    778,
                    y + 258,
                    93,
                    &format!("{:.1}", core.scale as f64 / 10.),
                    false,
                );
                u.btn(882, y + 258, 224, "应用", false);
                let d = y + 315;
                u.c.rect(
                    (307, d, 816, if dev { 504 } else { 62 }),
                    16,
                    if self.dark { 0x6924384b } else { 0x85f1f8ff },
                    u.line,
                );
                u.b(330, d + 31, "开发者选项");
                u.c.icon(if dev { 0xe70e } else { 0xe70d }, 1093, d + 31, 14, u.ink);
                if dev {
                    let update = core.updates();
                    let hot = &state["hot"];
                    for (i, (ic, s)) in [
                        (0xe72c, "组件热更新"),
                        (0xe9e9, "CNB 下载线程"),
                        (0xea8f, "已读公告提醒"),
                        (0xe81e, "游戏脚本补丁"),
                    ]
                    .iter()
                    .enumerate()
                    {
                        let yy = 628 + i as i32 * 81;
                        u.c.icon(*ic, 343, yy, 20, u.blue);
                        u.b(375, yy - 14, s);
                        if i < 3 {
                            u.hr(328, yy + 40, 778)
                        }
                    }
                    u.t(
                        375,
                        641,
                        if upgrade_ui::local_test(update) {"本地测试版不联网检查组件"} else if hot["error"].as_str().is_some_and(|s| !s.is_empty()) {
                            "检查失败，保留已验证组件"
                        } else {
                            "查看原生组件状态和已验证清单"
                        },
                    );
                    u.btn(865, 607, 113, "查看详情", false);
                    if upgrade_ui::local_test(update){let b=(986,607,119,44);u.c.rect(b,13,0x5591a6bb,0);u.c.center("仅本地测试",b,16,u.sub,false);}else{u.btn(986, 607, 119, "检查热更新", true);}
                    u.t(375, 722, "默认 8 线程。服务器限制并发时自动降档。");
                    for (i, n) in [1, 2, 4, 8, 16].iter().enumerate() {
                        u.btn(
                            869 + i as i32 * 47,
                            689,
                            46,
                            &n.to_string(),
                            update["cnbThreads"] == *n,
                        )
                    }
                    u.t(375, 803, "仅影响已读普通公告，常驻公告始终展示。");
                    for (i, s) in ["每天一次", "不再展示", "每次启动"].iter().enumerate()
                    {
                        u.btn(
                            808 + i as i32 * 99,
                            768,
                            98,
                            s,
                            update["noticeMode"] == ["daily", "never", "always"][i],
                        )
                    }
                    let (install,restore,reason)=self.patch_controls();
                    u.t(375,887,reason);
                    u.btn(
                        722,
                        854,
                        122,
                        if core.capture {
                            "主页 / 营地 ▾"
                        } else {
                            "头像  ▾"
                        },
                        false,
                    );
                    if install {u.btn(855,854,130,"手动安装补丁",false);}
                    else {
                        let b=(855,854,130,44);
                        u.c.rect(b,13,0x5591a6bb,0);
                        u.c.center("手动安装补丁",b,15,u.sub,false);
                    }
                    if restore {u.btn(994,854,112,"还原脚本",false)}else{u.c.center("还原脚本",(994,854,112,44),15,u.sub,false)}
                    u.c.rect((327, 929, 777, 73), 12, 0x27ef9921, 0);
                    u.t(345,965,"使用对应功能时会自动安装补丁，无需手动安装。切勿随意安装，以免游戏运行异常。");
                }
                u.c.tools_end();
                if dev {
                    u.c.rect((1141, 180 + self.tool_scroll * 4, 5, 140), 2, 0x88758fa6, 0);
                }
                let x = right + 29;
                u.h(x, y - 12, "本地、离线、可扩展");
                u.t(x, y + 34, "所有配置与实例数据都只在本机处理。");
                u.t(x, y + 63, "局域网副屏只提供配对后的只读状态。");
                for (i, (k, v)) in [
                    ("界面引擎", "Rust · Win32"),
                    ("本地后台", "Rust"),
                    ("版本", &format!("v{}", crate::hub::online::VERSION)[..]),
                ]
                .iter()
                .enumerate()
                {
                    let yy = y + 135 + i as i32 * 58;
                    u.t(x, yy, k);
                    u.b(x + 164, yy, v);
                    u.hr(x, yy + 25, 312)
                }
                u.c.icon(0xe7ef, x + 12, y + 355, 21, u.ink);
                u.b(x + 39, y + 355, "请我喝杯咖啡");

                u.t(x, y + 620, "如果这个工具帮你省下一些折腾时间，");
                u.t(x, y + 647, "有余力的话，可以支持一杯咖啡。")
            }
            7 => {
                let update = core.updates();
                u.h(317, 235, "程序更新");
                u.t(317,266,&upgrade_ui::info_line(update));
                u.hr(317, 296, 594);
                u.row(
                    317,
                    345,
                    594,
                    0xe72c,
                    upgrade_ui::phase_title(update),
                    &upgrade_ui::phase_detail(update),
                );
                if !upgrade_ui::release_allowed(update) {
                    u.h(317,438,if upgrade_ui::local_test(update){"此便携版只用于本地测试"}else{"请使用正式安装版"});
                    u.t(317,477,"不提供正式版本下载、安装或在线升级。");
                    u.t(317,507,"已有本地数据与工具功能不受影响。");
                    u.t(317,550,"正式发行只提供安装版，安装版可原位升级。");
                } else {
                if self.release_check_enabled(){u.btn(775,319,127,if matches!(update["phase"].as_str(),Some("install_failed"|"error")){"重新检查"}else{"立即检查"},true);}
                else {let b=(775,319,127,44);u.c.rect(b,13,0x5591a6bb,0);u.c.center(&upgrade_ui::check_label(update),b,16,u.sub,false);}
                if let Some(p)=upgrade_ui::meter(update) {
                    u.c.rect((317,377,594,6),3,if u.dark {0xff425269} else {0xffc6d9e6},0);
                    if p>0{u.c.rect((317,377,(594*p/100) as i32,6),3,0xff0078d4,0);}
                }
                let controls_enabled=self.release_check_enabled();
                u.t(317, 410, "检查频率");
                u.t(611, 410, "下载源");
                u.update_control(
                    317,
                    437,
                    270,
                    match update["frequency"].as_str() {
                        Some("weekly") => "启动时及每周    ▾",
                        Some("daily") => "启动时及每天    ▾",
                        Some("monthly") => "启动时及每月    ▾",
                        _ => "仅启动时    ▾",
                    },
                    controls_enabled,
                );
                u.update_control(
                    611,
                    437,
                    297,
                    match update["updateSource"].as_str() {
                        Some("cnb") => "CNB 国内 CDN   ▾",
                        Some("github") => "GitHub   ▾",
                        Some("gitee") => "Gitee   ▾",
                        _ => "自动选择   ▾",
                    },
                    controls_enabled,
                );
                let (name,detail)=upgrade_ui::route_used(update);
                let detail_text=if update["phase"]=="downloading" && matches!(update["activeSource"].as_str(),Some("github"|"gitee"|"cnb")){
                    // This string contains only our short bounded source/attempt/mode/threads labels.
                    // Character-count clipping hides the final thread unit on mixed CJK/Latin routes.
                    detail.clone()
                }else{backend::trim(&detail,24)};
                u.row(317,538,594,0xe701,&name,&detail_text);
                u.c.text("启动器直连下载，不读取系统代理或环境代理设置。",317,574,14,u.sub,false);
                u.update_control(797,518,109,"重新检测",controls_enabled);
                u.h(317, 620, "版本说明");u.btn(703,597,209,"查看完整版本说明",false);

                let lines = notes(update);
                let count = if update["awaitingConsent"] == true || upgrade_ui::manual_file(update).is_some() {
                    6
                } else {
                    9
                };
                let first = self.note_scroll.min(lines.len().saturating_sub(count));
                for (i, line) in lines.iter().skip(first).take(count).enumerate() {
                    let clean = line.trim_start_matches('#').replace("**", "");
                    u.c.text(
                        clean.trim(),
                        317,
                        661 + i as i32 * 30,
                        16,
                        u.ink,
                        line.starts_with('#') || line.starts_with("**"),
                    );
                }
                if lines.len() > count {
                    u.c.rect(
                        (
                            916,
                            651 + (first * (count * 30 - 55) / (lines.len() - count)) as i32,
                            5,
                            55,
                        ),
                        2,
                        0x99758fa6,
                        0,
                    );
                }
                if update["awaitingConsent"] == true {
                    u.btn(317, 834, 275, upgrade_ui::offer_label(update), true);
                    u.btn(609, 834, 152, "稍后再说", false)
                } else if upgrade_ui::manual_file(update).is_some(){u.btn(317,834,275,if update["installKind"]=="portable"{"查看更新包位置"}else{"查看安装包位置"},true);}
                }
                u.h(1003, 235, "公告记录");
                u.t(1003, 266, "保存在本机的已验证公告");
                u.hr(1003, 295, 530);
                self.notice_rows(u.c, true, 1003, 342, 527, u.ink, u.sub, u.blue);
                if core.list(true).len() > 6 {
                    u.btn(1265, 877, 114, "上一页", false);
                    u.btn(1394, 877, 118, "下一页", false)
                }
            }
            _ => {}
        }
    }
}

pub fn schedule_label(state: &serde_json::Value, p: usize) -> String {
    let policy = &state["policy"]["policies"];

    let v = &policy[PRESETS[p]];
    let a = match v["priority"].as_str() {
        Some("high") => "高",
        Some("idle") => "低",
        Some("aboveNormal") => "高于正常",
        Some("belowNormal") => "低于正常",
        _ => "正常",
    };
    let b = match v["cpuMode"].as_str() {
        Some("performance") => "性能核心",
        Some("efficiency") => "能效核心",
        Some("all") => "全核心",
        _ => "系统管理",
    };
    format!("{a} · {b}")
}
pub fn notes(update: &V) -> Vec<String> {
    flyout::wrap(
        update["releaseNotes"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("暂无版本说明。"),
        62,
    )
}
