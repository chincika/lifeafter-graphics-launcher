//! A one-shot authorization capability bound to the existing nonce/epoch and
//! explicit V5 game selection. No dependency on standalone local settings.
use crate::target::Settings;
pub const MAX_GRANT:usize=2048;
pub fn grant(nonce:&str,epoch:u64,s:&Settings)->Option<String>{
 if !s.wgc||s.path.len()>925||s.path.chars().any(char::is_control){return None}
 let p=if s.path.is_empty(){"-".into()}else{s.path.as_bytes().iter().map(|b|format!("{b:02x}")).collect::<String>()};
 Some(format!("GO|{nonce}|{epoch}|V5|{p}\n"))
}
pub fn decode(nonce:&str,epoch:u64,b:&[u8])->Option<Settings>{
 if b.len()>MAX_GRANT||!b.is_ascii(){return None}
 let s=std::str::from_utf8(b).ok()?.strip_suffix('\n')?;
 let mut a=s.split('|');if a.next()? != "GO"||a.next()?!=nonce||a.next()?!=epoch.to_string()||a.next()? != "V5"{return None}
 let p=a.next()?;if a.next().is_some(){return None}
 let path=if p=="-"{String::new()}else{if p.is_empty()||p.len()>1850||p.len()%2!=0||!p.bytes().all(|b|b.is_ascii_digit()||(b'a'..=b'f').contains(&b)){return None}let v:Option<Vec<u8>>=(0..p.len()).step_by(2).map(|i|u8::from_str_radix(&p[i..i+2],16).ok()).collect();String::from_utf8(v?).ok()?};
 if path.chars().any(char::is_control){return None}
 let c=Settings{wgc:true,path,..Settings::default()};c.validate().ok()?;Some(c)
}
#[cfg(test)]mod tests{use super::*;#[test]fn v5_go_strict_and_no_legacy_config(){let s=Settings{wgc:true,..Settings::default()};let w=grant("nonce",7,&s).unwrap();assert_eq!(w,"GO|nonce|7|V5|-\n");assert_eq!(decode("nonce",7,w.as_bytes()),Some(s));for bad in ["GO|nonce|7\n","GO|nonce|7|V5|\n","GO|nonce|7|V5|-","GO|nonce|7|V5|-\nx","GO|nonce|7|V5|00\n","GO|nonce|7|V5|616263\n"]{assert!(decode("nonce",7,bad.as_bytes()).is_none());}assert!(decode("other",7,w.as_bytes()).is_none());assert!(decode("nonce",8,w.as_bytes()).is_none());assert!(grant("nonce",7,&Settings::default()).is_none());}}
