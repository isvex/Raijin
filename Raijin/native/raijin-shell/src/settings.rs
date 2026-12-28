// Native privacy controls for the implemented subset. OS controls, no page bridge.
use crate::win32::{IsDialogMessageW, Msg};
use crate::{app,permissions,navigation,preferences,profiles,webview::{Obj,wide}};
use std::ptr::{null,null_mut};
#[derive(Clone,Copy,PartialEq)] pub enum Page{Settings,Privacy}
pub struct Dialog{pub kind:Page,pub window:Obj,pub tab:u64,pub view:crate::internal_pages::View,origin:Option<String>}
#[link(name="user32")]unsafe extern "system"{
    fn CreateDialogIndirectParamW(instance:Obj,template:*const u32,owner:Obj,proc_:unsafe extern "system" fn(Obj,u32,usize,isize)->isize,param:isize)->Obj;
    fn CheckDlgButton(dialog:Obj,id:i32,checked:u32)->i32;
    fn IsDlgButtonChecked(dialog:Obj,id:i32)->u32;
    fn GetDlgItem(dialog:Obj,id:i32)->Obj;
    fn EnableWindow(window:Obj,enabled:i32)->i32;
    fn GetDlgCtrlID(window:Obj)->i32;
}
#[link(name="kernel32")]unsafe extern "system"{fn LoadLibraryExW(name:*const u16,file:Obj,flags:u32)->Obj;fn FreeLibrary(module:Obj)->i32;}
pub(crate) unsafe fn classic_checkbox(window:Obj){unsafe{set_theme(window,"");}}
// SetWindowTheme with a Windows visual-style name ("" = classic); does nothing when uxtheme is unavailable.
pub(crate) unsafe fn set_theme(window:Obj,name:&str){unsafe{
    type Theme=unsafe extern "system" fn(Obj,*const u16,*const u16)->i32;
    static mut THEME:Option<Theme>=None;
    if (*(&raw const THEME)).is_none(){
        // The bundled GNU linker has no uxtheme import library. Resolve only
        // from System32, never the working/application/download directory.
        let module=LoadLibraryExW(wide("uxtheme.dll").as_ptr(),null_mut(),0x800);
        if module.is_null(){return;}let proc=crate::GetProcAddress(module,b"SetWindowTheme\0".as_ptr());
        if proc.is_null(){FreeLibrary(module);return;}THEME=Some(std::mem::transmute(proc));
    }
    let empty=wide("");if let Some(theme)=*(&raw const THEME){theme(window,wide(name).as_ptr(),if name.is_empty(){empty.as_ptr()}else{null()});}
}}
pub const THEME_IDS:[i32;10]=[112,113,114,117,118,133,134,135,136,137]; // Theme radios in NAMES order
// Added store themes (themes.rs): up to eight more cards in the same radio group, shown when used, and a Remove button.
pub const ADDED_IDS:[i32;8]=[760,761,762,763,764,765,766,767];pub const REMOVE_THEME:i32=768;
static mut ADDED:Vec<crate::themes::Theme>=Vec::new();
pub fn added()->&'static [crate::themes::Theme]{unsafe{&*(&raw const ADDED)}}
/// Every theme card on the page: the built-in ones, then the added ones in use.
pub fn card_ids()->Vec<i32>{THEME_IDS.iter().copied().chain(ADDED_IDS.iter().copied().take(added().len())).collect()}
/// The Remove button shows while an added theme is in use (normal windows only: removing changes the profile).
pub fn remove_shown()->bool{crate::theme::imported().is_some()&&!app().preferences.private}
// Brings the added cards and the checks up to date: names, visibility, which card is chosen, and the Remove button.
unsafe fn sync_added(window:Obj){unsafe{
    *(&raw mut ADDED)=crate::themes::list(&app().data);let active=crate::theme::imported();let v=&app().settings.value;
    for (i,id) in THEME_IDS.iter().enumerate(){CheckDlgButton(window,*id,(active.is_none()&&v.theme==i) as u32);}
    for (i,id) in ADDED_IDS.iter().enumerate(){let h=GetDlgItem(window,*id);
        if let Some(t)=added().get(i){crate::SetWindowTextW(h,wide(&format!("{} theme: added from {}",t.name,t.source)).as_ptr());crate::ui::style_theme_card(h,100+i);CheckDlgButton(window,*id,active.as_ref().is_some_and(|a|a.id==t.id) as u32);crate::ShowWindow(h,5);}
        else{CheckDlgButton(window,*id,0);crate::ShowWindow(h,0);}}
    crate::ShowWindow(GetDlgItem(window,REMOVE_THEME),if remove_shown(){5}else{0});
}}
/// After a theme was added or removed elsewhere: the open Settings page shows the change.
pub unsafe fn themes_changed(){unsafe{if let Some(d)=app().settings_ui.as_ref()&&!d.window.is_null()&&d.kind!=Page::Privacy{let w=d.window;sync_added(w);crate::internal_pages::resize();crate::internal_pages::redraw_all();}}}
unsafe fn added_chosen(id:i32){unsafe{
    let Some(t)=ADDED_IDS.iter().position(|i|*i==id).and_then(|i|added().get(i)).map(|t|t.id.clone())else{return};
    crate::use_imported_theme(Some(&t));themes_changed();
}}
unsafe fn remove_added(){unsafe{
    let Some(t)=crate::theme::imported()else{return};if app().preferences.private{return;}
    let ask=format!("Remove the theme \u{201C}{}\u{201D}? Raijin goes back to your built-in theme; you can add it again from {}.",t.name,t.source);
    if crate::MessageBoxW(app().main,wide(&ask).as_ptr(),wide("Remove theme").as_ptr(),0x24)!=6{return;}
    if let Err(e)=crate::themes::remove(&app().data,&t.id){crate::error(&e);}
    crate::use_imported_theme(None);themes_changed();
}}
// Settings > Appearance card for an added theme: its own miniature, name and where it came from.
pub(crate) unsafe fn paint_added_card(dc:Obj,w:i32,h:i32,slot:usize,selected:bool,hot:bool,focus:bool,s:f32){unsafe{
    let Some(t)=added().get(slot)else{return};
    paint_card(dc,w,h,|dc,r|crate::welcome::draw_preview_colors(dc,r,crate::theme::imported_preview(t),s),&t.name,&format!("Added from {}",t.source),selected,hot,focus,s);
}}
const BOOLS:[&str;7]=["Save passwords","Autofill addresses and payment details","Strict tracking prevention","Online reputation checks","Use HTTPS automatically","Block notifications without a click","Remove known tracking parameters"];
const DESCS:[i32;28]=[744,747,797,302,305,312,332,335,214,342,344,361,364,371,711,713,715,717,719,721,723,725,727,731,733,735,737,739]; // Muted one-line help under each row label
// Title and help of the switch rows in Appearance, Privacy & security and Passwords (712/713, "Darken this site", depend on the site).
const ROW_TEXT:&[(i32,&str)]=&[
    (710,"Website dark mode"),(711,"Darken light websites. Ctrl+Shift+D or the moon button switches it; the mode below decides when."),
    (714,"Strict tracking prevention"),(715,"Blocks more trackers, but can disrupt sign-ins, embeds and payments. Private windows always use it."),
    (716,"Online reputation checks"),(717,"Warns you about dangerous sites and downloads. The addresses are checked online by the service named under About Raijin. Off by default."),
    (718,"Use HTTPS automatically"),(719,"Opens the secure version of a site whenever it has one."),
    (720,"Block notifications without a click"),(721,"Sites can ask to show notifications only after you click on the page."),
    (722,"Remove known tracking parameters"),(723,"Strips tracking codes such as utm_ from the links you open."),
    (724,"Save passwords"),(725,"Offer to save sign-ins in your Raijin profile. Private windows never save them."),
    (726,"Autofill addresses and payment details"),(727,"Fill in saved form details for you. Private windows never autofill."),
    (730,"Block camera"),(731,"Stops this site from using your camera."),(732,"Block microphone"),(733,"Stops this site from using your microphone."),
    (734,"Block location"),(735,"Stops this site from asking where you are."),(736,"Block notifications"),(737,"Stops this site from asking to show notifications."),
    (738,"Block clipboard reads"),(739,"Stops this site from reading what you copied."),
];
// The switches those rows control (the existing check boxes, drawn as switches; Apply still saves them).
pub const ROW_SWITCHES:[i32;14]=[107,108,102,103,104,105,106,100,101,120,121,122,123,124];
const PERMISSIONS:[(i32,&str);5]=[(2,"Block camera"),(1,"Block microphone"),(3,"Block location"),(4,"Block notifications"),(6,"Block clipboard reads")];
pub fn visible()->bool{app().settings_ui.as_ref().is_some_and(|d|crate::tab_index(d.tab)==Some(app().active))}
pub unsafe fn focus_page(){unsafe{if visible() && crate::GetForegroundWindow()==app().main{crate::SetFocus(app().settings_ui.as_ref().unwrap().view.viewport);}}}
pub unsafe fn dialog_message(msg:&mut Msg)->bool{unsafe{
    if !visible(){return false;}let d=app().settings_ui.as_ref().unwrap().window;let m=&*(msg as *const crate::Msg);
    let viewport=app().settings_ui.as_ref().unwrap().view.viewport;
    if m.message==0x100 && m.wparam==9 && crate::GetKeyState(0x11)>=0 && (m.hwnd==app().main || m.hwnd==viewport || m.hwnd==d){crate::internal_pages::focus_first(crate::GetKeyState(0x10)<0);return true;}
    if m.hwnd!=d && m.hwnd!=viewport && m.hwnd!=app().main && crate::internal_pages::IsChild(d,m.hwnd)==0{return false;}
    if m.message==0x100 && crate::GetKeyState(0x11)>=0 && ![91,116,130,131,365,501,514,530,532,crate::internal_pages::SEARCH_ID].iter().any(|id|m.hwnd==GetDlgItem(d,*id)) && crate::internal_pages::page_key(m.wparam){return true;}
    if m.message==0x100 && m.wparam==0x46 && crate::GetKeyState(0x11)<0 && crate::GetKeyState(0x10)>=0 && !crate::typed_with_altgr(true) && !privacy_page() && crate::internal_pages::focus_search(){return true;} // Ctrl+F: search settings
    if m.message==0x100 && !privacy_page() && consumed(m.hwnd,m.wparam,msg as *mut Msg as isize){return true;}
    if (m.message==0x100 || m.message==0x104) && (crate::GetKeyState(0x11)<0 || m.message==0x104 || m.wparam==0x74){
        if crate::shortcut(m.wparam as u32,crate::GetKeyState(0x11)<0,crate::GetKeyState(0x10)<0,m.message==0x104){return true;}
    }
    let focused=crate::GetFocus();let handled=IsDialogMessageW(d,msg)!=0;
    if handled && crate::GetFocus()!=focused{crate::internal_pages::ensure_focus();}handled
}}
// Enter and Esc on the Settings page. The page is a Windows dialog whose hidden Close button answered Enter, so Enter in the search box, in a schedule
// time or on a switch closed the whole page. A push button, an open drop-down list and the read-only text keep the key.
unsafe fn consumed(h:Obj,key:usize,msg:isize)->bool{unsafe{
    let id=GetDlgCtrlID(h);
    if key==0x1B{if id!=crate::internal_pages::SEARCH_ID||crate::SendMessageW(h,0x000E,0,0)==0{return false;}crate::SetWindowTextW(h,wide("").as_ptr());return true;} // Esc empties the search first
    if key!=0x0D||crate::SendMessageW(h,0x0087,0x0D,msg)&(0x4|0x10|0x20)!=0{return false;} // WM_GETDLGCODE: WANTMESSAGE, a push button
    match id{130|131=>apply_with(false,Some(id)),crate::internal_pages::SEARCH_ID=>crate::internal_pages::search(),_=>{crate::internal_pages::category_command(id);}}
    true
}}
fn site_help(origin:Option<&str>)->String{origin.map_or_else(||"Open a secure website first, then choose here.".into(),|o|format!("{o}: turn off to show it in its own colors."))}
// The two times only apply to the Scheduled mode; they are greyed in the others.
unsafe fn schedule_fields(window:Obj,mode:usize){unsafe{for id in [130,131]{EnableWindow(GetDlgItem(window,id),(mode==3) as i32);}}}
pub unsafe fn detach(){let old=app().settings_ui.take();drop(old);app().settings_parked.clear();}
pub unsafe fn detach_tab(tab:u64){if app().settings_ui.as_ref().is_some_and(|d|d.tab==tab){drop(app().settings_ui.take());}else if let Some(i)=app().settings_parked.iter().position(|d|d.tab==tab){drop(app().settings_parked.remove(i));}}
pub unsafe fn activate_tab(tab:u64){unsafe{
    if let Some(i)=app().settings_parked.iter().position(|d|d.tab==tab){hide();let next=app().settings_parked.remove(i);if let Some(old)=app().settings_ui.replace(next){app().settings_parked.push(old);}}
    if app().settings_ui.as_ref().is_some_and(|d|d.tab==tab){
        let d=app().settings_ui.as_mut().unwrap();d.view.retheme();let (kind,w)=(d.kind,d.window);
        if kind==Page::Privacy{privacy_refresh(w);}else{sync_saved(w);update_status();}
    }
}}
// Every control of the Settings page as it is saved now. The same choices can be changed elsewhere while the page is open (Ctrl+Shift+D, the
// moon panel, the tab layout menu, site permissions, the passwords dialog, another page), and the page must show those, not its first values.
unsafe fn sync_saved(w:Obj){unsafe{
    let v=&app().settings.value;let p=app().preferences;let origin=app().settings_ui.as_ref().filter(|d|d.window==w).and_then(|d|d.origin.clone());
    let check=|id:i32,on:bool|if (IsDlgButtonChecked(w,id)==1)!=on{CheckDlgButton(w,id,on as u32);};
    let pick=|id:i32,index:usize|if crate::SendMessageW(GetDlgItem(w,id),0x147,0,0)!=index as isize{crate::SendMessageW(GetDlgItem(w,id),0x14E,index,0);};
    for (id,on) in [(100,p.save_passwords&&!p.private),(101,p.autofill&&!p.private),(102,p.private||v.profile.strict),(103,v.profile.online_reputation),(104,v.https_first),(105,v.quiet_notifications),(106,v.remove_tracking),
        (107,v.darkening()),(108,origin.as_ref().is_some_and(|o|!v.dark_exceptions.contains(o))),(110,v.vertical_tabs),(111,v.restore_session&&!p.private),(745,v.bookmarks_bar),(748,v.search_button),(798,v.slim_sidebar)]{check(id,on);}
    for (i,(kind,_)) in PERMISSIONS.iter().enumerate(){check(120+i as i32,origin.as_ref().is_some_and(|o|v.blocked(o,*kind)));}
    pick(116,v.website_mode);pick(303,!v.vertical_tabs as usize);pick(306,v.search_engine);schedule_fields(w,v.website_mode);
    for (id,t) in [(130,v.dark_from),(131,v.light_from)]{let h=GetDlgItem(w,id);if crate::GetFocus()!=h{crate::SetWindowTextW(h,wide(&crate::preferences::format_time(t)).as_ptr());}} // a time being typed stays
    sync_added(w);sync_tab_options(w);
}}
// A setting was saved outside the Settings page while the page may be on screen.
pub unsafe fn saved_elsewhere(){unsafe{if visible()&&let Some((kind,w))=app().settings_ui.as_ref().map(|d|(d.kind,d.window))&&!w.is_null(){if kind==Page::Privacy{privacy_refresh(w);}else{sync_saved(w);}}}}
pub fn privacy_page()->bool{app().settings_ui.as_ref().is_some_and(|d|d.kind==Page::Privacy)}
pub unsafe fn hide(){unsafe{if let Some(d)=&app().settings_ui{
    let focused=crate::GetFocus();if crate::GetForegroundWindow()==app().main && (focused==d.view.viewport || crate::internal_pages::IsChild(d.window,focused)!=0){crate::SetFocus(app().edit);}
    crate::ShowWindow(d.view.viewport,0);
}}}
pub unsafe fn close(){unsafe{if let Some(id)=app().settings_ui.as_ref().map(|d|d.tab){if let Some(i)=crate::tab_index(id){crate::close_tab(i);}}}}
pub unsafe fn show(){unsafe{show_kind(Page::Settings);}}
pub unsafe fn show_privacy(){unsafe{
    let source=app().tabs.get(app().active).filter(|t|!t.internal).map(|t|permissions::origin(&t.url).filter(|o|preferences::valid_origin(o)));
    show_kind(Page::Privacy);
    if let Some(origin)=source{if let Some(d)=app().settings_ui.as_mut(){d.origin=origin;let w=d.window;privacy_refresh(w);}}
}}
unsafe fn show_kind(kind:Page){unsafe{
    let existing=app().settings_ui.as_ref().filter(|d|d.kind==kind).map(|d|d.tab).or_else(||app().settings_parked.iter().find(|d|d.kind==kind).map(|d|d.tab));
    if let Some(i)=existing.and_then(crate::tab_index){activate_tab(app().tabs[i].id);crate::select(i);return;}
    hide();if let Some(old)=app().settings_ui.take(){app().settings_parked.push(old);}
    permissions::finish(false);navigation::dismiss();
    let origin=app().tabs.get(app().active).and_then(|t|permissions::origin(&t.url)).filter(|o|preferences::valid_origin(o));
    crate::fullscreen::end_page_unless(0);if app().active<app().tabs.len(){crate::set_visible(app().active,false);}
    app().next+=1;let tab=app().next;let mut page=crate::Tab::new(tab,None);page.internal=true;page.title=if kind==Page::Privacy{"Privacy & security"}else{"Settings"}.into();page.url=if kind==Page::Privacy{"raijin://privacy"}else{"raijin://settings"}.into();app().tabs.push(page);app().active=app().tabs.len()-1;
    let Some(view)=crate::internal_pages::View::new()else{crate::close_tab(app().active);return;};let parent=view.viewport;
    let template=if kind==Page::Privacy{privacy_template()}else{template(origin.as_deref(),app().preferences.private,app().settings.value.blocked.len())};
    app().settings_ui=Some(Dialog{kind,window:null_mut(),tab,view,origin});
    let window=CreateDialogIndirectParamW(crate::GetModuleHandleW(null()),template.as_ptr(),parent,proc_,0);
    if let Some(d)=app().settings_ui.as_mut(){d.window=window;}else{if !window.is_null(){crate::DestroyWindow(window);}return;}
    if window.is_null(){close();return;}
    if kind==Page::Privacy{privacy_initialize(window);return;}
    crate::internal_pages::create_categories(window);
    let v=&app().settings.value;let p=app().preferences;let origin=app().settings_ui.as_ref().unwrap().origin.clone();
    for (i,checked) in [p.save_passwords && !p.private,p.autofill && !p.private,p.strict || p.private,p.online_reputation,v.https_first,v.quiet_notifications,v.remove_tracking].into_iter().enumerate(){CheckDlgButton(window,100+i as i32,checked as u32);}
    if p.private{for id in [100,101,102]{EnableWindow(GetDlgItem(window,id),0);}}
    for (i,id) in THEME_IDS.iter().enumerate(){CheckDlgButton(window,*id,(v.theme==i) as u32);}CheckDlgButton(window,110,v.vertical_tabs as u32);CheckDlgButton(window,111,(v.restore_session && !p.private) as u32);if p.private{EnableWindow(GetDlgItem(window,111),0);}CheckDlgButton(window,107,v.darkening() as u32);for label in crate::preferences::WEBSITE_MODE_LABELS{crate::SendMessageW(GetDlgItem(window,116),0x143,0,wide(label).as_ptr() as isize);}crate::SendMessageW(GetDlgItem(window,116),0x14E,v.website_mode,0);for (id,t) in [(130,v.dark_from),(131,v.light_from)]{crate::SendMessageW(GetDlgItem(window,id),0xC5,5,0);crate::SetWindowTextW(GetDlgItem(window,id),wide(&crate::preferences::format_time(t)).as_ptr());}CheckDlgButton(window,108,origin.as_ref().is_some_and(|o|!v.dark_exceptions.iter().any(|e|e==o)) as u32);schedule_fields(window,v.website_mode);if origin.is_none(){EnableWindow(GetDlgItem(window,108),0);}
    for (i,(kind,_)) in PERMISSIONS.iter().enumerate(){let checked=origin.as_ref().is_some_and(|o|v.blocked(o,*kind));CheckDlgButton(window,120+i as i32,checked as u32);if origin.is_none(){EnableWindow(GetDlgItem(window,120+i as i32),0);}}
    for id in (100..109).chain([110,111]).chain(THEME_IDS).chain(120..125){classic_checkbox(GetDlgItem(window,id));}
    crate::ui::style(window); update_status();
    // The WPF rows: Tab layout and Search engine drop-downs, the restore switch; the old duplicates stay hidden for Apply.
    for (id,items,current) in [(303,vec!["Vertical tabs","Horizontal tabs"],if v.vertical_tabs{0}else{1}),(306,preferences::SEARCH_ENGINES.to_vec(),v.search_engine)]{
        for label in items{crate::SendMessageW(GetDlgItem(window,id),0x143,0,wide(label).as_ptr() as isize);}crate::SendMessageW(GetDlgItem(window,id),0x14E,current,0);
    }
    for id in [313,216,362,372,745,748,798].into_iter().chain(ROW_SWITCHES){crate::ui::style_switch(GetDlgItem(window,id));}
    for id in [714,715,1,2,90]{crate::ShowWindow(GetDlgItem(window,id),0);}
    CheckDlgButton(window,745,v.bookmarks_bar as u32);
    CheckDlgButton(window,748,v.search_button as u32);CheckDlgButton(window,798,v.slim_sidebar as u32);
    for (i,id) in THEME_IDS.iter().enumerate(){crate::ui::style_theme_card(GetDlgItem(window,*id),i);}
    sync_added(window);
    sync_tab_options(window);if p.private{EnableWindow(GetDlgItem(window,313),0);}
    for id in [110,111]{crate::ShowWindow(GetDlgItem(window,id),0);EnableWindow(GetDlgItem(window,id),0);}
    crate::SetWindowTextW(app().edit,wide("raijin://settings").as_ptr());crate::layout();crate::ShowWindow(window,1);crate::update_title();crate::tabs::reveal(app().active); // Arranged before it is shown: no flash of stacked controls
    crate::SetFocus(GetDlgItem(window,102));crate::internal_pages::ensure_focus();
    crate::internal_pages::scroll_to(0); // The page opens at its title and tiles, as WPF's does
}}
unsafe fn sync_tab_options(window:Obj){unsafe{
    let v=&app().settings.value;
    for (id,on) in [(313,v.restore_session&&!app().preferences.private),(362,v.sleep_tabs),(372,v.ask_where_to_save)]{CheckDlgButton(window,id,on as u32);}
    let combo=GetDlgItem(window,365);EnableWindow(combo,v.sleep_tabs as i32);
    let at=crate::SendMessageW(combo,0x147,0,0);if at>=0&&crate::SendMessageW(combo,0x150,at as usize,0)==v.sleep_after_minutes as isize{return;} // already shown
    crate::SendMessageW(combo,0x14B,0,0);
    let mut delays=vec![1,5,10,15,30,60,120,v.sleep_after_minutes];delays.sort_unstable();delays.dedup();
    for value in delays{let label=if value==1{"1 minute".into()}else{format!("{value} minutes")};let index=crate::SendMessageW(combo,0x143,0,wide(&label).as_ptr() as isize);if index>=0{crate::SendMessageW(combo,0x151,index as usize,value as isize);if value==v.sleep_after_minutes{crate::SendMessageW(combo,0x14E,index as usize,0);}}}
}}
// Website appearance as the WPF panel's Apply: the mode list decides (the switch only moves the list); a schedule needs two
// different HH:mm times, which are kept whenever valid even if another mode is chosen.
unsafe fn appearance(window:Obj,value:&mut preferences::Values)->Result<(),&'static str>{unsafe{
    let mode=crate::SendMessageW(GetDlgItem(window,116),0x147,0,0);if !(0..5).contains(&mode){return Err("Choose a website appearance.");}
    let time=|id|{let mut b=[0u16;8];let n=crate::GetWindowTextW(GetDlgItem(window,id),b.as_mut_ptr(),8).max(0) as usize;preferences::parse_time(String::from_utf16_lossy(&b[..n]).trim())};
    let schedule=time(130).zip(time(131)).filter(|(a,b)|a!=b);
    if mode==3 && schedule.is_none(){return Err("Use two different times in HH:mm format, such as 20:00 and 07:00.");}
    value.website_mode=mode as usize;if let Some((from,to))=schedule{value.dark_from=from;value.light_from=to;}Ok(())
}}
// A browser theme takes effect the moment it is picked (WPF's Browser theme does too), saved like the other immediate rows;
// Apply still carries every other choice on this page. The Settings page repaints in the new colours at once.
// Settings > Appearance theme card, as the Welcome's: the theme's miniature, its name and one line, a check on the chosen one.
pub(crate) unsafe fn paint_theme_card(dc:Obj,w:i32,h:i32,theme:usize,selected:bool,hot:bool,focus:bool,s:f32){unsafe{
    paint_card(dc,w,h,|dc,r|crate::welcome::draw_theme_preview(dc,r,theme,if h<(90.0*s).round() as i32{s*0.5}else{s}),crate::theme::NAMES[theme],crate::theme::DESCRIPTIONS[theme],selected,hot,focus,s);
}}
unsafe fn paint_card(dc:Obj,w:i32,h:i32,preview:impl Fn(Obj,&crate::Rect),name:&str,description:&str,selected:bool,hot:bool,focus:bool,s:f32){unsafe{
    let px=|v:f32|(v*s).round() as i32;
    let compact = h < px(90.0);
    let edge=if selected||focus{(crate::theme::accent(),2.0*s)}else{(crate::theme::line(),1.0*s)};
    crate::ui::round_rect(dc,&crate::ui::Rect{left:0,top:0,right:w,bottom:h},12.0*s,Some(if hot&&!selected{crate::theme::hover()}else{crate::theme::surface()}),Some(edge));
    preview(dc,&crate::Rect{left:px(10.0),top:px(9.0),right:w-px(10.0),bottom:px(if compact {35.0} else {58.0})}); // A compact card shows the whole miniature at half size, so the accent is seen
    let text=|size:f32,weight:i32,color:u32,top:f32,height:f32,t:&str,icon:bool,r:Option<crate::Rect>|{
        let f=crate::ui::cached_font((size*s) as i32,weight,if icon{"Segoe Fluent Icons"}else{"Segoe UI"});let old=crate::SelectObject(dc,f);
        crate::SetBkMode(dc,1);crate::SetTextColor(dc,color);let mut r=r.unwrap_or(crate::Rect{left:px(14.0),top:px(top),right:w-px(14.0),bottom:px(top+height)});let t=wide(t);
        crate::DrawTextW(dc,t.as_ptr(),-1,&mut r,if icon{0x1|0x4|0x20}else{0x4|0x20|0x8000|0x800});crate::SelectObject(dc,old);
    };
    text(14.0,600,crate::theme::text(),if compact {36.0} else {62.0},21.0,name,false,None);
    text(12.0,400,crate::theme::muted(),if compact {54.0} else {83.0},17.0,description,false,None);
    if selected{let b=crate::Rect{left:w-px(39.0),top:px(14.0),right:w-px(16.0),bottom:px(37.0)};crate::ui::round_rect(dc,&crate::ui::Rect{left:b.left,top:b.top,right:b.right,bottom:b.bottom},12.0*s,Some(crate::theme::fill()),None);text(12.0,400,0xFFFFFF,0.0,0.0,"\u{E73E}",true,Some(b));}
}}
unsafe fn theme_chosen(id:i32){unsafe{
    let Some(t)=THEME_IDS.iter().position(|i|*i==id)else{return};
    crate::set_layout(|v|v.theme=t);crate::apply_theme();
    if let Some(d)=app().settings_ui.as_mut(){d.view.retheme();}
    themes_changed();
    crate::internal_pages::redraw_all();
}}
unsafe fn apply(){unsafe{apply_with(true,None);}}
// Every choice on the Settings page takes effect the moment it changes (owner, 2026-12-05: no Apply or Close buttons): the same save
// as Apply, but the page stays open. A rejected choice (an unfinished schedule time) shows its message and saves nothing.
// `only`: the control that changed. Nothing else is read from the page, so a choice made elsewhere meanwhile is never put back.
unsafe fn apply_with(close_page:bool,only:Option<i32>){unsafe{
    let Some(d)=app().settings_ui.as_ref()else{return;};let window=d.window;let origin=d.origin.clone();
    // A typed schedule time is kept even when leaving the box means leaving the tab or Raijin; every other change is a click on the shown page.
    let shown=visible()&&crate::GetForegroundWindow()==app().main;if !shown&&!matches!(only,Some(130|131)){return;}
    let mut value=app().settings.value.clone();let check=|id|IsDlgButtonChecked(window,id)==1;let on=|id:i32|only.is_none_or(|o|o==id);
    if on(100){value.profile.save_passwords=check(100);}if on(101){value.profile.autofill=check(101);}if on(102){value.profile.strict=check(102);}if on(103){value.profile.online_reputation=check(103);}
    if on(104){value.https_first=check(104);}if on(105){value.quiet_notifications=check(105);}if on(106){value.remove_tracking=check(106);}
    if only.is_none_or(|o|matches!(o,107|116|130|131)) && let Err(message)=appearance(window,&mut value){if shown{feedback(window,message);}return;}
    if only.is_none(){value.vertical_tabs=check(110);if let Some(t)=THEME_IDS.iter().position(|id|check(*id)){value.theme=t;}if !app().preferences.private{value.restore_session=check(111);}}
    if let Some(o)=origin.as_ref().filter(|_|on(108)){if let Err(message)=value.set_dark_exception(o,!check(108)){feedback(window,&message);return;}}
    if let Some(o)=origin{for (i,(kind,_)) in PERMISSIONS.iter().enumerate().filter(|(i,_)|on(120+*i as i32)){if let Err(message)=value.set_blocked(&o,*kind,check(120+i as i32)){feedback(window,&message);return;}}}
    if let Err(message)=app().settings.apply(value){feedback(window,&message);return;}
    permissions::finish(false);navigation::dismiss();app().preferences=app().settings.value.profile;
    // Apply to this process's existing controllers; fresh controllers use the
    // same snapshot. Another process cannot overwrite it without reloading.
    for i in 0..app().tabs.len(){let core=app().tabs[i].core;if !core.is_null(){if profiles::configure(core,app().preferences).is_none(){crate::close_content(i);}}}
    crate::dark::refresh_all();
    if !app().settings.value.restore_session && let Err(message) = app().session.clear_saved_tabs() {
        feedback(window, &message);
        return;
    }
    crate::save_session();
    crate::apply_theme();
    if close_page{close();crate::addressbar::hide();}else{clear_feedback();}crate::layout(); // A tab-layout change moves the page; layout() repaints the frame.
}}
// Raijin's own address-bar history (WebView2's internal history is separate). Takes effect at once; no Apply needed.
// The About card's update line and button, refreshed as a check or download progresses.
pub unsafe fn update_status(){unsafe{
    let Some(d)=app().settings_ui.as_ref() else{return;};if d.kind!=Page::Settings{return;}let w=d.window;if w.is_null(){return;}
    crate::SetWindowTextW(GetDlgItem(w,214),wide(&crate::appupdate::describe()).as_ptr());
    let (label,enabled)=crate::appupdate::button();
    crate::SetWindowTextW(GetDlgItem(w,215),wide(label).as_ptr());
    EnableWindow(GetDlgItem(w,215),enabled as i32);EnableWindow(GetDlgItem(w,216),(!app().preferences.private) as i32);
    crate::internal_pages::invalidate_update_track();
    CheckDlgButton(w,216,crate::appupdate::auto() as u32);
    let t=crate::appupdate::last_checked();let ago=crate::appupdate::now()-t;
    let when=if t<=0{"never".to_string()}else if ago<90{"just now".to_string()}else if ago<5400{format!("{} minutes ago",(ago/60).max(2))}else if ago<172800{format!("{} hours ago",ago/3600)}else{format!("{} days ago",ago/86400)};
    crate::SetWindowTextW(GetDlgItem(w,342),wide(&format!("Last successful check: {when}.")).as_ptr());
    // The engine row (approved previews 2a/2b): version, state and the button's job; a changed description is laid out again.
    let (engine,engine_desc,engine_button,engine_primary)=crate::engine_update::settings_row();
    let mut buf=[0u16;1024];let n=crate::GetWindowTextW(GetDlgItem(w,344),buf.as_mut_ptr(),1024).max(0) as usize;let moved=String::from_utf16_lossy(&buf[..n])!=engine_desc;
    crate::SetWindowTextW(GetDlgItem(w,343),wide(&engine).as_ptr());crate::SetWindowTextW(GetDlgItem(w,344),wide(engine_desc).as_ptr());crate::SetWindowTextW(GetDlgItem(w,345),wide(engine_button).as_ptr());
    crate::SendMessageW(GetDlgItem(w,345),0x00F4,engine_primary as usize,1); // BM_SETSTYLE: Restart now is the primary button
    if moved{crate::internal_pages::resize();}
}}
unsafe fn clear_history(){unsafe{
    let Some(window)=app().settings_ui.as_ref().map(|d|d.window)else{return;};app().history.clear();
    match app().history.save(){Ok(())=>feedback(window,"Address-bar history cleared."),Err(m)=>feedback(window,&m)}
}}
// A saved choice clears an earlier message (a rejected schedule time) instead of leaving it on the page.
unsafe fn clear_feedback(){unsafe{let Some(d)=app().settings_ui.as_mut()else{return;};if !d.view.feedback{return;}d.view.feedback=false;crate::ShowWindow(GetDlgItem(d.window,140),0);crate::internal_pages::resize();}}
unsafe fn feedback(window:Obj,message:&str){unsafe{let control=GetDlgItem(window,140);crate::SetWindowTextW(control,wide(message).as_ptr());crate::ShowWindow(control,1);if let Some(d)=app().settings_ui.as_mut(){d.view.feedback=true;}crate::internal_pages::resize();crate::internal_pages::ensure_focus();}}
unsafe extern "system" fn proc_(_:Obj,msg:u32,w:usize,l:isize)->isize{unsafe{match msg{
    0x0110=>1,
    0x0133|0x0134=>{crate::SetTextColor(w as Obj,crate::theme::text());crate::SetBkColor(w as Obj,crate::theme::input());crate::theme::edit_brush() as isize}, // Inputs and drop-down lists in the theme's input colour
    0x0014=>{crate::internal_pages::paint_cards(w as Obj);1}, // WM_ERASEBKGND: the page and its rounded section cards
    0x0111 if privacy_page()=>{privacy_command((w&0xffff) as i32,(w>>16) as u32);1},
    0x0111 if (w&0xffff) as i32==crate::internal_pages::SEARCH_ID=>{match w>>16{0x300=>crate::internal_pages::search(),0x100|0x200=>crate::internal_pages::search_focus_changed(),_=>{}}0}, // EN_CHANGE, EN_SETFOCUS/KILLFOCUS
    0x0111 if w>>16==0 && crate::internal_pages::category_command((w&0xffff) as i32)=>1,
    0x0111 if w&0xffff==102&&matches!(w>>16,0|6|7)=>{if w>>16==0{crate::internal_pages::level_changed();apply_with(false,Some(102));}crate::internal_pages::level_repaint();0},
    0x0111 if !privacy_page()&&w>>16==0&&matches!(w&0xffff,100|101|103..=106|108|120..=124)=>{apply_with(false,Some((w&0xffff) as i32));0}, // a switch: saved at once
    0x0111 if !privacy_page()&&w>>16==0x200&&matches!(w&0xffff,130|131)=>{apply_with(false,Some((w&0xffff) as i32));0}, // EN_KILLFOCUS of a schedule time: saved when the time is complete // the protection cards follow their switch (click, Space, focus)
    0x0111 if w>>16==0=>match w&0xffff{1=>{apply();1},2=>{close();1},id if THEME_IDS.contains(&(id as i32))=>{theme_chosen(id as i32);0},760..=767=>{added_chosen((w&0xffff) as i32);0},768=>{remove_added();1},109=>{clear_history();1},
        745=>{if let Some(d)=&app().settings_ui{let on=IsDlgButtonChecked(d.window,745)==1;crate::set_layout(|v|v.bookmarks_bar=on);}0},
    748=>{if let Some(d)=&app().settings_ui{let on=IsDlgButtonChecked(d.window,748)==1;crate::set_layout(|v|v.search_button=on);}0},
    798=>{if let Some(d)=&app().settings_ui{let on=IsDlgButtonChecked(d.window,798)==1;crate::set_layout(|v|v.slim_sidebar=on);}0},
        313=>{if let Some(d)=&app().settings_ui{let on=IsDlgButtonChecked(d.window,313)==1;CheckDlgButton(d.window,111,on as u32);crate::set_layout(|v|v.restore_session=on);crate::save_session();}0},
        362=>{if let Some(d)=&app().settings_ui{let window=d.window;let on=IsDlgButtonChecked(window,362)==1;crate::set_layout(|v|v.sleep_tabs=on);EnableWindow(GetDlgItem(window,365),on as i32);if !on&&!crate::resume_sleepers(){feedback(window,"Some tabs could not resume. Select them to retry.");}}1},
        372=>{if let Some(d)=&app().settings_ui{let on=IsDlgButtonChecked(d.window,372)==1;crate::set_layout(|v|v.ask_where_to_save=on);}1},
        333=>{crate::privacydata::show(false);1},336=>{crate::open_window(true);1},
        215=>{crate::appupdate::press();1},345=>{crate::engine_update::settings_button();1}, // Check for updates / Update now / Restart to update
        216=>{if let Some(d)=&app().settings_ui{crate::appupdate::set_auto(IsDlgButtonChecked(d.window,216)==1);}0},
        107=>{if let Some(d)=&app().settings_ui{crate::SendMessageW(GetDlgItem(d.window,116),0x14E,if IsDlgButtonChecked(d.window,107)==1{2}else{1},0);}apply_with(false,Some(107));0},_=>0},
    0x0111 if w>>16==1 && w&0xffff==365=>{if let Some(d)=&app().settings_ui{let h=GetDlgItem(d.window,365);let sel=crate::SendMessageW(h,0x147,0,0);if sel>=0{let value=crate::SendMessageW(h,0x150,sel as usize,0);if (1..=120).contains(&value){crate::set_layout(|v|v.sleep_after_minutes=value as u32);}}}1},
    0x0111 if w>>16==1 && (w&0xffff==303||w&0xffff==306)=>{ // CBN_SELCHANGE of a WPF drop-down row: applied at once
        let id=(w&0xffff) as i32;if let Some(d)=&app().settings_ui{let sel=crate::SendMessageW(GetDlgItem(d.window,id),0x147,0,0);if sel>=0{let sel=sel as usize;
            if id==303{CheckDlgButton(d.window,110,(sel==0) as u32);crate::set_layout(|v|v.vertical_tabs=sel==0);}else{crate::set_layout(|v|v.search_engine=sel);}}}0},
    0x0111 if w>>16==1 && w&0xffff==116=>{if let Some(d)=&app().settings_ui{let m=crate::SendMessageW(GetDlgItem(d.window,116),0x147,0,0);CheckDlgButton(d.window,107,(m!=1 && m!=4) as u32);schedule_fields(d.window,m.max(0) as usize);}apply_with(false,Some(116));0}, // CBN_SELCHANGE
    0x0201=>{let (x,y)=((l&0xFFFF) as i16 as i32,((l>>16)&0xFFFF) as i16 as i32);
        if let Some(strict)=crate::internal_pages::level_at(x,y){if let Some(d)=&app().settings_ui{if (IsDlgButtonChecked(d.window,102)==1)!=strict{crate::SendMessageW(GetDlgItem(d.window,102),0x00F5,0,0);}crate::InvalidateRect(d.window,null(),0);}} // Next Tech W: a protection card presses the strict-tracking switch (BM_CLICK)
        else if let Some(tile)=crate::internal_pages::tile_at(x,y){crate::internal_pages::category_command(400+tile as i32);}
        0},
    0x0200=>{crate::internal_pages::hover_at(l);0},
    0x0020 if l&0xFFFF==1 && crate::internal_pages::hover_active()=>{crate::SetCursor(crate::LoadCursorW(null_mut(),32649));1}, // WM_SETCURSOR over a card: the hand
    0x02A3=>{crate::internal_pages::hover_leave();0}, // WM_MOUSELEAVE
    0x020a=>{crate::internal_pages::wheel(w);1},
    0x0132|0x0135|0x0136|0x0138=>{if let Some(d)=&app().settings_ui{let section=msg!=0x0136 && crate::internal_pages::in_card(GetDlgCtrlID(l as Obj));let brush=if section{d.view.card}else{d.view.background};crate::SetTextColor(w as Obj,if DESCS.contains(&GetDlgCtrlID(l as Obj))||PRIVACY_MUTED.contains(&GetDlgCtrlID(l as Obj)){crate::theme::muted()}else{crate::theme::text()});crate::SetBkColor(w as Obj,if section{crate::theme::surface()}else{crate::theme::app_bg()});return brush as isize;}0},
    0x0010=>{close();1},_=>0,
}}}
// WPF "Engine and service privacy details" panel: provider identities stay disclosed. Yes opens the provider documentation in a tab.
pub unsafe fn engine_details(){unsafe{
    let text="Engine: Chromium through the Evergreen WebView2 runtime, which Microsoft Edge Update keeps current; Raijin offers a restart when an engine security update is ready and warns when the engine falls behind. Raijin application updates use Raijin's own authenticated channel. Keep Windows updated too.\n\nWhat can go to Microsoft: runtime updates and required runtime diagnostics (optional diagnostics follow Windows > Privacy & security > Diagnostics & feedback), site and download reputation checks (SmartScreen) only if you turn them on (off by default), and update checks for extensions from Edge Add-ons. Supported settings cannot guarantee that none of this traffic happens.\n\nAutomatic crash-dump uploads are disabled; local crash files can remain. Raijin adds no analytics service or remote search suggestions. Native ad blocking does not scan files or replace reputation checks.\n\nAutomatic extension updates send extension IDs, installed versions and engine version to the store each extension came from (Chrome Web Store or Edge Add-ons), without account cookies. Built-in extension checks contact their publishers. Private windows do not check for extension updates.\n\nEngine-drawn password and autofill prompts, developer tools, Windows dialogs and websites may show their providers' names; Raijin branding does not change where they come from. Third-party license and copyright notices are retained with the application.\n\nOpen the provider privacy documentation in a new tab?";
    let answer=crate::MessageBoxW(app().main,wide(text).as_ptr(),wide("Engine and service privacy details").as_ptr(),0x24); // MB_YESNO|MB_ICONQUESTION
    if answer==6{crate::new_tab(Some("https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/data-privacy".into()));}
}}
fn template(origin:Option<&str>,private:bool,count:usize)->Vec<u32>{
    fn long(v:&mut Vec<u16>,x:u32){v.extend([x as u16,(x>>16)as u16]);}
    fn item(v:&mut Vec<u16>,style:u32,rect:[u16;4],id:u16,class:u16,text:&str){v[4]+=1;if v.len()%2!=0{v.push(0);}long(v,style);long(v,0);v.extend(rect);v.extend([id,0xffff,class]);v.extend(wide(text));v.push(0);}
    let mut v=Vec::new();long(&mut v,0x42000440);long(&mut v,0x10000);v.extend([0,0,0,390,268,0,0]);/* cdit: counted by item() */v.extend(wide("Settings"));v.push(9);v.extend(wide("Segoe UI"));
    for (id,label) in [(200,"Settings"),(201,"Make Raijin work the way you browse."),(208,"Privacy & security"),(209,"Passwords & autofill"),(207,"Appearance"),(210,"Site permissions"),(211,"About Raijin")]{item(&mut v,0x50000080,[0,0,10,10],id,0x82,label);}
    let note=if private{"Changes apply to this private window only and are never saved. Credentials stay off; tracking stays Strict."}else{"Apply saves choices for future windows and updates tabs here. Reopen other windows to load saved choices; some engine preferences are shared by profile."};
    item(&mut v,0x50000080,[10,8,370,27],90,0x82,note);
    for (i,(name,description)) in crate::theme::NAMES.iter().zip(crate::theme::DESCRIPTIONS).enumerate(){item(&mut v,if i==0{0x50032009}else{0x50012009},[0,0,10,10],THEME_IDS[i] as u16,0x80,&format!("{name} theme: {}",description.to_lowercase()));} // BS_AUTORADIOBUTTON; the first starts the group
    for id in ADDED_IDS{item(&mut v,0x40012009,[0,0,10,10],id as u16,0x80,"Added theme");} // Same group, hidden until used (sync_added)
    item(&mut v,0x40030000,[0,0,10,10],REMOVE_THEME as u16,0x80,"Remove theme"); // WS_GROUP ends the theme radios
    item(&mut v,0x50032403,[0,0,10,10],110,0x80,"Vertical tabs: tabs in a sidebar beside the page (off: above the address bar)");
    item(&mut v,0x50012403,[0,0,10,10],107,0x80,"Darken websites (Ctrl+Shift+D or the moon button; turns the mode below On or Off)");
    item(&mut v,0x50210003,[0,0,10,120],116,0x85,"Website appearance"); // CBS_DROPDOWNLIST with a scroll bar
    item(&mut v,0x50000080,[0,0,10,10],132,0x82,"Scheduled: dark begins, then light begins (24-hour HH:mm; for example 20:00 and 07:00, overnight supported). Follow Windows uses the Windows app theme.");
    item(&mut v,0x50810080,[0,0,10,10],130,0x81,"");item(&mut v,0x50810080,[0,0,10,10],131,0x81,""); // Dark begins, light begins
    item(&mut v,0x50012403,[0,0,10,10],108,0x80,&match origin{Some(o)=>format!("Darken this site ({o}); unchecked shows it in its own colors"),None=>"Darken this site: select a secure website first".into()});
    for i in [2,3,4,5,6,0,1]{item(&mut v,0x50012403|if i==2{0x4000}else{0},[0,0,10,10],100+i as u16,0x80,BOOLS[i]);} // 102: BS_NOTIFY, for the protection cards' focus ring
    item(&mut v,0x50012403,[0,0,10,10],111,0x80,if private{"Continue where I left off (private windows never save tabs)"}else{"Continue where I left off: reopen normal windows and their tabs next time"});
    item(&mut v,0x50010000,[0,0,10,10],109,0x80,if private{"Clear address-bar history (private windows keep none)"}else{"Clear address-bar history"});
    item(&mut v,0x50200844,[10,130,370,22],91,0x81,&format!("Site permission blocks: {}",origin.unwrap_or("select a secure website first")));
    for (i,(_,label)) in PERMISSIONS.iter().enumerate(){item(&mut v,0x50012403,[10+(i%2) as u16*190,157+(i/2) as u16*17,180,16],120+i as u16,0x80,label);}
    item(&mut v,0x50000080,[10,210,370,26],92,0x82,&format!("{count} saved/session blocks. Unchecking means Ask, never Allow. Existing capture needs reload/close. Invalid certificates and public HTTP warnings stay on."));
    item(&mut v,0x40000080,[10,238,205,24],140,0x82,"");
    // WPF rows for the switches below (title, then one line of help); the switches keep their own names for screen readers.
    for (id,text) in ROW_TEXT{item(&mut v,0x50000080,[0,0,10,10],*id as u16,0x82,text);}
    for &(id, title, _) in crate::internal_pages::GROUP_HEADINGS {
        item(&mut v,0x50000080,[0,0,10,10],id as u16,0x82,title);
    }
    item(&mut v,0x50000080,[0,0,10,10],712,0x82,"Darken this site");item(&mut v,0x50000080,[0,0,10,10],713,0x82,&site_help(origin));
    item(&mut v,0x50000080,[0,0,10,10],212,0x82,&format!("Raijin {}{}",crate::appupdate::label(),if env!("RAIJIN_DISPLAY_VERSION").is_empty(){" (development build)"}else{""}));
    item(&mut v,0x50000080,[0,0,10,10],214,0x82,""); // Update status
    item(&mut v,0x50010000,[0,0,10,10],215,0x80,"Check for updates");
    item(&mut v,0x50010003,[0,0,10,10],216,0x80,"Automatic updates");
    item(&mut v,0x50000080,[0,0,10,10],341,0x82,"Automatic updates");item(&mut v,0x50000080,[0,0,10,10],342,0x82,"");
    let (engine,engine_desc,engine_button,engine_primary)=crate::engine_update::settings_row();item(&mut v,0x50000080,[0,0,10,10],343,0x82,&engine);item(&mut v,0x50000080,[0,0,10,10],344,0x82,engine_desc);item(&mut v,0x50010000|engine_primary as u32,[0,0,10,10],345,0x80,engine_button);
    item(&mut v,0x50000080,[0,0,10,10],300,0x82,"General");
    item(&mut v,0x50000080,[0,0,10,10],301,0x82,"Tab layout");item(&mut v,0x50000080,[0,0,10,10],302,0x82,"Vertical tabs keep Kumos in a sidebar; horizontal tabs sit above the address bar. Switching keeps your pages, pins and Kumos.");item(&mut v,0x50210003,[0,0,10,120],303,0x85,"Tab layout");
    item(&mut v,0x50000080,[0,0,10,10],743,0x82,"Bookmarks bar");item(&mut v,0x50000080,[0,0,10,10],744,0x82,"Your bookmarks as one-click buttons under the address bar; folders open as lists.");item(&mut v,0x50010003,[0,0,10,10],745,0x80,"Show the bookmarks bar");
    item(&mut v,0x50000080,[0,0,10,10],304,0x82,"Search engine");item(&mut v,0x50000080,[0,0,10,10],305,0x82,"Used when you search from the address bar.");item(&mut v,0x50210003,[0,0,10,120],306,0x85,"Search engine");
    item(&mut v,0x50000080,[0,0,10,10],746,0x82,"Search button");item(&mut v,0x50000080,[0,0,10,10],747,0x82,"An arrow at the end of the address bar while you type: click it instead of pressing Enter.");item(&mut v,0x50010003,[0,0,10,10],748,0x80,"Show a search button in the address bar");item(&mut v,0x50000080,[0,0,10,10],796,0x82,"Compact vertical tabs");item(&mut v,0x50000080,[0,0,10,10],797,0x82,"With vertical tabs, the sidebar is a narrow strip of site icons.");item(&mut v,0x50010003,[0,0,10,10],798,0x80,"Use compact vertical tabs");
    item(&mut v,0x50000080,[0,0,10,10],310,0x82,"Startup and tabs");
    item(&mut v,0x50000080,[0,0,10,10],311,0x82,"Continue where I left off");item(&mut v,0x50000080,[0,0,10,10],312,0x82,"Reopen your normal windows, tabs and Kumos. Background pages load only when selected.");item(&mut v,0x50010003,[0,0,10,10],313,0x80,"Continue where I left off");
    for (label,description,control,title,help) in [(360,361,362,"Let inactive tabs sleep","Saves memory and battery. Audio, fullscreen and tabs marked “Keep this tab awake” stay active."),(363,364,365,"Sleep after","How long a tab waits in the background before it may sleep."),(370,371,372,"Ask where to save files","Choose a location for each download.")]{
        item(&mut v,0x50000080,[0,0,10,10],label,0x82,title);item(&mut v,0x50000080,[0,0,10,10],description,0x82,help);
        item(&mut v,if control==365{0x50210003}else{0x50010003},[0,0,10,120],control,if control==365{0x85}else{0x80},if control==365{"Minutes before sleep"}else{title});
    }
    item(&mut v,0x50000080,[0,0,10,10],330,0x82,"Privacy");
    item(&mut v,0x50000080,[0,0,10,10],331,0x82,"Clear browsing data");item(&mut v,0x50000080,[0,0,10,10],332,0x82,"Remove cache, cookies, history or saved passwords from this profile.");item(&mut v,0x50010000,[0,0,10,10],333,0x80,"Clear\u{2026}");
    item(&mut v,0x50000080,[0,0,10,10],334,0x82,"Private window");item(&mut v,0x50000080,[0,0,10,10],335,0x82,"History and sessions are not saved. Websites and your network can still see your traffic.");item(&mut v,0x50010000,[0,0,10,10],336,0x80,"Open");
    item(&mut v,0x50010001,[220,240,75,22],2,0x80,"Close");item(&mut v,0x50010000,[300,240,75,22],1,0x80,"Apply");
    if v.len()%2!=0{v.push(0);}v.chunks_exact(2).map(|w|w[0]as u32|((w[1]as u32)<<16)).collect()
}
const PRIVACY_MUTED:&[i32]=&[201,500,502,504,506,509,510,513,515,517,521,522,525,529,531];
// Custom was chosen but no valid address is saved yet: the address box stays shown until one is entered.
static mut CUSTOM_PENDING:bool=false;
pub fn custom_dns_shown()->bool{let pending=unsafe{CUSTOM_PENDING};pending||app().settings.value.secure_dns==crate::secure_dns::CUSTOM}
pub const PRIVACY_NOTES:&[(i32,&str)]=&[
    (502,"Balanced blocks known harmful trackers and many trackers from sites you have not visited. Strict blocks more, but can disrupt sign-ins, embeds and payments. Neither level blocks every third-party cookie: sites that are not on a tracker list can still set cookies across sites. Reload affected pages after changing this. Private windows stay Strict."),
    (504,"Opens the secure version of addresses you enter, bookmarks, restored tabs, website links and redirects. If a site has no secure version, Raijin asks before using HTTP; there is no silent fallback. Form submissions keep the HTTP warning and are never replayed. Local devices and explicit tab exceptions stay compatible."),
    (531,"Encrypts the lookups that turn a site's name into its address, so your network and internet provider cannot read which sites you visit. If the provider cannot be reached (some hotel, school or work Wi-Fi), Raijin uses your network's DNS for that moment so pages still load. Does not hide your IP address from websites: use a VPN app for that. Private windows use the same choice. Changes apply the next time Raijin starts."),
    (506,"Removes UTM and known advertising click IDs when Raijin opens an address. Preserves other query values, fragments and recognized signed/sign-in links. Does not rewrite website forms, redirects, scripts or subresources. Turn off if a link depends on a removed parameter."),
    (510,"Balanced/Strict tracking prevention above limits tracking storage without indiscriminately deleting sign-in cookies. For a fresh normal session, choose automatic cleanup below. These choices take effect before websites restore on the next normal Raijin start, not on a crash or while another normal window remains open."),
    (515,"Automatic cleanup is off by default. Bookmarks, passwords, downloads and saved tabs stay. Private windows do not save session/history, and their temporary settings are never written into the normal profile. It does not hide traffic from websites, your network or ISP; downloaded files remain."),
    (517,"Public HTTP navigation is stopped before the request is sent. You can try HTTPS or explicitly allow that origin for the current tab. Local devices remain compatible. HTTP warnings and blocking embedded third-party permission requests are always enabled in native Raijin."),
    (521,"Off by default. When enabled, an online reputation service (named in Settings, Browsing engine, Details) receives site and downloaded-file information. Native adblocking filters known listed URLs; it does not scan downloaded files or replace reputation checks. Without online checks, unknown phishing sites and unsafe files may not be flagged."),
    (522,"Local protections remain: native ad and tracker blocking, engine sandboxing, certificate validation, HTTP warnings and origin/permission checks. Invalid certificates stay blocked. Raijin adds no analytics or remote search suggestions."),
];
fn privacy_template()->Vec<u32>{
    fn long(v:&mut Vec<u16>,x:u32){v.extend([x as u16,(x>>16) as u16]);}
    fn item(v:&mut Vec<u16>,id:u16,class:u16,text:&str,style:u32){v[4]+=1;if v.len()%2!=0{v.push(0);}long(v,style);long(v,0);v.extend([0,0,10,10,id,0xffff,class]);v.extend(wide(text));v.push(0);}
    let mut v=Vec::new();long(&mut v,0x42000440);long(&mut v,0x10000);v.extend([0,0,0,390,268,0,0]);v.extend(wide("Privacy & security"));v.push(9);v.extend(wide("Segoe UI"));
    for (id,text) in [(200,"Privacy & security"),(201,"Protection built into the browsing engine, with controls for compatibility."),(500,"TRACKING PREVENTION"),(529,"SECURE DNS"),(509,"COOKIE AND DATA LIFETIME"),(513,"Automatically remove history older than this at normal startup:"),(525,"")]{item(&mut v,id,0x82,text,0x50000080);}
    for &(id,text) in PRIVACY_NOTES{item(&mut v,id as u16,0x82,text,0x50000080);}
    for (id,text) in [(503,"Use HTTPS automatically"),(505,"Remove known tracking parameters from addresses opened by Raijin"),(507,"Block permission requests from embedded third-party sites"),(511,"Clear cookies and site storage on startup (signs you out)"),(512,"Clear cached files on startup (may slow page loading)"),(516,"Warn before public HTTP connections"),(518,"Block notification requests without a click"),(520,"Online reputation checks"),(533,"Never fall back to unencrypted lookups (strict: pages will not load where the provider is blocked)")]{item(&mut v,id,0x80,text,0x50012403);}
    item(&mut v,532,0x81,"",0x40810080); // Custom secure DNS address: WS_CHILD|WS_TABSTOP|WS_BORDER|ES_AUTOHSCROLL, shown for Custom
    for (id,text) in [(508,"Site permission controls…"),(527,"Manage all site permissions…"),(528,"App-link permissions…"),(519,"Forget all temporary HTTP exceptions"),(523,"Extensions && ad blocking"),(524,"Clear browsing data…"),(526,"Raijin Bolt…")]{item(&mut v,id,0x80,text,0x50010000);}
    for (id,text) in [(501,"Tracking prevention"),(514,"History retention"),(530,"Secure DNS")]{item(&mut v,id,0x85,text,0x50210003);}
    if v.len()%2!=0{v.push(0);}v.chunks_exact(2).map(|w|w[0] as u32|((w[1] as u32)<<16)).collect()
}
unsafe fn privacy_refresh(w:Obj){unsafe{
    let v=&app().settings.value;let private=app().preferences.private;
    for (id,on) in [(503,v.https_first),(505,v.remove_tracking),(507,true),(511,v.clear_site_startup),(512,v.clear_cache_startup),(516,true),(518,v.quiet_notifications),(520,v.profile.online_reputation)]{CheckDlgButton(w,id,on as u32);}
    crate::SendMessageW(GetDlgItem(w,501),0x14E,(private||v.profile.strict) as usize,0);
    crate::SendMessageW(GetDlgItem(w,514),0x14E,[0,1,7,30,90].iter().position(|d|*d==v.history_days).unwrap_or(0),0);
    crate::SendMessageW(GetDlgItem(w,530),0x14E,if CUSTOM_PENDING{crate::secure_dns::CUSTOM}else{v.secure_dns},0);CheckDlgButton(w,533,v.secure_dns_strict as u32);EnableWindow(GetDlgItem(w,533),(v.secure_dns>=2) as i32);
    let edit=GetDlgItem(w,532);crate::ShowWindow(edit,if custom_dns_shown(){5}else{0});if crate::GetFocus()!=edit{crate::SetWindowTextW(edit,wide(&v.secure_dns_custom).as_ptr());}
    for id in [507,516]{EnableWindow(GetDlgItem(w,id),0);}
    if private{for id in [501,511,512,514,528]{EnableWindow(GetDlgItem(w,id),0);}}
    let site=app().settings_ui.as_ref().and_then(|d|d.origin.as_deref());EnableWindow(GetDlgItem(w,526),site.is_some_and(|o|app().tabs.iter().any(|t|!t.internal&&permissions::origin(&t.url).as_deref()==Some(o))) as i32);
}}
unsafe fn privacy_initialize(w:Obj){unsafe{
    for (id,labels) in [(501,&["Balanced","Strict"][..]),(514,&["Keep history","1 day","7 days","30 days","90 days"][..]),(530,&crate::secure_dns::CHOICES.map(|c|c.1)[..])]{for label in labels{crate::SendMessageW(GetDlgItem(w,id),0x143,0,wide(label).as_ptr() as isize);}}
    CUSTOM_PENDING=false;crate::SendMessageW(GetDlgItem(w,532),0xC5,512,0);crate::SendMessageW(GetDlgItem(w,532),0x1501,1,wide("https://your-provider.example/dns-query").as_ptr() as isize);privacy_refresh(w);for id in [503,505,507,511,512,516,518,520,533]{classic_checkbox(GetDlgItem(w,id));}crate::ui::style(w);
    crate::SetWindowTextW(app().edit,wide("raijin://privacy").as_ptr());crate::layout();crate::ShowWindow(w,1);crate::update_title();crate::tabs::reveal(app().active);crate::internal_pages::scroll_to(0);crate::SetFocus(app().settings_ui.as_ref().unwrap().view.viewport);
}}
unsafe fn privacy_command(id:i32,notification:u32){unsafe{
    let Some(w)=app().settings_ui.as_ref().map(|d|d.window)else{return;};
    if notification==0{match id{
        508=>{let origin=app().settings_ui.as_ref().and_then(|d|d.origin.clone());show();if let Some(d)=app().settings_ui.as_mut(){d.origin=origin.clone();let w=d.window;let excepted=origin.as_ref().is_some_and(|o|app().settings.value.dark_exceptions.contains(o));CheckDlgButton(w,108,(!excepted) as u32);EnableWindow(GetDlgItem(w,108),origin.is_some() as i32);crate::SetWindowTextW(GetDlgItem(w,108),wide(&format!("Darken this site ({})",origin.as_deref().unwrap_or("select a secure website first"))).as_ptr());crate::SetWindowTextW(GetDlgItem(w,91),wide(&format!("Site permission blocks: {}",origin.as_deref().unwrap_or("select a secure website first"))).as_ptr());crate::SetWindowTextW(GetDlgItem(w,713),wide(&site_help(origin.as_deref())).as_ptr());for (i,(kind,_)) in PERMISSIONS.iter().enumerate(){CheckDlgButton(w,120+i as i32,origin.as_ref().is_some_and(|o|app().settings.value.blocked(o,*kind)) as u32);EnableWindow(GetDlgItem(w,120+i as i32),origin.is_some() as i32);}}crate::internal_pages::jump_to_card(210);return;},
        519=>{for t in &mut app().tabs{t.http.allowed.clear();}crate::SetWindowTextW(GetDlgItem(w,525),wide("HTTP exceptions cleared. The next navigation is checked again.").as_ptr());return;},
        526=>{let origin=app().settings_ui.as_ref().and_then(|d|d.origin.clone());if let Some(i)=app().tabs.iter().position(|t|!t.internal&&origin.is_some()&&permissions::origin(&t.url)==origin){crate::select(i);crate::popups::shield(crate::toolbar_buttons()[3]);}return;},
        527=>{permission_manager_open();return;},528=>{crate::app_links::show();return;},523=>{crate::extensions::show();return;},524=>{crate::privacydata::show(false);return;},_=>{}
    }}
    let mut v=app().settings.value.clone();let private=app().preferences.private;let checked=||IsDlgButtonChecked(w,id)==1;
    match (id,notification){
        (501,1) if !private=>{let n=crate::SendMessageW(GetDlgItem(w,501),0x147,0,0);if !(0..=1).contains(&n){return;}v.profile.strict=n==1;},
        (514,1) if !private=>{let n=crate::SendMessageW(GetDlgItem(w,514),0x147,0,0);let Some(days)=[0,1,7,30,90].get(n as usize)else{return;};v.history_days=*days;},
        (530,1)=>{let n=crate::SendMessageW(GetDlgItem(w,530),0x147,0,0) as usize;if n>=crate::secure_dns::CHOICES.len(){return;}
            let was=custom_dns_shown();CUSTOM_PENDING=n==crate::secure_dns::CUSTOM&&!crate::secure_dns::valid_template(&v.secure_dns_custom);
            if CUSTOM_PENDING{privacy_refresh(w);if !was{crate::layout();}crate::SetFocus(GetDlgItem(w,532));crate::SetWindowTextW(GetDlgItem(w,525),wide("Enter your secure DNS address (it starts with https://).").as_ptr());return;}
            v.secure_dns=n;if n<2{v.secure_dns_strict=false;}},
        (532,0x300)=>{if crate::GetFocus()!=GetDlgItem(w,532){return;} // only typing counts, not the page filling the box
            let mut b=[0u16;520];let n=crate::GetWindowTextW(GetDlgItem(w,532),b.as_mut_ptr(),520).max(0) as usize;let t=String::from_utf16_lossy(&b[..n]).trim().to_string();
            if !crate::secure_dns::valid_template(&t){if !t.is_empty(){crate::SetWindowTextW(GetDlgItem(w,525),wide("The address must start with https:// and include a path, for example https://dns.example/dns-query.").as_ptr());}return;}
            if v.secure_dns==crate::secure_dns::CUSTOM&&v.secure_dns_custom==t{return;}v.secure_dns=crate::secure_dns::CUSTOM;v.secure_dns_custom=t;CUSTOM_PENDING=false;},
        (533,0)=>v.secure_dns_strict=checked()&&v.secure_dns>=2,
        (503,0)=>v.https_first=checked(),(505,0)=>v.remove_tracking=checked(),(518,0)=>v.quiet_notifications=checked(),(520,0)=>v.profile.online_reputation=checked(),
        (511,0) if !private=>v.clear_site_startup=checked(),(512,0) if !private=>v.clear_cache_startup=checked(),_=>return,
    }
    if let Err(e)=app().settings.apply(v){privacy_refresh(w);crate::SetWindowTextW(GetDlgItem(w,525),wide(&e).as_ptr());return;}
    app().preferences=app().settings.value.profile;permissions::finish(false);
    for i in 0..app().tabs.len(){let core=app().tabs[i].core;if !core.is_null()&&profiles::configure(core,app().preferences).is_none(){crate::close_content(i);}}
    let shown=custom_dns_shown();privacy_refresh(w);if [530,532].contains(&id)&&!shown{crate::layout();}
    if [530,532,533].contains(&id){crate::SetWindowTextW(GetDlgItem(w,525),wide("Saved. Secure DNS changes apply the next time Raijin starts.").as_ptr());return;}
    crate::SetWindowTextW(GetDlgItem(w,525),wide(if private{"Changes apply to this private window only."}else{"Saved. Startup cleanup choices apply at the next fresh normal session."}).as_ptr());
}}
#[cfg(test)]mod tests{
    #[test]fn template_counts_every_control(){for (origin,private) in [(Some("https://a.test"),false),(None,true)]{let words:Vec<u16>=super::template(origin,private,0).iter().flat_map(|d|[*d as u16,(*d>>16) as u16]).collect();assert_eq!(words[4] as usize,126+crate::internal_pages::GROUP_HEADINGS.len());}}
}

unsafe fn permission_manager_open(){unsafe{crate::permission_manager::show();}}
