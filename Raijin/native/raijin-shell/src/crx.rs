// Signed CRX3 packages (WPF ExtensionArchive): the header's protobuf proofs are checked over Chrome's signed data
// ("CRX3 SignedData\0" + length + signed header + ZIP payload, SHA-256). Every proof must verify: RSA PKCS#1 v1.5 with
// at least a 2048-bit key, or ECDSA on P-256. One proof's key must hash to the declared extension ID (the developer
// key). Verification uses Windows CNG; keys come from the X.509 SubjectPublicKeyInfo in each proof. Nothing is
// trusted from the package before its signatures verify.
use crate::{net::Sha256, webview::wide};
use std::ffi::c_void;

pub const MAX_BYTES: usize = 64 * 1024 * 1024;
// The Chrome Web Store's publisher key (ECDSA P-256): SHA-256 of its SubjectPublicKeyInfo, the value Chrome pins
// (components/crx_file kPublisherKeyHash), confirmed on 2026-11-30 against the store proof in a real Web Store package.
const WEB_STORE_KEY_SHA256: [u8; 32] = [0x61, 0xf7, 0xf2, 0xa6, 0xbf, 0xcf, 0x74, 0xcd, 0x0b, 0xc1, 0xfe, 0x24, 0x97, 0xcc, 0x9b, 0x04,
    0x25, 0x4c, 0x65, 0x8f, 0x79, 0xf2, 0x14, 0x53, 0x92, 0x86, 0x7e, 0xa8, 0x36, 0x63, 0x67, 0xcf];
const WEAK_KEY: &str = "This CRX uses a legacy RSA signing key below Raijin's 2048-bit minimum and has no Chrome Web Store signature. Obtain a current publisher package. Signature policy has not been bypassed.";
fn rsa_bits(n: &[u8]) -> usize { if n.is_empty() { 0 } else { n.len() * 8 - n[0].leading_zeros() as usize } }
// Owner decision 2026-11-30 (ADR 0018 update): a developer RSA key of 1024-2047 bits (extensions published years ago) is accepted
// only when the package also carries a verified proof by the Chrome Web Store's pinned key, as Chrome requires; the store's
// signature then vouches for the package and the old key only fixes the extension's ID. Any other weak key stays refused.
fn weak_key_allowed(weak_developer: bool, weak_other: bool, store_signed: bool) -> Result<(), String> {
    if weak_other || (weak_developer && !store_signed) { Err(WEAK_KEY.into()) } else { Ok(()) }
}
#[derive(Debug)]
pub struct Verified { pub id: String, pub developer_key: Vec<u8>, pub zip_at: usize }

// --- protobuf ---------------------------------------------------------------------------------------------------------
struct Field { number: u64, data: Option<Vec<u8>> }
fn fields(b: &[u8]) -> Result<Vec<Field>, String> {
    let bad = || "Invalid CRX header.".to_string();
    let mut out = Vec::new(); let mut at = 0usize;
    let varint = |at: &mut usize| -> Result<u64, String> { let mut v = 0u64; for shift in (0..70).step_by(7) { let x = *b.get(*at).ok_or_else(bad)?; *at += 1; if shift == 63 && x > 1 { return Err(bad()); } v |= ((x & 127) as u64) << shift; if x & 128 == 0 { return Ok(v); } } Err(bad()) };
    while at < b.len() {
        let tag = varint(&mut at)?; let number = tag >> 3;
        if number == 0 || number > 536_870_911 || out.len() >= 128 { return Err(bad()); }
        let (data, count) = match tag & 7 {
            0 => { varint(&mut at)?; (None, 0) }
            1 => (None, 8), 5 => (None, 4),
            2 => { let n = varint(&mut at)? as usize; let d = b.get(at..at.checked_add(n).ok_or_else(bad)?).ok_or_else(bad)?.to_vec(); (Some(d), n) }
            _ => return Err(bad()),
        };
        if at + count > b.len() { return Err(bad()); } at += count;
        out.push(Field { number, data });
    }
    Ok(out)
}
fn single(f: &[Field], n: u64) -> Result<Vec<u8>, String> {
    let v: Vec<&Field> = f.iter().filter(|x| x.number == n).collect();
    match v.as_slice() { [one] if one.data.as_ref().is_some_and(|d| !d.is_empty()) => Ok(one.data.clone().unwrap()), _ => Err("Missing or duplicate CRX field.".into()) }
}

