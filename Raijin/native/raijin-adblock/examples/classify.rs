//! Development tool (not shipped): the benchmark's uniform reference classifier. Labels each recorded request with the union of public
//! filter lists, so every browser's requests are judged by the same rules (separates list coverage from engine/browser integration).
//! usage: classify <explain:0|1> <input.tsv> <out.tsv> <list1.txt> [list2.txt ...]
//! input line: url \t source_url \t request_type (document|sub_frame|script|stylesheet|image|media|font|xhr|ping|websocket|other)
//! output line: 0|1 [\t matching filter text when explain=1]
use adblock::{Engine, lists::{FilterSet, ParseOptions}, request::Request};
use std::io::Write;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 5 { eprintln!("usage: classify <explain 0|1> <in.tsv> <out.tsv> <list>..."); std::process::exit(2); }
    let explain = a[1] == "1";
    let mut set = FilterSet::new(explain);
    for path in &a[4..] { let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}")); set.add_filter_list(text, ParseOptions::default()); }
    let engine = Engine::new_with_filter_set(set);
    let input = std::fs::read_to_string(&a[2]).unwrap();
    let mut out = std::io::BufWriter::new(std::fs::File::create(&a[3]).unwrap());
    for line in input.lines() {
        let mut f = line.split('\t'); let (url, source, kind) = (f.next().unwrap_or(""), f.next().unwrap_or(""), f.next().unwrap_or("other"));
        match Request::new(url, source, kind, "GET") {
            Ok(r) => { let res = engine.check_network_request(&r); let block = res.should_block();
                if explain { writeln!(out, "{}\t{}", u8::from(block), format!("{:?}", res.filter)).unwrap(); } else { writeln!(out, "{}", u8::from(block)).unwrap(); } }
            Err(_) => { writeln!(out, "0").unwrap(); }
        }
    }
}
