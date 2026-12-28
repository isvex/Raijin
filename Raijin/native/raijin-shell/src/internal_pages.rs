// WPF0.9.20 Management page geometry: full-width native child content and
// event-driven scrolling. No WebView, executable HTML, bridge or new timer.
use crate::{app,webview::{Obj,Rect,wide}};
use std::ptr::{null,null_mut};
pub struct View{pub viewport:Obj,pub offset:i32,pub content:i32,pub background:Obj,pub card:Obj,header:Obj,body:Obj,section:Obj,strong:Obj,detail:Obj,rows:Vec<Placement>,cards:Vec<(i32,f32,f32,f32,f32)>,scale:f32,pub feedback:bool}
#[repr(C)]struct ScrollInfo{size:u32,mask:u32,min:i32,max:i32,page:u32,pos:i32,track:i32}
#[link(name="user32")]unsafe extern "system"{
    fn SetScrollInfo(h:Obj,bar:i32,info:*const ScrollInfo,repaint:i32)->i32;
    fn SetWindowPos(h:Obj,after:Obj,x:i32,y:i32,w:i32,ht:i32,flags:u32)->i32;
    fn RedrawWindow(h:Obj,r:*const Rect,rgn:Obj,flags:u32)->i32;
    fn GetScrollInfo(h:Obj,bar:i32,info:*mut ScrollInfo)->i32;
    fn GetWindowRect(h:Obj,rect:*mut Rect)->i32;fn GetSystemMetricsForDpi(index:i32,dpi:u32)->i32;fn GetDpiForWindow(h:Obj)->u32;
    fn GetWindowLongPtrW(h:Obj,index:i32)->isize;
    pub fn IsChild(parent:Obj,child:Obj)->i32;
    fn GetDlgItem(h:Obj,id:i32)->Obj;
    fn IsWindowEnabled(h:Obj)->i32;
    fn IsWindowVisible(h:Obj)->i32;
    fn GetGuiResources(process:Obj,flags:u32)->u32;
    fn IsDlgButtonChecked(dialog:Obj,id:i32)->u32;
    fn TrackMouseEvent(t:*mut TrackMouse)->i32;
}
#[repr(C)]pub struct TrackMouse{size:u32,flags:u32,window:Obj,hover:u32}
#[link(name="gdi32")]unsafe extern "system"{fn GetTextFaceW(dc:Obj,count:i32,name:*mut u16)->i32;}
#[derive(Clone,Copy,Debug)]struct Placement{id:i32,x:f32,y:f32,w:f32,h:f32}
// Sections are rounded cards (WPF SettingsCard): a header with an icon tile, then its rows indented inside the card.
pub const SECTIONS:[(i32,&[i32]);8]=[(300,&[301,302,303,304,305,306,743,744,745,746,747,748,796,797,798,370,371,372]),(310,&[311,312,313,360,361,362,363,364,365]),(330,&[331,332,333,109,334,335,336]),(207,&[112,113,114,117,118,133,134,135,136,137,760,761,762,763,764,765,766,767,768,107,116,132,130,131,108,710,711,712,713]),(208,&[102,103,104,105,106,716,717,718,719,720,721,722,723]),(209,&[100,101,724,725,726,727]),(210,&[91,120,121,122,123,124,92,730,731,732,733,734,735,736,737,738,739]),(211,&[215,212,214,216,341,342,343,344,345])];
pub fn in_card(id:i32)->bool{SECTIONS.iter().any(|(h,ids)|*h==id||ids.contains(&id))}
const MAX_WIDTH:f32=1040.0;
// Next Tech W: the rail stays in place while the page scrolls. The page scrolls by moving its whole window up, so rail items are
// drawn and hit-tested one scroll offset lower (in page coordinates), and the rail column repaints after each scroll step.
fn rail_y(head:i32,y:f32,h:f32)->f32{if (is_nav(head)&&(h-RAIL_ITEM).abs()<0.5)||(head==199&&h==SEARCH_H){y+app().settings_ui.as_ref().map_or(0.0,|d|d.view.offset as f32/app().scale.max(0.5))}else{y}}
const RAIL_W:f32=200.0;
const SETTINGS_SPLIT_WIDTH:f32=730.0;const RAIL_STEP:f32=44.0;const RAIL_ITEM:f32=40.0;const NAV_ITEM:f32=42.0;const LEVEL_H:f32=88.0; // Side menu and protection cards
// Settings pages, one shown at a time (icon, name, description, its section cards). Two more menu entries open tools: import and default browser.
pub const PAGES:[(&str,&str,&str,&[i32]);7]=[("\u{E790}","Appearance","Themes and website dark mode.",&[207]),("\u{E80A}","General","Browser layout, search and file saving.",&[300]),
    ("\u{E737}","Startup and tabs","What opens at startup and when tabs sleep.",&[310]),("\u{EA18}","Privacy & security","Ad blocking, tracking protection and browsing data.",&[208,330]),
    ("\u{E192}","Passwords & autofill","Saved sign-ins and passkeys.",&[209]),("\u{E72E}","Site permissions","What websites can ask to use.",&[210]),
    ("\u{E946}","About Raijin","Version and updates.",&[211])];
const NAV:usize=PAGES.len()+6; // the pages, two tools, then History, Bookmarks, Downloads and Extensions
// Concept A (owner, 2026-12-07): the side menu starts with a settings search; each group is a rounded card whose rows carry an icon.
pub const SEARCH_ID:i32=960;const SEARCH_H:f32=38.0;const PANEL_PAD:f32=18.0;const ROW_TILE:f32=48.0;
const LIBRARY:[(&str,&str);4]=[("History","\u{E81C}"),("Bookmarks","\u{E734}"),("Downloads","\u{E896}"),("Extensions","\u{EA86}")];
const ROW_ICONS:&[(i32,&str)]=&[(301,"\u{E737}"),(743,"\u{E734}"),(304,"\u{E721}"),(746,"\u{E72A}"),(796,"\u{E700}"),(370,"\u{E896}"),(311,"\u{E81C}"),(360,"\u{E708}"),(363,"\u{E916}"),
    (331,"\u{E74D}"),(334,"\u{E7B3}"),(212,"\u{E895}"),(341,"\u{E777}"),(343,"\u{E774}"),(710,"\u{E708}"),(712,"\u{E706}"),(714,"\u{EA18}"),(716,"\u{EA18}"),(718,"\u{E72E}"),
    (720,"\u{EA8F}"),(722,"\u{E71B}"),(724,"\u{E8D7}"),(726,"\u{E779}"),(730,"\u{E722}"),(732,"\u{E720}"),(734,"\u{E81D}"),(736,"\u{EA8F}"),(738,"\u{E77F}")];
// The third field identifies the existing control that starts the group.
pub const GROUP_HEADINGS: &[(i32, &str, i32)] = &[
    (780, "Browser layout", 303), (781, "Address bar", 306), (782, "File saving", 372),
    (783, "Startup", 313), (784, "Sleeping tabs", 362),
    (785, "Browser theme", 112), (786, "Website colors", 107),
    (787, "Protection", 102), (788, "Browsing data", 333),
    (789, "Saved sign-ins", 100), (790, "Permission controls", 91),
    (791, "Raijin updates", 215), (792, "Browser information", 345),
];
fn is_group_heading(id: i32) -> bool {
    GROUP_HEADINGS.iter().any(|&(heading, _, _)| id == heading)
}
fn control_stacks(width: f32, control_width: f32) -> bool {
    width - control_width - 24.0 < 160.0
}
fn is_nav(head:i32)->bool{(400..400+NAV as i32).contains(&head)}
unsafe fn create_category(window: Obj, id: i32, label: &str, glyph: &str) {
    unsafe {
        let button = crate::CreateWindowExW(
            0, wide("BUTTON").as_ptr(), wide(label).as_ptr(),
            0x5001_0002, // visible, tab stop, manual checkbox for the selected category
            0, 0, 0, 0, window, id as usize as Obj,
            crate::GetModuleHandleW(null()), null_mut(),
        );
        if !button.is_null() { crate::ui::style_page_link(button, wide(glyph)[0]); }
    }
}
pub unsafe fn create_categories(window: Obj) {
    unsafe {
        for (index, (glyph, title, _, _)) in PAGES.iter().enumerate() {
            create_category(window, 400+index as i32, title, glyph);
        }
        create_category(window, 400+PAGES.len() as i32, "Import browser data", "\u{E8B5}");
        create_category(window, 401+PAGES.len() as i32, "Make Raijin default", "\u{E774}");
        for (i, (label, glyph)) in LIBRARY.iter().enumerate() { create_category(window, 402+(PAGES.len()+i) as i32, label, glyph); }
        let search = crate::CreateWindowExW(0, wide("EDIT").as_ptr(), wide("").as_ptr(), 0x5001_0080, 0, 0, 1, 1, window, SEARCH_ID as usize as Obj, crate::GetModuleHandleW(null()), null_mut());
        if !search.is_null() { crate::ui::bare_edit(search); crate::ui::readable_cue(search); crate::SendMessageW(search, 0x1501, 1, wide("Search settings").as_ptr() as isize); } // EM_SETCUEBANNER
    }
}
pub unsafe fn category_command(id: i32) -> bool {
    if !is_nav(id) { return false; }
    unsafe {
        match (id-400) as usize {
            index if index < PAGES.len() => set_page(index),
            index if index == PAGES.len() => crate::importer::show(),
            index if index == PAGES.len()+1 => crate::defaultbrowser::request(),
            index if index == PAGES.len()+2 => crate::library::show(false),
            index if index == PAGES.len()+3 => crate::library::show(true),
            index if index == PAGES.len()+4 => crate::library::show_downloads(),
            _ => crate::extensions::show(),
        }
    }
    true
}
static mut PAGE:usize=0;
pub fn page()->usize{unsafe{*(&raw const PAGE)}.min(PAGES.len()-1)}
/// Show one settings page (from the side menu, a shortcut or the test channel).
pub unsafe fn set_page(p:usize){unsafe{if p>=PAGES.len(){return;}*(&raw mut PAGE)=p;crate::motion::glide_stop(crate::motion::SCROLL_PAGE);if let Some(d)=app().settings_ui.as_mut(){d.view.offset=0;}layout();redraw_all();}}
// WPF row controls (id, width, height, offset from the row top): dropdowns 190x32, toggles 42x22, buttons 35 high.
const CONTROLS:&[(i32,f32,f32,f32)]=&[(345,86.0,35.0,2.0),(362,42.0,22.0,0.0),(365,190.0,32.0,0.0),(372,42.0,22.0,0.0),(215,134.0,35.0,2.0),(216,42.0,22.0,9.0),(303,190.0,32.0,4.0),(306,190.0,32.0,4.0),(313,42.0,22.0,9.0),(333,69.0,35.0,2.0),(336,62.0,35.0,2.0),
    (107,42.0,22.0,0.0),(108,42.0,22.0,0.0),(102,42.0,22.0,0.0),(103,42.0,22.0,0.0),(104,42.0,22.0,0.0),(105,42.0,22.0,0.0),(106,42.0,22.0,0.0),(100,42.0,22.0,0.0),(101,42.0,22.0,0.0),(745,42.0,22.0,9.0),(748,42.0,22.0,9.0),(798,42.0,22.0,9.0),
    (120,42.0,22.0,0.0),(121,42.0,22.0,0.0),(122,42.0,22.0,0.0),(123,42.0,22.0,0.0),(124,42.0,22.0,0.0)];const PAD:f32=20.0;
