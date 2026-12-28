// Strict ZIP extraction for extension packages (WPF ExtensionPackage.Extract), without crates: stored and DEFLATE
// entries only, read from the central directory, each checked against its CRC-32 and declared size. At most 20,000
// entries and 512 MB uncompressed; unsafe names (.., drive letters, reserved device names, control characters,
// trailing dots/spaces), duplicates and symbolic-link entries are refused; extraction goes into a new, empty folder.
use std::path::Path;

pub const MAX_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 20_000;

fn u16le(b: &[u8], at: usize) -> Option<u16> { b.get(at..at + 2).map(|x| u16::from_le_bytes([x[0], x[1]])) }
fn u32le(b: &[u8], at: usize) -> Option<u32> { b.get(at..at + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]])) }
pub fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() { let mut v = i as u32; for _ in 0..8 { v = if v & 1 != 0 { (v >> 1) ^ 0xEDB8_8320 } else { v >> 1 }; } *t = v; }
    !data.iter().fold(0xFFFF_FFFFu32, |c, b| table[((c ^ *b as u32) & 0xFF) as usize] ^ (c >> 8))
}
fn unsafe_segment(s: &str) -> bool {
    if s.trim().is_empty() || s == "." || s == ".." || s.ends_with('.') || s.ends_with(' ') || s.chars().any(|c| (c as u32) < 32 || "<>:\\|?*\"".contains(c)) { return true; }
    let stem = s.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase(); // Windows ignores spaces before the dot
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && matches!(stem.as_bytes()[3], b'1'..=b'9'))
}

pub struct Entry { pub name: String, pub dir: bool, method: u16, crc: u32, packed: u64, size: u64, local: u64 }
pub fn entries(z: &[u8]) -> Result<Vec<Entry>, String> {
    let bad = || "The extension archive is damaged or unsupported.".to_string();
    // End of central directory (no ZIP64; comment up to 64 KB).
    let lo = z.len().saturating_sub(22 + 65_535);
    let eocd = (lo..=z.len().saturating_sub(22)).rev().find(|&i| u32le(z, i) == Some(0x0605_4b50)).ok_or_else(bad)?;
    let count = u16le(z, eocd + 10).ok_or_else(bad)? as usize; let mut at = u32le(z, eocd + 16).ok_or_else(bad)? as usize;
    if count > MAX_ENTRIES { return Err("Too many extension files.".into()); }
    let mut out: Vec<Entry> = Vec::new(); let mut total = 0u64; let mut seen = std::collections::HashSet::new();
    for _ in 0..count {
        if u32le(z, at) != Some(0x0201_4b50) { return Err(bad()); }
        let flags = u16le(z, at + 8).ok_or_else(bad)?; let method = u16le(z, at + 10).ok_or_else(bad)?;
        let crc = u32le(z, at + 16).ok_or_else(bad)?; let packed = u32le(z, at + 20).ok_or_else(bad)? as u64; let size = u32le(z, at + 24).ok_or_else(bad)? as u64;
        let (nlen, xlen, clen) = (u16le(z, at + 28).ok_or_else(bad)? as usize, u16le(z, at + 30).ok_or_else(bad)? as usize, u16le(z, at + 32).ok_or_else(bad)? as usize);
        let attrs = u32le(z, at + 38).ok_or_else(bad)?; let local = u32le(z, at + 42).ok_or_else(bad)? as u64;
        let raw = z.get(at + 46..at + 46 + nlen).ok_or_else(bad)?;
        let name = if flags & 0x800 != 0 { String::from_utf8(raw.to_vec()).map_err(|_| bad())? } else { raw.iter().map(|b| *b as char).collect() };
        if flags & 1 != 0 { return Err("Encrypted extension archives are not supported.".into()); }
        if !matches!(method, 0 | 8) || packed == 0xFFFF_FFFF || size == 0xFFFF_FFFF { return Err(bad()); }
        total = total.checked_add(size).ok_or_else(bad)?; if total > MAX_BYTES { return Err("The uncompressed extension exceeds 512 MB.".into()); }
        let trimmed = name.trim_end_matches('/');
        if trimmed.is_empty() || name.starts_with('/') || trimmed.split('/').any(unsafe_segment) || (attrs >> 16) & 0xF000 == 0xA000 || !seen.insert(trimmed.to_ascii_lowercase()) {
            return Err("Unsafe or duplicate extension archive path.".into());
        }
        out.push(Entry { dir: name.ends_with('/'), name, method, crc, packed, size, local });
        at += 46 + nlen + xlen + clen;
    }
    Ok(out)
}
// Entry count and total uncompressed size, for callers with tighter bounds than extraction's own.
pub fn totals(z: &[u8]) -> Result<(usize, u64), String> { let list = entries(z)?; Ok((list.len(), list.iter().map(|e| e.size).sum())) }
pub fn read(z: &[u8], e: &Entry) -> Result<Vec<u8>, String> {
    let bad = || "The extension archive is damaged or unsupported.".to_string();
    let l = e.local as usize;
    if u32le(z, l) != Some(0x0403_4b50) { return Err(bad()); }
    let start = l + 30 + u16le(z, l + 26).ok_or_else(bad)? as usize + u16le(z, l + 28).ok_or_else(bad)? as usize;
    let data = z.get(start..start.checked_add(e.packed as usize).ok_or_else(bad)?).ok_or_else(bad)?;
    let out = if e.method == 0 { data.to_vec() } else { inflate(data, e.size as usize)? };
    if out.len() as u64 != e.size || crc32(&out) != e.crc { return Err("Incomplete or corrupt extension archive entry.".into()); }
    Ok(out)
}
pub fn extract(z: &[u8], dest: &Path) -> Result<(), String> {
    if dest.exists() && std::fs::read_dir(dest).map(|mut d| d.next().is_some()).unwrap_or(true) { return Err("Extract extensions into a new, empty folder.".into()); }
    let list = entries(z)?;
    std::fs::create_dir_all(dest).map_err(|_| "The extension folder could not be created.")?;
    for e in &list {
        let path = e.name.trim_end_matches('/').split('/').fold(dest.to_path_buf(), |p, s| p.join(s));
        if e.dir { std::fs::create_dir_all(&path).map_err(|_| "The extension could not be extracted.")?; continue; }
        if let Some(parent) = path.parent() { std::fs::create_dir_all(parent).map_err(|_| "The extension could not be extracted.")?; }
        let bytes = read(z, e)?;
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).map_err(|_| "The extension could not be extracted.")?;
        f.write_all(&bytes).map_err(|_| "The extension could not be extracted.")?;
    }
    Ok(())
}
// A package with manifest.json at its root or inside exactly one enclosing folder (WPF FindManifestFolder).
pub fn manifest_folder(root: &Path) -> Result<std::path::PathBuf, String> {
    if root.join("manifest.json").is_file() { return Ok(root.to_path_buf()); }
    let dirs: Vec<_> = std::fs::read_dir(root).map_err(|_| "The package could not be read.")?.flatten().filter(|e| e.path().is_dir()).collect();
    if dirs.len() == 1 && dirs[0].path().join("manifest.json").is_file() { return Ok(dirs[0].path()); }
    Err("The package must contain manifest.json at its root or in one enclosing folder.".into())
}

