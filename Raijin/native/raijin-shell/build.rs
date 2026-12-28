// Embed RT_VERSION/1 and RT_MANIFEST/1 using the toolchain's COFF assembler, without an SDK,
// resource compiler or build dependency. RVAs are relocated by the linker.
// release-label.txt: the public label of a release build (e.g. 0.9.3); empty for development builds. The delivery
// identity is the Cargo version plus ".0" (owner mapping 2026-11-03: published releases use 0.10.N.0).
use std::{env, fs, path::PathBuf};
fn utf16z(s: &str) -> Vec<u8> { s.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect() }
fn pad(v: &mut Vec<u8>) { while v.len() % 4 != 0 { v.push(0); } }
// One VERSIONINFO block: length, value length, type, key, value, children (each 32-bit aligned).
fn block(key: &str, value: &[u8], value_len: u16, text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut v = vec![0, 0]; v.extend(value_len.to_le_bytes()); v.extend((text as u16).to_le_bytes()); v.extend(utf16z(key)); pad(&mut v);
    v.extend_from_slice(value);
    for c in children { pad(&mut v); v.extend_from_slice(c); }
    let len = v.len() as u16; v[0..2].copy_from_slice(&len.to_le_bytes()); v
}
fn version_resource(wire: [u16; 4], wire_text: &str, label: &str) -> Vec<u8> {
    let ms = |a: u16, b: u16| ((a as u32) << 16 | b as u32).to_le_bytes();
    let mut fixed = Vec::new();
    for x in [0xFEEF04BDu32.to_le_bytes(), 0x00010000u32.to_le_bytes(), ms(wire[0], wire[1]), ms(wire[2], wire[3]), ms(wire[0], wire[1]), ms(wire[2], wire[3]), 0x3Fu32.to_le_bytes(), 0u32.to_le_bytes(), 0x40004u32.to_le_bytes(), 1u32.to_le_bytes(), 0u32.to_le_bytes(), 0u32.to_le_bytes(), 0u32.to_le_bytes()] { fixed.extend(x); }
    let strings: Vec<Vec<u8>> = [("CompanyName", "Raijin"), ("FileDescription", "Raijin"), ("FileVersion", wire_text), ("InternalName", "RaijinNative"), ("OriginalFilename", "RaijinNative.exe"), ("ProductName", "Raijin"), ("ProductVersion", label)]
        .iter().map(|(k, val)| { let z = utf16z(val); block(k, &z, (z.len() / 2) as u16, true, &[]) }).collect();
    let table = block("040904B0", &[], 0, true, &strings);
    let string_info = block("StringFileInfo", &[], 0, true, &[table]);
    let translation = block("Translation", &[0x09, 0x04, 0xB0, 0x04], 4, false, &[]);
    let var_info = block("VarFileInfo", &[], 0, true, &[translation]);
    block("VS_VERSION_INFO", &fixed, 52, false, &[string_info, var_info])
}
fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=release-label.txt");
    // documents::parser_stamp: everything that decides how a scriptlet rule is read, hashed here so the program carries no copy of its own source.
    let mut stamp: u64 = 0xcbf2_9ce4_8422_2325;
    for file in ["src/documents.rs", "src/scriptlet_library.rs", "assets/scriptlet-library.txt"] {
        println!("cargo:rerun-if-changed={file}");
        for byte in fs::read(file).expect("read scriptlet parser source") { stamp = (stamp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3).rotate_left(29); }
    }
    println!("cargo:rustc-env=RAIJIN_PARSER_STAMP={stamp:016x}");
    let manifest = fs::read("app.manifest").expect("read application manifest");
    let label = fs::read_to_string("release-label.txt").unwrap_or_default().lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("").to_string();
    let parts: Vec<&str> = label.split('.').collect();
    assert!(label.is_empty() || ((2..=4).contains(&parts.len()) && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))), "release-label.txt must be empty or a version such as 0.9.3");
    println!("cargo:rustc-env=RAIJIN_DISPLAY_VERSION={label}");
    let cargo: Vec<u16> = env::var("CARGO_PKG_VERSION").unwrap().split('.').map(|p| p.parse().expect("numeric Cargo version")).collect();
    let wire = [cargo[0], cargo[1], cargo[2], 0];
    let wire_text = format!("{}.{}.{}.0", wire[0], wire[1], wire[2]);
    let shown = if label.is_empty() { format!("{}.{}.{}", wire[0], wire[1], wire[2]) } else { label };
    let version = version_resource(wire, &wire_text, &shown);
    // Application icon: the PNG frames of assets/raijin.ico worth embedding (taskbar, title bar, Alt+Tab, shortcuts, installed apps).
    println!("cargo:rerun-if-changed=assets/raijin.ico");
    let ico = fs::read("assets/raijin.ico").expect("read icon");
    assert!(ico.len() > 6 && ico[2] == 1 && ico[3] == 0, "assets/raijin.ico must be an icon file");
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    let mut frames: Vec<(u8, Vec<u8>)> = Vec::new(); // (size byte, image)
    for i in 0..count {
        let e = &ico[6 + 16 * i..22 + 16 * i];
        let (size, len, off) = (e[0], u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize, u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize);
        if [16u8, 24, 32, 48, 64, 128].contains(&size) { frames.push((size, ico[off..off + len].to_vec())); }
    }
    assert!(!frames.is_empty(), "no usable icon frames");
    let mut group = vec![0u8, 0, 1, 0]; group.extend((frames.len() as u16).to_le_bytes());
    for (i, (size, data)) in frames.iter().enumerate() {
        group.extend([*size, *size, 0, 0]); group.extend(1u16.to_le_bytes()); group.extend(32u16.to_le_bytes()); group.extend((data.len() as u32).to_le_bytes()); group.extend((i as u16 + 1).to_le_bytes());
    }
    // Resource types ascending as Windows requires: 3 icon images (ids 1..n), 14 icon group (id 1, the executable's icon), 16 version, 24 manifest. Language 1033.
    let mut types: Vec<(u32, Vec<(u32, String)>)> = vec![
        (3, (1..=frames.len() as u32).map(|i| (i, format!("raijin_icon_{i}"))).collect()),
        (14, vec![(1, "raijin_icon_group".into())]), (16, vec![(1, "raijin_version_data".into())]), (24, vec![(1, "raijin_manifest_data".into())])];
    let sizes: std::collections::HashMap<String, usize> = frames.iter().enumerate().map(|(i, f)| (format!("raijin_icon_{}", i + 1), f.1.len())).chain([("raijin_icon_group".to_string(), group.len()), ("raijin_version_data".to_string(), version.len()), ("raijin_manifest_data".to_string(), manifest.len())]).collect();
    // Layout: root, then each type's id directory, then each id's language directory (24), then the data entries (16).
    let root_len = 16 + 8 * types.len();
    let mut type_off = Vec::new(); let mut cursor = root_len;
    for (_, items) in &types { type_off.push(cursor); cursor += 16 + 8 * items.len(); }
    let mut lang_off = Vec::new(); for (_, items) in &types { for _ in items { lang_off.push(cursor); cursor += 24; } }
    let mut entry_off = Vec::new(); for (_, items) in &types { for _ in items { entry_off.push(cursor); cursor += 16; } }
    let mut asm = String::from(".section .rsrc$01,\"dr\"
.balign 4
");
    let dir = |entries: &[(u32, u32)]| { let mut s = format!(".long 0,0
.short 0,0,0,{}
", entries.len()); for (id, next) in entries { s.push_str(&format!(".long {id},{next}
")); } s };
    asm.push_str(&dir(&types.iter().enumerate().map(|(i, (t, _))| (*t, 0x80000000 | type_off[i] as u32)).collect::<Vec<_>>()));
    let mut k = 0;
    for (_, items) in types.iter() { let mut entries = Vec::new(); for (id, _) in items { entries.push((*id, 0x80000000 | lang_off[k] as u32)); k += 1; } asm.push_str(&dir(&entries)); }
    for k in 0..entry_off.len() { asm.push_str(&dir(&[(1033, entry_off[k] as u32)])); }
    for (_, items) in types.iter_mut() { for (_, label) in items.iter() { asm.push_str(&format!(".rva {label}
.long {},0,0
", sizes[label])); } }
    let mut blobs: Vec<(String, &Vec<u8>)> = frames.iter().enumerate().map(|(i, f)| (format!("raijin_icon_{}", i + 1), &f.1)).collect();
    blobs.push(("raijin_icon_group".into(), &group)); blobs.push(("raijin_version_data".into(), &version)); blobs.push(("raijin_manifest_data".into(), &manifest));
    for (name, bytes) in blobs {
        asm.push_str(&format!("{name}:\n.byte {}\n.balign 4\n", bytes.iter().map(u8::to_string).collect::<Vec<_>>().join(",")));
    }
    fs::write(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("manifest.s"), asm).expect("write resource assembly");
}