const ROWS:&[(i32,i32,i32)]=&[(301,302,303),(304,305,306),(743,744,745),(746,747,748),(796,797,798),(311,312,313),(360,361,362),(363,364,365),(370,371,372),(331,332,333),(334,335,336),(212,214,215),(341,342,216),(343,344,345),
    (710,711,107),(712,713,108),(714,715,102),(716,717,103),(718,719,104),(720,721,105),(722,723,106),(724,725,100),(726,727,101),(730,731,120),(732,733,121),(734,735,122),(736,737,123),(738,739,124)];
// Settings > Appearance theme cards: up to three across, each the Welcome card's size.
const THEME_CARD_H:f32=108.0;
// Measure the actual localized static caption with the same font used by its control.
struct Measure{dc:Obj,label:Obj,detail:Obj,scale:f32,window:Obj}
impl Measure{
    fn new(window:Obj,scale:f32)->Self{unsafe{Self{dc:crate::CreateCompatibleDC(null_mut()),label:crate::CreateFontW(-(14.0*scale) as i32,0,0,0,600,0,0,0,1,0,0,5,0,wide("Segoe UI").as_ptr()),detail:crate::CreateFontW(-(13.0*scale) as i32,0,0,0,400,0,0,0,1,0,0,5,0,wide("Segoe UI").as_ptr()),scale,window}}}
    fn height(&self,id:i32,width:f32,label:bool)->f32{unsafe{
        let minimum=if label{17.0}else{18.0};if self.window.is_null()||self.dc.is_null(){return minimum;}
        let child=GetDlgItem(self.window,id);let mut text=[0u16;4096];let n=crate::GetWindowTextW(child,text.as_mut_ptr(),text.len() as i32);
        if n<=0{return minimum;}let old=crate::SelectObject(self.dc,if label{self.label}else{self.detail});
        let mut r=Rect{left:0,top:0,right:(width*self.scale).floor().max(1.0) as i32,bottom:0};crate::DrawTextW(self.dc,text.as_ptr(),n,&mut r,0xC10);crate::SelectObject(self.dc,old);
        (r.bottom as f32/self.scale).ceil().max(minimum)
    }}
}
impl Drop for Measure{fn drop(&mut self){unsafe{crate::DeleteObject(self.label);crate::DeleteObject(self.detail);crate::DeleteDC(self.dc);}}}
#[cfg(test)] fn arrange(width:f32,feedback:bool)->(Vec<Placement>,f32,Vec<(i32,f32,f32,f32,f32)>){arrange_main(width,feedback,null_mut(),1.0,None)}
// page None: every section on one page (the unit tests' full geometry check); Some(p): the side menu and that page's sections only.
fn arrange_main(width:f32,feedback:bool,window:Obj,scale:f32,page:Option<usize>)->(Vec<Placement>,f32,Vec<(i32,f32,f32,f32,f32)>){
    let paged=page.is_some();let shown=|head:i32|page.is_none_or(|p|PAGES[p].3.contains(&head));
    let measure=Measure::new(window,scale);
    let col=width.clamp(1.0,MAX_WIDTH);let margin=if width>MAX_WIDTH{(width-col)/2.0}else{0.0};let mut y;let mut rows=Vec::new();let mut cards:Vec<(i32,f32,f32,f32,f32)>=Vec::new();
    // Next Tech W: on wide pages the shortcut tiles become a navigation rail on the left and the cards sit beside it.
    let rail=col>=if paged{SETTINGS_SPLIT_WIDTH}else{900.0};let rail_x=margin;let (margin,col)=if rail{(margin+RAIL_W+24.0,col-RAIL_W-24.0)}else{(margin,col)};
    let narrow=col<480.0;
    let panel=std::cell::Cell::new(None::<f32>);let panels=std::cell::RefCell::new(Vec::<(f32,f32)>::new());
    let close=|y:&mut f32|->bool{if let Some(top)=panel.take(){let bottom=*y-2.0;panels.borrow_mut().push((top,bottom));*y=bottom;true}else{false}};
    let row=|id:i32,h:f32,rows:&mut Vec<Placement>,y:&mut f32|{
        if paged && let Some(&(heading, _, _)) = GROUP_HEADINGS.iter().find(|&&(_, _, start)| start == id) {
            if close(y) { *y += 22.0; }
            rows.push(Placement { id: heading, x: margin, y: *y, w: col.max(1.0), h: 23.0 });
            *y += 28.0;
            panel.set(Some(*y)); *y += 14.0; // The group's card starts here
        }
        let carded = paged && panel.get().is_some();
        let inset = if !paged && in_card(id) { PAD } else if carded { PANEL_PAD } else { 0.0 };
        let (x,w) = (margin+inset, (col-inset*2.0).max(1.0));
        let cards_ids=crate::settings::card_ids();
        if let Some(i)=cards_ids.iter().position(|t|*t==id){ // A grid of theme cards (built-in, then added)
            let n = cards_ids.len();
            let cols = if paged { (w / 166.0).floor().clamp(1.0, 4.0) as usize }
                else if w<420.0 { 1 } else if w<660.0 { 2 } else { 3 };
            let height = if paged { 78.0 } else { THEME_CARD_H };
            let cw = ((w-12.0*(cols as f32-1.0))/cols as f32).floor().max(1.0);
            let c = i%cols;
            rows.push(Placement { id, x:x+c as f32*(cw+12.0), y:*y, w:cw, h:height });
            if c==cols-1 || i==n-1 { *y+=height+12.0; }
            return;
        }
        if let Some(&(_,cw,ch,dy))=CONTROLS.iter().find(|c|c.0==id){rows.push(Placement{id,x:x+w-cw,y:*y+dy,w:cw,h:ch});return;} // Beside the row's label: no height of its own
        if let Some(&(label,desc,control))=ROWS.iter().find(|(l,d,_)|*l==id||*d==id){
            let control_width = CONTROLS.iter().find(|c|c.0==control).map_or(0.0, |c| c.1);
            let stacked = paged && control_width > 0.0 && control_stacks(w, control_width);
            let tile = if carded { ROW_TILE } else { 0.0 }; // the row's icon sits left of its title and help
            let words = (if stacked { w } else { w-control_width-24.0 } - tile).max(1.0);
            let h = measure.height(id, words, id==label);
            rows.push(Placement { id, x: x+tile, y:*y, w:words, h });
            if id==label {
                *y += h+3.0;
            } else {
                let top = rows.iter().rev().find(|r|r.id==label).unwrap().y;
                let mut bottom = *y+h;
                if let Some(c) = rows.iter_mut().find(|r|r.id==control) {
                    if stacked {
                        c.y = bottom+6.0;
                        bottom = c.y+c.h;
                    } else {
                        bottom = bottom.max(top+c.h);
                        c.y = top+(bottom-top-c.h)/2.0;
                    }
                }
                *y = bottom+if paged { 18.0 } else { 16.0 };
            }
            let _ = desc;
            return;
        }
        if id==crate::settings::REMOVE_THEME{rows.push(Placement{id,x,y:*y,w:w.min(200.0),h});*y+=h+12.0;return;} // A compact button under the cards
        if id==130{let half=((w-12.0)/2.0).max(1.0);rows.push(Placement{id,x,y:*y,w:half,h});rows.push(Placement{id:131,x:x+half+12.0,y:*y,w:half,h});}
        else if SECTIONS.iter().any(|(head,_)|*head==id){rows.push(Placement{id,x:x+42.0,y:*y+2.0,w:(w-42.0).max(1.0),h});} // Beside the icon tile
        else{rows.push(Placement{id,x,y:*y,w,h});}
        if h>0.0{*y+=h+12.0+if paged&&(id==109||id==130){6.0}else{0.0};} // This button (and the dark schedule) ends a row: the same room above the divider as the rows have
    };
    let section=|head:i32,body:&dyn Fn(&mut dyn FnMut(i32,f32)),rows:&mut Vec<Placement>,y:&mut f32,cards:&mut Vec<(i32,f32,f32,f32,f32)>|{
        let top=*y;let main=[300,310,330,211].contains(&head);
        if !paged {
            *y+=if main{18.0}else{PAD};
            row(head,if main{30.0}else{32.0},rows,y);
            *y+=if main{8.0}else{4.0};
        }
        body(&mut |id,h|row(id,h,rows,y));
        if paged && close(y) { *y += 18.0; }
        let bottom = if paged { *y } else { *y-12.0+PAD-if main{16.0}else{0.0} };
        cards.push((head,margin,top,col,bottom-top));
        *y=bottom+if paged { 4.0 } else { 18.0 };
    };
    y=10.0;
    if paged{
        // A settings page: the side menu (gear and "Settings", the pages, then the two tools), the page's title and description, its cards.
        if rail{cards.push((199,rail_x,y,RAIL_W,SEARCH_H));for i in 0..NAV{cards.push((400+i as i32,rail_x,y+76.0+i as f32*RAIL_STEP+if i>=PAGES.len(){17.0}else{0.0}+if i>=PAGES.len()+2{44.0}else{0.0},RAIL_W,RAIL_ITEM));}}
        else{let cols=if col<345.0{1}else if col<660.0{2}else{3};let tw=((col-8.0*(cols as f32-1.0))/cols as f32).floor();
            // Categories first; Import browser data and the default-browser item start their own row below a small gap, as the wide
            // menu keeps them under its divider (they are tools, not pages).
            let (item, step) = (36.0, 42.0);
            let pages=PAGES.len();let rows=pages.div_ceil(cols);let tools_y=y+rows as f32*step+8.0;
            for i in 0..NAV{let (x,top)=if i<pages{(i%cols,y+(i/cols) as f32*step)}else{let j=i-pages;(j%cols,tools_y+(j/cols) as f32*step)};cards.push((400+i as i32,margin+x as f32*(tw+8.0),top,tw,item));}
            y=tools_y+(NAV-pages).div_ceil(cols) as f32*step+12.0;}
        row(200,40.0,&mut rows,&mut y);y-=8.0;row(201,20.0,&mut rows,&mut y);y+=6.0;
    }else{
    let before=rows.len();row(200,40.0,&mut rows,&mut y);y-=10.0;row(201,20.0,&mut rows,&mut y);
    for p in rows[before..].iter_mut(){p.x+=58.0;p.w=(p.w-58.0).max(1.0);} // Beside the gear tile
    cards.push((199,margin,10.0,44.0,44.0)); // The header's gear tile
    if rail{for i in 0..6{cards.push((400+i as i32,rail_x,10.0+i as f32*56.0,RAIL_W,48.0));}y+=18.0;}else
    { // WPF shortcut tiles: three columns, 64 px high, 12 px apart
        let cols=if col<660.0{2}else{3};let tw=((col-12.0*(cols as f32-1.0))/cols as f32).floor();y+=18.0;
        for i in 0..6{cards.push((400+i as i32,margin+(i%cols) as f32*(tw+12.0),y+(i/cols) as f32*76.0,tw,64.0));}
        y+=(6.0/cols as f32).ceil()*76.0+22.0; // WPF leaves 35 px before the first card
    }}
    if shown(300){section(300,&|r|{r(303,0.0);r(301,23.0);r(302,22.0);r(745,0.0);r(743,23.0);r(744,22.0);r(306,0.0);r(304,23.0);r(305,22.0);r(748,0.0);r(746,23.0);r(747,22.0);r(798,0.0);r(796,23.0);r(797,22.0);r(372,0.0);r(370,0.0);r(371,0.0);},&mut rows,&mut y,&mut cards);}
    if shown(310){section(310,&|r|{r(313,0.0);r(311,23.0);r(312,22.0);r(362,0.0);r(360,0.0);r(361,0.0);r(365,0.0);r(363,0.0);r(364,0.0);},&mut rows,&mut y,&mut cards);}
    if shown(330)&&!paged{section(330,&|r|{r(333,0.0);r(331,23.0);r(332,22.0);r(109,40.0);r(336,0.0);r(334,23.0);r(335,22.0);},&mut rows,&mut y,&mut cards);}
    rows.push(Placement{id:110,x:0.0,y:0.0,w:0.0,h:0.0});rows.push(Placement{id:111,x:0.0,y:0.0,w:0.0,h:0.0}); // Old duplicates, hidden
    if !paged{row(90,if narrow{96.0}else{48.0},&mut rows,&mut y);}
    // Appearance: the theme cards, then WPF rows (title, help, switch); the website mode list and schedule stay under the dark-mode row.
    if shown(207){section(207,&|r|{for id in crate::settings::card_ids(){r(id,0.0);}if crate::settings::remove_shown(){r(crate::settings::REMOVE_THEME,35.0);}r(107,0.0);r(710,23.0);r(711,22.0);r(116,32.0);r(132,if narrow{96.0}else{48.0});r(130,30.0);r(108,0.0);r(712,23.0);r(713,22.0);},&mut rows,&mut y,&mut cards);}
    if shown(208){section(208,&|r|{r(102,0.0);for (c,l,d) in [(103,716,717),(104,718,719),(105,720,721),(106,722,723)]{r(c,0.0);r(l,23.0);r(d,22.0);}},&mut rows,&mut y,&mut cards);}
    if shown(209){section(209,&|r|{for (c,l,d) in [(100,724,725),(101,726,727)]{r(c,0.0);r(l,23.0);r(d,22.0);}},&mut rows,&mut y,&mut cards);}
    if shown(210){section(210,&|r|{r(91,72.0);for i in 0..5{r(120+i,0.0);r(730+2*i,23.0);r(731+2*i,22.0);}r(92,if narrow{96.0}else{56.0});},&mut rows,&mut y,&mut cards);}
    if shown(211){section(211,&|r|{r(215,0.0);r(212,23.0);r(214,22.0);r(216,0.0);r(341,23.0);r(342,22.0);r(345,0.0);r(343,23.0);r(344,22.0);},&mut rows,&mut y,&mut cards);}
    if paged&&shown(330){section(330,&|r|{r(333,0.0);r(331,23.0);r(332,22.0);r(109,40.0);r(336,0.0);r(334,23.0);r(335,22.0);},&mut rows,&mut y,&mut cards);} // Browsing data under the protection card
    // Next Tech W: the Balanced / Strict protection cards lead the privacy card. They are the only visible strict-tracking control
    // (2026-12-01 review): the switch has no row of its own; it stays as the cards' keyboard and screen-reader control, at zero size.
    for (i,&(top,bottom)) in panels.borrow().iter().enumerate(){cards.push((900+i as i32,margin,top,col,bottom-top));}
    if let Some((y0,x0))=rows.iter().find(|r|r.id==716).map(|r|(r.y,r.x)){
        let (x0,top0)=if paged{(margin,y0-14.0)}else{(x0,y0)}; // Paged: the cards stand above the group's card, at its edges
        let stacked = paged && col < 440.0;
        let dy = if stacked { 2.0*LEVEL_H+32.0 } else { LEVEL_H+20.0 };
        for r in rows.iter_mut(){if r.y>=y0-0.5&&r.id!=102{r.y+=dy;}}
        if let Some(s)=rows.iter_mut().find(|r|r.id==102){*s=Placement{id:102,x:x0,y:y0,w:0.0,h:0.0};}
        for c in cards.iter_mut(){if is_nav(c.0)||c.0==199{continue;}if c.2>y0{c.2+=dy;}else if c.0==208{c.4+=dy;}else if c.0>=900&&c.2+c.4>y0{c.2+=dy;}}
        let w=(col-if paged { 0.0 } else { PAD*2.0 }).max(1.0);let half=((w-12.0)/2.0).max(1.0);
        if stacked {
            cards.push((450,x0,top0,w,LEVEL_H));
            cards.push((451,x0,top0+LEVEL_H+12.0,w,LEVEL_H));
        } else {
            cards.push((450,x0,top0,half,LEVEL_H));
            cards.push((451,x0+half+12.0,top0,half,LEVEL_H));
        }
        y+=dy;
    }
    // Paged Settings saves every choice at once: no Apply note or buttons (owner, 2026-12-05).
    row(140,if feedback{88.0}else{0.0},&mut rows,&mut y);
    let w=col;let margin_out=margin;
    for r in rows.iter_mut().filter(|r|r.id==215){r.w=r.w.min(260.0);} // A button, not a full-width bar (109: layout(), its private label is longer)
    let button=120.0f32.min((w-12.0).max(2.0)/2.0);
    if !paged{rows.push(Placement{id:2,x:margin_out+w-button*2.0-12.0,y,w:button,h:40.0});rows.push(Placement{id:1,x:margin_out+w-button,y,w:button,h:40.0});}(rows,y+if paged{24.0}else{64.0},cards)
}
#[cfg(test)] fn placements(width:f32,feedback:bool)->(Vec<Placement>,f32){let (rows,h,_)=arrange(width,feedback);(rows,h)}

