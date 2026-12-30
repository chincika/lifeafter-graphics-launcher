//! Standard Windows Graphics Capture (window-only) backend.
//! Only explicitly requested exact-target capture; independently validate
//! root HWND/PID and physical geometry. Keeps the system capture border,
//! never targets a monitor, never modifies display affinity or protected data.
//! The frame pool receives the verified window surface; only the client ROI
//! is copied into a CPU-visible D3D11 staging texture, no full-surface mapping.
use crate::model::Target;
use std::{
    fmt,
    marker::PhantomData,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{factory, Interface, HRESULT},
    Graphics::{
        Capture::{
            Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
            GraphicsCaptureSession,
        },
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
    },
    Win32::{
        Foundation::{HMODULE, HWND as WgcHwnd},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{
                Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
                IDXGIAdapter, IDXGIDevice, DXGI_ERROR_WAS_STILL_DRAWING,
            },
        },
        System::{
            Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
                RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED,
            },
        },
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::{
        Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS},
        Gdi::ClientToScreen,
    },
    UI::{
        HiDpi::{
            AreDpiAwarenessContextsEqual, GetDpiForWindow, GetThreadDpiAwarenessContext,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        },
        WindowsAndMessaging::{
            GetClientRect, GetForegroundWindow, GetWindowDisplayAffinity, GetWindowThreadProcessId,
            IsIconic, IsWindowVisible,
        },
    },
};
const WIDTH: u32 = 800;
const HEIGHT: u32 = 94;
const LEN: usize = (WIDTH * HEIGHT * 4) as usize;
const FRESH: Duration = Duration::from_millis(100);
const COPY_WAIT: Duration = Duration::from_millis(20);
#[derive(Debug)]
pub enum WgcError {
    Focus,
    Geometry,
    GeometryAt(u32),
    GeometryChanged { phase: u32, old: GeometrySnapshot, new: GeometrySnapshot },
    Protected,
    Unavailable,
    Waiting,
    Stale,
    InvalidPixels,
    GeometrySize {
        stage: &'static str,
        item: [i32; 2],
        dwm: [u32; 2],
        client: [u32; 2],
        dpi: u32,
    },
    Api(&'static str, HRESULT),
    GpuBusy,
}
impl fmt::Display for WgcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Focus => write!(f, "WGC 目标已失去前台"),
            Self::Geometry => write!(f, "WGC 内容尺寸/物理客户区不匹配"),
            Self::GeometryAt(phase) => write!(f, "WGC 几何/映射校验拒绝 (阶段 {phase})"),
            Self::GeometryChanged {phase, old, new} => write!(
                f, "WGC 已确认窗口几何变化(阶段 {phase})：客户区 {:?}->{:?} / DWM {:?}->{:?} / DPI {}->{}",
                old.client, new.client, old.dwm, new.dwm, old.dpi, new.dpi),
            Self::GeometrySize {
                stage,
                item,
                dwm,
                client,
                dpi,
            } => write!(
                f,
                "WGC {} {}×{}，DWM {}×{}，客户区 {}×{}，DPI {}；无法精确映射",
                stage, item[0], item[1], dwm[0], dwm[1], client[0], client[1], dpi
            ),
            Self::Protected => write!(f, "WGC 窗口内容保护"),
            Self::Unavailable => write!(f, "WGC 标准窗口捕获不可用"),
            Self::Waiting => write!(f, "WGC 尚无新目标帧"),
            Self::Stale => write!(f, "WGC 帧时间过期或重复"),
            Self::InvalidPixels => write!(f, "WGC ROI 黑屏/无有效像素"),
            Self::Api(stage, code) => write!(f, "WGC {stage} (0x{:08X})", code.0 as u32),
            Self::GpuBusy => write!(f, "WGC ROI GPU读取未及时完成"),
        }
    }
}
impl std::error::Error for WgcError {}
fn api<T>(r: windows::core::Result<T>, stage: &'static str) -> Result<T, WgcError> {
    r.map_err(|e| WgcError::Api(stage, e.code()))
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}
impl Rect {
    fn from(v: RECT) -> Self {
        Self {
            l: v.left,
            t: v.top,
            r: v.right,
            b: v.bottom,
        }
    }
    fn width(self) -> Option<u32> {
        let n = self.r.checked_sub(self.l)?;
        if n > 0 {
            Some(n as u32)
        } else {
            None
        }
    }
    fn height(self) -> Option<u32> {
        let n = self.b.checked_sub(self.t)?;
        if n > 0 {
            Some(n as u32)
        } else {
            None
        }
    }
    fn inside(self, other: Self) -> bool {
        self.width().is_some()
            && self.height().is_some()
            && self.l >= other.l
            && self.t >= other.t
            && self.r <= other.r
            && self.b <= other.b
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Geo {
    client: Rect,
    dwm: Rect,
    dpi: u32,
}
/// Anonymous numeric geometry only: never includes pixels, names or paths.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GeometrySnapshot {
    pub client: [u32; 2], pub dwm: [u32; 2], pub roi: [u32; 2], pub dpi: u32,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Metrics {
    pub initial: GeometrySnapshot, pub observed: GeometrySnapshot,
    pub item: [u32; 2], pub content: [u32; 2], pub texture: [u32; 2],
    pub row_pitch: u32,
}
fn snapshot(g: Geo) -> GeometrySnapshot {
    GeometrySnapshot {
        client: dim(g.client), dwm: dim(g.dwm), dpi: g.dpi,
        roi: exact_skill_roi(g.client).map(dim).unwrap_or([0, 0]),
    }
}
fn stable_geometry(initial: Geo, observed: Geo, phase: u32) -> Result<(), WgcError> {
    if initial != observed {
        return Err(WgcError::GeometryChanged { phase, old:snapshot(initial), new:snapshot(observed) });
    }
    Ok(())
}
fn exact_roi(g: Geo, roi: Rect) -> Result<(), WgcError> {
    if exact_skill_roi(g.client) != Some(roi) { return Err(WgcError::GeometryAt(12)); }
    Ok(())
}
/// Independently certify requested physical ROI. No capture or session.
pub fn inspect_roi(t: Target) -> Result<([i32; 4], GeometrySnapshot), WgcError> {
    let geo = geometry(t)?;
    let roi = exact_skill_roi(geo.client).ok_or(WgcError::GeometryAt(12))?;
    Ok(([roi.l,roi.t,roi.r,roi.b],snapshot(geo)))
}
/// Exact physical frame-size matching. No DPI multiply, no alternate rectangle
/// guessed from a whole desktop frame. ROI must be inside the root's client
/// and that root's DWM visible box, using one screen-coordinate basis.
fn map_rect(client: Rect, dwm: Rect, roi: Rect, content: [u32; 2]) -> Option<Rect> {
    if dwm.width() != Some(content[0])
        || dwm.height() != Some(content[1])
        || !roi.inside(client)
        || !roi.inside(dwm)
        || !client.inside(dwm)
    {
        return None;
    }
    let m = Rect {
        l: roi.l.checked_sub(dwm.l)?,
        t: roi.t.checked_sub(dwm.t)?,
        r: roi.r.checked_sub(dwm.l)?,
        b: roi.b.checked_sub(dwm.t)?,
    };
    let (w, h) = (m.width()?, m.height()?);
    if w < 400 || h < 47 || w > 2400 || h > 282 {
        return None;
    }
    Some(m)
}
fn dim(rect: Rect) -> [u32; 2] {
    [rect.width().unwrap_or(0), rect.height().unwrap_or(0)]
}
fn geom_size_err(stage: &'static str, item: [i32; 2], geo: Geo) -> WgcError {
    WgcError::GeometrySize {
        stage,
        item,
        dwm: dim(geo.dwm),
        client: dim(geo.client),
        dpi: geo.dpi,
    }
}
/// The designated static skill ROI, using *physical* client pixels. Never
/// accept another arbitrary area as successful calibrated skill capture.
fn exact_skill_roi(client: Rect) -> Option<Rect> {
    let w = i64::from(client.width()?);
    let h = i64::from(client.height()?);
    Some(Rect {
        l: client.l.checked_add((w * 3300 / 10000) as i32)?,
        t: client.t.checked_add((h * 6460 / 10000) as i32)?,
        r: client.l.checked_add(((w * 6680 + 9999) / 10000) as i32)?,
        b: client.t.checked_add(((h * 7165 + 9999) / 10000) as i32)?,
    })
}
fn geometry(t: Target) -> Result<Geo, WgcError> {
    unsafe {
        let h = t.0 as HWND;
        if h.is_null()
            || t.1 == 0
            || GetForegroundWindow() != h
            || IsWindowVisible(h) == 0
            || IsIconic(h) != 0
        {
            return Err(WgcError::Focus);
        }
        let mut pid = 0;
        if GetWindowThreadProcessId(h, &mut pid) == 0 || pid != t.1 {
            return Err(WgcError::Focus);
        }
        // Both Win32 ClientToScreen and DWM bounds must be physical pixels.
        if AreDpiAwarenessContextsEqual(
            GetThreadDpiAwarenessContext(),
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        ) == 0
        {
            return Err(WgcError::GeometryAt(1));
        }
        let mut cloak = 0u32;
        if DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, (&mut cloak as *mut u32).cast(), 4) < 0
            || cloak != 0
        {
            return Err(WgcError::Focus);
        }
        let mut affinity = 0u32;
        if GetWindowDisplayAffinity(h, &mut affinity) != 0 && affinity != 0 {
            return Err(WgcError::Protected);
        }
        let mut rect: RECT = std::mem::zeroed();
        let mut origin = POINT { x: 0, y: 0 };
        let mut ext: RECT = std::mem::zeroed();
        if GetClientRect(h, &mut rect) == 0
            || rect.left != 0
            || rect.top != 0
            || ClientToScreen(h, &mut origin) == 0
            || DwmGetWindowAttribute(
                h,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&mut ext as *mut RECT).cast(),
                std::mem::size_of::<RECT>() as u32,
            ) < 0
        {
            return Err(WgcError::GeometryAt(2));
        }
        let client = Rect {
            l: origin.x,
            t: origin.y,
            r: origin.x.checked_add(rect.right).ok_or(WgcError::GeometryAt(3))?,
            b: origin
                .y
                .checked_add(rect.bottom)
                .ok_or(WgcError::GeometryAt(3))?,
        };
        let dwm = Rect::from(ext);
        if !client.inside(dwm) {
            return Err(WgcError::GeometryAt(4));
        }
        let dpi = GetDpiForWindow(h);
        if dpi == 0 {
            return Err(WgcError::GeometryAt(5));
        }
        Ok(Geo { client, dwm, dpi })
    }
}
fn age_100ns(frame: i64, qpc_ticks: i64, freq: i64) -> Option<Duration> {
    if frame <= 0 || qpc_ticks < 0 || freq <= 0 {
        return None;
    }
    let now = i128::from(qpc_ticks)
        .checked_mul(10_000_000)?
        .checked_div(i128::from(freq))?;
    let diff = now.checked_sub(i128::from(frame))?;
    if diff < 0 {
        return None;
    }
    let ns = u64::try_from(diff.checked_mul(100)?).ok()?;
    let age = Duration::from_nanos(ns);
    if age > FRESH {
        None
    } else {
        Some(age)
    }
}
// Duplicate or late pool entries are not evidence. Drop them before pixel
// access without advancing the prior sample. A reversed or invalid clock
// remains an error. Parent-side 100 ms expiry and 500 ms hold still apply.
fn pool_time(frame:i64, previous:i64, ticks:i64, freq:i64)->Result<Duration,WgcError>{
    if frame<=0 || frame<previous || ticks<0 || freq<=0 {return Err(WgcError::Stale)}
    let age=i128::from(ticks)*10_000_000/i128::from(freq)-i128::from(frame);
    if !(0..=6_000_000).contains(&age){return Err(WgcError::Stale)}
    if frame==previous || age>1_000_000 {return Err(WgcError::Waiting)}
    age_100ns(frame,ticks,freq).ok_or(WgcError::Stale)
}
#[test]
fn old_pool_entry_never_renews_the_clock(){
    assert!(matches!(pool_time(99_000_000,99_000_000,100_000_000,10_000_000),Err(WgcError::Waiting)));
    assert!(matches!(pool_time(98_900_000,98_000_000,100_000_000,10_000_000),Err(WgcError::Waiting)));
    assert!(matches!(pool_time(98_900_000,99_000_000,100_000_000,10_000_000),Err(WgcError::Stale)));
    assert!(matches!(pool_time(100_000_001,99_000_000,100_000_000,10_000_000),Err(WgcError::Stale)));
    assert!(pool_time(99_900_000,99_000_000,100_000_000,10_000_000).is_ok());
}
fn mark(frame: i64,previous:i64) -> Result<Instant, WgcError> {
    let (mut qpc, mut freq) = (0i64, 0i64);
    // QPC is the compositor frame's documented SystemRelativeTime basis.
    let now = Instant::now();
    unsafe {
        api(QueryPerformanceCounter(&mut qpc), "QPC")?;
        api(QueryPerformanceFrequency(&mut freq), "QPC频率")?;
    }
    now.checked_sub(pool_time(frame,previous,qpc,freq)?)
        .ok_or(WgcError::Stale)
}
// A raw pool entry has no input authority. Check both slots before deciding
// there is no usable frame. Never publish a rejected time or replace it with
// the poll time. Errors from the API itself still terminate the read.
fn select_timed<T>(
    mut read:impl FnMut()->Result<Option<(T,i64)>,WgcError>,
    mut validate:impl FnMut(i64)->Result<Instant,WgcError>,
    discarded:&mut u32,
)->Result<(T,i64,Instant),WgcError>{
    let mut best:Option<(T,i64,Instant)>=None;
    for _ in 0..2 {
        let Some((frame,stamp))=read()? else{break};
        match validate(stamp) {
            Ok(at)=>if best.as_ref().is_none_or(|v|stamp>v.1){best=Some((frame,stamp,at))},
            Err(WgcError::Stale|WgcError::Waiting)=>*discarded=discarded.saturating_add(1),
            Err(e)=>return Err(e),
        }
    }
    best.ok_or(WgcError::Waiting)
}
#[test]
fn valid_first_slot_survives_invalid_second_and_api_errors_still_win(){
    let now=Instant::now();
    let mut dropped=0;
    for (a,b,want) in [(7,0,7),(0,8,8),(8,7,8),(7,8,8),(8,99,8)] {
        let mut slots=[a,b].into_iter();
        let got=select_timed(||Ok(slots.next().map(|n|(n,n))),
            |x|if (7..=8).contains(&x){Ok(now)}else{Err(WgcError::Stale)},&mut dropped).unwrap();
        assert_eq!(got,(want,want,now));
    }
    assert_eq!(dropped,3);
    let mut seq=[Ok(Some((1,1))),Err(WgcError::Protected)].into_iter();
    assert!(matches!(select_timed(||seq.next().unwrap(),|_|Ok(now),&mut dropped),Err(WgcError::Protected)));
}
#[test]
fn fourteen_invalid_slots_do_not_revoke_the_sixty_three_valid_frames(){
    let mut dropped=0;
    let mut valid=0;
    let mut waiting=0;
    for i in 1..=77 {
        let mut slot=Some(((),i));
        let result=select_timed(||Ok(slot.take()),|x|if x%5==0&&x<=70{Err(WgcError::Stale)}else{Ok(Instant::now())},&mut dropped);
        match result {Ok(_)=>valid+=1,Err(WgcError::Waiting)=>waiting+=1,_=>panic!("unexpected cancellation")}
    }
    assert_eq!((valid,waiting,dropped),(63,14,14));
}
struct Apartment;
impl Apartment {
    fn init() -> Result<Self, WgcError> {
        unsafe {
            api(RoInitialize(RO_INIT_MULTITHREADED), "WinRT初始化")?;
        }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}
struct FrameGuard(Direct3D11CaptureFrame);
impl Drop for FrameGuard {
    fn drop(&mut self) {
        let _ = self.0.Close();
    }
}
// The published WinRT signature explicitly permits a null frame when the pool
// is empty. windows-core 0.62 Type::from_abi rejects null as Error::empty()
// with HRESULT 0, so use the generated official ABI's return/out pair here,
// not the non-null projected Result<Direct3D11CaptureFrame>. A genuine failing
// HRESULT, including E_POINTER, is not an empty-queue indication.


unsafe fn nullable_frame_abi(
    status: HRESULT,
    ptr: *mut core::ffi::c_void,
) -> Result<Option<FrameGuard>, WgcError> {
    if status.is_err() {
        return Err(WgcError::Api("读取新帧", status));
    }
    if ptr.is_null() {
        return Ok(None);
    }
    // The successful WinRT out parameter transfers one interface reference.
    // Construct an owned object only on success with a non-null ABI pointer.
    Ok(Some(FrameGuard(unsafe { Direct3D11CaptureFrame::from_raw(ptr) })))
}

fn nullable_next(pool: &Direct3D11CaptureFramePool) -> Result<Option<FrameGuard>, WgcError> {
    let mut ptr = std::ptr::null_mut();
    unsafe {
        let status = (Interface::vtable(pool).TryGetNextFrame)(Interface::as_raw(pool), &mut ptr);
        nullable_frame_abi(status, ptr)
    }
}

/// The pool has exactly two buffers. Stop on empty or pending, and retain the
/// latest acquired frame if the immediately following poll returns null.
/// Any true API error fails closed, releasing all acquired frame guards.
fn drain_latest<T>(
    mut poll: impl FnMut() -> Result<Option<T>, WgcError>,
) -> Result<T, WgcError> {
    let mut latest = None;
    for _ in 0..2 {
        match poll()? {
            Some(frame) => latest = Some(frame),
            None => break,
        }
    }
    latest.ok_or(WgcError::Waiting)
}

pub struct Wgc {
    target: Target,
    expected_size: [u32; 2],
    expected_dpi: u32,
    baseline: Geo,
    metrics: Metrics,
    _item: GraphicsCaptureItem,
    session: GraphicsCaptureSession,
    pool: Direct3D11CaptureFramePool,
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    staging: Option<(u32, u32, ID3D11Texture2D)>,
    discarded:u32,
    last_frame: i64,
    last_success: i64,
    diagnostic: String,
    // Explicitly keep this object on the single vision thread.
    _thread: PhantomData<Rc<()>>,
    _apartment: Apartment,
}
impl Wgc {
    /// Caller has independently verified the exact executable and explicit
    /// user visual enablement. WGC itself revalidates HWND/PID/foreground.
    pub fn new(target: Target) -> Result<Self, WgcError> {
        let before = geometry(target)?;
        let apartment = Apartment::init()?;
        if !api(GraphicsCaptureSession::IsSupported(), "可用性")? {
            return Err(WgcError::Unavailable);
        }
        let interop = api(
            factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>(),
            "窗口捕获工厂",
        )?;
        let item: GraphicsCaptureItem = unsafe {
            api(
                interop.CreateForWindow(WgcHwnd(target.0 as *mut _)),
                "创建指定窗口捕获项",
            )?
        };
        let size = api(item.Size(), "窗口捕获尺寸")?;
        let item_size = [size.Width, size.Height];
        if size.Width <= 0 || size.Height <= 0 {
            return Err(geom_size_err("Item.Size", item_size, before));
        }
        let expected_size = [size.Width as u32, size.Height as u32];
        if dim(before.dwm) != expected_size || expected_size[0] > 8192 || expected_size[1] > 8192 {
            // A failed size match is not itself proof of a target resize. Recheck
            // actual foreground geometry; only a positive change can restart.
            stable_geometry(before, geometry(target)?, 20)?;
            return Err(geom_size_err("Item.Size", item_size, before));
        }
        let (mut dev, mut ctx) = (None, None);
        unsafe {
            api(
                D3D11CreateDevice(
                    None::<&IDXGIAdapter>,
                    D3D_DRIVER_TYPE_HARDWARE,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    None,
                    D3D11_SDK_VERSION,
                    Some(&mut dev),
                    None,
                    Some(&mut ctx),
                ),
                "创建硬件D3D11",
            )?;
        }
        let device = dev.ok_or(WgcError::Unavailable)?;
        let ctx = ctx.ok_or(WgcError::Unavailable)?;
        let dxgi: IDXGIDevice = api(device.cast(), "DXGI设备")?;
        let rt: IDirect3DDevice = unsafe {
            api(
                api(CreateDirect3D11DeviceFromDXGIDevice(&dxgi), "WinRT D3D设备")?.cast(),
                "IDirect3DDevice",
            )?
        };
        let pool = api(
            Direct3D11CaptureFramePool::CreateFreeThreaded(
                &rt,
                DirectXPixelFormat::B8G8R8A8UIntNormalized,
                2,
                size,
            ),
            "帧池",
        )?;
        let session = match api(pool.CreateCaptureSession(&item), "创建捕获会话") { Ok(v)=>v,Err(e)=>{let _=pool.Close();return Err(e)} };
        if let Err(e) = geometry(target).and_then(|g| stable_geometry(before, g, 20)) {
            let _ = session.Close();
            let _ = pool.Close();
            return Err(e);
        }
        // Do not request borderless capture, modify window affinity, or fall
        // back to fullscreen/monitor capture. Ordinary OS session only.
        if let Err(e)=api(session.StartCapture(), "启动指定窗口捕获"){let _=session.Close();let _=pool.Close();return Err(e)}
        let client = dim(before.client);
        let diagnostic = format!(
            "WGC Item {}×{} / DWM {}×{} / 客户区 {}×{} / DPI {} · 等待新帧",
            expected_size[0],
            expected_size[1],
            expected_size[0],
            expected_size[1],
            client[0],
            client[1],
            before.dpi
        );
        Ok(Self {
            target,
            expected_size,
            expected_dpi: before.dpi,
            baseline: before,
            metrics: Metrics {initial:snapshot(before), observed:snapshot(before), item:expected_size,
                content:[0,0], texture:[0,0], row_pitch:0},
            _item: item,
            session,
            pool,
            device,
            ctx,
            staging: None,
            discarded:0,
            last_frame: 0,
            last_success: 0,
            diagnostic,
            _thread: PhantomData,
            _apartment: apartment,
        })
    }
    fn next(&mut self) -> Result<(FrameGuard,i64,Instant), WgcError> {
        let previous=self.last_frame;
        select_timed(|| {
            let Some(frame)=nullable_next(&self.pool)? else {return Ok(None)};
            let stamp=api(frame.0.SystemRelativeTime(),"合成器帧时间")?.Duration;
            Ok(Some((frame,stamp)))
        }, |stamp|mark(stamp,previous), &mut self.discarded)
    }
    pub fn discarded(&self)->u32 {self.discarded}
    fn staging(&mut self, w: u32, h: u32) -> Result<ID3D11Texture2D, WgcError> {
        if let Some((sw, sh, t)) = &self.staging {
            if (*sw, *sh) == (w, h) {
                return Ok(t.clone());
            }
        }
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut t = None;
        unsafe {
            api(
                self.device.CreateTexture2D(&desc, None, Some(&mut t)),
                "ROI staging纹理",
            )?;
        }
        let t = t.ok_or(WgcError::Unavailable)?;
        self.staging = Some((w, h, t.clone()));
        Ok(t)
    }
    /// Read the supplied root-client ROI in physical screen coordinates.
    /// On any error output is wiped. A returned Instant is compositor time,
    /// NOT the time a cached GPU result happened to be read.
    pub fn diagnostic(&self) -> &str {
        &self.diagnostic
    }
    /// QPC-derived 100ns time of the last fully validated successful ROI;
    /// never use it as a fresh response after read_roi returned Err.
    pub fn last_frame_qpc_100ns(&self) -> i64 {
        self.last_success
    }
    pub fn metrics(&self) -> Metrics { self.metrics }
    /// Immediately before publishing classified evidence, enforce the same
    /// verified physical geometry that existed at capture-session creation.
    pub fn validate_epoch(&mut self, target:Target, screen:[i32;4]) -> Result<(),WgcError>{
        if target!=self.target { return Err(WgcError::Focus); }
        let g=geometry(target)?;
        self.metrics.observed=snapshot(g);
        stable_geometry(self.baseline,g,22)?;
        exact_roi(g,Rect{l:screen[0],t:screen[1],r:screen[2],b:screen[3]})
    }
    pub fn read_roi(
        &mut self,
        target: Target,
        screen: [i32; 4],
        out: &mut Vec<u8>,
    ) -> Result<Instant, WgcError> {
        out.resize(LEN, 0);
        out.fill(0);
        self.metrics.content=[0,0];self.metrics.texture=[0,0];self.metrics.row_pitch=0;
        self.diagnostic = format!(
            "WGC Item {}×{} / DPI {}",
            self.expected_size[0], self.expected_size[1], self.expected_dpi
        );
        let result = self.read_inner(
            target,
            Rect {
                l: screen[0],
                t: screen[1],
                r: screen[2],
                b: screen[3],
            },
            out,
        );
        if let Err(ref e) = result {
            out.fill(0);
            self.diagnostic.push_str(&format!(" · {e}"));
        }
        result
    }
    fn read_inner(
        &mut self,
        target: Target,
        roi: Rect,
        out: &mut [u8],
    ) -> Result<Instant, WgcError> {
        if target != self.target {
            return Err(WgcError::Focus);
        }
        let before = geometry(target)?;
        let client = dim(before.client);
        let dwm = dim(before.dwm);
        self.diagnostic = format!(
            "WGC Item {}×{} / DWM {}×{} / 客户区 {}×{} / DPI {}",
            self.expected_size[0],
            self.expected_size[1],
            dwm[0],
            dwm[1],
            client[0],
            client[1],
            before.dpi
        );
        self.metrics.observed=snapshot(before);
        stable_geometry(self.baseline,before,21)?;
        exact_roi(before,roi)?;
        let (frame,stamp,captured_at)=self.next()?;
        self.last_frame = stamp;
        let content = api(frame.0.ContentSize(), "本帧内容尺寸")?;
        let item = [content.Width, content.Height];
        if item[0] <= 0 || item[1] <= 0 {
            return Err(geom_size_err("ContentSize", item, before));
        }
        let content = [item[0] as u32, item[1] as u32];
        self.metrics.content=content;
        self.diagnostic
            .push_str(&format!(" / Content {}×{}", content[0], content[1]));
        if content != self.expected_size || content != dwm {
            let after=geometry(target)?;
            self.metrics.observed=snapshot(after);
            stable_geometry(before,after,24)?;
            return Err(geom_size_err("ContentSize", item, before));
        }
        let mapped = map_rect(before.client, before.dwm, roi, content).ok_or(WgcError::GeometryAt(31))?;
        let surface = api(frame.0.Surface(), "窗口Surface")?;
        let interop: IDirect3DDxgiInterfaceAccess = api(surface.cast(), "DXGI Surface互操作")?;
        let texture: ID3D11Texture2D = unsafe { api(interop.GetInterface(), "窗口GPU纹理")? };
        let mut src_desc = D3D11_TEXTURE2D_DESC::default();
        unsafe {
            texture.GetDesc(&mut src_desc);
        }
        self.metrics.texture=[src_desc.Width,src_desc.Height];
        if src_desc.Width < content[0]
            || src_desc.Height < content[1]
            || src_desc.Format != DXGI_FORMAT_B8G8R8A8_UNORM
            || src_desc.SampleDesc.Count != 1
            || src_desc.MipLevels == 0
            || src_desc.ArraySize != 1
        {
            return Err(WgcError::GeometryAt(32));
        }
        let w = mapped.width().unwrap();
        let h = mapped.height().unwrap();
        self.diagnostic.push_str(&format!(
            " / ROI {}×{} (偏移 {},{})",
            w, h, mapped.l, mapped.t
        ));
        let staging = self.staging(w, h)?;
        let box_ = D3D11_BOX {
            left: mapped.l as u32,
            top: mapped.t as u32,
            front: 0,
            right: mapped.r as u32,
            bottom: mapped.b as u32,
            back: 1,
        };
        unsafe {
            self.ctx
                .CopySubresourceRegion(&staging, 0, 0, 0, 0, &texture, 0, Some(&box_));
            self.ctx.Flush();
        }
        let copy_started = Instant::now();
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        loop {
            match unsafe {
                self.ctx.Map(
                    &staging,
                    0,
                    D3D11_MAP_READ,
                    D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32,
                    Some(&mut map),
                )
            } {
                Ok(()) => break,
                Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => {
                    if copy_started.elapsed() > COPY_WAIT {
                        return Err(WgcError::GpuBusy);
                    }
                    thread::sleep(Duration::from_millis(1));
                }
                Err(e) => return Err(WgcError::Api("只读ROI staging", e.code())),
            }
        }
        self.metrics.row_pitch=map.RowPitch;
        let result = if map.pData.is_null() {
            Err(WgcError::GeometryAt(33))
        } else if map.RowPitch < w * 4 {
            Err(WgcError::GeometryAt(34))
        } else {
            let data = map.pData as *const u8;
            for y in 0..HEIGHT {
                let sy = y * h / HEIGHT;
                for x in 0..WIDTH {
                    let sx = x * w / WIDTH;
                    let i = ((y * WIDTH + x) * 4) as usize;
                    unsafe {
                        let ptr =
                            data.add((sy as usize) * (map.RowPitch as usize) + sx as usize * 4);
                        out[i] = *ptr;
                        out[i + 1] = *ptr.add(1);
                        out[i + 2] = *ptr.add(2);
                        out[i + 3] = 255;
                    }
                }
            }
            Ok(())
        };
        unsafe { self.ctx.Unmap(&staging, 0) }
        result?;
        // Race/occlusion safety: WGC is exact-window, metadata remains the
        // same target, root client and DWM geometry across the entire copy.
        let after=geometry(target)?;
        self.metrics.observed=snapshot(after);
        stable_geometry(before,after,23)?;
        if captured_at.elapsed() > FRESH {
            // Geometry was verified. A late GPU copy cannot vote or renew a lease.
            self.discarded=self.discarded.saturating_add(1);
            return Err(WgcError::Waiting);
        }
        let mut lo = [255u8; 3];
        let mut hi = [0u8; 3];
        let mut bright = 0;
        for p in out.chunks_exact(4) {
            if p[0].max(p[1]).max(p[2]) > 10 {
                bright += 1
            }
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
        }
        if bright < ((WIDTH * HEIGHT) / 200) || (0..3).all(|i| hi[i] - lo[i] < 6) {
            return Err(WgcError::InvalidPixels);
        }
        self.last_success = stamp;
        self.diagnostic.push_str(&format!(
            " / QPC帧龄 {}ms",
            captured_at.elapsed().as_millis()
        ));
        Ok(captured_at)
    }
}
impl Drop for Wgc {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_reported_client_with_physical_border_no_dpi_rescale() {
        // Client 2369x1333 at screen (60,40), default relative ROI floor/ceil.
        let client = Rect {
            l: 60,
            t: 40,
            r: 2429,
            b: 1373,
        };
        let dwm = Rect {
            l: 59,
            t: 8,
            r: 2430,
            b: 1374,
        };
        let roi = Rect {
            l: 841,
            t: 901,
            r: 1643,
            b: 996,
        };
        assert_eq!(
            map_rect(client, dwm, roi, [2371, 1366]),
            Some(Rect {
                l: 782,
                t: 893,
                r: 1584,
                b: 988
            })
        );
        // Desktop-size or DIP-size frames are not interchangeable.
        assert!(map_rect(client, dwm, roi, [2560, 1440]).is_none());
        assert!(map_rect(client, dwm, roi, [1897, 1093]).is_none());
    }
    #[test]
    fn wrong_or_outside_geometry_is_not_guessed() {
        let client = Rect {
            l: -1500,
            t: 100,
            r: 869,
            b: 1433,
        };
        let visible = Rect {
            l: -1501,
            t: 68,
            r: 870,
            b: 1434,
        };
        let roi = Rect {
            l: -719,
            t: 961,
            r: 83,
            b: 1056,
        };
        assert_eq!(
            map_rect(client, visible, roi, [2371, 1366]),
            Some(Rect {
                l: 782,
                t: 893,
                r: 1584,
                b: 988
            })
        );
        assert!(map_rect(client, visible, Rect { t: 80, ..roi }, [2371, 1366]).is_none());
        assert!(map_rect(client, visible, Rect { r: 900, ..roi }, [2371, 1366]).is_none());
    }
    #[test]
    fn qpc_timestamp_boundary_not_read_time() {
        // frequency 10MHz => each QPC tick is exactly 100 ns.
        assert_eq!(
            age_100ns(99_500_000, 100_000_000, 10_000_000),
            Some(Duration::from_millis(50))
        );
        assert_eq!(
            age_100ns(99_000_000, 100_000_000, 10_000_000),
            Some(Duration::from_millis(100))
        );
        assert!(age_100ns(98_999_999, 100_000_000, 10_000_000).is_none());
        assert!(age_100ns(100_000_001, 100_000_000, 10_000_000).is_none());
        assert!(age_100ns(0, 100_000_000, 10_000_000).is_none());
    }
    #[test]
    fn invalid_target_never_creates_a_capture_session() {
        assert!(matches!(Wgc::new(Target(0, 0)), Err(WgcError::Focus)));
    }
    #[test]
    fn exact_default_skill_roi_and_size_failure_report() {
        let client = Rect {
            l: 60,
            t: 40,
            r: 2429,
            b: 1373,
        };
        let dwm = Rect {
            l: 59,
            t: 8,
            r: 2430,
            b: 1374,
        };
        assert_eq!(
            exact_skill_roi(client),
            Some(Rect {
                l: 841,
                t: 901,
                r: 1643,
                b: 996
            })
        );
        let error = geom_size_err(
            "Item.Size",
            [0, 0],
            Geo {
                client,
                dwm,
                dpi: 120,
            },
        )
        .to_string();
        assert!(error.contains("0×0"));
        assert!(error.contains("2369×1333"));
        assert!(error.contains("2371×1366"));
        assert!(error.contains("120"));
    }

