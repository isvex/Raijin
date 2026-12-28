//! Bounded C ABI. No JavaScript resources, file access, network or callbacks.
//! Callers own handle lifetime; buffers must be readable for the call.
use adblock::{Engine, lists::{FilterSet, ParseOptions}, request::Request};
use std::{ffi::{c_char, CString}, panic::{catch_unwind, AssertUnwindSafe}, slice, str};
mod resources;
mod urlskip;
mod uritransform;
const MAX_RULES: usize = 16 * 1024 * 1024;
const MAX_URL: usize = 8192;
// `packed` is the generic-hide index as one JSON object {"s":"\n.a\n.b\n","c":[".a.b"]}: sorted single-token selectors as newline-delimited text (the page binary-searches it, no array or Set is ever built) and the few compound selectors as an array. Built once; empty when there is nothing to hide generically.
// `$urlskip` rules: an engine over the rules' patterns (debug info on, so a match names its rule line) and the extraction steps per rule line.
struct UrlSkip { engine:Engine, rules:std::collections::HashMap<String,Vec<urlskip::Step>> }
// `$uritransform` rules: the same shape (an engine over the patterns that names the matching rule line, and the transform per line).
struct UriTransform { engine:Engine, rules:std::collections::HashMap<String,uritransform::Transform> }
pub struct RaijinEngine { core:Engine, strict:Option<Engine>, urlskip:Option<UrlSkip>, transform:Option<UriTransform>, transform_text:String, packed:String, global_exceptions:std::collections::HashSet<String>, urlskip_text:String, rp_exceptions:Option<Engine>, rp_exception_text:String, common_hide:std::sync::OnceLock<CommonHide> }
impl std::ops::Deref for RaijinEngine {type Target=Engine;fn deref(&self)->&Engine{&self.core}}
fn simple_token(s:&str)->bool {let b=s.as_bytes();!b.is_empty()&&b.len()<=128&&(b[0].is_ascii_alphabetic()||b[0]==b'_')&&b.iter().all(|c|c.is_ascii_alphanumeric()||*c==b'_'||*c==b'-')}
fn simple_selector(s:&str)->bool{s.len()>1&&(s.starts_with('.')||s.starts_with('#'))&&simple_token(&s[1..])}
// Generic class/id hide index bounds: the public lists carry ~28k such tokens (2026-11); a smaller cap silently dropped every class sorted after the first few thousand (for example .sticky-ad-container).
const MAX_INDEX: usize = 65536;
const MAX_INDEX_BYTES: usize = 1048576;
fn indexed_selector(s:&str)->bool{
    if s.len()<2||s.len()>512||!(s.starts_with('.')||s.starts_with('#')){return false;}
    let mut count=0;for part in s[1..].split('.'){count+=1;if count>4||!simple_token(part){return false;}}true
}
// The class or id a generic rule is keyed by (the upstream engine's `key_from_selector`, ASCII only): `#gdpr[data-x]` -> `#gdpr`, `.ad > div` -> `.ad`.
fn generic_key(s:&str)->Option<&str>{
    if !(s.starts_with('.')||s.starts_with('#')){return None;}
    let end=1+s[1..].bytes().take_while(|b|b.is_ascii_alphanumeric()||*b==b'_'||*b==b'-').count();
    simple_token(&s[1..end]).then(|| &s[..end])
}
// A class/id-led generic rule that is not a plain index entry (attributes, combinators, pseudo-classes): served through the page's compound list and applied only
// once its key appears and the rule matches. Generic `:has()` stays out (it would be evaluated on every page).
fn generic_complex(s:&str)->bool{!indexed_selector(s)&&generic_key(s).is_some()&&relational_offset(s).is_none()&&safe_cosmetic(s)}
mod safe_selector;
// (the procedural selector compiler, procedural_compile.rs, is used by the shell's publisher and per-host table, not by the engine)
const MAX_RELATIONAL_SELECTORS: usize = 32;
const MAX_HIDE_SELECTORS: usize = 4096;
const MAX_HIDE_BYTES: usize = 256 * 1024;
fn attribute_marker(s:&str)->bool{
    let Some(inner)=s.strip_prefix('[').and_then(|s|s.strip_suffix(']')) else{return false;};
    if let Some((name,value))=inner.split_once("=\""){
        simple_token(name)&&value.strip_suffix('"').is_some_and(simple_token)
    }else{simple_token(inner)}
}
fn relational_offset(s:&str)->Option<usize>{s.as_bytes().windows(5).position(|part|part.eq_ignore_ascii_case(b":has("))}
fn relational_selector(s:&str)->bool{
    let Some(at)=relational_offset(s) else{return false;};
    if !s.ends_with(')') || !simple_selector(&s[..at]){return false;}
    let inner=s[at+5..s.len()-1].trim_matches(' ');
    let inner=inner.strip_prefix('>').map_or(inner,|value|value.trim_start_matches(' '));
    simple_selector(inner)||attribute_marker(inner)
}
fn safe_cosmetic(s:&str)->bool{
    // The shared bounded CSS grammar first (child/sibling combinators, attribute operators, nested :not/:is/:where/:has, any text in a quoted attribute value); the older, narrower acceptance below stays as a fallback.
    if safe_selector::is_safe_css_selector(s){return true;}
    if s.is_empty() || s.len()>512 || !s.bytes().all(|b|(32..=126).contains(&b)){return false;}
    if relational_offset(s).is_some(){return relational_selector(s);}
    let lower=s.to_ascii_lowercase();
    !s.contains(['{','}','\\','@','<','>']) && ![":style(",":matches-",":upward(",":xpath(",":remove(",":has-text(",":remove-",":others(",":shadow(",":watch-attr(",":min-text-length("].iter().any(|marker|lower.contains(marker))
}
// The tag and attribute rules every page receives (about 1,000: EasyList `##ins.adsbygoogle[data-ad-client]`, cookie banners), checked, sorted and written as JSON once.
// They are the same for every page; checking and sorting them again for each one was nearly all of a page's 0.33 ms (2026-12-22). Built when the first page asks.
struct CommonHide { sorted: Vec<String>, json: String, ends: Vec<u32>, relational: usize, bytes: usize }
impl CommonHide {
    fn new(core: &Engine) -> CommonHide {
        let mut sorted: Vec<String> = core.misc_generic_selectors().filter(|s| safe_cosmetic(s)).map(str::to_string).collect(); sorted.sort_unstable(); sorted.dedup(); sorted.shrink_to_fit();
        let (mut json, mut ends) = (String::new(), Vec::with_capacity(sorted.len()));
        for s in &sorted { json.push(','); json.push_str(&serde_json::to_string(s).unwrap()); ends.push(json.len() as u32); }
        let relational = sorted.iter().filter(|s| relational_offset(s).is_some()).count(); let bytes = sorted.iter().map(|s| s.len() + 1).sum(); json.shrink_to_fit();
        CommonHide { sorted, json, ends, relational, bytes }
    }
}
// The selectors a page hides, as a sorted JSON array: the common ones without those the page excepts, and its own.
fn hide_list(e: &RaijinEngine, u: &str) -> String {
    let page = e.url_specific_resources(u);
    let mut own: Vec<String> = page.hide_selectors.into_iter().filter(|s| safe_cosmetic(s)).collect(); own.sort_unstable();
    let none = CommonHide { sorted: vec![], json: String::new(), ends: vec![], relational: 0, bytes: 0 };
    let common = if page.generichide { &none } else { e.common_hide.get_or_init(|| CommonHide::new(&e.core)) };
    own.retain(|s| page.exceptions.contains(s) || common.sorted.binary_search(s).is_err());
    let relational = common.relational + own.iter().filter(|s| relational_offset(s).is_some()).count();
    if relational > MAX_RELATIONAL_SELECTORS || common.sorted.len() + own.len() > MAX_HIDE_SELECTORS || common.bytes + own.iter().map(|s| s.len() + 1).sum::<usize>() > MAX_HIDE_BYTES {
        let mut all: Vec<&str> = common.sorted.iter().filter(|s| !page.exceptions.contains(*s)).chain(&own).map(String::as_str).collect(); all.sort_unstable(); bound_hide(&mut all);
        return serde_json::to_string(&all).unwrap();
    }
    // The pieces of the common text between the places where one of the page's own goes in (Some) or an excepted one comes out (None).
    let mut edits: Vec<(usize, Option<&str>)> = page.exceptions.iter().filter_map(|x| common.sorted.binary_search(x).ok()).map(|at| (at, None)).collect();
    edits.extend(own.iter().map(|s| (common.sorted.partition_point(|c| c < s), Some(s.as_str())))); edits.sort_unstable_by_key(|(at, s)| (*at, s.is_none(), *s));
    let start = |at: usize| if at == 0 { 0 } else { common.ends[at - 1] as usize };
    let (mut out, mut from) = (String::with_capacity(common.json.len() + own.iter().map(|s| s.len() + 8).sum::<usize>() + 2), 0); out.push('[');
    for (at, s) in edits {
        out.push_str(&common.json[from..start(at)]); from = start(at);
        match s { Some(s) => { out.push(','); out.push_str(&serde_json::to_string(s).unwrap()); } None => from = common.ends[at] as usize }
    }
    out.push_str(&common.json[from..]); out.push(']');
    if out.as_bytes()[1] == b',' { out.remove(1); }
    out
}
// Every page receives the common rules next to its own. An old cap of 256 kept only the alphabetically first of them and silently dropped the rest, including site rules that
// start with a tag. The bounds below only stop pathological lists.
fn bound_hide(all: &mut Vec<&str>) {
    let mut relational = 0; all.retain(|s| if relational_offset(s).is_some() { relational += 1; relational <= MAX_RELATIONAL_SELECTORS } else { true });
    all.truncate(MAX_HIDE_SELECTORS); let mut bytes = 0; all.retain(|s| { bytes += s.len() + 1; bytes <= MAX_HIDE_BYTES });
}
#[cfg(test)] mod hide_list_tests {
    use super::*;
    // The straightforward version `hide_list` replaces.
    pub fn plain(e: &RaijinEngine, u: &str) -> String {
        let r = e.url_cosmetic_resources(u); let mut all: Vec<&str> = r.hide_selectors.iter().map(String::as_str).filter(|s| safe_cosmetic(s)).collect(); all.sort_unstable(); bound_hide(&mut all);
        serde_json::to_string(&all).unwrap()
    }
    #[test] fn a_page_gets_the_common_rules_and_its_own() {
        let generic = ["a[href=\"x\"]", "b[y]", "div[title=\"Zgoda na \u{17c}\"]", "ins.ad", "iframe[src*=\"ads\"]"];
        let mut text = generic.map(|s| format!("##{s}\n")).concat();
        text += "a.test##a[href=\"0\"]\na.test##z.last\na.test##.own\na.test##ins.ad\nb.test#@#a[href=\"x\"]\nb.test#@#ins.ad\nb.test##ins.adx\nc.test#@#b[y]\nc.test##b[y]\n@@||d.test^$generichide\nd.test##.own\n";
        text += &generic.map(|s| format!("e.test#@#{s}\n")).concat(); text += "f.test#@#nothing[here]\n";
        text += &(0..40).map(|i| format!("g.test##.r{i}:has(> .ad)\n")).collect::<String>(); text += &(0..5000).map(|i| format!("h.test##.c{i}\n")).collect::<String>();
        let e = engine(&text);
        for h in ["a.test", "b.test", "c.test", "d.test", "e.test", "f.test", "g.test", "h.test", "other.test", "www.a.test"] { let u = format!("https://{h}/"); assert_eq!(hide_list(&e, &u), plain(&e, &u), "{h}"); }
        assert_eq!(hide_list(&e, "https://e.test/"), "[]"); assert_eq!(hide_list(&engine("a.test##.x"), "https://a.test/"), "[\".x\"]");
    }
    // Opt-in: every page of a request sample and every site the page rules name (RAIJIN_RULES, RAIJIN_SAMPLE).
    #[test] #[ignore] fn every_site_is_unchanged() {
        let (Ok(rules), Ok(sample)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_SAMPLE")) else { return };
        let text = std::fs::read_to_string(rules).unwrap(); let e = engine(&text); let mut hosts: std::collections::BTreeSet<String> = std::fs::read_to_string(sample).unwrap().lines().filter_map(|l| l.split('\t').nth(1).and_then(|u| u.split('/').nth(2)).map(str::to_string)).collect();
        for l in text.lines() { let Some(at) = l.find('#').filter(|at| *at > 0 && matches!(l.as_bytes().get(at + 1), Some(b'#' | b'@'))) else { continue }; for d in l[..at].split(',') { let d = d.trim_start_matches('~').replace(".*", ".com"); if d.contains('.') && !d.contains(['*', '/']) { hosts.insert(d); } } }
        let (mut n, mut old, mut new) = (0, 0f64, 0f64);
        for h in &hosts { let u = format!("https://{h}/"); let t = std::time::Instant::now(); let a = hide_list(&e, &u); new += t.elapsed().as_secs_f64(); let t = std::time::Instant::now(); let b = plain(&e, &u); old += t.elapsed().as_secs_f64(); assert_eq!(a, b, "{h}"); n += 1; }
        eprintln!("HIDE sites={n}: identical; {:.0} -> {:.0} us each", old * 1e6 / n as f64, new * 1e6 / n as f64);
    }
}
fn pack<'a>(simple:impl Iterator<Item=&'a str>,compound:&[String])->String{
    let mut out=String::from("{\"s\":\"");
    let mut any=false;for tok in simple{out.push_str("\\n");out.push_str(tok);any=true;}
    if any{out.push_str("\\n");}
    out.push_str("\",\"c\":");out.push_str(&serde_json::to_string(compound).unwrap());out.push('}');out
}
// `packed` without the selectors a page excepts. The few entries are cut out of the text (each stands between two `\n` marks), where reading and
// writing half a megabyte of JSON took about 3 ms per page on sites with exceptions.
fn packed_without(packed:&str,exceptions:&std::collections::HashSet<String>)->Option<String>{
    let split=packed.rfind("\",\"c\":")?;let simple=packed.strip_prefix("{\"s\":\"")?.get(..split-6)?;let compound=packed.get(split+6..packed.len()-1)?;
    let mut cuts:Vec<(usize,usize)>=Vec::new();
    for x in exceptions{
        if x.is_empty()||!x.bytes().all(|b|b.is_ascii_alphanumeric()||matches!(b,b'.'|b'#'|b'_'|b'-')){continue;} // no other selector is in the text part
        let entry=format!("\\n{x}\\n");
        if simple.contains(&entry){let at=simple.find(&entry)?;cuts.push((at,at+entry.len()-2));} // `contains` is vectorised, `find` is not
    }
    cuts.sort_unstable();
    let mut compound:Vec<String>=serde_json::from_str(compound).ok()?;compound.retain(|c|!c.is_empty()&&!exceptions.contains(c));
    let mut out=String::with_capacity(packed.len());out.push_str("{\"s\":\"");let mut from=0;
    for (a,b) in cuts{out.push_str(&simple[from..a]);from=b;}
    let rest=&simple[from..];if !(out.len()==6&&rest=="\\n"){out.push_str(rest);}
    if out.len()==6&&compound.is_empty(){return Some("[]".to_string());}
    out.push_str("\",\"c\":");out.push_str(&serde_json::to_string(&compound).ok()?);out.push('}');Some(out)
}
#[cfg(test)] mod packed_tests {
    use super::*; use std::collections::HashSet;
    // The straightforward version `packed_without` replaces.
    pub fn by_json(packed:&str,exceptions:&HashSet<String>)->String{
        let v:serde_json::Value=serde_json::from_str(packed).unwrap();let keep=|s:&&str|!s.is_empty()&&!exceptions.contains(*s);
        let simple:Vec<&str>=v["s"].as_str().unwrap().split('\n').filter(keep).collect();
        let compound:Vec<String>=v["c"].as_array().unwrap().iter().filter_map(|x|x.as_str()).filter(keep).map(str::to_string).collect();
        if simple.is_empty()&&compound.is_empty(){"[]".to_string()}else{pack(simple.into_iter(),&compound)}
    }
    #[test] fn cutting_exceptions_out_equals_repacking(){
        let simple=["#a","#ab",".a",".a-b",".ab",".z"];let compound=[".a.b".to_string(),"div[id=\"x\"]".to_string(),"a > .b,\"c\":".to_string()];
        for (n,c) in [(6,3),(6,0),(0,3),(1,0),(1,1)]{let packed=pack(simple.iter().take(n).copied(),&compound[..c]);
            for mask in 0u32..1<<10{let mut x:HashSet<String>=HashSet::new();for (i,s) in simple.iter().map(|s|s.to_string()).chain(compound.iter().cloned()).chain([".absent".to_string()]).enumerate(){if mask>>i&1==1{x.insert(s);}}
                assert_eq!(packed_without(&packed,&x).unwrap(),by_json(&packed,&x),"{n} {c} {x:?}");}}
    }
}
// Strict (top-level navigation) rules: only filters that name the `document` or `all` type, plus their exceptions. Plain rules also match a
// document in this engine, so the general engine must never be asked about navigations. Bounded by the same list size as the engine.
fn strict_filter(line:&str)->bool{
    // Cheapest test first (the option list), then the exclusions: this runs over every rule line when an engine is built.
    let Some((rule,opts))=line.trim().rsplit_once('$') else{return false;};
    opts.split(',').any(|v|matches!(v,"all"|"document"|"doc"))
        && !rule.is_empty() && !rule.starts_with('!') && !rule.starts_with('[') && !rule.contains("##") && !rule.contains("#@#") && !rule.contains("#?#") && !rule.contains("#$#")
}// The valid `$urlskip` lines of `text`: a line whose steps do not parse, or whose regex does not compile, is left out here, so the lines kept
// (and cached) need no check again and their regexes compile only when a link needs them.
fn urlskip_lines(text:&str)->String{
    text.lines().filter(|l|l.contains("urlskip=")&&urlskip::parse_line(l).is_some_and(|(_,steps)|urlskip::compiles(&steps))).fold(String::new(),|mut o,l|{o.push_str(l);o.push('\n');o})
}
// `cached`: the serialized pattern engine of exactly these lines, from the engine cache.
fn urlskip_engine(text:&str,cached:Option<&[u8]>)->Option<UrlSkip>{
    let mut rules=std::collections::HashMap::new();let mut set=FilterSet::new(true);let mut lines=Vec::new();
    for line in text.lines().filter(|l|l.contains("urlskip=")){if let Some((pattern,steps))=urlskip::parse_line(line){if !rules.contains_key(&pattern){lines.push(pattern.clone());rules.insert(pattern,steps);}}}
    if rules.is_empty(){return None;}
    if let Some(engine)=cached.and_then(small_engine){return Some(UrlSkip{engine,rules});}
    set.add_filter_list(lines.join("\n"),ParseOptions::default());
    Some(UrlSkip{engine:Engine::new_with_filter_set(set),rules})
}
fn transform_engine(text:&str)->Option<UriTransform>{
    let mut rules=std::collections::HashMap::new();let mut set=FilterSet::new(true);let mut lines=Vec::new();
    for line in text.lines(){if let Some((pattern,t))=uritransform::parse_line(line){if !rules.contains_key(&pattern){lines.push(pattern.clone());rules.insert(pattern,t);}}}
    if rules.is_empty(){return None;}
    set.add_filter_list(lines.join("\n"),ParseOptions::default());
    Some(UriTransform{engine:Engine::new_with_filter_set(set),rules})
}
// The address a `$uritransform` rule sends this request to (kind "document" for a navigation), or None.
fn transformed(e:&RaijinEngine,u:&str,s:&str,k:&str)->Option<String>{
    let x=e.transform.as_ref()?;let r=Request::new(u,s,k,"GET").ok()?;
    let line=x.engine.check_network_request(&r).filter.and_then(|f|f.raw_line)?;
    uritransform::apply(u,x.rules.get(&line)?)
}
// A small helper engine from its serialized form in the engine cache.
fn small_engine(b:&[u8])->Option<Engine>{if b.is_empty(){return None;}let mut e=Engine::default();e.deserialize(b).ok()?;Some(e)}
fn strict_engine(text:&str)->Option<Engine>{
    let rules:Vec<&str>=text.lines().filter(|l|strict_filter(l)).collect();
    if rules.is_empty(){return None;}
    let mut set=FilterSet::new(false);set.add_filter_list(rules.join("
"),ParseOptions::default());
    Some(Engine::new_with_filter_set(set))
}
// The one stand-in the public lists do not carry for every site: a page that fetches AdSense's `adsbygoogle.js` as bait must get an answer, as with uBO's resource (a failed request reveals
// the blocker). It goes through the same redirect mechanism as every list rule (same resource, same exception handling), so there is no second stand-in path.
const MAX_BLOB: usize = 64 * 1024 * 1024;
const BUILT_IN_REDIRECTS: &str = "||googlesyndication.com/pagead/js/adsbygoogle.js$script,xmlhttprequest,redirect=googlesyndication_adsbygoogle.js";
fn engine(text: &str) -> RaijinEngine { engine_from(text, None) }
// `blob` is a previously serialized core engine of exactly this text and this build (the caller keys it); a blob that does not load falls back to compiling the text. Measured on the real rules:
// compiling the core takes about 94 ms and 24 MB peak, loading the blob about 20 ms and 8 MB, for the same answers.
fn engine_from(text: &str, blob: Option<&[u8]>) -> RaijinEngine {
    if let Some(e) = blob.and_then(engine_from_bundle) { return e; }
    let scan = scan(text);
    let mut tokens = scan.tokens; tokens.sort_unstable(); tokens.dedup();
    let mut classes=vec![];let mut ids=vec![];
    for selector in tokens.into_iter().take(MAX_INDEX){if selector.starts_with('.') {classes.push(selector[1..].to_string())}else{ids.push(selector[1..].to_string())}}
    let mut set = FilterSet::new(false);
    set.add_filter_list(text.to_owned(), ParseOptions::default());
    set.add_filter_list(BUILT_IN_REDIRECTS.to_owned(), ParseOptions::default());
    let mut core = Engine::new_with_filter_set(set);
    core.use_resources(resources::all()); // redirect stand-ins only (no scriptlet resources are ever loaded)
    let global_exceptions = scan.global_exceptions;
    let mut index=core.hidden_class_id_selectors(&classes,&ids,&global_exceptions);index.retain(|s|indexed_selector(s)||generic_complex(s));index.sort();index.dedup();index.truncate(MAX_INDEX);let mut bytes=0;index.retain(|s|{bytes+=s.len();bytes<=MAX_INDEX_BYTES});
    // The upstream engine does not implement elemhide. Decline generic filtering for such
    // a snapshot rather than ignoring an exception or inventing URL-pattern semantics.
    if scan.elemhide_exception {index.clear();}
    let (compound,simple):(Vec<String>,Vec<String>)=index.into_iter().partition(|s|!indexed_selector(s)||s[1..].contains('.'));
    let packed=if compound.is_empty()&&simple.is_empty(){String::new()}else{pack(simple.iter().map(String::as_str),&compound)};
    let urlskip_text=urlskip_lines(&scan.urlskip);
    RaijinEngine{core,strict:strict_engine(&scan.strict),urlskip:urlskip_engine(&urlskip_text,None),transform:transform_engine(&scan.transform),transform_text:scan.transform,packed,global_exceptions,rp_exceptions:rp_exception_engine(&scan.rp_exceptions),urlskip_text,rp_exception_text:scan.rp_exceptions,common_hide:Default::default()}
}
// The `@@...$removeparam` exceptions (the upstream engine rejects them as filters): each line is turned into a plain blocking rule with the same pattern and the other options, so that a match
// of this small engine means "an exception applies to this page" (see `raijin_adblock_rewrite`).
fn rp_exception_engine(text:&str)->Option<Engine>{
    if text.is_empty(){return None;}
    let mut set=FilterSet::new(false);set.add_filter_list(text.to_owned(),ParseOptions::default());
    Some(Engine::new_with_filter_set(set))
}
// Everything the engine derives from the rule text besides the core filter set, found in ONE pass over the lines (this used to be five separate passes): the class/id selectors that
// have generic-hide rules, the global `#@#` exceptions, whether an `elemhide` exception exists, and the rule lines that feed the strict (navigation) and `$urlskip` engines.
struct Scan<'a> { tokens: Vec<&'a str>, global_exceptions: std::collections::HashSet<String>, elemhide_exception: bool, strict: String, urlskip: String, rp_exceptions: String, transform: String }
fn scan(text: &str) -> Scan<'_> {
    let mut o = Scan { tokens: Vec::new(), global_exceptions: std::collections::HashSet::new(), elemhide_exception: false, strict: String::new(), urlskip: String::new(), rp_exceptions: String::new(), transform: String::new() };
    for line in text.lines() {
        let t = line.trim();
        if let Some(selector) = t.strip_prefix("##") {
            if indexed_selector(selector) { let end = selector[1..].find('.').map_or(selector.len(), |at| at + 1); o.tokens.push(&selector[..end]); }
            else if generic_complex(selector) { if let Some(key) = generic_key(selector) { o.tokens.push(key); } }
            continue;
        }
        if let Some(selector) = t.strip_prefix("#@#") { if indexed_selector(selector) || generic_complex(selector) { o.global_exceptions.insert(selector.to_string()); } continue; }
        if t.starts_with("@@") && t.rsplit_once('$').is_some_and(|(_, opts)| opts.split(',').any(|v| v == "elemhide")) { o.elemhide_exception = true; }
        if line.contains("urlskip=") { o.urlskip.push_str(line); o.urlskip.push('\n'); }
        if line.contains("uritransform=") { o.transform.push_str(line); o.transform.push('\n'); }
        if t.starts_with("@@") && t.contains("removeparam") { if let Some(rule) = removeparam_exception_rule(t) { o.rp_exceptions.push_str(&rule); o.rp_exceptions.push('\n'); } }
        if strict_filter(line) { o.strict.push_str(line); o.strict.push('\n'); }
    }
    o
}
// `@@PATTERN$removeparam[=x],OTHER` -> `PATTERN$OTHER,document`; None for anything else.
fn removeparam_exception_rule(line:&str)->Option<String>{
    let body=line.strip_prefix("@@")?;let (pattern,options)=body.rsplit_once('$')?;
    let mut rest:Vec<&str>=Vec::new();let mut found=false;
    for o in options.split(','){if o=="removeparam"||o.starts_with("removeparam="){found=true;}else if !o.is_empty(){rest.push(o);}}
    if !found{return None;}
    // a rule without a type never matches a top-level document, which is what is asked here
    if !rest.iter().any(|o|matches!(*o,"document"|"doc"|"all")){rest.push("document");}
    Some(format!("{pattern}${}",rest.join(",")))
}
// The cache blob of an engine: a bundle of the core engine's serialized form and the parts derived from the text (so a cached start does none of that work): magic, then the length-prefixed
// sections: core, generic index, global exceptions one per line, the serialized strict engine, the valid urlskip rule lines, removeparam exception rules,
// uritransform rule lines, the serialized urlskip pattern engine. The two small engines are stored ready to use: building them from text again took 13 of
// the 17 ms of a cached start (2026-12-21).
const BUNDLE_MAGIC: &[u8; 4] = b"AEB4";
const SECTIONS: usize = 8;
fn bundle(e: &RaijinEngine) -> Vec<u8> {
    let core = e.core.serialize(); let mut ge: Vec<&str> = e.global_exceptions.iter().map(String::as_str).collect(); ge.sort_unstable(); let ge = ge.join("\n");
    let strict = e.strict.as_ref().map_or(Vec::new(), |x| x.serialize()); let urlskip = e.urlskip.as_ref().map_or(Vec::new(), |x| x.engine.serialize());
    let mut out = Vec::with_capacity(core.len() + e.packed.len() + ge.len() + strict.len() + urlskip.len() + e.urlskip_text.len() + e.rp_exception_text.len() + e.transform_text.len() + 4 + 4 * SECTIONS);
    out.extend_from_slice(BUNDLE_MAGIC);
    for part in [&core[..], e.packed.as_bytes(), ge.as_bytes(), &strict, e.urlskip_text.as_bytes(), e.rp_exception_text.as_bytes(), e.transform_text.as_bytes(), &urlskip] { out.extend_from_slice(&(part.len() as u32).to_le_bytes()); out.extend_from_slice(part); }
    out
}
// The byte ranges of a bundle's sections; None unless the bundle is exactly well formed.
fn bundle_parts(b: &[u8]) -> Option<[std::ops::Range<usize>; SECTIONS]> {
    if b.len() < 4 + 4 * SECTIONS || &b[..4] != BUNDLE_MAGIC { return None; }
    let mut parts: [std::ops::Range<usize>; SECTIONS] = Default::default(); let mut at = 4usize;
    for part in parts.iter_mut() { let n = u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize; at += 4; let end = at.checked_add(n)?; b.get(at..end)?; *part = at..end; at = end; }
    if at != b.len() { return None; }
    Some(parts)
}
// Everything but the core engine: the derived sections, copied out as owned text before the core is loaded.
fn engine_with_core(b: &[u8], parts: &[std::ops::Range<usize>; SECTIONS], core: Engine) -> Option<RaijinEngine> {
    let owned = |i: usize| String::from_utf8(b[parts[i].clone()].to_vec()).ok();
    let packed = owned(1)?;
    let global_exceptions = std::str::from_utf8(&b[parts[2].clone()]).ok()?.lines().map(str::to_string).collect();
    let (urlskip_text, rp_exception_text, transform_text) = (owned(4)?, owned(5)?, owned(6)?);
    let strict = small_engine(&b[parts[3].clone()]); if strict.is_none() && !parts[3].is_empty() { return None; } // unreadable: compile the rules instead
    Some(RaijinEngine { core, strict, urlskip: urlskip_engine(&urlskip_text, Some(&b[parts[7].clone()])), transform: transform_engine(&transform_text), transform_text, packed, global_exceptions, rp_exceptions: rp_exception_engine(&rp_exception_text), urlskip_text, rp_exception_text, common_hide: Default::default() })
}
fn engine_from_bundle(b: &[u8]) -> Option<RaijinEngine> {
    let parts = bundle_parts(b)?;
    let mut core = Engine::default(); core.deserialize(&b[parts[0].clone()]).ok()?;
    core.use_resources(resources::all());
    engine_with_core(b, &parts, core)
}
// adblock-rust in-place load (since 0.13.11): the engine keeps the cache buffer and reads its rules there instead of copying them (measured on the
// real rules: load peak 20.3 -> 10.3 MB, load ~3.1 -> ~1.8 ms, steady memory unchanged). The derived sections are copied out first, then the
// buffer is cut down to the core section so nothing else stays resident. The buffer is a heap allocation this function owns outright: nothing
// else can reach it, so the bytes cannot change while the engine uses them (the method's safety condition). A cache written by another
// engine build is refused before this point (the shell's key binds the exact DLL), and the engine still checks the section's own checksum.
struct CoreBytes(Vec<u8>, std::ops::Range<usize>);
impl AsRef<[u8]> for CoreBytes { fn as_ref(&self) -> &[u8] { &self.0[self.1.clone()] } }
fn engine_from_owned_bundle(mut b: Vec<u8>) -> Option<RaijinEngine> {
    let parts = bundle_parts(&b)?;
    let mut rest = engine_with_core(&b, &parts, Engine::default())?;
    let core = parts[0].clone(); b.truncate(core.end); b.shrink_to_fit();
    let mut engine = Engine::default();
    unsafe { engine.deserialize_from_owner(CoreBytes(b, core)) }.ok()?;
    engine.use_resources(resources::all());
    rest.core = engine;
    Some(rest)
}
unsafe fn text<'a>(p: *const u8, len: usize, max: usize) -> Option<&'a str> {
    if p.is_null() || len == 0 || len > max { return None; }
    str::from_utf8(unsafe { slice::from_raw_parts(p, len) }).ok()
}
#[unsafe(no_mangle)] pub extern "C" fn raijin_adblock_abi() -> u32 { 1 }
// For the shell: where the site (registrable domain, eTLD+1) of `host` starts, as a byte offset; 0 = the whole host is its own site (a public
// suffix such as github.io or co.uk, or a name the resolver does not accept). It is the engine's own resolver (adblock's Public Suffix List
// lookup, ICANN and private sections), the one `$third-party` uses, so Shield rules and CNAME checks agree with the filters. Pure, no allocation.
pub fn site_start(host: &str) -> usize {
    let (start, end) = adblock::url_parser::get_host_domain(host);
    if end == host.len() && start <= end && host.is_char_boundary(start) { start } else { 0 }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_site(p: *const u8, len: usize) -> usize {
    let Some(host) = (unsafe { text(p, len, 253) }) else { return 0 };
    catch_unwind(|| site_start(host)).unwrap_or(0)
}
#[unsafe(no_mangle)] pub extern "C" fn raijin_adblock_relational_cap() -> u32 { MAX_RELATIONAL_SELECTORS as u32 }
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_create(p: *const u8, len: usize) -> *mut RaijinEngine {
    catch_unwind(|| {
        let Some(s) = (unsafe { text(p, len, MAX_RULES) }) else { return std::ptr::null_mut(); };
        Box::into_raw(Box::new(engine(s)))
    }).unwrap_or(std::ptr::null_mut())
}
// Optional exports for the engine cache (an older engine DLL simply lacks them): the same engine from the rules text plus a blob of the core (see `engine_from`), the blob of an engine, and its release.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_create_cached(p: *const u8, len: usize, blob: *const u8, blob_len: usize) -> *mut RaijinEngine {
    catch_unwind(|| {
        let Some(s) = (unsafe { text(p, len, MAX_RULES) }) else { return std::ptr::null_mut(); };
        let b = if blob.is_null() || blob_len == 0 || blob_len > MAX_BLOB { None } else { Some(unsafe { std::slice::from_raw_parts(blob, blob_len) }) };
        Box::into_raw(Box::new(engine_from(s, b)))
    }).unwrap_or(std::ptr::null_mut())
}
// The in-place cache load: `raijin_adblock_blob_alloc` gives the shell a zeroed buffer owned by this library to read the cache into, and
// `raijin_adblock_create_owned` takes that buffer back in every case (kept by the engine, or freed). A failed load compiles the rules as before.
#[unsafe(no_mangle)]
pub extern "C" fn raijin_adblock_blob_alloc(len: usize) -> *mut u8 {
    if len == 0 || len > MAX_BLOB { return std::ptr::null_mut(); }
    catch_unwind(|| Box::into_raw(vec![0u8; len].into_boxed_slice()) as *mut u8).unwrap_or(std::ptr::null_mut())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_create_owned(p: *const u8, len: usize, blob: *mut u8, blob_len: usize) -> *mut RaijinEngine {
    let owned = if blob.is_null() || blob_len == 0 || blob_len > MAX_BLOB { None } else { Some(Vec::from(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(blob, blob_len)) })) };
    catch_unwind(AssertUnwindSafe(|| {
        let Some(s) = (unsafe { text(p, len, MAX_RULES) }) else { return std::ptr::null_mut(); };
        let e = owned.and_then(engine_from_owned_bundle).unwrap_or_else(|| engine_from(s, None));
        Box::into_raw(Box::new(e))
    })).unwrap_or(std::ptr::null_mut())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_blob(e: *const RaijinEngine, len: *mut usize) -> *mut u8 {
    if e.is_null() || len.is_null() { return std::ptr::null_mut(); }
    catch_unwind(AssertUnwindSafe(|| { let b = bundle(unsafe { &*e }).into_boxed_slice(); unsafe { *len = b.len(); } Box::into_raw(b) as *mut u8 })).unwrap_or(std::ptr::null_mut())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_blob_free(p: *mut u8, len: usize) {
    if !p.is_null() { let _ = catch_unwind(AssertUnwindSafe(|| unsafe { drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(p, len))); })); }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_free(p: *mut RaijinEngine) {
    if !p.is_null() { let _ = catch_unwind(AssertUnwindSafe(|| unsafe { drop(Box::from_raw(p)); })); }
}
// 0 allow, 1 block, -1 invalid/error. No filter/debug URLs returned or retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_check(e: *const RaijinEngine,
    url: *const u8, url_len: usize, source: *const u8, source_len: usize,
    kind: *const u8, kind_len: usize, method: *const u8, method_len: usize) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(e), Some(u), Some(s), Some(k), Some(m)) = (unsafe { e.as_ref() },
            unsafe { text(url,url_len,MAX_URL) }, unsafe { text(source,source_len,MAX_URL) },
            unsafe { text(kind,kind_len,32) }, unsafe { text(method,method_len,16) }) else { return -1; };
        if !(u.starts_with("http://") || u.starts_with("https://")) { return -1; }
        match Request::new(u,s,k,m) { Ok(r) => i32::from(e.check_network_request(&r).should_block()), Err(_) => -1 }
    })).unwrap_or(-1)
}
// Destination of a top-level link that a `$urlskip` rule shortens (an http(s) URL, normalised), else null. `blocked`: the filters would block this request;
// such a link is skipped only by rules with a `-blocked` step. Free with raijin_adblock_string_free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_urlskip(e: *const RaijinEngine, url: *const u8, url_len: usize, blocked: i32) -> *mut c_char {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(e), Some(u)) = (unsafe { e.as_ref() }, unsafe { text(url,url_len,MAX_URL) }) else { return std::ptr::null_mut(); };
        if !(u.starts_with("http://") || u.starts_with("https://")) { return std::ptr::null_mut(); }
        let Some(skip)=e.urlskip.as_ref() else { return std::ptr::null_mut(); };
        let Ok(r) = Request::new(u,u,"document","GET") else { return std::ptr::null_mut(); };
        let result=skip.engine.check_network_request(&r);
        let Some(line)=result.filter.and_then(|f|f.raw_line) else { return std::ptr::null_mut(); };
        let Some(steps)=skip.rules.get(&line) else { return std::ptr::null_mut(); };
        match urlskip::apply(u,blocked!=0,steps) { Some(dest) => CString::new(dest).map_or(std::ptr::null_mut(), CString::into_raw), None => std::ptr::null_mut() }
    })).unwrap_or(std::ptr::null_mut())
}
// Redirect stand-in for a request the rules block: `data:<mime>;base64,<body>` when a `$redirect=<resource>` rule applies (and no exception does), else null.
// Free with raijin_adblock_string_free.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_redirect(e: *const RaijinEngine,
    url: *const u8, url_len: usize, source: *const u8, source_len: usize,
    kind: *const u8, kind_len: usize, method: *const u8, method_len: usize) -> *mut c_char {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(e), Some(u), Some(s), Some(k), Some(m)) = (unsafe { e.as_ref() },
            unsafe { text(url,url_len,MAX_URL) }, unsafe { text(source,source_len,MAX_URL) },
            unsafe { text(kind,kind_len,32) }, unsafe { text(method,method_len,16) }) else { return std::ptr::null_mut(); };
        if !(u.starts_with("http://") || u.starts_with("https://")) { return std::ptr::null_mut(); }
        let Ok(r) = Request::new(u,s,k,m) else { return std::ptr::null_mut(); };
        let result = e.check_network_request(&r);
        match (result.should_block(), result.redirect) { (true, Some(data)) => CString::new(data).map_or(std::ptr::null_mut(), CString::into_raw), _ => std::ptr::null_mut() }
    })).unwrap_or(std::ptr::null_mut())
}
// The URL a top-level navigation is rewritten to by `$removeparam` rules (the query parameters those rules name are removed), or null when no rule applies. The page that links is not known
// at this point, so the request is its own first party (rules limited by `domain=` to other sites do not apply).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_rewrite(e: *const RaijinEngine, url: *const u8, url_len: usize) -> *mut c_char {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(e), Some(u)) = (unsafe { e.as_ref() }, unsafe { text(url, url_len, MAX_URL) }) else { return std::ptr::null_mut(); };
        if !(u.starts_with("http://") || u.starts_with("https://")) { return std::ptr::null_mut(); }
        let Ok(r) = Request::new(u, u, "document", "GET") else { return std::ptr::null_mut(); };
        let Some(new) = (if u.contains('?') { e.check_network_request(&r).rewritten_url } else { None }) else {
            return transformed(e, u, u, "document").and_then(|t| CString::new(t).ok()).map_or(std::ptr::null_mut(), CString::into_raw);
        };
        if new == u || !new.starts_with(if u.starts_with("https://") { "https://" } else { "http://" }) { return std::ptr::null_mut(); }
        // an `@@...$removeparam` exception that matches the page leaves it alone (conservative: any exception cancels the whole rewrite)
        if e.rp_exceptions.as_ref().is_some_and(|x| x.check_network_request(&r).should_block()) { return std::ptr::null_mut(); }
        CString::new(new).map_or(std::ptr::null_mut(), CString::into_raw)
    })).unwrap_or(std::ptr::null_mut())
}
// The same for one subresource request (an image or a subframe: the shell redirects it to the cleaned address): the URL without the parameters `$removeparam` rules name for this request, or null.
// An `@@...$removeparam` exception that matches the request or the page that makes it leaves the request alone (conservative, as for navigations).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_rewrite_request(e: *const RaijinEngine,
    url: *const u8, url_len: usize, source: *const u8, source_len: usize,
    kind: *const u8, kind_len: usize, method: *const u8, method_len: usize) -> *mut c_char {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(e), Some(u), Some(s), Some(k), Some(m)) = (unsafe { e.as_ref() }, unsafe { text(url, url_len, MAX_URL) }, unsafe { text(source, source_len, MAX_URL) },
            unsafe { text(kind, kind_len, 32) }, unsafe { text(method, method_len, 16) }) else { return std::ptr::null_mut(); };
        if !m.eq_ignore_ascii_case("GET") || !(u.starts_with("http://") || u.starts_with("https://")) || !matches!(k, "image" | "subdocument" | "xmlhttprequest" | "script" | "media" | "stylesheet" | "font" | "other") { return std::ptr::null_mut(); }
        let Ok(r) = Request::new(u, s, k, "GET") else { return std::ptr::null_mut(); };
        let Some(new) = (if u.contains('?') { e.check_network_request(&r).rewritten_url } else { None }) else {
            return transformed(e, u, s, k).and_then(|t| CString::new(t).ok()).map_or(std::ptr::null_mut(), CString::into_raw);
        };
        if new == u || !new.starts_with(if u.starts_with("https://") { "https://" } else { "http://" }) { return std::ptr::null_mut(); }
        if let Some(x) = e.rp_exceptions.as_ref() {
            for doc in [u, s] { if let Ok(d) = Request::new(doc, doc, "document", "GET") { if x.check_network_request(&d).should_block() { return std::ptr::null_mut(); } } }
        }
        CString::new(new).map_or(std::ptr::null_mut(), CString::into_raw)
    })).unwrap_or(std::ptr::null_mut())
}
// One engine pass for a subresource request, instead of two (a blocking check and a `$removeparam` rewrite check built and matched the same request twice): bit 0 of the result is "the request would be
// blocked", bit 1 is "a `$removeparam` rewrite applies" (the cleaned URL is then returned through `rewritten`, freed with raijin_adblock_string_free). -1 on error. The rewrite rules are the same as
// raijin_adblock_rewrite_request: GET only, the subresource types, a query string, the same scheme, and no `@@...$removeparam` exception for the request or its page.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_decide(e: *const RaijinEngine,
    url: *const u8, url_len: usize, source: *const u8, source_len: usize,
    kind: *const u8, kind_len: usize, method: *const u8, method_len: usize, rewritten: *mut *mut c_char) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if !rewritten.is_null() { unsafe { *rewritten = std::ptr::null_mut(); } }
        let (Some(e), Some(u), Some(s), Some(k), Some(m)) = (unsafe { e.as_ref() }, unsafe { text(url, url_len, MAX_URL) }, unsafe { text(source, source_len, MAX_URL) },
            unsafe { text(kind, kind_len, 32) }, unsafe { text(method, method_len, 16) }) else { return -1; };
        if !(u.starts_with("http://") || u.starts_with("https://")) { return -1; }
        let Ok(r) = Request::new(u, s, k, m) else { return -1; };
        let result = e.check_network_request(&r);
        let mut bits = i32::from(result.should_block());
        if !rewritten.is_null() && m.eq_ignore_ascii_case("GET") && matches!(k, "image" | "subdocument" | "xmlhttprequest" | "script" | "media" | "stylesheet" | "font" | "other") {
            // `$uritransform` only where no `$removeparam` rewrite applies (one redirect per request; the next request through the filter gets the other).
            let transform = if u.contains('?') && result.rewritten_url.is_some() { None } else { transformed(e, u, s, k) };
            if let Some(new) = transform { if let Ok(c) = CString::new(new) { unsafe { *rewritten = c.into_raw(); } bits |= 2; } }
            else if let Some(new) = result.rewritten_url.filter(|_| u.contains('?')) {
                let exempt = e.rp_exceptions.as_ref().is_some_and(|x| [u, s].iter().any(|doc| Request::new(doc, doc, "document", "GET").is_ok_and(|d| x.check_network_request(&d).should_block())));
                if new != u && new.starts_with(if u.starts_with("https://") { "https://" } else { "http://" }) && !exempt {
                    if let Ok(c) = CString::new(new) { unsafe { *rewritten = c.into_raw(); } bits |= 2; }
                }
            }
        }
        bits
    })).unwrap_or(-1)
}
// The policy `$csp` rules add to the document (a top-level page or a frame) at this address: the directives of the matching rules, joined by commas, minus those an `@@...$csp` exception names,
// or null. The request is the document itself (its own first party), so `domain=` limits the rule to the document's own host.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_csp(e: *const RaijinEngine, url: *const u8, url_len: usize) -> *mut c_char {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(e), Some(u)) = (unsafe { e.as_ref() }, unsafe { text(url, url_len, MAX_URL) }) else { return std::ptr::null_mut(); };
        if !(u.starts_with("http://") || u.starts_with("https://")) { return std::ptr::null_mut(); }
        let Ok(r) = Request::new(u, u, "document", "GET") else { return std::ptr::null_mut(); };
        e.core.get_csp_directives(&r).and_then(|p| CString::new(p).ok()).map_or(std::ptr::null_mut(), CString::into_raw)
    })).unwrap_or(std::ptr::null_mut())
}
// Top-level navigation check against the strict set only (uBOL strictblock equivalent): 0 allow, 1 block, -1 invalid/error or no strict set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_strict(e: *const RaijinEngine, url: *const u8, url_len: usize) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(e), Some(u)) = (unsafe { e.as_ref() }, unsafe { text(url,url_len,MAX_URL) }) else { return -1; };
        if !(u.starts_with("http://") || u.starts_with("https://")) { return -1; }
        let Some(strict)=e.strict.as_ref() else { return 0; };
        match Request::new(u,u,"document","GET") { Ok(r) => i32::from(strict.check_network_request(&r).should_block()), Err(_) => -1 }
    })).unwrap_or(-1)
}
// Selector data only: never expose injected_script/procedural_actions as executable code.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_cosmetic(e: *const RaijinEngine, url: *const u8, len: usize) -> *mut c_char {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(e),Some(u)) = (unsafe {e.as_ref()}, unsafe {text(url,len,MAX_URL)}) else { return std::ptr::null_mut(); };
        CString::new(hide_list(e,u)).unwrap().into_raw()
    })).unwrap_or(std::ptr::null_mut())
}
// All index entries are data, not CSS rules injected into a document. One URL-scoped native lookup.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_generic_index(e:*const RaijinEngine,url:*const u8,len:usize)->*mut c_char{
 catch_unwind(AssertUnwindSafe(||{
  let (Some(e),Some(u))=(unsafe{e.as_ref()},unsafe{text(url,len,MAX_URL)}) else{return std::ptr::null_mut();};
  if !(u.starts_with("http://")||u.starts_with("https://"))||u.chars().any(|c|c.is_control()||c=='\\')||Request::new(u,u,"document","GET").is_err(){return std::ptr::null_mut();}
  let r=e.url_specific_resources(u);
  // The cached object is returned as is; only a page with generic-hide exceptions pays for filtering and repacking. "[]" tells the shell there is nothing to inject.
  let out=if r.generichide||e.packed.is_empty(){"[]".to_string()}else if r.exceptions.is_empty(){e.packed.clone()}else{
   match packed_without(&e.packed,&r.exceptions){Some(out)=>out,None=>return std::ptr::null_mut()}
  };
  match CString::new(out){Ok(c)=>c.into_raw(),Err(_)=>std::ptr::null_mut()}
 })).unwrap_or(std::ptr::null_mut())
}
// Procedural cosmetic rules (`#?#`) for one URL, as validated data for the page script: first operator a safe CSS selector, then only
// has-text / min-text-length / upward; no action (plain hide). Anything else (xpath, matches-css, style/remove actions) is dropped.
// Declarations a `:style()` rule may set: layout and visibility properties with plain keyword/number/colour values (no functions, urls or custom properties). Normalised to `prop:value;...`; the page script applies each as !important.
fn safe_style(css:&str)->Option<String>{
    const PROPS:&[&str]=&["display","visibility","height","min-height","max-height","width","min-width","max-width","margin","margin-top","margin-right","margin-bottom","margin-left","padding","padding-top","padding-right","padding-bottom","padding-left","position","top","left","right","bottom","opacity","overflow","overflow-x","overflow-y","z-index","pointer-events","float","clear","background","background-color","color","border","border-top","border-bottom","line-height"];
    let mut out=Vec::new();
    for d in css.split(';'){
        let d=d.trim();if d.is_empty(){continue;}
        let (prop,value)=d.split_once(':')?;let prop=prop.trim().to_ascii_lowercase();
        let value=value.trim();let value=value.strip_suffix("!important").unwrap_or(value).trim();
        if !PROPS.contains(&prop.as_str())||value.is_empty()||value.len()>64||!value.bytes().all(|b|b.is_ascii_alphanumeric()||b" .,%#-+/".contains(&b))||value.to_ascii_lowercase().contains("url"){return None;}
        out.push(format!("{prop}:{value}"));
    }
    if out.is_empty()||out.len()>8{return None;}
    Some(out.join(";"))
}
fn procedural_rules(e:&RaijinEngine,u:&str)->Vec<String>{
    let mut out:Vec<String>=e.url_specific_resources(u).procedural_actions.into_iter().filter_map(|raw|{
        let v:serde_json::Value=serde_json::from_str(&raw).ok()?;
        // A `:style(...)` action is kept when its declarations pass `safe_style`; any other action (remove, remove-attr, ...) is dropped.
        let style=match v.get("action").filter(|a|!a.is_null()){None=>None,Some(a)=>{if a.get("type")?.as_str()?!="style"{return None;}Some(safe_style(a.get("arg")?.as_str()?)?)}};
        let ops=v.get("selector")?.as_array()?;
        if ops.is_empty()||ops.len()>4{return None;}
        let mut keep=Vec::new();
        for (i,op) in ops.iter().enumerate(){
            let kind=op.get("type")?.as_str()?;let arg=op.get("arg")?.as_str()?;
            let ok=match kind{
                "css-selector"=>i==0&&safe_cosmetic(arg),
                "has-text"=>i>0&&!arg.is_empty()&&arg.len()<=128&&arg.bytes().all(|b|(32..=126).contains(&b)),
                "min-text-length"=>i>0&&!arg.is_empty()&&arg.len()<=5&&arg.bytes().all(|b|b.is_ascii_digit()),
                "upward"=>i>0&&((arg.len()==1&&(b'1'..=b'8').contains(&arg.as_bytes()[0]))||safe_cosmetic(arg)),
                _=>false,
            };
            if !ok{return None;}
            keep.push(serde_json::json!([kind,arg]));
        }
        if let Some(s)=style{keep.push(serde_json::json!(["style",s]));}
        Some(serde_json::Value::Array(keep).to_string())
    }).collect();
    out.sort();out.dedup();out.truncate(128);out
}
// Data only, like the other queries: a JSON array of [[kind,arg],...] rules; the page script applies them without host messaging.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_procedural(e:*const RaijinEngine,url:*const u8,len:usize)->*mut c_char{
 catch_unwind(AssertUnwindSafe(||{
  let (Some(e),Some(u))=(unsafe{e.as_ref()},unsafe{text(url,len,MAX_URL)}) else{return std::ptr::null_mut();};
  if !(u.starts_with("http://")||u.starts_with("https://"))||u.chars().any(|c|c.is_control()||c=='\\')||Request::new(u,u,"document","GET").is_err(){return std::ptr::null_mut();}
  CString::new(format!("[{}]",procedural_rules(e,u).join(","))).unwrap().into_raw()
 })).unwrap_or(std::ptr::null_mut())
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn raijin_adblock_string_free(p: *mut c_char) { if !p.is_null() { unsafe { drop(CString::from_raw(p)); } } }
#[cfg(test)] mod site_tests {
    use super::*;
    // The registrable domain or None (a public suffix, an invalid name), straight from the PSL: the official cases' null.
    fn registrable(host: &str) -> Option<&str> {
        use addr::parser::DomainName;
        let root = addr::psl::List.parse_domain_name(host).ok()?.root()?; host.get(host.len().checked_sub(root.len())?..)
    }
    // The official PSL test cases (tests-data/test_psl.txt, public domain): checkPublicSuffix(input, registrable or null). The shipped
    // export must give that registrable domain, or the whole host where the answer is null.
    #[test] fn the_official_public_suffix_list_test_cases_pass() {
        let (mut run, mut failed) = (0, Vec::new());
        for line in include_str!("../tests-data/test_psl.txt").lines().map(str::trim).filter(|l| l.starts_with("checkPublicSuffix(")) {
            let args: Vec<Option<String>> = line["checkPublicSuffix(".len()..line.len() - 2].split(", ").map(|a| a.strip_prefix('\'').and_then(|a| a.strip_suffix('\'')).map(str::to_string)).collect();
            let (Some(input), expected) = (&args[0], &args[1]) else { continue }; // null input
            if !input.is_ascii() { continue; } // hosts reach the shell as ASCII (punycode); the punycode forms of these cases are in the file too
            let lower = input.to_ascii_lowercase(); run += 1;
            let got = registrable(&lower).map(str::to_string);
            if got != *expected { failed.push(format!("{input}: got {got:?}, want {expected:?}")); }
            let site = &lower[site_start(&lower)..];
            if site != expected.as_deref().unwrap_or(&lower) { failed.push(format!("{input}: export site {site}, want {expected:?}")); }
        }
        assert!(run >= 60, "cases run: {run}"); assert!(failed.is_empty(), "{failed:#?}");
    }
    #[test] fn shared_hosting_tenants_are_separate_sites_and_the_export_gives_the_offset() {
        for (host, site) in [("bob.github.io", Some("bob.github.io")), ("assets.alice.github.io", Some("alice.github.io")), ("github.io", None), ("a.b.example.com", Some("example.com")),
            ("x.shop.co.uk", Some("shop.co.uk")), ("co.uk", None), ("www.ck", Some("www.ck")), ("a.b.ck", Some("a.b.ck")), ("city.kawasaki.jp", Some("city.kawasaki.jp")), ("a.foo.kawasaki.jp", Some("a.foo.kawasaki.jp")),
            ("cdn.myblog.blogspot.com", Some("myblog.blogspot.com")), ("intranet.unknowntld", Some("intranet.unknowntld")), ("localhost", None)] {
            assert_eq!(registrable(host), site, "{host}");
            let off = unsafe { raijin_adblock_site(host.as_ptr(), host.len()) }; assert_eq!(&host[off..], site.unwrap_or(host), "{host}");
        }
        assert_eq!(unsafe { raijin_adblock_site(std::ptr::null(), 4) }, 0); assert_eq!(unsafe { raijin_adblock_site(b"a.b".as_ptr(), 0) }, 0);
        let long = "a.".repeat(130) + "com"; assert_eq!(unsafe { raijin_adblock_site(long.as_ptr(), long.len()) }, 0, "over 253 bytes");
    }
}
#[cfg(test)] mod tests {
    use super::*;
    fn blocks(e:&Engine,u:&str,s:&str,k:&str)->bool { e.check_network_request(&Request::new(u,s,k,"GET").unwrap()).should_block() }
    #[test] fn semantics() {
        let e=engine("||ads.example^\n@@||ads.example/allowed$script\n||example.net/track$third-party,xmlhttprequest\n||ads.example/important$important\n@@||ads.example/important\nexample.com##.sponsor");
        assert!(blocks(&e,"https://sub.ads.example:8443/a","https://example.com/","script"));
        assert!(!blocks(&e,"https://ads.example/allowed","https://example.com/","script"));
        assert!(blocks(&e,"https://ads.example/important","https://example.com/","script"));
        assert!(!blocks(&e,"https://example.com/?url=ads.example","https://example.com/","image"));
        assert!(blocks(&e,"https://example.net/track","https://example.org/","xmlhttprequest"));
        assert!(!blocks(&e,"https://example.net/track","https://www.example.net/","xmlhttprequest"));
        assert!(!blocks(&e,"https://example.net/track","https://example.org/","image"));
        assert!(e.url_cosmetic_resources("https://example.com/").hide_selectors.contains(".sponsor"));
    }
    // $to= restricts by the request host and its parent domains; $to=~ exempts. uBlock Origin uses this for rotating ad domains.
    #[test] fn destination_domains() {
        let e=engine("/^https:\\/\\/[0-9a-z]{7,25}\\.com\\/[0-9a-z]{6,16}\\.js$/$script,3p,match-case,to=com|~legitsite.com|~cdn.other.com\n||track.test^$to=sub.track.test\n||kept.test^$to=~kept.test\n||plain.test^\n||plain.test^$to=other.test");
        assert!(blocks(&e,"https://circascope.com/abcdefgh.js","https://weather.com/","script"));
        assert!(!blocks(&e,"https://legitsite.com/abcdefgh.js","https://weather.com/","script"));
        assert!(!blocks(&e,"https://img.cdn.other.com/abcdefgh.js","https://weather.com/","script"));
        assert!(!blocks(&e,"https://circascope.net/abcdefgh.js","https://weather.com/","script"));
        assert!(!blocks(&e,"https://circascope.com/abcdefgh.js","https://www.circascope.com/","script"));
        assert!(blocks(&e,"https://a.sub.track.test/x","https://site.test/","image"));
        assert!(!blocks(&e,"https://track.test/x","https://site.test/","image"));
        assert!(!blocks(&e,"https://kept.test/x","https://site.test/","image"));
        // A $to variant never weakens or replaces the plain rule with the same pattern.
        assert!(blocks(&e,"https://plain.test/x","https://site.test/","image"));
    }
    #[test] fn shared_engine_is_send_sync() { fn check<T:Send+Sync>() {} check::<Engine>();check::<RaijinEngine>(); }
    #[test] fn invalid_abi_inputs() { unsafe {
        assert!(raijin_adblock_create(std::ptr::null(),1).is_null());
        assert!(raijin_adblock_create(b"a".as_ptr(),MAX_RULES+1).is_null());
        raijin_adblock_free(std::ptr::null_mut());raijin_adblock_string_free(std::ptr::null_mut());
    }}
}