fn page_arrange(width:f32,feedback:bool)->(Vec<Placement>,f32,Vec<(i32,f32,f32,f32,f32)>){
    if !crate::settings::privacy_page(){return arrange_main(width,feedback,app().settings_ui.as_ref().map_or(null_mut(),|d|d.window),app().scale.max(0.5),Some(page()));}
    privacy_arrange(width)
}
fn page_placements(width:f32,feedback:bool)->(Vec<Placement>,f32){let (rows,h,_)=page_arrange(width,feedback);(rows,h)}
fn privacy_arrange(width:f32)->(Vec<Placement>,f32,Vec<(i32,f32,f32,f32,f32)>){
    let width=width.max(1.0);let mut rows=vec![Placement{id:200,x:62.0,y:10.0,w:(width-62.0).max(1.0),h:40.0},Placement{id:201,x:62.0,y:54.0,w:(width-62.0).max(1.0),h:42.0}];
    let mut y=100.0;
    // Measure the real wrapped Segoe UI text, then use WPF's 20-DIP note line spacing.
    let scale=app().scale.max(0.5);
    let dc=unsafe{crate::CreateCompatibleDC(null_mut())};
    let font=unsafe{crate::CreateFontW(-(13.0*scale) as i32,0,0,0,400,0,0,0,1,0,0,5,0,wide("Segoe UI").as_ptr())};
    let old=unsafe{crate::SelectObject(dc,font)};
    let measure=|text:&str|{let mut r=Rect{left:0,top:0,right:(width*scale) as i32,bottom:0};unsafe{crate::DrawTextW(dc,wide(text).as_ptr(),-1,&mut r,0xC10);}r.bottom.max(1)};
    let line=measure("M");
    for (id,h,gap) in [(500,18.0,12.0),(501,32.0,6.0),(502,0.0,22.0),(503,28.0,14.0),(504,0.0,22.0),(529,18.0,12.0),(530,32.0,6.0),(532,28.0,8.0),(531,0.0,10.0),(533,28.0,22.0),(505,28.0,14.0),(506,0.0,22.0),(507,28.0,8.0),(508,39.0,8.0),(527,39.0,8.0),(528,39.0,18.0),(509,18.0,18.0),(510,0.0,22.0),(511,28.0,20.0),(512,28.0,14.0),(513,24.0,8.0),(514,32.0,12.0),(515,0.0,18.0),(516,28.0,12.0),(517,0.0,18.0),(518,28.0,12.0),(519,39.0,18.0),(520,28.0,12.0),(521,0.0,18.0),(522,0.0,18.0),(526,39.0,8.0),(523,39.0,8.0),(524,39.0,12.0),(525,48.0,12.0)]{
        let note=crate::settings::PRIVACY_NOTES.iter().find(|(i,_)|*i==id).map(|(_,t)|*t);
        // The custom secure DNS address box takes room only while Custom is chosen.
        let (h,gap)=if id==532&&!crate::settings::custom_dns_shown(){(0.0,0.0)}else{(h,gap)};
        let h=if let Some(text)=note{((measure(text)+line-1)/line).max(1) as f32*20.0}else if [503,505,507,511,512,516,518,520,533].contains(&id)&&width<600.0{48.0}else{h};
        let w=if [508,519,523,524,526,527,528].contains(&id){width.min(if id==519{260.0}else{180.0})}else{width};
        rows.push(Placement{id,x:0.0,y,w,h});y+=h+gap;
    }
    unsafe{crate::SelectObject(dc,old);crate::DeleteObject(font);crate::DeleteDC(dc);}
    (rows,y+18.0,vec![(198,0.0,12.0,46.0,46.0)])
}
const ICONS:[(i32,&str);8]=[(300,"\u{E80A}"),(310,"\u{E737}"),(330,"\u{E7B3}"),(207,"\u{E790}"),(208,"\u{EA18}"),(209,"\u{E72E}"),(210,"\u{E8D7}"),(211,"\u{E946}")];
// The Settings page background: app colour, then each section as a rounded card with its icon tile (WPF SettingsCard).
fn update_track(view: &View) -> Option<crate::ui::Rect> {
    let row = view.rows.iter().find(|row| row.id == 214)?;
    let scale = view.scale;
    let px = |value: f32| (value * scale) as i32;
    Some(crate::ui::Rect {
        left: px(row.x), top: px(row.y + row.h + 2.0),
        right: px(row.x + row.w.min(280.0)), bottom: px(row.y + row.h + 6.0),
    })
}
pub unsafe fn invalidate_update_track() {
    unsafe {
        if let Some(d) = app().settings_ui.as_ref()
            && let Some(r) = update_track(&d.view)
        {
            crate::InvalidateRect(d.window, &Rect { left: r.left, top: r.top, right: r.right, bottom: r.bottom }, 0);
        }
    }
}
#[link(name="gdi32")]unsafe extern "system"{fn GetClipBox(dc:Obj,r:*mut Rect)->i32;}
pub unsafe fn paint_cards(dc:Obj){unsafe{
    let Some(d)=&app().settings_ui else{return;};let mut r=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(d.window,&mut r);
    crate::FillRect(dc,&r,d.view.background);
    let scale=app().scale.max(0.5);let cards=&d.view.cards;
    let px=|f:f32|(f*scale) as i32;
    let mut part=Rect{left:0,top:0,right:0,bottom:0};let all=GetClipBox(dc,&mut part)==0; // Only what is being drawn: the antialiased shapes are the slow part
    let seen=|top:i32,bottom:i32|all||(bottom>=part.top&&top<=part.bottom);
    let paged = d.kind != crate::settings::Page::Privacy;
    if paged {
        for &(_,x,y,w,h) in cards.iter().filter(|c|c.0>=900&&seen(px(c.2),px(c.2+c.4))) { // the group cards
            crate::ui::round_rect(dc,&crate::ui::Rect{left:px(x),top:px(y),right:px(x+w)-1,bottom:px(y+h)-1},14.0*scale,Some(crate::theme::surface()),Some((crate::theme::line(),1.0)));
        }
        for &(label,glyph) in ROW_ICONS { // each row's icon, centred on its title and help
            let (Some(l),Some(&(_,desc,_)))=(d.view.rows.iter().find(|r|r.id==label),ROWS.iter().find(|r|r.0==label)) else{continue};
            let Some(dr)=d.view.rows.iter().find(|r|r.id==desc) else{continue};
            if l.w<=1.0 && l.h<=1.0 {continue;}
            let size=px(34.0);let mid=px((l.y+dr.y+dr.h)/2.0);if !seen(mid-size,mid+size){continue;}let left=px(l.x-ROW_TILE);
            let tile=crate::ui::Rect{left,top:mid-size/2,right:left+size,bottom:mid-size/2+size};
            let engine=if label==343{crate::engine_update::settings_glyph()}else{None}; // Engine row: restart arrow or amber warning (approved previews 2a/2b)
            let (glyph,warn)=engine.map_or((glyph,None),|e|(e.0,e.1));
            crate::ui::round_rect(dc,&tile,9.0*scale,Some(warn.map_or_else(tint,|c|crate::mix_color(crate::theme::surface(),c,0.17))),None);
            let old=crate::SelectObject(dc,crate::ui::cached_font((16.0*scale) as i32,400,"Segoe Fluent Icons"));crate::SetBkMode(dc,1);crate::SetTextColor(dc,warn.unwrap_or_else(teal));
            let g=wide(glyph);let mut tr=Rect{left:tile.left,top:tile.top,right:tile.right,bottom:tile.bottom};crate::DrawTextW(dc,g.as_ptr(),g.len() as i32-1,&mut tr,0x25);crate::SelectObject(dc,old);
        }
        let brush = crate::CreateSolidBrush(crate::theme::line());
        let mut previous_row = false;
        for row in &d.view.rows {
            if is_group_heading(row.id) {
                previous_row = false;
            } else if ROWS.iter().any(|&(label, _, _)| row.id == label) {
                if previous_row && let Some(section) = cards.iter().find(|c| {
                    SECTIONS.iter().any(|(head, ids)| *head == c.0 && ids.contains(&row.id))
                }) {
                    let top = px(row.y-9.0);
                    let line = Rect { left: px(section.1+PANEL_PAD), top, right: px(section.1+section.3-PANEL_PAD), bottom: top+1 };
                    crate::FillRect(dc, &line, brush);
                }
                previous_row = true;
            }
        }
        crate::DeleteObject(brush);
    }
    if let Some(&(_,x,_,w,_)) = cards.iter().find(|c|is_nav(c.0)&&(c.4-RAIL_ITEM).abs()<0.5) {
        let left = px(x+w+10.0);
        let top = d.view.offset+px(10.0);
        let brush = crate::CreateSolidBrush(crate::theme::line());
        crate::FillRect(dc, &Rect{left, top, right:left+1, bottom:r.bottom}, brush);
        crate::DeleteObject(brush);
    }
    for &(head,x,y,w,h) in cards{let y=rail_y(head,y,h);
        if head==199&&paged{ // The side menu's search box (the edit sits inside it), with its glyph and shortcut hint
            let frame=crate::ui::Rect{left:px(x),top:px(y),right:px(x+w),bottom:px(y+h)};
            let focused=GetDlgItem(d.window,SEARCH_ID)==crate::GetFocus();
            crate::ui::round_rect(dc,&frame,11.0*scale,Some(crate::theme::input()),Some((if focused{crate::theme::accent()}else{crate::theme::line()},1.0)));
            crate::SetBkMode(dc,1);crate::SetTextColor(dc,crate::theme::muted());
            let old=crate::SelectObject(dc,crate::ui::cached_font((14.0*scale) as i32,400,"Segoe Fluent Icons"));
            let mut gr=Rect{left:frame.left+px(10.0),top:frame.top,right:frame.left+px(32.0),bottom:frame.bottom};crate::DrawTextW(dc,wide("\u{E721}").as_ptr(),-1,&mut gr,0x25);
            crate::SelectObject(dc,crate::ui::cached_font((11.0*scale) as i32,400,"Segoe UI"));
            let key=crate::ui::Rect{left:frame.right-px(52.0),top:frame.top+px(9.0),right:frame.right-px(10.0),bottom:frame.bottom-px(9.0)};
            crate::ui::round_rect(dc,&key,5.0*scale,None,Some((crate::theme::line(),1.0)));
            let mut kr=Rect{left:key.left,top:key.top,right:key.right,bottom:key.bottom};crate::DrawTextW(dc,wide("Ctrl F").as_ptr(),-1,&mut kr,0x25);
            crate::SelectObject(dc,old);continue;}
        if paged&&(head==400||head==402+PAGES.len() as i32)&&(h-RAIL_ITEM).abs()<0.5{ // Section names over the menu
            let old=crate::SelectObject(dc,crate::ui::cached_font((11.0*scale) as i32,600,"Segoe UI"));crate::SetBkMode(dc,1);crate::SetTextColor(dc,crate::theme::muted());
            let mut tr=Rect{left:px(x+12.0),top:px(y-26.0),right:px(x+w),bottom:px(y-6.0)};crate::DrawTextW(dc,wide(if head==400{"SETTINGS"}else{"LIBRARY"}).as_ptr(),-1,&mut tr,0x24);crate::SelectObject(dc,old);}
        if head==400+PAGES.len() as i32&&(h-RAIL_ITEM).abs()<0.5{let b=crate::CreateSolidBrush(crate::theme::line());crate::FillRect(dc,&Rect{left:px(x+12.0),top:px(y-10.0),right:px(x+w-12.0),bottom:px(y-10.0)+1},b);crate::DeleteObject(b);} // Pages, then tools
        if paged && is_nav(head){continue;} // The real native category buttons paint themselves.
        if head==198 || head==199 || is_nav(head){paint_tile(dc,head,px(x),px(y),px(w),px(h),scale);continue;}
        if head==450||head==451{paint_level(dc,d.window,head==451,px(x),px(y),px(w),px(h),scale);continue;}
        if paged { continue; }
        crate::ui::page_panel(dc,&crate::ui::Rect{left:px(x),top:px(y),right:px(x+w),bottom:px(y+h)},crate::theme::surface());
        let main=[300,310,330,211].contains(&head);
        let (tx,ty)=(px(x+PAD),px(y+if main{18.0}else{PAD}));let tile=crate::ui::Rect{left:tx,top:ty,right:tx+px(30.0),bottom:ty+px(30.0)};
        if main||[207,208,209,210].contains(&head){let brush=crate::CreateSolidBrush(crate::theme::line());if let Some((_,ids))=SECTIONS.iter().find(|s|s.0==head){let labels=d.view.rows.iter().filter(|r|ids.contains(&r.id)&&ROWS.iter().any(|(l,_,_)|*l==r.id));for row in labels.skip(1){let line=Rect{left:px(x+PAD),top:px(row.y-8.0),right:px(x+w-PAD),bottom:px(row.y-8.0)+1};crate::FillRect(dc,&line,brush);}}crate::DeleteObject(brush);}
        crate::ui::round_rect(dc,&tile,9.0*scale,Some(tint()),None);
        if let Some((_,glyph))=ICONS.iter().find(|(h,_)|*h==head){
            let font=crate::ui::cached_font((17.0*scale) as i32,400,"Segoe Fluent Icons");let old=crate::SelectObject(dc,font);
            crate::SetBkMode(dc,1);crate::SetTextColor(dc,teal());let g=wide(glyph);let mut tr=Rect{left:tile.left,top:tile.top,right:tile.right,bottom:tile.bottom};crate::DrawTextW(dc,g.as_ptr(),g.len() as i32-1,&mut tr,0x1|0x4|0x20);
            crate::SelectObject(dc,old);
        }
    }
    if let Some(percent) = crate::appupdate::download_progress()
        && let Some(track) = update_track(&d.view)
    {
        let radius = 2.0 * scale;
        crate::ui::round_rect(dc, &track, radius, Some(crate::theme::line()), None);
        let fill = (track.right - track.left) * percent as i32 / 100;
        if fill > 0 {
            let bar = crate::ui::Rect { right: track.left + fill, ..track };
            crate::ui::round_rect(dc, &bar, radius, Some(crate::theme::accent()), None);
        }
    }
}}
// WPF shortcut tiles under the title: an icon tile, the name and one line of help (and the gear tile beside the title).
fn teal()->u32{crate::theme::accent()} // Charge: the pages take the theme accent (was a fixed teal)
// The icon tile fill: the card colour with 17 % brand teal on it.
pub(crate) fn tint()->u32{let s=crate::theme::surface();let mix=|a:u32,b:u32|((a as f32*0.83+b as f32*0.17).round() as u32)&0xFF;mix(s&0xFF,teal()&0xFF)|(mix((s>>8)&0xFF,(teal()>>8)&0xFF)<<8)|(mix((s>>16)&0xFF,(teal()>>16)&0xFF)<<16)}
const TILES:[(&str,&str,&str);6]=[("\u{E790}","Browser theme","Nine themes, from glass to dark"),("\u{E72E}","Privacy & security","Ad blocking and protection"),("\u{E708}","Website dark mode","Darken sites, set a schedule"),("\u{E192}","Passwords & autofill","Saved sign-ins and passkeys"),("\u{E8B5}","Import browser data","From Chrome or Edge"),("\u{E774}","Make Raijin default","Use Raijin for links and files")];
unsafe fn paint_tile(dc:Obj,head:i32,x:i32,y:i32,w:i32,h:i32,scale:f32){unsafe{
    let font=|size:f32,weight:i32,face:&'static str|crate::ui::cached_font((size*scale) as i32,weight,face); // reused fonts: nothing to delete
    let draw=|dc:Obj,f:Obj,color:u32,r:Rect,flags:u32,t:&str|{let old=crate::SelectObject(dc,f);crate::SetBkMode(dc,1);crate::SetTextColor(dc,color);let w=wide(t);let mut rr=r;crate::DrawTextW(dc,w.as_ptr(),w.len() as i32-1,&mut rr,flags|0x800);crate::SelectObject(dc,old);};
    let icons=font(18.0,400,"Segoe Fluent Icons");
    if head==198||head==199{
        let tile=crate::ui::Rect{left:x,top:y,right:x+w,bottom:y+h};crate::ui::round_rect(dc,&tile,12.0*scale,Some(tint()),None);
        draw(dc,icons,teal(),Rect{left:x,top:y,right:x+w,bottom:y+h},0x1|0x4|0x20,if head==198{"\u{E72E}"}else{"\u{E713}"});return;
    }
    if (h as f32)<=(NAV_ITEM+0.5)*scale{ // A side-menu entry: plain icon and name; the open page is filled with an accent mark
        let i=(head-400) as usize;let open=i==page();
        let dynamic=(i==PAGES.len()+1).then(crate::defaultbrowser::tile_text);
        let (glyph,title)=if i<PAGES.len(){(PAGES[i].0,PAGES[i].1)}else if i==PAGES.len(){("\u{E8B5}","Import browser data")}else{("\u{E774}",dynamic.as_ref().map_or("Make Raijin default",|d|d.0.as_str()))};
        let rest=if (h as f32)>(RAIL_ITEM+0.5)*scale{crate::theme::surface()}else{crate::theme::app_bg()}; // Narrow pages: the menu sits as buttons above the page
        crate::ui::round_rect(dc,&crate::ui::Rect{left:x,top:y,right:x+w,bottom:y+h},10.0*scale,Some(if open{crate::theme::selected()}else{crate::mix_color(rest,crate::theme::hover(),hover_amount(head))}),None);
        if open{crate::ui::round_rect(dc,&crate::ui::Rect{left:x,top:y+(11.0*scale) as i32,right:x+(3.0*scale) as i32,bottom:y+h-(11.0*scale) as i32},2.0*scale,Some(teal()),None);}
        let ix=x+(14.0*scale) as i32;draw(dc,font(16.0,400,"Segoe Fluent Icons"),if open{teal()}else{crate::theme::text()},Rect{left:ix,top:y,right:ix+(20.0*scale) as i32,bottom:y+h},0x1|0x4|0x20,glyph);
        draw(dc,font(14.0,if open{600}else{400},"Segoe UI"),crate::theme::text(),Rect{left:ix+(32.0*scale) as i32,top:y,right:x+w-(8.0*scale) as i32,bottom:y+h},0x8024,title);return;
    }
    let (glyph,title,help)=TILES[(head-400) as usize];
    let dynamic=if head==405{Some(crate::defaultbrowser::tile_text())}else{None};
    let (title,help)=match &dynamic{Some((t,h))=>(t.as_str(),*h),None=>(title,help)};
    if (h as f32)<56.0*scale{ // Next Tech W: a rail item (icon tile and name)
        crate::ui::round_rect(dc,&crate::ui::Rect{left:x,top:y,right:x+w,bottom:y+h},14.0*scale,Some(crate::mix_color(crate::theme::surface(),crate::theme::hover(),hover_amount(head))),None);
        let (tx,ty,ts)=(x+(10.0*scale) as i32,y+(h-(32.0*scale) as i32)/2,(32.0*scale) as i32);
        crate::ui::round_rect(dc,&crate::ui::Rect{left:tx,top:ty,right:tx+ts,bottom:ty+ts},10.0*scale,Some(tint()),None);
        draw(dc,icons,teal(),Rect{left:tx,top:ty,right:tx+ts,bottom:ty+ts},0x1|0x4|0x20,glyph);
        let bold=font(14.0,400,"Segoe UI");draw(dc,bold,crate::theme::text(),Rect{left:tx+ts+(12.0*scale) as i32,top:y,right:x+w-(8.0*scale) as i32,bottom:y+h},0x8024,title);return;
    }
    crate::ui::round_rect(dc,&crate::ui::Rect{left:x,top:y,right:x+w,bottom:y+h},10.0*scale,Some(crate::mix_color(crate::theme::surface(),crate::theme::hover(),hover_amount(head))),Some((crate::theme::line(),1.0)));
    let (tx,ty,ts)=(x+(14.0*scale) as i32,y+(12.0*scale) as i32,(40.0*scale) as i32);
    crate::ui::round_rect(dc,&crate::ui::Rect{left:tx,top:ty,right:tx+ts,bottom:ty+ts},10.0*scale,Some(tint()),None);
    draw(dc,icons,teal(),Rect{left:tx,top:ty,right:tx+ts,bottom:ty+ts},0x1|0x4|0x20,glyph);
    let (bold,small)=(font(14.0,600,"Segoe UI"),font(12.0,400,"Segoe UI"));
    let text_x=x+(65.0*scale) as i32;
    draw(dc,bold,crate::theme::text(),Rect{left:text_x,top:y+(13.0*scale) as i32,right:x+w-(10.0*scale) as i32,bottom:y+(33.0*scale) as i32},0x8024,title);
    draw(dc,small,crate::theme::muted(),Rect{left:text_x,top:y+(34.0*scale) as i32,right:x+w-(10.0*scale) as i32,bottom:y+(52.0*scale) as i32},0x8024,help);
}}
// Next Tech W: a protection level card. The chosen one (from the strict-tracking switch) has the accent edge and a tinted fill.
unsafe fn paint_level(dc:Obj,window:Obj,strict:bool,x:i32,y:i32,w:i32,h:i32,scale:f32){unsafe{
    // The newly chosen card takes the tint and accent edge while the other lets go (160 ms); idle, the chosen card is fully lit.
    let chosen=(IsDlgButtonChecked(window,102)==1)==strict;let p=*(&raw const LEVEL);let amt=if chosen{p.0}else{1.0-p.0};let on=amt>0.5;
    let enabled=IsWindowEnabled(GetDlgItem(window,102))!=0; // Private windows: always Strict, the cards only show it
    let rest=crate::mix_color(crate::theme::surface(),crate::theme::hover(),if enabled{hover_amount(if strict{451}else{450})}else{0.0});
    crate::ui::round_rect(dc,&crate::ui::Rect{left:x,top:y,right:x+w,bottom:y+h},16.0*scale,Some(crate::mix_color(rest,tint(),amt)),Some((crate::mix_color(crate::theme::line(),teal(),amt),1.0+amt)));
    if on&&crate::GetFocus() as usize==GetDlgItem(window,102) as usize&&crate::SendMessageW(window,0x0129,0,0)&1==0{let i=(4.0*scale) as i32;crate::ui::round_rect(dc,&crate::ui::Rect{left:x+i,top:y+i,right:x+w-i,bottom:y+h-i},(16.0*scale-i as f32).max(2.0),None,Some((crate::theme::text(),2.0*scale)));} // keyboard focus
    let font=|size:f32,weight:i32|crate::ui::cached_font((size*scale) as i32,weight,"Segoe UI");
    let (bold,small)=(font(16.0,600),font(13.0,400));crate::SetBkMode(dc,1);
    let p=|v:f32|(v*scale) as i32;
    let old=crate::SelectObject(dc,bold);crate::SetTextColor(dc,if enabled||on{crate::theme::text()}else{crate::theme::muted()});let t=wide(if strict{"Strict"}else{"Balanced"});let mut r=Rect{left:x+p(18.0),top:y+p(14.0),right:x+w-p(40.0),bottom:y+p(38.0)};crate::DrawTextW(dc,t.as_ptr(),-1,&mut r,0x8824);
    if on{crate::SelectObject(dc,crate::ui::cached_font((16.0*scale) as i32,400,"Segoe Fluent Icons"));crate::SetTextColor(dc,teal());let c=wide("\u{E73E}");let mut cr=Rect{left:x+w-p(40.0),top:y+p(14.0),right:x+w-p(14.0),bottom:y+p(38.0)};crate::DrawTextW(dc,c.as_ptr(),-1,&mut cr,0x25);crate::SelectObject(dc,small);}else{crate::SelectObject(dc,small);}
    crate::SetTextColor(dc,crate::theme::muted());let t=wide(if strict{"Blocks more trackers. Some sign-ins may break."}else{"Blocks ads and known trackers. Fewest site problems."});let mut r=Rect{left:x+p(18.0),top:y+p(42.0),right:x+w-p(14.0),bottom:y+h-p(8.0)};crate::DrawTextW(dc,t.as_ptr(),-1,&mut r,0x0810);
    crate::SelectObject(dc,old);
}}
/// Which protection card (Strict: true) is under a point of the page window.
pub fn level_at(x:i32,y:i32)->Option<bool>{{
    let d=app().settings_ui.as_ref()?;if unsafe{IsWindowEnabled(GetDlgItem(d.window,102))}==0{return None;} /* fixed in private windows */let scale=app().scale.max(0.5);
    d.view.cards.iter().find(|(h,cx,cy,w,hh)|(*h==450||*h==451)&&(x as f32)>=cx*scale&&(x as f32)<(cx+w)*scale&&(y as f32)>=cy*scale&&(y as f32)<(cy+hh)*scale).map(|(h,..)|*h==451)
}}
// Next Tech motion: the shortcut tiles / rail items and the protection cards light up under the pointer with a 120 ms fade. The card left
// behind fades out as the next one lights up; frames run only while something changes; with Windows animations off the highlight switches at once.
static mut LEVEL:(f32,u64)=(1.0,0); // protection-card change: progress 0..1, last step
/// The strict-tracking switch gained or lost focus: the chosen card shows or drops its focus ring.
pub unsafe fn level_repaint(){unsafe{repaint_card(450);repaint_card(451);}}
pub unsafe fn level_changed(){unsafe{let Some(_)=app().settings_ui.as_ref()else{return};let l=&mut *(&raw mut LEVEL);
    if !crate::motion::enabled(){l.0=1.0;repaint_card(450);repaint_card(451);return;}
    *l=(0.0,crate::motion::now());crate::motion::count_start();crate::vsync::run(crate::vsync::CARDS,cards_step);}}
