//! Native tools catalogue, settings detail and developer log. No input hooks live here.
use crate::draw::Canvas;
type Rect = (i32, i32, i32, i32);
const X: i32 = 286;
const RIGHT: i32 = 1559;
const TOP: i32 = 205;
const BOTTOM: i32 = 942;
const FILTERS: [&str; 7] = ["全部来源", "诊断", "视觉", "长按", "输入", "输出", "日志"];
#[derive(Clone, Copy)]
struct ToolEntry {
    id: usize,
    name: &'static str,
    description: &'static str,
    icon: u32,
}
const TOOL_CATALOGUE: [ToolEntry; 1] = [ToolEntry {
    id: 16100,
    name: "游隼开镜连狙",
    description: "左键连点、技能识别与快捷键设置。",
    icon: 0xe7fc,
}];
#[derive(Clone, Debug, Default)]
pub struct LogRow {
    pub id: u64,
    pub time: String,
    pub level: String,
    pub source: String,
    pub message: String,
}
#[derive(Clone, Debug)]
pub struct Model {
    pub enabled: bool,
    pub visual: bool,
    pub cps: i32,
    pub hold_ms: i32,
    pub hotkey: String,
    pub target: String,
    pub diagnostic: bool,
    pub pinned: bool,
    pub manual_log: bool,
    pub effective_log: bool,
    pub diag_status: String,
    pub visual_status: String,
    pub failure_status: String,
    pub output_status: String,
    pub rows: Vec<LogRow>,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            enabled: false,
            visual: false,
            cps: 8,
            hold_ms: 220,
            hotkey: "Ctrl + Alt + F8".into(),
            target: String::new(),
            diagnostic: false,
            pinned: false,
            manual_log: false,
            effective_log: false,
            diag_status: String::new(),
            visual_status: String::new(),
            failure_status: String::new(),
            output_status: String::new(),
            rows: vec![],
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Ink,
    Sub,
    Accent,
    Quiet,
}
#[derive(Clone)]
enum Kind {
    Card(bool),
    Rule,
    Text(String, i32, Tone, bool, bool),
    Icon(u32),
    Button(String, bool),
    Switch(bool),
    Hotkey(String),
    Hit,
    Badge(String, bool),
}
#[derive(Clone)]
struct Node {
    b: Rect,
    k: Kind,
    id: usize,
    enabled: bool,
}
#[derive(Default)]
struct Sheet {
    n: Vec<Node>,
    footer: i32,
    log: Option<Rect>,
}
impl Sheet {
    fn lock_running(&mut self, m: &Model) {
        for n in &mut self.n {
            if ((m.enabled || m.diagnostic) && (16111..=16118).contains(&n.id))
                || (m.diagnostic && n.id == 16110)
                || (m.enabled && !m.diagnostic && n.id == 16121)
            {
                n.enabled = false
            }
        }
    }
    fn add(&mut self, b: Rect, k: Kind, id: usize) {
        if b.2 > 0 && b.3 > 0 {
            self.n.push(Node {
                b,
                k,
                id,
                enabled: true,
            })
        }
    }
    fn text(&mut self, b: Rect, s: &str, size: i32, t: Tone, bold: bool) {
        self.add(b, Kind::Text(s.to_string(), size, t, bold, false), 0)
    }
    fn centered(&mut self, b: Rect, s: &str, size: i32, t: Tone, bold: bool) {
        self.add(b, Kind::Text(s.to_string(), size, t, bold, true), 0)
    }
    fn card(&mut self, b: Rect, tint: bool) {
        self.add(b, Kind::Card(tint), 0)
    }
    fn rule(&mut self, x: i32, y: i32, w: i32) {
        self.add((x, y, w, 1), Kind::Rule, 0)
    }
    fn btn(&mut self, b: Rect, s: &str, id: usize, main: bool, enabled: bool) {
        self.add(b, Kind::Button(s.to_owned(), main), id);
        self.n.last_mut().unwrap().enabled = enabled
    }
    fn switch(&mut self, b: Rect, on: bool, id: usize, en: bool) {
        self.add(b, Kind::Switch(on), id);
        self.n.last_mut().unwrap().enabled = en
    }
    fn title(&mut self, x: i32, y: i32, w: i32, s: &str, icon: u32) {
        self.add((x, y, 27, 28), Kind::Icon(icon), 0);
        self.text((x + 36, y, w - 36, 28), s, 21, Tone::Ink, true)
    }
    fn des(&mut self, x: i32, y: i32, w: i32, s: &str) {
        self.text((x, y, w, 25), s, 16, Tone::Sub, false)
    }
    fn linepair(&mut self, x: i32, y: i32, w: i32, a: &str, b: &str) {
        self.text((x, y, w, 28), a, 18, Tone::Ink, true);
        self.des(x, y + 29, w, b)
    }
    fn paragraphs(&mut self, x: i32, y: i32, w: i32, text: &str, size: i32, lines: usize) {
        for (i, s) in wrap(text, w, size, lines).iter().enumerate() {
            self.text(
                (x, y + i as i32 * (size + 7), w, size + 7),
                s,
                size,
                Tone::Sub,
                false,
            )
        }
    }
}
fn wrap(s: &str, w: i32, font: i32, max: usize) -> Vec<String> {
    if s.is_empty() || max == 0 {
        return vec![];
    }
    let mut lines = vec![];
    let mut line = String::new();
    let mut used = 0;
    for c in s.chars() {
        let cw = if c.is_ascii() { font * 3 / 5 } else { font };
        if c == '\n' || used + cw > w.max(font) {
            lines.push(std::mem::take(&mut line));
            used = 0;
            if lines.len() == max {
                if let Some(last) = lines.last_mut() {
                    last.pop();
                    last.push('…')
                }
                return lines;
            }
            if c == '\n' {
                continue;
            }
        }
        line.push(c);
        used += cw
    }
    if !line.is_empty() {
        lines.push(line)
    }
    lines
}
fn intersect((x, y, w, h): Rect, (a, b, c, d): Rect) -> Option<Rect> {
    let l = x.max(a);
    let t = y.max(b);
    let r = (x + w).min(a + c);
    let z = (y + h).min(b + d);
    (r > l && z > t).then_some((l, t, r - l, z - t))
}
fn inside((x, y, w, h): Rect, a: i32, b: i32) -> bool {
    a >= x && a < x + w && b >= y && b < y + h
}
fn fallback<'a>(s: &'a str, d: &'a str) -> &'a str {
    if s.trim().is_empty() {
        d
    } else {
        s
    }
}
fn clamp_scroll(offset: i32, content: i32, visible: i32) -> i32 {
    offset.clamp(0, (content - visible).max(0))
}
fn y_thumb(track: i32, max: i32, offset: i32) -> (i32, i32) {
    let size = (track as i64 * track as i64 / (track + max).max(1) as i64) as i32;
    let size = size.clamp(26.min(track), track);
    let pos = (track - size) as i64 * offset as i64 / max.max(1) as i64;
    (pos as i32, size)
}
#[derive(Clone, Copy)]
struct Active {
    id: usize,
    screen: Rect,
    raw: Rect,
    fixed: bool,
}
#[derive(Default)]
pub struct ToolUi {
    pub detail: bool,
    pub expanded: bool,
    filter: usize,
    picker: bool,
    grid_px: i32,
    dpi: u32,
    list_off: i32,
    detail_off: i32,
    row_off: i32,
    tail: bool,
    max: i32,
    log_max: i32,
    hit_regions: Vec<Active>,
    log_hit: Option<Rect>,
    outer_track: Option<Rect>,
    inner_track: Option<Rect>,
    drag: Option<(bool, i32, i32)>,
    last_focus: usize,
    list_store: i32,
}
impl ToolUi {
    pub fn set_viewport(&mut self, width_px: i32, dpi: u32) {
        self.grid_px = width_px;
        self.dpi = dpi.max(96)
    }
    pub fn is_detail(&self) -> bool {
        self.detail
    }
    pub fn requested_focus(&self) -> usize {
        if self.last_focus == 0 {
            if self.detail {
                16101
            } else {
                16100
            }
        } else {
            self.last_focus
        }
    }
    fn off(&self) -> i32 {
        if self.detail {
            self.detail_off
        } else {
            self.list_off
        }
    }
    fn set_off(&mut self, n: i32) {
        let v = n.clamp(0, self.max);
        if self.detail {
            self.detail_off = v
        } else {
            self.list_off = v
        }
    }
    fn list(&self, w: i32, m: &Model) -> Sheet {
        self.catalogue(w, &TOOL_CATALOGUE, m.enabled)
    }
    fn catalogue(&self, w: i32, entries: &[ToolEntry], enabled: bool) -> Sheet {
        let mut s = Sheet::default();
        s.text((0, 8, w - 135, 36), "当前工具", 22, Tone::Ink, true);
        s.add(
            (116, 11, 76, 29),
            Kind::Badge(format!("{} 项", entries.len()), false),
            0,
        );
        for (index, entry) in entries.iter().enumerate() {
            let y = 63 + index as i32 * 121;
            let on = entry.id == 16100 && enabled;
            s.card((0, y, w - 14, 107), false);
            s.add((0, y, w - 14, 107), Kind::Hit, entry.id);
            s.card((22, y + 21, 63, 63), true);
            s.add((35, y + 35, 37, 36), Kind::Icon(entry.icon), 0);
            s.text(
                (109, y + 18, (w - 330).max(100), 33),
                entry.name,
                22,
                Tone::Ink,
                true,
            );
            s.text(
                (109, y + 56, (w - 330).max(100), 27),
                entry.description,
                17,
                Tone::Sub,
                false,
            );
            s.add(
                (w - 172, y + 38, 89, 33),
                Kind::Badge(if on { "已启用" } else { "已停用" }.into(), on),
                0,
            );
            s.add((w - 56, y + 43, 24, 24), Kind::Icon(0xe76c), 0)
        }
        s.footer = 71 + entries.len() as i32 * 121;
        s
    }
    fn section(&self, s: &mut Sheet, x: i32, y: i32, w: i32, h: i32, title: &str, ic: u32) {
        s.card((x, y, w, h), false);
        s.title(x + 22, y + 16, w - 44, title, ic)
    }
    fn params(&self, s: &mut Sheet, x: i32, y: i32, w: i32, m: &Model) {
        self.section(s, x, y, w, 208, "连点参数", 0xe9e9);
        let r = x + w - 180;
        s.linepair(x + 22, y + 59, w - 218, "连点频率", "每秒重复点击的次数。");
        self.step(
            s,
            r,
            y + 65,
            m.cps,
            "次/秒",
            16111,
            16112,
            m.cps > 2,
            m.cps < 16,
        );
        s.rule(x + 22, y + 126, w - 44);
        s.linepair(
            x + 22,
            y + 138,
            w - 218,
            "长按时间",
            "继续按住多久进入连点。",
        );
        self.step(
            s,
            r,
            y + 143,
            m.hold_ms,
            "毫秒",
            16113,
            16114,
            m.hold_ms > 100,
            m.hold_ms < 600,
        )
    }
    fn step(
        &self,
        s: &mut Sheet,
        x: i32,
        y: i32,
        v: i32,
        unit: &str,
        minus: usize,
        plus: usize,
        lo: bool,
        hi: bool,
    ) {
        s.btn((x, y, 32, 33), "−", minus, false, lo);
        s.centered((x + 34, y, 50, 33), &v.to_string(), 17, Tone::Ink, true);
        s.btn((x + 85, y, 32, 33), "+", plus, false, hi);
        s.text((x + 122, y, 53, 33), unit, 15, Tone::Sub, false)
    }
    fn keys(&self, s: &mut Sheet, x: i32, y: i32, w: i32, m: &Model) {
        self.section(s, x, y, w, 208, "快捷键", 0xe765);
        s.linepair(
            x + 22,
            y + 59,
            w - 226,
            "启用 / 停用",
            "点击右侧，按键录入。",
        );
        s.add(
            (x + w - 201, y + 62, 180, 40),
            Kind::Hotkey(fallback(&m.hotkey, "Ctrl + Alt + F8").into()),
            16116,
        );
        s.rule(x + 22, y + 126, w - 44);
        s.text(
            (x + 22, y + 143, w - 230, 32),
            "紧急停用",
            18,
            Tone::Ink,
            true,
        );
        s.text(
            (x + w - 210, y + 143, 153, 32),
            "Ctrl + Alt + F11",
            17,
            Tone::Ink,
            false,
        );
        s.text((x + w - 62, y + 143, 45, 32), "固定", 15, Tone::Sub, false)
    }
    fn skill(&self, s: &mut Sheet, x: i32, y: i32, w: i32, m: &Model) {
        self.section(s, x, y, w, 182, "技能处理", 0xe7ba);
        s.text(
            (x + 22, y + 57, w - 112, 27),
            "识别「高压水弹」",
            18,
            Tone::Ink,
            true,
        );
        s.paragraphs(
            x + 22,
            y + 90,
            w - 108,
            "技能期间保持左键按下；结束后若仍按住则恢复连点。",
            16,
            2,
        );
        s.switch((x + w - 75, y + 68, 53, 30), m.visual, 16115, true);
        s.rule(x + 22, y + 137, w - 44);
        s.des(
            x + 22,
            y + 145,
            w - 44,
            "视觉识别默认关闭，仅对当前游戏窗口生效。",
        )
    }
    fn game(&self, s: &mut Sheet, x: i32, y: i32, w: i32, m: &Model) {
        self.section(s, x, y, w, 182, "游戏窗口", 0xe7c1);
        s.linepair(
            x + 22,
            y + 54,
            w - 165,
            "目标进程",
            fallback(&m.target, "自动识别《明日之后》"),
        );
        s.btn(
            (x + w - 129, y + 63, 106, 36),
            "选择 EXE",
            16117,
            false,
            true,
        );
        s.rule(x + 22, y + 120, w - 44);
        s.text(
            (x + 22, y + 130, w - 44, 22),
            "仅在游戏前台生效",
            16,
            Tone::Ink,
            true,
        );
        s.text(
            (x + 22, y + 152, w - 44, 22),
            "松开左键或切换到其他窗口，立即停止本次连点。",
            15,
            Tone::Sub,
            false,
        )
    }
    fn detail_sheet(&self, w: i32, narrow: bool, m: &Model, rows: &[&LogRow]) -> Sheet {
        let mut s = Sheet::default();
        let w = w - 14;
        let g = 16;
        s.card((0, 0, w, 104), false);
        s.add((20, 23, 57, 57), Kind::Card(true), 0);
        s.add((32, 35, 34, 34), Kind::Icon(0xe7fc), 0);
        s.text((96, 14, w - 265, 37), "游隼开镜连狙", 26, Tone::Ink, true);
        s.paragraphs(
            96,
            54,
            w - 265,
            "短按正常点击，长按超过设定时间后重复点击。",
            17,
            2,
        );
        s.add(
            (w - 166, 34, 84, 33),
            Kind::Badge(
                if m.enabled { "已启用" } else { "已停用" }.into(),
                m.enabled,
            ),
            0,
        );
        s.switch((w - 71, 36, 50, 28), m.enabled, 16110, true);
        let y = 120;
        let dev_y = if narrow {
            self.params(&mut s, 0, y, w, m);
            self.keys(&mut s, 0, y + 224, w, m);
            self.skill(&mut s, 0, y + 448, w, m);
            self.game(&mut s, 0, y + 646, w, m);
            y + 844
        } else {
            let half = (w - g) / 2;
            self.params(&mut s, 0, y, half, m);
            self.keys(&mut s, half + g, y, w - half - g, m);
            self.skill(&mut s, 0, y + 224, half, m);
            self.game(&mut s, half + g, y + 224, w - half - g, m);
            y + 422
        };
        let dev = dev_y;
        s.card((0, dev, w, 59), false);
        s.add((0, dev, w, 59), Kind::Hit, 16120);
        s.add((22, dev + 15, 27, 28), Kind::Icon(0xe943), 0);
        s.text(
            (60, dev + 10, w - 145, 39),
            "开发者选项",
            20,
            Tone::Ink,
            true,
        );
        s.add(
            (w - 51, dev + 18, 24, 24),
            Kind::Icon(if self.expanded { 0xe70e } else { 0xe70d }),
            0,
        );
        if !self.expanded {
            s.footer = dev + 76;
            return s;
        }
        let mut yy = dev + 67;
        s.card((0, yy, w, 88), false);
        s.text((21, yy + 10, w - 110, 29), "固定到托盘", 19, Tone::Ink, true);
        s.des(21, yy + 43, w - 110, "右键启动器托盘图标可开启或关闭连点。");
        s.switch((w - 71, yy + 30, 50, 28), m.pinned, 16127, true);
        yy += 98;
        let dh = if narrow { 136 } else { 92 };
        s.card((0, yy, w, dh), false);
        s.text(
            (21, yy + 10, w - 44, 29),
            "连狙视觉可用性测试",
            19,
            Tone::Ink,
            true,
        );
        s.des(
            21,
            yy + 43,
            if narrow { w - 44 } else { w - 470 },
            if m.enabled && !m.diagnostic {
                "开始视觉诊断前，请先停用正常连点。"
            } else {
                "只测试技能视觉识别是否可用，不触发连狙。"
            },
        );
        let sy = if narrow { yy + 83 } else { yy + 26 };
        let stx = if narrow { 21 } else { w - 382 };
        s.text((stx, sy, 86, 34), "诊断状态", 15, Tone::Sub, false);
        s.text(
            (stx + 86, sy, (w - 155 - stx - 86).max(32), 34),
            fallback(
                &m.diag_status,
                if m.diagnostic {
                    "诊断中"
                } else {
                    "未测试"
                },
            ),
            16,
            if m.diagnostic {
                Tone::Accent
            } else {
                Tone::Ink
            },
            true,
        );
        s.btn(
            (w - 144, sy, 122, 36),
            if m.diagnostic {
                "停止诊断"
            } else {
                "开始诊断"
            },
            16121,
            false,
            true,
        );
        yy += dh + 12;
        s.card((0, yy, w, 96), false);
        s.text((21, yy + 12, w - 248, 29), "运行日志", 20, Tone::Ink, true);
        let log_desc = if m.diagnostic {
            "诊断期间自动记录；结束后恢复手动开关原状。"
        } else {
            "默认关闭；正常连点和视觉识别时均可手动记录，不必进入诊断。"
        };
        s.paragraphs(21, yy + 49, w - 209, log_desc, 16, 2);
        s.add(
            (w - 189, yy + 28, 104, 34),
            Kind::Badge(
                if m.diagnostic {
                    "诊断记录中"
                } else if m.manual_log {
                    "手动记录中"
                } else {
                    "已关闭"
                }
                .into(),
                m.effective_log,
            ),
            0,
        );
        s.switch(
            (w - 71, yy + 32, 50, 28),
            m.effective_log,
            16122,
            !m.diagnostic,
        );
        yy += 108;
        let h = 111;
        let half = if narrow { w } else { (w - g) / 2 };
        let sx = if narrow { 0 } else { half + g };
        let sy = if narrow { yy + h + 10 } else { yy };
        s.card((0, yy, half, h), true);
        s.title(20, yy + 12, half - 40, "视觉与长按诊断", 0xe7ba);
        s.paragraphs(
            21,
            yy + 49,
            half - 42,
            fallback(&m.visual_status, "暂无诊断记录"),
            15,
            2,
        );
        s.card((sx, sy, w - sx, h), true);
        s.title(sx + 20, sy + 12, w - sx - 40, "许可与实际输出", 0xe9e9);
        s.paragraphs(
            sx + 21,
            sy + 45,
            w - sx - 42,
            fallback(&m.output_status, "暂无处理记录"),
            15,
            2,
        );
        s.des(
            sx + 21,
            sy + 82,
            w - sx - 42,
            "入队不等于游戏收到；耗时为工具内部统计。",
        );
        yy = sy + h + 12;
        // Keep the last actual diagnostic failure visible even after switching
        // focus back to the launcher. No raw paths or captured content appear.
        if !m.failure_status.is_empty() {
            let err_h = 116;
            s.card((0, yy, w, err_h), true);
            s.title(20, yy + 10, w - 40, "最近一次诊断错误", 0xe783);
            s.paragraphs(21, yy + 44, w - 42, &m.failure_status, 15, 3);
            yy += err_h + 12;
        }
        let mut y = yy + 15;
        let gap = 9;
        let pad = 21;
        s.text((pad, y, w - 42, 31), "日志信息流", 20, Tone::Ink, true);
        y += 33;
        let mode = if m.effective_log {
            if m.diagnostic {
                "诊断记录中"
            } else {
                "手动记录中"
            }
        } else if m.rows.is_empty() {
            "日志关闭，尚无记录"
        } else {
            "日志已关闭；保留本次已有记录"
        };
        s.des(pad, y, w - 42, mode);
        y += 35;
        s.btn(
            (pad, y, 138, 35),
            &format!("{}  ▾", FILTERS[self.filter]),
            16123,
            false,
            true,
        );
        if w < 560 {
            y += 43
        }
        let bx = if w < 560 { pad } else { w - pad - 324 };
        s.btn((bx, y, 100, 35), "查看最新", 16124, false, !rows.is_empty());
        s.btn(
            (bx + 108, y, 100, 35),
            "复制全部",
            16125,
            false,
            !m.rows.is_empty(),
        );
        s.btn(
            (bx + 216, y, 108, 35),
            "导出日志",
            16126,
            false,
            !m.rows.is_empty(),
        );
        y += 45;
        if self.picker {
            let n = if w >= 840 { 7 } else { 4 };
            let cw = ((w - 42 - (n - 1) * gap) / n).min(139);
            for (i, f) in FILTERS.iter().enumerate() {
                s.btn(
                    (
                        pad + (i as i32 % n) * (cw + gap),
                        y + (i as i32 / n) * 39,
                        cw,
                        32,
                    ),
                    f,
                    16130 + i,
                    self.filter == i,
                    true,
                )
            }
            y += ((7 + n - 1) / n) * 39 + 4
        }
        let col0 = pad + 10;
        let cw = (w - 2 * pad) / 16;
        let c1 = col0 + (cw * 2).clamp(77, 142);
        let c2 = c1 + (cw * 2).clamp(54, 80);
        let c3 = c2 + (cw * 2).clamp(56, 89);
        s.card((pad, y, w - 42, 33), true);
        for (x, tx, ww) in [
            (col0, "时间", c1 - col0 - 5),
            (c1, "级别", c2 - c1 - 4),
            (c2, "来源", c3 - c2 - 4),
            (c3, "消息", w - pad - c3 - 12),
        ] {
            s.text((x, y, ww, 33), tx, 15, Tone::Sub, true)
        }
        y += 37;
        let rh = 37;
        let shown = 4i32;
        let log_box = (pad, y, w - pad * 2, shown * rh);
        s.log = Some(log_box);
        if rows.is_empty() {
            let (t, d) = if m.rows.is_empty() {
                (
                    "尚无日志",
                    if m.effective_log {
                        "记录已开启，正在等待实际事件。"
                    } else {
                        "手动开启运行日志或启动视觉诊断后，这里会显示记录。"
                    },
                )
            } else {
                ("无匹配记录", "请选择其他来源或查看全部记录。")
            };
            s.centered((pad, y + 37, w - pad * 2, 28), t, 19, Tone::Sub, true);
            s.centered((pad, y + 68, w - pad * 2, 27), d, 16, Tone::Sub, false)
        } else {
            let idx = if self.tail {
                rows.len().saturating_sub(shown as usize)
            } else {
                (self.row_off.max(0) as usize).min(rows.len().saturating_sub(shown as usize))
            };
            for (j, row) in rows.iter().skip(idx).take(shown as usize).enumerate() {
                let ry = y + j as i32 * rh;
                s.text(
                    (col0, ry, c1 - col0 - 5, rh),
                    &row.time,
                    15,
                    Tone::Sub,
                    false,
                );
                s.text((c1, ry, c2 - c1 - 4, rh), &row.level, 15, Tone::Ink, false);
                s.text(
                    (c2, ry, c3 - c2 - 4, rh),
                    &row.source,
                    15,
                    Tone::Accent,
                    false,
                );
                s.text(
                    (c3, ry, w - pad - c3 - 20, rh),
                    &row.message,
                    16,
                    Tone::Ink,
                    false,
                );
                s.rule(pad, ry + rh - 1, w - pad * 2 - 14)
            }
        }
        y += shown * rh + 7;
        s.text(
            (pad, y, w - 42, 26),
            &format!("{} 条记录  ·  共 {} 条", rows.len(), m.rows.len()),
            15,
            Tone::Sub,
            false,
        );
        s.n.insert(
            s.n.iter()
                .position(|n| n.b.1 == yy + 15)
                .unwrap_or(s.n.len()),
            Node {
                b: (0, yy, w, y + 40 - yy),
                k: Kind::Card(false),
                id: 0,
                enabled: true,
            },
        );
        s.footer = y + 56;
        s
    }
    fn head(&self, w: i32) -> Sheet {
        let mut s = Sheet::default();
        if self.detail {
            s.btn((0, 78, 163, 42), "‹  返回工具列表", 16101, false, true);
            s.text(
                (179, 80, w - 390, 40),
                "工具  /  游隼开镜连狙",
                16,
                Tone::Sub,
                false,
            );
            s.text((0, 132, w - 220, 54), "工具详情", 34, Tone::Ink, true);
            s.btn((w - 147, 139, 130, 42), "保存设置", 16118, true, true)
        } else {
            s.text((0, 76, w - 30, 52), "工具", 34, Tone::Ink, true);
            s.des(1, 142, w - 35, "选择一个工具，进入独立功能模块。")
        }
        s
    }
    pub fn paint(&mut self, c: &mut Canvas, m: &Model, dark: bool, hover: usize, focus: usize) {
        let (sx, sy) = c.editor_scale();
        let k = (sy / sx.max(0.01)).clamp(0.35, 4.0);
        let w = (((RIGHT - X) as f64) / k).floor() as i32;
        let dp = if self.grid_px > 0 {
            self.grid_px as i64 * 96 / self.dpi.max(96) as i64
        } else {
            (sx * 1600.) as i64
        };
        let narrow = dp < 1020 || w < 930;
        let filtered: Vec<&LogRow> = if self.detail && self.expanded {
            m.rows
                .iter()
                .filter(|r| self.filter == 0 || r.source == FILTERS[self.filter])
                .collect()
        } else {
            vec![]
        };
        self.log_max = (filtered.len() as i32 - 4).max(0);
        self.row_off = if self.tail {
            self.log_max
        } else {
            self.row_off.clamp(0, self.log_max)
        };
        let mut header = self.head(w);
        let mut sheet = if self.detail {
            self.detail_sheet(w, narrow, m, &filtered)
        } else {
            self.list(w, m)
        };
        header.lock_running(m);
        sheet.lock_running(m);
        self.max = clamp_scroll(i32::MAX, sheet.footer, BOTTOM - TOP);
        self.set_off(self.off());
        let off = self.off();
        let screen = |r: Rect, dy: i32| -> Rect {
            let (x, y, a, b) = r;
            let x0 = (x as f64 * k).round() as i32;
            let x1 = ((x + a) as f64 * k).round() as i32;
            (X + x0, y + dy, x1 - x0, b)
        };
        let clip = (X, TOP, RIGHT - X, BOTTOM - TOP);
        self.hit_regions.clear();
        self.outer_track = None;
        self.inner_track = None;
        self.log_hit = None;
        for (s, dy, cl, fixed) in [
            (&sheet, TOP - off, clip, false),
            (&header, 0, (X, 66, RIGHT - X, TOP - 66), true),
        ] {
            for n in &s.n {
                let raw = screen(n.b, dy);
                let clipped = intersect(raw, cl);
                if n.id != 0 && n.enabled {
                    self.hit_regions.push(Active {
                        id: n.id,
                        screen: clipped.unwrap_or((0, 0, 0, 0)),
                        raw,
                        fixed,
                    });
                }
                if let Some(vis) = clipped {
                    draw_node(
                        c,
                        n,
                        raw,
                        vis,
                        dark,
                        hover == n.id && n.id != 0,
                        focus == n.id && n.id != 0,
                    )
                }
            }
        }
        let p = Palette::new(dark);
        if self.max > 0 {
            let t = (RIGHT - 10, TOP + 2, 8, BOTTOM - TOP - 4);
            self.outer_track = Some(t);
            c.rect(t, 4, p.soft, 0);
            let (y, h) = y_thumb(t.3, self.max, off);
            c.rect((t.0, t.1 + y, t.2, h), 4, p.thumb, 0)
        }
        if let Some(raw) = sheet.log.map(|r| screen(r, TOP - off)) {
            self.log_hit = intersect(raw, clip);
            if self.log_max > 0 {
                let t = (raw.0 + raw.2 - 9, raw.1 + 1, 8, raw.3 - 2);
                self.inner_track = Some(t);
                if let Some(vis) = intersect(t, clip) {
                    c.rect(vis, 4, p.soft, 0)
                }
                let px = self.log_max * 37;
                let (y, h) = y_thumb(t.3, px, self.row_off * 37);
                if let Some(vis) = intersect((t.0, t.1 + y, 8, h), clip) {
                    c.rect(vis, 4, p.thumb, 0)
                }
            }
        }
    }
    pub fn hit(&self, x: i32, y: i32) -> usize {
        if self
            .outer_track
            .is_some_and(|b| inside((b.0 - 3, b.1, b.2 + 6, b.3), x, y))
        {
            return 16160;
        }
        if self
            .inner_track
            .is_some_and(|b| inside((b.0 - 3, b.1, b.2 + 6, b.3), x, y))
            && self.log_hit.is_some_and(|b| inside(b, x, y))
        {
            return 16161;
        }
        self.hit_regions
            .iter()
            .rev()
            .find(|i| inside(i.screen, x, y))
            .map_or(0, |i| i.id)
    }
    pub fn wheel(&mut self, x: i32, y: i32, delta: i32) -> bool {
        if delta == 0 || !inside((X, TOP, RIGHT - X, BOTTOM - TOP), x, y) {
            return false;
        }
        if self.log_hit.is_some_and(|r| inside(r, x, y)) && self.log_max > 0 {
            let steps = (delta.unsigned_abs() / 120).max(1).min(10) as i32;
            let n = (self.row_off - delta.signum() * 3 * steps).clamp(0, self.log_max);
            if n != self.row_off {
                self.row_off = n;
                self.tail = n == self.log_max;
                return true;
            }
        }
        let prev = self.off();
        self.set_off(
            prev.saturating_sub(delta.clamp(-1200, 1200) * 72 / 120)
                .saturating_sub(if delta.abs() < 2 { delta.signum() } else { 0 }),
        );
        self.off() != prev
    }
    pub fn action(&mut self, id: usize) -> bool {
        match id {
            16100 => {
                self.list_store = self.list_off;
                self.detail = true;
                self.detail_off = 0;
                self.last_focus = 16101
            }
            16101 => {
                self.detail = false;
                self.list_off = self.list_store;
                self.picker = false;
                self.last_focus = 16100
            }
            16120 => {
                self.expanded = !self.expanded;
                self.picker = false;
                self.last_focus = id
            }
            16123 => {
                self.picker = !self.picker;
                self.last_focus = id
            }
            16124 => {
                self.row_off = self.log_max;
                self.tail = true;
                self.last_focus = id
            }
            16130..=16136 => {
                self.filter = id - 16130;
                self.picker = false;
                self.row_off = 0;
                self.tail = false;
                self.last_focus = 16123
            }
            16160 | 16161 => {}
            _ => return false,
        }
        true
    }
    pub fn key(&mut self, vk: usize, shift: bool, focused: usize) -> Option<(usize, bool)> {
        match vk {
            0x1b if self.picker => {
                self.picker = false;
                return Some((16123, false));
            }
            0x1b if self.detail => return Some((16101, true)),
            0x0d | 0x20 if self.hit_regions.iter().any(|a| a.id == focused) => {
                return Some((focused, true))
            }
            0x21 | 0x22 | 0x23 | 0x24 | 0x26 | 0x28 => {
                self.set_off(match vk {
                    0x21 => self.off() - 640,
                    0x22 => self.off() + 640,
                    0x23 => self.max,
                    0x24 => 0,
                    0x26 => self.off() - 52,
                    _ => self.off() + 52,
                });
                return Some((focused, false));
            }
            0x09 => {
                if self.hit_regions.is_empty() {
                    return None;
                }
                let mut ids: Vec<Active> = self.hit_regions.clone();
                ids.sort_by_key(|a| (!a.fixed, a.raw.1, a.raw.0));
                let len = ids.len();
                let pos = ids.iter().position(|a| a.id == focused);
                let idx = match pos {
                    None if shift => len - 1,
                    None => 0,
                    Some(p) if shift => (p + len - 1) % len,
                    Some(p) => (p + 1) % len,
                };
                let a = ids[idx];
                self.last_focus = a.id;
                if !a.fixed {
                    let dy = if a.raw.1 < TOP + 4 {
                        a.raw.1 - TOP - 4
                    } else {
                        (a.raw.1 + a.raw.3 - BOTTOM + 4).max(0)
                    };
                    self.set_off(self.off() + dy)
                }
                return Some((a.id, false));
            }
            _ => {}
        }
        None
    }
    pub fn drag_begin(&mut self, x: i32, y: i32) -> bool {
        let id = self.hit(x, y);
        let inner = id == 16161;
        let Some(t) = (match id {
            16160 => self.outer_track,
            16161 => self.inner_track,
            _ => None,
        }) else {
            return false;
        };
        let unit = if inner { 37 } else { 1 };
        let max = if inner { self.log_max } else { self.max };
        let mut cur = if inner { self.row_off } else { self.off() };
        let (pos, h) = y_thumb(t.3, max * unit, cur * unit);
        if y < t.1 + pos || y >= t.1 + pos + h {
            cur = (max as i64 * (y - t.1 - h / 2) as i64 / (t.3 - h).max(1) as i64)
                .clamp(0, max as i64) as i32;
            if inner {
                self.row_off = cur;
                self.tail = cur == max
            } else {
                self.set_off(cur)
            }
        }
        self.drag = Some((inner, y, cur));
        true
    }
    pub fn drag_move(&mut self, _x: i32, y: i32) -> bool {
        let Some((inner, start, old)) = self.drag else {
            return false;
        };
        let Some(t) = (if inner {
            self.inner_track
        } else {
            self.outer_track
        }) else {
            return false;
        };
        let unit = if inner { 37 } else { 1 };
        let max = if inner { self.log_max } else { self.max };
        let (_, h) = y_thumb(t.3, max * unit, old * unit);
        let cur = (old as i64 + max as i64 * (y - start) as i64 / (t.3 - h).max(1) as i64)
            .clamp(0, max as i64) as i32;
        if inner {
            self.row_off = cur;
            self.tail = cur == max
        } else {
            self.set_off(cur)
        }
        true
    }
    pub fn drag_end(&mut self) -> bool {
        self.drag.take().is_some()
    }
}
struct Palette {
    ink: u32,
    sub: u32,
    accent: u32,
    quiet: u32,
    card: u32,
    border: u32,
    soft: u32,
    button: u32,
    hover: u32,
    on: u32,
    thumb: u32,
}
impl Palette {
    fn new(dark: bool) -> Self {
        if dark {
            Self {
                ink: 0xf2f5fa,
                sub: 0xc2cdd9,
                accent: 0x92cbff,
                quiet: 0x95a4b4,
                card: 0xff222a35,
                border: 0xff435063,
                soft: 0xff2b394a,
                button: 0xff303c4b,
                hover: 0xff394b61,
                on: 0xff1672bb,
                thumb: 0xff758596,
            }
        } else {
            Self {
                ink: 0x162b40,
                sub: 0x526579,
                accent: 0x0067a9,
                quiet: 0x68798c,
                card: 0xfff9fcff,
                border: 0xffcbd9e5,
                soft: 0xffedf4fb,
                button: 0xfff6faff,
                hover: 0xffe6f2ff,
                on: 0xff006bb6,
                thumb: 0xff8a9bad,
            }
        }
    }
    fn tx(&self, t: Tone) -> u32 {
        match t {
            Tone::Ink => self.ink,
            Tone::Sub => self.sub,
            Tone::Accent => self.accent,
            Tone::Quiet => self.quiet,
        }
    }
}
fn draw_node(c: &mut Canvas, n: &Node, r: Rect, vis: Rect, dark: bool, hover: bool, focus: bool) {
    let p = Palette::new(dark);
    let (x, y, w, h) = r;
    let full = r == vis;
    let rect = |c: &Canvas, rad: i32, fill: u32, line: u32| {
        c.rect(
            vis,
            if full {
                rad.min(vis.2 / 2).min(vis.3 / 2)
            } else {
                0
            },
            fill,
            line,
        )
    };
    let label = |c: &mut Canvas, s: &str, sz: i32, color: u32, bold: bool, center: bool| {
        if y + h / 2 - sz / 2 >= vis.1 && y + h / 2 + (sz + 1) / 2 <= vis.1 + vis.3 {
            c.tool_text(s, r, sz, color, bold, center)
        }
    };
    match &n.k {
        Kind::Card(tint) => rect(c, 14, if *tint { p.soft } else { p.card }, p.border),
        Kind::Rule => rect(c, 0, p.border, 0),
        Kind::Text(s, sz, t, b, ce) => label(c, s, *sz, p.tx(*t), *b, *ce),
        Kind::Icon(ic) => {
            if full {
                c.icon(*ic, x + w / 2, y + h / 2, h.min(25), p.accent)
            }
        }
        Kind::Hit => {
            if (hover || focus) && full {
                rect(
                    c,
                    14,
                    if hover { p.hover } else { p.card },
                    if focus { 0xff339ce5 } else { p.border },
                )
            }
        }
        Kind::Button(s, primary) => {
            rect(
                c,
                8,
                if !n.enabled {
                    p.soft
                } else if *primary {
                    p.on
                } else if hover {
                    p.hover
                } else {
                    p.button
                },
                if focus { 0xff1586c8 } else { p.border },
            );
            label(
                c,
                s,
                16,
                if !n.enabled {
                    p.quiet
                } else if *primary {
                    0xffffff
                } else {
                    p.ink
                },
                *primary,
                true,
            )
        }
        Kind::Hotkey(s) => {
            rect(
                c,
                8,
                if n.enabled && hover { p.hover } else { p.soft },
                if focus && n.enabled {
                    0xff1586c8
                } else {
                    p.border
                },
            );
            label(
                c,
                s,
                17,
                if n.enabled { p.accent } else { p.quiet },
                true,
                true,
            )
        }
        Kind::Switch(v) => {
            rect(
                c,
                14,
                if *v && n.enabled { p.on } else { p.soft },
                if (focus || hover) && n.enabled {
                    0xff1586c8
                } else {
                    p.thumb
                },
            );
            let d = (h - 10).max(8);
            let (sx, sy) = c.editor_scale();
            let dw = ((d as f64) * sy / sx.max(0.01)).round().max(5.) as i32;
            let knob = (if *v { x + w - dw - 5 } else { x + 5 }, y + 5, dw, d);
            if let Some(b) = intersect(knob, vis) {
                c.rect(b, 8, if *v && n.enabled { 0xffffffff } else { p.thumb }, 0)
            }
        }
        Kind::Badge(s, on) => {
            rect(c, 12, p.soft, 0);
            label(c, s, 15, if *on { p.accent } else { p.sub }, *on, true)
        }
    }
}