#[cfg(test)] mod generic_tests {
 use super::*;
 unsafe fn query(e:&RaijinEngine,url:&str)->Vec<String>{let p=unsafe{raijin_adblock_generic_index(e,url.as_ptr(),url.len())};assert!(!p.is_null());let s=unsafe{std::ffi::CStr::from_ptr(p)}.to_str().unwrap();let v:serde_json::Value=serde_json::from_str(s).unwrap();unsafe{raijin_adblock_string_free(p)};let mut result:Vec<String>=Vec::new();if let Some(o)=v.as_object(){result.extend(o["s"].as_str().unwrap().split('\n').filter(|x|!x.is_empty()).map(str::to_string));result.extend(o["c"].as_array().unwrap().iter().map(|x|x.as_str().unwrap().to_string()));}result.sort();result}
 #[test]fn indexed_exceptions_and_generichide(){let e=engine("##.ad-banner-300x250\n##.allowed_ad\n#@#.allowed_ad\nexcept.test#@#.ad-banner-300x250\n@@||skip.test^$generichide");unsafe{assert_eq!(query(&e,"https://ordinary.test/"),vec![".ad-banner-300x250"]);assert!(query(&e,"https://sub.except.test/").is_empty());assert!(query(&e,"https://skip.test/").is_empty());}}
 #[test]fn large_generic_index_keeps_late_alphabet_classes(){let mut t=String::new();for i in 0..30000{t.push_str(&format!("###id-{i}
