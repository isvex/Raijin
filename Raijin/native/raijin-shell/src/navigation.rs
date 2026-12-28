// WPF SecurityPolicy/PrivacyPolicy navigation defaults. URI-only; no DNS, proxy,
// resident service, certificate exception or automatic plaintext fallback.
use crate::win32::{IsDialogMessageW, Msg};
use crate::{app, tab_index, permissions, security_check, webview::{call, Obj}};
use std::{net::IpAddr, ptr::null_mut, time::{Instant, Duration}};

fn host(origin:&str)->&str {
    let authority=origin.split_once("://").map_or("",|(_,s)|s);
    if let Some(s)=authority.strip_prefix('['){s.split(']').next().unwrap_or("")}else{authority.split(':').next().unwrap_or("").trim_end_matches('.')}
}
pub fn is_loopback(origin:&str)->bool {
    let h=host(origin);
    h=="localhost" || h.ends_with(".localhost") || h.parse::<IpAddr>().ok().is_some_and(|ip|match ip {
        IpAddr::V4(v)=>v.is_loopback(), IpAddr::V6(v)=>v.is_loopback() || v.to_ipv4_mapped().is_some_and(|v|v.is_loopback())
    })
}
fn local(origin:&str)->bool {
    if is_loopback(origin){return true;}
    host(origin).parse::<IpAddr>().ok().is_some_and(|ip|match ip {
        IpAddr::V4(v)=>v.is_private() || v.is_link_local(),
        IpAddr::V6(v)=>v.to_ipv4_mapped().map_or(v.is_unicast_link_local() || v.is_unique_local(),|v|v.is_private() || v.is_link_local())
    })
}
// An address typed without a scheme that names a device here or on the home network (a router's 192.168.1.1): these speak plain http.
pub fn local_address(text:&str)->bool{
    permissions::web_origin(&format!("http://{text}")).is_some_and(|o|host(&o).parse::<IpAddr>().is_ok() && local(&o))
}
pub fn public_http(url:&str,allowed:&[String])->bool {
    permissions::web_origin(url).is_some_and(|o|o.starts_with("http://") && !local(&o) && !allowed.contains(&o))
}
pub fn block_document(url:&str,allowed:&[String])->bool {
    url.split_once(':').is_some_and(|(s,_)|s.eq_ignore_ascii_case("http")) &&
        (permissions::web_origin(url).is_none() || public_http(url,allowed))
}
pub fn https(url:&str)->Option<String> {
    let origin=permissions::web_origin(url)?;
    if !origin.starts_with("http://"){return None;}
    let authority=url.split_once("://")?.1.split(['/', '?', '#']).next()?;
    let end=url.find("://")?+3+authority.len();
    Some(format!("https://{}{}",origin.strip_prefix("http://")?,&url[end..]))
}
pub struct Upgrade {pub from:String,pub to:String,pub navigation:Option<u64>,pub started:Instant,pub committed:bool}
#[derive(Default)]
pub struct State {pub plain:Option<u64>,pub allowed:Vec<String>,pub upgrade:Option<Upgrade>,pub blocked:Option<String>}
impl State {
    pub fn prepare(&mut self,url:&str)->String {
        self.upgrade=None;self.blocked=None;
        if public_http(url,&self.allowed){
            let target=https(url).unwrap();
            self.upgrade=Some(Upgrade{from:url.into(),to:target.clone(),navigation:None,started:Instant::now(),committed:false});target
        }else{url.into()}
    }
    pub fn starting(&mut self,url:&str,id:u64,redirect:bool)->bool {
        self.blocked=None;
        if let Some(u)=&mut self.upgrade {
            if u.navigation.is_none() && url==u.to && !redirect{u.navigation=Some(id);}
            else if u.navigation!=Some(id) || !redirect{self.upgrade=None;}
        }
        if public_http(url,&self.allowed){self.upgrade=None;self.blocked=Some(url.into());return false;}
        true
    }
    pub fn completed(&mut self,id:u64,success:bool,canceled:bool)->bool {
        if !self.upgrade.as_ref().is_some_and(|u|u.navigation==Some(id)){return false;}
        let u=self.upgrade.take().unwrap();
        if !success && !canceled{self.blocked=Some(u.from);return true;}
        false
    }
    fn allow(&mut self,url:&str)->bool {
        let Some(origin)=permissions::web_origin(url)else{return false;};
        if !origin.starts_with("http://"){return false;}
        if self.allowed.contains(&origin){return true;}
        if self.allowed.len()>=128{return false;}
        self.allowed.push(origin);true
    }
}
pub struct Review {tab:u64,epoch:u64,core:Obj,url:String,confirm:bool,pub dialog:Obj}
#[link(name="user32")] unsafe extern "system" {
    fn CreateDialogIndirectParamW(instance:Obj,template:*const u32,owner:Obj,proc_:unsafe extern "system" fn(Obj,u32,usize,isize)->isize,param:isize)->Obj;
}
pub unsafe fn dialog_message(msg:&mut Msg)->bool {unsafe{
    let d=app().http_review.as_ref().map_or(null_mut(),|r|r.dialog);!d.is_null() && IsDialogMessageW(d,msg)!=0
}}
pub unsafe fn dismiss(){unsafe{if let Some(r)=app().http_review.take(){
    if current(&r){app().tabs[tab_index(r.tab).unwrap()].http.blocked=None;}
    if !r.dialog.is_null(){crate::DestroyWindow(r.dialog);}
}}}
fn current(r:&Review)->bool {
    tab_index(r.tab).is_some_and(|i|i==app().active && app().tabs[i].epoch==r.epoch && app().tabs[i].core==r.core && app().tabs[i].http.blocked.as_deref()==Some(&r.url))
}
// Posted outside COM navigation callbacks; background tabs retain blocked state
// until selected. Closing/focus loss never grants an exception or sends a request.
pub unsafe fn show(){unsafe{
    if app().http_review.is_some() || app().permission.is_some() || crate::settings::visible() || crate::GetForegroundWindow()!=app().main{return;}
    let Some(t)=app().tabs.get(app().active)else{return;};
    let Some(url)=t.http.blocked.clone()else{return;};
    app().http_review=Some(Review{tab:t.id,epoch:t.epoch,core:t.core,url,confirm:false,dialog:null_mut()});
    open();
}}
unsafe fn open(){unsafe{
    let Some(r)=app().http_review.as_ref()else{return;};
    let origin=permissions::web_origin(&r.url).unwrap_or_default();
    let text=if r.confirm{format!("Allow an unencrypted connection?\r\n\r\n{origin}\r\n\r\nAvoid passwords, payments and sensitive information here. This exception applies only to this exact host and port in this tab, until the tab closes. Return to the original link or form and submit again; no request or form data is replayed.")}
        else{format!("This connection is not encrypted\r\n\r\n{origin} uses HTTP. Someone on the network could read or change what you send and receive.\r\n\r\nRaijin stopped this navigation before sending the HTTP request. Try the encrypted address first. Form data has not been resent; Try HTTPS opens a new GET without form data.")};
    let buttons:&[(u16,&str)]=if r.confirm{&[(2,"Cancel"),(4,"Allow HTTP")]}else{&[(2,"Cancel"),(1,"Try HTTPS"),(3,"Allow HTTP…")]};
    let template=crate::dialogs::template("Raijin — Unencrypted connection",&text,buttons);
    let template=crate::dialogs::sheet_template(&template).unwrap_or(template);
    let d=CreateDialogIndirectParamW(crate::GetModuleHandleW(std::ptr::null()),template.as_ptr(),app().main,dialog_proc,0);
    if let Some(r)=app().http_review.as_mut(){r.dialog=d;}else{if !d.is_null(){crate::DestroyWindow(d);}return;}
    if d.is_null(){dismiss();}else{crate::ShowWindow(d,1);}
}}
unsafe fn decide(action:usize){unsafe{
    let Some(r)=app().http_review.take()else{return;};
    let valid=current(&r) && crate::GetForegroundWindow()==r.dialog;
    if !r.dialog.is_null(){crate::DestroyWindow(r.dialog);}
    if !valid || !current(&r) || crate::GetForegroundWindow()!=app().main{return;}
    if action==2{app().tabs[tab_index(r.tab).unwrap()].http.blocked=None;return;}
    if action==3 && !r.confirm {app().http_review=Some(Review{confirm:true,dialog:null_mut(),..r});open();return;}
    if action==4 && r.confirm {
        let i=tab_index(r.tab).unwrap();let ok=app().tabs[i].http.allow(&r.url);
        app().tabs[i].http.blocked=None;security_check("http-exception-confirmed",ok);
        // Deliberately no Navigate/Reload here: canceled POSTs cannot become GETs.
    }else if action==1 && !r.confirm {
        if let Some(url)=https(&r.url){crate::navigate(tab_index(r.tab).unwrap(),&url);}
    }
}}
unsafe extern "system" fn dialog_proc(d:Obj,msg:u32,w:usize,_:isize)->isize{unsafe{match msg{
    0x0110=>{crate::dialogs::init_sheet(d,crate::dialogs::Placement::Address);1},
    m if crate::dialogs::is_color_message(m)=>crate::dialogs::paint(w),
    0x0111 if (1..=4).contains(&(w&0xffff)) && w>>16==0=>{decide(w&0xffff);1},
    0x0010=>{dismiss();1},
    0x0006 if w&0xffff==0=>{dismiss();0},_=>0,
}}}
// Navigation request headers that only a request with a body carries (a form POST).
unsafe fn has_body_headers(args:Obj)->bool{unsafe{ use crate::webview::wide;
    let mut headers:Obj=null_mut();
    if call!(args,6,fn(*mut Obj),&mut headers)<0 || headers.is_null(){return true;} // unknown: treat as a request with a body
    let mut found=false;
    for name in ["Content-Type","Content-Length"]{let mut has=0i32;if call!(headers,5,fn(*const u16,*mut i32),wide(name).as_ptr(),&mut has)>=0 && has!=0{found=true;}}
    crate::webview::release(headers);found
}}
pub unsafe fn starting(i:usize,args:Obj,url:&str,id:u64){unsafe{
    dismiss();let mut redirect=0;let read=call!(args,5,fn(*mut i32),&mut redirect)>=0;
    let web=url.starts_with("http:") || url.starts_with("https:");
    let valid=!web || permissions::web_origin(url).is_some();
    let body=!read || !web || has_body_headers(args);
    // A plain page load may be started again if the engine drops it (ws_shield::dropped); a form never. A redirect keeps the answer of its first request.
    if redirect==0{app().tabs[i].http.plain=(!body).then_some(id);}
    // Skip a tracking hop (`$urlskip`): cancel this navigation and send the tab straight to the destination. Never for a request that carries a body (a POST
    // must not become a GET), for a paused site, or when the cancel fails.
    if read && web && !body {
        // `$removeparam` shares the path: the tab is sent to the same address without the tracking parameters. So does an address that carries a
        // sign-in (it is not sent from a link): the page opens and asks for the sign-in itself. Before, such a link did nothing.
        let dest=if !valid{permissions::without_sign_in(url)}else if crate::paused(url){None}
            else{app().engine.as_ref().and_then(|e|e.url_skip(url,e.strict_blocks(url)).or_else(||e.rewrite_url(url)))};
        if let Some(dest)=dest {
            let mut canceled=0;
            let ok=call!(args,8,fn(i32),1)>=0 && call!(args,7,fn(*mut i32),&mut canceled)>=0 && canceled!=0;
            security_check("urlskip-cancel",ok);
            if ok && crate::queue_skip(app().tabs[i].id,dest){app().tabs[i].loading=false;crate::PostMessageW(app().main,0x8003,0,0);return;}
            if !ok{crate::close_content(i);return;}
        }
    }
    let allowed=read && valid && app().tabs[i].http.starting(url,id,redirect!=0);
    if !allowed {
        let mut canceled=0;
        let ok=call!(args,8,fn(i32),1)>=0 && call!(args,7,fn(*mut i32),&mut canceled)>=0 && canceled!=0;app().tabs[i].loading=false;
        security_check("public-http-cancel",ok);
        if !ok{crate::close_content(i);return;}
        if i==app().active{crate::SetWindowTextW(app().edit,crate::webview::wide(&app().tabs[i].url).as_ptr());}
        crate::PostMessageW(app().main,0x8003,0,0);
    }
}}
pub unsafe fn completed(i:usize,args:Obj,id:u64){unsafe{
    let(mut success,mut status)=(0,0);
    let read=call!(args,3,fn(*mut i32),&mut success)>=0 && call!(args,4,fn(*mut i32),&mut status)>=0;
    let tab=&mut app().tabs[i];
    // 9: connection aborted, before any part of the new page arrived.
    if read && success==0 && status==9 && crate::ws_shield::holding() && tab.http.plain==Some(id) && tab.document!=id {
        let url=tab.http.upgrade.take().map_or_else(||tab.top.clone(),|u|u.from);
        crate::ws_shield::dropped(tab.id,id,url);return;
    }
    if read && app().tabs[i].http.completed(id,success!=0,status==14 && !app().tabs[i].certificate_error){security_check("https-failed-http-held",true);crate::PostMessageW(app().main,0x8003,0,0);}
}}
pub unsafe fn tick(){unsafe{
    for i in 0..app().tabs.len(){
        if app().tabs[i].http.upgrade.as_ref().is_some_and(|u|!u.committed && u.started.elapsed()>=Duration::from_secs(5)){
            let u=app().tabs[i].http.upgrade.take().unwrap();
            app().tabs[i].http.blocked=Some(u.from);app().tabs[i].loading=false;
            security_check("https-timeout-http-held",true);
            call!(app().tabs[i].core,43,fn());crate::PostMessageW(app().main,0x8003,0,0);
        }
    }
    if !app().tabs.iter().any(|t|t.http.upgrade.as_ref().is_some_and(|u|!u.committed)){crate::KillTimer(app().main,3);}
}}

