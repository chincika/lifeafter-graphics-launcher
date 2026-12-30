//! Local, opt-in tool diagnostics. Only fixed enums and numeric counters cross this API.
#![allow(dead_code)]
use std::{
    collections::VecDeque,
    fmt::Write as _,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender, TrySendError},
        Arc,
    },
    time::Instant,
};
pub const MAX_ENTRIES: usize = 512;
const PIPE: usize = 32;
const INTERVAL: u64 = 350;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Source {
    Log,
    Diagnostic,
    Visual,
    Hold,
    Input,
    Output,
}
impl Source {
    pub const ALL: [Self; 6] = [
        Self::Diagnostic,
        Self::Visual,
        Self::Hold,
        Self::Input,
        Self::Output,
        Self::Log,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Log => "日志",
            Self::Diagnostic => "诊断",
            Self::Visual => "视觉",
            Self::Hold => "长按",
            Self::Input => "输入",
            Self::Output => "输出",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Level {
    Info,
    Warn,
    Error,
}
impl Level {
    pub fn label(self) -> &'static str {
        match self {
            Self::Info => "信息",
            Self::Warn => "警告",
            Self::Error => "错误",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Manual,
    Diagnostic,
}
impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Manual => "手动记录",
            Self::Diagnostic => "仅视觉诊断",
        }
    }
}