"));}t.push_str("##.sticky-ad-container
##.zz-last-ad
");let e=engine(&t);unsafe{let q=query(&e,"https://ordinary.test/");assert!(q.contains(&".sticky-ad-container".to_string()));assert!(q.contains(&".zz-last-ad".to_string()));assert!(q.len()>30000);}}
 // ~1,000 tag/attribute generic rules reach every page: the late-alphabet ones (EasyList's `ins.adsbygoogle[data-ad-client]`) and a site rule that starts with a tag must survive.
 #[test]fn cosmetic_list_keeps_late_alphabet_generic_and_site_rules(){
  let mut t=String::new();for i in 0..1000{t.push_str(&format!("##[data-owned-ad-{i:04}]\n"));}
  t.push_str("##ins.adsbygoogle[data-ad-client]\nsite.test##section.zz-site-banner\n");
  let e=engine(&t);let u="https://site.test/";
  let list:Vec<String>=unsafe{let p=raijin_adblock_cosmetic(&e,u.as_ptr(),u.len());let s=std::ffi::CStr::from_ptr(p).to_str().unwrap().to_string();raijin_adblock_string_free(p);serde_json::from_str(&s).unwrap()};
  assert!(list.contains(&"ins.adsbygoogle[data-ad-client]".to_string()));assert!(list.contains(&"section.zz-site-banner".to_string()));assert_eq!(list.len(),1002);
 }
 // Class/id-led complex generic rules reach the page's compound list keyed by their leading token; global exceptions remove them; generic :has() never does.
 #[test]fn complex_generic_rules_are_indexed(){
  let e=engine("###gdpr[data-cookies-policy-url]\n##.ad > div\n##.adbox[data-x=\"1\"]\n#@#.adbox[data-x=\"1\"]\n##.sponsor:has(.x)\n##.plain\nskip.test#@#.ad > div");
  unsafe{let q=query(&e,"https://ordinary.test/");assert!(q.contains(&"#gdpr[data-cookies-policy-url]".to_string()));assert!(q.contains(&".ad > div".to_string()));assert!(q.contains(&".plain".to_string()));
   assert!(!q.iter().any(|s|s.contains("adbox")),"global exception");assert!(!q.iter().any(|s|s.contains(":has(")),"generic :has stays out");
   assert!(!query(&e,"https://skip.test/").contains(&".ad > div".to_string()),"site exception");}
  for (s,k) in [("#gdpr[data-x]",Some("#gdpr")),(".ad > div",Some(".ad")),(".a.b",Some(".a")),("div.ad",None),("#1x",None)]{assert_eq!(generic_key(s),k,"{s}");}
 }
 #[test]fn cosmetic_list_stays_bounded(){
  let t=(0..6000).map(|i|format!("##[data-owned-ad-{i:05}]")).collect::<Vec<_>>().join("\n");let e=engine(&t);let u="https://site.test/";
  let list:Vec<String>=unsafe{let p=raijin_adblock_cosmetic(&e,u.as_ptr(),u.len());let s=std::ffi::CStr::from_ptr(p).to_str().unwrap().to_string();raijin_adblock_string_free(p);serde_json::from_str(&s).unwrap()};
  assert_eq!(list.len(),MAX_HIDE_SELECTORS);assert!(list.iter().map(|s|s.len()+1).sum::<usize>()<=MAX_HIDE_BYTES);
 }
 #[test]fn invalid_generic_url(){let e=engine("##.ad");let u="file:///private";unsafe{assert!(raijin_adblock_generic_index(&e,u.as_ptr(),u.len()).is_null());}}
 #[test]fn unsupported_cosmetic_exception_declines_generics(){let e=engine("##.ad\n@@||skip.test^$elemhide");unsafe{assert!(query(&e,"https://ordinary.test/").is_empty());}}
 #[test]fn compound_index_survives_upstream_hash_growth(){
  let rules=(0..256).map(|i|format!("##.owned_{i}.ad")).collect::<Vec<_>>().join("\n");
  let e=engine(&rules);let actual=unsafe{query(&e,"https://ordinary.test/")};
  assert_eq!(actual.len(),256);for i in 0..256{assert!(actual.contains(&format!(".owned_{i}.ad")));}
 }
 #[test]fn compound_generic_grammar_and_exceptions(){
  for valid in [".ad.addon","#leaderboard.ad",".ad.one.two.three"]{assert!(indexed_selector(valid));}
  for invalid in [".ad#other",".ad .other",".ad>div",".ad[data-x]",".ad:has(.x)",".ad..x",".a.b.c.d.e",".a{color:red}"]{assert!(!indexed_selector(invalid));}
  let e=engine("##.ad.addon\n###leaderboard.ad\n##.ad.allowed\n#@#.ad.allowed\nexcept.test#@#.ad.addon\n@@||skip.test^$generichide");
  unsafe{assert_eq!(query(&e,"https://ordinary.test/"),vec!["#leaderboard.ad",".ad.addon"]);assert_eq!(query(&e,"https://except.test/"),vec!["#leaderboard.ad"]);assert!(query(&e,"https://skip.test/").is_empty());}
 }
}

