//! Preview in logical Win32 design coordinates. The output transform is isotropic
//! in *device* pixels, even when the UI stretches its two design axes differently.
//! No decoding, IO or image operations in pointer-move processing. Supply oriented
//! source dimensions (after EXIF autorotation), not a previously cropped JPEG.

#[derive(Clone,Copy,Debug,PartialEq)]
pub struct Rect {pub x:f64,pub y:f64,pub w:f64,pub h:f64}
impl Rect {
    fn new(x:f64,y:f64,w:f64,h:f64)->Self{Self{x,y,w:w.max(0.),h:h.max(0.)}}
    pub fn right(self)->f64{self.x+self.w}
    pub fn bottom(self)->f64{self.y+self.h}
    pub fn box4(self)->(i32,i32,i32,i32){
        let l=self.x.round() as i32;let t=self.y.round() as i32;
        (l,t,(self.right().round() as i32).saturating_sub(l),(self.bottom().round() as i32).saturating_sub(t))
    }
}
#[derive(Clone,Copy,Debug)]
pub struct Layout {
    pub stage:Rect, /// Actual output preview rectangle, including camp's right-hand side.
    pub frame:Rect, /// Front-image composition area within output.
    pub region:Rect, /// Complete input image, before any clipping.
    pub front:Rect, /// Clip the foreground to this box. Avatar alone shows out-of-frame context.
    pub fg_clip:Rect, /// Complete source rectangle for the centered blurred output underlay; clip to frame.
    pub blur:Rect, /// Bands outside the avatar crop. All empty on other media.
    pub mask:[Rect;4],
    room_x:f64, room_y:f64,
}
impl Layout {
    /// dx/dy in design-space units, NOT physical pixels. Add results to existing
    /// normalized pan, then clamp to [0,1]. Positive displacement moves the image right/down.
    pub fn drag_delta(self,dx:f64,dy:f64)->(f64,f64){
        let axis=|d:f64,r:f64|if d.is_finite() && r.abs()>1e-8{d/r}else{0.};
        (axis(dx,self.room_x),axis(dy,self.room_y))
    }
}
// ffmpeg scale force_original_aspect_ratio at integer sw/sh, default modulus 1.
// av_rescale nearest rounding for positive sizes. Preserve the small discrepancy
// of FFmpeg rounding dimensions rather than inventing an independent crop.
fn scaled(iw:f64,ih:f64,w:f64,h:f64,fit:bool)->(f64,f64){
    let pw=(h*iw/ih).round().max(1.);let ph=(w*ih/iw).round().max(1.);
    if fit {(w.min(pw),h.min(ph))}else{(w.max(pw),h.max(ph))}
}
pub fn layout(stage:(i32,i32,i32,i32),sx:f64,sy:f64,kind:&str,mode:&str,src:(u32,u32),zoom:usize,pan:(f64,f64))->Option<Layout>{
    let (l,t,w,h)=stage;
    if w<=0||h<=0||src.0==0||src.1==0||!sx.is_finite()||!sy.is_finite()||sx<=0.||sy<=0.||!pan.0.is_finite()||!pan.1.is_finite(){return None}
    let (ow,oh):(u32,u32)=match kind{"avatar"=>(272,272),"photo"=>(1600,900),"camp"=>(1920,1080),_=>return None};
    let aw=if kind=="camp" && mode!="wide"{1052}else{ow};
    let (ow,oh,aw)=(ow as f64,oh as f64,aw as f64);
    let (iw,ih)=(src.0 as f64,src.1 as f64);
    let fit=mode=="fit";
    let (fw0,fh0)=scaled(iw,ih,aw,oh,fit);
    let z=zoom.clamp(100,400) as f64;
    let (fw,fh)=scaled(iw,ih,(aw*z/100.).floor(),(oh*z/100.).floor(),fit);
    let stage=Rect::new(l as f64,t as f64,w as f64,h as f64);
    // Stable viewport: all source pixels are visible at the default centered pan
    // and 100% (even portraits/panoramas); zoom/pan never auto-refit the stage.
    let (vw,vh)=if kind=="avatar"{(ow.max(fw0),oh.max(fh0))}else{(ow,oh)};
    let k=(stage.w*sx/vw).min(stage.h*sy/vh);
    if !k.is_finite()||k<=0.{return None}
    let (kx,ky)=(k/sx,k/sy);
    let frame=Rect::new(stage.x+(stage.w-ow*kx)/2.,stage.y+(stage.h-oh*ky)/2.,ow*kx,oh*ky);
    let region=Rect::new(frame.x,frame.y,aw*kx,oh*ky);
    let (room_x,room_y)=((aw-fw)*kx,(oh-fh)*ky);
    let front=Rect::new(region.x+room_x*pan.0.clamp(0.,1.),region.y+room_y*pan.1.clamp(0.,1.),fw*kx,fh*ky);
    // Export applies 115% cover, center-crops it, then blurs; keep this
    // conceptual positioning separate from foreground and source context.
    let (bw,bh)=scaled(iw,ih,(ow*115./100.).floor(),(oh*115./100.).floor(),false);
    let blur=Rect::new(frame.x+(ow-bw)*0.5*kx,frame.y+(oh-bh)*0.5*ky,bw*kx,bh*ky);
    let (fg_clip,mask)=if kind=="avatar"{(stage,[
        Rect::new(stage.x,stage.y,stage.w,frame.y-stage.y),
        Rect::new(stage.x,frame.bottom(),stage.w,stage.bottom()-frame.bottom()),
        Rect::new(stage.x,frame.y,frame.x-stage.x,frame.h),
        Rect::new(frame.right(),frame.y,stage.right()-frame.right(),frame.h)
    ])}else{(region,[Rect::new(0.,0.,0.,0.);4])};
    Some(Layout{stage,frame,region,front,fg_clip,blur,mask,room_x,room_y})
}