unsafe fn cards_step()->bool{unsafe{if app().settings_ui.is_none(){return false;}let a=(*(&raw const LEVEL)).0<1.0&&level_step();let b=hover_step();a||b}}
unsafe fn level_step()->bool{unsafe{let l=&mut *(&raw mut LEVEL);
    let now=crate::motion::now();l.0=(l.0+now.saturating_sub(l.1) as f32/160.0).min(1.0);l.1=now;crate::motion::count_frame();
    repaint_card(450);repaint_card(451);l.0<1.0}}
/// The pointer is over a card that does something (hand cursor).
pub fn hover_active()->bool{unsafe{(*(&raw const HOVER)).0!=0}}
static mut HOVER:(i32,f32,f32,u64)=(0,0.0,0.0,0); // card, amount, target, last step
static mut LEFT:(i32,f32)=(0,0.0); // the card the pointer just left for another: still fading out
pub fn hover_amount(head:i32)->f32{let h=unsafe{*(&raw const HOVER)};if h.0==head{h.1}else{let l=unsafe{*(&raw const LEFT)};if l.0==head{l.1}else{0.0}}}
fn card_rect(head:i32)->Option<Rect>{{let d=app().settings_ui.as_ref()?;let s=app().scale.max(0.5);d.view.cards.iter().find(|c|c.0==head).map(|&(hd,x,y,w,h)|(hd,x,rail_y(hd,y,h),w,h)).map(|(_,x,y,w,h)|Rect{left:(x*s) as i32-1,top:(y*s) as i32-1,right:((x+w)*s) as i32+2,bottom:((y+h)*s) as i32+2})}}
unsafe fn repaint_card(head:i32){unsafe{if let (Some(d),Some(r))=(app().settings_ui.as_ref(),card_rect(head)){crate::InvalidateRect(d.window,&r,0);}}}
unsafe fn hover_go(){unsafe{let Some(_)=app().settings_ui.as_ref()else{return};let h=&mut *(&raw mut HOVER);
    if !crate::motion::enabled(){h.1=h.2;repaint_card(h.0);let l=&mut *(&raw mut LEFT);if l.0!=0{let old=l.0;*l=(0,0.0);repaint_card(old);}if h.1==0.0{h.0=0;}return;}
    h.3=crate::motion::now();crate::motion::count_start();crate::vsync::run(crate::vsync::CARDS,cards_step);}}