#[cfg(test)] mod relational_tests {
 use super::*;
 unsafe fn query(e:&RaijinEngine,url:&str)->Vec<String>{let p=unsafe{raijin_adblock_cosmetic(e,url.as_ptr(),url.len())};assert!(!p.is_null());let result=serde_json::from_str(unsafe{std::ffi::CStr::from_ptr(p)}.to_str().unwrap()).unwrap();unsafe{raijin_adblock_string_free(p)};result}
 unsafe fn procedural(e:&RaijinEngine,url:&str)->Vec<serde_json::Value>{let p=unsafe{raijin_adblock_procedural(e,url.as_ptr(),url.len())};assert!(!p.is_null());let result=serde_json::from_str(unsafe{std::ffi::CStr::from_ptr(p)}.to_str().unwrap()).unwrap();unsafe{raijin_adblock_string_free(p)};result}
 #[test]fn procedural_rules_are_bounded(){
  let e=engine("weather.test#?#.bg-gray-100:has-text(Advertisement)\nweather.test#?#.card:has-text(/ad/i):upward(2)\nweather.test#?#.x:xpath(//div)\nweather.test#?#.y:has-text(a):remove()\nweather.test#?#.z:matches-css(display: block)\nother.test#?#.o:has-text(b)\nweather.test#@#.bg-gray-100:has-text(Advertisement)\nweather.test#?#.keep:min-text-length(10)");
  unsafe{
   let r=procedural(&e,"https://weather.test/");
   let s:Vec<String>=r.iter().map(|v|v.to_string()).collect();
   assert!(s.iter().any(|x|x.contains(".card")&&x.contains("upward")),"{s:?}");
   assert!(s.iter().any(|x|x.contains(".keep")&&x.contains("min-text-length")),"{s:?}");
   // xpath, matches-css and remove-action rules are not the native runner's (the shell's per-host table compiles them for the bundled engine); the other host's rule does not leak
   assert!(!s.iter().any(|x|x.contains("xpath")||x.contains("matches-css")||x.contains(".y")||x.contains(".o")),"{s:?}");
   assert!(procedural(&e,"https://nowhere.test/").is_empty());
  }
 }
 #[test]fn style_actions_are_bounded(){
  let e=engine("s.test##.x:style(height: 1px !important)\ns.test##.y:has-text(Ad):style(display:none!important; margin-top: 0px)\ns.test##.z:style(background: url(http://evil/x))\ns.test##.w:style(--custom: 1)\ns.test##.v:style(position: fixed; behavior: x)\ns.test###id1:style(color: red)");
  unsafe{
   let s:Vec<String>=procedural(&e,"https://s.test/").iter().map(|v|v.to_string()).collect();
   assert!(s.iter().any(|x|x.contains(".x")&&x.contains("height:1px")),"{s:?}");
   assert!(s.iter().any(|x|x.contains("has-text")&&x.contains("display:none;margin-top:0px")),"{s:?}");
   assert!(s.iter().any(|x|x.contains("#id1")&&x.contains("color:red")),"{s:?}");
   assert!(!s.iter().any(|x|x.contains("url")||x.contains("custom")||x.contains("behavior")||x.contains(".z")||x.contains(".v")),"{s:?}");
  }
 }
 #[test]fn bounded_grammar(){
  for value in [".card:has(.ad)","#Card:has(> #sponsor)",".card:HAS( .ad )",".card:has([data-ad])",".card:has(> [data-kind=\"sponsored\"])",".card:has(.ad .inner)",".card:has(+ .ad)",".card:has([data-ad^=value])",".card:has(.ad),body",".a > .b:has(> img[src$=\".gif\"])"]{assert!(safe_cosmetic(value),"{value}");}
  for value in ["*:has(.ad)",".card:has(*)",".card:has(.ad:has(.x))",".card:has(.ad){color:red}",".card:has-text(ad)",".card:has(.ad;x)",".card:has(.ad)\\"]{assert!(!safe_cosmetic(value),"{value}");}
 }
 #[test]fn scoped_exceptions(){let e=engine("site.test##.card:has(.ad)\nexcept.site.test#@#.card:has(.ad)\nsite.test,~excluded.site.test##.direct:has(> #sponsor)");unsafe{
  assert_eq!(query(&e,"https://site.test/"),vec![".card:has(.ad)",".direct:has(> #sponsor)"]);
  assert_eq!(query(&e,"https://excluded.site.test/"),vec![".card:has(.ad)"]);
  assert!(!query(&e,"https://except.site.test/").iter().any(|s|s.starts_with(".card")));
  assert!(query(&e,"https://unrelated.test/").is_empty());
 }}
 #[test]fn attribute_markers_and_exceptions(){
  for s in ["[x='ad']","[x=ad]","[x*=\"ad\"]","[x=\"\"]","[x=\"ad\" i]","[x][y]","[*]","[x=\"a b\"]","[x=\"ad\"] .next"]{assert!(!attribute_marker(s),"{s}");}
  assert!(!attribute_marker(&format!("[{}]","a".repeat(129))));
  let selector=".card:has(> [data-kind=\"sponsored\"])";
  let e=engine(&format!("site.test##{selector}\nexcept.site.test#@#{selector}\nsite.test##.presence:has([data-ad])"));unsafe{
   let result=query(&e,"https://site.test/");assert!(result.contains(&selector.to_string()));assert!(result.contains(&".presence:has([data-ad])".to_string()));
   assert!(!query(&e,"https://except.site.test/").contains(&selector.to_string()));assert!(query(&e,"https://unrelated.test/").is_empty());
  }
 }
 #[test]fn relational_quota_preserves_ordinary_css(){let rules=(0..80).map(|i|format!("site.test##.card{i}:has(.ad)\n")).collect::<String>()+"site.test##.ordinary span\n";let e=engine(&rules);unsafe{let result=query(&e,"https://site.test/");assert_eq!(result.iter().filter(|s|relational_offset(s).is_some()).count(),MAX_RELATIONAL_SELECTORS);assert!(result.contains(&".ordinary span".to_string()));assert!(result.len()<=256);}}
}
#[cfg(test)] mod mem_probe {
 use super::*;
 use std::alloc::{GlobalAlloc,Layout,System};
 use std::sync::atomic::{AtomicUsize,Ordering::Relaxed};
 struct Count;static LIVE:AtomicUsize=AtomicUsize::new(0);static PEAK:AtomicUsize=AtomicUsize::new(0);
 unsafe impl GlobalAlloc for Count{
  unsafe fn alloc(&self,l:Layout)->*mut u8{let p=unsafe{System.alloc(l)};if !p.is_null(){let n=LIVE.fetch_add(l.size(),Relaxed)+l.size();PEAK.fetch_max(n,Relaxed);}p}
  unsafe fn dealloc(&self,p:*mut u8,l:Layout){unsafe{System.dealloc(p,l)};LIVE.fetch_sub(l.size(),Relaxed);}
  unsafe fn realloc(&self,p:*mut u8,l:Layout,n:usize)->*mut u8{let q=unsafe{System.realloc(p,l,n)};if !q.is_null(){if n>=l.size(){let v=LIVE.fetch_add(n-l.size(),Relaxed)+(n-l.size());PEAK.fetch_max(v,Relaxed);}else{LIVE.fetch_sub(l.size()-n,Relaxed);}}q}
 }
 #[global_allocator] static A:Count=Count;
 #[test]#[ignore]fn engine_heap(){
  let text=std::fs::read_to_string(std::env::var("RAIJIN_RULES").unwrap()).unwrap();
  let before=LIVE.load(Relaxed);PEAK.store(before,Relaxed);
  let e=engine(&text);
  let after=LIVE.load(Relaxed);
  eprintln!("MEM rules_text={:.1}MB  engine_live={:.1}MB  build_peak={:.1}MB  packed_generic={:.0}KB",text.len() as f64/1048576.0,(after-before) as f64/1048576.0,(PEAK.load(Relaxed)-before) as f64/1048576.0,e.packed.len() as f64/1024.0);
  drop(text);let after2=LIVE.load(Relaxed);eprintln!("MEM after dropping the caller's text copy: live={:.1}MB",(after2-before) as f64/1048576.0);
  drop(e);eprintln!("MEM after drop: {:.2}MB",(LIVE.load(Relaxed) as i64-before as i64) as f64/1048576.0);
 }
 // What browsing adds to a loaded engine: patterns compiled on first use and kept until idle for three minutes.
 #[test]#[ignore]fn browsing_heap(){
  let b=bundle(&engine(&std::fs::read_to_string(std::env::var("RAIJIN_RULES").unwrap()).unwrap()));
  let text=std::fs::read_to_string(std::env::var("RAIJIN_SAMPLE").unwrap()).unwrap();
  let e=engine_from_owned_bundle(b).unwrap();let start=LIVE.load(Relaxed);
  for (i,l) in text.lines().enumerate(){let f:Vec<&str>=l.split('\t').collect();if f.len()<3{continue;}
   if let Ok(r)=Request::new(f[0],f[1],f[2],"GET"){std::hint::black_box(e.core.check_network_request(&r).should_block());}
   if [200,1000,2000,5000,10000,50000,100000].contains(&(i+1)){eprintln!("BROWSE after {} requests: +{:.2} MB",i+1,(LIVE.load(Relaxed) as i64-start as i64) as f64/1048576.0);}
  }
 }
 // adblock-rust 0.13.11 trial (2026-12-21): today's cached start (the shell's file buffer is copied into the engine, then freed) against
 // `deserialize_from_owner`, which keeps the whole cache buffer and reads the engine part in place. Real rules, real bundle path.
 #[test]#[ignore]fn engine_heap_owner_vs_copy(){
  struct Part{b:Vec<u8>,s:usize,e:usize} impl AsRef<[u8]> for Part{fn as_ref(&self)->&[u8]{&self.b[self.s..self.e]}}
  let text=std::fs::read_to_string(std::env::var("RAIJIN_RULES").unwrap()).unwrap();
  let blob=bundle(&engine(&text));let core_len=u32::from_le_bytes(blob[4..8].try_into().unwrap()) as usize;
  eprintln!("MEM bundle={:.2}MB core={:.2}MB core_aligned8={}",blob.len() as f64/1048576.0,core_len as f64/1048576.0,(blob.as_ptr() as usize+8)%8==0);
  for round in 0..3{
   // A: today
   let b=blob.clone();let before=LIVE.load(Relaxed);PEAK.store(before,Relaxed);let t=std::time::Instant::now();
   let mut c=Engine::default();c.deserialize(&b[8..8+core_len]).unwrap();let ta=t.elapsed();drop(b);
   let (la,pa)=(LIVE.load(Relaxed)-before+blob.len(),PEAK.load(Relaxed)-before+blob.len());
   // B: owner, the cache buffer moved in (no copy)
   let b=blob.clone();let before=LIVE.load(Relaxed)-blob.len();PEAK.store(LIVE.load(Relaxed),Relaxed);let t=std::time::Instant::now();
   let mut o=Engine::default();unsafe{o.deserialize_from_owner(Part{b,s:8,e:8+core_len}).unwrap();}let tb=t.elapsed();
   let (lb,pb)=(LIVE.load(Relaxed)-before,PEAK.load(Relaxed)-before);
   // C: owner, trailing sections dropped first (truncate + shrink in place) so only the engine part stays
   let mut b=blob.clone();let before=LIVE.load(Relaxed)-blob.len();PEAK.store(LIVE.load(Relaxed),Relaxed);let t=std::time::Instant::now();
   b.truncate(8+core_len);b.shrink_to_fit();let mut s=Engine::default();unsafe{s.deserialize_from_owner(Part{b,s:8,e:8+core_len}).unwrap();}let tc=t.elapsed();
   eprintln!("MEM round {round}: owner+trim live={:.2}MB peak={:.2}MB {:?}",(LIVE.load(Relaxed)-before) as f64/1048576.0,(PEAK.load(Relaxed)-before) as f64/1048576.0,tc);drop(s);
   let mut agree=0;for u in ["https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js","https://www.google-analytics.com/analytics.js","https://securepubads.g.doubleclick.net/tag/js/gpt.js","https://cdn.example.com/app.js","https://www.example.com/"]{for k in ["script","image","xmlhttprequest"]{let r=Request::new(u,"https://page.example/",k,"GET").unwrap();if c.check_network_request(&r).should_block()==o.check_network_request(&r).should_block(){agree+=1;}}}
   eprintln!("MEM round {round}: copy live={:.2}MB peak={:.2}MB {:?} | owner live={:.2}MB peak={:.2}MB {:?} | agree {agree}/15",la as f64/1048576.0,pa as f64/1048576.0,ta,lb as f64/1048576.0,pb as f64/1048576.0,tb);
   drop(c);drop(o);
  }
 }
 #[test]#[ignore]fn engine_heap_deserialized(){
  let text=std::fs::read_to_string(std::env::var("RAIJIN_RULES").unwrap()).unwrap();
  let mut set=FilterSet::new(false);set.add_filter_list(text.clone(),ParseOptions::default());let core=Engine::new_with_filter_set(set);let blob=core.serialize();drop(core);
  let before=LIVE.load(Relaxed);PEAK.store(before,Relaxed);
  let mut e=Engine::default();e.deserialize(&blob).unwrap();
  eprintln!("MEM deserialized: blob={:.1}MB live_after={:.1}MB peak={:.1}MB (built engine core is ~4MB live, 24MB peak)",blob.len() as f64/1048576.0,(LIVE.load(Relaxed)-before) as f64/1048576.0,(PEAK.load(Relaxed)-before) as f64/1048576.0);
  drop(blob);eprintln!("MEM deserialized, blob dropped: live={:.1}MB",(LIVE.load(Relaxed) as i64-before as i64) as f64/1048576.0);
  let mut set=FilterSet::new(false);set.add_filter_list(text.clone(),ParseOptions::default());let built=Engine::new_with_filter_set(set);
  let (mut agree,mut blocked)=(0,0);let urls=["https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js","https://www.google-analytics.com/analytics.js","https://ads.example/banner.gif","https://cdn.example.com/app.js","https://doubleclick.net/x","https://www.example.com/","https://tpc.googlesyndication.com/simgad/1","https://static.criteo.net/js/ld/publishertag.js"];
  for u in urls{for k in ["script","image","xmlhttprequest"]{let r=Request::new(u,"https://page.example/",k,"GET").unwrap();let (a,b)=(built.check_network_request(&r).should_block(),e.check_network_request(&r).should_block());if a==b{agree+=1;}if a{blocked+=1;}}}
  eprintln!("MEM deserialized agrees with built engine on {agree}/{} probes ({blocked} blocked)",urls.len()*3);
 }
}

