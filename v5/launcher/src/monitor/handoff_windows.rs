use super::{handoff::{Held,Id,Role},ticks};
use std::{ffi::OsString,os::windows::{ffi::OsStringExt,io::{AsRawHandle,FromRawHandle,OwnedHandle}},path::{Path,PathBuf}};
use windows_sys::Win32::{Foundation::{HANDLE,FILETIME,WAIT_OBJECT_0,WAIT_TIMEOUT},System::{Threading::{GetProcessTimes,OpenProcess,QueryFullProcessImageNameW,PROCESS_QUERY_LIMITED_INFORMATION,WaitForSingleObject},SystemInformation::GetSystemTimePreciseAsFileTime}};

pub(super) fn stamp()->u64{let mut t=FILETIME::default();unsafe{GetSystemTimePreciseAsFileTime(&mut t)};ticks(t)}
pub(super) fn birth(raw:u64)->u64{(raw/10000).saturating_sub(11644473600000)}
fn times(h:HANDLE)->Option<(u64,u64)>{unsafe{
    let(mut a,mut b,mut c,mut d)=(FILETIME::default(),FILETIME::default(),FILETIME::default(),FILETIME::default());
    (GetProcessTimes(h,&mut a,&mut b,&mut c,&mut d)!=0).then(|| (ticks(a),ticks(b)))
}}
pub(super) fn image(h:HANDLE)->Option<PathBuf>{unsafe{
    let mut buf=vec![0u16;32768];let mut n=buf.len() as u32;
    if QueryFullProcessImageNameW(h,0,buf.as_mut_ptr(),&mut n)==0{return None;}
    let p=PathBuf::from(OsString::from_wide(&buf[..n as usize]));
    if !p.is_absolute(){return None;}std::fs::canonicalize(p).ok()
}}
pub(super) fn exact(a:&Path,b:&Path)->bool{a.as_os_str().eq_ignore_ascii_case(b.as_os_str())}
pub(super) fn role(root:&Path,path:&Path)->Role{
    for (tail,r) in [("mingrizhihou.exe",Role::Entry),("mrzh_launcher.exe",Role::Broker),
        ("Documents/bin/x64-3/lifeafter.exe",Role::Binary),("lifeafter.exe",Role::Legacy)]{
        if exact(&root.join(Path::new(tail).components().collect::<PathBuf>()),path){return r;}
    }
    Role::Unknown
}
pub(super) struct Pin{handle:OwnedHandle,id:Id}
impl Pin{
    pub(super) fn from_owned(handle:OwnedHandle,pid:u32,expected:&Path)->Option<Self>{
        let h=handle.as_raw_handle() as HANDLE;
        let raw=times(h)?.0;
        if raw==0||!exact(&image(h)?,expected){return None;}
        Some(Self{handle,id:Id{pid,raw}})
    }
    pub(super) fn reopen(id:Id,expected:&Path)->Option<Self>{unsafe{
        // SYNCHRONIZE is limited to waiting on this already identified process.
        let h=OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION|0x0010_0000,0,id.pid);
        if h.is_null(){return None;}
        let s=Self::from_owned(OwnedHandle::from_raw_handle(h as _),id.pid,expected)?;
        (s.id==id).then_some(s)
    }}
}
impl Held for Pin {
    fn id(&self)->Id{self.id}
    fn alive_at(&self,child:u64)->bool{unsafe{
        if child<self.id.raw{return false;}
        let h=self.handle.as_raw_handle() as HANDLE;
        match WaitForSingleObject(h,0){
            WAIT_TIMEOUT=>true,
            WAIT_OBJECT_0=>times(h).is_some_and(|(a,b)|a==self.id.raw&&b>=child&&b>=a),
            _=>false,
        }
    }}
}
pub(crate) fn verify_target(h:HANDLE,raw:u64,expected:&Path)->bool{
    times(h).is_some_and(|(b,_)|b==raw)&&image(h).is_some_and(|p|exact(&p,expected))
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn held_current_process_verifies_identity_on_same_windows_handle(){
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        let h=unsafe{GetCurrentProcess()};let pid=std::process::id();let path=image(h).unwrap();
        let raw=times(h).unwrap().0;let id=Id{pid,raw};
        let p=Pin::reopen(id,&path).unwrap();assert!(p.alive_at(raw));assert!(!p.alive_at(raw-1));
        assert!(verify_target(h,raw,&path));assert!(!verify_target(h,raw+1,&path));assert!(!verify_target(h,raw,&path.with_extension("other")));
        assert!(Pin::reopen(Id{pid,raw:raw+1},&path).is_none());
    }
    #[test]fn role_uses_exact_installed_location_and_no_string_prefix(){
        let base=Path::new(r"C:\Fever\mrzh");
        assert_eq!(role(base,Path::new(r"C:\Fever\mrzh\mrzh_launcher.exe")),Role::Broker);
        assert_eq!(role(base,Path::new(r"C:\Fever\mrzh\Documents\bin\x64-3\lifeafter.exe")),Role::Binary);
        for bad in [r"C:\Fever\mrzh-copy\Documents\bin\x64-3\lifeafter.exe",r"D:\Fever\mrzh\Documents\bin\x64-3\lifeafter.exe",r"C:\Fever\mrzh\unknown\lifeafter.exe",""]{
          assert_eq!(role(base,Path::new(bad)),Role::Unknown);
        }
    }
}
