// Pinned WebView2 SDK 1.0.4258.31 EnvironmentOptions/3/5/6. Same privacy
// requests as SharedWebViewEnvironment, without hosting CLR or adding crates.
// Options6: browser extensions on, as the WPF shell's environment (normal-profile extensions only; private stays empty).
use crate::webview::{self, Guid, Obj, Hr};
use std::{ffi::c_void, ptr::null_mut, sync::atomic::{AtomicU32, Ordering}};
const BASE:Guid=Guid(0x2fde08a8,0x1e9a,0x4766,[0x8c,0x05,0x95,0xa9,0xce,0xb9,0xd1,0xc5]);
const CRASH:Guid=Guid(0x4a5c436e,0xa9e3,0x4a2e,[0x89,0xc3,0x91,0x0d,0x35,0x13,0xf5,0xcc]);
const TRACKING:Guid=Guid(0x0ae35d64,0xc47f,0x4464,[0x81,0x4e,0x25,0x9c,0x34,0x5d,0x15,0x01]);
const EXTENSIONS:Guid=Guid(0x57d29cc3,0xc84f,0x42a0,[0xb0,0xe2,0xef,0xfb,0xd5,0xe1,0x79,0xde]);
const UNKNOWN:Guid=Guid(0,0,0,[0xc0,0,0,0,0,0,0,0x46]);
#[repr(C)]struct Face{vtable:*const c_void,owner:*mut Options}
#[repr(C)]struct Options{base:Face,crash:Face,tracking:Face,extensions:Face,refs:AtomicU32,reads:AtomicU32}
#[repr(C)]struct UnknownVtable{
    query:unsafe extern "system" fn(Obj,*const Guid,*mut Obj)->Hr,
    add:unsafe extern "system" fn(Obj)->u32,release:unsafe extern "system" fn(Obj)->u32,
}
#[repr(C)]struct BaseVtable{unknown:UnknownVtable,args:GetString,put_args:PutString,language:GetString,put_language:PutString,version:GetString,put_version:PutString,sso:GetBool,put_sso:PutBool}
#[repr(C)]struct BoolVtable{unknown:UnknownVtable,get:GetBool,put:PutBool}
type GetString=unsafe extern "system" fn(Obj,*mut *mut u16)->Hr;
type PutString=unsafe extern "system" fn(Obj,*const u16)->Hr;
type GetBool=unsafe extern "system" fn(Obj,*mut i32)->Hr;
type PutBool=unsafe extern "system" fn(Obj,i32)->Hr;
const fn unknown()->UnknownVtable{UnknownVtable{query,add,release}}
static BASE_VT:BaseVtable=BaseVtable{unknown:unknown(),args:browser_args,put_args:no_string,language:empty,put_language:no_string,version,put_version:no_string,sso,put_sso:no_bool};
static CRASH_VT:BoolVtable=BoolVtable{unknown:unknown(),get:crash,put:no_bool};
static TRACKING_VT:BoolVtable=BoolVtable{unknown:unknown(),get:tracking,put:no_bool};
static EXTENSIONS_VT:BoolVtable=BoolVtable{unknown:unknown(),get:extensions,put:no_bool};
#[link(name="ole32")]unsafe extern "system"{fn CoTaskMemAlloc(size:usize)->*mut c_void;}
fn equal(a:&Guid,b:&Guid)->bool{a.0==b.0 && a.1==b.1 && a.2==b.2 && a.3==b.3}
unsafe fn owner(p:Obj)->*mut Options{unsafe{(*(p as *mut Face)).owner}}
unsafe extern "system" fn query(p:Obj,iid:*const Guid,out:*mut Obj)->Hr{unsafe{
    if out.is_null(){return 0x80004003u32 as i32;}*out=null_mut();if iid.is_null(){return 0x80004003u32 as i32;}
    let o=owner(p);
    *out=if equal(&*iid,&BASE) || equal(&*iid,&UNKNOWN){std::ptr::addr_of_mut!((*o).base) as Obj}
        else if equal(&*iid,&CRASH){std::ptr::addr_of_mut!((*o).crash) as Obj}
        else if equal(&*iid,&TRACKING){std::ptr::addr_of_mut!((*o).tracking) as Obj}
        else if equal(&*iid,&EXTENSIONS){std::ptr::addr_of_mut!((*o).extensions) as Obj}else{return 0x80004002u32 as i32;};
    add(*out);0
}}
unsafe extern "system" fn add(p:Obj)->u32{unsafe{(*owner(p)).refs.fetch_add(1,Ordering::SeqCst)+1}}
unsafe extern "system" fn release(p:Obj)->u32{unsafe{let o=owner(p);let n=(*o).refs.fetch_sub(1,Ordering::SeqCst)-1;if n==0{drop(Box::from_raw(o));}n}}
// The browser arguments are the SAME for every window and every launch (all windows that share a profile folder must pass identical arguments, or the later one fails to start). One constant argument:
// `AutoDarkModeSVGSizeThreshold` off makes Chromium's website dark mode classify every SVG image instead of skipping the ones above a size, so dark SVG logos and wordmarks (Wikipedia, New York
// Times, most site headers) turn light instead of staying dark on a dark page. Measured in docs/AI_HANDOFF.md 0.10.90; no other page changes in the 14 pages compared.
// Constant for every window of a profile (WebView2 requires identical arguments). AutoDarkModeSVGSizeThreshold off keeps dark SVG logos legible in website dark mode.
// test-third-party-cookie-phaseout is Chromium's own third-party-cookie blocking (with its storage-access and sign-in mitigations): a tracker's cookie is no longer sent
// or readable inside another site's frame, while first-party cookies and sign-in flows are unchanged (Test-NativeShellThirdPartyCookies; ADR 0072). If a runtime drops the switch it is ignored.
// Never switch off a web feature the matching Edge has (owner, 2026-12-21: no robot CAPTCHAs, any popular site). Bot detectors compare the features a page can see
// with the browser version it claims; 0.9.9.36 removed ComputePressure and PrivateStateTokens and so differed from Edge 159 (Measure-BotChecks.ps1), restored in 0.10.233.
// uBlock Origin's `$permissions` rules deny those APIs through a response header and leave them visible; WebView2 has no header hook, so Raijin leaves them as Edge does.
pub const BROWSER_ARGUMENTS:&str="--disable-blink-features=AutoDarkModeSVGSizeThreshold --test-third-party-cookie-phaseout";
unsafe extern "system" fn browser_args(_:Obj,out:*mut *mut u16)->Hr{unsafe{
    if out.is_null(){return 0x80004003u32 as i32;}
    let text=webview::wide(BROWSER_ARGUMENTS);let p=CoTaskMemAlloc(text.len()*2) as *mut u16;if p.is_null(){return 0x8007000eu32 as i32;}
    std::ptr::copy_nonoverlapping(text.as_ptr(),p,text.len());*out=p;0
}}
unsafe extern "system" fn empty(_:Obj,out:*mut *mut u16)->Hr{unsafe{if out.is_null(){return 0x80004003u32 as i32;}*out=null_mut();0}}
unsafe extern "system" fn version(_:Obj,out:*mut *mut u16)->Hr{unsafe{
    if out.is_null(){return 0x80004003u32 as i32;}*out=null_mut();
    let text=webview::wide("154.0.4258.31"); // SDK CORE_WEBVIEW_TARGET_PRODUCT_VERSION, not an engine pin/update.
    let p=CoTaskMemAlloc(text.len()*2) as *mut u16;if p.is_null(){return 0x8007000eu32 as i32;}
    std::ptr::copy_nonoverlapping(text.as_ptr(),p,text.len());*out=p;0
}}
unsafe fn value(p:Obj,out:*mut i32,value:i32,bit:u32)->Hr{unsafe{
    if out.is_null(){return 0x80004003u32 as i32;}(*owner(p)).reads.fetch_or(bit,Ordering::SeqCst);*out=value;0
}}
unsafe extern "system" fn sso(p:Obj,out:*mut i32)->Hr{unsafe{value(p,out,0,1)}}
unsafe extern "system" fn crash(p:Obj,out:*mut i32)->Hr{unsafe{value(p,out,1,2)}}
unsafe extern "system" fn tracking(p:Obj,out:*mut i32)->Hr{unsafe{value(p,out,1,4)}}
unsafe extern "system" fn extensions(p:Obj,out:*mut i32)->Hr{unsafe{value(p,out,1,8)}}
unsafe extern "system" fn no_string(_:Obj,_:*const u16)->Hr{0x80070005u32 as i32}
unsafe extern "system" fn no_bool(_:Obj,_:i32)->Hr{0x80070005u32 as i32}
pub fn options()->Obj{
    let face=|vtable|Face{vtable,owner:null_mut()};
    let p=Box::into_raw(Box::new(Options{base:face(&BASE_VT as *const _ as _),crash:face(&CRASH_VT as *const _ as _),tracking:face(&TRACKING_VT as *const _ as _),extensions:face(&EXTENSIONS_VT as *const _ as _),refs:AtomicU32::new(1),reads:AtomicU32::new(0)}));
    unsafe{(*p).base.owner=p;(*p).crash.owner=p;(*p).tracking.owner=p;(*p).extensions.owner=p;}p as Obj
}
// The host retains its reference until environment completion. This reports what
// the runtime requested, not a guarantee of zero required Microsoft diagnostics.
pub unsafe fn consumed(p:Obj)->bool{unsafe{!p.is_null() && (*owner(p)).reads.load(Ordering::SeqCst)&7==7}}
pub unsafe fn extensions_requested(p:Obj)->bool{unsafe{!p.is_null() && (*owner(p)).reads.load(Ordering::SeqCst)&8!=0}}
#[cfg(test)]mod tests{
    use super::*;use crate::webview::call;
    // Every disabled feature must leave the web-visible feature set identical to Edge's (a mismatch with the claimed version is a bot signal).
    // AutoDarkModeSVGSizeThreshold only tunes how website dark mode treats SVG images; it adds or removes no API. Extend the list only with a feature
    // the matching Edge also lacks, after Measure-BotChecks.ps1 shows no identity difference.
    #[test]fn browser_arguments_never_remove_a_web_feature_edge_has(){
        let disabled:Vec<&str>=BROWSER_ARGUMENTS.split_whitespace().filter_map(|a|a.strip_prefix("--disable-blink-features=")).flat_map(|l|l.split(',')).collect();
        assert_eq!(disabled,["AutoDarkModeSVGSizeThreshold"]);
        assert!(!BROWSER_ARGUMENTS.split_whitespace().any(|a|a.starts_with("--disable-features=")||a.starts_with("--enable-automation")||a.starts_with("--headless")));
    }
    #[test]fn environment_interfaces_have_correct_identity_values_and_ownership(){unsafe{
        let p=options();let crash=webview::query_interface(p,&CRASH).unwrap();let tracking=webview::query_interface(p,&TRACKING).unwrap();
        let identity=webview::query_interface(tracking,&UNKNOWN).unwrap();assert_eq!(identity,p);webview::release(identity);
        let mut v=-1;assert_eq!(call!(p,9,fn(*mut i32),&mut v),0);assert_eq!(v,0);
        assert_eq!(call!(crash,3,fn(*mut i32),&mut v),0);assert_eq!(v,1);
        assert_eq!(call!(tracking,3,fn(*mut i32),&mut v),0);assert_eq!(v,1);assert!(consumed(p));
        assert!(call!(crash,4,fn(i32),0)<0);
        let mut s=null_mut();assert_eq!(call!(p,7,fn(*mut *mut u16),&mut s),0);assert_eq!(webview::take_string(s),"154.0.4258.31");
        let mut a=null_mut();assert_eq!(call!(p,3,fn(*mut *mut u16),&mut a),0);assert_eq!(webview::take_string(a),BROWSER_ARGUMENTS,"the arguments are one constant string for every window");
        let ext=webview::query_interface(p,&EXTENSIONS).unwrap();assert_eq!(call!(ext,3,fn(*mut i32),&mut v),0);assert_eq!(v,1);assert!(extensions_requested(p) && consumed(p));assert!(call!(ext,4,fn(i32),0)<0);webview::release(ext);
        assert!(webview::query_interface(p,&Guid(99,0,0,[0;8])).is_none());
        webview::release(crash);webview::release(tracking);assert_eq!((*owner(p)).refs.load(Ordering::SeqCst),1);webview::release(p);
    }}
}
