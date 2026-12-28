// The stock navigation-error page (refused connection, unknown host, timeout...) is served by the WebView2 runtime in Edge's
// design. When a main-frame navigation fails, Raijin lays its own page over it (owner, 2026-12-07: "make Raijin its own"): a
// cloud-and-bolt mark, a plain message for the error, Try again and Details, in the current theme. The stock document stays
// underneath (hidden), so the session-history entry stays the failed address and Back, Forward, F5 (retry), history, saved
// sessions and the address bar are untouched; Try again presses the stock page's own reload button (falling back to a reload).
// The script runs only inside the error document (location.protocol is chrome-error:), never on a page a site served (a 404
// body is such a page), is idempotent, and uses no network or remote code. Any "Microsoft Edge" text and proxy/firewall advice
// left in the hidden stock page is still removed. Renderer-crash pages are not covered (the shell reports those itself).
use crate::{app, webview::{self, call, handler, wide, Event, Obj}};

const SCRIPT: &str = r##"(function(){
 if(location.protocol!=='chrome-error:')return 'skip';
 var HOST=@HOST@,COLORS=@COLORS@;
 function scrub(){
  var edits=0,b=document.body;if(!b)return 0;
  var all=b.getElementsByTagName('*');
  for(var i=all.length-1;i>=0;i--){var e=all[i];
   if(e.children.length===0&&(e.textContent||'').trim()==='Microsoft Edge'){
    var t=e;while(t.parentElement&&t.parentElement!==b&&(t.parentElement.textContent||'').trim()==='Microsoft Edge')t=t.parentElement;
    t.textContent='Raijin';edits++;}}
  var li=document.getElementsByTagName('li');
  for(var j=li.length-1;j>=0;j--){if(/proxy|firewall/i.test(li[j].textContent||'')){li[j].parentNode.removeChild(li[j]);edits++;}}
  return edits;}
 function code(){var m=/\b(?:ERR|INET_E|DNS_PROBE)_[A-Z_]+\b/.exec((document.body&&document.body.textContent)||'');return m?m[0]:'';}
 function words(c,h){
  if(/NAME_NOT_RESOLVED|NAME_RESOLUTION|DNS_PROBE|INET_E_RESOURCE_NOT_FOUND/.test(c))return ['Raijin couldn\u2019t find '+h,'Check the address for typos, or search for the site instead.'];
  if(/INTERNET_DISCONNECTED/.test(c))return ['You\u2019re offline','Check your network connection, then try again.'];
  if(/TIMED_OUT/.test(c))return ['Raijin couldn\u2019t reach '+h,'The site took too long to answer. Check your connection, then try again.'];
  if(/CONNECTION_REFUSED/.test(c))return [h+' refused to connect','The site may be down or not accepting connections right now.'];
  if(/CONNECTION_(RESET|CLOSED|ABORTED)|EMPTY_RESPONSE/.test(c))return ['The connection to '+h+' was interrupted','Try again in a moment.'];
  return ['Raijin couldn\u2019t reach '+h,'Something went wrong opening this page. Check your connection, then try again.'];}
 function el(tag,cls,text){var e=document.createElement(tag);if(cls)e.className=cls;if(text)e.textContent=text;return e;}
 function build(){
  if(!document.body||document.getElementById('raijin-error'))return 0;
  var c=code();if(!c)return 0; // no error code: not a failed load (the empty page under a site's sign-in box), leave it
  var h=HOST||'this site',w=words(c,h);
  var css='body>*:not(#raijin-error){display:none!important}html,body{margin:0;height:100%;background:'+COLORS.bg+'!important;color:'+COLORS.fg+'!important}'+
   '#raijin-error{position:fixed;inset:0;display:flex;flex-direction:column;align-items:center;justify-content:center;padding:0 32px 60px;box-sizing:border-box;font:15px "Segoe UI Variable Text","Segoe UI",sans-serif;text-align:center}'+
   '#raijin-error .art{margin-bottom:14px;animation:rj-in .35s ease-out both}#raijin-error .art svg{display:block}@keyframes rj-in{from{opacity:0;transform:translateY(6px)}to{opacity:1;transform:none}}@media (prefers-reduced-motion:reduce){#raijin-error .art{animation:none}}#raijin-error h1{font:600 26px "Segoe UI Variable Display","Segoe UI",sans-serif;margin:0 0 10px;max-width:640px;overflow-wrap:anywhere;color:'+COLORS.fg+'!important;background:none!important}'+
   '#raijin-error p{margin:0 0 26px;color:'+COLORS.muted+'!important;max-width:520px;text-wrap:balance}#raijin-error .row{display:flex;gap:10px}'+
   '#raijin-error button{font:600 14px "Segoe UI",sans-serif;height:36px;padding:0 20px;border-radius:18px;cursor:pointer;border:1px solid '+COLORS.accent+';background:transparent;color:'+COLORS.accent+'}'+
   '#raijin-error button.main{background:'+COLORS.accent+';color:'+COLORS.bg+'}#raijin-error button:focus-visible{outline:2px solid '+COLORS.accent+';outline-offset:3px}'+
   '#raijin-error .details{display:none;margin-top:22px;color:'+COLORS.muted+';font:13px Consolas,"Cascadia Mono",monospace}#raijin-error.open .details{display:block}';
  var st=document.createElement('style');st.id='raijin-error-style';st.textContent=css;(document.head||document.documentElement).appendChild(st);
  var root=el('div');root.id='raijin-error';root.setAttribute('role','main');
  var art=el('div','art');art.setAttribute('aria-hidden','true');art.innerHTML='<svg viewBox="0 0 120 100" width="132" height="110"><defs><radialGradient id="rjg"><stop offset="0" stop-color="'+COLORS.accent+'" stop-opacity=".32"/><stop offset="1" stop-color="'+COLORS.accent+'" stop-opacity="0"/></radialGradient><linearGradient id="rjc" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="'+COLORS.accent+'" stop-opacity=".26"/><stop offset="1" stop-color="'+COLORS.accent+'" stop-opacity=".05"/></linearGradient><linearGradient id="rjb" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#FFE680"/><stop offset="1" stop-color="#F5A623"/></linearGradient></defs><circle cx="60" cy="50" r="50" fill="url(#rjg)"/><path transform="translate(5.5 -6) scale(4.5)" d="M7.5 18.5h9.5a4 4 0 0 0 .6-7.95A5.5 5.5 0 0 0 7 9.6a4.5 4.5 0 0 0 .5 8.9Z" fill="url(#rjc)" stroke="'+COLORS.accent+'" stroke-width="2.6" stroke-linejoin="round" vector-effect="non-scaling-stroke"/><path d="M65 34 51 56h10l-5 19 16-23H61l6-18Z" fill="url(#rjb)" stroke="'+COLORS.bg+'" stroke-width="2" stroke-linejoin="round"/><path d="M38 84l-2.5 6M84 84l-2.5 6M47 88l-1.5 4" stroke="'+COLORS.accent+'" stroke-opacity=".45" stroke-width="2.6" stroke-linecap="round" fill="none"/></svg>';root.appendChild(art);
  root.appendChild(el('h1','',w[0]));root.appendChild(el('p','',w[1]));
  var row=el('div','row'),again=el('button','main','Try again'),more=el('button','','Details');again.type=more.type='button';
  var stock=null,bs=document.querySelectorAll('button');for(var i=0;i<bs.length;i++){if(/^\s*(refresh|reload|try again)\s*$/i.test(bs[i].textContent||'')){stock=bs[i];break;}}
  again.addEventListener('click',function(){if(stock)stock.click();else location.reload();});
  more.setAttribute('aria-expanded','false');more.addEventListener('click',function(){var o=root.classList.toggle('open');more.setAttribute('aria-expanded',o?'true':'false');});
  row.appendChild(again);row.appendChild(more);root.appendChild(row);
  root.appendChild(el('div','details',(c||'Unknown error')+(HOST?' \u00B7 '+HOST:'')));
  document.body.appendChild(root);return 1;}
 var n=scrub(),made=build();
 if(document.readyState!=='complete')window.addEventListener('load',function(){scrub();build();});
 setTimeout(function(){scrub();build();},300);
 var brand=0,proxy=0,all=document.body?document.body.getElementsByTagName('*'):[];
 for(var i=0;i<all.length;i++){if(all[i].children.length===0&&(all[i].textContent||'').trim()==='Microsoft Edge')brand++;if(all[i].tagName==='LI'&&/proxy|firewall/i.test(all[i].textContent||''))proxy++;}
 return 'edits:'+n+';brand:'+brand+';proxy:'+proxy+';raijin:'+(document.getElementById('raijin-error')?1:0)+';code:'+code();
})()"##;

