// On-device translation files (WPF Services/TranslationModels): Mozilla's Bergamot engine and language models, the
// files Firefox downloads. Nothing is bundled: the engine (~5 MB) and each language direction (~20-40 MB) download on
// first use, after the person agrees, from Mozilla's Remote Settings, and a file is kept only when its size and SHA-256
// match Mozilla's record. Files are stored under their SHA-256 name in <data>\Translations; a local list records which
// directions are installed so later use needs no network. Page text never leaves the PC.
use crate::{json::{self, Value}, net};
use std::path::{Path, PathBuf};

pub const CATALOG_HOST: &str = "firefox.settings.services.mozilla.com";
pub const ATTACHMENT_HOST: &str = "firefox-settings-attachments.cdn.mozilla.net";
pub const ENGINE_MAJOR: u64 = 3; // The vendored loader (bergamot-translator v0.6.0) matches engine builds 3.x.
const MAX_FILE: u64 = 96 * 1024 * 1024;
const MAX_CATALOG: u64 = 16 * 1024 * 1024;
const MANIFEST: &str = "installed.v1";

#[derive(Clone, Debug, PartialEq)]
pub struct File { pub kind: String, pub name: String, pub hash: String, pub size: u64, pub location: String }
#[derive(Clone, Debug, PartialEq)]
pub struct Pair { pub from: String, pub to: String, pub version: String, pub files: Vec<File> }

