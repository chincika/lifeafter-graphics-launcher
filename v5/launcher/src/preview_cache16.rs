// Include from draw.rs. Immutable import sidecars: slot 0 = foreground, 1 = blur.
// Generation must change when the importer replaces a file at the same path.
mod media_image_cache16 {
    use super::*;
    use std::{cell::RefCell, io::Read, path::{Path, PathBuf}, time::{Instant, Duration}};
    const MAX_SIDE:u32 = 2048;
    const MAX_BYTES:u64 = 16 * 1024 * 1024;
    struct Decoded { image: Image, width: u32, height:u32 }
    struct Entry { path:PathBuf, revision:String, pix:Option<Decoded>, loaded:Instant }
    thread_local! { static PAIR:RefCell<[Option<Entry>;2]> = const { RefCell::new([None,None]) }; }
    // Identify PNG/JPEG dimensions before handing bytes to GDI+ (do not trust a damaged or replaced sidecar).
    fn jpeg_size(b:&[u8])->Option<(u32,u32)>{
        if !b.starts_with(&[0xff,0xd8]){return None}
        let mut i=2;
        while i < b.len(){
            if b[i]!=0xff {return None} while b.get(i)==Some(&0xff){i+=1}
            let m=*b.get(i)?;i+=1;
            if matches!(m,0xd9|0xda|0x00){return None}
            if m==1 || (0xd0..=0xd7).contains(&m){continue}
            let n=u16::from_be_bytes(b.get(i..i+2)?.try_into().ok()?) as usize;
            if n<2{return None}let s=b.get(i..i.checked_add(n)?)?;
            if matches!(m,0xc0..=0xc3|0xc5..=0xc7|0xc9..=0xcb|0xcd..=0xcf){
                if s.len()<8{return None}
                let h=u16::from_be_bytes([s[3],s[4]]) as u32;let w=u16::from_be_bytes([s[5],s[6]]) as u32;
                return ((1..=MAX_SIDE).contains(&w)&&(1..=MAX_SIDE).contains(&h)).then_some((w,h))
            }
            i+=n
        }
        None
    }
    fn image_size(b:&[u8])->Option<(u32,u32)>{
        if b.starts_with(b"\x89PNG\r\n\x1a\n"){
            if b.len()<33 || &b[8..16]!=b"\0\0\0\x0dIHDR"{return None}
            let w=u32::from_be_bytes(b[16..20].try_into().ok()?);let h=u32::from_be_bytes(b[20..24].try_into().ok()?);
            return ((1..=MAX_SIDE).contains(&w)&&(1..=MAX_SIDE).contains(&h)).then_some((w,h))
        }
        jpeg_size(b)
    }