// A JavaScript string literal for any text: quotes, backslashes, angle brackets and non-ASCII escaped.
fn js_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() { match c { '"' | '\\' => { out.push('\\'); out.push(c); } ' '..='~' if c != '<' && c != '>' => out.push(c), _ => { let mut b = [0u16; 2]; for u in c.encode_utf16(&mut b) { out.push_str(&format!("\\u{:04X}", u)); } } } }
    out.push('"'); out
}

// The host shown on the page: only for web addresses, never anything a site could inject markup into (it is set as text anyway).
fn host_of(url: &str) -> String {
    let rest = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or("");
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    host.rsplit('@').next().unwrap_or("").chars().take(120).collect()
}

fn script(url: &str) -> String {
    let c = |key: &str| crate::theme::css().into_iter().find(|(k, _)| *k == key).map(|(_, v)| v).unwrap_or_default();
    let colors = format!("{{bg:{},fg:{},muted:{},accent:{},bolt:\"#F5C518\"}}", js_string(&c("{CBG}")), js_string(&c("{CFG}")), js_string(&c("{CMUTED}")), js_string(&c("{CACCENT}")));
    SCRIPT.replace("@HOST@", &js_string(&host_of(url))).replace("@COLORS@", &colors)
}

static mut LAST: String = String::new();