#[cfg(test)] mod document_probe {
    use super::*;
    fn blocks(e:&Engine,u:&str,k:&str)->bool { e.check_network_request(&Request::new(u,u,k,"GET").unwrap()).should_block() }
    #[test] fn top_level_document_semantics() {
        let e=engine("||plain.example^\n||doc.example^$document\n||all.example^$all\n||pop.example^$popup\n@@||doc.example/ok$document\n");
        for (name,url) in [("plain","https://plain.example/x"),("doc","https://doc.example/x"),("all","https://all.example/x"),("pop","https://pop.example/x")] {
            let (d,s,f)=(blocks(&e,url,"document"),blocks(&e,url,"script"),blocks(&e,url,"subdocument"));
            // Engine semantics the strict-navigation design depends on: plain rules also match a top-level document, $document rules only documents, $all everything, $popup nothing here (popups only: below).
            assert_eq!((d,s,f),match name{"plain"=>(true,true,true),"doc"=>(true,false,false),"all"=>(true,true,true),_=>(false,false,false)},"{name}");
        }
        assert!(!blocks(&e,"https://doc.example/ok","document"));
    }
    // Raijin patch (uBO `$popup`): a window a page opens is checked as kind "popup" with the opener as source. Only explicit popup rules
    // (and `$all`) match it; plain and `$document` rules do not, and popup exceptions, `domain=` and party options apply.
    #[test] fn popup_rules_match_only_popups() {
        let e=engine("||plain.example^
||doc.example^$document
||all.example^$all
||pop.example^$popup
@@||pop.example/ok$popup
||site-pop.example^$popup,domain=opener.example
||pop3.example^$popup,third-party
");
        let pop=|u:&str,s:&str| e.check_network_request(&Request::new(u,s,"popup","GET").unwrap()).should_block();
        assert!(pop("https://pop.example/x","https://news.example/"));
        assert!(pop("https://all.example/x","https://news.example/"));
        assert!(!pop("https://plain.example/x","https://news.example/") && !pop("https://doc.example/x","https://news.example/"));
        assert!(!pop("https://pop.example/ok","https://news.example/"));
        assert!(pop("https://site-pop.example/","https://opener.example/") && !pop("https://site-pop.example/","https://other.example/"));
        assert!(pop("https://pop3.example/","https://news.example/") && !pop("https://pop3.example/","https://pop3.example/"));
    }
}

#[cfg(test)] mod strict_navigation {
    use super::*;
    fn strict(e:&RaijinEngine,u:&str)->i32{unsafe{raijin_adblock_strict(e,u.as_ptr(),u.len())}}
    #[test] fn only_document_and_all_rules_block_navigations() {
        let e=engine("||plain.example^\n||doc.example^$document\n||old.example^$doc\n||all.example^$all\n||sub.example^$subdocument\n||scr.example^$script\n@@||doc.example/ok$document\n@@||all.example/fine$all\n! comment\nexample.com##.ad\n");
        assert_eq!(strict(&e,"https://plain.example/x"),0,"plain rules never stop a navigation");
        assert_eq!(strict(&e,"https://doc.example/x"),1);
        assert_eq!(strict(&e,"https://sub.doc.example/x"),1);
        assert_eq!(strict(&e,"https://old.example/x"),1);
        assert_eq!(strict(&e,"https://all.example/x"),1);
        assert_eq!(strict(&e,"https://doc.example/ok"),0,"a $document exception allows it");
        assert_eq!(strict(&e,"https://all.example/fine"),0);
        assert_eq!(strict(&e,"https://sub.example/x"),0);
        assert_eq!(strict(&e,"https://scr.example/x"),0);
        assert_eq!(strict(&e,"ftp://doc.example/x"),-1);
        assert_eq!(strict(&e,"https://unlisted.example/"),0);
        // The general engine is unaffected: ordinary rules still block subresources, strict rules block them too.
        assert!(e.check_network_request(&Request::new("https://plain.example/a.js","https://page.example/","script","GET").unwrap()).should_block());
        assert!(e.check_network_request(&Request::new("https://all.example/a.js","https://page.example/","script","GET").unwrap()).should_block());
        // No strict rules at all: every navigation is allowed.
        let none=engine("||plain.example^\n");assert!(none.strict.is_none());assert_eq!(strict(&none,"https://plain.example/"),0);
    }
}

#[cfg(test)] mod strict_cost {
    use super::*;
    // Opt-in measurement on real rules: RAIJIN_RULES=<path> cargo test --release strict_cost -- --ignored --nocapture
    #[test] #[ignore] fn strict_set_cost_on_real_rules() {
        let Ok(path)=std::env::var("RAIJIN_RULES") else {return;};
        let text=std::fs::read_to_string(path).unwrap();
        let t0=std::time::Instant::now();let rules:Vec<&str>=text.lines().filter(|l|strict_filter(l)).collect();let scan=t0.elapsed();
        let t1=std::time::Instant::now();let strict=strict_engine(&text);let build=t1.elapsed();
        let t2=std::time::Instant::now();let full=engine(&text);let all=t2.elapsed();
        let probe=|u:&str|{let t=std::time::Instant::now();let r=unsafe{raijin_adblock_strict(&full,u.as_ptr(),u.len())};(r,t.elapsed())};
        println!("strict rules {} | scan {:?} | strict engine build {:?} | whole engine build {:?} | strict present {}",rules.len(),scan,build,all,strict.is_some());
        for u in ["https://example.com/a","https://www.bbc.com/news","https://donutsmp-mod.github.io/x"]{println!("strict check {u}: {:?}",probe(u));}
        let t=std::time::Instant::now();for i in 0..2000{let u=format!("https://site{i}.example.com/p");unsafe{raijin_adblock_strict(&full,u.as_ptr(),u.len())};}println!("2000 strict checks {:?}",t.elapsed());
    }
}

#[cfg(test)] mod engine_cache {
    use super::*;
    const RULES: &str = "||ads.example^
||ads.example/a.js$script,redirect=noopjs
@@||ads.example/ok.js$script
||trk.example^$third-party
||track.example/p.gif$image,redirect=1x1-transparent.gif
##.ad-banner
news.example##.sponsored
###promo
news.example#?#div:has-text(Sponsored)
||evil.example^$all
links.example$urlskip=?url
";
    #[test] fn a_cached_engine_answers_like_a_compiled_one() {
        let built = engine(RULES);
        let blob = bundle(&built);
        let cached = engine_from(RULES, Some(&blob));
        let page = "https://news.example/";
        for u in ["https://ads.example/x.js","https://ads.example/a.js","https://ads.example/ok.js","https://trk.example/t","https://track.example/p.gif","https://cdn.example/app.js","https://evil.example/"] {
            for k in ["script","image","xmlhttprequest","document"] {
                let r = Request::new(u, page, k, "GET").unwrap();
                let (a, b) = (built.core.check_network_request(&r), cached.core.check_network_request(&r));
                assert_eq!((a.should_block(), a.redirect), (b.should_block(), b.redirect), "{u} {k}");
            }
        }
        let cosmetic = |e: &RaijinEngine, u: &str| { let r = e.core.url_cosmetic_resources(u); format!("{:?}|{:?}", r.hide_selectors.iter().collect::<std::collections::BTreeSet<_>>(), r.exceptions.iter().collect::<std::collections::BTreeSet<_>>()) };
        for u in ["https://news.example/a", "https://other.example/"] { assert_eq!(cosmetic(&built, u), cosmetic(&cached, u), "{u}"); }
        assert_eq!(built.packed, cached.packed);
        assert!(cached.strict.is_some() && cached.urlskip.is_some(), "the strict and urlskip engines are restored");
        assert_eq!((built.packed.as_str(), &built.global_exceptions, built.urlskip_text.as_str()), (cached.packed.as_str(), &cached.global_exceptions, cached.urlskip_text.as_str()));
        for u in ["https://evil.example/", "https://news.example/", "https://ads.example/"] { unsafe { assert_eq!(raijin_adblock_strict(&built, u.as_ptr(), u.len()), raijin_adblock_strict(&cached, u.as_ptr(), u.len()), "strict {u}"); } }
        unsafe { let u = "https://links.example/x?url=https%3A%2F%2Ftarget.example%2Fp"; let (a, b) = (raijin_adblock_urlskip(&built, u.as_ptr(), u.len(), 0), raijin_adblock_urlskip(&cached, u.as_ptr(), u.len(), 0));
            let s = |p: *mut c_char| if p.is_null() { None } else { let t = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); raijin_adblock_string_free(p); Some(t) }; assert_eq!(s(a), s(b)); }
        // a blob that is garbage, empty or truncated falls back to compiling the text
        let mut wrong_len = blob.clone(); wrong_len[4] ^= 0x7f; let mut extra = blob.clone(); extra.push(0);
        for bad in [&b"junk"[..], &blob[..blob.len() / 2], &[][..], &wrong_len[..], &extra[..], &b"AEB1"[..]] {
            let e = engine_from(RULES, Some(bad)); let r = Request::new("https://ads.example/x.js", page, "script", "GET").unwrap();
            assert!(e.core.check_network_request(&r).should_block());
        }
    }
    #[test] fn an_in_place_cached_engine_answers_like_a_compiled_one_and_bad_buffers_fall_back() { unsafe {
        let built = engine(RULES); let blob = bundle(&built); let page = "https://news.example/";
        let load = |bytes: &[u8]| { let p = raijin_adblock_blob_alloc(bytes.len()); if !bytes.is_empty() { assert!(!p.is_null()); std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len()); }
            let e = raijin_adblock_create_owned(RULES.as_ptr(), RULES.len(), p, bytes.len()); assert!(!e.is_null()); e };
        let owned = load(&blob);
        for u in ["https://ads.example/x.js","https://ads.example/a.js","https://ads.example/ok.js","https://trk.example/t","https://track.example/p.gif","https://cdn.example/app.js","https://evil.example/"] {
            for k in ["script","image","xmlhttprequest","document"] {
                let r = Request::new(u, page, k, "GET").unwrap();
                let (a, b) = (built.core.check_network_request(&r), (*owned).core.check_network_request(&r));
                assert_eq!((a.should_block(), a.redirect), (b.should_block(), b.redirect), "{u} {k}");
            }
        }
        let cosmetic = |e: &RaijinEngine, u: &str| { let r = e.core.url_cosmetic_resources(u); format!("{:?}|{:?}", r.hide_selectors.iter().collect::<std::collections::BTreeSet<_>>(), r.exceptions.iter().collect::<std::collections::BTreeSet<_>>()) };
        for u in ["https://news.example/a", "https://other.example/"] { assert_eq!(cosmetic(&built, u), cosmetic(&*owned, u), "{u}"); }
        assert_eq!((built.packed.as_str(), &built.global_exceptions, built.urlskip_text.as_str(), built.rp_exception_text.as_str(), built.transform_text.as_str()),
                   ((*owned).packed.as_str(), &(*owned).global_exceptions, (*owned).urlskip_text.as_str(), (*owned).rp_exception_text.as_str(), (*owned).transform_text.as_str()));
        // the in-place engine writes the same cache again
        assert_eq!(bundle(&*owned), blob);
        raijin_adblock_free(owned);
        // garbage, truncated, mislabelled or empty buffers are taken back and the text is compiled instead
        let mut wrong_len = blob.clone(); wrong_len[4] ^= 0x7f; let mut extra = blob.clone(); extra.push(0); let mut core_flip = blob.clone(); let n = core_flip.len(); core_flip[8 + 64] ^= 0xff; let _ = n;
        for bad in [&b"junk"[..], &blob[..blob.len() / 2], &[][..], &wrong_len[..], &extra[..], &b"AEB1"[..], &core_flip[..]] {
            let e = load(bad); let r = Request::new("https://ads.example/x.js", page, "script", "GET").unwrap();
            assert!((*e).core.check_network_request(&r).should_block()); raijin_adblock_free(e);
        }
        assert!(raijin_adblock_blob_alloc(0).is_null() && raijin_adblock_blob_alloc(MAX_BLOB + 1).is_null());
    } }
    #[test] fn the_cache_exports_round_trip_and_refuse_bad_input() { unsafe {
        let e = raijin_adblock_create(RULES.as_ptr(), RULES.len()); assert!(!e.is_null());
        let mut n = 0usize; let b = raijin_adblock_blob(e, &mut n); assert!(!b.is_null() && n > 100);
        let c = raijin_adblock_create_cached(RULES.as_ptr(), RULES.len(), b, n); assert!(!c.is_null());
        let u = "https://ads.example/x.js"; let (s, p, k, m) = ("https://news.example/", "https://news.example/", "script", "GET");
        let _ = (s, p);
        assert_eq!(raijin_adblock_check(c, u.as_ptr(), u.len(), s.as_ptr(), s.len(), k.as_ptr(), k.len(), m.as_ptr(), m.len()), 1);
        assert!(raijin_adblock_blob(std::ptr::null(), &mut n).is_null() && raijin_adblock_blob(e, std::ptr::null_mut()).is_null());
        let d = raijin_adblock_create_cached(RULES.as_ptr(), RULES.len(), std::ptr::null(), 0); assert!(!d.is_null());
        raijin_adblock_blob_free(b, n); raijin_adblock_blob_free(std::ptr::null_mut(), 0);
        raijin_adblock_free(c); raijin_adblock_free(d); raijin_adblock_free(e);
    } }
}
#[cfg(test)] mod redirect_resources {
    use super::*;
    fn redirect(e:&RaijinEngine,u:&str,s:&str,k:&str)->Option<String>{let r=e.check_network_request(&Request::new(u,s,k,"GET").unwrap());if r.should_block(){r.redirect}else{None}}
    #[test] fn the_built_in_adsense_stand_in_answers_script_and_xhr_and_yields_to_exceptions() {
        let url="https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js";let page="https://page.example/";
        let e=engine("||pagead2.googlesyndication.com^
");
        for k in ["script","xmlhttprequest"]{assert!(redirect(&e,url,page,k).expect(k).starts_with("data:application/javascript;base64,"),"{k}");}
        assert!(redirect(&e,"https://pagead2.googlesyndication.com/pagead/js/other.js",page,"script").is_none(),"other URLs stay plain blocks");
        assert!(redirect(&e,url,page,"image").is_none());
        let e=engine("||pagead2.googlesyndication.com^
@@||googlesyndication.com/pagead/js/adsbygoogle.js$script
");
        assert!(redirect(&e,url,page,"script").is_none(),"an exception removes the stand-in");
    }
    #[test] fn redirect_rules_block_and_answer_with_the_right_stand_in() {
        let e=engine("||ads.example/a.js$script,redirect=noopjs\n||ads.example/p.gif$image,redirect=1x1-transparent.gif\n||ads.example/v.mp4$media,redirect=noop-1s.mp4\n||ads.example/ima.js$script,redirect=google-ima3\n||ads.example/x.js$script,redirect=no-such-resource\n||ads.example/e.js$script,redirect=noopjs\n@@||ads.example/e.js$script\n||ads.example/plain.js$script\n");
        let page="https://page.example/";
        let js=redirect(&e,"https://ads.example/a.js",page,"script").expect("noopjs");assert!(js.starts_with("data:application/javascript;base64,"),"{js}");
        assert!(redirect(&e,"https://ads.example/p.gif",page,"image").expect("gif").starts_with("data:image/gif;base64,"));
        assert!(redirect(&e,"https://ads.example/v.mp4",page,"media").expect("mp4").starts_with("data:video/mp4;base64,"));
        assert!(redirect(&e,"https://ads.example/ima.js",page,"script").expect("ima").len()>10_000,"alias google-ima3 resolves to the SDK stand-in");
        for (u,k) in [("https://ads.example/a.js","script"),("https://ads.example/p.gif","image"),("https://ads.example/x.js","script"),("https://ads.example/e.js","script"),("https://ads.example/plain.js","script")] {
            let r=e.check_network_request(&Request::new(u,page,k,"GET").unwrap());
            assert_eq!(r.should_block(),u!="https://ads.example/e.js","{u}");
        }
        assert!(redirect(&e,"https://ads.example/x.js",page,"script").is_none(),"unknown resource: still blocked, no stand-in");
        assert!(redirect(&e,"https://ads.example/e.js",page,"script").is_none(),"an exception removes both the block and the stand-in");
        assert!(redirect(&e,"https://ads.example/plain.js",page,"script").is_none());
        let abi=unsafe{raijin_adblock_redirect(&e,"https://ads.example/a.js".as_ptr(),"https://ads.example/a.js".len(),page.as_ptr(),page.len(),"script".as_ptr(),6,"GET".as_ptr(),3)};
        assert!(!abi.is_null());let s=unsafe{std::ffi::CStr::from_ptr(abi).to_str().unwrap().to_owned()};unsafe{raijin_adblock_string_free(abi)};assert!(s.starts_with("data:application/javascript"));
    }
}
#[cfg(test)] mod probe_rules {
    use super::*;
    // Opt-in: RAIJIN_RULES=<path> cargo test probe_rules -- --ignored --nocapture
    #[test] #[ignore] fn real_rules_block_and_redirect() {
        let Ok(path)=std::env::var("RAIJIN_RULES") else {return;};
        let e=engine(&std::fs::read_to_string(path).unwrap());
        for (u,k) in [("http://redirect-test.example:5000/a.js","script"),("http://redirect-test.example:5000/plain.js","script"),("http://redirect-test.example:5000/p.gif","image"),("https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js","script")] {
            let r=e.check_network_request(&Request::new(u,"http://127.0.0.1:5000/page","x","GET").unwrap_or_else(|_|Request::new(u,"http://127.0.0.1:5000/page",k,"GET").unwrap()));
            let r2=e.check_network_request(&Request::new(u,"http://127.0.0.1:5000/page",k,"GET").unwrap());
            println!("{u} [{k}] block={} redirect={}",r2.should_block(),r2.redirect.as_ref().map(|s|s.chars().take(40).collect::<String>()).unwrap_or_default());let _=r;
        }
    }
}
#[cfg(test)] mod urlskip_engine {
    use super::*;
    fn skip(e:&RaijinEngine,u:&str,blocked:i32)->Option<String>{let p=unsafe{raijin_adblock_urlskip(e,u.as_ptr(),u.len(),blocked)};if p.is_null(){return None;}let s=unsafe{std::ffi::CStr::from_ptr(p).to_str().unwrap().to_owned()};unsafe{raijin_adblock_string_free(p)};Some(s)}
    #[test] fn matching_links_skip_to_their_destination_and_nothing_else_does() {
        let e=engine("||go.example/click*^url=http$doc,urlskip=?url\n||t.example^$urlskip=?u -blocked\n/^https?:\\/\\/[a-z]+\\.re\\.example\\/c\\/(\\d+)\\/\\?.*?&?u=http/$doc,urlskip=?u\n||plain.example^\n");
        assert_eq!(skip(&e,"https://go.example/click?id=7&url=https%3A%2F%2Fshop.example%2Fa",0).as_deref(),Some("https://shop.example/a"));
        assert_eq!(skip(&e,"https://go.example/other?url=https%3A%2F%2Fshop.example%2Fa",0),None,"pattern must match");
        assert_eq!(skip(&e,"https://plain.example/?url=https%3A%2F%2Fshop.example%2Fa",0),None,"a plain rule has no urlskip");
        assert_eq!(skip(&e,"https://t.example/?u=https%3A%2F%2Fa.example%2F",1).as_deref(),Some("https://a.example/"));
        assert_eq!(skip(&e,"https://go.example/click?url=https%3A%2F%2Fshop.example%2Fa",1),None,"blocked without -blocked");
        assert_eq!(skip(&e,"https://x.re.example/c/12/?k=1&u=https%3A%2F%2Fz.example%2F",0).as_deref(),Some("https://z.example/"));
        assert!(skip(&e,"ftp://go.example/click?url=https%3A%2F%2Fa.example%2F",0).is_none());
        assert!(engine("||a.example^\n").urlskip.is_none());
        // The general engine ignores urlskip lines (unknown option) instead of blocking with them.
        assert!(!e.check_network_request(&Request::new("https://go.example/click?url=http%3A%2F%2Fx.example","https://p.example/","document","GET").unwrap()).should_block());
    }
}
#[cfg(test)] mod urlskip_real {
    use super::*;
    // Opt-in: RAIJIN_RULES=<path> cargo test urlskip_real -- --ignored --nocapture
    #[test] #[ignore] fn well_known_tracking_links() {
        let Ok(path)=std::env::var("RAIJIN_RULES") else {return;};
        let e=engine(&std::fs::read_to_string(path).unwrap());
        let skip=|u:&str|{let p=unsafe{raijin_adblock_urlskip(&e,u.as_ptr(),u.len(),0)};if p.is_null(){"-".to_string()}else{let s=unsafe{std::ffi::CStr::from_ptr(p).to_str().unwrap().to_owned()};unsafe{raijin_adblock_string_free(p)};s}};
        for u in ["https://www.google.com/url?sa=t&source=web&rct=j&cd=&ved=2ahUKE&url=https%3A%2F%2Fexample.org%2Fpage&usg=AOv","https://www.youtube.com/redirect?event=video_description&redir_token=abc&q=https%3A%2F%2Fexample.org%2Fx&v=zzz","https://go.redirectingat.com/?id=1&url=https%3A%2F%2Fshop.example%2Fitem","https://click.linksynergy.com/deeplink?id=1&mid=2&murl=https%3A%2F%2Fshop.example%2Fp","https://www.example.org/plain?url=https%3A%2F%2Fa.example%2F","https://news.example/read?id=5","https://www.youtube.com/redirect?q=https%3A%2F%2Fexample.org%2Fx&v=zzz","https://www.youtube.com/redirect?event=v&q=https%3A%2F%2Fexample.org%2Fx","https://youtube.com/redirect?a=1&q=http%3A%2F%2Fexample.org%2Fx"] { println!("{u}\n   -> {}",skip(u)); }
    }
}
#[cfg(test)] mod urlskip_patterns {
    use super::*;
    #[test] fn pattern_shapes_from_the_real_lists() {
        let skip=|rule:&str,u:&str|{let e=engine(rule);let p=unsafe{raijin_adblock_urlskip(&e,u.as_ptr(),u.len(),0)};if p.is_null(){None}else{let s=unsafe{std::ffi::CStr::from_ptr(p).to_str().unwrap().to_owned()};unsafe{raijin_adblock_string_free(p)};Some(s)}};
        // A pattern whose only option is urlskip (no `$doc`): matches a top-level document too.
        assert_eq!(skip("||youtube.com/redirect?*^q=http$urlskip=?q +https","https://www.youtube.com/redirect?event=v&q=https%3A%2F%2Fexample.org%2Fx").as_deref(),Some("https://example.org/x"));
        assert_eq!(skip("||youtube.com/redirect?*^q=http$urlskip=?q +https","https://www.youtube.com/redirect?q=https%3A%2F%2Fexample.org%2Fx"),None,"the pattern needs a separator before q=, as in the uBO rule");
        assert_eq!(skip("||x.example/p$urlskip=?u","https://x.example/p?u=https%3A%2F%2Fa.example%2F").as_deref(),Some("https://a.example/"),"no explicit type: still a navigation rule");
    }
}// Opt-in: where the engine build time goes on real rules (RAIJIN_RULES=<path> cargo test --release build_stages -- --ignored --nocapture).
#[cfg(test)] mod build_stages {
    use super::*;
    #[test]#[ignore] fn build_stages() {
        let Ok(path)=std::env::var("RAIJIN_RULES") else {return;};let text=std::fs::read_to_string(path).unwrap();
        let ms=|t:std::time::Instant|t.elapsed().as_secs_f64()*1000.0;
        let t=std::time::Instant::now();let mut set=FilterSet::new(false);set.add_filter_list(text.clone(),ParseOptions::default());eprintln!("STAGE parse filter list      {:7.1} ms",ms(t));
        let t=std::time::Instant::now();let core=Engine::new_with_filter_set(set);eprintln!("STAGE Engine::new            {:7.1} ms",ms(t));
        let t=std::time::Instant::now();let ser=core.serialize();eprintln!("STAGE serialize              {:7.1} ms  {:.2} MB",ms(t),ser.len() as f64/1048576.0);
        let t=std::time::Instant::now();let mut other=Engine::default();other.deserialize(&ser).unwrap();eprintln!("STAGE deserialize            {:7.1} ms",ms(t));
        let t=std::time::Instant::now();let _s=strict_engine(&text);eprintln!("STAGE strict engine          {:7.1} ms",ms(t));
        let t=std::time::Instant::now();let _u=urlskip_engine(&text,None);eprintln!("STAGE urlskip engine         {:7.1} ms",ms(t));
        let t=std::time::Instant::now();let _e=engine(&text);eprintln!("STAGE whole engine()         {:7.1} ms",ms(t));
        let t=std::time::Instant::now();let _e2=engine(&text);eprintln!("STAGE whole engine() again   {:7.1} ms",ms(t));
        // the text-derived parts of engine_from, one by one (same code)
        let t=std::time::Instant::now();let mut tokens=std::collections::BTreeSet::new();for line in text.lines(){let line=line.trim();if let Some(selector)=line.strip_prefix("##"){if indexed_selector(selector){let end=selector[1..].find('.').map_or(selector.len(),|at|at+1);tokens.insert(selector[..end].to_string());}}}eprintln!("STAGE  tokens pass           {:7.1} ms ({} tokens)",ms(t),tokens.len());
        let (mut classes,mut ids)=(vec![],vec![]);for selector in tokens.into_iter().take(MAX_INDEX){if selector.starts_with('.'){classes.push(selector[1..].to_string())}else{ids.push(selector[1..].to_string())}}
        let t=std::time::Instant::now();let ge:std::collections::HashSet<String>=text.lines().map(str::trim).filter_map(|line|line.strip_prefix("#@#")).filter(|s|indexed_selector(s)).map(str::to_string).collect();eprintln!("STAGE  global exceptions     {:7.1} ms",ms(t));
        let mut other2=Engine::default();other2.deserialize(&ser).unwrap();
        let t=std::time::Instant::now();let index=other2.hidden_class_id_selectors(&classes,&ids,&ge);eprintln!("STAGE  hidden_class_id_sel   {:7.1} ms ({} selectors)",ms(t),index.len());
        let t=std::time::Instant::now();let _x=text.lines().map(str::trim).any(|l|l.starts_with("@@")&&l.rsplit_once('$').is_some_and(|(_,o)|o.split(',').any(|v|v=="elemhide")));eprintln!("STAGE  elemhide scan         {:7.1} ms",ms(t));
        let t=std::time::Instant::now();let (compound,simple):(Vec<String>,Vec<String>)=index.into_iter().partition(|s|s[1..].contains('.'));let _p=pack(simple.iter().map(String::as_str),&compound);eprintln!("STAGE  pack                  {:7.1} ms",ms(t));
        let bund=bundle(&engine(&text));eprintln!("STAGE bundle size              {:.2} MB (core {:.2} MB)",bund.len() as f64/1048576.0,ser.len() as f64/1048576.0);
        let t=std::time::Instant::now();let sc=scan(&text);eprintln!("STAGE fused scan             {:7.1} ms ({} tokens, {} strict B, {} urlskip B)",ms(t),sc.tokens.len(),sc.strict.len(),sc.urlskip.len());
        let t=std::time::Instant::now();let c1=engine_from(&text,Some(&bund));eprintln!("STAGE whole engine, bundle   {:7.1} ms",ms(t));drop(c1);
        let t=std::time::Instant::now();let c2=engine_from(&text,Some(&bund));eprintln!("STAGE whole engine, bundle(2){:7.1} ms",ms(t));drop(c2);
    }
}

