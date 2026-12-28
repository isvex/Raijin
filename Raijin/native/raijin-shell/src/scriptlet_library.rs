// uBlock Origin's scriptlet library (GPL-3.0-or-later, extracted from a uBlock Origin Lite package by tools/development/Build-ScriptletLibrary.ps1), the same model uBOL uses: the scriptlet
// FUNCTIONS are code shipped with the browser, and a filter list supplies only DATA arguments for them. A page whose host has scriptlet rules receives one script that contains
// exactly the functions those rules name (plus their helper dependencies) and the calls with their arguments; any other host receives nothing and pays nothing. Scriptlets that uBO marks as
// requiring trust (they act on page internals) are accepted only from uBO-hosted lists (see `publisher::combine_trusted`). See ADR 0033.
use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

const TEXT: &str = include_str!("../assets/scriptlet-library.txt");

pub struct Entry { pub name: String, pub fn_name: String, pub trust: bool, pub deps: Vec<String>, pub code: &'static str } // the code stays in the program file, no copy
pub struct Library { entries: Vec<Entry>, by_name: HashMap<String, usize> }

// Names whose job Raijin already does natively and more strictly; a list line naming them is not run as a scriptlet.
const NATIVE: [&str; 1] = ["prevent-window-open.js"]; // every window.open is handled by `website_popups.rs`

pub fn library() -> &'static Library {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    LIBRARY.get_or_init(|| Library::parse(TEXT))
}