// --- DER (SubjectPublicKeyInfo) ---------------------------------------------------------------------------------------
fn der(b: &[u8], at: usize, tag: u8) -> Option<(usize, usize)> { // (content start, end)
    if *b.get(at)? != tag { return None; }
    let l0 = *b.get(at + 1)? as usize;
    let (len, start) = if l0 < 0x80 { (l0, at + 2) } else { let n = l0 & 0x7f; if n == 0 || n > 4 { return None; } let mut l = 0usize; for i in 0..n { l = l << 8 | *b.get(at + 2 + i)? as usize; } (l, at + 2 + n) };
    if l0 >= 0x80 && (len < 128 || b.get(at + 2) == Some(&0)) { return None; }
    let end = start.checked_add(len)?; (end <= b.len()).then_some((start, end))
}
fn positive_integer(v: &[u8]) -> Option<&[u8]> {
    if v.is_empty() || v[0] & 0x80 != 0 { return None; }
    let value = if v[0] == 0 { if v.len() < 2 || v[1] & 0x80 == 0 { return None; } &v[1..] } else { v };
    Some(value)
}
const OID_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
const OID_EC: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const OID_P256: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
enum Key { Rsa { n: Vec<u8>, e: Vec<u8> }, P256 { x: Vec<u8>, y: Vec<u8> } }
fn spki(b: &[u8]) -> Result<Key, String> {
    let bad = || "The CRX uses an invalid publisher key.".to_string();
    let (s, e) = der(b, 0, 0x30).filter(|(_, e)| *e == b.len()).ok_or_else(bad)?;
    let (as_, ae) = der(b, s, 0x30).ok_or_else(bad)?;
    let (os, oe) = der(b, as_, 0x06).filter(|(_, end)| *end <= ae).ok_or_else(bad)?; let oid = &b[os..oe];
    let (bs, be) = der(b, ae, 0x03).filter(|(_, be)| *be == e).ok_or_else(bad)?;
    if b.get(bs) != Some(&0) { return Err(bad()); } let bits = &b[bs + 1..be];
    if oid == OID_RSA {
        let (rs, re) = der(bits, 0, 0x30).filter(|(_, re)| *re == bits.len()).ok_or_else(bad)?;
        let (ns, ne) = der(bits, rs, 0x02).ok_or_else(bad)?; let (es, ee) = der(bits, ne, 0x02).filter(|(_, ee)| *ee == re).ok_or_else(bad)?;
        if oe != ae && &b[oe..ae] != [0x05, 0x00] { return Err(bad()); }
        Ok(Key::Rsa { n: positive_integer(&bits[ns..ne]).ok_or_else(bad)?.to_vec(), e: positive_integer(&bits[es..ee]).ok_or_else(bad)?.to_vec() })
    } else if oid == OID_EC {
        let (ps, pe) = der(b, oe, 0x06).ok_or_else(bad)?;
        if pe != ae || &b[ps..pe] != OID_P256 || bits.len() != 65 || bits[0] != 4 { return Err(bad()); }
        Ok(Key::P256 { x: bits[1..33].to_vec(), y: bits[33..].to_vec() })
    } else { Err(bad()) }
}
// DER ECDSA signature (SEQUENCE { INTEGER r, INTEGER s }) to the 64-byte r||s CNG expects.
fn raw_ecdsa(sig: &[u8]) -> Option<Vec<u8>> {
    let (s0, e0) = der(sig, 0, 0x30).filter(|(_, e)| *e == sig.len())?;
    let (rs, re) = der(sig, s0, 0x02)?; let (ss, se) = der(sig, re, 0x02).filter(|(_, se)| *se == e0)?;
    let fix = |v: &[u8]| -> Option<Vec<u8>> { let v = positive_integer(v)?; if v.len() > 32 { return None; } let mut o = vec![0u8; 32 - v.len()]; o.extend_from_slice(v); Some(o) };
    let mut out = fix(&sig[rs..re])?; out.extend(fix(&sig[ss..se])?); Some(out)
}