// --- RFC 1951 inflate ---------------------------------------------------------------------------------------------
struct Bits<'a> { d: &'a [u8], pos: usize, bit: u32, n: u32 }
impl Bits<'_> {
    fn need(&mut self, k: u32) -> Result<(), String> { while self.n < k { let b = *self.d.get(self.pos).ok_or("Truncated compressed data.")?; self.pos += 1; self.bit |= (b as u32) << self.n; self.n += 8; } Ok(()) }
    fn get(&mut self, k: u32) -> Result<u32, String> { if k == 0 { return Ok(0); } self.need(k)?; let v = self.bit & ((1u32 << k) - 1); self.bit >>= k; self.n -= k; Ok(v) }
    fn align(&mut self) { self.bit = 0; self.n = 0; }
}
struct Huff { counts: [u16; 16], symbols: Vec<u16> }
impl Huff {
    fn new(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u16; 16]; for &l in lengths { counts[l as usize] += 1; } counts[0] = 0;
        let mut left = 1i32; for c in counts.iter().skip(1) { left = (left << 1) - *c as i32; if left < 0 { return Err("Invalid compressed data.".into()); } }
        let mut offs = [0u16; 16]; for i in 1..15 { offs[i + 1] = offs[i] + counts[i]; }
        let mut symbols = vec![0u16; lengths.len()];
        for (s, &l) in lengths.iter().enumerate() { if l != 0 { symbols[offs[l as usize] as usize] = s as u16; offs[l as usize] += 1; } }
        Ok(Self { counts, symbols })
    }
    fn decode(&self, b: &mut Bits) -> Result<u16, String> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= b.get(1)? as i32; let count = self.counts[len] as i32;
            if code - count < first { return self.symbols.get((index + (code - first)) as usize).copied().ok_or_else(|| "Invalid compressed data.".into()); }
            index += count; first += count; first <<= 1; code <<= 1;
        }
        Err("Invalid compressed data.".into())
    }
}
const LBASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEXT: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DBASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DEXT: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
pub fn inflate(data: &[u8], expected: usize) -> Result<Vec<u8>, String> {
    let mut b = Bits { d: data, pos: 0, bit: 0, n: 0 };
    let mut out: Vec<u8> = Vec::with_capacity(expected.min(64 << 20));
    let over = |out: &Vec<u8>| out.len() > expected;
    loop {
        let last = b.get(1)?; let kind = b.get(2)?;
        match kind {
            0 => {
                b.align(); let p = b.pos; let len = u16le(data, p).ok_or("Truncated compressed data.")?; let nlen = u16le(data, p + 2).ok_or("Truncated compressed data.")?;
                if len != !nlen { return Err("Invalid compressed data.".into()); }
                out.extend_from_slice(data.get(p + 4..p + 4 + len as usize).ok_or("Truncated compressed data.")?); b.pos = p + 4 + len as usize;
            }
            1 | 2 => {
                let (lit, dist) = if kind == 1 {
                    let mut l = [0u8; 288]; for (i, x) in l.iter_mut().enumerate() { *x = match i { 0..=143 => 8, 144..=255 => 9, 256..=279 => 7, _ => 8 }; }
                    (Huff::new(&l)?, Huff::new(&[5u8; 30])?)
                } else {
                    let (hlit, hdist, hclen) = (b.get(5)? as usize + 257, b.get(5)? as usize + 1, b.get(4)? as usize + 4);
                    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
                    let mut cl = [0u8; 19]; for &o in ORDER.iter().take(hclen) { cl[o] = b.get(3)? as u8; }
                    let ch = Huff::new(&cl)?; let mut lens = vec![0u8; hlit + hdist]; let mut i = 0;
                    while i < hlit + hdist {
                        let sym = ch.decode(&mut b)?;
                        let (val, rep) = match sym { 0..=15 => (sym as u8, 1), 16 => (*lens.get(i.checked_sub(1).ok_or("Invalid compressed data.")?).unwrap(), 3 + b.get(2)? as usize), 17 => (0, 3 + b.get(3)? as usize), _ => (0, 11 + b.get(7)? as usize) };
                        if i + rep > hlit + hdist { return Err("Invalid compressed data.".into()); }
                        for _ in 0..rep { lens[i] = val; i += 1; }
                    }
                    (Huff::new(&lens[..hlit])?, Huff::new(&lens[hlit..])?)
                };
                loop {
                    let sym = lit.decode(&mut b)?;
                    if sym < 256 { out.push(sym as u8); }
                    else if sym == 256 { break; }
                    else {
                        let s = (sym - 257) as usize; if s >= 29 { return Err("Invalid compressed data.".into()); }
                        let len = LBASE[s] as usize + b.get(LEXT[s] as u32)? as usize;
                        let ds = dist.decode(&mut b)? as usize; if ds >= 30 { return Err("Invalid compressed data.".into()); }
                        let d = DBASE[ds] as usize + b.get(DEXT[ds] as u32)? as usize;
                        if d > out.len() { return Err("Invalid compressed data.".into()); }
                        let from = out.len() - d; for k in 0..len { let v = out[from + k]; out.push(v); }
                    }
                    if over(&out) { return Err("Extension data exceeds its declared size.".into()); }
                }
            }
            _ => return Err("Invalid compressed data.".into()),
        }
        if over(&out) { return Err("Extension data exceeds its declared size.".into()); }
        if last == 1 { break; }
    }
    Ok(out)
}