#[cfg(test)]
mod tests {
    use super::*;
    const S:(i32,i32,i32,i32)=(310,285,874,425);
    fn near(x:f64,y:f64){assert!((x-y).abs()<1e-6,"{x} != {y}")}
    fn within(a:Rect,b:Rect){assert!(a.x>=b.x-1e-6&&a.y>=b.y-1e-6&&a.right()<=b.right()+1e-6&&a.bottom()<=b.bottom()+1e-6)}
    #[test]fn avatar_full_source_default_and_square_on_device(){
        for src in [(4000,1000),(1000,4000),(2048,2048),(10000,37),(37,10000)]{
            for (sx,sy) in [(1.,1.),(1920./1600.,1080./1025.),(1.25,1.25),(0.7,0.8)]{
                let g=layout(S,sx,sy,"avatar","fill",src,100,(0.5,0.5)).unwrap();
                within(g.frame,g.stage);within(g.front,g.stage);within(g.frame,g.front);
                near(g.frame.w*sx,g.frame.h*sy);
                if src.0>src.1{assert!(g.front.w>g.frame.w)}else if src.1>src.0{assert!(g.front.h>g.frame.h)}
                let area=g.mask.iter().map(|r|r.w*r.h).sum::<f64>();
                near(area+g.frame.w*g.frame.h,g.stage.w*g.stage.h);
            }
        }
    }
    #[test]fn one_transform_for_drag_and_zoom_bounds(){
        for (kind,mode,src) in [("avatar","fill",(4000,1000)),("avatar","fill",(1000,4000)),("camp","fit",(900,400)),("camp","fill",(900,400)),("camp","wide",(900,400)),("photo","fill",(800,800))]{
            for z in [100,200,400]{
                let g=layout(S,1.25,1.125,kind,mode,src,z,(0.5,0.5)).unwrap();
                let (dx,dy)=(2.5,1.75);
                let dp=g.drag_delta(dx,dy);
                let b=layout(S,1.25,1.125,kind,mode,src,z,(0.5+dp.0,0.5+dp.1)).unwrap();
                if dp.0==0.{near(b.front.x,g.front.x)}else{near(b.front.x-g.front.x,dx)}
                if dp.1==0.{near(b.front.y,g.front.y)}else{near(b.front.y-g.front.y,dy)}
                let mid=layout(S,1.25,1.125,kind,mode,src,100,(0.5,0.5)).unwrap();
                assert_eq!(g.frame,mid.frame);
                let left=layout(S,1.25,1.125,kind,mode,src,z,(-2.,-2.)).unwrap();
                let right=layout(S,1.25,1.125,kind,mode,src,z,(2.,2.)).unwrap();
                near(left.front.x,g.region.x);near(left.front.y,g.region.y);
                near(right.front.right(),g.region.right());near(right.front.bottom(),g.region.bottom());
            }
        }
    }
    #[test]fn camp_crop_area_and_full_output_are_separate(){
        let g=layout(S,1.,1.,"camp","fit",(3200,1000),100,(0.5,0.5)).unwrap();
        near(g.frame.w/g.frame.h,16./9.);near(g.region.w/g.frame.w,1052./1920.);
        assert_eq!(g.fg_clip,g.region);within(g.front,g.region);
        let w=layout(S,1.,1.,"camp","wide",(3200,1000),100,(0.5,0.5)).unwrap();
        assert_eq!(w.frame,w.region);assert!(g.mask.iter().all(|r|r.w*r.h==0.));
    }
    #[test]fn rejects_invalid_source_and_dimensions(){
        assert!(layout(S,1.,1.,"video","fill",(2,2),100,(0.5,0.5)).is_none());
        assert!(layout(S,0.,1.,"avatar","fill",(2,2),100,(0.5,0.5)).is_none());
        assert!(layout(S,1.,1.,"avatar","fill",(0,44),100,(0.5,0.5)).is_none());
        assert!(layout(S,1.,1.,"avatar","fill",(44,44),100,(f64::NAN,0.5)).is_none());
    }
}