// Owned loopback fixtures may stand in for Mozilla's two hosts only in test mode.
fn bases() -> (String, String) {
    if net::loopback_tests() && let Ok(b) = std::env::var("RAIJIN_TEST_TRANSLATION_BASE") && b.starts_with("http://127.0.0.1:") {
        return (format!("{b}/catalog/"), format!("{b}/files/"));
    }
    (format!("https://{CATALOG_HOST}/v1/buckets/main/collections/"), format!("https://{ATTACHMENT_HOST}/"))
}
fn fetch_text(url: &str) -> Result<String, String> {
    let mut body = Vec::new();
    net::get(url, &[CATALOG_HOST], MAX_CATALOG, None, &mut |c| { body.extend_from_slice(c); Ok(()) })?;
    String::from_utf8(body).map_err(|_| "Mozilla's file list was not readable.".into())
}
pub(crate) fn records(text: &str) -> Result<Vec<Value>, String> {
    if let Some(Value::Obj(fields)) = json::parse_limited(text, MAX_CATALOG as usize, 2_000_000)
        && let Some((_, Value::Arr(records))) = fields.into_iter().find(|(key, _)| key == "data")
    {
        return Ok(records);
    }
    Err("Mozilla's file list was not readable.".into())
}
pub struct Catalog { models: Vec<Value>, engines: Vec<Value> }
impl Catalog {
    pub fn fetch() -> Result<Self, String> { let (c, _) = bases(); Ok(Self { models: records(&fetch_text(&format!("{c}translations-models/records"))?)?, engines: records(&fetch_text(&format!("{c}translations-wasm/records"))?)? }) }
    #[cfg(test)] pub fn from_text(models: &str, engines: &str) -> Result<Self, String> { Ok(Self { models: records(models)?, engines: records(engines)? }) }
    pub fn engine(&self) -> Result<File, String> {
        self.engines.iter().filter(|r| text(r, "name") == "bergamot-translator" && release_desktop(r) && version(&text(r, "version")).0 == ENGINE_MAJOR)
            .max_by_key(|r| version(&text(r, "version"))).map(to_file).ok_or("No compatible translation engine is published.")?
    }
    // Fixture check for the catalog's English pivot directions.
    #[cfg(test)] fn languages(&self) -> (Vec<String>, Vec<String>) {
        let usable: Vec<&Value> = self.models.iter().filter(|r| release_desktop(r)).collect();
        let mut from: Vec<String> = usable.iter().filter(|r| text(r, "toLang") == "en").map(|r| text(r, "fromLang")).chain(Some("en".into())).collect();
        let mut to: Vec<String> = usable.iter().filter(|r| text(r, "fromLang") == "en").map(|r| text(r, "toLang")).chain(Some("en".into())).collect();
        for l in [&mut from, &mut to] { l.sort(); l.dedup(); }
        (from, to)
    }
    pub fn pairs(&self, from: &str, to: &str) -> Result<Vec<Pair>, String> {
        if from == to { return Ok(Vec::new()); }
        if let Some(p) = self.pair(from, to)? { return Ok(vec![p]); }
        if from != "en" && to != "en" && let (Some(a), Some(b)) = (self.pair(from, "en")?, self.pair("en", to)?) { return Ok(vec![a, b]); }
        Err(format!("Translation from {from} to {to} is not available."))
    }
    fn pair(&self, from: &str, to: &str) -> Result<Option<Pair>, String> {
        let records: Vec<&Value> = self.models.iter().filter(|r| text(r, "fromLang") == from && text(r, "toLang") == to && release_desktop(r) && version(&text(r, "version")).0 <= 2).collect();
        let mut versions: Vec<String> = records.iter().map(|r| text(r, "version")).collect(); versions.sort_by_key(|v| std::cmp::Reverse(version(v))); versions.dedup();
        for v in versions {
            let files = records.iter().filter(|r| text(r, "version") == v).map(|r| to_file(r)).collect::<Result<Vec<_>, _>>()?;
            let has = |k: &str| files.iter().any(|f| f.kind == k);
            if has("model") && (has("vocab") || has("srcvocab") && has("trgvocab")) {
                let mut keep: Vec<File> = Vec::new();
                for f in files { if ["model", "lex", "vocab", "srcvocab", "trgvocab"].contains(&f.kind.as_str()) && !keep.iter().any(|k| k.kind == f.kind) { keep.push(f); } }
                return Ok(Some(Pair { from: from.into(), to: to.into(), version: v, files: keep }));
            }
        }
        Ok(None)
    }
}
fn text(r: &Value, k: &str) -> String { r.get(k).and_then(|v| v.str()).unwrap_or("").to_string() }
// Desktop release records only: no pre-release versions and no Android/Nightly/Beta-only filters.
fn release_desktop(r: &Value) -> bool {
    let v = text(r, "version"); let f = text(r, "filter_expression");
    !v.is_empty() && !v.chars().any(|c| c.is_alphabetic()) && (f.is_empty() || f == "env.appinfo.OS != 'Android' || env.channel != 'release'")
}
fn version(v: &str) -> (u64, u64, u64, u64) { let mut p = v.split('.').map(|x| x.parse::<u64>().unwrap_or(0)); (p.next().unwrap_or(0), p.next().unwrap_or(0), p.next().unwrap_or(0), p.next().unwrap_or(0)) }
fn to_file(r: &Value) -> Result<File, String> {
    let a = r.get("attachment").ok_or("Unexpected translation file record.")?;
    let (hash, location) = (text(a, "hash").to_lowercase(), text(a, "location"));
    let size = a.get("size").and_then(|s| s.num()).filter(|s| *s > 0.0 && s.fract() == 0.0).map(|s| s as u64).unwrap_or(0);
    if !valid(&hash, size) || location.is_empty() || location.len() > 300 || location.contains("..") || location.starts_with('/') || !location.chars().all(|c| c.is_ascii_alphanumeric() || "/-_.".contains(c)) {
        return Err("Unexpected translation file record.".into());
    }
    let name = text(r, "name"); if name.len() > 200 || name.chars().any(|c| c.is_control() || "\\/:\t|".contains(c)) { return Err("Unexpected translation file record.".into()); }
    Ok(File { kind: text(r, "fileType"), name, hash, size, location })
}
fn valid(hash: &str, size: u64) -> bool { hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()) && size > 0 && size <= MAX_FILE }