const FAILURE_WINDOW_MS: u64 = 1_500;
/// Codes in the versioned private host status protocol. No free-form worker
/// strings cross the log API; phase and reason refer only to verified protocol
/// metadata, never a path, identifier, window name or coordinate.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Unavailable = 1,
    Startup = 2,
    Api = 3,
    Protected = 4,
    Focus = 5,
    Geometry = 6,
    Waiting = 7,
    Stale = 8,
    InvalidPixels = 9,
    GpuBusy = 10,
    Protocol = 11,
    Exited = 12,
    Transport = 13,
    Setup = 14,
}
impl FailureKind {
    pub fn from_wire(value: u8) -> Option<Self> {
        Some(match value {
            1 => Self::Unavailable,
            2 => Self::Startup,
            3 => Self::Api,
            4 => Self::Protected,
            5 => Self::Focus,
            6 => Self::Geometry,
            7 => Self::Waiting,
            8 => Self::Stale,
            9 => Self::InvalidPixels,
            10 => Self::GpuBusy,
            11 => Self::Protocol,
            12 => Self::Exited,
            13 => Self::Transport,
            14 => Self::Setup,
            _ => return None,
        })
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Unavailable => "官方 WGC 不可用",
            Self::Startup => "WGC 采集子进程未能安全启动",
            Self::Api => "WGC 系统 API 异常或权限拒绝",
            Self::Protected => "目标画面可能受保护",
            Self::Focus => "前台目标已变化",
            Self::Geometry => "WGC 采集几何不一致",
            Self::Waiting => "WGC 新画面等待超时",
            Self::Stale => "WGC 帧过期或重复",
            Self::InvalidPixels => "目标画面无效或为空",
            Self::GpuBusy => "GPU 采集繁忙",
            Self::Protocol => "WGC 内部协议异常",
            Self::Exited => "WGC 采集子进程已退出",
            Self::Transport => "启动器与工具引擎通信异常",
            Self::Setup => "工具引擎准备或启动失败",
        }
    }
    fn source(self) -> Source {
        if matches!(self, Self::Transport | Self::Setup) {
            Source::Diagnostic
        } else {
            Source::Visual
        }
    }
    fn level(self) -> Level {
        if matches!(self, Self::GpuBusy | Self::Stale | Self::Geometry) {
            Level::Warn
        } else {
            Level::Error
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure {
    /// Monotonic nonzero failure-observation sequence *within the engine
    /// session*, not the WGC child's independent per-capture sequence.
    pub sequence: u64,
    pub kind: FailureKind,
    pub code: Option<u32>,
    pub stage: Option<u32>,
    pub reason: Option<u32>,
    pub phase: Option<u32>,
    pub cost_ms: Option<u64>,
}
impl Failure {
    fn same_cause(self, rhs: Self) -> bool {
        self.kind == rhs.kind
            && self.code == rhs.code
            && self.stage == rhs.stage
            && self.reason == rhs.reason
            && self.phase == rhs.phase
    }
    fn sanitize(mut self) -> Self {
        // Scope optional integers to real worker metadata bounds. An absent
        // code stays absent (including APIs which return no meaningful code).
        self.code = self.code.filter(|&v| v != 0);
        self.stage = self.stage.filter(|&v| v <= 1_000_000);
        self.phase = self.phase.filter(|&v| v <= 1_000_000);
        self.reason = self.reason.filter(|&v| v <= 1_000_000);
        self.cost_ms = self.cost_ms.filter(|&v| v <= 60_000);
        self
    }
    pub fn describe(self) -> String {
        let f = self.sanitize();
        let mut out = f.kind.label().to_owned();
        if let Some(v) = f.code {
            let _ = write!(out, "；Windows 错误码 0x{v:08X}");
        }
        if let Some(v) = f.stage {
            let _ = write!(out, "；阶段 {v}");
        }
        if let Some(v) = f.phase {
            let _ = write!(out, "；子阶段 {v}");
        }
        if let Some(v) = f.reason {
            let _ = write!(out, "；内部原因号 {v}");
        }
        if let Some(v) = f.cost_ms {
            let _ = write!(out, "；采样耗时 {v} ms");
        }
        out
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailureEntry {
    pub entry: Entry,
    pub failure: Failure,
    /// Count of newly observed same-cause failures in this short group, NOT
    /// the number of STATUS polls or a fabricated underlying failure count.
    pub repetitions: u64,
    /// False means one ephemeral last-status summary only, NOT a log entry.
    /// Such a status has id/time=0 and can never appear in the log export.
    pub recorded: bool,
}

/// All counters are engine-session cumulative unless specifically labelled ms/boolean.
/// None = not provided; never render a missing datum as zero.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Metrics {
    pub input: Option<[u64; 6]>, // observed, captured, requested, queued, forwarded, rejected
    pub vision: Option<[u64; 8]>, // good,bad,wait,absent,present,unknown,rebuild,recovered
    pub hold: Option<[u64; 7]>, // interruptions, point_changes,retries,grace,resume,hold_skill,cancel
    pub timing: Option<[u64; 3]>, // first press, gap, longest wait (ms)
    pub frame: Option<[u64; 4]>, // ROI w,h,DPI,classification ms; no origins
    pub state: Option<[bool; 3]>, // enabled,foreground matched,skill present (only for known verdict)
    pub target: Option<[bool; 2]>, // same first two, if skill verdict is unavailable
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    pub elapsed_ms: u64,
    pub level: Level,
    pub source: Source,
    pub mode: Mode,
    pub message: String,
}
impl Entry {
    pub fn time_text(&self) -> String {
        let ms = self.elapsed_ms;
        format!(
            "{:02}:{:02}:{:02}.{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1000 % 60,
            ms % 1000
        )
    }
}
/// Optional worker-facing ingress. try_send never waits for a reader. No strings,
/// images, coordinates, window names, paths, user identifiers, or unrestricted payloads.
#[derive(Clone)]
pub struct Ingress {
    tx: SyncSender<(u64, Metrics)>,
    epoch: Arc<AtomicU64>,
    lost: Arc<AtomicU64>,
}
impl Ingress {
    pub fn try_sample(&self, m: Metrics) -> bool {
        let e = self.epoch.load(Ordering::Acquire);
        if e & 1 == 0 {
            return false;
        }
        match self.tx.try_send((e, m)) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                self.lost.fetch_add(1, Ordering::Relaxed);
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }
}
pub struct ToolLog {
    start: Instant,
    manual: bool,
    diag: bool,
    seq: u64,
    rows: VecDeque<Entry>,
    evicted: u64,
    rx: Receiver<(u64, Metrics)>,
    sender: Ingress,
    snapshot: Option<(Mode, Metrics)>,
    presented: Option<Metrics>,
    last_publish: Option<u64>,
    last_error: Option<(Source, u32, u64)>,
    recent_diagnostic: Option<Metrics>,
    seen_failure: u64,
    recent_failure: Option<FailureEntry>,
    failure_group: bool,
    revision: u64,
}
impl std::fmt::Debug for ToolLog {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToolLog")
            .field("enabled", &self.enabled())
            .field("entries", &self.rows.len())
            .finish()
    }
}
impl Default for ToolLog {
    fn default() -> Self {
        let (tx, rx) = mpsc::sync_channel(PIPE);
        Self {
            start: Instant::now(),
            manual: false,
            diag: false,
            seq: 0,
            rows: VecDeque::new(),
            evicted: 0,
            rx,
            sender: Ingress {
                tx,
                epoch: Arc::new(AtomicU64::new(0)),
                lost: Arc::new(AtomicU64::new(0)),
            },
            snapshot: None,
            presented: None,
            last_publish: None,
            last_error: None,
            recent_diagnostic: None,
            seen_failure: 0,
            recent_failure: None,
            failure_group: false,
            revision: 0,
        }
    }
}
impl Drop for ToolLog {
    fn drop(&mut self) {
        self.sender.epoch.store(0, Ordering::Release);
    }
}
impl ToolLog {
    pub fn manual(&self) -> bool {
        self.manual
    }
    pub fn diagnostic(&self) -> bool {
        self.diag
    }
    pub fn enabled(&self) -> bool {
        self.diag || self.manual
    }
    fn mode(&self) -> Mode {
        if self.diag {
            Mode::Diagnostic
        } else {
            Mode::Manual
        }
    }
    fn now(&self) -> u64 {
        self.start.elapsed().as_millis().min(u64::MAX as u128) as u64
    }
    fn epoch(&mut self) {
        let prev = self.sender.epoch.load(Ordering::Relaxed);
        self.sender.epoch.store(
            (prev & !1).wrapping_add(2) | self.enabled() as u64,
            Ordering::Release,
        );
        self.presented = None;
        self.last_publish = None;
        self.last_error = None;
        self.failure_group = false;
        // Do not show old pending worker observations as fresh after an off/on transition.
    }
    fn push(&mut self, t: u64, l: Level, s: Source, msg: String) {
        let mode = self.mode();
        self.seq = self.seq.saturating_add(1);
        self.revision = self.revision.saturating_add(1);
        if self.rows.len() == MAX_ENTRIES {
            self.rows.pop_front();
            self.evicted = self.evicted.saturating_add(1);
        }
        self.rows.push_back(Entry {
            id: self.seq,
            elapsed_ms: t,
            level: l,
            source: s,
            mode,
            message: msg,
        });
    }
    pub fn set_manual(&mut self, on: bool) {
        if self.diag || on == self.manual {
            return;
        }
        let t = self.now();
        if !on {
            self.flush();
            self.push(
                t,
                Level::Info,
                Source::Log,
                "已手动停止记录；已有会话记录保留。".into(),
            );
        }
        self.manual = on;
        self.epoch();
        if on {
            self.push(
                t,
                Level::Info,
                Source::Log,
                "已手动开启会话日志。字段为工具内观测；不采集图像、坐标或窗口名称。".into(),
            );
        }
    }
    /// Call after the engine confirms entering/leaving diagnostic-only mode.
    pub fn set_diagnostic(&mut self, on: bool) {
        if self.diag == on {
            return;
        }
        self.flush();
        let t = self.now();
        if !on {
            self.push(
                t,
                Level::Info,
                Source::Diagnostic,
                if self.manual {
                    "诊断结束；恢复手动记录：开启。"
                } else {
                    "诊断结束；恢复手动记录：关闭，保留本次记录。"
                }
                .into(),
            );
        }
        self.diag = on;
        self.epoch();
        if on {
            self.recent_diagnostic = None;
            self.push(
                t,
                Level::Info,
                Source::Diagnostic,
                "已进入仅视觉诊断；自动开启日志，手动开关暂时锁定。".into(),
            );
        }
    }
    pub fn ingress(&self) -> Ingress {
        self.sender.clone()
    }
    pub fn dropped_samples(&self) -> u64 {
        self.sender.lost.load(Ordering::Relaxed)
    }
    pub fn evicted_entries(&self) -> u64 {
        self.evicted
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn latest(&self) -> Option<(Mode, Metrics)> {
        self.snapshot
    }
    pub fn len(&self) -> usize {
        self.rows.len()
    }
    /// Final known diagnostic snapshot stays available even after ordinary recording resumes.
    pub fn latest_diagnostic(&self) -> Option<Metrics> {
        self.recent_diagnostic
    }

    /// New engine session starts at a fresh fault sequence. Do not call
    /// on focus changes or merely because the engine stopped.
    pub fn begin_engine_session(&mut self) {
        self.flush();
        self.seen_failure = 0;
        self.recent_failure = None;
        self.snapshot = None;
        self.epoch();
    }
    /// Last observed safe status, retained when focus is lost or a session
    /// stops. A fresh explicit session resets this single summary.
    pub fn latest_failure(&self) -> Option<&FailureEntry> {
        self.recent_failure.as_ref()
    }
    /// Ingress from the already existing UI status poll; no added wait,
    /// threads, worker locks or disk I/O. Repeated polling of the same
    /// observation is idempotent; older/reordered observations are rejected.
    pub fn record_failure(&mut self, f: Failure) {
        self.record_failure_at(f, self.now());
    }
    fn record_failure_at(&mut self, f: Failure, t: u64) {
        if f.sequence == 0 || f.sequence <= self.seen_failure {
            return;
        }
        self.seen_failure = f.sequence;
        // Losing focus is ordinary status, never replace a meaningful
        // previous capture failure with it. Focus changes remain in Metrics.
        if f.kind == FailureKind::Focus {
            return;
        }
        self.observe_failure(f.sanitize(), t);
    }
    /// Launcher-side setup/IPC failures without an engine sequence or a
    /// Windows error code. Use None if no real code is available.
    pub fn record_control_failure(&mut self, kind: FailureKind, code: Option<u32>) {
        if !matches!(kind, FailureKind::Setup | FailureKind::Transport) {
            return;
        }
        self.observe_failure(
            Failure {
                sequence: 0,
                kind,
                code,
                stage: None,
                reason: None,
                phase: None,
                cost_ms: None,
            }
            .sanitize(),
            self.now(),
        );
    }
    fn observe_failure(&mut self, f: Failure, t: u64) {
        let mode = self.mode();
        let source = f.kind.source();
        let level = f.kind.level();
        let desc = f.describe();
        if !self.enabled() {
            // Keep exactly one operational status as the UI currently does,
            // not a chronological record, timestamp, or exportable event.
            self.recent_failure = Some(FailureEntry {
                failure: f,
                recorded: false,
                repetitions: 1,
                entry: Entry {
                    id: 0,
                    elapsed_ms: 0,
                    level,
                    source,
                    mode,
                    message: desc,
                },
            });
            return;
        }
        let candidate = self
            .recent_failure
            .as_ref()
            .filter(|r| {
                self.failure_group
                    && r.recorded
                    && r.entry.mode == mode
                    && r.failure.same_cause(f)
                    && t.saturating_sub(r.entry.elapsed_ms) < FAILURE_WINDOW_MS
            })
            .map(|r| (r.entry.id, r.repetitions.saturating_add(1)));
        if let Some((id, repetitions)) = candidate {
            if let Some(index) = self
                .rows
                .front()
                .and_then(|r| id.checked_sub(r.id))
                .and_then(|n| usize::try_from(n).ok())
            {
                if let Some(row) = self.rows.get_mut(index).filter(|row| row.id == id) {
                    row.message = format!("{desc}；本条合并 {repetitions} 次故障观察");
                    self.recent_failure = Some(FailureEntry {
                        entry: row.clone(),
                        failure: f,
                        repetitions,
                        recorded: true,
                    });
                    self.revision = self.revision.saturating_add(1);
                    return;
                }
            }
        }
        self.push(t, level, source, desc);
        // push always appended precisely this event; no arbitrary data.
        self.recent_failure = self.rows.back().cloned().map(|entry| FailureEntry {
            entry,
            failure: f,
            recorded: true,
            repetitions: 1,
        });
        self.failure_group = true;
    }

    pub fn rows(&self, filter: Option<Source>) -> impl DoubleEndedIterator<Item = &Entry> {
        self.rows
            .iter()
            .filter(move |r| filter.is_none() || filter == Some(r.source))
    }
    pub fn to_text(&self, filter: Option<Source>) -> String {
        let mut out = String::new();
        let _=writeln!(out,"游隼开镜连狙 · 本地会话日志\r\n时间为工具启动后相对时间；计数为引擎会话累计，Win32 入队不等于游戏收到。");
        let _ = writeln!(
            out,
            "已淘汰旧记录：{}；繁忙时丢弃样本：{}",
            self.evicted,
            self.dropped_samples()
        );
        for e in self.rows(filter) {
            let _ = writeln!(
                out,
                "#{}\t{}\t{}\t{}\t{}\t{}",
                e.id,
                e.time_text(),
                e.mode.label(),
                e.level.label(),
                e.source.label(),
                e.message
            );
        }
        out
    }
    /// Numeric status code, not an arbitrary error string/path.
    pub fn record_error(&mut self, code: u32) {
        self.record_error_from(Source::Diagnostic, code);
    }
    pub fn record_error_from(&mut self, source: Source, code: u32) {
        if !self.enabled() {
            return;
        }
        let t = self.now();
        if self
            .last_error
            .is_some_and(|(s, c, at)| s == source && c == code && t.saturating_sub(at) < 1500)
        {
            return;
        }
        self.last_error = Some((source, code, t));
        self.push(
            t,
            Level::Error,
            source,
            format!("引擎报告错误，状态码 0x{code:08X}。"),
        );
    }
    /// Use on the launcher/UI thread; no producer mutexes, no file writes.
    pub fn record(&mut self, m: Metrics) {
        self.record_at(m, self.now());
    }
    fn record_at(&mut self, m: Metrics, t: u64) {
        if !self.enabled() || m == Metrics::default() {
            return;
        }
        self.snapshot = Some((self.mode(), m));
        if self.diag {
            self.recent_diagnostic = Some(m);
        }
        if self
            .last_publish
            .is_some_and(|at| t.saturating_sub(at) < INTERVAL)
        {
            return;
        }
        self.publish(m, t);
    }
    /// Call after a batch or at end of recording to retain the final cumulative counts.
    pub fn flush(&mut self) {
        if !self.enabled() {
            return;
        }
        self.poll();
        if let Some((mode, m)) = self.snapshot {
            if mode == self.mode() && self.presented.is_some() {
                self.publish(m, self.now());
            }
        }
    }
    /// Drain <=32 samples per GUI tick; coalesce copies to the freshest cumulative snapshot.
    pub fn poll(&mut self) {
        let epoch = self.sender.epoch.load(Ordering::Acquire);
        let mut last = None;
        for _ in 0..PIPE {
            match self.rx.try_recv() {
                Ok((e, m)) if e == epoch && e & 1 == 1 => last = Some(m),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        if let Some(m) = last {
            self.record(m)
        }
    }
    fn publish(&mut self, m: Metrics, t: u64) {
        let prev = self.presented.unwrap_or_default();
        if prev == m {
            return;
        }
        let info = Level::Info;
        let warn = Level::Warn;
        if let Some(n) = m.input {
            let p = prev.input;
            if p.is_none_or(|p| p[..2] != n[..2]) {
                self.push(
                    t,
                    info,
                    Source::Input,
                    format!("左键观察 {} / 接管 {}（累计）", n[0], n[1]),
                );
            }
            if p.is_none_or(|p| p[2..] != n[2..]) {
                let l = if p.is_some_and(|p| n[5] > p[5]) {
                    warn
                } else {
                    info
                };
                self.push(
                    t,
                    l,
                    Source::Output,
                    format!(
                        "合成请求 {} / Win32 入队 {} / 自身钩放行 {} / 拒绝 {}（累计）",
                        n[2], n[3], n[4], n[5]
                    ),
                );
            }
        }
        if let Some(n) = m.vision.filter(|_| prev.vision != m.vision) {
            let l = if prev.vision.is_some_and(|p| n[1] > p[1] || n[5] > p[5]) {
                warn
            } else {
                info
            };
            self.push(t,l,Source::Visual,format!("采集成功 {} / 失败 {} / 等待 {}；无技能 {} / 有技能 {} / 未知 {}；重建 {} / 恢复 {}（累计）",n[0],n[1],n[2],n[3],n[4],n[5],n[6],n[7]));
        }
        if let Some(n) = m.hold.filter(|_| prev.hold != m.hold) {
            self.push(t,if prev.hold.is_some_and(|p|n[0]>p[0]||n[6]>p[6]){warn}else{info},Source::Hold,format!("中断 {} / 落点变化 {} / 重试 {} / 缺帧保留 {} / 续连 {} / 转技能长按 {} / 取消 {}（累计）",n[0],n[1],n[2],n[3],n[4],n[5],n[6]));
        }
        if let Some(n) = m.timing.filter(|_| prev.timing != m.timing) {
            self.push(
                t,
                info,
                Source::Hold,
                format!(
                    "最近首击 {} ms / 同一长按间隔 {} ms / 最长等待 {} ms（工具内）",
                    n[0], n[1], n[2]
                ),
            );
        }
        if let Some(n) = m.frame.filter(|_| prev.frame != m.frame) {
            self.push(
                t,
                info,
                Source::Visual,
                format!(
                    "ROI {}×{} / DPI {} / 分类耗时 {} ms（工具内）",
                    n[0], n[1], n[2], n[3]
                ),
            );
        }
        let zh = |v| if v { "是" } else { "否" };
        if let Some(n) = m.state.filter(|_| prev.state != m.state) {
            self.push(
                t,
                info,
                Source::Diagnostic,
                format!(
                    "连狙已启用：{}；目标在前台：{}；当前有技能：{}",
                    zh(n[0]),
                    zh(n[1]),
                    zh(n[2])
                ),
            );
        } else if m.state.is_none() {
            if let Some(n) = m
                .target
                .filter(|_| prev.state.is_some() || prev.target != m.target)
            {
                self.push(
                    t,
                    info,
                    Source::Diagnostic,
                    format!(
                        "连狙已启用：{}；目标在前台：{}；当前技能：未判定",
                        zh(n[0]),
                        zh(n[1])
                    ),
                );
            }
        }
        self.presented = Some(m);
        self.last_publish = Some(t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn data(n: u64) -> Metrics {
        Metrics {
            input: Some([2, 1, n, n, 0, 0]),
            vision: Some([n, 0, 1, n, 0, 0, 0, 0]),
            ..Metrics::default()
        }
    }
    #[test]
    fn disabled_does_not_observe_or_allocate_history() {
        let mut l = ToolLog::default();
        let p = l.ingress();
        assert!(!p.try_sample(data(9)));
        l.record(data(8));
        l.record_error(5);
        l.poll();
        assert_eq!(l.len(), 0);
        assert!(l.latest().is_none());
    }
    #[test]
    fn off_diag_off_keeps_report_and_rejects_toggling() {
        let mut l = ToolLog::default();
        l.set_diagnostic(true);
        l.set_manual(true);
        assert!(!l.manual());
        assert!(l.enabled());
        l.record(data(1));
        l.set_diagnostic(false);
        assert!(!l.enabled());
        assert_eq!(l.latest(), Some((Mode::Diagnostic, data(1))));
        let id = l.revision();
        l.record(data(10));
        assert_eq!(id, l.revision());
        assert!(l.rows(None).all(|r| r.mode == Mode::Diagnostic));
    }
    #[test]
    fn on_diag_on_separates_timelines() {
        let mut l = ToolLog::default();
        l.set_manual(true);
        l.record(data(1));
        l.set_diagnostic(true);
        l.set_manual(false);
        l.record(data(2));
        l.set_diagnostic(false);
        assert!(l.manual() && l.enabled() && !l.diagnostic());
        l.record(data(3));
        let rows = l
            .rows(Some(Source::Visual))
            .map(|e| e.mode)
            .collect::<Vec<_>>();
        assert_eq!(rows, vec![Mode::Manual, Mode::Diagnostic, Mode::Manual]);
    }
    #[test]
    fn bounded_history_and_stable_monotonic_ids() {
        let mut l = ToolLog::default();
        l.set_manual(true);
        for n in 0..2000 {
            l.record_at(data(n), 400 * n);
        }
        assert_eq!(l.len(), MAX_ENTRIES);
        assert!(l.evicted_entries() > 0);
        let ids = l.rows(None).map(|e| e.id).collect::<Vec<_>>();
        assert!(ids.windows(2).all(|p| p[1] == p[0] + 1));
    }
    #[test]
    fn polling_drops_old_session_and_never_restores_switch() {
        let mut l = ToolLog::default();
        let w = l.ingress();
        l.set_manual(true);
        let stale = w.epoch.load(Ordering::Acquire);
        l.set_manual(false);
        l.set_manual(true);
        // Simulate a producer that read the old enabled epoch before shutdown.
        w.tx.try_send((stale, data(42))).unwrap();
        l.poll();
        assert!(l.latest().is_none());
        assert!(w.try_sample(data(7)));
        l.poll();
        assert_eq!(l.latest().unwrap().1, data(7));
    }
    #[test]
    fn pressure_across_workers_is_bounded_and_off_is_quiet() {
        let mut l = ToolLog::default();
        l.set_manual(true);
        let hs = (0..8)
            .map(|i| {
                let w = l.ingress();
                std::thread::spawn(move || (0..500).filter(|&n| w.try_sample(data(n + i))).count())
            })
            .collect::<Vec<_>>();
        let accepted = hs.into_iter().map(|h| h.join().unwrap()).sum::<usize>();
        assert_eq!(accepted, PIPE);
        assert_eq!(l.dropped_samples(), 4000 - PIPE as u64);
        l.poll();
        assert!(l.len() <= 6);
        assert!(l.latest().is_some());
        l.set_manual(false);
        assert!(!l.ingress().try_sample(data(9)));
    }
    #[test]
    fn redacted_export_and_source_filter() {
        let mut l = ToolLog::default();
        l.set_manual(true);
        l.record(data(8));
        l.record_error(17);
        let v = l.to_text(Some(Source::Visual));
        assert!(v.contains("采集成功 8"));
        assert!(!v.contains("合成请求"));
        assert!(!v.contains("0x00000011"));
        let v = l.to_text(None);
        assert!(v.contains("入队不等于游戏收到"));
        assert!(v.contains("0x00000011"));
        assert!(v.contains("左键观察"));
        assert!(!v.contains("ROI "));
        assert!(!v.contains("DPI "));
        assert!(!v.contains("最近首击 "));
        assert!(v.len() < 4096);
    }
    #[test]
    fn suppress_duplicates_coalesce_and_flush_last() {
        let mut l = ToolLog::default();
        l.set_manual(true);
        l.record_at(data(3), 0);
        let base = l.len();
        for n in 1..=250 {
            l.record_at(data(n), n);
        }
        assert_eq!(l.len(), base);
        l.flush();
        assert!(l.to_text(None).contains("合成请求 250 / Win32 入队 250"));
        let x = l.len();
        for _ in 0..10 {
            l.record_at(data(250), 600);
        }
        assert_eq!(l.len(), x);
    }
    #[test]
    fn diagnostic_baseline_is_not_attributed_to_new_clicks() {
        let mut l = ToolLog::default();
        l.set_diagnostic(true);
        l.record(data(6));
        assert!(l.to_text(Some(Source::Output)).contains("（累计）"));
        assert!(l
            .rows(Some(Source::Output))
            .all(|e| e.mode == Mode::Diagnostic));
    }
    #[test]
    fn closed_log_releases_sender_and_flush_keeps_last_diagnostic() {
        let mut l = ToolLog::default();
        l.set_diagnostic(true);
        let w = l.ingress();
        w.try_sample(data(77));
        l.set_diagnostic(false);
        assert_eq!(l.latest(), Some((Mode::Diagnostic, data(77))));
        drop(l);
        assert!(!w.try_sample(data(11)));
    }
    #[test]
    fn diagnostic_summary_survives_manual_recording_and_resets_on_new_capture() {
        let mut l = ToolLog::default();
        l.set_manual(true);
        l.set_diagnostic(true);
        l.record(data(7));
        l.set_diagnostic(false);
        l.record(data(8));
        assert_eq!(l.latest_diagnostic(), Some(data(7)));
        l.set_diagnostic(true);
        assert_eq!(l.latest_diagnostic(), None);
    }
    #[test]
    fn unknown_is_not_logged_as_no_skill() {
        let mut l = ToolLog::default();
        l.set_manual(true);
        l.record_at(
            Metrics {
                state: Some([true, true, false]),
                target: Some([true, true]),
                ..Default::default()
            },
            0,
        );
        l.record_at(
            Metrics {
                target: Some([true, true]),
                ..Default::default()
            },
            400,
        );
        assert!(l
            .rows(Some(Source::Diagnostic))
            .last()
            .unwrap()
            .message
            .contains("未判定"));
        l.record_error_from(Source::Visual, 0x8001);
        l.record_error_from(Source::Visual, 0x8001);
        assert_eq!(l.rows(Some(Source::Visual)).count(), 1);
    }

    fn failure(sequence: u64, kind: FailureKind, code: Option<u32>) -> Failure {
        Failure {
            sequence,
            kind,
            code,
            stage: Some(4),
            phase: Some(61),
            reason: None,
            cost_ms: Some(9),
        }
    }
    #[test]
    fn live_capture_error_survives_focus_loss_and_stop() {
        let mut l = ToolLog::default();
        l.begin_engine_session();
        l.set_diagnostic(true);
        let e = failure(1, FailureKind::Api, Some((-2147024891i32) as u32));
        l.record_failure(e);
        l.record_at(
            Metrics {
                target: Some([false, true]),
                ..Default::default()
            },
            350,
        );
        l.record_at(
            Metrics {
                target: Some([false, false]),
                ..Default::default()
            },
            800,
        );
        l.record_failure(failure(2, FailureKind::Focus, None));
        l.set_diagnostic(false);
        assert!(!l.enabled());
        let latest = l.latest_failure().unwrap();
        assert_eq!(latest.failure, e);
        assert!(latest.recorded && latest.entry.message.contains("0x80070005"));
        assert!(latest.entry.message.contains("子阶段 61"));
        assert_eq!(
            l.rows(Some(Source::Visual))
                .filter(|r| r.level == Level::Error)
                .count(),
            1
        );
        assert!(l.to_text(None).contains("0x80070005"));
    }
    #[test]
    fn off_keeps_ephemeral_last_status_not_log_or_export() {
        let mut l = ToolLog::default();
        let e = failure(1, FailureKind::Startup, Some(5));
        l.record_failure(e);
        assert_eq!(l.len(), 0);
        let s = l.latest_failure().unwrap();
        assert_eq!(s.entry.id, 0);
        assert_eq!(s.entry.elapsed_ms, 0);
        assert!(!s.recorded);
        assert!(!l.to_text(None).contains("0x00000005"));
        l.set_manual(true);
        l.record_failure(e); // sticky status predates opt-in; do not backfill
        assert_eq!(l.rows(Some(Source::Visual)).count(), 0);
        l.record_failure(failure(2, FailureKind::Startup, None));
        assert_eq!(l.rows(Some(Source::Visual)).count(), 1);
        assert!(l.latest_failure().unwrap().recorded);
        l.set_manual(false);
        l.record_failure(failure(3, FailureKind::Api, Some(0x80004005)));
        assert!(!l.latest_failure().unwrap().recorded);
        assert_eq!(l.rows(Some(Source::Visual)).count(), 1);
        assert!(!l.to_text(None).contains("80004005"));
    }
    #[test]
    fn polling_is_idempotent_and_repeated_faults_are_bounded_in_history() {
        let mut l = ToolLog::default();
        l.set_manual(true);
        let e = failure(1, FailureKind::Api, Some(5));
        l.record_failure_at(e, 1);
        let id = l.latest_failure().unwrap().entry.id;
        let rev = l.revision();
        for _ in 0..100 {
            l.record_failure_at(e, 10);
        }
        assert_eq!(l.latest_failure().unwrap().repetitions, 1);
        assert_eq!(l.revision(), rev);
        l.record_failure_at(failure(2, FailureKind::Api, Some(5)), 30);
        assert_eq!(l.latest_failure().unwrap().entry.id, id);
        assert_eq!(l.latest_failure().unwrap().repetitions, 2);
        assert!(l.revision() > rev);
        assert!(l
            .rows(Some(Source::Visual))
            .last()
            .unwrap()
            .message
            .contains("2 次故障观察"));
        // Same cause after window should get a fresh row; new cause always does.
        l.record_failure_at(failure(3, FailureKind::Api, Some(5)), 2000);
        l.record_failure_at(failure(4, FailureKind::Geometry, None), 2010);
        l.record_failure_at(failure(3, FailureKind::Api, Some(5)), 2200); // stale sequence
        assert_eq!(l.latest_failure().unwrap().failure.sequence, 4);
        assert_eq!(l.rows(Some(Source::Visual)).count(), 3);
    }
    #[test]
    fn fresh_session_resets_summary_and_seq_but_keeps_old_events() {
        let mut l = ToolLog::default();
        l.set_manual(true);
        l.record_failure(failure(11, FailureKind::Api, Some(5)));
        l.begin_engine_session();
        assert!(l.latest_failure().is_none());
        assert_eq!(l.rows(Some(Source::Visual)).count(), 1);
        l.record_failure(failure(1, FailureKind::Startup, None));
        assert_eq!(l.latest_failure().unwrap().failure.sequence, 1);
        assert_eq!(l.rows(Some(Source::Visual)).count(), 2);
    }
    #[test]
    fn mode_labels_and_real_codes_are_not_conflated() {
        let mut l = ToolLog::default();
        l.set_manual(true);
        l.record_failure(failure(1, FailureKind::Api, None));
        l.set_diagnostic(true);
        l.begin_engine_session();
        l.record_control_failure(FailureKind::Transport, None);
        let x = l.latest_failure().unwrap();
        assert_eq!(x.entry.mode, Mode::Diagnostic);
        assert_eq!(x.entry.source, Source::Diagnostic);
        assert!(!x.entry.message.contains("错误码"));
        l.record_failure(failure(1, FailureKind::Api, Some(0)));
        let x = l.latest_failure().unwrap();
        assert_eq!(x.entry.source, Source::Visual);
        assert!(!x.entry.message.contains("错误码"));
        l.set_diagnostic(false);
        assert!(l.enabled() && l.manual());
        assert_eq!(l.latest_failure().unwrap().entry.mode, Mode::Diagnostic);
        assert_eq!(l.rows(Some(Source::Visual)).count(), 2);
    }
    #[test]
    fn categories_are_strict_and_distinct_phases_not_deduplicated() {
        for k in 1..=14 {
            assert_eq!(FailureKind::from_wire(k).unwrap() as u8, k)
        }
        assert!(FailureKind::from_wire(0).is_none());
        assert!(FailureKind::from_wire(15).is_none());
        let mut l = ToolLog::default();
        l.set_manual(true);
        l.record_failure_at(failure(1, FailureKind::Api, Some(5)), 0);
        l.record_failure_at(
            Failure {
                phase: Some(62),
                ..failure(2, FailureKind::Api, Some(5))
            },
            10,
        );
        for n in 1..=2000 {
            l.record_at(data(n), n * 400 + 20);
        }
        // A retained last-status may outlive the bounded history.
        assert_eq!(l.latest_failure().unwrap().failure.phase, Some(62));
        assert_eq!(l.len(), MAX_ENTRIES);
        l.record_failure_at(
            Failure {
                phase: Some(62),
                ..failure(3, FailureKind::Api, Some(5))
            },
            1000,
        );
        assert_eq!(l.latest_failure().unwrap().repetitions, 1);
        assert_eq!(
            l.rows(Some(Source::Visual))
                .last()
                .unwrap()
                .message
                .contains("子阶段 62"),
            true
        );
    }
}
