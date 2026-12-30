use super::*;
pub type Box4 = (i32, i32, i32, i32);
pub struct Bitmap {
    pub dc: HDC,
    old: HGDIOBJ,
    b: HBITMAP,
    pub w: i32,
    pub h: i32,
}
impl Bitmap {
    pub unsafe fn new(dc: HDC, w: i32, h: i32) -> Self {
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w;
        bi.bmiHeader.biHeight = -h;
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let raw = CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let b = if raw.is_null() {
            CreateCompatibleBitmap(dc, w, h)
        } else {
            raw
        };
        let dc = CreateCompatibleDC(dc);
        let old = SelectObject(dc, b);
        Self { dc, old, b, w, h }
    }
    pub unsafe fn copy(&self, to: HDC) {
        BitBlt(to, 0, 0, self.w, self.h, self.dc, 0, 0, SRCCOPY);
    }
}
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.b);
            DeleteDC(self.dc);
        }
    }
}
pub struct Image(pub *mut GpImage, Option<windows_core::IUnknown>);
// A rich-text notice can repaint many times. Hold its small, already decoded icon for this UI thread.
thread_local!{static NOTICE_ICON:std::cell::RefCell<Option<Image>>=const {std::cell::RefCell::new(None)};}
pub fn release_notice_icon(){NOTICE_ICON.with(|slot|{slot.borrow_mut().take();});}
impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            if !self.0.is_null(){GdipDisposeImage(self.0);}
        }
    }
}
impl Image {
    unsafe fn skin(s:&str)->Option<Self>{
        if !crate::frontend12::png(s){return None}
        let b=crate::hub::online::hotfix_frontend_bytes(s)?;
        let (image,stream)=crate::frontend12::decode_image(&b)?;
        Some(Self(image,Some(stream)))
    }
    pub unsafe fn load(s: &str) -> Self {
        if let Some(image)=Self::skin(s){return image}
        let mut i = null_mut();
        if GdipLoadImageFromFile(wide(&asset(s)).as_ptr(),&mut i)==0&&!i.is_null(){return Self(i,None)}
        if !i.is_null(){GdipDisposeImage(i);}
        // No panic may cross WNDPROC: a damaged install must still be able to
        // display recovery, settings and update messages. Do not invent QR/icon content.
        log(&format!("UI 资源不可读，已使用无内容后备：{s}"));
        let mut blank=null_mut();
        let ok=GdipCreateBitmapFromScan0(1,1,0,0x26200a,null_mut(),&mut blank)==0 && !blank.is_null();
        if ok{GdipBitmapSetPixel(blank,0,0,if s=="installed-background.png"{0xff647a8a}else{0});}
        Self(blank.cast(),None)
    }
    unsafe fn blur(&self) -> Self {
        let mut b = null_mut();
        let mut g = null_mut();
        if self.0.is_null() || GdipCreateBitmapFromScan0(68,44,0,0x26200a,null_mut(),&mut b)!=0 || b.is_null(){return Self(null_mut(),None)}
        if GdipGetImageGraphicsContext(b.cast(),&mut g)!=0||g.is_null(){return Self(b.cast(),None)}
        GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
        GdipDrawImageRectI(g, self.0, -1, -1, 70, 46);
        GdipDeleteGraphics(g);
        Self(b.cast(),None)
    }
}
#[cfg(test)]
#[test]
fn missing_installed_art_returns_drawable_recovery_placeholder(){
    unsafe {
        let mut token=0;let cfg=GdiplusStartupInput{GdiplusVersion:1,DebugEventCallback:0,SuppressBackgroundThread:0,SuppressExternalCodecs:1};
        assert_eq!(GdiplusStartup(&mut token,&cfg,null_mut()),0);
        {let absent=Image::load("absent-12-fixture-for-recovery.png");
        assert!(!absent.0.is_null());let mut width=0; assert_eq!(GdipGetImageWidth(absent.0,&mut width),0);assert_eq!(width,1);assert!(!absent.blur().0.is_null());}
        GdiplusShutdown(token);
    }
}
pub struct Assets(Image, Image, Image);
impl Assets {
    pub unsafe fn new() -> Self {
        let w = Image::skin("cover.png").unwrap_or_else(||Image::load("installed-background.png"));
        let b = w.blur();
        Self(w, b, Image::skin("lifeafter-logo.png").unwrap_or_else(||Image::load("app-icon.png")))
    }
}
struct Label(String, Box4, i32, u32, bool, bool, u8);
pub struct Canvas {
    dc: HDC,
    g: *mut GpGraphics,
    sx: f32,
    sy: f32,
    labels: Vec<Label>,
    clip: Option<(usize, usize, i32)>,
}
include!("preview_cache16.rs");
impl Canvas {
    pub fn editor_scale(&self)->(f64,f64){(self.sx as f64,self.sy as f64)}
    pub unsafe fn new(b: &Bitmap) -> Self {
        Self::sized(b, 1600., 1025.)
    }
    pub unsafe fn sized(b: &Bitmap, w: f32, h: f32) -> Self {
        let mut g = null_mut();
        GdipCreateFromHDC(b.dc, &mut g);
        let (sx, sy) = (b.w as f32 / w, b.h as f32 / h);
        GdipScaleWorldTransform(g, sx, sy, 0);
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetInterpolationMode(g, InterpolationModeBilinear);
        Self {
            dc: b.dc,
            g,
            sx,
            sy,
            labels: vec![],
            clip: None,
        }
    }
    pub fn tools_start(&mut self, offset: i32) {
        unsafe {
            self.clip = Some((self.labels.len(), usize::MAX, offset));
            GdipSetClipRectI(self.g, 299, 168, 840, 736, CombineModeReplace);
            GdipTranslateWorldTransform(self.g, 0., offset as f32, 0);
        }
    }
    pub fn tools_end(&mut self) {
        unsafe {
            if let Some((_, end, off)) = &mut self.clip {
                *end = self.labels.len();
                GdipTranslateWorldTransform(self.g, 0., -*off as f32, 0);
                GdipResetClip(self.g);
            }
        }
    }
    unsafe fn path((x, y, w, h): Box4, r: i32) -> *mut GpPath {
        let mut p = null_mut();
        GdipCreatePath(0, &mut p);
        if r == 0 {
            GdipAddPathRectangleI(p, x, y, w, h);
        } else {
            let d = r * 2;
            for (a, b, t) in [
                (x, y, 180.),
                (x + w - d, y, 270.),
                (x + w - d, y + h - d, 0.),
                (x, y + h - d, 90.),
            ] {
                GdipAddPathArcI(p, a, b, d, d, t, 90.);
            }
            GdipClosePathFigure(p);
        }
        p
    }
    pub fn rect(&self, b: Box4, r: i32, c: u32, line: u32) {
        unsafe {
            let p = Self::path(b, r);
            if c != 0 {
                let mut brush = null_mut();
                GdipCreateSolidFill(c, &mut brush);
                GdipFillPath(self.g, brush.cast(), p);
                GdipDeleteBrush(brush.cast());
            }
            if line != 0 {
                let mut pen = null_mut();
                GdipCreatePen1(line, 1.15, UnitPixel, &mut pen);
                GdipDrawPath(self.g, pen, p);
                GdipDeletePen(pen);
            }
            GdipDeletePath(p);
        }
    }
    pub fn text(&mut self, s: &str, x: i32, y: i32, size: i32, c: u32, bold: bool) {
        self.labels.push(Label(
            s.into(),
            (x, y - size, 1600 - x, size * 2),
            size,
            c,
            bold,
            false,
            0,
        ))
    }
    pub fn span(&mut self, s: &str, x: i32, y: i32, size: i32, c: u32, bold: bool, style: u8) {
        self.labels.push(Label(
            s.into(),
            (x, y - size, 1458 - x, size * 2),
            size,
            c,
            bold,
            false,
            style,
        ))
    }
    pub fn center(&mut self, s: &str, b: Box4, size: i32, c: u32, bold: bool) {
        self.labels.push(Label(s.into(), b, size, c, bold, true, 0))
    }
    pub fn file_image(&self, path: &std::path::Path, b: Box4, zoom: usize, pan: &V) {
        unsafe {
            let mut i = null_mut();
            if GdipLoadImageFromFile(wide(&path.to_string_lossy()).as_ptr(), &mut i) == 0 {
                let (mut w, mut h) = (0, 0);
                GdipGetImageWidth(i, &mut w);
                GdipGetImageHeight(i, &mut h);
                let z = zoom.clamp(100, 400) as u32;
                let (a, d) = (w * 100 / z, h * 100 / z);
                GdipDrawImageRectRectI(
                    self.g,
                    i,
                    b.0,
                    b.1,
                    b.2,
                    b.3,
                    ((w - a) as f64 * pan["panX"].as_f64().unwrap_or(0.5)) as _,
                    ((h - d) as f64 * pan["panY"].as_f64().unwrap_or(0.5)) as _,
                    a as _,
                    d as _,
                    UnitPixel,
                    std::ptr::null(),
                    0,
                    null_mut(),
                );
                GdipDisposeImage(i);
            }
        }
    }
    pub fn video_frame(&self,raw:&[u8],b:Box4){
        self.bgra(raw,640,360,b)
    }
    pub fn bgra(&self,raw:&[u8],w:i32,h:i32,b:Box4){
        if raw.len()!=w as usize*h as usize*4{return}
        unsafe {
            let mut bitmap=null_mut();
            if GdipCreateBitmapFromScan0(w,h,w*4,0x26200a,raw.as_ptr() as *mut u8,&mut bitmap)==0 && !bitmap.is_null(){
                GdipDrawImageRectI(self.g,bitmap.cast(),b.0,b.1,b.2,b.3);
                GdipDisposeImage(bitmap.cast());
            }
        }
    }
    pub fn notice_image(&self,name:&str,x:i32,y:i32)->bool {
        if !crate::frontend12::png(name){return false}
        unsafe {
            let im=match name{
                "cover.png"|"lifeafter-logo.png"=>{
                    let bytes:&[u8]=if name=="cover.png"{include_bytes!("../renderer/cover.png")}else{include_bytes!("../renderer/lifeafter-logo.png")};
                    let Some(img)=Image::skin(name).or_else(||crate::frontend12::decode_image(bytes).map(|(p,s)|Image(p,Some(s)))) else{return false};
                    img
                }
                _=>Image::load(name),
            };
            let (mut w,mut h)=(0,0);
            if im.0.is_null() || GdipGetImageWidth(im.0,&mut w)!=0 || GdipGetImageHeight(im.0,&mut h)!=0 || w<=1 || h<=1{return false}
            let scale=36./w.max(h) as f64;
            let (a,b)=((scale*w as f64).round() as i32,(scale*h as f64).round() as i32);
            GdipDrawImageRectI(self.g,im.0,x+(36-a)/2,y+(36-b)/2,a,b)==0
        }
    }
    pub fn image(&self, asset: &str, b: Box4) {
        unsafe {
            if asset=="app-icon.png" {
                NOTICE_ICON.with(|slot|{let mut slot=slot.borrow_mut();let im=slot.get_or_insert_with(||Image::load(asset));GdipDrawImageRectI(self.g,im.0,b.0,b.1,b.2,b.3);});
                return;
            }
            let im = Image::load(asset);
            if asset == "support-coffee.png" {
                // Match the original 170px viewport into a 390px image at (-110,-56).
                let (mut w, mut h) = (0, 0);
                GdipGetImageWidth(im.0, &mut w);
                GdipGetImageHeight(im.0, &mut h);
                GdipDrawImageRectRectI(
                    self.g,
                    im.0,
                    b.0,
                    b.1,
                    b.2,
                    b.3,
                    (w * 110 / 390) as i32,
                    (h * 56 / 390) as i32,
                    (w * 170 / 390) as i32,
                    (h * 170 / 390) as i32,
                    UnitPixel,
                    std::ptr::null(),
                    0,
                    null_mut(),
                );
            } else {
                GdipDrawImageRectI(self.g, im.0, b.0, b.1, b.2, b.3);
            }
        }
    }
    pub fn stroke(&self, points: &[(i32, i32)], color: u32) {
        unsafe {
            let mut pen = null_mut();
            GdipCreatePen1(0xff000000 | color, 1.95, UnitPixel, &mut pen);
            GdipSetPenLineJoin(pen, LineJoinRound);
            GdipSetPenStartCap(pen, LineCapRound);
            GdipSetPenEndCap(pen, LineCapRound);
            for line in points.windows(2) {
                GdipDrawLineI(self.g, pen, line[0].0, line[0].1, line[1].0, line[1].1);
            }
            GdipDeletePen(pen);
        }
    }
    pub fn icon(&mut self, u: u32, x: i32, y: i32, size: i32, c: u32) {
        self.center(
            &char::from_u32(u).unwrap().to_string(),
            (x - 22, y - 22, 44, 44),
            size,
            c,
            false,
        )
    }
    pub unsafe fn thumbnail(&self, assets: &Assets) {
        GdipDrawImageRectI(self.g, assets.0 .0, 0, 0, 1600, 1025);
    }
    pub unsafe fn wall(&self, dark: bool, assets: &Assets) {
        let Assets(wall, blur, logo) = assets;
        GdipDrawImageRectI(self.g, wall.0, -20, 0, 1640, 1025);
        self.rect(
            (0, 0, 1600, 1025),
            0,
            if dark { 0x99101b2b } else { 0x45e6f1fa },
            0,
        );
        for (b, r, dim, light) in [
            ((0, 0, 1600, 65), 0, 0xda182432, 0x67eef6fd),
            ((0, 65, 245, 915), 0, 0xc7182535, 0x62ebf4fc),
        ] {
            let p = Self::path(b, r);
            GdipSetClipPath(self.g, p, CombineModeReplace);
            GdipDrawImageRectI(self.g, blur.0, -24, -20, 1648, 1065);
            GdipResetClip(self.g);
            GdipDeletePath(p);
            self.rect(
                b,
                r,
                if dark { dim } else { light },
                if r == 0 {
                    0
                } else if dark {
                    0x40ffffff
                } else {
                    0xd0ffffff
                },
            );
        }
        self.rect(
            (0, 980, 1600, 45),
            0,
            if dark { 0xff1d2c3e } else { 0xffdfe8f1 },
            0,
        );
        GdipDrawImageRectI(self.g, logo.0, 30, 17, 30, 30);
    }
    pub unsafe fn glass(&self, dark: bool, assets: &Assets) {
        GdipDrawImageRectI(self.g, assets.1 .0, -24, -20, 1648, 1065);
        self.rect(
            (0, 0, 1600, 1025),
            0,
            if dark { 0xd21d2c3e } else { 0x54e9f4fd },
            0,
        );
    }
    pub unsafe fn place(f: &Bitmap, glass: &Bitmap, tab: usize, dark: bool) -> Self {
        let panels = views::panels(tab);
        let sx = |x: i32| (x * f.w + 800) / 1600;
        let sy = |y: i32| (y * f.h + 512) / 1025;
        for &(x, y, w, h) in &panels {
            let r = CreateRoundRectRgn(sx(x), sy(y), sx(x + w) + 1, sy(y + h) + 1, sx(50), sy(50));
            SelectClipRgn(f.dc, r);
            BitBlt(
                f.dc,
                sx(x),
                sy(y),
                sx(w) + 1,
                sy(h) + 1,
                glass.dc,
                sx(x),
                sy(y),
                SRCCOPY,
            );
            SelectClipRgn(f.dc, null_mut());
            DeleteObject(r);
        }
        let c = Self::new(f);
        for b in panels {
            c.rect(b, 25, 0, if dark { 0x40ffffff } else { 0xd0ffffff });
        }
        c
    }
    pub unsafe fn finish(self) {
        GdipDeleteGraphics(self.g);
        SetBkMode(self.dc, TRANSPARENT as i32);
        let mut fonts = std::collections::HashMap::new();
        for (i, Label(s, (x, mut y, w, h), size, c, bold, center, style)) in
            self.labels.into_iter().enumerate()
        {
            if let Some((start, end, off)) = self.clip {
                if i == start {
                    IntersectClipRect(
                        self.dc,
                        (299. * self.sx) as _,
                        (168. * self.sy) as _,
                        (1139. * self.sx) as _,
                        (904. * self.sy) as _,
                    );
                }
                if i == end {
                    SelectClipRgn(self.dc, null_mut());
                }
                if i >= start && i < end {
                    y += off;
                }
            }
            let icon = s
                .chars()
                .next()
                .is_some_and(|i| ('\u{e000}'..='\u{f900}').contains(&i));
            let font = *fonts.entry((size, bold, icon, style)).or_insert_with(|| {
                CreateFontW(
                    -((size as f32 * self.sy).round() as i32),
                    0,
                    0,
                    0,
                    if bold { 700 } else { 400 },
                    (style & 1) as u32,
                    ((style >> 1) & 1) as u32,
                    0,
                    1,
                    0,
                    0,
                    5,
                    0,
                    wide(if icon {
                        "Segoe MDL2 Assets"
                    } else if style & 4 != 0 {
                        "SimSun"
                    } else if style & 8 != 0 {
                        "Consolas"
                    } else {
                        "Microsoft YaHei UI"
                    })
                    .as_ptr(),
                )
            });
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, (c & 255) << 16 | (c & 0xff00) | ((c >> 16) & 255));
            let mut a = wide(&s);
            let mut rect = RECT {
                left: (x as f32 * self.sx) as _,
                right: ((x + w) as f32 * self.sx) as _,
                top: (y as f32 * self.sy) as _,
                bottom: ((y + h) as f32 * self.sy) as _,
            };
            DrawTextW(
                self.dc,
                a.as_mut_ptr(),
                -1,
                &mut rect,
                DT_VCENTER
                    | DT_SINGLELINE
                    | DT_NOPREFIX
                    | DT_END_ELLIPSIS
                    | if center { DT_CENTER } else { 0 },
            );
            SelectObject(self.dc, old);
        }
        for f in fonts.values() {
            DeleteObject(*f);
        }
    }
}

include!("tool_canvas.rs");