pub struct Store { pub folder: PathBuf }
impl Store {
    pub fn new(data: &Path) -> Self { Self { folder: data.join("Translations") } }
    pub fn local_path(&self, f: &File) -> PathBuf {
        let ext = Path::new(&f.name).extension().and_then(|e| e.to_str()).filter(|e| e.len() <= 12 && e.chars().all(|c| c.is_ascii_alphanumeric())).map(|e| format!(".{}", e.to_lowercase())).unwrap_or_default();
        self.folder.join(format!("{}{ext}", f.hash))
    }
    fn plain(p: &Path) -> bool { std::fs::symlink_metadata(p).is_ok_and(|m| { use std::os::windows::fs::MetadataExt; m.is_file() && m.file_attributes() & 0x400 == 0 }) }
    pub fn is_stored(&self, f: &File) -> bool { self.present(f) && net::sha256_file(&self.local_path(f)).is_ok_and(|(n, h)| n == f.size && h == f.hash) }
    // The file is there with its size; its fingerprint is only checked by `is_stored`, which reads all of it.
    fn present(&self, f: &File) -> bool {
        if !valid(&f.hash, f.size) || !Self::plain(&self.local_path(f)) || std::fs::symlink_metadata(&self.folder).is_ok_and(|m| { use std::os::windows::fs::MetadataExt; m.file_attributes() & 0x400 != 0 }) { return false; }
        std::fs::metadata(self.local_path(f)).is_ok_and(|m| m.len() == f.size)
    }
    fn stored(&self) -> Vec<PathBuf> {
        std::fs::read_dir(&self.folder).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit())) && Self::plain(p)).collect()).unwrap_or_default()
    }
    pub fn stored_bytes(&self) -> u64 { self.stored().iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum() }
    pub fn remove_all(&self) -> u64 {
        let mut freed = 0; for p in self.stored() { if let Ok(m) = std::fs::metadata(&p) && std::fs::remove_file(&p).is_ok() { freed += m.len(); } }
        let _ = std::fs::remove_file(self.folder.join(MANIFEST)); freed
    }
    // Downloads what is missing (sizes and fingerprints checked); progress gets (done, total) bytes.
    pub fn ensure(&self, files: &[File], progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
        std::fs::create_dir_all(&self.folder).map_err(|_| "The translation folder could not be created.")?;
        let (_, base) = bases();
        let mut missing: Vec<&File> = files.iter().filter(|f| !self.is_stored(f)).collect(); missing.dedup_by(|a, b| a.hash == b.hash);
        let total: u64 = missing.iter().map(|f| f.size).sum(); let mut done = 0;
        progress(0, total);
        for f in missing {
            net::fetch_verified(&format!("{base}{}", f.location), &[ATTACHMENT_HOST], &self.local_path(f), f.size, &f.hash, &mut |n| progress(done + n, total))?;
            done += f.size;
        }
        Ok(())
    }
    // installed.v1: "from>to" lines, each followed by its engine and model files (kind|name|hash|size|location).
    fn read_manifest(&self) -> Vec<(String, File, Vec<Pair>)> {
        let Ok(t) = std::fs::read_to_string(self.folder.join(MANIFEST)) else { return Vec::new() };
        if t.len() > 1 << 20 { return Vec::new(); }
        let mut out = Vec::new();
        for line in t.lines() {
            let mut parts = line.split('\t');
            let (Some(key), Some(engine)) = (parts.next(), parts.next().and_then(file_of)) else { continue };
            let mut pairs: Vec<Pair> = Vec::new();
            for p in parts { let Some((head, files)) = p.split_once('=') else { continue }; let mut h = head.split('|'); let (Some(f), Some(t), Some(v)) = (h.next(), h.next(), h.next()) else { continue };
                pairs.push(Pair { from: f.into(), to: t.into(), version: v.into(), files: files.split(';').filter_map(file_of).collect() }); }
            out.push((key.to_string(), engine, pairs));
        }
        out
    }
    /// This direction was downloaded before (the files are there; `try_local` also checks what is in them, on a worker thread).
    pub fn installed(&self, from: &str, to: &str) -> bool {
        self.read_manifest().iter().any(|(k, engine, pairs)| *k == format!("{from}>{to}") && !pairs.is_empty() && pairs.iter().flat_map(|p| &p.files).chain(Some(engine)).all(|f| self.present(f)))
    }
    pub fn try_local(&self, from: &str, to: &str) -> Option<(Vec<Pair>, File)> {
        let (_, engine, pairs) = self.read_manifest().into_iter().find(|(k, _, _)| *k == format!("{from}>{to}"))?;
        if pairs.is_empty() { return None; }
        let all = pairs.iter().flat_map(|p| p.files.iter()).chain(Some(&engine));
        let ok = all.clone().all(|f| self.is_stored(f));
        ok.then_some((pairs, engine))
    }
    pub fn remember(&self, from: &str, to: &str, pairs: &[Pair], engine: &File) -> Result<(), String> {
        let key = format!("{from}>{to}");
        let mut lines: Vec<String> = self.read_manifest().into_iter().filter(|(k, _, _)| *k != key).map(|(k, e, p)| line_of(&k, &e, &p)).collect();
        lines.push(line_of(&key, engine, pairs));
        let tmp = self.folder.join("installed.tmp");
        std::fs::write(&tmp, lines.join("\n") + "\n").and_then(|_| std::fs::rename(&tmp, self.folder.join(MANIFEST))).map_err(|_| "The installed-language list could not be saved.".into())
    }
}
pub(crate) fn file_of(s: &str) -> Option<File> {
    let mut p = s.split('|'); let f = File { kind: p.next()?.into(), name: p.next()?.into(), hash: p.next()?.into(), size: p.next()?.parse().ok()?, location: p.next()?.into() };
    valid(&f.hash, f.size).then_some(f)
}
fn line_of(key: &str, engine: &File, pairs: &[Pair]) -> String {
    let f = |x: &File| format!("{}|{}|{}|{}|{}", x.kind, x.name, x.hash, x.size, x.location);
    let mut s = format!("{key}\t{}", f(engine));
    for p in pairs { s.push_str(&format!("\t{}|{}|{}={}", p.from, p.to, p.version, p.files.iter().map(f).collect::<Vec<_>>().join(";"))); }
    s
}

