// WPF MainWindow.Security.cs / SecurityPolicy / PrivacyPolicy defaults, without a resident CLR.
// Only canonical ASCII web origins from WebView2 are eligible. Ambiguous input fails closed.
use crate::win32::{IsDialogMessageW, Msg};
use crate::{app, tab_index, security_check, webview::{self, call, Obj, Guid, take_string}};
use std::{ptr::null_mut, net::Ipv6Addr};
#[cfg(test)]
use std::ffi::c_void;
pub const ARGS3: Guid=Guid(0xe61670bc,0x3dce,0x4177,[0x86,0xd2,0xc6,0x29,0xae,0x3c,0xb6,0xac]);

pub fn origin(url: &str) -> Option<String> {
    let origin=web_origin(url)?;
    if origin.starts_with("http://") && !crate::navigation::is_loopback(&origin){return None;}
    Some(origin)
}
// The engine's own address limit (2 MB). An address over 8,192 characters (a company sign-in, a map or an editor's saved state), a host with an
// underscore or a hyphen at either end of a name, and a backslash after the host are all ordinary: they had no origin here, so links to them did nothing.
const MAX_ADDRESS: usize=2<<20;
pub fn web_origin(url: &str) -> Option<String> {
    if url.len()>MAX_ADDRESS || !url.bytes().all(|b|b>32 && b<127) {return None;}
    let (scheme,rest)=url.split_once("://")?;let scheme=scheme.to_ascii_lowercase();
    if scheme!="https" && scheme!="http" {return None;}
    let authority=rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') || authority.is_empty(){return None;}
    let (host,port)=if authority.starts_with('['){
        let end=authority.find(']')?;let ip=authority[1..end].parse::<Ipv6Addr>().ok()?;
        let tail=&authority[end+1..];(format!("[{ip}]"),if tail.is_empty(){None}else{Some(tail.strip_prefix(':')?)})
    }else{
        let (host,port)=authority.split_once(':').map_or((authority,None),|(h,p)|(h,Some(p)));
        if host.len()>254 || host.trim_end_matches('.').split('.').any(|l|l.is_empty() || l.len()>63 || !l.bytes().all(|b|b.is_ascii_alphanumeric() || b==b'-' || b==b'_')){return None;}
        (host.to_ascii_lowercase(),port)
    };
    let port=if let Some(p)=port {if p.is_empty() || !p.bytes().all(|b|b.is_ascii_digit()){return None;}Some(p.parse::<u16>().ok()?)}else{None};
    let port=port.filter(|p|*p!=if scheme=="https"{443}else{80}).map_or(String::new(),|p|format!(":{p}"));
    Some(format!("{scheme}://{host}{port}"))
}
// `https://name:password@host/...` without the sign-in part, for a link that carries one: the page opens and asks for the sign-in itself.
// Exactly one `@` before the path, so what is shown and what is opened are the same host.
pub fn without_sign_in(url:&str)->Option<String>{
    let (scheme,rest)=url.split_once("://")?;
    let authority=rest.split(['/', '?', '#']).next()?;let (sign_in,_)=authority.split_once('@')?;
    let clean=format!("{scheme}://{}",&rest[sign_in.len()+1..]);web_origin(&clean).map(|_|clean)
}
pub fn name(kind:i32)->Option<&'static str>{Some(match kind{1=>"microphone",2=>"camera",3=>"location",4=>"notifications",5=>"sensors",6=>"clipboard",7=>"multiple downloads",8=>"files",9=>"autoplay",10=>"local fonts",11=>"MIDI devices",12=>"window management",13=>"persistent storage",_=>return None})}
#[cfg(test)]fn can_review(request:&str,page:&str,kind:i32,user:bool,foreground:bool,covered:bool)->bool{
    can_review_policy(request,page,kind,user,foreground,covered,true)
}
fn can_review_policy(request:&str,page:&str,kind:i32,user:bool,foreground:bool,covered:bool,quiet:bool)->bool{
    let r=origin(request);foreground && !covered && name(kind).is_some() && r.is_some() && r==origin(page) && (!(kind==6 || kind==4 && quiet) || user)
}
fn can_finish(saved_epoch:u64,epoch:u64,saved_origin:&str,page:&str,current:bool,foreground:bool)->bool{
    current && foreground && saved_epoch==epoch && origin(page).as_deref()==Some(saved_origin)
}
// Chromium 156 reports the top-level origin for a delegated (`allow="camera *"`) frame, so a request cannot be told from the
// page's own by its URL. The frame's own event fires first and says it came from a subframe: deny it and mark it handled, so it
// never reaches the top-level review (third parties get no review, as before).
pub const ARGS2: Guid=Guid(0x74d7127f,0x9de6,0x4200,[0x87,0x34,0x42,0xd6,0xfb,0x4f,0xf7,0x41]);
pub unsafe fn frame_request(args:Obj){unsafe{
    call!(args,7,fn(i32),2);
    // The denial must not be remembered for the top-level origin the runtime reports for the frame (it would silence later, legitimate top-level reviews, and persist).
    let kept=match webview::query_interface(args,&ARGS3){Some(args3)=>{let ok=call!(args3,12,fn(i32),0)>=0;webview::release(args3);ok},None=>false};
    if let Some(args2)=webview::query_interface(args,&ARGS2){call!(args2,10,fn(i32),1);webview::release(args2);}
    security_check("permission-frame-denied",kept);
}}
pub struct Pending {pub tab:u64,pub epoch:u64,pub core:Obj,pub args:Obj,pub deferral:Obj,pub page:String,pub kind:i32,pub dialog:Obj}
impl Drop for Pending{fn drop(&mut self){unsafe{call!(self.deferral,3,fn());webview::release(self.deferral);webview::release(self.args);webview::release(self.core);}}}
#[link(name="user32")] unsafe extern "system"{
    fn CreateDialogIndirectParamW(instance:Obj,template:*const u32,owner:Obj,proc_:unsafe extern "system" fn(Obj,u32,usize,isize)->isize,param:isize)->Obj;
}
pub unsafe fn dialog_message(msg:&mut Msg)->bool{unsafe{let dialog=app().permission.as_ref().map_or(null_mut(),|p|p.dialog);!dialog.is_null() && IsDialogMessageW(dialog,msg)!=0}}
pub unsafe fn source(core:Obj)->String{unsafe{let mut p=null_mut();if call!(core,4,fn(*mut *mut u16),&mut p)<0{return String::new();}take_string(p)}}
pub fn current(tab:u64,core:Obj)->bool{
    let a=app();tab_index(tab).is_some_and(|i|i==a.active && a.tabs[i].core==core && a.tabs[i].document!=0 && a.tabs[i].document==a.tabs[i].navigation && !a.tabs[i].certificate_error)
}
pub unsafe fn request(tab:u64,core:Obj,args:Obj){unsafe{
    // Set Deny first, including when the newer non-persistence interface is absent.
    if call!(args,7,fn(i32),2)<0{if let Some(i)=tab_index(tab){crate::close_content(i);}return;}
    let Some(args3)=webview::query_interface(args,&ARGS3)else{return;};
    let mut saves=1;let safe=call!(args3,12,fn(i32),0)>=0 && call!(args3,11,fn(*mut i32),&mut saves)>=0 && saves==0;
    security_check("permission-not-persisted",safe);
    if !safe{webview::release(args3);return;}
    let(mut uri,mut kind,mut user)=(null_mut(),0,0);
    let read=call!(args,3,fn(*mut *mut u16),&mut uri)>=0 && call!(args,4,fn(*mut i32),&mut kind)>=0 && call!(args,5,fn(*mut i32),&mut user)>=0;
    let request=take_string(uri);let page=source(core);
    let foreground=crate::GetForegroundWindow()==app().main && current(tab,core);
    if app().settings.value.blocked(&request,kind){security_check("permission-saved-block",true);webview::release(args3);return;}
    if !read || !can_review_policy(&request,&page,kind,user!=0,foreground,app().permission.is_some() || app().http_review.is_some() || crate::settings::visible(),app().settings.value.quiet_notifications){
        security_check("permission-denied",true);webview::release(args3);return;
    }
    let epoch=app().tabs[tab_index(tab).unwrap()].epoch;
    let mut deferral=null_mut();
    if call!(args,8,fn(*mut Obj),&mut deferral)<0 || deferral.is_null(){webview::release(args3);return;}
    let still_page=source(core);
    if !current(tab,core) || crate::GetForegroundWindow()!=app().main || app().permission.is_some() || app().http_review.is_some() || crate::settings::visible() || app().settings.value.blocked(&request,kind) || !tab_index(tab).is_some_and(|i|app().tabs[i].epoch==epoch) || origin(&still_page)!=origin(&page){
        call!(deferral,3,fn());webview::release(deferral);webview::release(args3);return;
    }
    webview::add_ref(core);
    let page=origin(&page).unwrap();
    app().permission=Some(Pending{tab,epoch,core,args:args3,deferral,page:page.clone(),kind,dialog:null_mut()});
    let action=match kind{4=>"Show notifications".to_string(),2=>"Use your camera".to_string(),1=>"Use your microphone".to_string(),3=>"Know your location".to_string(),_=>format!("Use {}",name(kind).unwrap())};
    // The exact origin, scheme included (http vs https is part of who is asking).
    let (heading,body)=(format!("{page} wants to"),format!("{action}\r\nThis time only; Raijin asks again next time."));
    let template=template(&heading,&body,icon(kind));let owner=app().main;
    let dialog=CreateDialogIndirectParamW(crate::GetModuleHandleW(std::ptr::null()),template.as_ptr(),owner,dialog_proc,0);
    if let Some(p)=app().permission.as_mut(){p.dialog=dialog;}
    if dialog.is_null(){finish(false);}else{crate::ShowWindow(dialog,1);security_check("permission-review-open",true);}
}}
pub unsafe fn finish(allow:bool){unsafe{
    let Some(p)=app().permission.take()else{return;};
    let page=source(p.core);
    let valid=allow && !app().settings.value.blocked(&p.page,p.kind) && !crate::settings::visible() && tab_index(p.tab).is_some_and(|i|can_finish(p.epoch,app().tabs[i].epoch,&p.page,&page,current(p.tab,p.core),crate::GetForegroundWindow()==p.dialog));
    if valid{
        if p.kind==1 || p.kind==2{if let Some(i)=tab_index(p.tab){app().tabs[i].capture=true;}}
        let allowed=call!(p.args,7,fn(i32),1)>=0;
        if allowed && p.kind==4{if let Some(i)=tab_index(p.tab){app().tabs[i].notifies=p.page.clone();}} // Freezing or discarding the tab would silence what was just allowed
        security_check("permission-allowed",allowed);
    }else{security_check("permission-review-denied",true);}
    if !p.dialog.is_null(){crate::DestroyWindow(p.dialog);}
    drop(p); // Complete exactly once, after removing the pending review from host state.
    crate::PostMessageW(app().main,0x8041,0,0); // a page prompt may be waiting behind this question
}}
unsafe extern "system" fn dialog_proc(d:Obj,msg:u32,w:usize,l:isize)->isize{unsafe{match msg{
    0x0110=>{crate::dialogs::flyout_init(d,false);crate::SetFocus(crate::dialogs::item(d,2));0}, // WM_INITDIALOG: Chrome/Edge-style flyout under the address bar; focus on Block.
    m if crate::dialogs::is_color_message(m)=>crate::dialogs::flyout_paint(w,l),
    0x0111=>{match w&0xffff{1=>finish(true),2|103=>finish(false),_=>return 0};1}, // 103: the close button
    0x0010=>{finish(false);1},
    0x0006 if w&0xffff==0=>{finish(false);0},
    _=>0,
}}}
// Standard modeless Win32 dialog (OS keyboard/accessibility semantics, no HTML/JS host bridge) drawn as an Edge-style flyout under the
// start of the address bar, where the asking site is named (owner request 2026-11-28). Block is the default; Escape blocks.
fn template(heading:&str,body:&str,icon:&str)->Vec<u32>{
    crate::dialogs::flyout_template("Raijin \u{2014} Site permission",heading,body,2,icon,false,&[],&[(1,"Allow once"),(2,"Block")],2,210)
}
// The request's icon (Segoe Fluent Icons), as Chrome and Edge show one beside it: bell, camera, microphone, location; a shield otherwise.
fn icon(kind:i32)->&'static str{match kind{4=>"\u{EA8F}",2=>"\u{E722}",1=>"\u{E720}",3=>"\u{E707}",_=>"\u{EA18}"}}
// Test channel only: the same flyout for a sample site, for visual checks; any answer just closes it (nothing is granted).
pub unsafe fn preview(){unsafe{
    unsafe extern "system" fn proc_(d:Obj,msg:u32,w:usize,l:isize)->isize{unsafe{match msg{0x0110=>{crate::dialogs::flyout_init(d,false);crate::SetFocus(crate::dialogs::item(d,2));0},m if crate::dialogs::is_color_message(m)=>crate::dialogs::flyout_paint(w,l),0x0111|0x0010=>{crate::DestroyWindow(d);1},_=>0}}}
    let t=template("https://www.example.com wants to","Show notifications\r\nThis time only; Raijin asks again next time.",icon(4));
    let d=CreateDialogIndirectParamW(crate::GetModuleHandleW(std::ptr::null()),t.as_ptr(),app().main,proc_,0);if !d.is_null(){crate::ShowWindow(d,1);}
}}
pub unsafe fn screen_capture(tab:u64,core:Obj,args:Obj){unsafe{
    // Keep Chromium's explicit picker for eligible requests; never pre-approve a source.
    let mut frame=null_mut();let mut uri=null_mut();
    let read=call!(args,7,fn(*mut Obj),&mut frame)>=0 && !frame.is_null();
    let read=read && call!(frame,4,fn(*mut *mut u16),&mut uri)>=0;let frame_source=take_string(uri);webview::release(frame);
    let page=source(core);
    let eligible=read && origin(&page).is_some() && origin(&frame_source).is_some() && current(tab,core) && crate::GetForegroundWindow()==app().main && app().permission.is_none() && app().http_review.is_none() && !crate::settings::visible();
    let ok=call!(args,4,fn(i32),(!eligible)as i32)>=0;
    if eligible && ok{if let Some(i)=tab_index(tab){app().tabs[i].capture=true;}}
    security_check(if eligible{"screen-picker-retained"}else{"screen-capture-cancel"},ok);
    if !ok{if let Some(i)=tab_index(tab){crate::close_content(i);}}
}}
#[cfg(test)]mod tests{
    use super::*;
    #[test]fn origins_are_canonical_and_secure(){
        assert_eq!(origin("HTTPS://ExAMPLE.test:443/a"),Some("https://example.test".into()));
        assert_eq!(origin("http://[::ffff:127.0.0.1]:80/a"),Some("http://[::ffff:127.0.0.1]".into()));
        for s in ["http://example.test","http://192.168.1.1","https://a@b.test","https://a.test\\@b.test","https://a.test:bad","https://a.test\n","file:///a","https://[::1]evil","https://a.test:"]{assert!(origin(s).is_none(),"{s}");}
        assert!(origin("http://x.localhost./").is_some());
    }
    #[test]fn ordinary_but_unusual_addresses_have_an_origin(){
        let long=format!("https://login.example.test/authorize?state={}","a".repeat(60_000));
        assert_eq!(origin(&long).as_deref(),Some("https://login.example.test"));
        for (url,want) in [("https://my_shop.example.test/a","https://my_shop.example.test"),("https://-x-.example.test/","https://-x-.example.test"),("https://a.test/?p=c:\\x","https://a.test")]{assert_eq!(origin(url).as_deref(),Some(want),"{url}");}
        for url in ["https://a.test\\b.test/","https://a..test/","https://a.test/ b","https://a.test/\u{7f}"]{assert!(origin(url).is_none(),"{url}");}
        assert!(origin(&format!("https://a.test/{}","a".repeat(MAX_ADDRESS))).is_none());
        assert_eq!(without_sign_in("https://user:pw@a.test:8443/p?x=@1").as_deref(),Some("https://a.test:8443/p?x=@1"));
        for url in ["https://a.test/@b","https://a@b@c.test/","https://user@/","https://user@a.test\\b/","ftp://u@a.test/"]{assert!(without_sign_in(url).is_none(),"{url}");}
    }
    #[test]fn deceptive_hosts_ports_and_scripts_never_share_an_origin(){
        // A grant is keyed by the canonical origin, so every one of these must be a different key from the plain site.
        let plain=origin("https://example.test/").unwrap();
        for other in ["https://example.test:8443/","https://example.test./","https://example.test.evil.test/","https://evil.test/example.test","https://sub.example.test/","https://example.test-evil.test/","https://exampie.test/"]{
            let o=origin(other);assert_ne!(o.as_deref(),Some(plain.as_str()),"{other}");
        }
        // Query, fragment and path never change the origin; a userinfo or backslash trick never produces one.
        for same in ["https://example.test/?a=b","https://example.test/#frag","https://EXAMPLE.TEST:443/x/y"]{assert_eq!(origin(same).as_deref(),Some(plain.as_str()),"{same}");}
        for none in ["https://example.test@evil.test/","https://evil.test\\@example.test/","https://example.test%2f@evil.test/","https://user:pass@example.test/"]{assert!(origin(none).is_none(),"{none}");}
        // Only punycode hosts are accepted: a Unicode lookalike is rejected rather than mapped onto an ASCII site.
        assert_eq!(origin("https://xn--bcher-kva.example/").as_deref(),Some("https://xn--bcher-kva.example"));
        assert!(origin("https://b\u{fc}cher.example/").is_none() && origin("https://\u{435}xample.test/").is_none());
        // Explicit ports are part of the origin for both schemes.
        assert_ne!(origin("https://example.test:8443/"),origin("https://example.test:8444/"));
        assert_ne!(origin("http://127.0.0.1:8080/"),origin("http://127.0.0.1:8081/"));
    }
    #[test]fn permission_defaults_match_wpf_boundaries(){
        let s="https://example.test/a";
        assert!(can_review(s,s,2,false,true,false));
        assert!(!can_review(s,s,2,true,false,false));assert!(!can_review(s,s,2,true,true,true));
        assert!(!can_review("https://other.test",s,2,true,true,false));
        for kind in [4,6]{assert!(!can_review(s,s,kind,false,true,false));assert!(can_review(s,s,kind,true,true,false));}
        assert!(!can_review(s,s,99,true,true,false));
        assert!(can_review_policy(s,s,4,false,true,false,false));
        assert!(!can_review_policy(s,s,4,false,false,false,false));
        assert!(!can_review_policy(s,s,6,false,true,false,false));
    }
    #[test]fn review_cannot_outlive_its_page_tab_or_focus(){
        let page="https://example.test/a";let saved=origin(page).unwrap();
        assert!(can_finish(7,7,&saved,page,true,true));
        // Same origin after a reload is still a different document/decision.
        assert!(!can_finish(7,8,&saved,page,true,true));
        assert!(!can_finish(7,7,&saved,"https://other.test",true,true));
        assert!(!can_finish(7,7,&saved,page,false,true));
        assert!(!can_finish(7,7,&saved,page,true,false));
    }
    #[test]fn pending_review_completes_once_and_releases_all_com_owners(){
        use std::cell::Cell;
        #[repr(C)]struct Mock{vtable:*const *const c_void,refs:Cell<u32>,completions:Cell<u32>}
        unsafe extern "system" fn release(p:Obj)->u32{unsafe{let m=&*(p as *const Mock);let n=m.refs.get()-1;m.refs.set(n);n}}
        unsafe extern "system" fn complete(p:Obj)->i32{unsafe{let m=&*(p as *const Mock);m.completions.set(m.completions.get()+1);}0}
        let v=[std::ptr::null(),std::ptr::null(),release as *const c_void,complete as *const c_void];
        let mut core=Mock{vtable:v.as_ptr(),refs:Cell::new(2),completions:Cell::new(0)};
        let mut args=Mock{vtable:v.as_ptr(),refs:Cell::new(2),completions:Cell::new(0)};
        let mut deferral=Mock{vtable:v.as_ptr(),refs:Cell::new(1),completions:Cell::new(0)};
        let pending=Pending{tab:1,epoch:7,core:&mut core as *mut Mock as Obj,args:&mut args as *mut Mock as Obj,deferral:&mut deferral as *mut Mock as Obj,page:"https://example.test".into(),kind:2,dialog:null_mut()};
        drop(pending);
        assert_eq!((core.refs.get(),args.refs.get(),deferral.refs.get()),(1,1,0));
        assert_eq!((core.completions.get(),args.completions.get(),deferral.completions.get()),(0,0,1));
    }
}