#[cfg(test)] mod tests {
    use super::*;
    // Opt-in: reading every file of a real package (RAIJIN_ZIP).
    #[test] #[ignore] fn unpack_cost() {
        let z = std::fs::read(std::env::var("RAIJIN_ZIP").unwrap()).unwrap(); let t = std::time::Instant::now(); let list = entries(&z).unwrap(); let n: usize = list.iter().map(|e| read(&z, e).unwrap().len()).sum();
        eprintln!("ZIP {} files, {:.1} MB in {:.0} ms", list.len(), n as f64 / 1048576.0, t.elapsed().as_secs_f64() * 1e3);
    }
    #[test] fn inflates_known_streams_and_rejects_bad_names() {
        // "hello hello hello" deflated (fixed Huffman with a back-reference), and a stored block.
        let fixed = [0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x90, 0x00]; // zlib raw deflate, level 9
        assert_eq!(inflate(&fixed, 17).unwrap(), b"hello hello hello");
        assert!(inflate(&fixed, 5).is_err());
        let stored = [0x01, 0x03, 0x00, 0xfc, 0xff, b'a', b'b', b'c']; assert_eq!(inflate(&stored, 3).unwrap(), b"abc");
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        for bad in ["..", "a/../b", "CON", "lpt1.txt", "x:", "a\u{1}", "dir. ", "name.", "con .txt", "CONOUT$", "conin$.log"] { assert!(bad.split('/').any(unsafe_segment), "{bad}"); }
        assert!(!unsafe_segment("manifest.json") && !unsafe_segment("COM10") && !unsafe_segment("_locales"));
    }
}