    #[test]
    fn official_nullable_abi_success_is_not_error_and_negative_status_is_strict() {
        let nil = std::ptr::null_mut();
        for status in [HRESULT(0), HRESULT(1)] {
            assert!(matches!(unsafe { nullable_frame_abi(status, nil) }, Ok(None)));
        }
        let e_pointer = HRESULT(0x80004003_u32 as i32);
        let e_accessdenied = HRESULT(0x80070005_u32 as i32);
        for status in [e_pointer, e_accessdenied, HRESULT(0x8000000A_u32 as i32)] {
            assert!(matches!(unsafe { nullable_frame_abi(status, nil) },
                Err(WgcError::Api("读取新帧", code)) if code == status));
        }
    }

    #[test]
    fn bounded_empty_wait_then_frame_and_empty_retains_latest() {
        let mut n = 0;
        let mut poll = || { n += 1; Ok(match n {2 => Some(7), _ => None}) };
        assert!(matches!(drain_latest(&mut poll), Err(WgcError::Waiting)));
        assert_eq!(drain_latest(&mut poll).unwrap(), 7);
        assert_eq!(n, 3);
    }

    #[test]
    fn bounded_drain_returns_second_frame_and_never_consumes_extra() {
        let mut n = 0;
        assert_eq!(drain_latest(|| {n += 1; Ok(Some(n))}).unwrap(), 2);
        assert_eq!(n, 2);
    }

