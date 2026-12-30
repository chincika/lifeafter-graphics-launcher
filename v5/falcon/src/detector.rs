//! Offline-calibrated high-pressure water bullet visual state. No game/process
//! inspection, OCR of counters, fixed skill duration or input calls.
use crate::capture::Frame;

const W: usize = 800;
const H: usize = 94;
// Sparse light/dark points of four *static* glyphs from the provided
// recording. No counter digits, background scene or player details.
const MASK: &[u8] = include_bytes!("water_title_mask.bin");
const MAX_AGE_MS: u64 = 150;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Evidence {
    Positive,
    Negative,
    Unknown,
}
/// Non-pixel diagnostic scalars only. Scores are template similarity, NOT
/// a calibrated probability. Unknown remains fail-closed.
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Reason {
    Unchecked, Size, Aspect, Bytes, Dark, Flat, Sparse,
    TitleMatched, TitleBorderline, AnchoredBlue, Clear,
}
impl Reason {
    pub fn label(self)->&'static str {
        match self {
            Self::Unchecked=>"尚未判定", Self::Size=>"ROI尺寸不支持",
            Self::Aspect=>"ROI宽高比不匹配", Self::Bytes=>"ROI数据长度错误",
            Self::Dark=>"ROI过暗/可能黑屏", Self::Flat=>"ROI亮度变化不足",
            Self::Sparse=>"有效亮像素过少", Self::TitleMatched=>"静态标题匹配",
            Self::TitleBorderline=>"静态标题近似，不确定",
            Self::AnchoredBlue=>"相似蓝条，标题未确认", Self::Clear=>"有效画面未匹配技能",
        }
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct Diagnostic {
    pub width:u32,
    pub height:u32,
    pub low:Option<u8>,
    pub high:Option<u8>,
    pub title_score:Option<u8>,
    pub blue_bar:Option<bool>,
    pub reason:Reason,
}
impl Default for Diagnostic{
    fn default()->Self{Self{width:0,height:0,low:None,high:None,title_score:None,blue_bar:None,reason:Reason::Unchecked}}
}
impl Diagnostic{
    pub fn summary(self)->String{
        let brightness=match(self.low,self.high){(Some(a),Some(b))=>format!("{a}–{b}"),_=>"—".into()};
        let score=self.title_score.map_or("—".into(),|v|format!("{v}/100"));
        let blue=match self.blue_bar{Some(true)=>"有",Some(false)=>"无",None=>"—"};
        format!("{}；标题 {}，蓝条 {}，亮度 {}，{}×{}",self.reason.label(),score,blue,brightness,self.width,self.height)
    }
}
#[derive(Clone, Copy)]
struct Pt {
    x: i16,
    y: i16,
    white: bool,
}
struct Variant {
    points: Vec<Pt>,
    probe: Vec<Pt>,
}
#[derive(Clone, Copy)]
struct Place {
    variant: usize,
    x: i16,
    y: i16,
}
pub struct Detector {
    luma: Vec<u8>,
    rgb: Vec<[u8; 3]>,
    variants: Vec<Variant>,
    last: Option<Place>,
    diagnostic: Diagnostic,
}
impl Default for Detector {
    fn default() -> Self {
        Self::new()
    }
}
impl Detector {
    /// Discard per-frame pixel scratch after classification; preserve numeric diagnostics and template placement.
    pub fn clear_pixels(&mut self) { self.luma.fill(0); self.rgb.fill([0; 3]); }
    pub fn new() -> Self {
        let mut variants = Vec::new();
        for (sx, sy) in [
            (100, 100),
            (90, 90),
            (110, 110),
            (85, 85),
            (115, 115),
            (90, 100),
            (110, 100),
            (100, 90),
            (100, 110),
            (95, 105),
            (105, 95),
        ] {
            let points: Vec<_> = MASK
                .chunks_exact(3)
                .map(|p| Pt {
                    x: ((i16::from(p[0]) - 63) * sx + if p[0] >= 63 { 50 } else { -50 }) / 100,
                    y: ((i16::from(p[1]) - 15) * sy + if p[1] >= 15 { 50 } else { -50 }) / 100,
                    white: p[2] != 0,
                })
                .collect();
            let mut probe = Vec::with_capacity(32);
            for white in [true, false] {
                let a: Vec<_> = points
                    .iter()
                    .filter(|p| p.white == white)
                    .copied()
                    .collect();
                for i in 0..16 {
                    probe.push(a[(2 * i + 1) * a.len() / 32]);
                }
            }
            variants.push(Variant { points, probe });
        }
        Self {
            luma: vec![0; W * H],
            rgb: vec![[0; 3]; W * H],
            variants,
            last: None,
            diagnostic: Diagnostic::default(),
        }
    }
    /// The frame must represent the calibrated strip, never the whole game or
    /// desktop. The original capture timestamp is checked by the host.
    pub fn analyze(&mut self, frame: &Frame) -> Evidence {
        self.diagnostic=Diagnostic{width:frame.width,height:frame.height,..Diagnostic::default()};
        if !self.normalize(frame) {
            self.last = None;
            return Evidence::Unknown;
        }
        let (score, place) = self.find_title();
        self.last = if score >= 62 { place } else { None };
        let bar=self.bar();
        self.diagnostic.title_score=Some(score);
        self.diagnostic.blue_bar=Some(bar);
        if score>=79 {
            self.diagnostic.reason=Reason::TitleMatched;
            Evidence::Positive
        } else if score>=64 {
            self.diagnostic.reason=Reason::TitleBorderline;
            Evidence::Unknown
        } else if bar {
            self.diagnostic.reason=Reason::AnchoredBlue;
            Evidence::Unknown
        } else {
            self.diagnostic.reason=Reason::Clear;
            Evidence::Negative
        }
    }
    pub fn diagnostic(&self)->Diagnostic{self.diagnostic}
    fn normalize(&mut self, f: &Frame) -> bool {
        let sw = f.width as usize;
        let sh = f.height as usize;
        if sw < 400 || sh < 47 || sw > 2400 || sh > 282 {
            self.diagnostic.reason=Reason::Size;
            return false
        }
        if sw.checked_mul(sh).and_then(|v|v.checked_mul(4))!=Some(f.bgra.len()){
            self.diagnostic.reason=Reason::Bytes;
            return false
        }
        if sw * H * 4 < sh * W * 3 || sw * H * 3 > sh * W * 4 {
            self.diagnostic.reason=Reason::Aspect;
            return false
        }
        // Solid, black and near-empty GDI frames are not evidence of skill end.
        let (mut lo, mut hi, mut lit) = (255u8, 0u8, 0);
        for y in (0..sh).step_by((sh / 17).max(1)) {
            for x in (0..sw).step_by((sw / 37).max(1)) {
                let k = (y * sw + x) * 4;
                let v = luma(f.bgra[k + 2], f.bgra[k + 1], f.bgra[k]);
                for c in [v] {
                    lo = lo.min(c);
                    hi = hi.max(c)
                }
                if f.bgra[k..k + 3].iter().copied().max().unwrap_or(0) > 24 {
                    lit += 1
                }
            }
        }
        self.diagnostic.low=Some(lo);self.diagnostic.high=Some(hi);
        if hi<22 {self.diagnostic.reason=Reason::Dark;return false}
        if hi-lo<10 {self.diagnostic.reason=Reason::Flat;return false}
        if lit<6 {self.diagnostic.reason=Reason::Sparse;return false}
        if sw == W && sh == H {
            for (i, p) in f.bgra.chunks_exact(4).enumerate() {
                self.rgb[i] = [p[2], p[1], p[0]];
                self.luma[i] = luma(p[2], p[1], p[0]);
            }
        } else {
            for y in 0..H {
                let sy = y * sh / H;
                for x in 0..W {
                    let k = (sy * sw + x * sw / W) * 4;
                    let [b, g, r] = [f.bgra[k], f.bgra[k + 1], f.bgra[k + 2]];
                    self.luma[y * W + x] = luma(r, g, b);
                    self.rgb[y * W + x] = [r, g, b];
                }
            }
        }
        true
    }
    fn score(&self, at: Place, probe: bool) -> u8 {
        let t = &self.variants[at.variant];
        let pts = if probe { &t.probe } else { &t.points };
        let (mut good, mut total) = ([0u32; 2], [0u32; 2]);
        for p in pts {
            let x = at.x + p.x;
            let y = at.y + p.y;
            if x < 0 || x >= W as i16 || y < 0 || y >= H as i16 {
                return 0;
            }
            let v = self.luma[y as usize * W + x as usize];
            let k = usize::from(p.white);
            total[k] += 1;
            if if p.white { v > 171 } else { v < 96 } {
                good[k] += 1
            }
        }
        if total[0] == 0 || total[1] == 0 {
            return 0;
        }
        let d = 100 * good[0] / total[0];
        let b = 100 * good[1] / total[1];
        // Both white strokes and dark gaps must match: flat surfaces alone
        // cannot score highly even when many of the template points are dark.
        ((d.min(b) * 3 + (d + b) / 2) / 4) as u8
    }
    fn find_title(&self) -> (u8, Option<Place>) {
        let (mut best, mut loc) = (0, None);
        if let Some(p) = self.last {
            let s = self.score(p, false);
            if s >= 79 {
                return (s, Some(p));
            }
            best = s;
            loc = Some(p);
        }
        for vi in 0..self.variants.len() {
            for y in (20..=44).step_by(2) {
                for x in (304..=384).step_by(2) {
                    let p = Place { variant: vi, x, y };
                    if self.score(p, true) < 57 {
                        continue;
                    }
                    let s = self.score(p, false);
                    if s > best {
                        best = s;
                        loc = Some(p)
                    }
                    if s >= 85 {
                        return (s, Some(p));
                    }
                }
            }
        }
        if let Some(p) = loc {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let q = Place {
                        x: p.x + dx,
                        y: p.y + dy,
                        ..p
                    };
                    let s = self.score(q, false);
                    if s > best {
                        best = s;
                        loc = Some(q)
                    }
                }
            }
        }
        (best, loc)
    }
    fn bar(&self) -> bool {
        // If the expected left-anchored horizontal track still contains blue
        // but the title cannot be read (occluded, blurred), it is UNKNOWN,
        // not evidence of skill end. A same-location unrelated bar may cause
        // a conservative pause, never a positive skill identification.
        for y in (62..=82).step_by(4) {
            let mut run = 0;
            let mut localized = 0;
            for x in (28..200).step_by(3) {
                let mut yes = 0;
                for row in [y - 3, y, y + 3, y + 6] {
                    let [r, g, b] = self.rgb[row * W + x];
                    if is_blue(r, g, b) {
                        yes += 1
                    }
                }
                let [r0, g0, b0] = self.rgb[51 * W + x];
                let [r1, g1, b1] = self.rgb[92 * W + x];
                if yes >= 3 {
                    if run == 0 && x > 100 {
                        break;
                    }
                    run += 1;
                    if !is_blue(r0, g0, b0) || !is_blue(r1, g1, b1) {
                        localized += 1
                    }
                    if run >= 24 && localized >= 20 {
                        return true;
                    }
                } else {
                    run = 0;
                    localized = 0;
                }
            }
        }
        false
    }
}
fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((u32::from(r) * 76 + u32::from(g) * 150 + u32::from(b) * 29) >> 8) as u8
}
fn is_blue(r: u8, g: u8, b: u8) -> bool {
    let (r, g, b) = (i16::from(r), i16::from(g), i16::from(b));
    b > 105 && b - r >= 40 && g - r >= 15 && g <= b + 32
}

