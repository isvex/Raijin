// Small native-only settings file; never reads/transplants WPF state or browser
// credential stores. Versioned, bounded, atomic and optimistic across processes.
use crate::{profiles::Preferences, permissions};
use std::{fs::{self,File,OpenOptions},io::{Read,Write},path::{Path,PathBuf},sync::atomic::{AtomicU64,Ordering}};
const MAX_BYTES:u64=1024*1024;
pub const FILE:&str="native-preferences.v1";
#[derive(Clone,Debug,PartialEq,Eq)]
pub struct Values{pub profile:Preferences,pub clear_site_startup:bool,pub clear_cache_startup:bool,pub history_days:u32,pub sleep_tabs:bool,pub sleep_after_minutes:u32,pub ask_where_to_save:bool,pub last_download_folder:String,pub https_first:bool,pub quiet_notifications:bool,pub remove_tracking:bool,pub website_mode:usize,pub dark_from:u16,pub light_from:u16,pub search_engine:usize,pub vertical_tabs:bool,pub slim_sidebar:bool,pub restore_session:bool,pub theme:usize,pub sidebar_width:u32,pub sidebar_visible:bool,pub bookmarks_bar:bool,pub search_button:bool,pub blocked:Vec<(String,i32)>,pub dark_exceptions:Vec<String>,pub secure_dns:usize,pub secure_dns_custom:String,pub secure_dns_strict:bool,pub adblock:bool}
impl Default for Values{fn default()->Self{Self{profile:Preferences::from_args(&[]),clear_site_startup:false,clear_cache_startup:false,history_days:0,sleep_tabs:true,sleep_after_minutes:5,ask_where_to_save:false,last_download_folder:String::new(),https_first:true,quiet_notifications:true,remove_tracking:true,website_mode:0,dark_from:20*60,light_from:7*60,search_engine:0,vertical_tabs:false,slim_sidebar:true,restore_session:true,theme:0,sidebar_width:252,sidebar_visible:true,bookmarks_bar:true,search_button:false,blocked:Vec::new(),dark_exceptions:Vec::new(),secure_dns:2,secure_dns_custom:String::new(),secure_dns_strict:false,adblock:true}}} // Secure DNS: Quad9 with fallback by default (owner, 2026-12-10)
// The WPF shell's Navigation.SearchEngines, in order; the first is the default.
// The vertical tab sidebar width in DIPs, as the WPF shell clamps it.
pub const SIDEBAR_MIN:u32=180;pub const SIDEBAR_MAX:u32=252;
// WPF AppearanceMode, in its order: Follow Windows (the default), Off, On, a local-clock schedule, and each site's own appearance.
pub const WEBSITE_MODES:[&str;5]=["System","Light","Dark","Scheduled","Website"];
pub const WEBSITE_MODE_LABELS:[&str;5]=["Follow Windows","Off","On","Scheduled","Follow website"];
// "HH:mm" on a 24-hour clock, as WPF ThemeSchedule.TryTime; minutes after midnight.
pub fn parse_time(s:&str)->Option<u16>{let b=s.as_bytes();if b.len()!=5 || b[2]!=b':' || ![0,1,3,4].iter().all(|i|b[*i].is_ascii_digit()){return None;}let (h,m)=(s[..2].parse::<u16>().ok()?,s[3..].parse::<u16>().ok()?);(h<24&&m<60).then_some(h*60+m)}
pub fn format_time(minutes:u16)->String{format!("{:02}:{:02}",minutes/60%24,minutes%60)}
pub const SEARCH_ENGINES:[&str;5]=["Google","DuckDuckGo","Brave Search","Startpage","Bing"];
pub fn search_url(engine:usize)->&'static str{match engine{1=>"https://duckduckgo.com/?q=",2=>"https://search.brave.com/search?q=",3=>"https://www.startpage.com/sp/search?query=",4=>"https://www.bing.com/search?q=",_=>"https://www.google.com/search?q="}}
pub fn kind(s:&str)->Option<i32>{Some(match s{"microphone"=>1,"camera"=>2,"location"=>3,"notifications"=>4,"clipboard"=>6,_=>return None})}
pub fn valid_origin(origin:&str)->bool{origin.len()<=2048 && permissions::origin(origin).as_deref()==Some(origin)}
impl Values{
    pub fn blocked(&self,request:&str,kind:i32)->bool{
        let Some(origin)=permissions::origin(request)else{return true;};self.blocked.iter().any(|(o,k)|o==&origin && *k==kind)
    }
    pub fn set_blocked(&mut self,origin:&str,kind:i32,blocked:bool)->Result<(),String>{
        if !valid_origin(origin) || ![1,2,3,4,6].contains(&kind){return Err("An exact secure site origin and supported permission are required.".into());}
        self.blocked.retain(|(o,k)|o!=origin || *k!=kind);
        if blocked{if self.blocked.len()>=256{return Err("Remove a saved block before adding another.".into());}self.blocked.push((origin.into(),kind));}Ok(())
    }
    // Sites shown in their own colours while website dark mode is on (WPF WebsiteDarkExceptions: exact origins, at most 64).
    pub fn set_dark_exception(&mut self,origin:&str,excepted:bool)->Result<(),String>{
        if !valid_origin(origin){return Err("An exact secure site origin is required.".into());}
        self.dark_exceptions.retain(|o|o!=origin);
        if excepted{if self.dark_exceptions.len()>=64{return Err("Remove a site from dark-mode exceptions before adding another.".into());}self.dark_exceptions.push(origin.into());}Ok(())
    }
    // The "Darken websites" switch (WPF UseDarkReader with a mode other than Off or Follow website).
    pub fn darkening(&self)->bool{self.website_mode!=1 && self.website_mode!=4}
    pub fn parse(text:&str)->Result<Self,String>{
        if text.len() as u64>MAX_BYTES || !text.ends_with('\n'){return Err("Saved native preferences are incomplete or too large.".into());}
        let mut lines=text.lines();let keys=match lines.next(){Some("RaijinNativePreferences=1")=>7,Some("RaijinNativePreferences=2")=>8,Some("RaijinNativePreferences=3")=>9,Some("RaijinNativePreferences=4")=>10,Some("RaijinNativePreferences=5")=>11,Some("RaijinNativePreferences=6")=>12,Some("RaijinNativePreferences=7")=>13,Some("RaijinNativePreferences=8")=>14,Some("RaijinNativePreferences=9")=>16,Some("RaijinNativePreferences=10")=>19,Some("RaijinNativePreferences=11")=>23,Some("RaijinNativePreferences=12")=>24,Some("RaijinNativePreferences=13")=>25,Some("RaijinNativePreferences=14")=>26,Some("RaijinNativePreferences=15")=>29,Some("RaijinNativePreferences=16")=>30,_=>return Err("Unsupported native preferences format.".into())};
        let mut value=Self::default();if keys<16{value.website_mode=1;} // Before modes, darkening was a plain switch; absent means off.
        let mut seen=std::collections::HashSet::new();
        for line in lines{
            if let Some(origin)=line.strip_prefix("darkException\t").filter(|_|keys>=8){
                if value.dark_exceptions.iter().any(|o|o==origin){return Err("Duplicate dark-mode exception.".into());}
                value.set_dark_exception(origin,true)?;continue;
            }
            if let Some(rule)=line.strip_prefix("blocked\t"){
                let (name,origin)=rule.split_once('\t').ok_or("Invalid saved permission block.")?;
                let k=kind(name).ok_or("Unsupported saved permission block.")?;
                if value.blocked.iter().any(|(o,id)|o==origin && *id==k){return Err("Duplicate saved permission block.".into());}
                value.set_blocked(origin,k,true)?;continue;
            }
            if line.starts_with("siteRule\t")||line.starts_with("siteDefault="){continue;} // Obsolete: the automatic site data cleanup was removed; files saved with it still load and the lines are dropped on the next save.
            let (key,v)=line.split_once('=').ok_or("Invalid saved preference.")?;
            if !seen.insert(key){return Err("Duplicate saved preference.".into());}
            if key=="sleepAfterMinutes"&&keys>=23{value.sleep_after_minutes=v.parse::<u32>().ok().filter(|m|(1..=120).contains(m)).ok_or("Unsupported sleep delay.")?;continue;}
            if key=="lastDownloadFolder"&&keys>=23{let Some(crate::json::Value::Str(folder))=crate::json::parse_limited(v,16384,8)else{return Err("Invalid download folder preference.".into());};if folder.len()>8192||folder.chars().any(|c|c.is_control())||(!folder.is_empty()&&!Path::new(&folder).is_absolute()){return Err("Invalid download folder preference.".into());}value.last_download_folder=folder;continue;}
            if key=="secureDns"&&keys>=29{value.secure_dns=crate::secure_dns::CHOICES.iter().position(|c|c.0==v).ok_or("Unsupported secure DNS choice.")?;continue;}
            if key=="secureDnsCustom"&&keys>=29{let Some(crate::json::Value::Str(t))=crate::json::parse_limited(v,4096,8)else{return Err("Invalid secure DNS address.".into());};if !t.is_empty()&&!crate::secure_dns::valid_template(&t){return Err("Invalid secure DNS address.".into());}value.secure_dns_custom=t;continue;}
            if key=="historyDays" && keys>=19{value.history_days=v.parse::<u32>().ok().filter(|d|[0,1,7,30,90].contains(d)).ok_or("Unsupported saved history retention.")?;continue;}
            if key=="websiteMode" && keys>=16{value.website_mode=WEBSITE_MODES.iter().position(|m|*m==v).ok_or("Unsupported saved website appearance.")?;continue;}
            if (key=="darkFrom" || key=="lightFrom") && keys>=16{let t=parse_time(v).ok_or("Unsupported saved schedule time.")?;if key=="darkFrom"{value.dark_from=t;}else{value.light_from=t;}continue;}
            if key=="sidebarWidth" && keys>=13{value.sidebar_width=v.parse::<u32>().ok().filter(|w|(SIDEBAR_MIN..=SIDEBAR_MAX).contains(w)).ok_or("Unsupported saved sidebar width.")?;continue;}
            if key=="theme" && keys>=12{value.theme=crate::theme::NAMES.iter().position(|t|*t==crate::theme::renamed(v)).ok_or("Unsupported saved theme.")?;continue;}
            if key=="searchEngine" && keys>=9{value.search_engine=SEARCH_ENGINES.iter().position(|e|*e==v).ok_or("Unsupported saved search engine.")?;continue;}
            let v=match v{"true"=>true,"false"=>false,_=>return Err("Invalid saved preference value.".into())};
            match key{"sleepTabs" if keys>=23=>value.sleep_tabs=v,"askWhereToSave" if keys>=23=>value.ask_where_to_save=v,"secureDnsStrict" if keys>=29=>value.secure_dns_strict=v,"clearSiteOnStartup" if keys>=19=>value.clear_site_startup=v,"clearCacheOnStartup" if keys>=19=>value.clear_cache_startup=v,"savePasswords"=>value.profile.save_passwords=v,"autofill"=>value.profile.autofill=v,"strictTracking"=>value.profile.strict=v,"onlineReputation"=>value.profile.online_reputation=v,"httpsFirst"=>value.https_first=v,"quietNotifications"=>value.quiet_notifications=v,"removeTracking"=>value.remove_tracking=v,"websiteDark" if (8..16).contains(&keys)=>value.website_mode=if v{2}else{1},"verticalTabs" if keys>=10=>value.vertical_tabs=v,"restoreSession" if keys>=11=>value.restore_session=v,"sidebarVisible" if keys>=14=>value.sidebar_visible=v,"bookmarksBar" if keys>=24=>value.bookmarks_bar=v,"searchButton" if keys>=25=>value.search_button=v,"slimSidebar" if keys>=26=>value.slim_sidebar=v,"adblock" if keys>=30=>value.adblock=v,_=>return Err("Unsupported saved preference.".into())}
        }
        if seen.len()!=keys{return Err("Saved native preferences are incomplete.".into());}
        if value.dark_from==value.light_from{return Err("A saved schedule needs two different times.".into());}Ok(value)
    }
    pub fn serialize(&self)->Result<Vec<u8>,String>{
        let p=self.profile;
        let mut text=format!("RaijinNativePreferences=16\nsavePasswords={}\nautofill={}\nstrictTracking={}\nonlineReputation={}\nhttpsFirst={}\nquietNotifications={}\nremoveTracking={}\nwebsiteMode={}\ndarkFrom={}\nlightFrom={}\nsearchEngine={}\nverticalTabs={}\nrestoreSession={}\ntheme={}\nsidebarWidth={}\nsidebarVisible={}\nbookmarksBar={}\n",p.save_passwords,p.autofill,p.strict,p.online_reputation,self.https_first,self.quiet_notifications,self.remove_tracking,WEBSITE_MODES.get(self.website_mode).ok_or("Unsupported website appearance.")?,format_time(self.dark_from),format_time(self.light_from),SEARCH_ENGINES.get(self.search_engine).ok_or("Unsupported search engine.")?,self.vertical_tabs,self.restore_session,crate::theme::NAMES.get(self.theme).ok_or("Unsupported theme.")?,self.sidebar_width.clamp(SIDEBAR_MIN,SIDEBAR_MAX),self.sidebar_visible,self.bookmarks_bar);
        text.push_str(&format!("clearSiteOnStartup={}\nclearCacheOnStartup={}\nhistoryDays={}\n",self.clear_site_startup,self.clear_cache_startup,self.history_days));text.push_str(&format!("searchButton={}\nslimSidebar={}\n",self.search_button,self.slim_sidebar));
        text.push_str(&format!("sleepTabs={}\nsleepAfterMinutes={}\naskWhereToSave={}\nlastDownloadFolder={}\n",self.sleep_tabs,self.sleep_after_minutes,self.ask_where_to_save,crate::json::quote(&self.last_download_folder)));
        if self.secure_dns==5&&!crate::secure_dns::valid_template(&self.secure_dns_custom){return Err("Enter a secure DNS address that starts with https://".into());}
        text.push_str(&format!("adblock={}\n",self.adblock));text.push_str(&format!("secureDns={}\nsecureDnsCustom={}\nsecureDnsStrict={}\n",crate::secure_dns::CHOICES.get(self.secure_dns).ok_or("Unsupported secure DNS choice.")?.0,crate::json::quote(&self.secure_dns_custom),self.secure_dns_strict));
        for origin in &self.dark_exceptions{text.push_str(&format!("darkException\t{origin}\n"));}
        for (origin,k) in &self.blocked{let name=permissions::name(*k).ok_or("Unsupported saved permission.")?;text.push_str(&format!("blocked\t{name}\t{origin}\n"));}
        Self::parse(&text)?;Ok(text.into_bytes())
    }
}
fn read(path:&Path)->Result<Option<Vec<u8>>,String>{
    match fs::symlink_metadata(path){
        Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(None),
        Err(_)=>return Err("Saved native preferences could not be inspected.".into()),
        Ok(m)=>{use std::os::windows::fs::MetadataExt;if !m.is_file() || m.file_attributes()&0x400!=0 || m.len()>MAX_BYTES{return Err("Saved native preferences must be a bounded regular file.".into());}}
    }
    let mut bytes=Vec::new();File::open(path).and_then(|f|f.take(MAX_BYTES+1).read_to_end(&mut bytes)).map_err(|_|"Saved native preferences could not be read.")?;
    if bytes.len() as u64>MAX_BYTES{return Err("Saved native preferences are too large.".into());}Ok(Some(bytes))
}
pub(crate) fn session_restore_enabled(root: &Path) -> Result<bool, String> {
    match read(&root.join(FILE))? {
        None => Ok(Values::default().restore_session),
        Some(bytes) => Values::parse(std::str::from_utf8(&bytes).map_err(|_| "Saved native preferences are not UTF-8.")?)
            .map(|value| value.restore_session),
    }
}
// What this window changed since `base`, put onto what another window saved meanwhile: each setting is this window's when it was changed here,
// else the other window's; sites in the two lists are added and removed the same way.
fn merge(base:&Values,mine:&Values,theirs:&Values)->Result<Values,String>{
    let text=|v:&Values|v.serialize().and_then(|b|String::from_utf8(b).map_err(|_|"Saved native preferences are not UTF-8.".to_string()));
    let (b,m,t)=(text(base)?,text(mine)?,text(theirs)?);
    let has=|text:&str,line:&str|text.lines().any(|l|l==line);
    let mut out=String::new();
    for line in m.lines(){ // same keys in the same order in all three: they were written by this version
        if line.contains('\t'){continue;}
        let line=match line.split_once('=').filter(|_|has(&b,line)){Some((key,_))=>t.lines().find(|l|l.split_once('=').is_some_and(|(k,_)|k==key)).unwrap_or(line),None=>line};
        out.push_str(line);out.push('\n');
    }
    for line in t.lines().filter(|l|l.contains('\t') && (has(&m,l) || !has(&b,l))).chain(m.lines().filter(|l|l.contains('\t') && !has(&b,l) && !has(&t,l))){out.push_str(line);out.push('\n');}
    let mut value=Values::parse(&out)?;value.profile.private=mine.profile.private;Ok(value)
}
// `observed`: the file as last read or written here; `base`: the settings this window's own changes are counted from.
pub struct Store{root:PathBuf,observed:Option<Vec<u8>>,base:Values,pub value:Values}
impl Store{
    // No saved preferences yet in a normal window: the first run of this profile, when the welcome is offered.
    pub fn first_run(&self)->bool{self.observed.is_none() && !self.value.profile.private}
}
impl Store{
    pub fn load(root:&Path,args:&[String])->Result<Self,String>{
        let observed=read(&root.join(FILE))?;
        let mut value=match &observed{None=>{let mut v=Values::default();if args.iter().any(|a|a=="--test-open-file")&&args.iter().any(|a|a=="--test-download-save-dialog"){v.ask_where_to_save=true;} v},Some(bytes)=>Values::parse(std::str::from_utf8(bytes).map_err(|_|"Saved native preferences are not UTF-8.")?)?};
        let base=value.clone();let has=|s:&str|args.iter().any(|a|a==s);
        let overrides=Preferences::from_args(args);value.profile.private=overrides.private;
        if has("--disable-password-saving"){value.profile.save_passwords=false;}if has("--disable-autofill"){value.profile.autofill=false;}
        if has("--strict-tracking"){value.profile.strict=true;}if has("--online-reputation"){value.profile.online_reputation=true;}
        Ok(Self{root:root.into(),observed,base,value})
    }
    // Raijin Bolt (ad blocking) switched in another window: one switch for every window, so it is taken here too, whatever else was saved there. The
    // rest of what another window saved shows when this window saves something itself (merge) or is opened again.
    pub fn adopt_adblock(&mut self)->bool{
        if self.value.profile.private{return false;}
        let Ok(Some(bytes))=read(&self.root.join(FILE)) else{return false};
        if Some(&bytes)==self.observed.as_ref(){return false;}
        let Ok(saved)=std::str::from_utf8(&bytes).map_err(|_|String::new()).and_then(Values::parse) else{return false};
        self.base.adblock=saved.adblock;
        if saved.adblock==self.value.adblock{return false;}
        self.value.adblock=saved.adblock;true
    }
    pub fn apply(&mut self,value:Values)->Result<(),String>{
        // Mode is not a serializable preference and cannot be changed by the UI.
        if self.value.profile.private!=value.profile.private{return Err("A window cannot change its profile mode.".into());}
        let (mut value,mut bytes)=(value.clone(),value.serialize()?);
        if !self.value.profile.private{
            // A change to session restore must serialize with saves from other windows.
            let _session = (self.value.restore_session != value.restore_session)
                .then(|| crate::session::lock_preferences_change(&self.root)).transpose()?;
            let _lock=Lock::open(&self.root.join("native-preferences.lock"))?;
            // Another window saved since: before, every save here failed until this window was opened again.
            let disk=read(&self.root.join(FILE))?;
            if disk!=self.observed{
                let theirs=disk.as_ref().and_then(|b|std::str::from_utf8(b).ok()).ok_or("Saved native preferences could not be read.").map_err(String::from).and_then(Values::parse)?;
                value=merge(&self.base,&value,&theirs)?;bytes=value.serialize()?;
            }
            static NEXT:AtomicU64=AtomicU64::new(0);
            let path=self.root.join(format!("native-preferences-{}-{}.tmp",std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed)));
            let mut file=OpenOptions::new().write(true).create_new(true).open(&path).map_err(|_|"Could not prepare saved preferences.")?;
            let result=(||{
                file.write_all(&bytes).and_then(|_|file.sync_all()).map_err(|_|"Could not flush saved preferences.")?;drop(file);
                let ok=unsafe{MoveFileExW(crate::webview::wide(&path.to_string_lossy()).as_ptr(),crate::webview::wide(&self.root.join(FILE).to_string_lossy()).as_ptr(),1|8)!=0};
                if !ok{return Err("Could not replace saved preferences; existing settings were retained.");}Ok(())
            })();
            if result.is_err(){let _=fs::remove_file(&path);}result?;self.observed=Some(bytes);
        }
        self.base=value.clone();self.value=value;Ok(())
    }
}
#[link(name="kernel32")]unsafe extern "system"{
    fn CreateFileW(path:*const u16,access:u32,share:u32,security:*mut std::ffi::c_void,disposition:u32,flags:u32,template:*mut std::ffi::c_void)->*mut std::ffi::c_void;
    fn CloseHandle(handle:*mut std::ffi::c_void)->i32;
    fn MoveFileExW(from:*const u16,to:*const u16,flags:u32)->i32;
}
pub(crate) struct Lock(*mut std::ffi::c_void);
impl Lock{pub(crate) fn open(path:&Path)->Result<Self,String>{let h=unsafe{CreateFileW(crate::webview::wide(&path.to_string_lossy()).as_ptr(),0xc0000000,0,std::ptr::null_mut(),4,0x00200080,std::ptr::null_mut())};if h as isize == -1{Err("Another window is saving preferences. Try again shortly.".into())}else{Ok(Self(h))}}}
impl Drop for Lock{fn drop(&mut self){unsafe{CloseHandle(self.0);}}}

