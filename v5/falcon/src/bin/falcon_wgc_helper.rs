#![windows_subsystem="windows"]
#![allow(dead_code,unused_imports)]
#[path="../model.rs"] mod model;
#[path="../target.rs"] mod target;
#[path="../capture_wgc.rs"] mod capture_wgc;
#[path="../detector.rs"] mod detector;
#[path="../wgc_worker.rs"] mod wgc_worker;
#[path="../falcon_auth.rs"] mod falcon_auth;
mod capture{pub struct Frame{pub width:u32,pub height:u32,pub bgra:Vec<u8>,pub captured_at:std::time::Instant}}
fn main(){let args:Vec<String>=std::env::args().skip(1).collect();if args.first().is_some_and(|v|v=="--worker"||v=="--binding-check"){wgc_worker::entry(&args);}}