// --- CNG verification --------------------------------------------------------------------------------------------------
type H = *mut c_void;
fn cng() -> Result<(unsafe extern "system" fn(*mut H, *const u16, *const u16, u32) -> i32, unsafe extern "system" fn(H, H, *const u16, *mut H, *const u8, u32, u32) -> i32, unsafe extern "system" fn(H, *const c_void, *const u8, u32, *const u8, u32, u32) -> i32, unsafe extern "system" fn(H) -> i32, unsafe extern "system" fn(H, u32) -> i32), String> {
    unsafe {
        #[link(name = "kernel32")] unsafe extern "system" { fn LoadLibraryExW(n: *const u16, f: H, flags: u32) -> H; fn GetProcAddress(m: H, n: *const u8) -> H; }
        let m = LoadLibraryExW(wide("bcrypt.dll").as_ptr(), std::ptr::null_mut(), 0x800); if m.is_null() { return Err("Signature checking is unavailable.".into()); }
        let f = |n: &[u8]| { let p = GetProcAddress(m, n.as_ptr()); if p.is_null() { Err("Signature checking is unavailable.".to_string()) } else { Ok(p) } };
        Ok((std::mem::transmute(f(b"BCryptOpenAlgorithmProvider\0")?), std::mem::transmute(f(b"BCryptImportKeyPair\0")?), std::mem::transmute(f(b"BCryptVerifySignature\0")?), std::mem::transmute(f(b"BCryptDestroyKey\0")?), std::mem::transmute(f(b"BCryptCloseAlgorithmProvider\0")?)))
    }
}
fn verify(key: &Key, digest: &[u8; 32], signature: &[u8]) -> Result<bool, String> {
    let (open, import, check, destroy, close) = cng()?;
    unsafe {
        let (alg_name, blob_type, blob): (&str, &str, Vec<u8>) = match key {
            Key::Rsa { n, e } => {
                if n.is_empty() || rsa_bits(n) < 1024 || n.len() > 2048 { return Err(WEAK_KEY.into()); } // the 2048-bit policy is applied per package in verify_crx
                let mut b = Vec::new(); for v in [0x3141_5352u32, (n.len() * 8) as u32, e.len() as u32, n.len() as u32, 0, 0] { b.extend(v.to_le_bytes()); } // BCRYPT_RSAPUBLIC_MAGIC
                b.extend(e); b.extend(n); ("RSA", "RSAPUBLICBLOB", b)
            }
            Key::P256 { x, y } => { let mut b = Vec::new(); b.extend(0x3153_4345u32.to_le_bytes()); b.extend(32u32.to_le_bytes()); b.extend(x); b.extend(y); ("ECDSA_P256", "ECCPUBLICBLOB", b) } // BCRYPT_ECDSA_PUBLIC_P256_MAGIC
        };
        let mut alg: H = std::ptr::null_mut();
        if open(&mut alg, wide(alg_name).as_ptr(), std::ptr::null(), 0) < 0 { return Err("Signature checking is unavailable.".into()); }
        let mut k: H = std::ptr::null_mut();
        let ok = if import(alg, std::ptr::null_mut(), wide(blob_type).as_ptr(), &mut k, blob.as_ptr(), blob.len() as u32, 0) < 0 { false } else {
            let r = match key {
                Key::Rsa { .. } => { let sha = wide("SHA256"); let pad = sha.as_ptr(); check(k, &pad as *const *const u16 as *const c_void, digest.as_ptr(), 32, signature.as_ptr(), signature.len() as u32, 2) } // BCRYPT_PAD_PKCS1
                Key::P256 { .. } => match raw_ecdsa(signature) { Some(s) => check(k, std::ptr::null(), digest.as_ptr(), 32, s.as_ptr(), 64, 0), None => -1 },
            };
            destroy(k); r >= 0
        };
        close(alg, 0);
        Ok(ok)
    }
}
// A P-256 SubjectPublicKeyInfo and an IEEE P1363 (r||s) signature over SHA-256(data): legacy signed update manifests.
pub fn verify_p256_raw(spki_der: &[u8], data: &[u8], signature: &[u8; 64]) -> Result<bool, String> {
    let Ok(key @ Key::P256 { .. }) = spki(spki_der) else { return Ok(false) };
    // Re-encode r||s as DER so the shared CNG path (which expects DER for P-256) checks it.
    let int = |v: &[u8]| { let v = { let i = v.iter().position(|b| *b != 0).unwrap_or(v.len() - 1); &v[i..] }; let mut o = vec![0x02]; let pad = v[0] & 0x80 != 0; o.push((v.len() + pad as usize) as u8); if pad { o.push(0); } o.extend_from_slice(v); o };
    let (r, s) = (int(&signature[..32]), int(&signature[32..])); let mut der = vec![0x30, (r.len() + s.len()) as u8]; der.extend(r); der.extend(s);
    verify(&key, &sha(&[data])?, &der)
}
fn sha(parts: &[&[u8]]) -> Result<[u8; 32], String> {
    let mut h = Sha256::new()?; for p in parts { h.update(p)?; }
    let hex = h.hex()?; let mut out = [0u8; 32]; for i in 0..32 { out[i] = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).map_err(|_| "Hashing failed.")?; } Ok(out)
}
pub fn id_of(key: &[u8]) -> Result<String, String> { Ok(sha(&[key])?[..16].iter().flat_map(|b| [(b'a' + (b >> 4)) as char, (b'a' + (b & 15)) as char]).collect()) }