// Opt-in: real process private memory of one engine, built or deserialized (one per process: RAIJIN_RULES=<path> RAIJIN_MODE=build|blob cargo test --release private_memory -- --ignored --nocapture).
#[cfg(test)] mod private_memory {
    use super::*;
    #[repr(C)] #[derive(Default)] struct Counters { cb:u32, page_faults:u32, peak_ws:usize, ws:usize, qpp:usize, qp:usize, qnpp:usize, qnp:usize, pagefile:usize, peak_pagefile:usize, private:usize }
    unsafe extern "system" { fn K32GetProcessMemoryInfo(p:isize,c:*mut Counters,cb:u32)->i32; fn GetCurrentProcess()->isize; }
    fn private_mb()->(f64,f64){let mut c=Counters::default();c.cb=std::mem::size_of::<Counters>() as u32;unsafe{K32GetProcessMemoryInfo(GetCurrentProcess(),&mut c,c.cb);}(c.private as f64/1048576.0,c.peak_pagefile as f64/1048576.0)}
    #[test]#[ignore] fn private_memory() {
        let Ok(path)=std::env::var("RAIJIN_RULES") else {return;};let text=std::fs::read_to_string(path).unwrap();let mode=std::env::var("RAIJIN_MODE").unwrap_or("build".into());
        let blob_path=std::env::temp_dir().join("raijin-engine-blob.bin");
        if mode=="write"{let mut set=FilterSet::new(false);set.add_filter_list(text.clone(),ParseOptions::default());std::fs::write(&blob_path,Engine::new_with_filter_set(set).serialize()).unwrap();return;}
        let blob=if mode=="blob"{Some(std::fs::read(&blob_path).unwrap())}else{None};
        // settle: nothing else of this test is alive except the text and (blob mode) the blob
        let text=if mode=="blob"{drop(text);String::new()}else{text};let base=private_mb().0;
        let engine:Engine=match blob{Some(b)=>{let mut e=Engine::default();e.deserialize(&b).unwrap();drop(b);e}None=>{let mut set=FilterSet::new(false);set.add_filter_list(text.clone(),ParseOptions::default());Engine::new_with_filter_set(set)}};
        let (after,peak)=private_mb();
        eprintln!("PRIV mode={mode} base={base:.1}MB after={after:.1}MB delta={:.1}MB peak_commit={peak:.1}MB",after-base);
        let r=Request::new("https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js","https://p.example/","script","GET").unwrap();assert!(engine.check_network_request(&r).should_block());
    }
}
#[cfg(test)] mod request_options {
    use super::*;
    #[test] fn uritransform_rewrites_navigations_and_subresources_and_survives_the_cache() { unsafe {
        let rules = "||shop.test/dp/*/ref=$doc,uritransform=/\\/ref=[^\\/?#]+//\n||cdn.test/v.js$script,uritransform=/ads=1/ads=0/\n||x.test^\n";
        let e = raijin_adblock_create(rules.as_ptr(), rules.len()); assert!(!e.is_null());
        let take = |p: *mut c_char| if p.is_null() { None } else { let s = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); raijin_adblock_string_free(p); Some(s) };
        let nav = |e: *const RaijinEngine, u: &str| take(raijin_adblock_rewrite(e, u.as_ptr(), u.len()));
        let decide = |e: *const RaijinEngine, u: &str, k: &str| { let (s, m) = ("https://page.test/", "GET"); let mut out = std::ptr::null_mut();
            let bits = raijin_adblock_decide(e, u.as_ptr(), u.len(), s.as_ptr(), s.len(), k.as_ptr(), k.len(), m.as_ptr(), m.len(), &mut out); (bits, take(out)) };
        assert_eq!(nav(e, "https://shop.test/dp/B01/ref=sr_1").as_deref(), Some("https://shop.test/dp/B01"));
        assert_eq!(nav(e, "https://shop.test/dp/B01"), None);
        assert_eq!(decide(e, "https://cdn.test/v.js?ads=1", "script"), (2, Some("https://cdn.test/v.js?ads=0".into())));
        assert_eq!(decide(e, "https://cdn.test/v.js?ads=1", "image"), (0, None), "the rule's type limits it");
        assert_eq!(decide(e, "https://cdn.test/v.js?ads=0", "script"), (0, None));
        // the general engine never treats a uritransform rule as a block
        assert_eq!(decide(e, "https://shop.test/dp/B01/ref=sr_1", "script").0 & 1, 0);
        assert_eq!(decide(e, "https://x.test/a.js", "script").0, 1);
        let blob = bundle(&*e); let restored = engine_from(rules, Some(&blob)); let r: *const RaijinEngine = &restored;
        assert_eq!(nav(r, "https://shop.test/dp/B01/ref=sr_1").as_deref(), Some("https://shop.test/dp/B01"));
        raijin_adblock_free(e);
    } }
    #[test] fn rewrite_export_strips_the_named_parameters_of_a_navigation() { unsafe {
        let rules = "||a.test^$removeparam=utm_source\n||a.test^$removeparam=k2\n||b.test^$removeparam=ref\n@@||b.test/keep$removeparam\n@@||a.test/only$removeparam=utm_source,domain=src.test\n";
        let e = raijin_adblock_create(rules.as_ptr(), rules.len()); assert!(!e.is_null());
        let go = |u: &str| { let p = raijin_adblock_rewrite(e, u.as_ptr(), u.len()); if p.is_null() { None } else { let s = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); raijin_adblock_string_free(p); Some(s) } };
        assert_eq!(go("https://a.test/p?utm_source=1&x=2").as_deref(), Some("https://a.test/p?x=2"));
        assert_eq!(go("https://a.test/p?k2=1&utm_source=2&k=v").as_deref(), Some("https://a.test/p?k=v"));
        assert_eq!(go("https://b.test/p?ref=a").as_deref(), Some("https://b.test/p"));
        assert_eq!(go("https://b.test/keep?ref=a"), None, "a bare exception exempts the page");
        assert_eq!(go("https://a.test/only?utm_source=1").as_deref(), Some("https://a.test/only"), "an exception limited to another page by domain= does not apply (the request is its own first party)");
        assert_eq!((go("https://a.test/p?x=2"), go("https://a.test/p"), go("https://other.test/p?utm_source=1"), go("ftp://a.test/p?utm_source=1"), go("not a url")), (None, None, None, None, None));
        assert!(raijin_adblock_rewrite(std::ptr::null(), b"https://a.test/?x".as_ptr(), 17).is_null());
        raijin_adblock_free(e);
    } }
    // Patterns written for URL-encoded text (email-tracker pixels): `%` is not part of a token, so `*%2Fhost%2F*` also matches `x%2fhost%2f` and `https%3A%2F%2Fhost%2F...` (it used to match only
    // when the encoded slash started a token, so about 55 uBO rules never fired).
    #[test] fn percent_encoded_patterns_match_encoded_and_plain_urls() {
        let e = engine("*%2Fcomm.coinbase.com%2F*$image\n/comm.coinbase.com/*$image\n");
        for u in ["https://req-host.test/x%2fcomm.coinbase.com%2f", "https://req-host.test/x%2Fcomm.coinbase.com%2Fq", "https://req-host.test/x/comm.coinbase.com/q", "https://track.example/r?u=https%3A%2F%2Fcomm.coinbase.com%2Fo%2F1.gif"] {
            let r = Request::new(u, "https://page.example/", "image", "GET").unwrap();
            assert!(e.check_network_request(&r).should_block(), "{u}");
        }
        let r = Request::new("https://track.example/r?u=https%3A%2F%2Fother.example%2Fo", "https://page.example/", "image", "GET").unwrap();
        assert!(!e.check_network_request(&r).should_block());
    }
    // The engine already answers `$redirect-rule` the uBO way: a stand-in only for a request something else blocks, never a block of its own.
    #[test] fn redirect_rule_only_names_a_stand_in_for_blocked_requests() {
        let blocked = engine("||a.test/x.js$script,redirect-rule=noopjs\n||a.test^$script\n");
        let alone = engine("||a.test/x.js$script,redirect-rule=noopjs\n");
        let r = Request::new("https://a.test/x.js", "https://page.example/", "script", "GET").unwrap();
        let (b, a) = (blocked.check_network_request(&r), alone.check_network_request(&r));
        assert!(b.should_block() && b.redirect.is_some_and(|d| d.starts_with("data:application/javascript")));
        assert!(!a.should_block(), "a redirect-rule alone does not block");
    }
}
// Opt-in cosmetic parity replay (RAIJIN_RULES = combined rules text, RAIJIN_COSMETIC = TSV `host<TAB>plain|style|proc<TAB>selector<TAB>ruleset`, RAIJIN_OUT): per line `1` when the engine yields the selector
// for that host (plain: in the hide list; style/proc: in the procedural/style rules), `0` when it does not.
#[cfg(test)] mod cosmetic_replay {
    use super::*;
    #[test] #[ignore] fn cosmetic_replay() {
        let (Ok(rules), Ok(queries), Ok(out)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_COSMETIC"), std::env::var("RAIJIN_OUT")) else { return };
        let e = engine(&std::fs::read_to_string(rules).unwrap());
        let mut cache: std::collections::HashMap<String, (std::collections::HashSet<String>, String)> = std::collections::HashMap::new();
        let mut result = String::new();
        for line in std::fs::read_to_string(queries).unwrap().lines() {
            let f: Vec<&str> = line.split('\t').collect(); if f.len() < 3 { continue; }
            let (host, kind, sel) = (f[0], f[1], f[2]);
            let entry = cache.entry(host.to_string()).or_insert_with(|| {
                let url = format!("https://{host}/");
                let hide: std::collections::HashSet<String> = e.url_cosmetic_resources(&url).hide_selectors.into_iter().collect();
                let p = unsafe { raijin_adblock_procedural(&e, url.as_ptr(), url.len()) };
                let proc = if p.is_null() { String::new() } else { let s = unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned(); unsafe { raijin_adblock_string_free(p) }; s };
                (hide, proc)
            });
            let found = match kind {
                "plain" => sel.split(',').map(str::trim).filter(|s| !s.is_empty()).all(|s| entry.0.contains(s)) || entry.0.contains(sel),
                _ => {
                    let head = sel.split(',').next().unwrap_or(sel).trim();
                    // the engine's answer is JSON, so quotes and backslashes in a selector appear escaped there (the raw text alone under-counts every selector with an attribute value)
                    let escaped = head.replace('\\', "\\\\").replace('"', "\\\"");
                    entry.1.contains(head) || entry.1.contains(&escaped) || entry.0.contains(sel) || entry.0.iter().any(|h| h.contains(head))
                }
            };
            result.push(if found { '1' } else { '0' }); result.push('\n');
        }
        std::fs::write(out, result).unwrap();
    }
}
#[cfg(test)] mod procedural_probe {
    use super::*;
    #[test] #[ignore] fn procedural_shapes() {
        let lines = ["a.test#?#div:matches-css(z-index: /^2147483/)", "a.test#?#div:matches-css(z-index: /^2147483001$/)", "a.test#?#div:has-text(Ad)", "a.test#?#div:matches-css(z-index: /^2147/)", "a.test#?#div:matches-css-before(content: /x/)", "a.test#?#div:matches-attr(\"data-x\"=\"y\")", "a.test#?#div:matches-path(/home)",
            "a.test#?#div:min-text-length(50)", "a.test#?#div:upward(2)", "a.test#?#span:upward(div.card)", "a.test#?#div:xpath(//p)", "a.test#?#div:others()", "a.test#?#div:not(:has-text(x))", "a.test#?#div:has(> a:has-text(x))",
            "a.test#?#div:has-text(Ad) > p", "a.test#?#div:has-text(Ad):remove()", "a.test#?#div:has-text(Ad):remove-attr(class)", "a.test#?#div:has-text(Ad):remove-class(ad)", "a.test##div:style(color: red)", "a.test#?#div:shadow(.x)",
            "a.test#?#:is(div,p):has-text(x)", "a.test#?#div:watch-attr(class)", "a.test#?#div:matches-media(print)", "a.test#?#div:has-text(/x|y/i)"];
        for l in lines {
            let e = engine(&format!("{l}\n"));
            let r = e.url_cosmetic_resources("https://a.test/");
            eprintln!("PSHAPE {l:55} -> hide={:?} proc={:?}", r.hide_selectors.iter().take(1).collect::<Vec<_>>(), r.procedural_actions);
        }
    }
}
// Opt-in: the procedural JSON the engine yields for a rules file and URL (RAIJIN_RULES = rules text, RAIJIN_URL, RAIJIN_OUT).
#[cfg(test)] mod dump_procedural {
    use super::*;
    #[test] #[ignore] fn dump_procedural_json() {
        let (Ok(rules), Ok(url), Ok(out)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_URL"), std::env::var("RAIJIN_OUT")) else { return };
        let e = engine(&std::fs::read_to_string(rules).unwrap());
        let s = unsafe { let p = raijin_adblock_procedural(&e, url.as_ptr(), url.len()); let s = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); raijin_adblock_string_free(p); s };
        std::fs::write(out, s).unwrap();
    }
}
#[cfg(test)] mod rewrite_request_tests {
    use super::*;
    #[test] fn removeparam_regexes_survive_reload_from_serialized_rules() {
        let built = engine("||c.test^$xhr,removeparam=/^ad/i,domain=page.example\n||c.test^$xhr,removeparam=/^ga_/,to=c.test\n");
        let mut restored = Engine::default();
        restored.deserialize(&built.core.serialize()).unwrap();
        let request = Request::new("https://c.test/x?AD=1&ga_x=2&keep=3", "https://page.example/", "xmlhttprequest", "GET").unwrap();
        for _ in 0..2 {
            assert_eq!(restored.check_network_request(&request).rewritten_url.as_deref(), Some("https://c.test/x?keep=3"));
        }
    }
    #[test] fn images_and_subframes_are_rewritten_for_their_own_request_and_exceptions_are_honoured() { unsafe {
        let rules = "||a.test^$image,subdocument,removeparam=utm_source\n||c.test^$xhr,removeparam=utm_source\n||c.test^$xhr,removeparam=/^ad/i\n||c.test^$xhr,removeparam=/^ga_/\n||c.test^$xhr,removeparam=adx\n||d.test^$xhr,removeparam=/^((?!formats|profile).)*\\z/\n||b.test^$image,removeparam=ref\n@@||b.test/keep$removeparam\n@@||exempt.example^$removeparam\n";
        let e = raijin_adblock_create(rules.as_ptr(), rules.len()); assert!(!e.is_null());
        let go = |u: &str, page: &str, kind: &str, method: &str| { let p = raijin_adblock_rewrite_request(e, u.as_ptr(), u.len(), page.as_ptr(), page.len(), kind.as_ptr(), kind.len(), method.as_ptr(), method.len()); if p.is_null() { None } else { let s = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); raijin_adblock_string_free(p); Some(s) } };
        assert_eq!(go("https://a.test/i.gif?utm_source=1&x=2", "https://page.example/", "image", "GET").as_deref(), Some("https://a.test/i.gif?x=2"));
        assert_eq!(go("https://a.test/f?utm_source=1", "https://page.example/", "subdocument", "GET").as_deref(), Some("https://a.test/f"));
        assert_eq!(go("https://a.test/i.gif?utm_source=1", "https://page.example/", "script", "GET"), None, "the rule is limited to images and subframes");
        assert_eq!(go("https://a.test/i.gif?utm_source=1", "https://page.example/", "websocket", "GET"), None, "never a websocket");
        assert_eq!(go("https://c.test/api?utm_source=1&x=2", "https://page.example/", "xmlhttprequest", "GET").as_deref(), Some("https://c.test/api?x=2"), "an XHR is rewritten too");
        assert_eq!(go("https://c.test/api?AdId=1&adx&keep=2&ga_s=3&bad=", "https://page.example/", "xmlhttprequest", "GET").as_deref(), Some("https://c.test/api?keep=2&bad="), "regex rules test name=value pairs; plain names also remove valueless parameters");
        assert_eq!(go("https://a.test/i.gif?utm_source=1", "https://page.example/", "image", "POST"), None);
        assert_eq!(go("https://a.test/i.gif?x=2", "https://page.example/", "image", "GET"), None);
        assert_eq!(go("https://d.test/x?formats=1&a=2&profile=3&b", "https://page.example/", "xmlhttprequest", "GET").as_deref(), Some("https://d.test/x?formats=1&profile=3"), "the lookaround form keeps only what it names");
        assert_eq!(go("https://b.test/keep?ref=1", "https://page.example/", "image", "GET"), None, "an exception on the request's own address");
        assert_eq!(go("https://b.test/i.gif?ref=1", "https://exempt.example/", "image", "GET"), None, "an exception on the page that makes the request");
        assert_eq!(go("https://b.test/i.gif?ref=1", "https://page.example/", "image", "GET").as_deref(), Some("https://b.test/i.gif"));
        raijin_adblock_free(e);
    } }
}
#[cfg(test)] mod decide_tests {
    use super::*;
    // The one-pass answer must equal the two older answers (block check, rewrite check) for every kind of request.
    #[test] fn decide_equals_the_separate_block_and_rewrite_answers() { unsafe {
        let rules = "||ads.test^$script\n||a.test^$image,removeparam=utm_source\n||c.test^$xhr,removeparam=/^ad/i\n@@||exempt.example^$removeparam\n||both.test^$image,removeparam=ref\n||both.test^$image\n";
        let e = raijin_adblock_create(rules.as_ptr(), rules.len()); assert!(!e.is_null());
        let cases = [
            ("https://ads.test/x.js", "https://page.example/", "script", "GET"), ("https://ads.test/x.js?utm_source=1", "https://page.example/", "script", "GET"),
            ("https://a.test/i.gif?utm_source=1&x=2", "https://page.example/", "image", "GET"), ("https://a.test/i.gif?x=2", "https://page.example/", "image", "GET"),
            ("https://a.test/i.gif?utm_source=1", "https://exempt.example/", "image", "GET"), ("https://a.test/i.gif?utm_source=1", "https://page.example/", "image", "POST"),
            ("https://c.test/api?AdId=1&keep=2", "https://page.example/", "xmlhttprequest", "GET"), ("https://both.test/p.gif?ref=1", "https://page.example/", "image", "GET"),
            ("https://clean.example/a.png", "https://page.example/", "image", "GET"), ("https://a.test/i.gif?utm_source=1", "https://page.example/", "websocket", "GET"),
        ];
        for (u, s, k, m) in cases {
            let old_block = raijin_adblock_check(e, u.as_ptr(), u.len(), s.as_ptr(), s.len(), k.as_ptr(), k.len(), m.as_ptr(), m.len());
            let p = raijin_adblock_rewrite_request(e, u.as_ptr(), u.len(), s.as_ptr(), s.len(), k.as_ptr(), k.len(), m.as_ptr(), m.len());
            let old_rewrite = if p.is_null() { None } else { let t = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); raijin_adblock_string_free(p); Some(t) };
            let mut out: *mut c_char = std::ptr::null_mut();
            let bits = raijin_adblock_decide(e, u.as_ptr(), u.len(), s.as_ptr(), s.len(), k.as_ptr(), k.len(), m.as_ptr(), m.len(), &mut out);
            let new_rewrite = if out.is_null() { None } else { let t = std::ffi::CStr::from_ptr(out).to_string_lossy().into_owned(); raijin_adblock_string_free(out); Some(t) };
            assert_eq!(bits & 1, old_block, "{u} {k} {m}: block"); assert_eq!(new_rewrite, old_rewrite, "{u} {k} {m}: rewrite"); assert_eq!((bits & 2) != 0, old_rewrite.is_some(), "{u}: rewrite bit");
        }
        raijin_adblock_free(e);
    } }
}
#[cfg(test)] mod rewrite_types {
    use super::*;
    #[test] fn which_request_types_are_rewritten() {
        for (rule, kind) in [("||a.test^$removeparam=utm_source", "image"), ("||a.test^$removeparam=utm_source", "subdocument"), ("||a.test^$removeparam=utm_source", "xmlhttprequest"), ("||a.test^$removeparam=utm_source", "script"),
            ("||a.test^$removeparam=utm_source", "other"), ("||a.test^$image,removeparam=utm_source", "image"), ("||a.test^$image,subdocument,removeparam=utm_source", "subdocument"), ("||a.test^$all,removeparam=utm_source", "image")] {
            let e = engine(&format!("{rule}\n")); let r = Request::new("https://a.test/p?utm_source=1&x=2", "https://page.example/", kind, "GET").unwrap();
            eprintln!("REWRITE {rule:44} {kind:15} -> {:?}", e.check_network_request(&r).rewritten_url);
        }
    }
}