    unsafe fn load(path:&Path)->Option<Decoded>{
        let f=std::fs::File::open(path).ok()?; let n=f.metadata().ok()?.len();
        if n==0 || n>MAX_BYTES{return None}
        let mut b=Vec::with_capacity(n as usize);
        f.take(MAX_BYTES+1).read_to_end(&mut b).ok()?;if b.len() as u64>MAX_BYTES{return None}
        decode(&b)
    }
    unsafe fn decode(b:&[u8])->Option<Decoded>{
        let (w,h)=image_size(b)?;
        let (p,st)=crate::frontend12::decode_image(b)?;
        let encoded=Image(p,Some(st));let(mut iw,mut ih)=(0,0);
        if GdipGetImageWidth(p,&mut iw)!=0||GdipGetImageHeight(p,&mut ih)!=0||(iw,ih)!=(w,h){return None}
        let mut out=null_mut();
        let rv=GdipCreateBitmapFromScan0(w as i32,h as i32,0,0x000e200b,null_mut(),&mut out);
        let image=Image(out.cast(),None);
        if rv!=0||image.0.is_null(){return None}
        let mut g=null_mut();let rv=GdipGetImageGraphicsContext(image.0,&mut g);
        if rv!=0||g.is_null(){if !g.is_null(){GdipDeleteGraphics(g);}return None}
        GdipSetCompositingMode(g,CompositingModeSourceCopy);
        let rv=GdipDrawImageRectRectI(g,encoded.0,0,0,w as i32,h as i32,0,0,w as i32,h as i32,UnitPixel,std::ptr::null(),0,null_mut());
        GdipDeleteGraphics(g);if rv!=0{return None}
        // The original File and temporary encoded stream are now gone. The GpBitmap owns its decoded pixels.
        Some(Decoded{image,width:w,height:h})
    }
    // Do not submit huge or offscreen destination rectangles to GDI+.
    // Fractional source coordinates avoid integer truncation at 4x zoom and on panoramic art.
    fn overlap(dest:Box4, clip:Box4, iw:u32, ih:u32)->Option<[f32;8]>{
        if dest.2<=0 || dest.3<=0 || clip.2<=0 || clip.3<=0 || iw==0 || ih==0{return None}
        let (dx,dy,dw,dh)=(dest.0 as f64,dest.1 as f64,dest.2 as f64,dest.3 as f64);
        let (cx,cy,cw,ch)=(clip.0 as f64,clip.1 as f64,clip.2 as f64,clip.3 as f64);
        let (l,t,r,b)=(dx.max(cx),dy.max(cy),(dx+dw).min(cx+cw),(dy+dh).min(cy+ch));
        if r<=l || b<=t{return None}
        Some([l as f32,t as f32,(r-l)as f32,(b-t)as f32,((l-dx)*iw as f64/dw)as f32,((t-dy)*ih as f64/dh)as f32,((r-l)*iw as f64/dw)as f32,((b-t)*ih as f64/dh)as f32])
    }
    impl Canvas {
        /// Two persistent UI-thread slots. Warm pan/zoom requires no filesystem operations,
        /// image decode, byte copies or GpBitmap allocation. Never use this API for a video.
        pub fn cached_media16(&self,slot:usize,path:&Path,revision:&str,dest:Box4,clip:Box4)->bool{
            if slot>=2 || self.g.is_null(){return false}
            PAIR.with(|table|{
                let Ok(mut tab)=table.try_borrow_mut() else{return false};
                let entry=&mut tab[slot];
                let hit=entry.as_ref().is_some_and(|e|e.path==path&&e.revision==revision&&(e.pix.is_some()||e.loaded.elapsed()<Duration::from_secs(1)));
                if !hit{entry.take(); *entry=Some(Entry{path:path.to_owned(),revision:revision.into(),pix:unsafe{load(path)},loaded:Instant::now()});}
                let Some(img)=entry.as_ref().and_then(|e|e.pix.as_ref()) else{return false};
                let Some([x,y,w,h,sx,sy,sw,sh])=overlap(dest,clip,img.width,img.height) else{return true};
                unsafe {
                    let mut state=0;if GdipSaveGraphics(self.g,&mut state)!=0{return false}
                    let ok=GdipSetClipRectI(self.g,clip.0,clip.1,clip.2,clip.3,CombineModeIntersect)==0
                        &&GdipDrawImageRectRect(self.g,img.image.0,x,y,w,h,sx,sy,sw,sh,UnitPixel,std::ptr::null(),0,null_mut())==0;
                    GdipRestoreGraphics(self.g,state); ok
                }
            })
        }
    }
    pub fn clear(){PAIR.with(|p| {if let Ok(mut e)=p.try_borrow_mut(){*e=[None,None];}});}
    #[cfg(test)]mod tests{
        use super::*;
        #[test]fn transparent_rgba_sidecar_is_preserved(){
            let bytes:&[u8]=&[137,80,78,71,13,10,26,10,0,0,0,13,73,72,68,82,0,0,0,2,0,0,0,1,8,6,0,0,0,244,34,127,138,0,0,0,20,73,68,65,84,120,1,1,9,0,246,255,0,0,0,255,0,255,0,0,128,10,127,2,127,73,249,68,18,0,0,0,0,73,69,78,68,174,66,96,130];
            assert_eq!(image_size(bytes),Some((2,1)));
            let mut malformed=bytes.to_vec();malformed[16]=255;assert_eq!(image_size(&malformed),None);
            unsafe {
                let mut token=0;let cfg=GdiplusStartupInput{GdiplusVersion:1,DebugEventCallback:0,SuppressBackgroundThread:0,SuppressExternalCodecs:1};
                assert_eq!(GdiplusStartup(&mut token,&cfg,null_mut()),0);
                {let img=decode(bytes).expect("valid RGBA PNG must decode");let(mut a,mut b)=(0,0);
                assert_eq!(GdipBitmapGetPixel(img.image.0.cast(),0,0,&mut a),0);
                assert_eq!(GdipBitmapGetPixel(img.image.0.cast(),1,0,&mut b),0);
                assert_eq!(a>>24,0);assert_eq!(b>>24,128);assert!(((b>>16)&255)>=253);assert_eq!(b&0xffff,0);}
                GdiplusShutdown(token);
            }
        }

        #[test]fn clipped_source_coordinates(){assert_eq!(overlap((-200,-40,800,400),(0,0,400,200),1600,800),Some([0.,0.,400.,200.,400.,80.,800.,400.]));assert_eq!(overlap((0,0,1,1),(1,1,4,4),1,1),None);}
        #[test]fn rejects_bad_headers_before_decode(){let mut ok=vec![255,216,255,192,0,8,8,0,60,0,80,3];assert_eq!(jpeg_size(&ok),Some((80,60)));ok[9]=255;assert_eq!(jpeg_size(&ok),None);assert_eq!(jpeg_size(&ok[..5]),None);}
    }
}
pub fn clear_media16(){media_image_cache16::clear();}