pub fn verify_crx(file: &[u8]) -> Result<Verified, String> {
    if file.len() > MAX_BYTES { return Err("CRX packages must be under 64 MB.".into()); }
    if file.len() < 12 || &file[..4] != b"Cr24" { return Err("This is not a CRX extension package.".into()); }
    if u32::from_le_bytes(file[4..8].try_into().unwrap()) != 3 { return Err("Only current CRX3 packages are supported.".into()); }
    let len = u32::from_le_bytes(file[8..12].try_into().unwrap()) as usize;
    if len == 0 || len > 1024 * 1024 || len > file.len() - 12 { return Err("Invalid or oversized CRX header.".into()); }
    let header = &file[12..12 + len];
    let mut proofs: Vec<(u64, Vec<u8>, Vec<u8>)> = Vec::new(); let mut signed: Option<Vec<u8>> = None;
    for f in fields(header)? {
        if f.number == 2 || f.number == 3 {
            let d = f.data.ok_or("Invalid CRX proofs.")?; if proofs.len() >= 32 { return Err("Invalid CRX proofs.".into()); }
            let inner = fields(&d)?; let (k, s) = (single(&inner, 1)?, single(&inner, 2)?);
            if k.len() > 16_384 || s.len() > 16_384 { return Err("Oversized CRX proof.".into()); }
            proofs.push((f.number, k, s));
        }
        else if f.number == 10_000 { if signed.is_some() || f.data.is_none() { return Err("Duplicate or invalid signed CRX data.".into()); } signed = f.data; }
    }
    let signed = signed.ok_or("The CRX lacks a publisher signature.")?; if proofs.is_empty() { return Err("The CRX lacks a publisher signature.".into()); }
    let id_bytes = single(&fields(&signed)?, 1)?; if id_bytes.len() != 16 { return Err("Invalid signed extension ID.".into()); }
    let digest = sha(&[b"CRX3 SignedData\0", &(signed.len() as u32).to_le_bytes(), &signed, &file[12 + len..]])?;
    let mut developer: Option<Vec<u8>> = None; let (mut weak_developer, mut weak_other, mut store_signed) = (false, false, false);
    for (alg, k, s) in &proofs {
        let key = spki(k)?;
        if (*alg == 2) != matches!(key, Key::Rsa { .. }) { return Err("The CRX uses an invalid publisher key or signature.".into()); }
        if !verify(&key, &digest, s)? { return Err("CRX signature verification failed. The package may be corrupt or modified.".into()); }
        let hash = sha(&[k])?; let is_developer = hash[..16] == id_bytes[..];
        if is_developer { developer = Some(k.clone()); }
        if matches!(&key, Key::Rsa { n, .. } if rsa_bits(n) < 2048) { if is_developer { weak_developer = true; } else { weak_other = true; } }
        if hash == WEB_STORE_KEY_SHA256 && matches!(key, Key::P256 { .. }) { store_signed = true; }
    }
    weak_key_allowed(weak_developer, weak_other, store_signed)?;
    let developer_key = developer.ok_or("The signing key does not match the declared extension ID.")?;
    Ok(Verified { id: id_of(&developer_key)?, developer_key, zip_at: 12 + len })
}

