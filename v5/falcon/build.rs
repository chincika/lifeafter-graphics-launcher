use std::{env,fs,path::PathBuf};
fn u16b(v:&mut Vec<u8>,x:u16){v.extend(x.to_le_bytes())}
fn u32b(v:&mut Vec<u8>,x:u32){v.extend(x.to_le_bytes())}
fn patch16(v:&mut[u8],n:usize,x:u16){v[n..n+2].copy_from_slice(&x.to_le_bytes())}
fn patch32(v:&mut[u8],n:usize,x:u32){v[n..n+4].copy_from_slice(&x.to_le_bytes())}
fn wide(v:&mut Vec<u8>,s:&str){for c in s.encode_utf16().chain(Some(0)){u16b(v,c)}}
fn pad(v:&mut Vec<u8>){while v.len()%4!=0{v.push(0)}}
fn node(key:&str,ty:u16,vl:u16,val:&[u8],children:&[Vec<u8>])->Vec<u8>{
 let mut v=vec![];u16b(&mut v,0);u16b(&mut v,vl);u16b(&mut v,ty);wide(&mut v,key);pad(&mut v);
 v.extend(val);pad(&mut v);for x in children{v.extend(x);pad(&mut v)}let n=v.len() as u16;patch16(&mut v,0,n);v
}
fn strnode(k:&str,s:&str)->Vec<u8>{let mut text=vec![];wide(&mut text,s);node(k,1,(text.len()/2)as u16,&text,&[])}
fn version()->Vec<u8>{
 let strings=node("080404B0",1,0,&[],&[
 strnode("FileDescription","明日之后左键连点工具"),strnode("ProductName","明日之后左键连点"),strnode("FileVersion","1.8.9"),strnode("ProductVersion","1.8.9")]);
 let strings=node("StringFileInfo",1,0,&[],&[strings]);
 let tr=node("Translation",0,4,&[4,8,0xb0,4],&[]);let vars=node("VarFileInfo",1,0,&[],&[tr]);
 let mut val=vec![];for a in [0xfeef04bd,0x00010000,0x00010008,0x90000,0x00010008,0x90000,0x3f,0,0x40004,1,0,0,0]{u32b(&mut val,a)}
 node("VS_VERSION_INFO",0,val.len()as u16,&val,&[strings,vars])
}
// A small deterministic PE COFF resource object. Two resource records,
// AMD64 ADDR32NB relocations; no external assembler/resource compiler needed.
fn object()->Vec<u8>{
 let value=version();let manifest=include_bytes!("app.manifest");
 let mut r=vec![0u8;160];
 fn dir(r:&mut[u8],o:usize,entries:&[(u32,u32)]){
  patch16(r,o+14,entries.len() as u16);
  for(i,(name,data))in entries.iter().enumerate(){patch32(r,o+16+i*8,*name);patch32(r,o+20+i*8,*data)}
 }
 let sub=0x80000000;dir(&mut r,0,&[(16,sub|32),(24,sub|56)]);
 dir(&mut r,32,&[(1,sub|80)]);dir(&mut r,56,&[(1,sub|104)]);
 dir(&mut r,80,&[(0x0804,128)]);dir(&mut r,104,&[(0x0409,144)]);
 let vpos=r.len() as u32;r.extend(&value);pad(&mut r);
 let mpos=r.len() as u32;r.extend(manifest);pad(&mut r);
 patch32(&mut r,128,vpos);patch32(&mut r,132,value.len() as u32);patch32(&mut r,136,1200);
 patch32(&mut r,144,mpos);patch32(&mut r,148,manifest.len() as u32);patch32(&mut r,152,65001);
 let rel=60+r.len() as u32;let sym=rel+20;
 let mut o=vec![];u16b(&mut o,0x8664);u16b(&mut o,1);u32b(&mut o,0);u32b(&mut o,sym);u32b(&mut o,2);u16b(&mut o,0);u16b(&mut o,0);
 o.extend(b".rsrc\0\0\0");u32b(&mut o,0);u32b(&mut o,0);u32b(&mut o,r.len()as u32);u32b(&mut o,60);u32b(&mut o,rel);u32b(&mut o,0);u16b(&mut o,2);u16b(&mut o,0);u32b(&mut o,0x40300040);
 o.extend(&r);
 for at in [128,144]{u32b(&mut o,at);u32b(&mut o,0);u16b(&mut o,3)}
 o.extend(b".rsrc\0\0\0");u32b(&mut o,0);u16b(&mut o,1);u16b(&mut o,0);o.extend([3,1]);
 u32b(&mut o,r.len()as u32);u16b(&mut o,2);u16b(&mut o,0);u32b(&mut o,0);u16b(&mut o,0);o.extend([0,0]);u16b(&mut o,0);
 u32b(&mut o,4);o
}
fn main(){
 println!("cargo:rerun-if-changed=app.manifest");println!("cargo:rerun-if-changed=build.rs");println!("cargo:rerun-if-env-changed=LACLICK_WGC_HELPER_SHA256");
 if env::var("TARGET").unwrap_or_default()!="x86_64-pc-windows-gnu"{panic!("build with x86_64-pc-windows-gnu")}
 let out=PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app-res.o");
 fs::write(&out,object()).unwrap();println!("cargo:rustc-link-arg={}",out.display());
}