/// Does not emit any action. The host also requires a valid foreground and
/// physically held input, and must reset on capture error/focus change.
#[derive(Debug)]
pub struct Gate {
    paused: bool,
    negative: u8,
    latest: Option<u64>,
}
impl Default for Gate {
    fn default() -> Self {
        Self {
            paused: true,
            negative: 0,
            latest: None,
        }
    }
}
impl Gate {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn paused(&self) -> bool {
        self.paused
    }
    pub fn reset(&mut self) {
        *self = Self::default()
    }
    /// Timestamp of a unique captured result, using the host monotonic clock.
    /// A duplicate or stale negative must not complete the two-frame recovery.
    pub fn update(&mut self, evidence: Evidence, now_ms: u64) -> bool {
        if let Some(old) = self.latest {
            if now_ms < old {
                self.paused = true;
                self.negative = 0;
                return true;
            }
            if now_ms == old {
                if evidence != Evidence::Negative {
                    self.paused = true;
                    self.negative = 0
                }
                return self.paused;
            }
            if now_ms - old > MAX_AGE_MS {
                self.paused = true;
                self.negative = 0
            }
        }
        self.latest = Some(now_ms);
        match evidence {
            Evidence::Negative => {
                self.negative = self.negative.saturating_add(1).min(2);
                if self.negative >= 2 {
                    self.paused = false
                }
            }
            _ => {
                self.paused = true;
                self.negative = 0
            }
        }
        self.paused
    }
    pub fn guard(&mut self, now_ms: u64) -> bool {
        if self
            .latest
            .map_or(true, |old| now_ms < old || now_ms - old > MAX_AGE_MS)
        {
            self.paused = true;
            self.negative = 0;
        }
        self.paused
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    #[test]
    fn wipe_working_pixels_preserves_numeric_diagnostic_only() {
        let mut d=Detector::new();
        d.luma.fill(129);d.rgb.fill([20,30,40]);
        d.diagnostic.width=800;d.diagnostic.height=94;d.diagnostic.title_score=Some(27);
        let diagnostic=d.diagnostic();
        d.clear_pixels();
        assert!(d.luma.iter().all(|x|*x==0));
        assert!(d.rgb.iter().all(|x|*x==[0;3]));
        assert_eq!(d.diagnostic(),diagnostic);
    }
    fn frame(w: u32, h: u32, bgra: Vec<u8>) -> Frame {
        Frame {
            width: w,
            height: h,
            bgra,
            captured_at: Instant::now(),
        }
    }
    #[test]
    fn malformed() {
        let mut d = Detector::new();
        assert_eq!(d.analyze(&frame(800, 94, vec![0; 4])), Evidence::Unknown);
        assert_eq!(
            d.analyze(&frame(100, 100, vec![0; 100 * 100 * 4])),
            Evidence::Unknown
        );
    }
    #[test]
    fn black_and_plain() {
        let mut d = Detector::new();
        assert_eq!(
            d.analyze(&frame(800, 94, vec![0; W * H * 4])),
            Evidence::Unknown
        );
        assert_eq!(
            d.analyze(&frame(800, 94, vec![73; W * H * 4])),
            Evidence::Unknown
        );
    }
    #[test]
    fn two_unique_frames() {
        let mut g = Gate::default();
        assert!(g.paused());
        assert!(g.update(Evidence::Negative, 100));
        assert!(g.update(Evidence::Negative, 100));
        assert!(!g.update(Evidence::Negative, 116));
        assert!(!g.guard(150))
    }
    #[test]
    fn every_unknown_or_positive_stops() {
        let mut g = Gate::default();
        g.update(Evidence::Negative, 1);
        g.update(Evidence::Negative, 17);
        assert!(g.update(Evidence::Positive, 33));
        assert!(g.update(Evidence::Negative, 49));
        assert!(g.update(Evidence::Unknown, 66));
        assert!(g.update(Evidence::Negative, 82));
        assert!(!g.update(Evidence::Negative, 98))
    }
    #[test]
    fn stale_and_backwards_never_clear() {
        let mut g = Gate::default();
        g.update(Evidence::Negative, 100);
        g.update(Evidence::Negative, 116);
        assert!(g.guard(267));
        assert!(g.update(Evidence::Negative, 99));
        assert!(g.update(Evidence::Negative, 280));
        assert!(!g.update(Evidence::Negative, 296));
        assert!(g.guard(10));
        g.reset();
        assert!(g.guard(999))
    }
    #[test]
    fn large_gap_requires_two_new_frames() {
        let mut g = Gate::default();
        assert!(g.update(Evidence::Negative, 1));
        assert!(g.update(Evidence::Negative, 500));
        assert!(!g.update(Evidence::Negative, 516));
        assert!(g.update(Evidence::Positive, 516))
    }
    #[test]
    fn colored_uniform_and_insufficient_resolution_unknown() {
        let mut d = Detector::new();
        let solid = [240, 170, 45, 255].repeat(W * H);
        assert_eq!(d.analyze(&frame(800, 94, solid)), Evidence::Unknown);
        let mut small = vec![28; 200 * 23 * 4];
        for y in 0..23 {
            small[y * 200 * 4] = 200;
        }
        assert_eq!(d.analyze(&frame(200, 23, small)), Evidence::Unknown);
    }
    fn artificial(title: bool, length: usize) -> Frame {
        let mut p = vec![0; W * H * 4];
        for y in 0..H {
            for x in 0..W {
                let c = if ((x / 32 + y / 8) % 2) == 0 { 45 } else { 108 };
                p[(y * W + x) * 4..(y * W + x) * 4 + 4].copy_from_slice(&[c, c, c, 255]);
            }
        }
        for y in 67..79 {
            for x in 49..49 + length {
                p[(y * W + x) * 4..(y * W + x) * 4 + 4].copy_from_slice(&[240, 170, 45, 255]);
            }
        }
        if title {
            for v in MASK.chunks_exact(3) {
                let x = 277 + v[0] as usize;
                let y = 15 + v[1] as usize;
                let c = if v[2] == 1 { 240 } else { 24 };
                for yy in y..y + 2 {
                    for xx in x..x + 2 {
                        p[(yy * W + xx) * 4..(yy * W + xx) * 4 + 4]
                            .copy_from_slice(&[c, c, c, 255]);
                    }
                }
            }
        }
        frame(W as u32, H as u32, p)
    }
    #[test]
    fn exact_title_survives_zero_and_tiny_blue_widths() {
        let mut d = Detector::new();
        for x in [0, 1, 3, 8, 24, 48, 706] {
            assert_eq!(
                d.analyze(&artificial(true, x)),
                Evidence::Positive,
                "length {x}"
            );
        }
    }
    #[test]
    fn similar_color_without_four_glyphs_is_not_skill() {
        for w in [0, 5, 128, 400, 706] {
            assert_ne!(
                Detector::new().analyze(&artificial(false, w)),
                Evidence::Positive,
                "length {w}"
            );
        }
    }
    #[test]
    fn diagnostic_reports_real_quality_or_evidence_not_guessed_probabilities() {
        let mut d=Detector::new();
        assert_eq!(d.analyze(&frame(800,94,vec![0;W*H*4])),Evidence::Unknown);
        let q=d.diagnostic();assert_eq!(q.reason,Reason::Dark);assert_eq!(q.high,Some(0));
        assert_eq!(q.title_score,None);
        assert_eq!(d.analyze(&frame(800,94,vec![73;W*H*4])),Evidence::Unknown);
        assert_eq!(d.diagnostic().reason,Reason::Flat);
        assert_eq!(d.analyze(&frame(800,94,vec![0;4])),Evidence::Unknown);
        assert_eq!(d.diagnostic().reason,Reason::Bytes);
        assert_eq!(d.analyze(&artificial(true,0)),Evidence::Positive);
        assert_eq!(d.diagnostic().reason,Reason::TitleMatched);
        assert_eq!(d.analyze(&artificial(false,706)),Evidence::Unknown);
        assert_eq!(d.diagnostic().reason,Reason::AnchoredBlue);
        assert_eq!(d.analyze(&artificial(false,0)),Evidence::Negative);
        assert_eq!(d.diagnostic().reason,Reason::Clear);
    }
}
