//! Development benchmark (not shipped): phases of first-use blocker compilation and a serialize/deserialize round trip.
//! usage: blocker_bench <rules.txt> <mode: build|cache-write <file>|cache-read <file>>
use adblock::{Engine, lists::{FilterSet, ParseOptions}, request::Request};
use std::time::Instant;
#[repr(C)] struct Pmc { cb:u32, pf:u32, peak_ws:usize, ws:usize, a:usize, b:usize, c:usize, d:usize, pagefile:usize, peak_pagefile:usize }
#[link(name="psapi")] unsafe extern "system" { fn K32GetProcessMemoryInfo(h:*mut u8, p:*mut Pmc, cb:u32)->i32; }
#[link(name="kernel32")] unsafe extern "system" { fn GetCurrentProcess()->*mut u8; }
fn mem()->(usize,usize){unsafe{let mut p:Pmc=std::mem::zeroed();p.cb=std::mem::size_of::<Pmc>() as u32;K32GetProcessMemoryInfo(GetCurrentProcess(),&mut p,p.cb);(p.ws>>10,p.peak_ws>>10)}}
fn main(){
    let a:Vec<String>=std::env::args().collect();
    let text=std::fs::read_to_string(&a[1]).unwrap();
    let t0=Instant::now();
    let probe=|e:&Engine|{let r=Request::new("https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js","https://example.com/","script","GET").unwrap();let o=Request::new("https://example.com/ordinary.js","https://example.com/","script","GET").unwrap();(e.check_network_request(&r).should_block(),e.check_network_request(&o).should_block())};
    match a[2].as_str(){
        "build"=>{
            let t=Instant::now();let mut set=FilterSet::new(false);set.add_filter_list(text.clone(),ParseOptions::default());let parse=t.elapsed();
            let t=Instant::now();let e=Engine::new_with_filter_set(set);let build=t.elapsed();
            let (ws,peak)=mem();
            println!("mode=build parse_ms={:.1} engine_ms={:.1} total_ms={:.1} ws_kib={ws} peak_kib={peak} canary={:?}",parse.as_secs_f64()*1e3,build.as_secs_f64()*1e3,t0.elapsed().as_secs_f64()*1e3,probe(&e));
        }
        "cache-write"=>{
            let mut set=FilterSet::new(false);set.add_filter_list(text,ParseOptions::default());let e=Engine::new_with_filter_set(set);
            let t=Instant::now();let bytes=e.serialize();let ser=t.elapsed();std::fs::write(&a[3],&bytes).unwrap();
            println!("mode=cache-write serialize_ms={:.1} bytes={}",ser.as_secs_f64()*1e3,bytes.len());
        }
        "cache-read"=>{
            let t=Instant::now();let bytes=std::fs::read(&a[3]).unwrap();let read=t.elapsed();
            let t=Instant::now();let mut e=Engine::default();let r=e.deserialize(&bytes);let de=t.elapsed();
            let (ws,peak)=mem();
            println!("mode=cache-read read_ms={:.1} deserialize_ms={:.1} total_ms={:.1} ok={} ws_kib={ws} peak_kib={peak} canary={:?}",read.as_secs_f64()*1e3,de.as_secs_f64()*1e3,t0.elapsed().as_secs_f64()*1e3,r.is_ok(),probe(&e));
        }
        _=>{}
    }
}