impl Library {
    fn parse(text: &'static str) -> Library {
        let (mut entries, mut by_name) = (Vec::new(), HashMap::new());
        for record in text.split("@@RECORD\n").skip(1) {
            let Some((head, code)) = record.split_once("\ncode:\n") else { continue };
            let (mut name, mut fn_name, mut trust, mut aliases, mut deps) = (String::new(), String::new(), false, Vec::new(), Vec::new());
            for line in head.lines() {
                let Some((k, v)) = line.split_once(": ").or_else(|| line.strip_suffix(':').map(|k| (k, ""))) else { continue };
                match k { "name" => name = v.to_string(), "fn" => fn_name = v.to_string(), "trust" => trust = v == "true",
                    "aliases" => aliases = v.split_whitespace().map(str::to_string).collect(), "deps" => deps = v.split_whitespace().map(str::to_string).collect(), _ => {} }
            }
            if name.is_empty() || fn_name.is_empty() { continue; }
            let index = entries.len();
            by_name.insert(name.clone(), index);
            for alias in aliases { by_name.entry(alias).or_insert(index); }
            entries.push(Entry { name, fn_name, trust, deps, code: code.trim_end_matches('\n') });
        }
        Library { entries, by_name }
    }
    // A scriptlet by the token a list uses: `name`, `name.js` or an alias (`acs`, `nowoif`...); helper functions (`*.fn`) are never addressable from a list.
    pub fn resolve(&self, token: &str) -> Option<&Entry> {
        if token.is_empty() || token.len() > 64 || !token.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b)) { return None; }
        let with_js = if token.ends_with(".js") { token.to_string() } else { format!("{token}.js") };
        let entry = &self.entries[*self.by_name.get(&with_js)?];
        (!entry.name.ends_with(".fn") && !NATIVE.contains(&entry.name.as_str())).then_some(entry)
    }
    // The page script for a set of calls: `scriptletGlobals` (what the library expects), the named functions with their dependencies, then each call in a try block.
    pub fn compose(&self, calls: &[(&str, Vec<String>)]) -> String {
        let mut need: BTreeSet<usize> = BTreeSet::new(); let mut queue: Vec<usize> = Vec::new();
        for (name, _) in calls { if let Some(&i) = self.by_name.get(*name) { queue.push(i); } }
        while let Some(i) = queue.pop() {
            if !need.insert(i) { continue; }
            for dep in &self.entries[i].deps { if let Some(&d) = self.by_name.get(dep.as_str()) { queue.push(d); } }
        }
        let mut out = String::from("(function(){\nconst scriptletGlobals={};\nscriptletGlobals.origins=(()=>{const l=document.location;const o=[l.origin];if(l.ancestorOrigins&&l.ancestorOrigins.length){const t=l.ancestorOrigins[l.ancestorOrigins.length-1];if(t!=='null')o.push(t);}const r=[];for(let i=0;i<o.length;i++){const s=o[i];const b=s.indexOf('://')+3;if(b===2)continue;const e=s.indexOf(':',b);const h=s.slice(b,e>0?e:undefined);if(!h)continue;const hns=[h];for(let p=0;;){p=h.indexOf('.',p)+1;if(p===0)break;hns.push(h.slice(p));}hns.push('*');r.push({hns,ens:[],i});}return r;})();\n");
        for &i in &need { out.push_str(self.entries[i].code); out.push_str("\n\n"); }
        out.push_str("const calls=[");
        for (n, (name, args)) in calls.iter().enumerate() {
            let Some(&i) = self.by_name.get(*name) else { continue };
            if n > 0 { out.push(','); }
            out.push('['); out.push_str(&self.entries[i].fn_name); out.push_str(",[");
            for (k, a) in args.iter().enumerate() { if k > 0 { out.push(','); } out.push_str(&crate::documents::quote(a)); }
            out.push_str("]]");
        }
        out.push_str("];\nfor(const [fn,args] of calls){try{fn(...args);}catch(e){}}\n})();");
        out
    }
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn the_embedded_library_loads_and_resolves_names_aliases_and_js_suffixes() {
        let lib = library();
        assert!(lib.entries.len() > 120, "{}", lib.entries.len());
        for token in ["json-edit", "json-edit.js", "trusted-replace-argument", "set-attr", "xml-prune", "abort-current-script", "acs", "acs.js"] { assert!(lib.resolve(token).is_some(), "{token}"); }
        assert!(lib.resolve("trusted-replace-argument").unwrap().trust && !lib.resolve("set-attr").unwrap().trust);
        assert!(lib.resolve("safe-self.fn").is_none() && lib.resolve("nowoif").is_none() && lib.resolve("no-such-scriptlet").is_none() && lib.resolve("a b").is_none() && lib.resolve("").is_none());
    }
    #[test] fn composed_code_carries_only_the_named_functions_and_their_dependencies() {
        let lib = library();
        let set_attr = lib.resolve("set-attr").unwrap().name.clone();
        let code = lib.compose(&[(set_attr.as_str(), vec!["a.b".into(), "data-x".into(), "1".into()])]);
        assert!(code.contains("function setAttr(") && code.contains("function safeSelf(") && !code.contains("function jsonEdit("), "{}", &code[..code.len().min(300)]);
        assert!(code.contains("[setAttr,[\"a.b\",\"data-x\",\"1\"]]") && code.starts_with("(function(){") && code.ends_with("})();"));
        assert!(code.len() < 60_000, "{}", code.len());
    }
}
// Opt-in: writes the composed script for `RAIJIN_LIBCALL` ("name<TAB>arg<TAB>arg...") to RAIJIN_OUT, with call errors reported on `window.__libErr` (debugging aid).
#[cfg(test)] mod dump {
    #[test] #[ignore] fn dump_composed_code() {
        let (Ok(call), Ok(out)) = (std::env::var("RAIJIN_LIBCALL"), std::env::var("RAIJIN_OUT")) else { return };
        let mut parts = call.split('\t').map(str::to_string); let name = parts.next().unwrap(); let args: Vec<String> = parts.collect();
        let lib = super::library(); let entry = lib.resolve(&name).expect("scriptlet"); let code = lib.compose(&[(entry.name.as_str(), args)]);
        std::fs::write(out, code.replace("catch(e){}", "catch(e){window.__libErr=String(e&&e.stack||e);}")).unwrap();
    }
}
