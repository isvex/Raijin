// Serialized native save prompts run outside WebView event callbacks. The runtime
// start stays deferred until accepted handlers are attached, or cancellation completes.
use crate::{app,webview::{self,call,wide,Obj}};
use std::{collections::VecDeque,path::Path,ptr::null_mut};
pub const MESSAGE:u32=0x8014;
struct Pending{tab:u64,controller:Obj,args:Obj,op:Obj,deferral:Obj,accepted:bool}
impl Drop for Pending{fn drop(&mut self){unsafe{
    if !self.accepted{call!(self.args,5,fn(i32),1);}
    call!(self.deferral,3,fn());
    for obj in [self.op,self.args,self.deferral,self.controller]{if !obj.is_null(){webview::release(obj);}}
}}}
struct Queue{pending:VecDeque<Pending>,active:Option<Pending>,choosing:bool,stopped:bool,note:bool}
static mut QUEUE:Queue=Queue{pending:VecDeque::new(),active:None,choosing:false,stopped:false,note:false};
fn queue()->&'static mut Queue{unsafe{&mut *(&raw mut QUEUE)}}
pub fn active_for(tab:u64)->bool{queue().active.as_ref().is_some_and(|p|p.tab==tab)||queue().pending.iter().any(|p|p.tab==tab)}
pub fn choosing()->bool{queue().choosing}
unsafe fn post(){unsafe{crate::PostMessageW(app().main,MESSAGE,0,0);}}
pub unsafe fn failed(){unsafe{queue().note=true;post();}}
// false means the caller still owns the operation (no picker requested).
// true consumes that reference on every path, including failure.
pub unsafe fn defer(tab:u64,args:Obj,op:Obj)->bool{unsafe{
    let test_prompt=std::env::args().any(|v|v=="--test-download-save-dialog");
    if !app().settings.value.ask_where_to_save||(app().test_open_file&&!test_prompt){return false;}
    let controller=crate::downloads::source_controller(tab).unwrap_or(null_mut());
    let mut deferral=null_mut();
    if controller.is_null()||queue().stopped||queue().pending.len()>=16||call!(args,10,fn(*mut Obj),&mut deferral)<0||deferral.is_null(){
        call!(args,5,fn(i32),1);webview::release(op);if !deferral.is_null(){call!(deferral,3,fn());webview::release(deferral);}failed();return true;
    }
    webview::add_ref(args);webview::add_ref(controller);
    queue().pending.push_back(Pending{tab,controller,args,op,deferral,accepted:false});post();true
}}
fn valid(tab:u64,controller:Obj)->bool{!queue().stopped&&crate::downloads::source_controller(tab)==Some(controller)}
pub fn snapshot()->String{let q=queue();format!("choosing={};queued={};active={};sourcePresent={}\n",q.choosing,q.pending.len(),q.active.is_some(),q.active.as_ref().is_some_and(|p|crate::tab_index(p.tab).is_some_and(|i|app().tabs[i].controller==p.controller)))}
pub unsafe fn choose(){unsafe{
    if queue().choosing||queue().stopped{return;}
    if queue().pending.is_empty(){if std::mem::take(&mut queue().note){queue().choosing=true;crate::MessageBoxW(app().main,wide("The download could not start. Please try again.").as_ptr(),wide("Raijin downloads").as_ptr(),0x30);queue().choosing=false;post();}return;}
    queue().active=queue().pending.pop_front();
    let source=queue().active.as_ref().map(|p|(p.tab,p.controller));
    if !source.is_some_and(|(tab,controller)|valid(tab,controller)){drop(queue().active.take());crate::downloads::release_retained();post();return;}
    let args=queue().active.as_ref().unwrap().args;let mut result=null_mut();let result_ok=call!(args,6,fn(*mut *mut u16),&mut result)>=0;let current=webview::take_string(result);
    if !result_ok{drop(queue().active.take());crate::downloads::release_retained();failed();return;}
    let name=suggested_name(&current);
    let folder=app().settings.value.last_download_folder.clone();
    let initial=if !folder.is_empty()&&Path::new(&folder).is_dir(){Some(Path::new(&folder))}else{Path::new(&current).parent().filter(|p|p.is_dir())};
    crate::popups::close();crate::downloads::hide();queue().choosing=true;
    let chosen=crate::file_picker::choose(crate::file_picker::Request {
        kind:crate::file_picker::Kind::Download, title:"Save download", name:&name,
        filters:&[("All files","*.*")], extension:"", initial,
    });
    queue().choosing=false;
    let chosen=match chosen{Ok(path)=>path,Err(())=>{failed();None}};
    if let Some(mut pending)=queue().active.take(){
        if valid(pending.tab,pending.controller){if let Some(path)=chosen{
            if call!(pending.args,7,fn(*const u16),wide(&path.to_string_lossy()).as_ptr())>=0{
                if let Some(parent)=path.parent(){let folder=parent.to_string_lossy().into_owned();crate::set_layout(|v|v.last_download_folder=folder);}
                // The operation remains owned by Pending until registration succeeds.
                if crate::downloads::accept_start(pending.tab,pending.op){pending.op=null_mut();pending.accepted=true;}else{failed();}
            }else{failed();}
        }}drop(pending);
    }
    crate::downloads::release_retained();post();
}}
pub unsafe fn shutdown(){unsafe{queue().stopped=true;drop(queue().active.take());queue().pending.clear();queue().note=false;crate::file_picker::cancel_download();}}
pub(crate) fn suggested_name(path:&str)->String{
    let name=path.rsplit(['\\','/']).next().unwrap_or("");
    let text:String=name.chars().filter(|c|!c.is_control()&&!matches!(c,'<'|'>'|':'|'"'|'/'|'\\'|'|'|'?'|'*'|'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')).collect();
    let text=text.trim().trim_end_matches('.');let mut out=String::new();let mut units=0;
    for c in text.chars(){units+=c.len_utf16();if units>180{break;}out.push(c);}
    if out.is_empty(){"download".into()}else{out}
}
#[cfg(test)]mod tests{use super::*;
    #[test]fn suggested_download_name_is_bounded_and_inert(){
        assert_eq!(suggested_name(r"C:\folder\evil<>:\name?.txt"),"name.txt");
        assert_eq!(suggested_name("/tmp/\u{202e}report\n.pdf... "),"report.pdf");
        assert_eq!(suggested_name("..."),"download");
        let name=suggested_name(&"😀".repeat(100));assert_eq!(name.encode_utf16().count(),180);assert_eq!(name.chars().count(),90);
    }
}