pub unsafe fn hover_at(l:isize){unsafe{
    let Some(d)=app().settings_ui.as_ref()else{return};let (x,y)=((l&0xFFFF) as i16 as f32,((l>>16)&0xFFFF) as i16 as f32);let s=app().scale.max(0.5);
    let levels=IsWindowEnabled(GetDlgItem(d.window,102))!=0;
    let id=d.view.cards.iter().find(|(h,cx,cy,w,hh)|{let cy=rail_y(*h,*cy,*hh);(is_nav(*h)||(levels&&(*h==450||*h==451)))&&x>=cx*s&&x<(cx+w)*s&&y>=cy*s&&y<(cy+hh)*s}).map_or(0,|c|c.0);
    let h=&mut *(&raw mut HOVER);if id==h.0{if id!=0&&h.2==0.0{h.2=1.0;hover_go();}return;}
    let left=&mut *(&raw mut LEFT);let back=if id!=0&&left.0==id{left.1}else{0.0};let gone=left.0;if h.0!=0{*left=(h.0,h.1);}else if left.0==id{*left=(0,0.0);}if gone!=0&&gone!=left.0{repaint_card(gone);}*h=(id,back,if id!=0{1.0}else{0.0},0);
    if id!=0{let mut t=TrackMouse{size:std::mem::size_of::<TrackMouse>() as u32,flags:2,window:d.window,hover:0};TrackMouseEvent(&mut t);}hover_go();
}}
pub unsafe fn hover_leave(){unsafe{let h=&mut *(&raw mut HOVER);if h.0!=0{h.2=0.0;hover_go();}}}
unsafe fn hover_step()->bool{unsafe{
    let l=&mut *(&raw mut LEFT);let h=&mut *(&raw mut HOVER);
    let now=crate::motion::now();let step=now.saturating_sub(h.3) as f32/120.0;if h.1==h.2&&l.0==0{return false;}h.3=now;crate::motion::count_frame();
    if l.0!=0{l.1=(l.1-step).max(0.0);repaint_card(l.0);if l.1==0.0{l.0=0;}}
    h.1=if h.2>h.1{(h.1+step).min(h.2)}else{(h.1-step).max(h.2)};repaint_card(h.0);
    if h.1==h.2&&h.1==0.0{h.0=0;}h.1!=h.2||l.0!=0
}}
// Which tile (0..6) is under a point of the page window, and where a section card starts (for the tiles that jump to a card).
pub unsafe fn tile_at(x:i32,y:i32)->Option<usize>{unsafe{
    let d=app().settings_ui.as_ref()?;let scale=app().scale.max(0.5);let mut v=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(d.view.viewport,&mut v);
    let cards=&d.view.cards;
    cards.iter().find(|(h,cx,cy,w,hh)|{let cy=rail_y(*h,*cy,*hh);is_nav(*h)&&(x as f32)>=cx*scale&&(x as f32)<(cx+w)*scale&&(y as f32)>=cy*scale&&(y as f32)<(cy+hh)*scale}).map(|(h,..)|(*h-400) as usize)
}}
pub unsafe fn jump_to_card(head:i32){unsafe{
    if let Some(p)=PAGES.iter().position(|pg|pg.3.contains(&head)){set_page(p);if PAGES[p].3[0]==head{return;}} // Its page, scrolled to it when it is not the first card
    let Some(d)=app().settings_ui.as_ref()else{return;};let scale=app().scale.max(0.5);let mut v=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(d.view.viewport,&mut v);
    let cards=&d.view.cards;
    if let Some((_,_,y,_,_))=cards.iter().find(|c|c.0==head){scroll_to(((y-12.0)*scale) as i32);}
}}
impl View{
    pub unsafe fn retheme(&mut self){unsafe{
        crate::DeleteObject(self.background);crate::DeleteObject(self.card);
        self.background=crate::CreateSolidBrush(crate::theme::app_bg());self.card=crate::CreateSolidBrush(crate::theme::surface());
        crate::settings::set_theme(self.viewport,if crate::theme::dark(){"DarkMode_Explorer"}else{"Explorer"});
    }}
    pub unsafe fn new()->Option<Self>{unsafe{
        let instance=crate::GetModuleHandleW(null());let name=wide("RaijinNativePageViewport");
        let class=crate::WndClassEx{size:std::mem::size_of::<crate::WndClassEx>() as u32,style:0,proc_:proc_,cls:0,wnd:0,instance,icon:null_mut(),cursor:crate::LoadCursorW(null_mut(),32512),background:6 as Obj,menu:null(),name:name.as_ptr(),small_icon:null_mut()};crate::RegisterClassExW(&class);
        let viewport=crate::CreateWindowExW(0x02010000,name.as_ptr(),wide("Settings").as_ptr(),0x42210000,0,0,1,1,app().main,null_mut(),instance,null_mut());
        if !viewport.is_null(){crate::settings::set_theme(viewport,if crate::theme::dark(){"DarkMode_Explorer"}else{"Explorer"});}
        (!viewport.is_null()).then(||Self{viewport,offset:0,content:0,background:crate::CreateSolidBrush(crate::theme::app_bg()),card:crate::CreateSolidBrush(crate::theme::surface()),header:null_mut(),body:null_mut(),section:null_mut(),strong:null_mut(),detail:null_mut(),rows:Vec::new(),cards:Vec::new(),scale:0.0,feedback:false})
    }}
}
impl Drop for View{fn drop(&mut self){unsafe{crate::DestroyWindow(self.viewport);for object in [self.header,self.body,self.section,self.strong,self.detail,self.background,self.card]{if !object.is_null(){crate::DeleteObject(object);}}}}}
pub unsafe fn resize(){unsafe{
    let Some(d)=&app().settings_ui else{return;};let h=d.view.viewport;
    if !crate::settings::visible(){crate::ShowWindow(h,0);return;}
    let mut r=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(app().main,&mut r);
    let p=crate::page_rect();crate::MoveWindow(h,p.left+crate::px(23.0),p.top+crate::px(17.0),(p.right-p.left-crate::px(46.0)).max(0),(p.bottom-p.top-crate::px(34.0)).max(0),1); // Inside the card, as WPF's page.
    layout();crate::ShowWindow(h,1); // Lay out first, then show: a previously hidden native tab (or a new one) never appears half arranged.
}}
static mut FONTS_FOR:(usize,usize)=(0,usize::MAX);static mut PAGE_SHOWN:(usize,usize)=(0,usize::MAX);static mut PAGE_HIDDEN:(usize,Vec<i32>)=(0,Vec::new());
static mut LAST_LAYOUT:(i32,f32,bool,usize)=(-1,0.0,false,0);
unsafe fn layout_categories(dialog: &crate::settings::Dialog, scrolling: bool) {
    unsafe {
        let scale = app().scale.max(0.5);
        let px = |value: f32| (value*scale) as i32;
        for &(id,x,y,width,height) in dialog.view.cards.iter().filter(|card| is_nav(card.0)) {
            if scrolling && (height-RAIL_ITEM).abs() >= 0.5 { continue; }
            let button=GetDlgItem(dialog.window,id);
            if !scrolling {
                let font=crate::ui::cached_font(px(13.0), 500, "Segoe UI");
                crate::SendMessageW(button,0x0030,font as usize,0);
                crate::SendMessageW(button,0x00F1,usize::from((id-400) as usize == page()),0);
                if id == 401+PAGES.len() as i32 {
                    crate::SetWindowTextW(button,wide(&crate::defaultbrowser::tile_text().0).as_ptr());
                }
            }
            let offset=if (height-RAIL_ITEM).abs()<0.5 {dialog.view.offset}else{0};
            SetWindowPos(button,null_mut(),px(x),px(y)+offset,px(width),px(height),if scrolling{0x011C}else{0x0014}); // While scrolling the caller repaints the whole column once (SWP_NOREDRAW|SWP_NOCOPYBITS here)
        }
        if !scrolling { // The Library links show how many entries each list has
            let private=app().preferences.private;
            let n=[app().history.entries.len(),app().bookmarks.entries.len(),crate::downloads::grouped_entries(None).len(),crate::extensions::installed_count()];
            for (i,(label,_)) in LIBRARY.iter().enumerate(){
                let text=if n[i]>0&&!(private&&i==0){format!("{label}\t{}",if n[i]>=1000{format!("{:.1}k",n[i] as f32/1000.0)}else{n[i].to_string()})}else{label.to_string()};
                crate::SetWindowTextW(GetDlgItem(dialog.window,402+(PAGES.len()+i) as i32),wide(&text).as_ptr());
            }
        }
        let search=GetDlgItem(dialog.window,SEARCH_ID);
        match dialog.view.cards.iter().find(|c|c.0==199&&(c.4-SEARCH_H).abs()<0.5) {
            Some(&(_,x,y,w,h)) => {
                if !scrolling { crate::SendMessageW(search,0x0030,crate::ui::cached_font(px(13.0),400,"Segoe UI") as usize,0); }
                let eh=px(22.0);SetWindowPos(search,null_mut(),px(x+34.0),px(y)+dialog.view.offset+(px(h)-eh)/2,px(w-34.0-60.0),eh,0x0054); // SWP_SHOWWINDOW
            }
            None => { crate::ShowWindow(search,0); }
        }
    }
}
// A wheel or scroll-bar step only moves the page window (children keep their place inside it): no control is moved or erased, so nothing flickers.
unsafe fn scroll_only(){unsafe{
    let Some(d)=app().settings_ui.as_mut() else{return;};if d.window.is_null(){return;}
    let mut r=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(d.view.viewport,&mut r);
    d.view.offset=d.view.offset.clamp(0,(d.view.content-r.bottom).max(0));let (offset,content,viewport,window)=(d.view.offset,d.view.content,d.view.viewport,d.window);
    // Windows reports the drag target but the application owns the displayed thumb position. Update only SIF_POS here:
    // range/page belong to layout(), and resetting them during a drag needlessly repaints the scroll bar.
    let info=ScrollInfo{size:std::mem::size_of::<ScrollInfo>() as u32,mask:4,min:0,max:0,page:0,pos:offset,track:0};SetScrollInfo(viewport,1,&info,1);
    // SetWindowPos without SWP_NOCOPYBITS copies the pixels already drawn and paints only the strip that scrolls into view;
    // MoveWindow(..., repaint) would invalidate and redraw every control on every wheel step.
    SetWindowPos(window,null_mut(),0,-offset,page_width(viewport),content.max(r.bottom),0x0014); // SWP_NOZORDER|SWP_NOACTIVATE
    // The fixed rail: repaint its column over the visible part (the copied pixels moved it with the page).
    if let Some(&(_,x,_,w,_))=d.view.cards.iter().find(|c|is_nav(c.0)&&(c.4-RAIL_ITEM).abs()<0.5){let s=app().scale.max(0.5);layout_categories(d, true);crate::InvalidateRect(window,&Rect{left:(x*s) as i32-2,top:offset,right:((x+w+12.0)*s) as i32+2,bottom:offset+r.bottom},0);
        RedrawWindow(window,&Rect{left:(x*s) as i32-2,top:offset,right:((x+w+12.0)*s) as i32+2,bottom:offset+r.bottom},null_mut(),0x0001|0x0080);} // with its buttons (RDW_INVALIDATE|RDW_ALLCHILDREN)
    // Paint the strip that scrolled into view now. A fast scroll-bar drag queues thumb moves faster than WM_PAINT (the lowest
    // priority message) is dispatched, so without this the page jumped between half-painted positions and looked low-frame-rate.
    RedrawWindow(window,null(),null_mut(),0x0100|0x0080); // RDW_UPDATENOW|RDW_ALLCHILDREN
}}
unsafe fn page_width(viewport:Obj)->i32{unsafe{let mut f=Rect{left:0,top:0,right:0,bottom:0};GetWindowRect(viewport,&mut f);f.right-f.left}}
unsafe fn layout(){unsafe{
    let Some(d)=&app().settings_ui else{return;};if d.window.is_null(){return;}let (window,viewport)=(d.window,d.view.viewport);
    let mut r=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(viewport,&mut r);let scale=app().scale.max(0.5);
    // The scroll bar shows only when the page scrolls; its width is always kept free, so pages do not shift sideways between each other.
    let usable=page_width(viewport)-GetSystemMetricsForDpi(2,GetDpiForWindow(viewport));
    let (mut rows,height,cards)=page_arrange(usable.max(1) as f32/scale,d.view.feedback);let content=(height*scale).ceil() as i32;
    if let Some(r)=rows.iter_mut().find(|r|r.id==109){r.w=r.w.min(if app().preferences.private{380.0}else{260.0});} // A button, not a full-width bar
    let d=app().settings_ui.as_mut().unwrap();d.view.rows=rows.clone();d.view.cards=cards;d.view.content=content;d.view.offset=d.view.offset.clamp(0,(content-r.bottom).max(0));let offset=d.view.offset;
    if d.view.scale!=scale{
        let old=[d.view.header,d.view.body,d.view.section,d.view.strong,d.view.detail];let font=|size:f32,weight|crate::CreateFontW(-(size*scale) as i32,0,0,0,weight,0,0,0,1,0,0,5,0,wide("Segoe UI").as_ptr());
        d.view.header=font(28.0,600);d.view.body=font(if d.kind==crate::settings::Page::Privacy{13.0}else{14.0},400);d.view.section=font(16.0,600);d.view.strong=font(14.0,600);d.view.detail=font(13.0,400);d.view.scale=scale;*(&raw mut FONTS_FOR)=(0,usize::MAX);
        for object in old{if !object.is_null(){crate::DeleteObject(object);}}
    }
    if *(&raw const FONTS_FOR)!=(window as usize,page()){*(&raw mut FONTS_FOR)=(window as usize,page()); // Each page's controls take their fonts when it is first shown
        for row in &rows{let font=if row.id==200{d.view.header}else if (207..=211).contains(&row.id)||[300,310,330].contains(&row.id)||is_group_heading(row.id){d.view.section}else if ROWS.iter().any(|(l,_,_)|*l==row.id){d.view.strong}else if ROWS.iter().any(|(_,d,_)|*d==row.id){d.view.detail}else{d.view.body};crate::SendMessageW(GetDlgItem(window,row.id),0x30,font as usize,1);}
    }
    if d.kind!=crate::settings::Page::Privacy{ // One page at a time: name it, and hide the other pages' controls (restoring only what paging hid)
        layout_categories(d, false);
        let shown=&mut *(&raw mut PAGE_SHOWN);let p=page();
        if shown.0!=window as usize||shown.1!=p{*shown=(window as usize,p);crate::SetWindowTextW(GetDlgItem(window,200),wide(PAGES[p].1).as_ptr());crate::SetWindowTextW(GetDlgItem(window,201),wide(PAGES[p].2).as_ptr());}
        let hidden=&mut *(&raw mut PAGE_HIDDEN);if hidden.0!=window as usize{*hidden=(window as usize,Vec::new());}
        let sections = SECTIONS.iter().flat_map(|&(head, ids)| std::iter::once(head).chain(ids.iter().copied()));
        for id in sections.chain(GROUP_HEADINGS.iter().map(|&(id, _, _)| id)) {
            let h=GetDlgItem(window,id);if h.is_null(){continue;}
            if rows.iter().any(|r|r.id==id){if let Some(i)=hidden.1.iter().position(|x|*x==id){hidden.1.swap_remove(i);crate::ShowWindow(h,8);}}
            else if GetWindowLongPtrW(h,-16)&0x10000000!=0{crate::ShowWindow(h,0);hidden.1.push(id);}
        }
    }
    for row in &rows{crate::MoveWindow(GetDlgItem(window,row.id),(row.x*scale) as i32,(row.y*scale) as i32,(row.w*scale) as i32,(row.h*if [116,303,306,365,501,514].contains(&row.id){7.0}else{1.0}*scale) as i32,1);} // A drop-down list's height includes its open list
    crate::InvalidateRect(window,std::ptr::null(),1); // Cards move with the layout
    let info=ScrollInfo{size:std::mem::size_of::<ScrollInfo>() as u32,mask:7,min:0,max:content-1,page:r.bottom.max(0) as u32,pos:offset,track:0};SetScrollInfo(viewport,1,&info,1);crate::MoveWindow(window,0,-offset,page_width(viewport),content.max(r.bottom),1);
    // Record the viewport as it is NOW: SetScrollInfo above can show the scroll bar and narrow the client area, and a stale
    // record made the first wheel step look like a resize and re-lay-out (and flicker) the whole page.
    let mut now=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(viewport,&mut now);
    *(&raw mut LAST_LAYOUT)=(now.right,scale,app().settings_ui.as_ref().is_some_and(|d|d.view.feedback),now.bottom as usize);
}}
// The page window clips its children, so invalidating it no longer repaints them: a colour change (theme) must invalidate every
// descendant explicitly or labels keep the previous theme's background until something else repaints them.
pub unsafe fn redraw_all(){unsafe{if let Some(d)=app().settings_ui.as_ref(){RedrawWindow(d.view.viewport,null(),null_mut(),0x0001|0x0004|0x0080);}}} // RDW_INVALIDATE|RDW_ERASE|RDW_ALLCHILDREN
pub unsafe fn scroll_to(offset:i32){unsafe{crate::motion::glide_stop(crate::motion::SCROLL_PAGE);place_at(offset);}}
unsafe fn place_at(offset:i32){unsafe{
    let _t=crate::vsync::timed("scroll-page");
    let key=app().settings_ui.as_ref().map(|d|{let mut r=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(d.view.viewport,&mut r);(r.right,app().scale.max(0.5),d.view.feedback,r.bottom as usize)});
    if let Some(d)=app().settings_ui.as_mut(){d.view.offset=offset;}
    match key{Some(k) if k==*(&raw const LAST_LAYOUT)=>scroll_only(),_=>layout()}
}}
pub unsafe fn search(){unsafe{
    let Some(d)=app().settings_ui.as_ref() else{return};let window=d.window;
    let text=|id:i32|{let mut t=[0u16;512];let n=crate::GetWindowTextW(GetDlgItem(window,id),t.as_mut_ptr(),512).max(0) as usize;String::from_utf16_lossy(&t[..n]).to_lowercase()};
    let query=text(SEARCH_ID);let query=query.trim();if query.is_empty(){return;}
    for (p,entry) in PAGES.iter().enumerate(){
        let mut hit=entry.1.to_lowercase().contains(query).then_some(200);
        for &head in entry.3{
            if hit.is_some(){break;}
            let Some((_,ids))=SECTIONS.iter().find(|s|s.0==head) else{continue};
            hit=GROUP_HEADINGS.iter().find(|g|ids.contains(&g.2)&&g.1.to_lowercase().contains(query)).map(|g|g.0)
                .or_else(||ROWS.iter().find(|r|ids.contains(&r.0)&&(text(r.0).contains(query)||text(r.1).contains(query))).map(|r|r.0));
        }
        let Some(id)=hit else{continue};
        if p!=page(){set_page(p);}
        let Some(d)=app().settings_ui.as_ref() else{return};
        if let Some(r)=d.view.rows.iter().find(|r|r.id==id){scroll_to(((r.y-if id==200{10.0}else{60.0})*app().scale.max(0.5)) as i32);}
        return;
    }
}}
pub unsafe fn focus_search()->bool{unsafe{
    let Some(d)=app().settings_ui.as_ref() else{return false};let s=GetDlgItem(d.window,SEARCH_ID);
    if s.is_null()||IsWindowVisible(s)==0{return false;}crate::SetFocus(s);crate::SendMessageW(s,0xB1,0,-1);true
}}
pub unsafe fn search_focus_changed(){unsafe{if let Some(d)=app().settings_ui.as_ref()&&let Some(r)=card_rect(199){crate::InvalidateRect(d.window,&r,0);}}}
pub unsafe fn page_key(key:usize)->bool{unsafe{
    if ![0x21,0x22,0x23,0x24].contains(&key){return false;}let Some(d)=&app().settings_ui else{return false;};let mut r=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(d.view.viewport,&mut r);
    scroll_to(match key{0x21=>d.view.offset-r.bottom+32,0x22=>d.view.offset+r.bottom-32,0x23=>d.view.content,_=>0});true
}}
pub unsafe fn ensure_focus(){unsafe{
    if !crate::settings::visible(){return;}let d=app().settings_ui.as_ref().unwrap();let focus=crate::GetFocus();if IsChild(d.window,focus)==0{return;}
    let mut f=Rect{left:0,top:0,right:0,bottom:0};let mut v=f;GetWindowRect(focus,&mut f);GetWindowRect(d.view.viewport,&mut v);
    let delta=if f.top<v.top{f.top-v.top-8}else if f.bottom>v.bottom{f.bottom-v.bottom+8}else{0};if delta!=0{scroll_to(d.view.offset+delta);}
}}
pub unsafe fn focus_first(reverse:bool){unsafe{
    let Some(d)=&app().settings_ui else{return;};let mut r=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(d.view.viewport,&mut r);
    let (rows,_)=page_placements(r.right as f32/app().scale.max(0.5),d.view.feedback);
    let nav=400..400+NAV as i32;
    let ids=nav.chain(rows.iter().map(|row|row.id));
    let mut viewport=r;
    GetWindowRect(d.view.viewport,&mut viewport);
    let candidates=ids.filter_map(|id| {
        let child=GetDlgItem(d.window,id);
        if child.is_null() || GetWindowLongPtrW(child,-16)&0x10000==0 || IsWindowEnabled(child)==0 || IsWindowVisible(child)==0 { return None; }
        let mut bounds=r;
        GetWindowRect(child,&mut bounds);
        (bounds.top>=viewport.top && bounds.bottom<=viewport.bottom).then_some(child)
    });
    let candidate=if reverse {candidates.last()}else{candidates.into_iter().next()}.unwrap_or(d.view.viewport);
    crate::SetFocus(candidate);ensure_focus();
}}
unsafe fn glide_to(offset:i32){unsafe{if crate::motion::gliding(crate::motion::SCROLL_PAGE){crate::ui::keep_pictures(true);}place_at(offset);}}
pub unsafe fn wheel(w:usize){unsafe{if let Some(d)=&app().settings_ui{let delta=((w>>16)&0xffff) as i16 as i32;let mut r=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(d.view.viewport,&mut r);crate::motion::glide(crate::motion::SCROLL_PAGE,d.view.offset,-delta*crate::px(48.0)/120,d.view.content-r.bottom,delta%120==0,glide_to);}}}
unsafe extern "system" fn proc_(h:Obj,msg:u32,w:usize,l:isize)->isize{unsafe{match msg{
    0x0005=>{layout();0},
    0x0014=>{if let Some(d)=&app().settings_ui{let mut r=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(h,&mut r);crate::FillRect(w as Obj,&r,d.view.background);return 1;}0},
    0x0115=>{let Some(d)=&app().settings_ui else{return 0;};let mut r=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(h,&mut r);let current=d.view.offset;let total=d.view.content;
        let mut info=ScrollInfo{size:std::mem::size_of::<ScrollInfo>() as u32,mask:16,min:0,max:0,page:0,pos:0,track:0};GetScrollInfo(h,1,&mut info);
        let code=w&0xffff;
        // Dragging the thumb: the controls keep their pictures until it is let go (SB_ENDSCROLL).
        if code==5{crate::motion::glide_stop(crate::motion::SCROLL_PAGE);crate::ui::keep_pictures(true);place_at(info.track);return 0;}if code==8{crate::ui::keep_pictures(false);return 0;}
        scroll_to(match code{0=>current-crate::px(40.0),1=>current+crate::px(40.0),2=>current-r.bottom+32,3=>current+r.bottom-32,4|5=>info.track,6=>0,7=>total,_=>current});
        0},
    0x0100 if page_key(w)=>0,
    0x020a=>{wheel(w);0},_=>crate::DefWindowProcW(h,msg,w,l),
}}}
pub unsafe fn snapshot()->String{unsafe{
    let counts=format!("gdi={};user={}",GetGuiResources(-1isize as Obj,0),GetGuiResources(-1isize as Obj,1));
    let mut caption=[0u16;4096];let length=crate::GetWindowTextW(app().main,caption.as_mut_ptr(),caption.len() as i32).max(0) as usize;
    let active=app().tabs.get(app().active);let expected=app().preferences.title(active.map_or("New tab",|t|if t.title.is_empty(){"New tab"}else{&t.title}));
    let current=String::from_utf16_lossy(&caption[..length]).starts_with(&expected);
    let Some(d)=&app().settings_ui else{return format!("open=false;{counts};titleCurrent={current}\n");};let mut r=Rect{left:0,top:0,right:0,bottom:0};crate::GetClientRect(d.view.viewport,&mut r);
    let mut root=r;crate::GetClientRect(app().main,&mut root);let mut outer=r;GetWindowRect(d.view.viewport,&mut outer);let mut body=r;GetWindowRect(d.window,&mut body);
    let dc=crate::CreateCompatibleDC(null_mut());let old=crate::SelectObject(dc,d.view.header);let mut face=[0u16;128];GetTextFaceW(dc,128,face.as_mut_ptr());crate::SelectObject(dc,old);crate::DeleteDC(dc);let face=String::from_utf16_lossy(&face[..face.iter().position(|c|*c==0).unwrap_or(face.len())]);
    let (rows,_)=page_placements(r.right.max(1) as f32/app().scale.max(0.5),d.view.feedback);let count;let mut fit=true;
    for row in &rows{let child=GetDlgItem(d.window,row.id);if child.is_null(){fit=false;continue;}let mut rect=r;GetWindowRect(child,&mut rect);fit&=rect.left>=body.left && rect.right<=body.right && rect.bottom<=body.bottom;}
    // controls: every control the settings pages place (each page's fit is checked when it is shown and by the unit tests).
    if d.kind==crate::settings::Page::Privacy{count=rows.iter().filter(|row|!GetDlgItem(d.window,row.id).is_null()).count();}
    else{let width=r.right.max(1) as f32/app().scale.max(0.5);let mut ids:Vec<i32>=(0..PAGES.len()).flat_map(|p|arrange_main(width,d.view.feedback,d.window,app().scale.max(0.5),Some(p)).0.into_iter().map(|row|row.id)).filter(|id|!GetDlgItem(d.window,*id).is_null()).collect();ids.sort();ids.dedup();count=ids.len();}
    format!("open=true;visible={};tab={};width={};height={};content={};offset={};coreNull={};rootWidth={};viewportWidth={};section={};page={};headerFace={face};controls={count};controlsFit={fit};horizontalScroll={};{counts};titleCurrent={current}\n",crate::settings::visible()&&IsWindowVisible(d.view.viewport)!=0,d.tab,r.right,r.bottom,d.view.content,d.view.offset,crate::tab_index(d.tab).is_some_and(|i|app().tabs[i].core.is_null()),{let p=crate::page_rect();p.right-p.left-crate::px(46.0)},outer.right-outer.left,page(),if d.kind==crate::settings::Page::Privacy{"privacy"}else{"settings"},GetWindowLongPtrW(d.view.viewport,-16)&0x100000!=0)
}}
#[cfg(test)]mod tests{use super::*;
    #[test]fn each_settings_page_shows_only_its_sections_inside_their_cards(){let mut seen=Vec::new();for (p,page) in PAGES.iter().enumerate(){seen.extend_from_slice(page.3);for width in [280.0,600.0,1040.0,1920.0]{
        let (rows,height,cards)=arrange_main(width,true,null_mut(),1.0,Some(p));assert_eq!(cards.iter().filter(|c|is_nav(c.0)).count(),NAV);
        for &(head,ids) in &SECTIONS{let here=page.3.contains(&head);assert_eq!(cards.iter().any(|c|c.0==head),here,"{head} on page {p}");assert!(!rows.iter().any(|r|r.id==head),"page {p} shows the {head} heading");
            if let Some(c)=cards.iter().find(|c|c.0==head){for r in rows.iter().filter(|r|ids.contains(&r.id)){assert!(r.y>=c.2&&r.y+r.h<=c.2+c.4&&r.x+r.w<=width+0.01,"{head}: {r:?}");}}
            else{assert!(!rows.iter().any(|r|ids.contains(&r.id)),"page {p} shows a control of {head}");}}
        let menu:Vec<_>=cards.iter().filter(|c|is_nav(c.0)).collect();let content=cards.iter().filter(|c|SECTIONS.iter().any(|s|s.0==c.0));
        for c in content{for m in &menu{assert!(m.1+m.3<=c.1+0.01||c.1+c.3<=m.1+0.01||m.2+m.4<=c.2+0.01||c.2+c.4<=m.2+0.01,"menu {m:?} overlaps {c:?}");}}
        for id in [200,201]{assert!(rows.iter().any(|r|r.id==id&&r.y+r.h<height),"page {p} lost {id}");}
        for id in [1,2,90]{assert!(!rows.iter().any(|r|r.id==id),"page {p} still places {id}: choices save at once");}}}
        seen.sort();let mut all:Vec<_>=SECTIONS.iter().map(|s|s.0).collect();all.sort();assert_eq!(seen,all,"every section is on exactly one page");}
    #[test]
    fn list_groups_share_the_page_gutter_and_keep_controls_clear_of_text() {
        for width in [280.0, 375.0, 740.0, 1040.0] {
            for page in 0..PAGES.len() {
                let (rows, _, _) = arrange_main(width, false, null_mut(), 1.0, Some(page));
                let title = rows.iter().find(|r| r.id == 200).unwrap();
                let headings: Vec<_> = rows.iter().filter(|r| is_group_heading(r.id)).collect();
                assert!(!headings.is_empty());
                assert!(headings.iter().all(|r| r.x == title.x && r.w == title.w));
                for &(label, desc, control) in ROWS {
                    if let Some(label) = rows.iter().find(|r| r.id == label)
                        && let Some(desc) = rows.iter().find(|r| r.id == desc)
                        && let Some(control) = rows.iter().find(|r| r.id == control)
                    {
                        assert_eq!(label.x, title.x+PANEL_PAD+ROW_TILE); // inside its group card, after the row icon
                        assert!(control.x+control.w <= title.x+title.w-PANEL_PAD+0.01);
                        assert!(desc.x+desc.w <= control.x || desc.y+desc.h <= control.y);
                    }
                }
            }
        }
    }
    #[test]fn settings_cards_do_not_overlap_and_each_row_is_inside_its_card(){for width in [280.0,600.0,660.0,1040.0,1920.0]{let (rows,_,cards)=arrange(width,true);let sections:Vec<_>=cards.iter().filter(|c|SECTIONS.iter().any(|s|s.0==c.0)).collect();for pair in sections.windows(2){assert!(pair[0].2+pair[0].4+17.9<=pair[1].2);}for &(head,ids) in &SECTIONS{let c=cards.iter().find(|c|c.0==head).unwrap();for r in rows.iter().filter(|r|ids.contains(&r.id)){assert!(r.y>=c.2&&r.y+r.h<=c.2+c.4,"{head}: {r:?}");}}}}
    #[test]fn every_theme_card_sits_in_the_appearance_card(){for id in crate::settings::THEME_IDS{assert!(in_card(id),"theme card {id} would show page-coloured corners");}}
    #[test]fn full_width_geometry_keeps_all_controls_inside_at_supported_scales(){for width in [280.0,640.0,1280.0,1920.0]{for feedback in [false,true]{let (rows,height)=placements(width,feedback);assert_eq!(rows.len(),115);for scale in [1.0,1.25,1.5,2.0]{for row in &rows{assert!(row.x>=0.0 && row.x+row.w<=width+0.01 && row.y+row.h<height,"{row:?}");assert!((((row.x+row.w)*scale) as i32)<=(width*scale).ceil() as i32);}}let w103=rows.iter().find(|r|r.id==132).unwrap().w;let full=if width>=900.0{MAX_WIDTH-RAIL_W-24.0}else{MAX_WIDTH};assert!(w103<=full-PAD*2.0+0.01 && (width<MAX_WIDTH || w103>full-PAD*2.0-0.01),"{w103}");
                // Theme cards: inside the card, never overlapping one another.
                let cards:Vec<_>=rows.iter().filter(|r|crate::settings::THEME_IDS.contains(&r.id)).collect();assert_eq!(cards.len(),10);
                for (i,a) in cards.iter().enumerate(){for b in &cards[i+1..]{assert!(a.x+a.w<=b.x+0.01||b.x+b.w<=a.x+0.01||a.y+a.h<=b.y+0.01||b.y+b.h<=a.y+0.01,"{a:?} {b:?}");}}}}}
}