#[cfg(test)] mod csp_tests {
    use super::*;
    #[test] fn csp_policy_comes_from_rules_and_honours_exceptions() { unsafe {
        let rules = "||a.test^$csp=worker-src 'none'\n||a.test^$csp=frame-src 'none'\n@@||a.test/ok^$csp=frame-src 'none'\n*$csp=script-src 'self',domain=b.test\n@@||c.test^$csp\n||c.test^$csp=img-src 'none'\n";
        let e = raijin_adblock_create(rules.as_ptr(), rules.len()); assert!(!e.is_null());
        let go = |u: &str| { let p = raijin_adblock_csp(e, u.as_ptr(), u.len()); if p.is_null() { None } else { let s = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); raijin_adblock_string_free(p); Some(s) } };
        let both = go("https://a.test/page").unwrap(); assert!(both.contains("worker-src 'none'") && both.contains("frame-src 'none'"), "{both}");
        assert_eq!(go("https://a.test/ok").as_deref(), Some("worker-src 'none'"), "an exception names one directive");
        assert_eq!(go("https://b.test/").as_deref(), Some("script-src 'self'"), "domain= matches the document's own host");
        assert_eq!(go("https://c.test/"), None, "a bare exception cancels every policy");
        assert_eq!(go("https://other.test/"), None);
        raijin_adblock_free(e);
    } }
}
// Opt-in measurement (RAIJIN_RULES = combined rules): the cost of building a request vs matching it, on a mix of URLs of blocked-looking and clean hosts.
#[cfg(test)] mod request_cost {
    use super::*;
    #[test] #[ignore] fn request_cost() {
        let Ok(rules) = std::env::var("RAIJIN_RULES") else { return };
        let text = std::fs::read_to_string(rules).unwrap(); let e = engine(&text);
        let mut hosts: Vec<String> = text.lines().filter_map(|l| l.strip_prefix("||")).filter_map(|l| l.split(['^', '/', '$']).next()).filter(|h| h.contains('.') && !h.contains('*')).map(str::to_string).step_by(20).take(1500).collect();
        for i in 0..1500 { hosts.push(format!("cdn{i}.neutral-site{}.com", i % 97)); }
        let urls: Vec<String> = hosts.iter().enumerate().map(|(i, h)| format!("https://{h}/assets/app{}.js{}", i % 13, if i % 3 == 0 { "?v=1&t=2" } else { "" })).collect();
        let n = urls.len() as f64;
        let t = std::time::Instant::now(); let reqs: Vec<Request> = urls.iter().map(|u| Request::new(u, "https://www.news-site.com/story", "script", "GET").unwrap()).collect(); let build = t.elapsed();
        let t = std::time::Instant::now(); let mut blocked = 0; for r in &reqs { if e.check_network_request(r).should_block() { blocked += 1; } } let check = t.elapsed();
        let t = std::time::Instant::now(); for r in &reqs { let _ = e.check_network_request(r).should_block(); } let warm = t.elapsed();
        eprintln!("COST requests={} build_us={:.1} first_pass_check_us={:.1} second_pass_check_us={:.1} blocked={blocked}", urls.len(), build.as_secs_f64() * 1e6 / n, check.as_secs_f64() * 1e6 / n, warm.as_secs_f64() * 1e6 / n);
    }
}
// Opt-in measurement (RAIJIN_RULES = combined rules, RAIJIN_SAMPLE = request-sample.tsv from a live run): the engine's time per REAL request, by percentile, and the slowest URLs.
#[cfg(test)] mod replay_cost {
    use super::*;
    #[test] #[ignore] fn replay_cost() {
        let (Ok(rules), Ok(sample)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_SAMPLE")) else { return };
        let e0 = engine(&std::fs::read_to_string(rules).unwrap());
        // RAIJIN_BUNDLE=1 replays on the engine as the shell really runs it: deserialized from the cache bundle, not freshly compiled
        let e = if std::env::var_os("RAIJIN_BUNDLE").is_some() { let b = bundle(&e0); drop(e0); engine_from_bundle(&b).unwrap() } else { e0 };
        let rows: Vec<(String, String, String, String)> = std::fs::read_to_string(sample).unwrap().lines().filter_map(|l| { let f: Vec<&str> = l.split('\t').collect(); (f.len() == 4).then(|| (f[0].to_string(), f[1].to_string(), f[2].to_string(), f[3].to_string())) }).collect();
        let cold = std::env::var_os("RAIJIN_COLD").is_some(); let scratch = vec![1u8; 48 << 20];
        let mut times: Vec<(f64, usize)> = Vec::new(); let mut blocked = 0;
        for pass in 0..2 { times.clear(); blocked = 0;
            for (i, (u, s, k, m)) in rows.iter().enumerate() {
                if cold { let mut x = 0u64; for v in scratch.iter().step_by(64) { x = x.wrapping_add(*v as u64); } std::hint::black_box(x); }
                let t = std::time::Instant::now();
                let ok = Request::new(u, s, k, m).map(|r| e.check_network_request(&r).should_block());
                let us = t.elapsed().as_secs_f64() * 1e6; if ok.unwrap_or(false) { blocked += 1; } times.push((us, i));
            }
            if pass == 0 { continue }
        }
        let mut sorted: Vec<f64> = times.iter().map(|t| t.0).collect(); sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let avg = sorted.iter().sum::<f64>() / sorted.len() as f64; let pct = |p: f64| sorted[((sorted.len() as f64 - 1.0) * p) as usize];
        eprintln!("REPLAY requests={} blocked={blocked} avg_us={avg:.1} p50={:.1} p90={:.1} p99={:.1} max={:.1} (second pass, warm)", rows.len(), pct(0.5), pct(0.9), pct(0.99), pct(1.0));
        let mut worst = times.clone(); worst.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        for (us, i) in worst.iter().take(12) { eprintln!("SLOW {us:8.1} us {} (kind {}, page {})", rows[*i].0.chars().take(110).collect::<String>(), rows[*i].2, rows[*i].1.chars().take(40).collect::<String>()); }
        let long: Vec<f64> = times.iter().filter(|t| rows[t.1].0.len() > 300).map(|t| t.0).collect(); if !long.is_empty() { eprintln!("REPLAY long URLs (>300 chars): n={} avg_us={:.1}", long.len(), long.iter().sum::<f64>() / long.len() as f64); }
    }
}
// Opt-in measurement (RAIJIN_RULES = combined rules): what the engine object keeps besides the core filter set.
#[cfg(test)] mod retained_sizes {
    use super::*;
    #[test] #[ignore] fn retained_sizes() {
        let Ok(path) = std::env::var("RAIJIN_RULES") else { return };
        let e = engine(&std::fs::read_to_string(path).unwrap());
        let ge: usize = e.global_exceptions.iter().map(|s| s.len() + 40).sum();
        eprintln!("RETAINED packed_kb={} urlskip_text_kb={} rp_exception_text_kb={} global_exceptions_kb~{} (count {}) core_blob_kb={}", e.packed.len() / 1024, e.urlskip_text.len() / 1024, e.rp_exception_text.len() / 1024, ge / 1024, e.global_exceptions.len(), e.core.serialize().len() / 1024);
    }
}
// Opt-in measurement (RAIJIN_RULES, RAIJIN_SAMPLE): the engine's per-navigation cosmetic work (hide list, generic index, procedural rules) for each distinct page in a request sample.
#[cfg(test)] mod cosmetic_page_cost {
    use super::*;
    #[test] #[ignore] fn cosmetic_page_cost() { unsafe {
        let (Ok(rules), Ok(sample)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_SAMPLE")) else { return };
        let e = engine(&std::fs::read_to_string(rules).unwrap());
        let mut pages: Vec<String> = std::fs::read_to_string(sample).unwrap().lines().filter_map(|l| l.split('\t').nth(1).map(str::to_string)).collect(); pages.sort(); pages.dedup();
        let take = |p: *mut c_char| -> usize { if p.is_null() { 0 } else { let n = std::ffi::CStr::from_ptr(p).to_bytes().len(); raijin_adblock_string_free(p); n } };
        for pass in 0..2 { let mut rows = Vec::new();
            for u in &pages {
                let t = std::time::Instant::now(); let a = take(raijin_adblock_cosmetic(&e, u.as_ptr(), u.len())); let ta = t.elapsed();
                let t = std::time::Instant::now(); let b = take(raijin_adblock_generic_index(&e, u.as_ptr(), u.len())); let tb = t.elapsed();
                let t = std::time::Instant::now(); let c = take(raijin_adblock_procedural(&e, u.as_ptr(), u.len())); let tc = t.elapsed();
                rows.push((u.clone(), ta.as_secs_f64() * 1e3, tb.as_secs_f64() * 1e3, tc.as_secs_f64() * 1e3, a, b, c));
            }
            if pass == 1 { for r in &rows { eprintln!("COSM {:<42} cosmetic {:6.2} ms ({:6} B)  generic {:6.2} ms ({:6} B)  procedural {:6.2} ms ({:6} B)", r.0.chars().take(42).collect::<String>(), r.1, r.4, r.2, r.5, r.3, r.6); } }
        }
    } }
}