pub unsafe fn patch(index: usize) {
    unsafe {
        let Some(t) = app().tabs.get(index) else { return };
        if t.core.is_null() { return; }
        let h = handler(Event::ErrorPage, t.id);
        call!(t.core, 29, fn(*const u16, *mut webview::Handler), wide(&script(&t.url)).as_ptr(), h); // ExecuteScript
        webview::release(h as Obj);
    }
}

pub unsafe fn answered(_tab: u64, hr: i32, result: Obj) {
    unsafe {
        let text = if hr < 0 || result.is_null() { format!("error:{hr:#x}") } else {
            let p = result as *const u16; let mut n = 0; while n < 200 && *p.add(n) != 0 { n += 1; }
            String::from_utf16_lossy(std::slice::from_raw_parts(p, n))
        };
        *(&raw mut LAST) = text;
    }
}

/// Last script answer (test channel only).
pub fn snapshot() -> String { unsafe { (*(&raw const LAST)).clone() } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_and_strings_are_safe() {
        assert_eq!(host_of("http://127.0.0.1:8080/x?y"), "127.0.0.1:8080");
        assert_eq!(host_of("https://user:pw@example.com/"), "example.com");
        assert_eq!(host_of("file:///C:/x"), "");
        assert_eq!(js_string("a\"b\\c</script>é"), "\"a\\\"b\\\\c\\u003C/script\\u003E\\u00E9\"");
        assert!(SCRIPT.contains("@HOST@") && SCRIPT.contains("@COLORS@"));
    }
}