#[cfg(test)]
mod tool_view_regression {
    use super::*;
    fn rows() -> Vec<LogRow> {
        (0..180)
            .map(|i| LogRow {
                id: i,
                time: format!("{i:03}"),
                level: "信息".into(),
                source: FILTERS[1 + (i as usize) % 6].into(),
                message: format!("操作记录 {i}"),
            })
            .collect()
    }
    #[test]
    fn frontend_defaults_are_off() {
        let m = Model::default();
        assert!(!m.enabled && !m.visual && !m.effective_log && !m.manual_log && !m.diagnostic);
        assert_eq!((m.cps, m.hold_ms), (8, 220));
    }
    #[test]
    fn native_catalog_is_real_and_navigable() {
        let mut u = ToolUi::default();
        let m = Model::default();
        let s = u.list(1180, &m);
        assert_eq!(s.n.iter().filter(|n| n.id == 16100).count(), 1);
        u.list_off = 32;
        u.action(16100);
        assert!(u.detail);
        u.action(16101);
        assert!(!u.detail);
        assert_eq!(u.list_off, 32);
        assert_eq!(u.requested_focus(), 16100);
    }
    #[test]
    fn wide_and_compact_layout() {
        let u = ToolUi::default();
        let m = Model::default();
        for (w, narrow) in [(1250, false), (880, true), (640, true)] {
            let p = u.detail_sheet(w, narrow, &m, &[]);
            let get = |id| p.n.iter().find(|r| r.id == id).unwrap().b;
            if narrow {
                assert!(get(16116).1 > get(16112).1 + 100)
            } else {
                assert!(get(16116).0 > get(16112).0)
            }
            assert!(get(16120).1 > get(16115).1 && get(16120).1 > get(16117).1);
            assert!(p.n.iter().all(|n| n.b.0 >= 0 && n.b.0 + n.b.2 <= w));
        }
    }
    #[test]
    fn long_catalogue_uses_real_content_height() {
        let u = ToolUi::default();
        let entries = vec![TOOL_CATALOGUE[0]; 72];
        let p = u.catalogue(1160, &entries, false);
        assert_eq!(p.n.iter().filter(|n| n.id == 16100).count(), 72);
        let limit = clamp_scroll(i32::MAX, p.footer, BOTTOM - TOP);
        assert!(limit > 7000);
        let last = p.n.iter().filter(|n| n.id == 16100).last().unwrap().b;
        assert!(last.1 + last.3 - limit <= BOTTOM - TOP && last.1 - limit >= 0);
    }
    #[test]
    fn expanded_dev_log_controls() {
        let mut u = ToolUi::default();
        let mut m = Model::default();
        m.rows = rows();
        u.action(16120);
        for en in [false, true] {
            m.diagnostic = en;
            m.effective_log = en;
            let rs = m.rows.iter().collect::<Vec<_>>();
            let p = u.detail_sheet(1120, false, &m, &rs);
            let manual = p.n.iter().find(|n| n.id == 16122).unwrap();
            assert_eq!(manual.enabled, !en);
            assert!(p.log.is_some());
            assert_eq!(
                p.n.iter()
                    .filter(|n| n.id == 16123 || n.id == 16124 || n.id == 16125 || n.id == 16126)
                    .count(),
                4
            );
            assert!(p.footer > BOTTOM - TOP);
        }
    }
    #[test]
    fn seven_sources_and_inner_scroll_handoff() {
        let mut u = ToolUi::default();
        u.detail = true;
        u.expanded = true;
        u.action(16123);
        assert!(u.picker);
        u.action(16135);
        assert!(!u.picker);
        assert_eq!(FILTERS[u.filter], "输出");
        u.log_hit = Some((350, 520, 800, 130));
        u.log_max = 40;
        u.max = 400;
        assert!(u.wheel(700, 544, -120));
        assert_eq!((u.row_off, u.detail_off), (3, 0));
        u.action(16124);
        assert_eq!(u.row_off, 40);
        assert!(u.wheel(700, 544, -120));
        assert!(u.detail_off > 0);
        assert!(!u.wheel(30, 40, -120))
    }
    #[test]
    fn operating_modes_gate_real_controls() {
        let mut u = ToolUi::default();
        u.expanded = true;
        for (enabled, diag) in [(true, false), (false, true), (false, false)] {
            let m = Model {
                enabled,
                diagnostic: diag,
                ..Model::default()
            };
            let mut p = u.detail_sheet(1150, false, &m, &[]);
            p.lock_running(&m);
            let ctrl = |id| p.n.iter().find(|n| n.id == id).unwrap().enabled;
            assert_eq!(ctrl(16116), !enabled && !diag);
            assert_eq!(ctrl(16110), !diag);
            assert_eq!(ctrl(16121), !enabled);
            assert_eq!(ctrl(16122), !diag);
            u.detail = true;
            let mut h = u.head(1150);
            h.lock_running(&m);
            assert_eq!(
                h.n.iter().find(|n| n.id == 16118).unwrap().enabled,
                !enabled && !diag
            )
        }
    }
    #[test]
    fn disabled_actions_and_real_log_rows() {
        let mut u = ToolUi::default();
        u.expanded = true;
        let mut m = Model::default();
        m.cps = 2;
        m.hold_ms = 600;
        let s = u.detail_sheet(980, false, &m, &[]);
        for id in [16111, 16114, 16124, 16125, 16126] {
            assert!(!s.n.iter().find(|n| n.id == id).unwrap().enabled)
        }
        assert!(!s
            .n
            .iter()
            .any(|n| matches!(&n.k,Kind::Text(t,_,_,_,_) if t.contains("模拟数据"))));
    }
    #[test]
    fn keyboard_navigation_scrolls_and_returns() {
        let mut u = ToolUi::default();
        u.detail = true;
        u.max = 1100;
        u.hit_regions = vec![
            Active {
                id: 16101,
                screen: (285, 78, 90, 42),
                raw: (285, 78, 90, 42),
                fixed: true,
            },
            Active {
                id: 16122,
                screen: (0, 0, 0, 0),
                raw: (1000, 1300, 60, 35),
                fixed: false,
            },
        ];
        assert_eq!(u.key(9, false, 16101), Some((16122, false)));
        assert!(u.detail_off > 0);
        assert_eq!(u.key(13, false, 16122), Some((16122, true)));
        assert_eq!(u.key(27, false, 16122), Some((16101, true)));
        u.key(0x23, false, 16122);
        assert_eq!(u.detail_off, 1100);
        u.key(0x24, false, 16122);
        assert_eq!(u.detail_off, 0);
    }
    #[test]
    fn dragging_scrollbar_reaches_bottom() {
        let mut u = ToolUi::default();
        u.detail = true;
        u.max = 900;
        u.outer_track = Some((1549, 205, 8, 714));
        assert!(u.drag_begin(1550, 209));
        assert!(u.drag_move(1550, 942));
        assert_eq!(u.detail_off, 900);
        assert!(u.drag_end());
        assert!(!u.drag_move(1550, 210));
    }
    #[test]
    fn unicode_wrap_never_splits_utf8() {
        assert_eq!(wrap("高压水弹", 32, 16, 2), vec!["高压", "水弹"]);
        assert_eq!(wrap("检测完成以后继续按住", 32, 16, 2), vec!["检测", "完…"]);
    }
}