#[cfg(test)] mod tests {
    use super::*;
    #[test] fn integer_and_length_encodings_are_canonical() {
        for bad in [&[][..], &[0], &[0x80], &[0,1], &[0,0,0x80]] { assert!(positive_integer(bad).is_none()); }
        assert_eq!(positive_integer(&[0,0x80]),Some(&[0x80][..]));
        assert!(der(&[0x30,0x81,1,0],0,0x30).is_none());
        assert!(raw_ecdsa(&[0x30,6,2,1,0x80,2,1,7]).is_none());
        let mut key = verify_crx(include_bytes!("../tests/fixtures/crx/rsa2048.crx")).unwrap().developer_key;
        assert_eq!(&key[4..6], &[0x30, 0x0d]); key[5] = 0;
        assert!(spki(&key).is_err()); // OID must not escape its declared AlgorithmIdentifier sequence.
    }
    #[test] fn signed_fixture_keys_and_payloads_are_verified_by_cng() {
        for bytes in [include_bytes!("../tests/fixtures/crx/rsa2048.crx").as_slice(), include_bytes!("../tests/fixtures/crx/p256.crx").as_slice()] {
            let verified = verify_crx(bytes).expect("independently signed fixture must verify");
            assert_eq!(verified.id, id_of(&verified.developer_key).unwrap());
            let mut changed = bytes.to_vec(); *changed.last_mut().unwrap() ^= 1;
            assert!(verify_crx(&changed).unwrap_err().contains("signature"));
            assert!(verify_crx(&bytes[..bytes.len()-1]).is_err());
        }
        assert!(verify_crx(include_bytes!("../tests/fixtures/crx/rsa1024.crx")).unwrap_err().contains("2048"));
        assert!(verify_crx(include_bytes!("../tests/fixtures/crx/wrong-id.crx")).unwrap_err().contains("declared extension ID"));
        assert!(crate::store::prepare(include_bytes!("../tests/fixtures/crx/rsa2048.crx"), "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",std::path::Path::new("unused")).unwrap_err().contains("selected extension"));
    }
    #[test] fn a_weak_developer_key_needs_the_web_store_signature() {
        assert!(weak_key_allowed(false, false, false).is_ok()); // current keys: as before
        assert!(weak_key_allowed(true, false, true).is_ok()); // an old developer key in a Web Store package
        assert!(weak_key_allowed(true, false, false).unwrap_err().contains("2048")); // without the store's signature
        assert!(weak_key_allowed(false, true, true).is_err()); // a weak key that is not the developer's
        assert_eq!(rsa_bits(&[0x80, 0]), 16); assert_eq!(rsa_bits(&[0x01, 0]), 9);
    }
    #[test] fn rejects_malformed_packages_before_trusting_them() {
        assert!(verify_crx(b"PK\x03\x04....").is_err());
        let mut v2 = b"Cr24".to_vec(); v2.extend(2u32.to_le_bytes()); v2.extend(0u32.to_le_bytes()); assert!(verify_crx(&v2).unwrap_err().contains("CRX3"));
        let mut empty = b"Cr24".to_vec(); empty.extend(3u32.to_le_bytes()); empty.extend(2u32.to_le_bytes()); empty.extend([0x08, 0x01]); assert!(verify_crx(&empty).is_err());
        assert_eq!(raw_ecdsa(&[0x30, 0x06, 0x02, 0x01, 0x05, 0x02, 0x01, 0x07]).unwrap()[31], 5);
        assert!(spki(&[0x30, 0x03, 0x02, 0x01, 0x00]).is_err());
    }
}