// WPF PrivacyPolicy.CleanTrackingParameters: host GETs only. Signed/auth links
// and ambiguous encodings remain byte-for-byte intact; never rewrites forms.
pub fn clean_tracking(url:&str)->String{
    if url.len()>32768 || permissions::web_origin(url).is_none(){return url.into();}
    if url.as_bytes().iter().enumerate().any(|(i,b)|*b==b'%' && url.as_bytes().get(i+1..i+3).is_none_or(|pair|!pair.iter().all(u8::is_ascii_hexdigit))){return url.into();}
    let Some(q)=url.find('?')else{return url.into();};let end=url.find('#').unwrap_or(url.len());if end<q{return url.into();}
    fn key(part:&str)->Option<String>{
        let bytes=part.split('=').next()?.as_bytes();let mut result=Vec::new();let mut i=0;
        while i<bytes.len(){if bytes[i]==b'%' {let hex=std::str::from_utf8(bytes.get(i+1..i+3)?).ok()?;result.push(u8::from_str_radix(hex,16).ok()?);i+=3;}else{result.push(bytes[i]);i+=1;}}
        Some(String::from_utf8(result).ok()?.to_ascii_lowercase())
    }
    let parts:Vec<_>=url[q+1..end].split('&').collect();let Some(keys)=parts.iter().map(|s|key(s)).collect::<Option<Vec<_>>>()else{return url.into();};
    if keys.iter().any(|k|k.contains("signature") || ["sig","token","access_token","id_token","code","state","hmac","hash","policy","key-pair-id"].contains(&k.as_str()) || k.starts_with("x-amz-") || k.starts_with("x-goog-")){return url.into();}
    let kept:Vec<_>=parts.iter().zip(&keys).filter(|(_,k)|!k.starts_with("utm_") && !["fbclid","gclid","dclid","msclkid","mc_cid","mc_eid","igshid"].contains(&k.as_str())).map(|(p,_)|*p).collect();
    if kept.len()==parts.len(){return url.into();}format!("{}{}{}",&url[..q],if kept.is_empty(){String::new()}else{format!("?{}",kept.join("&"))},&url[end..])
}
#[cfg(test)]mod tests{
    #[test]fn secure_dns_defaults_to_quad9_round_trips_and_older_files_get_it(){
        let v=Values::default();assert_eq!((v.secure_dns,v.secure_dns_strict,v.secure_dns_custom.as_str()),(2,false,""));
        let text=String::from_utf8(v.serialize().unwrap()).unwrap();assert!(text.contains("secureDns=Quad9\nsecureDnsCustom=\"\"\nsecureDnsStrict=false\n"));
        assert_eq!(Values::parse(&v14(&text)).unwrap().secure_dns,2); // a file saved before Secure DNS existed: on, with Quad9
        let mut c=v.clone();c.secure_dns=crate::secure_dns::CUSTOM;assert!(c.serialize().is_err()); // Custom needs an address
        c.secure_dns_custom="https://doh.example/dns-query".into();c.secure_dns_strict=true;assert_eq!(Values::parse(std::str::from_utf8(&c.serialize().unwrap()).unwrap()).unwrap(),c);
        for bad in [text.replace("secureDns=Quad9","secureDns=Other"),text.replace("secureDnsCustom=\"\"","secureDnsCustom=\"http://x.example/q\""),text.replace("secureDnsStrict=false","secureDnsStrict=maybe")]{assert!(Values::parse(&bad).is_err(),"{bad}");}
    }

    #[allow(dead_code)] fn v14(text:&str)->String{text.replace("RaijinNativePreferences=16","RaijinNativePreferences=14").lines().filter(|l|!l.starts_with("secureDns")&&!l.starts_with("adblock=")).map(|l|format!("{l}\n")).collect()}

    use super::*;
    fn root()->PathBuf{static NEXT:AtomicU64=AtomicU64::new(0);let root=PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("RaijinDevTests").join(format!("native-preferences-unit-{}-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),NEXT.fetch_add(1,Ordering::Relaxed)));fs::create_dir_all(&root).unwrap();root}
    #[test]fn raijin_bolt_switch_saves_defaults_on_and_crosses_windows_only_alone(){
        assert!(Values::default().adblock);
        let mut off=Values::default();off.adblock=false;
        let text=String::from_utf8(off.serialize().unwrap()).unwrap();assert!(text.starts_with("RaijinNativePreferences=16\n") && text.contains("\nadblock=false\n"));
        assert!(!Values::parse(&text).unwrap().adblock);
        let v15=text.replace("RaijinNativePreferences=16","RaijinNativePreferences=15").replace("adblock=false\n","");assert!(Values::parse(&v15).unwrap().adblock,"older files keep blocking on");
        let r=root();let mut a=Store::load(&r,&[]).unwrap();let mut b=Store::load(&r,&[]).unwrap();
        a.apply(off.clone()).unwrap();assert!(b.adopt_adblock() && !b.value.adblock,"the other window takes the switch");
        let mut again=b.value.clone();again.adblock=true;b.apply(again).unwrap();assert!(a.adopt_adblock() && a.value.adblock,"and the save there still works");
        let mut theme=a.value.clone();theme.adblock=false;theme.history_days=7;a.apply(theme).unwrap();assert!(b.adopt_adblock() && !b.value.adblock && b.value.history_days==0,"the switch is taken, the change saved with it is not");
        let mut on=b.value.clone();on.adblock=true;b.apply(on).unwrap();assert!(b.value.adblock && b.value.history_days==7,"switched back here: kept, with the other window's change");
        let _=fs::remove_dir_all(&r);
    }
    #[test]fn settings_round_trip_and_reject_unknown_incomplete_or_duplicate_data(){
        let mut v=Values::default();v.profile.strict=true;v.set_blocked("https://example.test",2,true).unwrap();let data=v.serialize().unwrap();assert_eq!(Values::parse(std::str::from_utf8(&data).unwrap()).unwrap(),v);
        let text=String::from_utf8(data).unwrap();for s in [text.replace("=16\n","=17\n"),text.replace("autofill=true\n",""),format!("{text}httpsFirst=false\n"),format!("{text}unknown=true\n"),format!("{text}blocked\tcamera\thttps://example.test\n"),text.trim_end().into()]{assert!(Values::parse(&s).is_err());}
    }
    #[test]fn search_engine_round_trips_and_older_formats_default_to_google(){
        let mut v=Values::default();assert_eq!(v.search_engine,0);v.search_engine=2;let text=String::from_utf8(v.serialize().unwrap()).unwrap();assert!(text.contains("searchEngine=Brave Search\n"));assert_eq!(Values::parse(&text).unwrap(),v);
        assert!(Values::parse(&text.replace("searchEngine=Brave Search","searchEngine=Yahoo")).is_err());
        let v2="RaijinNativePreferences=2\nsavePasswords=true\nautofill=true\nstrictTracking=false\nonlineReputation=false\nhttpsFirst=true\nquietNotifications=true\nremoveTracking=true\nwebsiteDark=true\n";let old=Values::parse(v2).unwrap();assert!(old.website_mode==2 && old.search_engine==0);
        assert!(Values::parse(&format!("{v2}searchEngine=Bing\n")).is_err());assert!(search_url(3).ends_with("query="));
    }
    #[test]fn tab_layout_round_trips_and_format_three_loads_horizontal(){
        let mut v=Values::default();assert!(!v.vertical_tabs);v.vertical_tabs=true;let text=String::from_utf8(v.serialize().unwrap()).unwrap();assert!(text.starts_with("RaijinNativePreferences=16\n") && text.contains("verticalTabs=true\n"));assert_eq!(Values::parse(&text).unwrap(),v);
        let v3="RaijinNativePreferences=3\nsavePasswords=true\nautofill=true\nstrictTracking=false\nonlineReputation=false\nhttpsFirst=true\nquietNotifications=true\nremoveTracking=true\nwebsiteDark=false\nsearchEngine=Bing\n";let old=Values::parse(v3).unwrap();assert!(!old.vertical_tabs && old.search_engine==4);
        assert!(Values::parse(&format!("{v3}verticalTabs=true\n")).is_err());assert!(Values::parse(&text.replace("verticalTabs=true\n","")).is_err());
    }
    #[test]fn restore_session_defaults_on_round_trips_and_format_four_loads_on(){
        let mut v=Values::default();assert!(v.restore_session);v.restore_session=false;let text=String::from_utf8(v.serialize().unwrap()).unwrap();assert!(text.contains("restoreSession=false\n"));assert_eq!(Values::parse(&text).unwrap(),v);
        let v4="RaijinNativePreferences=4\nsavePasswords=true\nautofill=true\nstrictTracking=false\nonlineReputation=false\nhttpsFirst=true\nquietNotifications=true\nremoveTracking=true\nwebsiteDark=false\nsearchEngine=Google\nverticalTabs=true\n";let old=Values::parse(v4).unwrap();assert!(old.restore_session && old.vertical_tabs);
        assert!(Values::parse(&format!("{v4}restoreSession=false\n")).is_err());
    }
    #[test]fn theme_round_trips_and_format_five_loads_midnight(){
        let mut v=Values::default();assert_eq!(v.theme,0);v.theme=9;let text=String::from_utf8(v.serialize().unwrap()).unwrap();assert!(text.contains("theme=Sakura\n"));assert_eq!(Values::parse(&text).unwrap(),v);
        assert!(Values::parse(&text.replace("theme=Sakura","theme=System")).is_err());for (old,new) in [("Storm glass",0),("Midnight",0),("Light",6),("Rose gold",8),("Frosted glass",7),("Mist",7),("Jade",7),("Aurora",3),("Typhoon",3),("Dusk",4),("Plasma",4),("Ember",5),("Volt",2),("Pink",9),("Fūjin",7),("Raijū",2)]{assert_eq!(Values::parse(&text.replace("theme=Sakura",&format!("theme={old}"))).unwrap().theme,new,"{old}");} // Retired themes load as their Raijin replacements (2026-12-01)
        let v5="RaijinNativePreferences=5\nsavePasswords=true\nautofill=true\nstrictTracking=false\nonlineReputation=false\nhttpsFirst=true\nquietNotifications=true\nremoveTracking=true\nwebsiteDark=false\nsearchEngine=Google\nverticalTabs=false\nrestoreSession=true\n";assert_eq!(Values::parse(v5).unwrap().theme,0);
        assert!(Values::parse(&format!("{v5}theme=Light\n")).is_err());
    }
    #[test]fn sidebar_width_round_trips_bounded_and_format_six_loads_full_width(){
        let mut v=Values::default();assert_eq!(v.sidebar_width,252);v.sidebar_width=200;let text=String::from_utf8(v.serialize().unwrap()).unwrap();assert!(text.contains("sidebarWidth=200\n"));assert_eq!(Values::parse(&text).unwrap(),v);
        for bad in ["179","253","-1","x",""]{assert!(Values::parse(&text.replace("sidebarWidth=200",&format!("sidebarWidth={bad}"))).is_err());}
        let v6=old_format(&text,6).replace("sidebarWidth=200\n","").replace("sidebarVisible=true\n","");assert_eq!(Values::parse(&v6).unwrap().sidebar_width,252);
    }
    #[test]fn search_button_is_off_by_default_round_trips_and_format_twelve_loads_off(){
        let mut v=Values::default();assert!(!v.search_button);v.search_button=true;let text=String::from_utf8(v.serialize().unwrap()).unwrap();assert!(text.contains("searchButton=true\n"));assert_eq!(Values::parse(&text).unwrap(),v);
        let v12=v14(&text).replace("RaijinNativePreferences=14","RaijinNativePreferences=12").replace("slimSidebar=true\n","").replace("searchButton=true\n","");assert!(!Values::parse(&v12).unwrap().search_button);
        assert!(Values::parse(&format!("{v12}searchButton=true\n")).is_err());
    }
    #[test]fn bookmarks_bar_round_trips_and_format_eleven_loads_shown(){
        let mut v=Values::default();assert!(v.bookmarks_bar);v.bookmarks_bar=false;let text=String::from_utf8(v.serialize().unwrap()).unwrap();assert!(text.contains("bookmarksBar=false\n"));assert_eq!(Values::parse(&text).unwrap(),v);
        let v11=v14(&text).replace("RaijinNativePreferences=14","RaijinNativePreferences=11").replace("slimSidebar=true\n","").replace("searchButton=false\n","").replace("bookmarksBar=false\n","");assert!(Values::parse(&v11).unwrap().bookmarks_bar);
        assert!(Values::parse(&format!("{v11}bookmarksBar=false\n")).is_err());
    }
    #[test]fn sidebar_visibility_round_trips_and_format_seven_loads_shown(){
        let mut v=Values::default();assert!(v.sidebar_visible);v.sidebar_visible=false;let text=String::from_utf8(v.serialize().unwrap()).unwrap();assert!(text.contains("sidebarVisible=false\n"));assert_eq!(Values::parse(&text).unwrap(),v);
        let v7=old_format(&text,7).replace("sidebarVisible=false\n","");assert!(Values::parse(&v7).unwrap().sidebar_visible);
        assert!(Values::parse(&format!("{v7}sidebarVisible=false\n")).is_err());
    }
    #[test]fn dark_exceptions_round_trip_bounded_and_format_two_only(){
        let mut v=Values::default();v.website_mode=2;v.set_dark_exception("https://bright.test",true).unwrap();
        let text=String::from_utf8(v.serialize().unwrap()).unwrap();assert_eq!(Values::parse(&text).unwrap(),v);
        assert!(Values::parse(&format!("{text}darkException\thttps://bright.test\n")).is_err());
        assert!(v.set_dark_exception("http://bright.test",true).is_err() && v.set_dark_exception("https://bright.test/",true).is_err());
        for n in 1..64{v.set_dark_exception(&format!("https://s{n}.test"),true).unwrap();}assert!(v.set_dark_exception("https://overflow.test",true).is_err());
        v.set_dark_exception("https://bright.test",false).unwrap();assert!(!v.dark_exceptions.iter().any(|o|o=="https://bright.test"));
        let v1="RaijinNativePreferences=1\nsavePasswords=true\nautofill=true\nstrictTracking=false\nonlineReputation=false\nhttpsFirst=true\nquietNotifications=true\nremoveTracking=true\ndarkException\thttps://bright.test\n";assert!(Values::parse(v1).is_err());
    }
    #[test]fn format_one_files_still_load_with_website_dark_off(){
        let v1="RaijinNativePreferences=1\nsavePasswords=true\nautofill=true\nstrictTracking=true\nonlineReputation=false\nhttpsFirst=true\nquietNotifications=true\nremoveTracking=true\n";
        let v=Values::parse(v1).unwrap();assert!(v.website_mode==1 && !v.darkening() && v.profile.strict);
        assert!(Values::parse(&format!("{v1}websiteDark=true\n")).is_err()); // A format-1 file has exactly seven choices.
        let mut dark=v.clone();dark.website_mode=2;assert_eq!(Values::parse(std::str::from_utf8(&dark.serialize().unwrap()).unwrap()).unwrap(),dark);
    }
    #[test]fn startup_cleanup_is_opt_in_and_retention_is_bounded(){
        let mut v=Values::default();assert!(!v.clear_site_startup&&!v.clear_cache_startup&&v.history_days==0);
        let text=String::from_utf8(v.serialize().unwrap()).unwrap();
        let old=v14(&text).replace("RaijinNativePreferences=14","RaijinNativePreferences=9").replace("slimSidebar=true\n","").replace("searchButton=false\n","").replace("bookmarksBar=true\n","").replace("sleepTabs=true\nsleepAfterMinutes=5\naskWhereToSave=false\nlastDownloadFolder=\"\"\n","").replace("clearSiteOnStartup=false\nclearCacheOnStartup=false\nhistoryDays=0\n","");
        assert_eq!(Values::parse(&old).unwrap(),v);
        for days in [0,1,7,30,90]{v.clear_site_startup=true;v.clear_cache_startup=true;v.history_days=days;assert_eq!(Values::parse(std::str::from_utf8(&v.serialize().unwrap()).unwrap()).unwrap(),v);}
        for bad in ["-1","2","91","4294967296","","true"]{assert!(Values::parse(&text.replace("historyDays=0",&format!("historyDays={bad}"))).is_err());}
        assert!(Values::parse(&text.replace("clearCacheOnStartup=false\n","")).is_err());
        assert!(Values::parse(&format!("{text}historyDays=0\n")).is_err());
    }
    #[test]fn sleep_and_save_options_round_trip_upgrade_and_reject_invalid_paths_or_delays(){
        let mut v=Values::default();assert!(v.sleep_tabs&&v.sleep_after_minutes==5&&!v.ask_where_to_save&&v.last_download_folder.is_empty());
        let text=String::from_utf8(v.serialize().unwrap()).unwrap();
        let old=v14(&text).replace("RaijinNativePreferences=14","RaijinNativePreferences=10").replace("slimSidebar=true\n","").replace("searchButton=false\n","").replace("bookmarksBar=true\n","").replace("sleepTabs=true\nsleepAfterMinutes=5\naskWhereToSave=false\nlastDownloadFolder=\"\"\n","");
        assert_eq!(Values::parse(&old).unwrap(),v);
        for minutes in [1,7,120]{v.sleep_tabs=false;v.sleep_after_minutes=minutes;v.ask_where_to_save=true;v.last_download_folder=r"C:\Owned fixtures\日本語\Downloads".into();assert_eq!(Values::parse(std::str::from_utf8(&v.serialize().unwrap()).unwrap()).unwrap(),v);}
        for minutes in ["0","121","-1","4294967296","five",""]{assert!(Values::parse(&text.replace("sleepAfterMinutes=5",&format!("sleepAfterMinutes={minutes}"))).is_err());}
        for folder in [r"relative\Downloads",r"C:relative","\\0","\"broken",r#""C:\\bad\nfolder""#]{let value=if folder.starts_with('"'){folder.into()}else{crate::json::quote(folder)};assert!(Values::parse(&text.replace("lastDownloadFolder=\"\"",&format!("lastDownloadFolder={value}"))).is_err(),"{folder}");}
        assert!(Values::parse(&text.replace("askWhereToSave=false\n","")).is_err());
    }
    // Current file rewritten as an older format: remove startup keys and map appearance to the old switch.
    fn old_format(text:&str,n:u32)->String{v14(&text).replace("RaijinNativePreferences=14",&format!("RaijinNativePreferences={n}")).replace("slimSidebar=true\n","").replace("searchButton=false\n","").replace("searchButton=true\n","").replace("bookmarksBar=true\n","").replace("bookmarksBar=false\n","").replace("sleepTabs=true\nsleepAfterMinutes=5\naskWhereToSave=false\nlastDownloadFolder=\"\"\n","").replace("websiteMode=System\ndarkFrom=20:00\nlightFrom=07:00\n","websiteDark=false\n").replace("clearSiteOnStartup=false\nclearCacheOnStartup=false\nhistoryDays=0\n","")}
    #[test]fn website_modes_and_schedule_round_trip_strictly_and_older_files_map_the_switch(){
        let mut v=Values::default();assert!(v.website_mode==0 && v.darkening() && v.dark_from==1200 && v.light_from==420);
        v.website_mode=3;v.dark_from=parse_time("22:15").unwrap();v.light_from=parse_time("06:45").unwrap();
        let text=String::from_utf8(v.serialize().unwrap()).unwrap();assert!(text.contains("websiteMode=Scheduled\ndarkFrom=22:15\nlightFrom=06:45\n"));assert_eq!(Values::parse(&text).unwrap(),v);
        for bad in ["24:00","7:00","07:60","07-00","0700 ","+1:00","22:15"]{assert!(Values::parse(&text.replace("lightFrom=06:45",&format!("lightFrom={bad}"))).is_err(),"{bad}");}
        assert!(Values::parse(&text.replace("websiteMode=Scheduled","websiteMode=Auto")).is_err());
        assert!(Values::parse(&format!("{text}websiteDark=true\n")).is_err());
        for (m,on) in [(1,false),(2,true),(4,false),(0,true)]{v.website_mode=m;assert_eq!(v.darkening(),on);}
        assert_eq!(format_time(parse_time("00:05").unwrap()),"00:05");
    }
    #[test]fn permission_rules_are_exact_secure_denials_and_bounded(){
        let mut v=Values::default();assert!(v.set_blocked("http://example.test",2,true).is_err());assert!(v.set_blocked("https://Example.test",2,true).is_err());assert!(v.set_blocked("https://example.test/",2,true).is_err());
        v.set_blocked("https://example.test",2,true).unwrap();assert!(v.blocked("https://example.test/path",2));assert!(!v.blocked("https://example.test:444/",2));assert!(!v.blocked("https://example.test/",1));
        for n in 1..256{v.set_blocked(&format!("https://site{n}.test"),2,true).unwrap();}assert!(v.set_blocked("https://overflow.test",2,true).is_err());
        v.set_blocked("https://example.test",2,false).unwrap();assert!(!v.blocked("https://example.test",2));
    }
    #[test]fn store_writes_atomically_detects_conflicts_and_keeps_private_edits_memory_only(){
        let root=root();let mut first=Store::load(&root,&[]).unwrap();let mut stale=Store::load(&root,&[]).unwrap();let mut value=first.value.clone();value.profile.strict=true;first.apply(value).unwrap();
        // A save from a window that has not seen that change keeps both, and never writes the older setting back.
        stale.apply(stale.value.clone()).unwrap();assert!(stale.value.profile.strict);
        let mut mine=stale.value.clone();mine.vertical_tabs=true;mine.set_blocked("https://a.test",2,true).unwrap();stale.apply(mine).unwrap();
        let mut theirs=first.value.clone();theirs.profile.strict=false;theirs.set_blocked("https://b.test",2,true).unwrap();theirs.set_dark_exception("https://c.test",true).unwrap();first.apply(theirs).unwrap();
        for v in [&first.value,&Store::load(&root,&[]).unwrap().value]{assert!(!v.profile.strict && v.vertical_tabs && v.blocked.len()==2 && v.dark_exceptions.len()==1,"{v:?}");}
        let mut removed=stale.value.clone();removed.set_blocked("https://a.test",2,false).unwrap();stale.apply(removed).unwrap();assert_eq!(stale.value.blocked,[("https://b.test".to_string(),2)]);
        first.apply(first.value.clone()).unwrap();first.apply({let mut v=first.value.clone();v.vertical_tabs=false;v.blocked.clear();v.dark_exceptions.clear();v}).unwrap();let before=fs::read(root.join(FILE)).unwrap();
        let mut private=Store::load(&root,&["--private".into()]).unwrap();let mut value=private.value.clone();value.set_blocked("https://private.test",2,true).unwrap();private.apply(value).unwrap();assert_eq!(fs::read(root.join(FILE)).unwrap(),before);assert!(Store::load(&root,&[]).unwrap().value.blocked.is_empty());
        let empty=root.join("private-only");fs::create_dir(&empty).unwrap();let mut p=Store::load(&empty,&["--private".into()]).unwrap();p.apply(p.value.clone()).unwrap();assert_eq!(fs::read_dir(empty).unwrap().count(),0);
        fs::write(root.join(FILE),b"broken").unwrap();assert!(Store::load(&root,&[]).is_err());assert_eq!(fs::read(root.join(FILE)).unwrap(),b"broken");
    }
    #[test]fn tracking_cleanup_preserves_signed_links_and_only_removes_known_keys(){
        assert_eq!(clean_tracking("https://example.test/a?%75tm_source=x&keep=%2F#frag"),"https://example.test/a?keep=%2F#frag");
        assert_eq!(clean_tracking("https://example.test/?gclid=1"),"https://example.test/");
        for u in ["https://example.test/?utm_source=x&token=secret","https://example.test/?utm_source=x&X-Amz-Signature=abc","https://example.test/?utm_source=x&key=%zz","https://example.test/#?utm_source=x"]{assert_eq!(clean_tracking(u),u);}
    }
    #[test]fn save_lock_excludes_a_second_writer_without_mutating_settings(){
        let root=root();let lock=Lock::open(&root.join("native-preferences.lock")).unwrap();
        assert!(Lock::open(&root.join("native-preferences.lock")).is_err());assert!(!root.join(FILE).exists());drop(lock);
        assert!(Lock::open(&root.join("native-preferences.lock")).is_ok());
    }
}

#[cfg(test)]mod obsolete_site_rules_tests{
    use super::*;
    #[test]fn files_saved_with_the_removed_site_data_rules_still_load(){
        let text=String::from_utf8(Values::default().serialize().unwrap()).unwrap();
        let mut lines:Vec<&str>=text.lines().collect();lines.insert(1,"siteDefault=delete");lines.insert(2,"siteRule\texample.com\tkeep");lines.insert(3,"siteRule\tother.test\tdelete");
        let old=format!("{}\n",lines.join("\n"));
        let v=Values::parse(&old).expect("loads");
        assert_eq!(String::from_utf8(v.serialize().unwrap()).unwrap(),text,"the obsolete lines are not written back");
    }
}