#[cfg(test)] mod tests {
    use super::*;
    fn rec(kind: &str, from: &str, to: &str, version: &str, hash: char, filter: &str) -> String {
        format!(r#"{{"name":"{kind}.{from}{to}.bin","fileType":"{kind}","fromLang":"{from}","toLang":"{to}","version":"{version}","filter_expression":"{filter}","attachment":{{"hash":"{}","size":100,"location":"main-workspace/translations-models/{from}{to}-{kind}.bin"}}}}"#, hash.to_string().repeat(64))
    }
    #[test] fn picks_release_pairs_pivots_and_engine() {
        let models = format!(r#"{{"data":[{},{},{},{},{},{},{}]}}"#, rec("model", "de", "en", "1.0", 'a', ""), rec("vocab", "de", "en", "1.0", 'b', ""), rec("model", "en", "fr", "2.1", 'c', ""), rec("srcvocab", "en", "fr", "2.1", 'd', ""), rec("trgvocab", "en", "fr", "2.1", 'e', ""),
            rec("model", "en", "fr", "3.0a1", 'f', ""), rec("model", "es", "en", "1.0", '1', "env.channel == 'nightly'"));
        let engines = r#"{"data":[{"name":"bergamot-translator","version":"3.4","attachment":{"hash":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","size":5000,"location":"main-workspace/translations-wasm/x.wasm"}},{"name":"bergamot-translator","version":"4.0","attachment":{"hash":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","size":5000,"location":"main-workspace/translations-wasm/y.wasm"}}]}"#;
        let c = Catalog::from_text(&models, engines).unwrap();
        assert_eq!(c.engine().unwrap().hash, "a".repeat(64));
        let (from, to) = c.languages(); assert_eq!(from, ["de", "en"]); assert_eq!(to, ["en", "fr"]);
        let direct = c.pairs("en", "fr").unwrap(); assert_eq!((direct.len(), direct[0].version.as_str(), direct[0].files.len()), (1, "2.1", 3));
        let pivot = c.pairs("de", "fr").unwrap(); assert_eq!(pivot.iter().map(|p| format!("{}>{}", p.from, p.to)).collect::<Vec<_>>(), ["de>en", "en>fr"]);
        assert!(c.pairs("es", "en").is_err() && c.pairs("en", "en").unwrap().is_empty());
        let bad = format!(r#"{{"data":[{}]}}"#, rec("model", "de", "en", "1.0", 'a', "").replace("main-workspace", "../evil"));
        assert!(Catalog::from_text(&bad, engines).unwrap().pairs("de", "en").is_err());
    }
    #[test] fn store_verifies_files_and_remembers_directions() {
        let root = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap()).join("RaijinDevTests").join(format!("native-translation-unit-{}", std::process::id()));
        let store = Store::new(&root); std::fs::create_dir_all(&store.folder).unwrap();
        let bytes = b"model bytes";
        let mut h = net::Sha256::new().unwrap(); h.update(bytes).unwrap(); let hash = h.hex().unwrap();
        let f = File { kind: "model".into(), name: "model.deen.intgemm8.bin".into(), hash: hash.clone(), size: bytes.len() as u64, location: "a/b.bin".into() };
        assert!(!store.is_stored(&f)); std::fs::write(store.local_path(&f), bytes).unwrap(); assert!(store.is_stored(&f));
        assert!(store.local_path(&f).to_string_lossy().ends_with(&format!("{hash}.bin")));
        let pairs = vec![Pair { from: "de".into(), to: "en".into(), version: "1.0".into(), files: vec![f.clone()] }];
        store.remember("de", "en", &pairs, &f).unwrap(); assert_eq!(store.try_local("de", "en").unwrap().0, pairs);
        std::fs::write(store.local_path(&f), b"tampered!!!").unwrap(); assert!(store.try_local("de", "en").is_none() && store.installed("de", "en")); // Size matches, fingerprint does not
        assert!(store.remove_all() > 0); assert!(store.try_local("de", "en").is_none() && !store.installed("de", "en"));
        let _ = std::fs::remove_dir_all(root);
    }
}
