//! Strict stored-only V5 portable archive protocol. Does not invoke the downloaded program.
//! The trusted worker must authenticate official release metadata, hold and wait for the
//! original parent handle, then call apply. Commit only after real child health handshake.
use serde_json::{Value, json};
use sha2::{Digest,Sha256};
use std::{fs::{self,File,OpenOptions},io::{Read,Write},path::{Path,PathBuf},collections::{BTreeMap,BTreeSet},os::windows::{fs::OpenOptionsExt,ffi::OsStrExt}};
use std::os::windows::fs::MetadataExt; use std::path::{Component,Prefix};
use windows_sys::Win32::Storage::FileSystem::{MoveFileExW,MOVEFILE_REPLACE_EXISTING,MOVEFILE_WRITE_THROUGH};
type R<T>=Result<T,Box<dyn std::error::Error+Send+Sync>>;
const MAX:u64=192*1024*1024;
const FORMAT:&str="native-v5-portable-1";
const MANIFEST:&str="native-v5-portable.json";
pub const MAIN:&str="明日之后画质启动器-v5.exe";
const FILES:[&str;11]=[MAIN,"media-tools/ffmpeg.exe","app-icon.png","app.ico","installed-background.png","support-coffee.png","LICENSE.txt","THIRD-PARTY-NOTICES.txt","THIRD-PARTY-LICENSES.txt","使用说明.txt","只读审阅.cmd"];
#[derive(Clone,Debug)]
struct Record{path:String,size:usize,hash:String}
fn err(s:&str)->Box<dyn std::error::Error+Send+Sync>{s.to_owned().into()}
fn hash(b:&[u8])->String{Sha256::digest(b).iter().map(|x|format!("{x:02x}")).collect()}
fn digest(s:&str)->bool{s.len()==64&&s.bytes().all(|x|x.is_ascii_digit()||matches!(x,b'a'..=b'f'))}
fn valid_version(s:&str)->bool{semver::Version::parse(s).is_ok_and(|v|v.major==5&&v.pre.is_empty()&&v.build.is_empty()&&v.to_string()==s)}
fn take(b:&[u8],i:usize,n:usize)->R<&[u8]>{b.get(i..i.checked_add(n).ok_or("overflow")?).ok_or_else(||err("truncated ZIP"))}
fn u16at(b:&[u8],i:usize)->R<u16>{Ok(u16::from_le_bytes(take(b,i,2)?.try_into()?))}
fn u32at(b:&[u8],i:usize)->R<u32>{Ok(u32::from_le_bytes(take(b,i,4)?.try_into()?))}
fn safe_name(s:&str)->bool{s==MANIFEST||FILES.contains(&s)}
#[derive(Clone,Copy)]
struct Entry<'a>{data:&'a[u8],crc:u32,off:u32,flags:u16}
fn parse_zip(mut b:&[u8])->R<BTreeMap<&str,Entry<'_>>>{
 // ZIP32, stored only, canonical local/central records, no descriptors/extra/comment, no symlinks.
 // This subset is intentional: the publisher can emit it without any third-party ZIP dependency.
 let all=b;let mut local=BTreeMap::new();let mut at=0usize;
 while b.len()>=4 && u32at(b,0)?==0x04034b50 {
  if local.len()>=FILES.len()+1{return Err(err("too many ZIP entries"))}
  take(b,0,30)?;let flags=u16at(b,6)?;let method=u16at(b,8)?;let crc=u32at(b,14)?;
  let size=u32at(b,22)? as usize;let nl=u16at(b,26)? as usize;
  if !matches!(flags,0|0x800)||method!=0||u32at(b,18)? as usize!=size||u16at(b,28)?!=0||nl==0||nl>128{return Err(err("unsupported ZIP local header"))}
  let name=std::str::from_utf8(take(b,30,nl)?)?;
  if !safe_name(name){return Err(err("unexpected filename"))}
  let data=take(b,30+nl,size)?;
  if crc32fast::hash(data)!=crc||local.insert(name,Entry{data,crc,off:at.try_into()?,flags}).is_some(){return Err(err("CRC or duplicate entry"))}
  let n=30+nl+size;at+=n;b=&b[n..];
 }
 let start=at;let mut seen=BTreeSet::new();
 while b.len()>=4&&u32at(b,0)?==0x02014b50{
  take(b,0,46)?;let flags=u16at(b,8)?;let crc=u32at(b,16)?;let size=u32at(b,24)? as usize;let nl=u16at(b,28)? as usize;
  let attrs=u32at(b,38)?;
  if u16at(b,10)?!=0||u32at(b,20)? as usize!=size||u16at(b,30)?!=0||u16at(b,32)?!=0||u16at(b,34)?!=0||attrs&0x10!=0||((attrs>>28)!=0&&(attrs>>28)!=8)||nl==0||nl>128{return Err(err("unsupported ZIP central header"))}
  let name=std::str::from_utf8(take(b,46,nl)?)?;
  let e=local.get(name).ok_or("central entry absent")?;
  if !seen.insert(name)||flags!=e.flags||crc!=e.crc||size!=e.data.len()||u32at(b,42)?!=e.off{return Err(err("central/local mismatch"))}
  at+=46+nl;b=&b[46+nl..];
 }
 if b.len()!=22||u32at(b,0)?!=0x06054b50||u16at(b,4)?!=0||u16at(b,6)?!=0||u16at(b,8)? as usize!=local.len()||u16at(b,10)? as usize!=local.len()||u32at(b,12)? as usize!=at-start||u32at(b,16)? as usize!=start||u16at(b,20)?!=0||seen.len()!=local.len()||all.len()!=at+22||local.len()!=FILES.len()+1{return Err(err("noncanonical ZIP directory"))}
 Ok(local)
}
fn records(m:&Value,version:&str)->R<Vec<Record>>{
 if !valid_version(version)||m.as_object().is_none_or(|o|o.len()!=3)||m["format"]!=FORMAT||m["version"]!=version{return Err(err("portable manifest version/format mismatch"))}
 let mut seen=BTreeSet::new();let a=m["files"].as_array().ok_or("manifest missing files")?;
 if a.len()!=FILES.len(){return Err(err("manifest must enumerate exact allowed files"))}
 let mut out=vec![];
 for r in a {
  let p=r["path"].as_str().ok_or("missing path")?;
  let max=if p==MAIN||p=="media-tools/ffmpeg.exe"{128*1024*1024}else{8*1024*1024};
  let sz=r["size"].as_u64().filter(|n|*n>0&&*n<=max).ok_or("invalid size")? as usize;
  let d=r["sha256"].as_str().filter(|s|digest(s)).ok_or("invalid digest")?;
  if r.as_object().is_none_or(|o|o.len()!=3)||!FILES.contains(&p)||!seen.insert(p){return Err(err("manifest unexpected or duplicate path"))}
  out.push(Record{path:p.into(),size:sz,hash:d.into()});
 }
 out.sort_by_key(|x|FILES.iter().position(|p|*p==x.path).unwrap());Ok(out)
}
fn validate_package<'a>(b:&'a[u8],expected:&str,version:&str)->R<(Vec<Record>,BTreeMap<&'a str,Entry<'a>>)>{
 if !digest(expected)||b.len() as u64>MAX||hash(b)!=expected{return Err(err("outer official SHA256 mismatch"))}
 let z=parse_zip(b)?;let m=z[MANIFEST].data;
 if m.len()>65536{return Err(err("manifest too large"))}
 let list=records(&serde_json::from_slice(m)?,version)?;
 for r in &list{
  let e=z.get(r.path.as_str()).ok_or("missing data file")?;
  if e.data.len()!=r.size||hash(e.data)!=r.hash||matches!(r.path.as_str(),MAIN|"media-tools/ffmpeg.exe")&&!e.data.starts_with(b"MZ"){return Err(err("package file digest/type mismatch"))}
 }
 Ok((list,z))
}
fn safe_existing(p:&Path,dir:bool)->R<()>{
 // Verify every ancestor including root; reject symlinks/junctions, network roots, ADS.
 if !p.is_absolute()||!matches!(p.components().next(),Some(Component::Prefix(x)) if matches!(x.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))||p.components().any(|x|matches!(x,Component::ParentDir|Component::CurDir)||matches!(x,Component::Normal(s) if s.to_string_lossy().contains(':'))){return Err(err("unsafe absolute path"))}
 for (i,x) in p.ancestors().enumerate(){
  let m=fs::symlink_metadata(x)?;
  if m.file_attributes()&0x400!=0||m.file_type().is_symlink()||if i==0&&!dir{!m.is_file()}else{!m.is_dir()}{return Err(err("reparse or nonregular path"))}
 }
 Ok(())
}
fn lock_dirs(p:&Path)->R<Vec<File>>{
 safe_existing(p,true)?;
 let mut v=vec![];
 for a in p.ancestors().collect::<Vec<_>>().into_iter().rev(){
  let f=OpenOptions::new().read(true).access_mode(0).share_mode(1).custom_flags(0x02200000).open(a)?;
  let m=f.metadata()?;if !m.is_dir()||m.file_attributes()&0x400!=0{return Err(err("unsafe directory handle"))}
  v.push(f);
 }
 Ok(v)
}fn locked_read(p:&Path,limit:u64)->R<Vec<u8>> {
 safe_existing(p,false)?;
 let f=OpenOptions::new().read(true).share_mode(1).custom_flags(0x00200000).open(p)?;
 let m=f.metadata()?;if m.file_attributes()&0x400!=0||!m.is_file()||m.len()>limit{return Err(err("unsafe/oversized input"))}
 let mut b=vec![];f.take(limit+1).read_to_end(&mut b)?;
 if b.len() as u64!=m.len(){return Err(err("file size changed"))}Ok(b)
}
fn create(p:&Path,b:&[u8])->R<()> {
 safe_existing(p.parent().ok_or("no parent")?,true)?;
 let mut f=OpenOptions::new().create_new(true).write(true).share_mode(0).open(p)?;f.write_all(b)?;f.sync_all()?;Ok(())
}
fn replace(src:&Path,dst:&Path)->R<()>{
 safe_existing(src,false)?;
 safe_existing(dst.parent().ok_or("no parent")?,true)?;
 if dst.exists(){safe_existing(dst,false)?}
 let w=|p:&Path|p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
 if unsafe{MoveFileExW(w(src).as_ptr(),w(dst).as_ptr(),MOVEFILE_REPLACE_EXISTING|MOVEFILE_WRITE_THROUGH)}==0{return Err(std::io::Error::last_os_error().into())}Ok(())
}
#[derive(Debug)]
pub struct Prepared {root:PathBuf,stage:PathBuf,list:Vec<Record>,old:Vec<Option<String>>,version:String,_locks:Vec<File>}
impl Prepared{
 pub fn stage_dir(&self)->&Path{&self.stage}
 pub fn executable(&self)->PathBuf{self.root.join(MAIN)} pub fn executable_digest(&self)->&str{&self.list[0].hash} pub fn old_executable_digest(&self)->Option<&str>{self.old.first().and_then(|x|x.as_deref())}
 // Preflight only; downloaded archive never writes the live root. A generated UUID staging
 // folder is retained for recovery. Caller must own update mutex and authenticate official digest.
 pub fn prepare(root:&Path,zip:&Path,sha:&str,version:&str)->R<Self>{
  let mut locks=lock_dirs(root)?;safe_existing(&root.join(MAIN),false)?;
  let b=locked_read(zip,MAX)?;let (list,z)=validate_package(&b,sha,version)?;
  let stage=root.join(format!(".native-v5-portable-update-{}",uuid::Uuid::new_v4()));fs::create_dir(&stage)?;
  locks.extend(lock_dirs(&stage)?); let p=Self{root:root.to_owned(),stage,list,old:vec![],version:version.into(),_locks:locks};
  for (i,r) in p.list.iter().enumerate(){create(&p.stage.join(format!("new-{i}")),z[r.path.as_str()].data)?;}
  Ok(p)
 }
 fn preflight_live(&mut self)->R<()>{
  safe_existing(&self.root,true)?;
  let media=self.root.join("media-tools");if !media.exists(){fs::create_dir(&media)?}self._locks.extend(lock_dirs(&media)?);
  self.old.clear();
  for (i,r) in self.list.iter().enumerate(){
   let new=self.stage.join(format!("new-{i}"));
   if hash(&locked_read(&new,MAX)?)!=r.hash{return Err(err("staged file changed"))}
   let target=self.root.join(&r.path);
   let old=match fs::symlink_metadata(&target){Ok(_)=>{let b=locked_read(&target,MAX)?;let d=hash(&b);create(&self.stage.join(format!("old-{i}")),&b)?;Some(d)},Err(e) if e.kind()==std::io::ErrorKind::NotFound=>None,Err(e)=>return Err(e.into())};
   self.old.push(old);
  }
  // Durable journal written before the first replacement: exact old digests and new manifest.
  let journal=json!({"format":FORMAT,"version":self.version,"files":self.list.iter().map(|r|json!({"path":r.path,"size":r.size,"sha256":r.hash})).collect::<Vec<_>>(),"old":self.old});
  create(&self.stage.join("journal.json"),&serde_json::to_vec(&journal)?)?;
  Ok(())
 }
 // Called only after original process and known child handles have exited.
 pub fn apply(&mut self)->R<()>{
  self.preflight_live()?;
  for (i,r) in self.list.iter().enumerate(){
   let target=self.root.join(&r.path);let candidate=self.stage.join(format!("new-{i}"));
   let result=(||->R<()>{
    let actual=if target.exists(){Some(hash(&locked_read(&target,MAX)?))}else{None};
    if actual!=self.old[i]||hash(&locked_read(&candidate,MAX)?)!=r.hash{return Err(err("pre-commit file changed"))}
    replace(&candidate,&target)?;
    if hash(&locked_read(&target,MAX)?)!=r.hash{return Err(err("post-commit file mismatch"))}
    Ok(())
   })();
   if let Err(e)=result{return match self.rollback(){Ok(())=>Err(e),Err(rb)=>Err(format!("apply failed: {e}; rollback failed: {rb}; backup retained").into())}}
  }
  Ok(())
 }
 // Retains backups and does not delete unknown files. Caller must wait for any failed
 // restarted process before rollback. Recovery is digest-conditional, never blind overwrite.
 pub fn rollback(&self)->R<()>{
  if self.old.len()!=self.list.len()||self.stage.join("committed").exists(){return Err(err("no complete uncommitted backup journal"))}
  let mut errors=Vec::new();
  for (i,r) in self.list.iter().enumerate().rev(){
   let result=(||->R<()>{
    let target=self.root.join(&r.path);
    let actual=match fs::symlink_metadata(&target){Ok(_)=>Some(hash(&locked_read(&target,MAX)?)),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>None,Err(e)=>return Err(e.into())};
    if actual==self.old[i]{return Ok(())}
    if actual.as_deref()!=Some(&r.hash){return Err(err("refuse rollback over changed or missing target"))}
    match &self.old[i]{
     Some(d)=>{let old=self.stage.join(format!("old-{i}"));let bytes=locked_read(&old,MAX)?;if hash(&bytes)!=*d{return Err(err("backup corrupted"))}
       let tmp=self.stage.join(format!("restore-{i}-{}",uuid::Uuid::new_v4()));create(&tmp,&bytes)?;replace(&tmp,&target)?;if hash(&locked_read(&target,MAX)?)!=*d{return Err(err("rollback digest mismatch"))}},
     None=>{safe_existing(&target,false)?;fs::remove_file(&target)?}
    }
    Ok(())
   })();
   if let Err(e)=result{errors.push(format!("{}: {e}",r.path))}
  }
  if !errors.is_empty(){return Err(format!("rollback incomplete; retained journal: {}",errors.join("; ")).into())}
  if !self.stage.join("rolled-back").exists(){create(&self.stage.join("rolled-back"),b"ok")?}
  Ok(())
 }
 // The trusted worker must only call after target version and true new-process handshake.
 pub fn commit(&self)->R<()>{ if self.old.len()!=self.list.len()||self.stage.join("rolled-back").exists(){return Err(err("not an applied update"))}
  for r in &self.list{if hash(&locked_read(&self.root.join(&r.path),MAX)?)!=r.hash{return Err(err("commit target mismatch"))}}
  create(&self.stage.join("committed"),b"ok")
 }
 // Recovery only for a concrete previously-created private stage. Caller must validate job
 // association and obtain the same update lock. Never automatically scan arbitrary directories.
 pub fn recover(root:&Path,stage:&Path)->R<Self>{
  let mut locks=lock_dirs(root)?;locks.extend(lock_dirs(stage)?); if root.join("media-tools").exists(){locks.extend(lock_dirs(&root.join("media-tools"))?);}
  let n=stage.file_name().and_then(|s|s.to_str()).ok_or("bad stage")?;
  if stage.parent()!=Some(root)||n.strip_prefix(".native-v5-portable-update-").and_then(|s|uuid::Uuid::parse_str(s).ok()).is_none(){return Err(err("stage not associated with root"))}
  if stage.join("committed").exists()||stage.join("rolled-back").exists(){return Err(err("stage already resolved"))}
  let j:Value=serde_json::from_slice(&locked_read(&stage.join("journal.json"),65536)?)?;
  let version=j["version"].as_str().ok_or("bad journal version")?.to_owned();
  let m=json!({"format":j["format"],"version":version,"files":j["files"]});
  let list=records(&m,&version)?;
  let a=j["old"].as_array().ok_or("bad old digests")?;
  if a.len()!=list.len(){return Err(err("incomplete old digests"))}
  let old=a.iter().map(|v|if v.is_null(){Ok(None)}else{v.as_str().filter(|s|digest(s)).map(|s|Some(s.to_owned())).ok_or_else(||err("bad journal digest"))}).collect::<R<Vec<_>>>()?;
  Ok(Self{root:root.into(),stage:stage.into(),list,old,version,_locks:locks})
 }
}