    #[test]
    fn true_error_after_frame_is_not_hidden_by_last_frame() {
        let mut n = 0;
        let code = HRESULT(0x80070005_u32 as i32);
        let result = drain_latest(|| {
            n += 1;
            if n == 1 {Ok(Some(7))} else {Err(WgcError::Api("读取新帧", code))}
        });
        assert!(matches!(result, Err(WgcError::Api(_, c)) if c == code));
    }

    #[test]
    fn actual_winrt_empty_pool_has_nullable_frame_without_any_capture_session() {
        // No target/item/session/capture is created; exercise the official
        // real empty frame pool and contrast its non-null Rust projection.
        let _apartment = Apartment::init().expect("WinRT apartment");
        assert!(GraphicsCaptureSession::IsSupported().expect("IsSupported"));
        let mut dev = None;
        unsafe {
            D3D11CreateDevice(
                None::<&IDXGIAdapter>, D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None, D3D11_SDK_VERSION, Some(&mut dev), None, None,
            ).expect("hardware D3D11 device");
        }
        let dev: ID3D11Device = dev.expect("non-null D3D11 device");
        let dxgi: IDXGIDevice = dev.cast().expect("DXGI device");
        let rt: IDirect3DDevice = unsafe {
            CreateDirect3D11DeviceFromDXGIDevice(&dxgi)
                .expect("WinRT D3D device").cast().expect("IDirect3DDevice")
        };
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &rt, DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2, windows::Graphics::SizeInt32 { Width: 64, Height: 64 },
        ).expect("empty frame pool without session");
        assert!(matches!(pool.TryGetNextFrame(), Err(e) if e.code() == HRESULT(0)));
        assert!(matches!(nullable_next(&pool), Ok(None)));
        for _ in 0..10 {
            assert!(matches!(drain_latest(|| nullable_next(&pool)), Err(WgcError::Waiting)));
        }
        pool.Close().expect("close empty frame pool");
    }

    #[test]
    fn geometry_epoch_detects_resize_border_dpi_and_translation_never_guesses() {
        let base=Geo{client:Rect{l:60,t:40,r:2429,b:1373},dwm:Rect{l:59,t:8,r:2430,b:1374},dpi:120};
        stable_geometry(base,base,21).unwrap();
        let moved=Geo{client:Rect{l:61,r:2430,..base.client},dwm:Rect{l:60,r:2431,..base.dwm},..base};
        let variants=[
            moved,
            Geo{client:Rect{r:2300,..base.client},..base},
            Geo{dwm:Rect{t:5,..base.dwm},..base},
            Geo{dpi:144,..base},
        ];
        for changed in variants {
            assert!(matches!(stable_geometry(base,changed,23),
                Err(WgcError::GeometryChanged{phase:23,old,new}) if old==snapshot(base)&&new==snapshot(changed)));
        }
        let roi=exact_skill_roi(base.client).unwrap();
        assert!(exact_roi(base,roi).is_ok());
        assert!(matches!(exact_roi(base,Rect{l:roi.l+1,..roi}),Err(WgcError::GeometryAt(12))));
    }
}
