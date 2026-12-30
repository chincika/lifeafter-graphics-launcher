//! V5 native, foreground-only shortcut recording. Does not install a keyboard hook.
use std::{cell::Cell, ffi::c_void, marker::PhantomData, rc::Rc};
type H = *mut c_void;
pub const EMERGENCY: Chord = Chord { mods: 3, key: 0x7a };
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chord {
    pub mods: u32,
    pub key: u32,
}
impl Default for Chord {
    fn default() -> Self {
        Self { mods: 3, key: 0x77 }
    }
}
impl Chord {
    pub fn new(mods: u32, key: u32) -> Result<Self, String> {
        let c = Self { mods, key };
        if mods & !7 != 0 {
            return Err("不支持 Windows 键或其他修饰键。".into());
        }
        if c == EMERGENCY {
            return Err("Ctrl+Alt+F11 是固定的紧急停止键，不能用于启停。".into());
        }
        if key == 0x7b {
            return Err("F12 由 Windows 保留，请换一个按键。".into());
        }
        if key == 0x73 && mods == 1 {
            return Err("Alt+F4 是关闭窗口的快捷键，请换一个组合。".into());
        }
        if !((0x70..=0x87).contains(&key)
            || ((0x30..=0x39).contains(&key) || (0x41..=0x5a).contains(&key)) && mods & 3 != 0)
        {
            return Err("请使用功能键，或按住 Ctrl / Alt 再按字母或数字。".into());
        }
        Ok(c)
    }
    pub fn label(self) -> String {
        let mut s = String::new();
        if self.mods & 2 != 0 {
            s.push_str("Ctrl+")
        }
        if self.mods & 1 != 0 {
            s.push_str("Alt+")
        }
        if self.mods & 4 != 0 {
            s.push_str("Shift+")
        }
        if (0x70..=0x87).contains(&self.key) {
            s.push_str(&format!("F{}", self.key - 0x6f))
        } else if (0x30..=0x39).contains(&self.key) || (0x41..=0x5a).contains(&self.key) {
            s.push(char::from_u32(self.key).unwrap())
        } else {
            s.push('?')
        }
        s
    }
}
const A: i32 = 0x62a0;
const B: i32 = 0x62a1;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Entry {
    owner: usize,
    id: i32,
    chord: Chord,
}
trait Registrar {
    fn add(&mut self, e: Entry) -> Result<(), String>;
    fn remove(&mut self, e: Entry) -> Result<(), String>;
}
struct System;
impl Registrar for System {
    fn add(&mut self, e: Entry) -> Result<(), String> {
        if unsafe { ffi::RegisterHotKey(e.owner as H, e.id, e.chord.mods | 0x4000, e.chord.key) }
            == 0
        {
            let err = std::io::Error::last_os_error();
            Err(format!(
                "无法注册 {}（系统保留或已被占用）：{}",
                e.chord.label(),
                err
            ))
        } else {
            Ok(())
        }
    }
    fn remove(&mut self, e: Entry) -> Result<(), String> {
        if unsafe { ffi::UnregisterHotKey(e.owner as H, e.id) } == 0 {
            Err(format!(
                "注销旧快捷键失败：{}",
                std::io::Error::last_os_error()
            ))
        } else {
            Ok(())
        }
    }
}
fn replace<R: Registrar>(
    r: &mut R,
    active: &mut Option<Entry>,
    owner: usize,
    c: Chord,
) -> Result<(), String> {
    let c = Chord::new(c.mods, c.key)?;
    if owner == 0 {
        return Err("无法在没有所属窗口时注册快捷键。".into());
    }
    if active.is_some_and(|e| e.owner == owner && e.chord == c) {
        return Ok(());
    }
    let next = Entry {
        owner,
        id: if active.is_some_and(|e| e.id == A) {
            B
        } else {
            A
        },
        chord: c,
    };
    r.add(next)?;
    if let Some(old) = *active {
        if let Err(e) = r.remove(old) {
            return match r.remove(next) {
                Ok(()) => Err(e),
                Err(other) => Err(format!("{}；新绑定清理也失败：{}", e, other)),
            };
        }
    }
    *active = Some(next);
    Ok(())
}
/// Thread-affine; only create, modify and drop on the owning HWND's UI thread.
#[derive(Default)]
pub struct Binding {
    active: Option<Entry>,
    _ui: PhantomData<Rc<()>>,
}
impl Binding {
    pub fn apply(&mut self, h: H, c: Chord) -> Result<(), String> {
        replace(&mut System, &mut self.active, h as usize, c)
    }
    pub fn clear(&mut self) {
        if let Some(e) = self.active.take() {
            let _ = System.remove(e);
        }
    }
    /// Call directly from the owner WM_HOTKEY path; does not trigger while recording.
    pub fn matches(&self, h: H, wp: usize, lp: isize) -> bool {
        let Some(e) = self.active else {
            return false;
        };
        if e.owner != h as usize
            || wp != e.id as usize
            || (lp as u32 & 0xffff) != e.chord.mods
            || ((lp as u32 >> 16) & 0xffff) != e.chord.key
        {
            return false;
        }
        if is_recording() {
            CAPTURE.with(|p| {
                let dlg = p.get();
                if !dlg.is_null()
                    && unsafe { ffi::GetFocus() } == unsafe { ffi::GetDlgItem(dlg, FIELD) }
                {
                    set_candidate(dlg, Ok(e.chord))
                }
            });
            return false;
        }
        let stale = ENDED.with(|s| match s.get() {
            Some(end) => {
                if (unsafe { ffi::GetMessageTime() } as u32).wrapping_sub(end) as i32 <= 0 {
                    true
                } else {
                    s.set(None);
                    false
                }
            }
            None => false,
        });
        !stale
    }
}
impl Drop for Binding {
    fn drop(&mut self) {
        self.clear()
    }
}
mod ffi {
    #![allow(non_snake_case)]
    use super::H;
    use std::ffi::c_void;
    pub type Proc = unsafe extern "system" fn(H, u32, usize, isize) -> isize;
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    pub struct Rect {
        pub l: i32,
        pub t: i32,
        pub r: i32,
        pub b: i32,
    }
    #[repr(C)]
    pub struct Mon {
        pub cb: u32,
        pub monitor: Rect,
        pub work: Rect,
        pub flags: u32,
    }
    #[link(name = "user32")]
    extern "system" {
        pub fn RegisterHotKey(h: H, id: i32, mods: u32, key: u32) -> i32;
        pub fn UnregisterHotKey(h: H, id: i32) -> i32;
        pub fn DialogBoxIndirectParamW(
            inst: H,
            template: *const c_void,
            h: H,
            proc: Option<Proc>,
            arg: isize,
        ) -> isize;
        pub fn EndDialog(h: H, res: isize) -> i32;
        pub fn GetDlgItem(h: H, id: i32) -> H;
        pub fn SetDlgItemTextW(h: H, id: i32, t: *const u16) -> i32;
        pub fn SetWindowLongPtrW(h: H, i: i32, val: isize) -> isize;
        pub fn CallWindowProcW(old: Option<Proc>, h: H, msg: u32, wp: usize, lp: isize) -> isize;
        pub fn GetKeyState(v: i32) -> i16;
        pub fn GetMessageTime() -> i32;
        pub fn GetFocus() -> H;
        pub fn SetFocus(h: H) -> H;
        pub fn EnableWindow(h: H, e: i32) -> i32;
        pub fn GetParent(h: H) -> H;
        pub fn GetWindowRect(h: H, out: *mut Rect) -> i32;
        pub fn SetWindowPos(h: H, after: H, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
        pub fn MonitorFromWindow(h: H, f: u32) -> H;
        pub fn GetMonitorInfoW(m: H, info: *mut Mon) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetModuleHandleW(n: *const u16) -> H;
        pub fn GetTickCount() -> u32;
    }
}
const FIELD: i32 = 303;
const HINT: i32 = 304;
const CURRENT: i32 = 305;
thread_local! {
    static BUSY:Cell<bool>=const{Cell::new(false)};
    static CAPTURE:Cell<H>=const{Cell::new(std::ptr::null_mut())};
    static OLD:Cell<isize>=const{Cell::new(0)};
    static SELECTED:Cell<Option<Chord>>=const{Cell::new(None)};
    static ENDED:Cell<Option<u32>>=const{Cell::new(None)};
}
pub fn is_recording() -> bool {
    BUSY.with(Cell::get)
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn set_text(h: H, id: i32, s: &str) {
    unsafe {
        ffi::SetDlgItemTextW(h, id, wide(s).as_ptr());
    }
}
fn set_candidate(h: H, c: Result<Chord, String>) {
    match c {
        Ok(c) => {
            SELECTED.with(|p| p.set(Some(c)));
            set_text(h, FIELD, &c.label());
            set_text(h, HINT, "按「确认」保存，或重新键入。Esc 取消。");
            unsafe {
                ffi::EnableWindow(ffi::GetDlgItem(h, 1), 1);
            }
        }
        Err(e) => {
            SELECTED.with(|p| p.set(None));
            set_text(h, FIELD, "等待按键输入…");
            set_text(h, HINT, &e);
            unsafe {
                ffi::EnableWindow(ffi::GetDlgItem(h, 1), 0);
            }
        }
    }
}
fn mods() -> u32 {
    fn held(k: i32) -> bool {
        unsafe { ffi::GetKeyState(k) < 0 }
    }
    u32::from(held(0x12))
        | u32::from(held(0x11)) << 1
        | u32::from(held(0x10)) << 2
        | u32::from(held(0x5b) || held(0x5c)) << 3
}
unsafe extern "system" fn field_proc(h: H, msg: u32, wp: usize, lp: isize) -> isize {
    // Let the normal dialog manager handle bare Tab / Enter / Esc.
    if msg == 0x87 && (wp == 0 || !matches!(wp, 9 | 13 | 27)) {
        return 4;
    }
    if msg == 0x100 || msg == 0x104 {
        if !matches!(wp, 9 | 13 | 27) {
            if lp as u32 & (1 << 30) == 0 && !matches!(wp,0x10..=0x12|0x5b|0x5c|0xa0..=0xa5) {
                set_candidate(ffi::GetParent(h), Chord::new(mods(), wp as u32))
            }
            return 0;
        }
    }
    if matches!(msg, 0x102 | 0x106 | 0x105 | 0x101) && !matches!(wp, 9 | 13 | 27) {
        return 0;
    }
    let old = OLD.with(Cell::get);
    if old == 0 {
        return 0;
    }
    ffi::CallWindowProcW(
        Some(std::mem::transmute::<isize, ffi::Proc>(old)),
        h,
        msg,
        wp,
        lp,
    )
}
/// 4-byte aligned classic DLGTEMPLATE buffer. Uses system dialog manager (DPI/font scaling, tab order).
fn template() -> Vec<u32> {
    fn u(b: &mut Vec<u8>, v: u16) {
        b.extend(v.to_le_bytes())
    }
    fn d(b: &mut Vec<u8>, v: u32) {
        b.extend(v.to_le_bytes())
    }
    fn s(b: &mut Vec<u8>, v: &str) {
        for c in wide(v) {
            u(b, c)
        }
    }
    fn item(
        b: &mut Vec<u8>,
        id: u16,
        cl: u16,
        extra: u32,
        x: u16,
        y: u16,
        w: u16,
        h: u16,
        t: &str,
    ) {
        while b.len() % 4 != 0 {
            b.push(0)
        }
        d(b, 0x50000000 | extra);
        d(b, 0);
        for v in [x, y, w, h, id] {
            u(b, v)
        }
        u(b, 0xffff);
        u(b, cl);
        s(b, t);
        u(b, 0)
    }
    let mut b = vec![];
    d(&mut b, 0x80c80000 | 0x80 | 0x40 | 0x800);
    d(&mut b, 0);
    for n in [6, 0, 0, 278, 130, 0, 0] {
        u(&mut b, n)
    }
    s(&mut b, "修改启停快捷键");
    u(&mut b, 10);
    s(&mut b, "Microsoft YaHei UI");
    item(
        &mut b,
        306,
        0x82,
        0,
        14,
        10,
        250,
        13,
        "按下要使用的快捷键组合",
    );
    item(&mut b, CURRENT as u16, 0x82, 0, 14, 26, 250, 13, "");
    item(
        &mut b,
        FIELD as u16,
        0x81,
        0x10000 | 0x800000 | 0x0800 | 0x81,
        14,
        43,
        250,
        20,
        "等待按键输入…",
    );
    item(
        &mut b,
        HINT as u16,
        0x82,
        0,
        14,
        68,
        250,
        32,
        "Esc 取消录入；设定后点击确认。",
    );
    item(&mut b, 1, 0x80, 0x10000 | 1, 149, 101, 54, 19, "确认");
    item(&mut b, 2, 0x80, 0x10000, 210, 101, 54, 19, "取消");
    while b.len() % 4 != 0 {
        b.push(0)
    }
    b.chunks_exact(4)
        .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
        .collect()
}
unsafe extern "system" fn dialog(h: H, m: u32, wp: usize, lp: isize) -> isize {
    match m {
        0x110 => {
            CAPTURE.with(|p| p.set(h));
            let cur = Chord {
                mods: lp as u32 & 65535,
                key: lp as u32 >> 16,
            };
            set_text(
                h,
                CURRENT,
                &format!(
                    "当前：{}    ·    紧急停止：Ctrl+Alt+F11（固定）",
                    cur.label()
                ),
            );
            let f = ffi::GetDlgItem(h, FIELD);
            let p = ffi::SetWindowLongPtrW(f, -4, field_proc as *const () as isize);
            if p == 0 {
                ffi::EndDialog(h, 3);
                return 1;
            }
            OLD.with(|s| s.set(p));
            ffi::EnableWindow(ffi::GetDlgItem(h, 1), 0);
            let owner = ffi::GetParent(h);
            let mut or = ffi::Rect::default();
            let mut dr = ffi::Rect::default();
            let mut mi = ffi::Mon {
                cb: std::mem::size_of::<ffi::Mon>() as u32,
                monitor: Default::default(),
                work: Default::default(),
                flags: 0,
            };
            if ffi::GetWindowRect(owner, &mut or) != 0
                && ffi::GetWindowRect(h, &mut dr) != 0
                && ffi::GetMonitorInfoW(ffi::MonitorFromWindow(owner, 2), &mut mi) != 0
            {
                let (w, ht) = (dr.r - dr.l, dr.b - dr.t);
                let x =
                    (or.l + (or.r - or.l - w) / 2).clamp(mi.work.l, (mi.work.r - w).max(mi.work.l));
                let y = (or.t + (or.b - or.t - ht) / 2)
                    .clamp(mi.work.t, (mi.work.b - ht).max(mi.work.t));
                ffi::SetWindowPos(h, std::ptr::null_mut(), x, y, 0, 0, 0x15);
            }
            ffi::SetFocus(f);
            0
        }
        0x111 => match (wp & 65535) as i32 {
            1 => {
                if SELECTED.with(Cell::get).is_some() {
                    ffi::EndDialog(h, 1);
                }
                1
            }
            2 => {
                ffi::EndDialog(h, 2);
                1
            }
            _ => 0,
        },
        0x10 => {
            ffi::EndDialog(h, 2);
            1
        }
        _ => 0,
    }
}
pub fn record(owner: H, current: Chord) -> Result<Option<Chord>, String> {
    if owner.is_null() {
        return Err("无法打开快捷键录入：所属窗口无效。".into());
    }
    if BUSY.with(|b| b.replace(true)) {
        return Err("已有快捷键录入窗口。".into());
    }
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            CAPTURE.with(|p| p.set(std::ptr::null_mut()));
            OLD.with(|p| p.set(0));
            SELECTED.with(|p| p.set(None));
            ENDED.with(|p| p.set(Some(unsafe { ffi::GetTickCount() })));
            BUSY.with(|p| p.set(false));
        }
    }
    let _g = Guard;
    let buf = template();
    let arg = ((current.key << 16) | current.mods) as isize;
    let r = unsafe {
        ffi::DialogBoxIndirectParamW(
            ffi::GetModuleHandleW(std::ptr::null()),
            buf.as_ptr().cast(),
            owner,
            Some(dialog),
            arg,
        )
    };
    match r {
        1 => Ok(SELECTED.with(Cell::get)),
        2 => Ok(None),
        -1 => Err(format!(
            "快捷键录入窗口创建失败：{}",
            std::io::Error::last_os_error()
        )),
        _ => Err("快捷键录入窗口未能初始化；原设置未变。".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    #[derive(Default)]
    struct Fake {
        keys: BTreeSet<(u32, u32)>,
        fail_remove: Option<i32>,
        calls: usize,
    }
    impl Registrar for Fake {
        fn add(&mut self, e: Entry) -> Result<(), String> {
            self.calls += 1;
            if self.keys.insert((e.chord.mods, e.chord.key)) {
                Ok(())
            } else {
                Err("占用".into())
            }
        }
        fn remove(&mut self, e: Entry) -> Result<(), String> {
            if self.fail_remove == Some(e.id) {
                return Err("模拟注销失败".into());
            }
            self.keys.remove(&(e.chord.mods, e.chord.key));
            Ok(())
        }
    }
    #[test]
    fn candidate_defaults() {
        assert_eq!(Chord::default().label(), "Ctrl+Alt+F8");
        assert_eq!(EMERGENCY.label(), "Ctrl+Alt+F11");
        assert!(Chord::new(3, 0x7a).is_err())
    }
    #[test]
    fn key_policy() {
        for k in 0x70..=0x87 {
            assert_eq!(Chord::new(0, k).is_ok(), k != 0x7b)
        }
        for mods in 0..=15 {
            for k in [0x30, 0x41, 0x5a] {
                assert_eq!(Chord::new(mods, k).is_ok(), mods & 8 == 0 && mods & 3 != 0)
            }
        }
    }
    #[test]
    fn rejected_system_and_invalid() {
        for (m, k) in [
            (1, 0x73),
            (2, 0x7b),
            (8, 0x77),
            (0, 0x11),
            (3, 0x10077),
            (3, 0),
        ] {
            assert!(Chord::new(m, k).is_err())
        }
    }
    #[test]
    fn labels() {
        assert_eq!(Chord::new(6, 0x41).unwrap().label(), "Ctrl+Shift+A");
        assert_eq!(Chord::new(0, 0x87).unwrap().label(), "F24")
    }
    #[test]
    fn validate_before_registration() {
        let mut r = Fake::default();
        let mut a = None;
        assert!(replace(&mut r, &mut a, 1, EMERGENCY).is_err());
        assert!(replace(&mut r, &mut a, 0, Chord::default()).is_err());
        assert_eq!(r.calls, 0)
    }
    #[test]
    fn same_noop_and_switch() {
        let mut r = Fake::default();
        let mut a = None;
        replace(&mut r, &mut a, 7, Chord::default()).unwrap();
        replace(&mut r, &mut a, 7, Chord::default()).unwrap();
        assert_eq!(r.calls, 1);
        replace(&mut r, &mut a, 7, Chord::new(5, 0x51).unwrap()).unwrap();
        assert_eq!(a.unwrap().id, B);
        assert_eq!(r.keys.len(), 1)
    }
    #[test]
    fn collisions_leave_old() {
        let mut r = Fake::default();
        let mut a = None;
        replace(&mut r, &mut a, 1, Chord::default()).unwrap();
        let old = a;
        r.keys.insert((2, 0x51));
        assert!(replace(&mut r, &mut a, 1, Chord::new(2, 0x51).unwrap()).is_err());
        assert_eq!(a, old);
        assert!(r.keys.contains(&(3, 0x77)))
    }
    #[test]
    fn rollback_new_when_release_fails() {
        let mut r = Fake::default();
        let mut a = None;
        replace(&mut r, &mut a, 1, Chord::default()).unwrap();
        r.fail_remove = Some(A);
        assert!(replace(&mut r, &mut a, 1, Chord::new(2, 0x51).unwrap()).is_err());
        assert_eq!(r.keys.len(), 1);
        assert_eq!(a.unwrap().chord, Chord::default())
    }
    #[test]
    fn no_fake_activation_on_wrong_id_owner_key_mod_or_recording() {
        let mut b = Binding::default();
        b.active = Some(Entry {
            owner: 1,
            id: A,
            chord: Chord::default(),
        });
        let (h, w, l) = (1usize as H, A as usize, 0x770003isize);
        assert!(!b.matches(2usize as H, w, l));
        assert!(!b.matches(h, w + 1, l));
        assert!(!b.matches(h, w, 0x770004));
        assert!(!b.matches(h, w, 0x760003));
        assert!(b.matches(h, w, l));
        BUSY.with(|s| s.set(true));
        assert!(!b.matches(h, w, l));
        BUSY.with(|s| s.set(false));
        b.active = None;
    }
    #[test]
    fn aligned_template_and_null_owner() {
        let b = template();
        assert_eq!((b.as_ptr() as usize) % 4, 0);
        assert_eq!(b[2] & 65535, 6);
        assert!(record(std::ptr::null_mut(), Chord::default()).is_err());
        assert!(!is_recording());
    }
}