/// Accept only a stable, newer v5 release asset from the official GitHub API.
/// A mirror can serve bytes but must never choose the trust anchor.
pub fn asset_for(version:&semver::Version,release:&Value,current:&semver::Version)->Option<Value>{
 if !valid_version(&version.to_string())||version<=current||release["draft"]!=false||release["prerelease"]!=false||release["tag_name"]!=format!("v{version}"){return None}
 let name=format!("LifeAfterLauncher-Portable-{version}.zip");let mut entries=release["assets"].as_array()?.iter().filter(|a|a["name"]==name);
 let a=entries.next()?;if entries.next().is_some()||a["browser_download_url"]!=format!("https://github.com/chincika/lifeafter-graphics-launcher/releases/download/v{version}/{name}"){return None}
 let size=a["size"].as_u64().filter(|n|(1024..=MAX).contains(n))?;
 let d=a["digest"].as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
 if !digest(&d){return None}
 Some(json!({"name":name,"kind":"portable","size":size,"digest":d,"version":version.to_string()}))
}
#[cfg(test)]
mod tests{
 use super::*;
 const VER:&str="5.0.1";
 fn put16(b:&mut Vec<u8>,v:u16){b.extend(v.to_le_bytes())}
 fn put32(b:&mut Vec<u8>,v:u32){b.extend(v.to_le_bytes())}
 pub(super) fn sample()->BTreeMap<String,Vec<u8>>{
  FILES.iter().map(|p|(p.to_string(),if p.ends_with(".exe"){b"MZ synthetic fixture, never executed".to_vec()}else{format!("contents {p}").into_bytes()})).collect()
 }
 pub(super) fn pack(files:&BTreeMap<String,Vec<u8>>)->Vec<u8>{
  let mut b=vec![];let mut c=vec![];
  for (p,data) in files{
   let off=b.len() as u32;let crc=crc32fast::hash(data);let n=p.len() as u16;let sz=data.len() as u32;
   put32(&mut b,0x04034b50);for x in [20,0x800,0,0,0]{put16(&mut b,x)}
   for x in [crc,sz,sz]{put32(&mut b,x)};put16(&mut b,n);put16(&mut b,0);b.extend(p.as_bytes());b.extend(data);
   put32(&mut c,0x02014b50);for x in [20,20,0x800,0,0,0]{put16(&mut c,x)}
   for x in [crc,sz,sz]{put32(&mut c,x)};for x in [n,0,0,0,0]{put16(&mut c,x)};put32(&mut c,0);put32(&mut c,off);c.extend(p.as_bytes());
  }
  let start=b.len() as u32;let len=c.len() as u32;let count=files.len() as u16;b.extend(c);
  put32(&mut b,0x06054b50);for x in [0,0,count,count]{put16(&mut b,x)};put32(&mut b,len);put32(&mut b,start);put16(&mut b,0);b
 }
 fn entries()->BTreeMap<String,Vec<u8>>{
  let mut f=sample();let m=json!({"format":FORMAT,"version":VER,"files":f.iter().map(|(p,b)|json!({"path":p,"size":b.len(),"sha256":hash(b)})).collect::<Vec<_>>()});
  f.insert(MANIFEST.into(),serde_json::to_vec(&m).unwrap());f
 }
 fn fixture()->(PathBuf,PathBuf,String){
  let root=std::env::temp_dir().join(format!("portable09-test-{}",uuid::Uuid::new_v4()));
  fs::create_dir(&root).unwrap();fs::create_dir(root.join("media-tools")).unwrap();fs::create_dir(root.join("data")).unwrap();
  fs::write(root.join(MAIN),b"MZ old main").unwrap();fs::write(root.join("app-icon.png"),b"old img").unwrap();fs::write(root.join("data/prefs.json"),b"USER DATA").unwrap();fs::write(root.join("unknown.txt"),b"KEEP ME").unwrap();
  let b=pack(&entries());let zip=root.join("test.zip");fs::write(&zip,&b).unwrap();(root,zip,hash(&b))
 }
 #[test] fn validates_exact_zip(){let b=pack(&entries());assert!(validate_package(&b,&hash(&b),VER).is_ok());assert!(validate_package(&b,&"0".repeat(64),VER).is_err());assert!(validate_package(&b,&hash(&b),"5.0.2").is_err());}
 #[test] fn rejects_path_and_mutation(){let mut e=entries();e.insert("../data/prefs.json".into(),vec![1]);let b=pack(&e);assert!(validate_package(&b,&hash(&b),VER).is_err());let mut e=entries();e.get_mut(MAIN).unwrap()[2]=0;let b=pack(&e);assert!(validate_package(&b,&hash(&b),VER).is_err());}
 #[test] fn rejects_central_mismatch_and_extra(){let mut b=pack(&entries());let at=b.len()-22;b[at+8]=0;assert!(validate_package(&b,&hash(&b),VER).is_err());let mut b=pack(&entries());b.push(0);assert!(validate_package(&b,&hash(&b),VER).is_err());}
 #[test] fn transaction_and_recovery(){let (root,zip,d)=fixture();let mut p=Prepared::prepare(&root,&zip,&d,VER).unwrap();assert_eq!(fs::read(root.join(MAIN)).unwrap(),b"MZ old main");p.apply().unwrap();assert_eq!(fs::read(root.join(MAIN)).unwrap(),sample()[MAIN]);assert_eq!(fs::read(root.join("data/prefs.json")).unwrap(),b"USER DATA");let recover=Prepared::recover(&root,p.stage_dir()).unwrap();recover.rollback().unwrap();assert_eq!(fs::read(root.join(MAIN)).unwrap(),b"MZ old main");assert_eq!(fs::read(root.join("app-icon.png")).unwrap(),b"old img");assert!(!root.join("support-coffee.png").exists());assert_eq!(fs::read(root.join("unknown.txt")).unwrap(),b"KEEP ME");assert!(Prepared::recover(&root,p.stage_dir()).is_err());}
 #[test] fn commit_keeps_data_and_backup(){let (root,zip,d)=fixture();let mut p=Prepared::prepare(&root,&zip,&d,VER).unwrap();p.apply().unwrap();p.commit().unwrap();assert_eq!(fs::read(root.join("data/prefs.json")).unwrap(),b"USER DATA");assert!(p.stage_dir().join("old-0").is_file());assert!(Prepared::recover(&root,p.stage_dir()).is_err());}
 #[test] fn corrupt_stage_no_replacement(){let(root,zip,d)=fixture();let mut p=Prepared::prepare(&root,&zip,&d,VER).unwrap();fs::write(p.stage_dir().join("new-1"),b"bad").unwrap();assert!(p.apply().is_err());assert_eq!(fs::read(root.join(MAIN)).unwrap(),b"MZ old main");}
 #[test] fn rollback_on_real_sharing_violation(){
  let (root,zip,d)=fixture();let ff=root.join("media-tools/ffmpeg.exe");fs::write(&ff,b"MZ old ffmpeg").unwrap();
  let _locked=OpenOptions::new().read(true).share_mode(1).open(&ff).unwrap();
  let mut p=Prepared::prepare(&root,&zip,&d,VER).unwrap();
  assert!(p.apply().is_err());assert_eq!(fs::read(root.join(MAIN)).unwrap(),b"MZ old main");assert_eq!(fs::read(ff).unwrap(),b"MZ old ffmpeg");
  assert!(p.stage_dir().join("rolled-back").exists());assert_eq!(fs::read(root.join("data/prefs.json")).unwrap(),b"USER DATA");
 }
 #[test] fn recovered_partial_transaction(){
  let(root,zip,d)=fixture();let mut p=Prepared::prepare(&root,&zip,&d,VER).unwrap();p.preflight_live().unwrap();
  replace(&p.stage.join("new-0"),&root.join(MAIN)).unwrap();assert_eq!(fs::read(root.join(MAIN)).unwrap(),sample()[MAIN]);
  let r=Prepared::recover(&root,p.stage_dir()).unwrap();r.rollback().unwrap();assert_eq!(fs::read(root.join(MAIN)).unwrap(),b"MZ old main");
 }
 #[test] fn protects_directory_identity(){
  let(root,zip,d)=fixture();let _p=Prepared::prepare(&root,&zip,&d,VER).unwrap();
  assert!(fs::rename(&root,root.with_extension("renamed")).is_err());
  assert_eq!(fs::read(root.join("data/prefs.json")).unwrap(),b"USER DATA");
 }
 #[test] fn serial_asset(){let v=semver::Version::parse(VER).unwrap();let current=semver::Version::parse("5.0.0-preview").unwrap();let n=format!("LifeAfterLauncher-Portable-{VER}.zip");let mut r=json!({"draft":false,"prerelease":false,"tag_name":format!("v{VER}"),"assets":[{"name":n,"size":2048,"digest":format!("sha256:{}","a".repeat(64)),"browser_download_url":format!("https://github.com/chincika/lifeafter-graphics-launcher/releases/download/v{VER}/{n}")}]});assert_eq!(asset_for(&v,&r,&current).unwrap()["kind"],"portable");r["assets"][0]["name"]=json!("LifeAfterLauncher-Setup-5.0.1.exe");assert!(asset_for(&v,&r,&current).is_none());}
}


#[cfg(test)]
pub(super) fn fixture_package(exe:&[u8])->Vec<u8>{
 let mut f=tests::sample();f.insert(MAIN.into(),exe.to_vec());
 let m=json!({"format":FORMAT,"version":"5.0.1","files":f.iter().map(|(p,b)|json!({"path":p,"size":b.len(),"sha256":hash(b)})).collect::<Vec<_>>()});
 f.insert(MANIFEST.into(),serde_json::to_vec(&m).unwrap());tests::pack(&f)
}