#[cfg(test)]mod tests {
    use super::*;
    #[test]fn public_and_local_boundaries(){
        for u in ["http://localhost/","http://x.localhost./","http://127.0.0.2/","http://10.0.0.1/","http://172.16.0.1/","http://192.168.0.1/","http://169.254.1.1/","http://[::1]/","http://[fc00::1]/","http://[fe80::1]/","http://[::ffff:192.168.1.2]/"]{assert!(!public_http(u,&[]),"{u}");}
        for u in ["http://example.test/","http://localhost.evil.test/","http://172.32.0.1/","http://192.169.1.1/","http://[2001:db8::1]/"]{assert!(public_http(u,&[]),"{u}");}
    }
    #[test]fn https_preserves_target_and_nondefault_port(){
        assert_eq!(https("http://Example.test:80/a?token=x#frag").as_deref(),Some("https://example.test/a?token=x#frag"));
        assert_eq!(https("http://example.test:8080/a").as_deref(),Some("https://example.test:8080/a"));
        for u in ["http://a@b/","http://a\\b/","http://a:bad/","http://a/\n"]{assert!(https(u).is_none());}
    }
    #[test]fn unknown_method_navigation_is_never_upgraded_or_replayed(){
        let mut s=State::default();assert!(!s.starting("http://example.test/form",1,false));
        assert!(s.upgrade.is_none());assert_eq!(s.blocked.as_deref(),Some("http://example.test/form"));
        assert!(s.allow("http://example.test/form"));assert!(s.starting("http://example.test/other",2,false));
        assert!(!s.starting("http://example.test:81/other",3,false));
        assert!(!State::default().starting("http://example.test/",1,false));
    }
    #[test]fn upgrade_redirect_failure_stop_and_stale_completion(){
        let mut s=State::default();let target=s.prepare("http://example.test/");assert!(s.starting(&target,1,false));
        assert!(!s.completed(0,false,false));assert!(s.upgrade.is_some());
        assert!(!s.starting("http://example.test/redirect",1,true));assert!(s.upgrade.is_none());
        let target=s.prepare("http://example.test/");s.starting(&target,2,false);assert!(s.completed(2,false,false));assert!(s.blocked.is_some());
        let target=s.prepare("http://example.test/");s.starting(&target,3,false);assert!(!s.completed(3,false,true));assert!(s.blocked.is_none());
        let target=s.prepare("http://example.test/");s.starting(&target,4,false);s.starting("https://other.test/",5,false);assert!(!s.completed(4,false,false));
    }
    #[test]fn successful_https_redirect_never_creates_an_http_exception_or_warning(){
        let mut s=State::default();let target=s.prepare("http://example.test/path");
        assert!(s.starting(&target,1,false));assert!(s.starting("https://other.test/path",1,true));
        assert!(!s.completed(1,true,false));assert!(s.upgrade.is_none());assert!(s.blocked.is_none());assert!(s.allowed.is_empty());
    }
    #[test]fn exceptions_are_exact_bounded_and_tab_lifetime_only(){
        let mut s=State::default();assert!(s.allow("http://EXAMPLE.test:80/a"));assert!(!public_http("http://example.test/b",&s.allowed));
        assert!(public_http("http://child.example.test/b",&s.allowed));assert!(public_http("http://example.test:81/b",&s.allowed));
        for n in 1..128{assert!(s.allow(&format!("http://site{n}.test/")));}assert!(!s.allow("http://overflow.test/"));
        assert!(State::default().allowed.is_empty());
    }
    #[test]fn document_guard_rejects_ambiguous_http_and_keeps_other_resources_out_of_scope(){
        for u in ["http://a@b.test/","http://a.test:bad/","HTTP://a.test/"]{assert!(block_document(u,&[]));}
        assert!(!block_document("http://127.0.0.1/",&[]));
        assert!(!block_document("https://example.test/",&[]));
    }
}
