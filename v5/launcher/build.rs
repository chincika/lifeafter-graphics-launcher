use std::env;
fn main(){
    println!("cargo:rerun-if-changed=build.rs");
    for key in ["LA5_RELEASE_VERSION","LA5_COMPONENT_ROLE","LA5_SECURITY_BUILD"] {
        println!("cargo:rerun-if-env-changed={key}");
    }
    let v=env::var("LA5_RELEASE_VERSION").unwrap_or_else(|_|"5.0.0-preview".to_owned());
    let role=env::var("LA5_COMPONENT_ROLE").unwrap_or_else(|_|"runtime".to_owned());
    assert!(matches!(role.as_str(),"runtime"|"updater"));
    assert!(v.len()<=48 && !v.is_empty() && v.bytes().all(|c|c.is_ascii_alphanumeric()||b".-+".contains(&c)));
    let b:u32=env::var("LA5_SECURITY_BUILD").unwrap_or_else(|_|"0".into()).parse().expect("security build must be an integer");
    assert!(role!="updater"||b==0);
    println!("cargo:rustc-env=LA5_HF_STAMP=LA5-HF12|org.lifeafter.graphicslauncher|win64-1|{role}|{v}|{b}|END12");
    println!("cargo:rustc-env=LA5_HF_ROLE={role}");
    println!("cargo:rustc-env=LA5_HF_BUILD={b}");
}