// Opt-in: where a cached engine's memory goes (RAIJIN_RULES=<UnifiedRules.txt>; cargo test --release engine_parts -- --ignored --nocapture).
#[cfg(all(test, windows))] mod engine_parts {
    use super::*;
    #[repr(C)] #[derive(Default)] struct Pmc { cb: u32, faults: u32, peak_ws: usize, ws: usize, qpp: usize, qp: usize, qnpp: usize, qnp: usize, pagefile: usize, peak_pagefile: usize, private: usize }
    #[link(name = "psapi")] unsafe extern "system" { fn GetProcessMemoryInfo(p: *mut std::ffi::c_void, c: *mut Pmc, cb: u32) -> i32; }
    #[link(name = "kernel32")] unsafe extern "system" { fn GetCurrentProcess() -> *mut std::ffi::c_void; }
    fn private() -> f64 { let mut c = Pmc { cb: size_of::<Pmc>() as u32, ..Default::default() }; unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb); } c.private as f64 / 1048576.0 }
    #[test] #[ignore] fn engine_parts() {
        let Ok(path) = std::env::var("RAIJIN_RULES") else { return };
        let blob = { let text = std::fs::read_to_string(path).unwrap(); bundle(&engine(&text)) };
        let mut parts = Vec::new(); let mut at = 4usize; for _ in 0..SECTIONS { let n = u32::from_le_bytes(blob[at..at + 4].try_into().unwrap()) as usize; at += 4; parts.push(blob[at..at + n].to_vec()); at += n; }
        eprintln!("PARTS bytes core={} packed={} global_exceptions={} strict={} urlskip={} rp={}", parts[0].len(), parts[1].len(), parts[2].len(), parts[3].len(), parts[4].len(), parts[5].len());
        let p0 = private();
        let mut core = Engine::default(); core.deserialize(&parts[0]).unwrap(); let p1 = private();
        core.use_resources(resources::all()); let p2 = private();
        let strict = small_engine(&parts[3]); let p3 = private();
        let urlskip = urlskip_engine(std::str::from_utf8(&parts[4]).unwrap(), Some(&parts[7])); let p4 = private();
        let rp = rp_exception_engine(std::str::from_utf8(&parts[5]).unwrap()); let p5 = private();
        drop(parts);
        let req = Request::new("https://ads.example.com/ad.js", "https://www.example.com/", "script", "GET").unwrap();
        for _ in 0..2000 { std::hint::black_box(core.check_network_request(&req)); } let p6 = private();
        eprintln!("PARTS MB core_deserialize={:.2} resources={:.2} strict={:.2} urlskip={:.2} rp_exceptions={:.2} after_2000_checks={:.2} total={:.2}", p1 - p0, p2 - p1, p3 - p2, p4 - p3, p5 - p4, p6 - p5, p6 - p0);
        drop((core, strict, urlskip, rp));
    }
}
// Forms of real list rules the upstream engine refused or could never match (2026-12-22).
#[cfg(test)] mod rule_forms {
    use super::*;
    fn blocks(rule: &str, u: &str, s: &str, k: &str) -> bool { engine(rule).check_network_request(&Request::new(u, s, k, "GET").unwrap()).should_block() }
    #[test] fn a_site_named_under_any_ending() {
        let r = "*$script,3p,domain=shop.*,to=~good.com";
        for page in ["https://shop.com/", "https://www.shop.co.uk/", "https://a.b.shop.de/x"] { assert!(blocks(r, "https://cdn.test.com/a.js", page, "script"), "{page}"); assert!(!blocks(r, "https://x.good.com/a.js", page, "script"), "{page}"); }
        for page in ["https://myshop.com/", "https://shop.example.com/", "https://shopping.com/", "https://com/", "https://10.0.0.1/", "https://[::1]/", ""] { assert!(!blocks(r, "https://cdn.test.com/a.js", page, "script"), "{page}"); }
        assert!(blocks("/ads/$to=amazon.*", "https://www.amazon.co.jp/ads/x", "https://a.test/", "image"));
        assert!(!blocks("/ads/$to=amazon.*", "https://amazon.example.com/ads/x", "https://a.test/", "image"));
        let r = "||track.net^$domain=~google.*";
        assert!(!blocks(r, "https://track.net/x", "https://www.google.fr/", "image")); assert!(blocks(r, "https://track.net/x", "https://a.test/", "image"));
        // the stated ending still counts on its own, next to an entity in the same list
        for page in ["https://one.org/", "https://two.info/"] { assert!(blocks("*$image,domain=one.org|two.*", "https://cdn.test.com/a", page, "image")); }
    }
    #[test] fn a_port_belongs_to_the_address_not_the_host() {
        for (r, u) in [("||bad.com:8080/counter.php?", "http://bad.com:8080/counter.php?x"), ("||bad.com:8443/impact^", "https://www.bad.com:8443/impact/x"), ("||bad.com:8080^", "http://bad.com:8080/")] {
            assert!(blocks(r, u, "https://a.test/", "image"), "{r}");
            for no in ["https://bad.com/counter.php?x", "https://bad.com:9000/impact/x", "https://bad.com.test:8080/", "https://notbad.com:8080/counter.php?x"] { assert!(!blocks(r, no, "https://a.test/", "image"), "{r} {no}"); }
        }
    }
    #[test] fn a_name_that_goes_on() {
        for (r, yes, no) in [("||www-shop-$doc", "https://www-shop-login.test/", "https://awww-shop-x.test/"), ("||e-pay.com-$doc", "https://a.e-pay.com-bill.test/", "https://e-pay.com/"), ("||shop.com$doc", "https://www.shop.com/", "https://shop.com-x.test/")] {
            assert!(blocks(r, yes, yes, "document"), "{r}"); assert!(!blocks(r, no, no, "document"), "{r}");
        }
        assert!(blocks("||[::]^", "https://[::]/x", "https://a.test/", "image")); assert!(blocks("||[::1]:80^", "https://[::1]:80/x", "https://a.test/", "image"));
    }
    #[test] fn a_pattern_may_begin_inside_a_word() {
        for u in ["https://a.test/ads.js?x", "https://a.test/myads.js?x", "https://myads.js.test/"] { assert!(blocks("ads.js", u, "https://a.test/", "script"), "{u}"); }
        assert!(blocks("||cdn.*ads.min.js", "https://cdn.test/myads.min.js", "https://a.test/", "script"));
        assert!(blocks("|https://x.test/ads", "https://x.test/adserver", "https://a.test/", "script")); assert!(!blocks("|https://x.test/ads", "https://xx.test/ads", "https://a.test/", "script"));
    }
    #[test] fn everything_but_the_page_itself() {
        let r = "||bad.com^$~doc,~beacon";
        for k in ["script", "image", "subdocument", "xmlhttprequest"] { assert!(blocks(r, "https://bad.com/x", "https://a.test/", k), "{k}"); }
        for k in ["document", "ping"] { assert!(!blocks(r, "https://bad.com/x", "https://a.test/", k), "{k}"); }
    }
    #[test] fn a_pattern_keeps_its_escaped_capitals() {
        assert!(blocks(r"/^https:\/\/pics\.test\/[\w\W]{5,}/$image", "https://pics.test/---///---", "https://a.test/", "image"));
        assert!(blocks(r"/\/AD\D\D\//$image", "https://pics.test/ad--/", "https://a.test/", "image"));
        assert!(!blocks(r"/\/AD\D\D\//$image", "https://pics.test/ad12/", "https://a.test/", "image"));
    }
    #[test] fn a_label_in_another_script_is_hidden() {
        let e = engine(r#"a.test##[aria-label="Zgoda na użycie"]"#); let u = "https://a.test/";
        let p = unsafe { raijin_adblock_cosmetic(&e, u.as_ptr(), u.len()) }; let s = unsafe { std::ffi::CStr::from_ptr(p).to_str().unwrap().to_owned() }; unsafe { raijin_adblock_string_free(p); }
        assert_eq!(s, r#"["[aria-label=\"Zgoda na użycie\"]"]"#);
    }
}
// Opt-in (RAIJIN_RULES, RAIJIN_SAMPLE = url\tsource\ttype rows, RAIJIN_OUT): one verdict per row (block flag and redirect), for old-vs-new engine comparisons.
// RAIJIN_OWNED=1 loads the engine the way the shell does from its cache (the in-place load where the library has it).
#[cfg(test)] mod verdict_dump {
    use super::*;
    // Rules in the delivered set that the engine refuses, by reason.
    #[test] #[ignore] fn refused_rules() {
        let Ok(rules) = std::env::var("RAIJIN_RULES") else { return };
        let text = std::fs::read_to_string(rules).unwrap(); let mut by: std::collections::BTreeMap<String, Vec<&str>> = Default::default(); let mut n = 0;
        for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('!') && !l.starts_with('[')) { n += 1;
            if let Err(e) = adblock::lists::parse_filter(l, false, ParseOptions::default()) { by.entry(format!("{e:?}")).or_default().push(l); } }
        eprintln!("REFUSED of {n} rules:"); for (k, v) in by { eprintln!("REFUSED {} {k}", v.len()); for l in v.iter().take(6) { eprintln!("   {}", l.chars().take(170).collect::<String>()); } }
    }
    // The small engines restored from a cache answer every recorded request, as a page and as a link, like freshly built ones.
    #[test] #[ignore] fn cached_small_engines_agree() {
        let (Ok(rules), Ok(sample)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_SAMPLE")) else { return };
        let built = engine(&std::fs::read_to_string(rules).unwrap()); let b = bundle(&built); let t = std::time::Instant::now(); let cached = engine_from_owned_bundle(b).unwrap(); eprintln!("SMALL cached load {:.2} ms", t.elapsed().as_secs_f64() * 1e3);
        let take = |p: *mut c_char| if p.is_null() { None } else { unsafe { let t = std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned(); raijin_adblock_string_free(p); Some(t) } };
        let mut urls: std::collections::BTreeSet<String> = std::fs::read_to_string(sample).unwrap().lines().filter_map(|l| l.split('\t').next().map(str::to_string)).collect();
        // each urlskip rule's own host with a destination in every parameter it might read, and each strict host
        for l in built.urlskip_text.lines() { let h: String = l.trim_start_matches('|').chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '/' | '_')).collect(); if h.contains('.') { for q in ["url", "u", "q", "to", "redirect", "target", "dest", "p", "ued"] { urls.insert(format!("https://{h}?{q}=https%3A%2F%2Fshop.example%2Fa")); urls.insert(format!("https://{h}/x?a=1&{q}=https%3A%2F%2Fshop.example%2Fa")); } } }
        let (mut n, mut strict, mut skipped) = (0, 0, 0);
        for u in &urls { unsafe { n += 1; let (a, b) = (raijin_adblock_strict(&built, u.as_ptr(), u.len()), raijin_adblock_strict(&cached, u.as_ptr(), u.len())); assert_eq!(a, b, "{u}"); strict += i32::from(a == 1);
            for blocked in [0, 1] { let (a, b) = (take(raijin_adblock_urlskip(&built, u.as_ptr(), u.len(), blocked)), take(raijin_adblock_urlskip(&cached, u.as_ptr(), u.len(), blocked))); assert_eq!(a, b, "{u}"); skipped += i32::from(a.is_some()); } } }
        eprintln!("SMALL urls={n} strict={strict} skipped={skipped}: identical");
    }
    // Every page host of the sample: the page's generic list equals the one repacked through JSON.
    #[test] #[ignore] fn generic_exceptions_agree() {
        let (Ok(rules), Ok(sample)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_SAMPLE")) else { return };
        let text = std::fs::read_to_string(rules).unwrap(); let e = engine(&text); let mut hosts: std::collections::BTreeSet<String> = std::fs::read_to_string(sample).unwrap().lines().filter_map(|l| l.split('\t').nth(1).and_then(|u| u.split('/').nth(2)).map(str::to_string)).collect();
        for l in text.lines().filter(|l| l.contains("#@#")) { for d in l.split("#@#").next().unwrap().split(',') { if d.contains('.') && !d.contains(['*', '~', '/']) { hosts.insert(d.to_string()); } } }
        let (mut n, mut with, mut old, mut new) = (0, 0, 0f64, 0f64);
        for h in &hosts { let r = e.url_cosmetic_resources(&format!("https://{h}/")); n += 1; if r.exceptions.is_empty() || r.generichide { continue; } with += 1;
            let t = std::time::Instant::now(); let a = packed_without(&e.packed, &r.exceptions).unwrap(); new += t.elapsed().as_secs_f64(); let t = std::time::Instant::now(); let b = packed_tests::by_json(&e.packed, &r.exceptions); old += t.elapsed().as_secs_f64(); assert_eq!(a, b, "{h}"); }
        eprintln!("GENERIC hosts={n} with exceptions={with}: identical; {:.2} -> {:.2} ms each", old * 1e3 / with as f64, new * 1e3 / with as f64);
    }
    // First-use cost, which `replay_cost` (second pass) cannot see: a fresh engine from the bundle, each request once, then the same requests again.
    #[test] #[ignore] fn first_pass_cost() {
        let (Ok(rules), Ok(sample)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_SAMPLE")) else { return };
        let limit: usize = std::env::var("RAIJIN_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(usize::MAX);
        let b = bundle(&engine(&std::fs::read_to_string(rules).unwrap()));
        let text = std::fs::read_to_string(sample).unwrap();
        let rows: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect::<Vec<_>>()).filter(|f| f.len() >= 3).take(limit).collect();
        for run in 0..3 { let e = engine_from_owned_bundle(b.clone()).unwrap();
            for pass in ["first", "second"] {
                let mut t: Vec<f64> = rows.iter().map(|f| { let s = std::time::Instant::now(); std::hint::black_box(Request::new(f[0], f[1], f[2], "GET").map(|r| e.core.check_network_request(&r).should_block()).ok()); s.elapsed().as_secs_f64() * 1e6 }).collect();
                t.sort_by(|a, b| a.partial_cmp(b).unwrap()); let p = |x: f64| t[((t.len() - 1) as f64 * x) as usize];
                eprintln!("PASS run={run} {pass}: n={} avg={:.2} p50={:.2} p90={:.2} p99={:.2} p999={:.1} max={:.1} us", t.len(), t.iter().sum::<f64>() / t.len() as f64, p(0.5), p(0.9), p(0.99), p(0.999), p(1.0));
            }
        }
    }
    // Every request rule alone against an address written to match it: a rule that loads but answers nothing is a form the engine does not understand.
    #[test] #[ignore] fn rules_that_never_match() {
        let (Ok(rules), Ok(out)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_OUT")) else { return };
        let text = std::fs::read_to_string(rules).unwrap(); let (mut n, mut dead) = (0, String::new());
        for l in text.lines().map(str::trim) {
            if l.is_empty() || l.starts_with(['!', '[']) || !matches!(adblock::lists::parse_filter(l, false, ParseOptions::default()), Ok(adblock::lists::ParsedLine::Network(_))) { continue; }
            let body = l.strip_prefix("@@").unwrap_or(l); let (pat, opts) = body.rsplit_once('$').unwrap_or((body, ""));
            if pat.len() > 1 && pat.starts_with('/') && pat.ends_with('/') { continue; }
            let opts: Vec<&str> = opts.split(',').filter(|o| !o.is_empty()).collect();
            if opts.iter().any(|o| *o == "badfilter") { continue; } n += 1;
            let first = |names: &[&str]| opts.iter().find_map(|o| o.split_once('=').filter(|(k, _)| names.contains(k)).map(|(_, v)| v)).and_then(|v| v.split('|').find(|d| !d.starts_with(['~', '/']))).map(|d| d.strip_suffix(".*").map_or(d.to_string(), |b| format!("{b}.com")));
            let (from, to) = (first(&["domain", "from"]), first(&["to"]));
            let has = |names: &[&str]| opts.iter().any(|o| names.contains(o));
            let fill = |s: &str| s.trim_end_matches('|').replace('*', "zz").replace('^', "/");
            let mut url = if let Some(r) = pat.strip_prefix("||") { let r = fill(r); if r.contains(['/', '?']) { format!("https://{r}") } else if let Some(t) = to.as_deref().filter(|t| t.starts_with(&r)) { format!("https://{t}/") } else if r.ends_with('.') || r.ends_with('-') { format!("https://{r}zz.com/") } else { format!("https://{r}/") } }
                else if let Some(r) = pat.strip_prefix('|') { let r = fill(r); if r.contains("://") { r } else { continue } }
                else if pat.contains("://") { let r = fill(pat); if r.starts_with("http") || r.starts_with("ws") { r } else { format!("https{}", &r[r.find("://").unwrap()..]) } }
                else { format!("https://{}/zz{}", to.as_deref().unwrap_or("host.test"), fill(pat)) };
            if url.ends_with("://") { url.push_str(to.as_deref().unwrap_or("host.test")); url.push('/'); }
            if has(&["1p", "first-party", "~3p", "~third-party"]) && let Some(f) = from.as_deref().filter(|f| f.contains('.')) { url = url.replacen("host.test", f, 1).replacen("play.zz.com", f, 1); }
            if let Some(v) = opts.iter().find_map(|o| o.strip_prefix("removeparam=")) { if v.starts_with('/') { continue; } url.push_str(if url.contains('?') { "&" } else { "?" }); url.push_str(v); url.push_str("=1"); }
            let host = url.split("://").nth(1).unwrap_or("").split(['/', '?', ':']).next().unwrap_or("").to_string();
            let page = from.map(|f| format!("https://{f}/")).unwrap_or_else(|| if has(&["3p", "third-party", "~1p", "~first-party"]) { "https://page.test/".into() } else { format!("https://{host}/") });
            let kinds: &[&str] = &["script", "image", "xmlhttprequest", "subdocument", "stylesheet", "font", "media", "other", "ping", "websocket", "object", "document", "popup"];
            // an exception is tried as the block rule it mirrors
            let rule = l.strip_prefix("@@").unwrap_or(l); let mut set = FilterSet::new(false); set.add_filter_list(if has(&["generichide", "ghide"]) || l.contains("csp") { l.to_string() } else { rule.to_string() }, ParseOptions::default()); let e = Engine::new_with_filter_set(set);
            let mut pages = vec![page.clone()]; if !page.contains(&host) { pages.push(format!("https://{host}/")); }
            let method = opts.iter().find_map(|o| o.strip_prefix("method=")).and_then(|m| m.split('|').next()).unwrap_or("GET");
            let hit = pages.iter().any(|p| kinds.iter().any(|k| Request::new(&url, p, k, method).is_ok_and(|r| { let v = e.check_network_request(&r); v.filter.is_some() || v.rewritten_url.is_some() || e.get_csp_directives(&r).is_some() })))
                || has(&["generichide", "ghide"]) && [&url, &page].iter().any(|u| e.url_cosmetic_resources(u).generichide) || l.contains("redirect-rule") || l.starts_with("@@") && l.contains("csp");
            if !hit { dead.push_str(&format!("{l}\t{url}\t{page}\n")); }
        }
        eprintln!("NEVER rules={n} unmatched={}", dead.lines().count()); std::fs::write(out, dead).unwrap();
    }
    #[test] #[ignore] fn verdict_dump() {
        let (Ok(rules), Ok(sample), Ok(out)) = (std::env::var("RAIJIN_RULES"), std::env::var("RAIJIN_SAMPLE"), std::env::var("RAIJIN_OUT")) else { return };
        let e0 = engine(&std::fs::read_to_string(rules).unwrap());
        let e = if std::env::var_os("RAIJIN_OWNED").is_some() { let b = bundle(&e0); drop(e0); engine_from_owned_bundle(b).unwrap() } else { e0 };
        let mut s = String::new(); let (mut n, mut blocked) = (0, 0);
        for l in std::fs::read_to_string(sample).unwrap().lines() { let f: Vec<&str> = l.split('\t').collect(); if f.len() < 3 { continue; } n += 1;
            let v = Request::new(f[0], f[1], f[2], "GET").map(|r| { let x = e.core.check_network_request(&r); format!("{}\t{}", x.should_block() as u8, x.redirect.unwrap_or_default().len()) }).unwrap_or_else(|_| "err".into());
            if v.starts_with('1') { blocked += 1; } s.push_str(&v); s.push('\n'); }
        std::fs::write(out, s).unwrap(); eprintln!("VERDICTS rows={n} blocked={blocked}");
    }
}
