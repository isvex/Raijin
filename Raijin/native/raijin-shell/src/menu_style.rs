// WPF menu spacing/palette on the standard Windows menu lifecycle. MSAAMENUINFO
// prefix exposes owner-drawn names through oleacc; no replacement input framework.
use crate::win32::client_to_screen;
use crate::{app,px,webview::{Obj,wide},Rect};
use std::ptr::null_mut;
#[repr(C)]struct AccessibleName{signature:u32,len:u32,text:*const u16}
#[repr(C)]struct Entry{name:AccessibleName,text:Vec<u16>,label:String,position:u32,parent:Obj,checked:bool,enabled:bool,popup:bool,icon:&'static str,separator:bool}
// Modern menu rows (owner, 2026-11-15: the menus looked bland): an icon, the label, a check or chevron on the right; groups split by thin lines.
const ROW_H:f32=36.0;const SEPARATOR_H:f32=9.0;
// Main menu icons (Segoe Fluent Icons) by command id; the groups that a line separates follow WPF's order.
fn main_icon(id:usize)->&'static str{match id{1=>"\u{E710}",3=>"\u{E72E}",4=>"\u{E7A7}",18=>"\u{E728}",19=>"\u{E81C}",5=>"\u{E896}",6=>"\u{E708}",7=>"\u{E8A0}",26=>"\u{EA86}",33=>"\u{E740}",13=>"\u{E749}",16=>"\u{E713}",_=>""}}
const MAIN_GROUP_STARTS:[usize;3]=[18,6,13];
#[repr(C)]struct Measure{kind:u32,id:u32,item:u32,width:u32,height:u32,data:usize}
#[repr(C)]struct Draw{kind:u32,id:u32,item:u32,action:u32,state:u32,window:Obj,dc:Obj,rect:Rect,data:usize}
#[repr(C)]struct MenuInfo{size:u32,mask:u32,style:u32,max_height:u32,brush:Obj,help:u32,data:usize}
#[repr(C)]struct ItemInfo{size:u32,mask:u32,kind:u32,state:u32,id:u32,sub:Obj,checked:Obj,unchecked:Obj,data:usize,text:*mut u16,len:u32,bitmap:Obj}
static mut ACTIVE:Vec<usize>=Vec::new();
static mut MEASURES:usize=0;static mut DRAWS:usize=0;
static mut ROUNDED:(usize,i32,i32)=(0,0,0);
static mut FONT:Obj=null_mut();
static mut WIDTH:f32=153.0; // Row width in DIPs before Windows adds its side padding (about 19): the main menu ends 172 wide, the tab menu 206
static mut CHEVRON:bool=false; // Only the tab menu shows one (Move to space), as WPF
#[link(name="user32")]unsafe extern "system"{
 fn CreatePopupMenu()->Obj;fn AppendMenuW(m:Obj,flags:u32,id:usize,text:*const u16)->i32;
 fn TrackPopupMenu(m:Obj,f:u32,x:i32,y:i32,r:i32,h:Obj,rect:*const std::ffi::c_void)->i32;fn DestroyMenu(m:Obj)->i32;
 fn SetMenuInfo(m:Obj,info:*const MenuInfo)->i32;
 fn GetMenuState(m:Obj,item:u32,flags:u32)->u32;
 fn GetMenuItemCount(m:Obj)->i32;fn GetMenuItemInfoW(m:Obj,item:u32,by_position:i32,info:*mut ItemInfo)->i32;fn ModifyMenuW(m:Obj,position:u32,flags:u32,id:usize,data:*const u16)->i32;
 fn GetWindowRect(h:Obj,r:*mut Rect)->i32;fn GetWindowThreadProcessId(h:Obj,p:*mut u32)->u32;fn SetWindowRgn(h:Obj,r:Obj,redraw:i32)->i32;
}
#[link(name="gdi32")]unsafe extern "system"{fn CreateRoundRectRgn(l:i32,t:i32,r:i32,b:i32,w:i32,h:i32)->Obj;fn ExcludeClipRect(dc:Obj,l:i32,t:i32,r:i32,b:i32)->i32;}
struct ActiveGuard;
impl Drop for ActiveGuard{fn drop(&mut self){unsafe{(*(&raw mut ACTIVE)).clear();ROUNDED=(0,0,0);if !FONT.is_null(){crate::DeleteObject(FONT);FONT=null_mut();}}}}
pub unsafe fn round_popup(kind:usize,window:Obj){unsafe{
 if kind!=2||window.is_null()||(*(&raw const ACTIVE)).is_empty(){return;}
 let mut pid=0;GetWindowThreadProcessId(window,&mut pid);if pid!=std::process::id(){return;}
 let mut r=Rect{left:0,top:0,right:0,bottom:0};if GetWindowRect(window,&mut r)==0{return;}
 let key=(window as usize,r.right-r.left,r.bottom-r.top);if key==*(&raw const ROUNDED){return;}
 // Windows 11: let the compositor round the menu and draw one continuous, anti-aliased border. A window region cut the
 // menu's own square border off at each corner, so the outline looked broken (owner, 2026-11-15). Windows 10 keeps the region.
 if crate::ui::round_window(window){ROUNDED=key;return;}
 let region=CreateRoundRectRgn(0,0,key.1+1,key.2+1,px(18.0),px(18.0));
 if !region.is_null(){if SetWindowRgn(window,region,1)==0{crate::DeleteObject(region);}else{ROUNDED=key;}}
}}
pub unsafe fn show(anchor:Rect)->usize{unsafe{
 if !(*(&raw const ACTIVE)).is_empty(){return 0;}
 MEASURES=0;DRAWS=0;WIDTH=214.0;CHEVRON=true;
 let menu=CreatePopupMenu();if menu.is_null(){return 0;}
 FONT=crate::CreateFontW(-px(13.0),0,0,0,400,0,0,0,1,0,0,5,0,wide("Segoe UI").as_ptr());
 let brush=crate::CreateSolidBrush(crate::theme::surface());
 SetMenuInfo(menu,&MenuInfo{size:std::mem::size_of::<MenuInfo>()as u32,mask:2,style:0,max_height:0,brush,help:0,data:0});
 let mut entries:Vec<Box<Entry>>=Vec::new();
 let all:Vec<crate::pagetools::Item>=crate::pagetools::items().into_iter().flatten().collect();
 // Exact WPF MainWindow "menu" ordering; extra implemented native tools stay reachable in one submenu.
 let main_ids=[1,3,4,18,19,5,6,7,26,33,13,16];
 let append=|m:Obj,item:&crate::pagetools::Item,position:u32,extra:u32,id:usize,icon:&'static str,entries:&mut Vec<Box<Entry>>|{
  let label=match item.id{7=>"Tab layout".into(),26=>"Extensions".into(),13=>"Print".into(),_=>item.label.split('\t').next().unwrap_or("").to_string()};let text=wide(&label);
  let e=Box::new(Entry{name:AccessibleName{signature:0xAA0DF00D,len:(text.len()-1)as u32,text:text.as_ptr()},text,label,position,parent:m,checked:!matches!(item.id,7)&&item.checked,enabled:item.enabled,popup:extra&0x10!=0,icon,separator:false});
  let ptr=&*e as *const Entry as usize;entries.push(e);(*(&raw mut ACTIVE)).push(ptr);
  AppendMenuW(m,0x100|extra|if item.enabled{0}else{1}|if item.checked{8}else{0},id,ptr as *const u16);
 };
 let mut position=0u32;
 // A web engine security update is waiting (approved preview 1): the first row restarts Raijin onto it.
 if crate::engine_update::state()==crate::engine_update::State::Ready{
  let row=crate::pagetools::Item{id:crate::engine_update::MENU_RESTART,label:"Restart to finish update\nWeb engine security fix".into(),enabled:true,checked:false};
  append(menu,&row,position,0,row.id,"\u{E777}",&mut entries);position+=1;append_separator(menu,position,&mut entries);position+=1;
 }
 for id in main_ids.iter(){if let Some(item)=all.iter().find(|i|i.id==*id){
  if MAIN_GROUP_STARTS.contains(id){append_separator(menu,position,&mut entries);position+=1;}
  if *id==7{let layout=CreatePopupMenu();if !layout.is_null(){
   let vertical=app().settings.value.vertical_tabs;
   for(i,(id,label,checked,icon))in[(31,"Tabs on top",!vertical,"\u{E8A0}"),(32,"Tabs on the side",vertical,"\u{E8A9}")].into_iter().enumerate(){let choice=crate::pagetools::Item{id,label:label.into(),enabled:true,checked};append(layout,&choice,i as u32,0,id,icon,&mut entries);}
   append(menu,item,position,0x10,layout as usize,main_icon(*id),&mut entries);position+=1;continue;
  }}
  // Bookmarks and History open a compact flyout like Tab layout (owner, 2026-11-16): the page actions, then the newest few pages.
  if *id==18||*id==19{let sub=CreatePopupMenu();if !sub.is_null(){
   let bookmarks=*id==18;let mut at=0u32;
   let head:Vec<crate::pagetools::Item>=if bookmarks{all.iter().filter(|i|i.id==17).map(|i|crate::pagetools::Item{id:17,label:if i.checked{"Bookmarked".into()}else{"Bookmark this page".into()},enabled:i.enabled,checked:i.checked}).chain([crate::pagetools::Item{id:18,label:"All bookmarks".into(),enabled:true,checked:false}]).collect()}else{vec![crate::pagetools::Item{id:19,label:"All history".into(),enabled:true,checked:false}]};
   for h in &head{append(sub,h,at,0,h.id,match h.id{17=>"\u{E734}",18=>"\u{E728}",_=>"\u{E81C}"},&mut entries);at+=1;}
   append_separator(sub,at,&mut entries);at+=1;
   let pages=if bookmarks{crate::pagetools::recent_bookmarks()}else{crate::pagetools::recent_history()};
   let base=if bookmarks{crate::pagetools::BOOKMARK_LINKS}else{crate::pagetools::HISTORY_LINKS};
   if pages.is_empty(){let empty=crate::pagetools::Item{id:0,label:if bookmarks{"No bookmarks yet".into()}else if app().preferences.private{"Private windows keep no history".into()}else{"No recent pages".into()},enabled:false,checked:false};append(sub,&empty,at,0,0,"",&mut entries);}
   for(n,(_,label))in pages.iter().enumerate(){let link=crate::pagetools::Item{id:base+n,label:label.clone(),enabled:true,checked:false};append(sub,&link,at,0,base+n,if bookmarks{"\u{E734}"}else{"\u{E774}"},&mut entries);at+=1;}
   // Recently closed tabs under History (as in Edge): a heading, then the newest closed tabs; each reopens exactly that tab.
   if !bookmarks{let closed=crate::pagetools::recently_closed();if !closed.is_empty(){append_separator(sub,at,&mut entries);at+=1;
    let head=crate::pagetools::Item{id:0,label:"Recently closed".into(),enabled:false,checked:false};append(sub,&head,at,0,0,"",&mut entries);at+=1;
    for(n,label)in closed.iter().enumerate(){let it=crate::pagetools::Item{id:crate::pagetools::CLOSED_LINKS+n,label:label.clone(),enabled:true,checked:false};append(sub,&it,at,0,crate::pagetools::CLOSED_LINKS+n,"\u{E7A7}",&mut entries);at+=1;}}}
   append(menu,item,position,0x10,sub as usize,main_icon(*id),&mut entries);position+=1;continue;
  }}
  append(menu,item,position,0,if *id==6{30}else{item.id},main_icon(*id),&mut entries);position+=1;
 }}
 SetMenuInfo(menu,&MenuInfo{size:std::mem::size_of::<MenuInfo>()as u32,mask:0x80000002,style:0,max_height:0,brush,help:0,data:0});
 // Below the menu button, its right edge lined up with the button's (owner, 2026-11-15): opening from the button's middle
 // made Windows push the menu against the screen edge, so it sat in the corner.
 let _guard=ActiveGuard;let mut p=[anchor.right,anchor.bottom+px(6.0)];client_to_screen(app().main,&mut p);
 let command=TrackPopupMenu(menu,0x108,p[0],p[1],0,app().main,null_mut())as usize; // TPM_RETURNCMD|TPM_RIGHTALIGN
 DestroyMenu(menu);crate::DeleteObject(brush);command
}}
// A WPF-style context menu from a list (tab menu): the same owner-drawn rows as the main menu. `sub` is a ready popup (e.g. Move to
// space) or null; the command id of the chosen item is returned (0 for none).
pub struct ListItem{pub id:usize,pub label:String,pub enabled:bool,pub sub:Obj,pub icon:&'static str,pub children:Vec<ListItem>,pub checked:bool}
impl ListItem{
 pub fn new(id:usize,label:impl Into<String>,enabled:bool,icon:&'static str)->Self{Self{id,label:label.into(),enabled,sub:null_mut(),icon,children:Vec::new(),checked:false}}
 /// A row that opens a submenu of `children` (bookmark folders), drawn like every other row, nested to any depth.
 pub fn folder(label:impl Into<String>,icon:&'static str,children:Vec<ListItem>)->Self{Self{id:0,label:label.into(),enabled:true,sub:null_mut(),icon,children,checked:false}}
 /// A thin line between groups of rows.
 pub fn separator()->Self{Self{id:0,label:String::new(),enabled:false,sub:null_mut(),icon:"",children:Vec::new(),checked:false}}
 fn is_separator(&self)->bool{self.id==0&&self.label.is_empty()&&self.sub.is_null()&&self.children.is_empty()}
}
// Owner-drawn rows for `items` into `menu`; a row with children becomes a submenu built the same way.
unsafe fn build(menu:Obj,items:&[ListItem],entries:&mut Vec<Box<Entry>>){unsafe{
 for (position,item) in items.iter().enumerate(){
  if item.is_separator(){append_separator(menu,position as u32,entries);continue;}
  let mut sub=item.sub;
  if sub.is_null()&&!item.children.is_empty(){sub=CreatePopupMenu();if !sub.is_null(){build(sub,&item.children,entries);}}
  else if !sub.is_null(){own_rows(sub,entries);}
  let popup=!sub.is_null();let text=wide(&item.label);
  let e=Box::new(Entry{name:AccessibleName{signature:0xAA0DF00D,len:(text.len()-1)as u32,text:text.as_ptr()},text,label:item.label.clone(),position:position as u32,parent:menu,checked:item.checked,enabled:item.enabled,popup,icon:item.icon,separator:false});
  let ptr=&*e as *const Entry as usize;entries.push(e);(*(&raw mut ACTIVE)).push(ptr);
  AppendMenuW(menu,0x100|if popup{0x10}else{0}|if item.enabled{0}else{1}|if item.checked{8}else{0},if popup{sub as usize}else{item.id},ptr as *const u16);
 }
}}
unsafe fn append_separator(m:Obj,position:u32,entries:&mut Vec<Box<Entry>>){unsafe{
 let text=wide("");let e=Box::new(Entry{name:AccessibleName{signature:0xAA0DF00D,len:0,text:text.as_ptr()},text,label:String::new(),position,parent:m,checked:false,enabled:false,popup:false,icon:"",separator:true});
 let ptr=&*e as *const Entry as usize;entries.push(e);(*(&raw mut ACTIVE)).push(ptr);
 AppendMenuW(m,0x100|0x800,0,ptr as *const u16); // MF_OWNERDRAW|MF_SEPARATOR
}}
// A ready popup passed in by a caller (Move to space) holds plain string rows, which Windows draws itself: half in its light style
// and half dark, so the labels were unreadable on a dark theme (owner report, 2026-11-28). Each row is turned into the same
// owner-drawn row as the rest of the menu (text, state and command id unchanged), so it follows the theme, hover and accessible name.
unsafe fn own_rows(sub:Obj,entries:&mut Vec<Box<Entry>>){unsafe{
 for position in 0..GetMenuItemCount(sub).max(0) as u32{
  let mut buffer=[0u16;260];
  let mut info=ItemInfo{size:std::mem::size_of::<ItemInfo>()as u32,mask:0x100|0x1|0x2|0x40,kind:0,state:0,id:0,sub:null_mut(),checked:null_mut(),unchecked:null_mut(),data:0,text:buffer.as_mut_ptr(),len:buffer.len()as u32,bitmap:null_mut()}; // MIIM_FTYPE|STATE|ID|STRING
  if GetMenuItemInfoW(sub,position,1,&mut info)==0{continue;}
  if info.kind&0x800!=0{ // MFT_SEPARATOR
   let text=wide("");let e=Box::new(Entry{name:AccessibleName{signature:0xAA0DF00D,len:0,text:text.as_ptr()},text,label:String::new(),position,parent:sub,checked:false,enabled:false,popup:false,icon:"",separator:true});
   let ptr=&*e as *const Entry as usize;entries.push(e);(*(&raw mut ACTIVE)).push(ptr);
   ModifyMenuW(sub,position,0x400|0x100|0x800,0,ptr as *const u16);continue; // MF_BYPOSITION|MF_OWNERDRAW|MF_SEPARATOR
  }
  let label=String::from_utf16_lossy(&buffer[..(info.len as usize).min(buffer.len())]);let text=wide(&label);
  let (checked,enabled)=(info.state&0x8!=0,info.state&0x3==0); // MFS_CHECKED, MFS_DISABLED
  let e=Box::new(Entry{name:AccessibleName{signature:0xAA0DF00D,len:(text.len()-1)as u32,text:text.as_ptr()},text,label,position,parent:sub,checked,enabled,popup:false,icon:"",separator:false});
  let ptr=&*e as *const Entry as usize;entries.push(e);(*(&raw mut ACTIVE)).push(ptr);
  ModifyMenuW(sub,position,0x400|0x100|if checked{8}else{0}|if enabled{0}else{1},info.id as usize,ptr as *const u16);
 }
}}
pub fn screen_point(mut point: [i32; 2]) -> [i32; 2] {
    unsafe { client_to_screen(app().main, &mut point); }
    point
}
pub unsafe fn show_list(items:Vec<ListItem>,at:[i32;2],width:f32)->usize{unsafe{
 if !(*(&raw const ACTIVE)).is_empty(){return 0;}
 MEASURES=0;DRAWS=0;WIDTH=width;CHEVRON=true;
 let menu=CreatePopupMenu();if menu.is_null(){return 0;}
 FONT=crate::CreateFontW(-px(13.0),0,0,0,400,0,0,0,1,0,0,5,0,wide("Segoe UI").as_ptr());
 let brush=crate::CreateSolidBrush(crate::theme::surface());
 SetMenuInfo(menu,&MenuInfo{size:std::mem::size_of::<MenuInfo>()as u32,mask:2,style:0,max_height:0,brush,help:0,data:0});
 let mut entries:Vec<Box<Entry>>=Vec::new();
 build(menu,&items,&mut entries);
 SetMenuInfo(menu,&MenuInfo{size:std::mem::size_of::<MenuInfo>()as u32,mask:0x80000002,style:0,max_height:0,brush,help:0,data:0});
 let _guard=ActiveGuard;
 let command=TrackPopupMenu(menu,0x102,at[0],at[1],0,app().main,null_mut())as usize; // TPM_RETURNCMD|TPM_RIGHTBUTTON
 DestroyMenu(menu);crate::DeleteObject(brush);command
}}
pub unsafe fn message(message:u32,l:isize)->Option<isize>{unsafe{
 if l==0{return None;}
 if message==0x2c{let m=&mut*(l as *mut Measure);if m.kind!=1||!(*(&raw const ACTIVE)).contains(&m.data){return None;}
  let e=&*(m.data as *const Entry);MEASURES+=1;m.width=px(WIDTH)as u32;m.height=px(if e.separator{SEPARATOR_H}else if e.label.contains('\n'){ROW_H+12.0}else{ROW_H})as u32;return Some(1);
 }
 if message==0x2b{let d=&*(l as *const Draw);if d.kind!=1||!(*(&raw const ACTIVE)).contains(&d.data){return None;}let e=&*(d.data as *const Entry);
  let b=crate::CreateSolidBrush(crate::theme::surface());crate::FillRect(d.dc,&d.rect,b);crate::DeleteObject(b);
  DRAWS+=1;
  if e.separator{ // A hairline, inset from the sides
   let mid=(d.rect.top+d.rect.bottom)/2;let line=crate::CreateSolidBrush(crate::theme::line());crate::FillRect(d.dc,&Rect{left:d.rect.left+px(10.0),top:mid,right:d.rect.right-px(10.0),bottom:mid+px(1.0).max(1)},line);crate::DeleteObject(line);
   return Some(1);
  }
  let hot=d.state&1!=0&&e.enabled;let s=app().scale;
  if hot{let r=crate::ui::Rect{left:d.rect.left+px(5.0),top:d.rect.top+px(2.0),right:d.rect.right-px(5.0),bottom:d.rect.bottom-px(2.0)};crate::ui::round_rect(d.dc,&r,10.0*s,Some(crate::theme::selected()),Some((crate::mix_color(crate::theme::selected(),crate::theme::accent(),0.45),1.0)));} // Next Tech AG: hover matches the selected tab (tinted, soft accent edge)
  let text=if e.enabled{crate::theme::text()}else{crate::theme::muted()};
  let glyph=|g:&str,size:f32,color:u32,mut r:Rect|{let f=crate::ui::cached_font(px(size),400,"Segoe Fluent Icons");let o=crate::SelectObject(d.dc,f);crate::SetBkMode(d.dc,1);crate::SetTextColor(d.dc,color);crate::DrawTextW(d.dc,wide(g).as_ptr(),-1,&mut r,0x825);crate::SelectObject(d.dc,o);};
  let has_icon=!e.icon.is_empty();
  // Raijin's own icons on their round badge (owner's set J); an icon without a Raijin drawing keeps its glyph on the same badge.
  if has_icon{let color=if !e.enabled{crate::theme::muted()}else if hot{crate::theme::accent()}else{crate::theme::text()};let ir=Rect{left:d.rect.left+px(12.0),top:d.rect.top,right:d.rect.left+px(36.0),bottom:d.rect.bottom};crate::SetTextColor(d.dc,color);if !crate::icons::draw(d.dc,e.icon,&ir){crate::icons::badge(d.dc,&ir,color);glyph(e.icon,13.0,color,ir);}}
  let old=crate::SelectObject(d.dc,if FONT.is_null(){app().font}else{FONT});crate::SetBkMode(d.dc,1);crate::SetTextColor(d.dc,text);
  // A two-line row (the engine restart): the label above, a short accent note below.
  if let Some((label,note))=e.label.split_once('\n'){let mid=(d.rect.top+d.rect.bottom)/2;let left=d.rect.left+px(if has_icon{44.0}else{16.0});
   let mut r=Rect{left,top:d.rect.top+px(4.0),right:d.rect.right-px(14.0),bottom:mid+px(2.0)};crate::DrawTextW(d.dc,wide(label).as_ptr(),-1,&mut r,0x8828); // BOTTOM|SINGLELINE|NOPREFIX|END_ELLIPSIS
   crate::SelectObject(d.dc,crate::ui::cached_font(px(11.5),400,"Segoe UI"));crate::SetTextColor(d.dc,if e.enabled{crate::theme::accent()}else{crate::theme::muted()});
   let mut r=Rect{left,top:mid+px(3.0),right:d.rect.right-px(14.0),bottom:d.rect.bottom-px(4.0)};crate::DrawTextW(d.dc,wide(note).as_ptr(),-1,&mut r,0x8820);
   crate::SelectObject(d.dc,old);return Some(1);}
  let (label,key)=e.label.split_once('\t').unwrap_or((&e.label,""));
  let right=d.rect.right-px(if e.popup||e.checked{36.0}else{14.0});
  // A long label stops before its shortcut instead of running under it.
  let keys=if key.is_empty(){0}else{let mut k=Rect{left:0,top:0,right:0,bottom:0};crate::DrawTextW(d.dc,wide(key).as_ptr(),-1,&mut k,0xC20);k.right+px(12.0)}; // CALCRECT|SINGLELINE|NOPREFIX
  let mut r=Rect{left:d.rect.left+px(if has_icon{44.0}else{16.0}),top:d.rect.top,right:right-keys,bottom:d.rect.bottom};crate::DrawTextW(d.dc,wide(label).as_ptr(),-1,&mut r,0x8824);r.right=right; // VCENTER|SINGLELINE|NOPREFIX|END_ELLIPSIS
  if !key.is_empty(){crate::SetTextColor(d.dc,crate::theme::muted());crate::DrawTextW(d.dc,wide(key).as_ptr(),-1,&mut r,0x826);}
  crate::SelectObject(d.dc,old);
  if e.checked{glyph("\u{E73E}",12.0,crate::theme::accent(),Rect{left:d.rect.right-px(34.0),top:d.rect.top,right:d.rect.right-px(14.0),bottom:d.rect.bottom});}
  // Submenus: a theme-coloured chevron instead of the system arrow, which is drawn dark on any theme; excluding the item from the
  // clip region afterwards is the documented way to stop Windows painting its own arrow over it.
  if e.popup{
   if CHEVRON{glyph("\u{E76C}",10.0,crate::theme::muted(),Rect{left:d.rect.right-px(32.0),top:d.rect.top,right:d.rect.right-px(14.0),bottom:d.rect.bottom});}
   ExcludeClipRect(d.dc,d.rect.left,d.rect.top,d.rect.right,d.rect.bottom);}
  return Some(1);
 }None
}}
pub fn snapshot()->String{unsafe{format!("measures={};draws={};active={}\n",*(&raw const MEASURES),*(&raw const DRAWS),(*(&raw const ACTIVE)).len())}}
// Type-ahead (WM_MENUCHAR): the first letter selects the next matching item after the highlighted one, cycling; a single
// match runs at once (MNC_EXECUTE), several only move the highlight (MNC_SELECT), as standard Windows menus do.
pub unsafe fn character(key:usize,menu:Obj)->Option<isize>{unsafe{
 let key=char::from_u32((key&0xffff)as u32)?.to_ascii_lowercase();
 let found:Vec<&Entry>=(*(&raw const ACTIVE)).iter().map(|p|&*(*p as *const Entry)).filter(|e|e.parent==menu&&e.enabled&&e.label.chars().next().is_some_and(|c|c.to_ascii_lowercase()==key)).collect();
 if found.len()==1{return Some(found[0].position as isize|(2<<16));}
 let current=found.iter().position(|e|GetMenuState(menu,e.position,0x400)&0x80!=0); // MF_BYPOSITION, MF_HILITE
 let next=found.get(current.map_or(0,|i|(i+1)%found.len()))?;
 Some(next.position as isize|(3<<16))
}}
