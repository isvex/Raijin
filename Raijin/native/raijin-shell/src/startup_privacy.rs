// Opt-in cleanup before any website navigation. A normal-profile lease excludes active sessions;
// a second window waits for an in-progress cleanup, then joins the session without clearing it again.
use crate::{app, call, handler, webview::{self, wide, Event, Obj}};
use std::ptr::null_mut;
use std::hash::{Hash,Hasher};

#[link(name="kernel32")] unsafe extern "system" {
    fn CreateFileW(path:*const u16,access:u32,share:u32,security:Obj,creation:u32,flags:u32,template:Obj)->Obj;
    fn CloseHandle(h:Obj)->i32;
    fn GetLastError()->u32;
    fn GetFileInformationByHandleEx(h:Obj,class:i32,info:*mut u32,size:u32)->i32;
    fn CreateMutexW(security:Obj,owner:i32,name:*const u16)->Obj;
    fn WaitForSingleObject(h:Obj,milliseconds:u32)->u32;
    fn ReleaseMutex(h:Obj)->i32;
}
#[derive(Clone,Copy,PartialEq,Debug)] enum Phase { Elect, Owner, Clearing, Joining, Done, Failed }
struct State { phase:Phase, lease:Obj, election:Obj, profile:Obj, kinds:u32, cutoff:u64, ready:Vec<u64>, hold:bool, fail_test:bool, waited:bool, message:String, operations:u32 }
static mut STATE:Option<State>=None;
pub const TIMER:usize=0x5260; // Exists only while startup is waiting/clearing, never in steady state.
fn state()->&'static mut State{unsafe{(*(&raw mut STATE)).as_mut().unwrap()}}
struct Election(Obj);
impl Drop for Election{fn drop(&mut self){unsafe{ReleaseMutex(self.0);}}}
fn election()->Result<Option<Election>,String>{unsafe{
    match WaitForSingleObject(state().election,0){0|128=>Ok(Some(Election(state().election))),258=>Ok(None),_=>Err("Startup privacy coordination could not be acquired.".into())}
}}
fn lease(share:u32)->Result<Option<Obj>,String>{unsafe{
    let path=app().data.join("native-startup-privacy.lease");
    let h=CreateFileW(wide(&path.to_string_lossy()).as_ptr(),0x80000000,share,null_mut(),4,0x00200080,null_mut());
    if h as isize == -1 { return match GetLastError(){32|33=>Ok(None),_=>Err("The startup privacy lease could not be opened.".into())}; }
    let mut tag=[0u32;2];
    if GetFileInformationByHandleEx(h,9,tag.as_mut_ptr(),8)==0 || tag[0] & 0x410 != 0 { CloseHandle(h); return Err("The startup privacy lease must be a regular file.".into()); }
    Ok(Some(h))
}}
pub unsafe fn initialize(args:&[String]){unsafe{
    let v=&app().settings.value;let private=app().preferences.private;
    let kinds=if v.clear_site_startup{0x80}else{0}|if v.clear_cache_startup{0x100}else{0};
    let cutoff=if v.history_days==0{0}else{crate::bookmarks::now().saturating_sub(v.history_days as u64*86400)};
    *(&raw mut STATE)=Some(State{phase:if private{Phase::Done}else{Phase::Elect},lease:null_mut(),election:null_mut(),profile:null_mut(),kinds,cutoff,ready:Vec::new(),hold:app().test_open_file&&args.iter().any(|s|s=="--test-startup-hold"),fail_test:app().test_open_file&&args.iter().any(|s|s=="--test-startup-fail"),waited:false,message:if private{"private: skipped".into()}else{String::new()},operations:0});
    if !private{
        let mut hash=std::collections::hash_map::DefaultHasher::new();app().data.to_string_lossy().to_lowercase().hash(&mut hash);
        state().election=CreateMutexW(null_mut(),0,wide(&format!("Local\\RaijinNativeStartupElection-{:016x}",hash.finish())).as_ptr());
        if state().election.is_null(){failed("Startup privacy coordination could not initialize.");return;}
    }
    poll();if !done()&&state().phase!=Phase::Failed{crate::SetTimer(app().main,TIMER,100,null_mut());}
}}
pub fn done()->bool{unsafe{(*(&raw const STATE)).as_ref().is_none_or(|s|s.phase==Phase::Done)}}
pub unsafe fn wait(tab:u64)->bool{unsafe{
    if done(){return false;}
    if !state().ready.contains(&tab){state().ready.push(tab);}poll();true
}}
unsafe fn failed(message:&str){unsafe{
    state().phase=Phase::Failed;state().message=message.into();
    crate::KillTimer(app().main,TIMER);
    if !app().test_open_file{crate::error(&format!("Startup privacy cleanup failed. No websites were opened. Close this window and try again.\n\n{message}"));}
}}
unsafe fn join(){unsafe{
    state().phase=Phase::Joining;poll();
}}
unsafe fn resume(){unsafe{
    crate::KillTimer(app().main,TIMER);
    // Windows that loaded the local history before waiting must see the owner's completed trim.
    app().history.refresh_if_clean();
    let ids=std::mem::take(&mut state().ready);for id in ids{if let Some(i)=crate::tab_index(id){crate::policy_ready(i);}}
}}
pub unsafe fn poll(){unsafe{
    if (*(&raw const STATE)).is_none(){return;}
    // Serialize election and exclusive->shared handoff. No other process can mistake that short
    // handoff gap for an abandoned cleanup, or race the close/open pair into a second cleanup.
    let _election=if matches!(state().phase,Phase::Elect|Phase::Joining){match election(){Ok(Some(g))=>Some(g),Ok(None)=>return,Err(e)=>{failed(&e);return;}}}else{None};
    match state().phase {
        Phase::Elect=>{
            match lease(0){
                Ok(Some(h))=>{state().lease=h;
                    // The existing session mutex also detects older native versions that do not hold this lease.
                    // A waiter that saw an exclusive cleanup may take over if that owner exited before finishing.
                    if !app().session.primary()&&!state().waited{state().message="active normal session: skipped".into();join();return;}
                    state().phase=Phase::Owner;state().message="first normal window".into();
                    if state().kinds==0&&state().cutoff==0{join();return;}}
                Ok(None)=>match lease(1){Ok(Some(h))=>{state().lease=h;state().phase=Phase::Done;state().message="active normal session: skipped".into();resume();return;},Ok(None)=>{state().waited=true;return;},Err(e)=>{failed(&e);return;}},
                Err(e)=>{failed(&e);return;}
            }
        }
        Phase::Joining=>{
            let h=std::mem::replace(&mut state().lease,null_mut());if !h.is_null(){CloseHandle(h);}
            match lease(1){Ok(Some(h))=>{state().lease=h;state().phase=Phase::Done;resume();},Ok(None)=>{},Err(e)=>failed(&e)}return;
        }
        _=>{}
    }
    if state().phase!=Phase::Owner||state().hold{return;}
    let core=state().ready.iter().filter_map(|id|crate::tab_index(*id)).map(|i|app().tabs[i].core).find(|c|!c.is_null());
    let Some(core)=core else{if let Some(i)=app().tabs.iter().position(|t|t.home&&!t.internal){crate::wake(i);}return;};
    if state().fail_test{failed("Owned fixture failure before clearing data.");return;}
    // Controllers have already passed profiles::configure, including actual private-mode/name readback.
    let Some(p)=crate::privacydata::profile2(core)else{failed("The browsing engine does not support profile data cleanup.");return;};state().profile=p;
    next(0);
}}
unsafe fn next(completed:u64){unsafe{
    if completed==0&&state().kinds!=0 { request(1);return; }
    if completed<2&&state().cutoff!=0 { request(2);return; }
    if state().cutoff!=0 { if let Err(e)=app().history.retain_since(state().cutoff){failed(&e);return;}crate::library::history_changed(); }
    let p=std::mem::replace(&mut state().profile,null_mut());webview::release(p);
    state().message="startup cleanup completed before navigation".into();join();
}}
unsafe fn request(step:u64){unsafe{
    state().phase=Phase::Clearing;state().operations+=1;
    let h=handler(Event::StartupPrivacy,step);
    let hr=if step==1{call!(state().profile,10,fn(u32,*mut webview::Handler),state().kinds,h)}else{
        // ICoreWebView2Profile2 slot 11: UNIX seconds, [start,end). Passwords and saved tabs are excluded.
        call!(state().profile,11,fn(u32,f64,f64,*mut webview::Handler),crate::privacydata::HISTORY,0.0,state().cutoff as f64,h)
    };
    webview::release(h as Obj);if hr<0{failed("The engine refused startup data cleanup.");}
}}
pub unsafe fn completed(step:u64,hr:i32){unsafe{if state().phase!=Phase::Clearing{return;}if hr<0{failed("The engine could not finish startup data cleanup.");return;}next(step);}}
pub unsafe fn hold(value:bool){unsafe{if app().test_open_file{state().hold=value;poll();}}}
pub fn snapshot()->String{let s=state();format!("phase={:?};operations={};kinds={};cutoff={};waiting={};message={}\n",s.phase,s.operations,s.kinds,s.cutoff,s.ready.len(),s.message)}
pub unsafe fn release_profile() {
    if let Some(state) = unsafe { (*(&raw mut STATE)).as_mut() } {
        unsafe { webview::release(std::mem::replace(&mut state.profile, null_mut())); }
    }
}
// The lease remains held until process exit, like the session mutex.
