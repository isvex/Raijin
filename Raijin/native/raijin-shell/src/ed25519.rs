// Ed25519 signature verification (RFC 8032), for Raijin's signed update manifests: the release key pinned in the browser is
// Ed25519 (WPF Raijin.Update ManifestSignature), and Windows' CNG offers no Ed25519. Verify-only on public data, so it needs
// no constant-time arithmetic. Strict: non-canonical point encodings and S >= L are rejected; the check is the cofactorless
// equation [S]B = R + [k]A compared by canonical encoding. SHA-512 comes from CNG.
const MASK: u64 = (1 << 51) - 1;
#[derive(Clone, Copy)] struct Fe([u64; 5]);
impl Fe {
    const ZERO: Fe = Fe([0; 5]);
    const ONE: Fe = Fe([1, 0, 0, 0, 0]);
    fn from_bytes(b: &[u8; 32]) -> Fe {
        let load = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
        Fe([load(0) & MASK, (load(6) >> 3) & MASK, (load(12) >> 6) & MASK, (load(19) >> 1) & MASK, (load(24) >> 12) & MASK])
    }
    fn carry(mut l: [u64; 5]) -> Fe {
        let c = [l[0] >> 51, l[1] >> 51, l[2] >> 51, l[3] >> 51, l[4] >> 51];
        for x in l.iter_mut() { *x &= MASK; }
        l[0] += c[4] * 19; l[1] += c[0]; l[2] += c[1]; l[3] += c[2]; l[4] += c[3];
        Fe(l)
    }
    fn to_bytes(&self) -> [u8; 32] {
        let mut l = Fe::carry(Fe::carry(self.0).0).0;
        // Subtract p once if the value is >= p: q is 1 exactly then.
        let mut q = (l[0] + 19) >> 51; for i in 1..5 { q = (l[i] + q) >> 51; }
        l[0] += 19 * q;
        for i in 0..4 { l[i + 1] += l[i] >> 51; l[i] &= MASK; } l[4] &= MASK;
        let mut out = [0u8; 32]; let (mut acc, mut bits, mut at) = (0u128, 0u32, 0usize);
        for limb in l { acc |= (limb as u128) << bits; bits += 51; while bits >= 8 { out[at] = acc as u8; acc >>= 8; bits -= 8; at += 1; } }
        out[31] = acc as u8;
        out
    }
    fn add(&self, o: &Fe) -> Fe { let mut l = [0u64; 5]; for i in 0..5 { l[i] = self.0[i] + o.0[i]; } Fe::carry(l) }
    fn sub(&self, o: &Fe) -> Fe {
        // + 4p keeps every limb positive for carried inputs.
        const P4: [u64; 5] = [(1u64 << 53) - 76, (1u64 << 53) - 4, (1u64 << 53) - 4, (1u64 << 53) - 4, (1u64 << 53) - 4];
        let mut l = [0u64; 5]; for i in 0..5 { l[i] = self.0[i] + P4[i] - o.0[i]; } Fe::carry(l)
    }
    fn neg(&self) -> Fe { Fe::ZERO.sub(self) }
    fn mul(&self, o: &Fe) -> Fe {
        let (a, b) = (Fe::carry(self.0).0, Fe::carry(o.0).0);
        let m = |x: u64, y: u64| x as u128 * y as u128;
        let (b1, b2, b3, b4) = (b[1] * 19, b[2] * 19, b[3] * 19, b[4] * 19);
        let c0 = m(a[0], b[0]) + m(a[4], b1) + m(a[3], b2) + m(a[2], b3) + m(a[1], b4);
        let mut c1 = m(a[1], b[0]) + m(a[0], b[1]) + m(a[4], b2) + m(a[3], b3) + m(a[2], b4);
        let mut c2 = m(a[2], b[0]) + m(a[1], b[1]) + m(a[0], b[2]) + m(a[4], b3) + m(a[3], b4);
        let mut c3 = m(a[3], b[0]) + m(a[2], b[1]) + m(a[1], b[2]) + m(a[0], b[3]) + m(a[4], b4);
        let mut c4 = m(a[4], b[0]) + m(a[3], b[1]) + m(a[2], b[2]) + m(a[1], b[3]) + m(a[0], b[4]);
        c1 += c0 >> 51; c2 += c1 >> 51; c3 += c2 >> 51; c4 += c3 >> 51;
        let mut l = [c0 as u64 & MASK, c1 as u64 & MASK, c2 as u64 & MASK, c3 as u64 & MASK, c4 as u64 & MASK];
        l[0] += (c4 >> 51) as u64 * 19; l[1] += l[0] >> 51; l[0] &= MASK;
        Fe(l)
    }
    fn square(&self) -> Fe { self.mul(self) }
    // self^e for a 256-bit little-endian exponent.
    fn pow(&self, e: &[u8; 32]) -> Fe {
        let mut r = Fe::ONE;
        for i in (0..256).rev() { r = r.square(); if e[i / 8] >> (i % 8) & 1 == 1 { r = r.mul(self); } }
        r
    }
    fn invert(&self) -> Fe { let mut e = [0xFFu8; 32]; e[0] = 0xEB; e[31] = 0x7F; self.pow(&e) } // p - 2
    fn eq(&self, o: &Fe) -> bool { self.to_bytes() == o.to_bytes() }
    fn is_odd(&self) -> bool { self.to_bytes()[0] & 1 == 1 }
}
fn d() -> Fe { Fe([121665, 0, 0, 0, 0]).neg().mul(&Fe([121666, 0, 0, 0, 0]).invert()) }
fn sqrt_m1() -> Fe { let mut e = [0xFFu8; 32]; e[0] = 0xFB; e[31] = 0x1F; Fe([2, 0, 0, 0, 0]).pow(&e) } // 2^((p-1)/4)

#[derive(Clone, Copy)] struct Point { x: Fe, y: Fe, z: Fe, t: Fe }
impl Point {
    const IDENTITY: Point = Point { x: Fe::ZERO, y: Fe::ONE, z: Fe::ONE, t: Fe::ZERO };
    // RFC 8032 5.1.3; None for anything that is not a canonical encoding of a curve point.
    fn decode(b: &[u8; 32]) -> Option<Point> {
        let sign = b[31] >> 7; let mut yb = *b; yb[31] &= 0x7F;
        let y = Fe::from_bytes(&yb); if y.to_bytes() != yb { return None; } // y >= p
        let y2 = y.square(); let u = y2.sub(&Fe::ONE); let v = d().mul(&y2).add(&Fe::ONE);
        let v3 = v.square().mul(&v); let v7 = v3.square().mul(&v);
        let mut e = [0xFFu8; 32]; e[0] = 0xFD; e[31] = 0x0F; // (p-5)/8
        let mut x = u.mul(&v3).mul(&u.mul(&v7).pow(&e));
        let vx2 = v.mul(&x.square());
        if vx2.eq(&u) {} else if vx2.eq(&u.neg()) { x = x.mul(&sqrt_m1()); } else { return None; }
        if x.eq(&Fe::ZERO) && sign == 1 { return None; }
        if (x.is_odd() as u8) != sign { x = x.neg(); }
        Some(Point { x, y, z: Fe::ONE, t: x.mul(&y) })
    }
    fn encode(&self) -> [u8; 32] {
        let zi = self.z.invert(); let (x, y) = (self.x.mul(&zi), self.y.mul(&zi));
        let mut b = y.to_bytes(); b[31] |= (x.is_odd() as u8) << 7; b
    }
    // Unified addition for a = -1 (RFC 8032 5.1.4); also doubles.
    fn add(&self, o: &Point) -> Point {
        let d2 = d().add(&d());
        let a = self.y.sub(&self.x).mul(&o.y.sub(&o.x)); let b = self.y.add(&self.x).mul(&o.y.add(&o.x));
        let c = self.t.mul(&d2).mul(&o.t); let dd = self.z.add(&self.z).mul(&o.z);
        let (e, f, g, h) = (b.sub(&a), dd.sub(&c), dd.add(&c), b.add(&a));
        Point { x: e.mul(&f), y: g.mul(&h), t: e.mul(&h), z: f.mul(&g) }
    }
    fn neg(&self) -> Point { Point { x: self.x.neg(), y: self.y, z: self.z, t: self.t.neg() } }
    fn mul(&self, k: &[u8; 32]) -> Point {
        let mut r = Point::IDENTITY;
        for i in (0..256).rev() { r = r.add(&r); if k[i / 8] >> (i % 8) & 1 == 1 { r = r.add(self); } }
        r
    }
}
// L = 2^252 + 27742317777372353535851937790883648493, little-endian.
const L: [u8; 32] = [0xed, 0xd3, 0xf5, 0x5c, 0x1a, 0x63, 0x12, 0x58, 0xd6, 0x9c, 0xf7, 0xa2, 0xde, 0xf9, 0xde, 0x14, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x10];
fn less_than_l(s: &[u8; 32]) -> bool { for i in (0..32).rev() { if s[i] != L[i] { return s[i] < L[i]; } } false }
// A 512-bit little-endian number modulo L (bitwise long division; verification speed is ample).
fn reduce(h: &[u8; 64]) -> [u8; 32] {
    let l: [u64; 4] = std::array::from_fn(|i| u64::from_le_bytes(L[i * 8..i * 8 + 8].try_into().unwrap()));
    let mut r = [0u64; 4];
    for i in (0..512).rev() {
        let bit = (h[i / 8] >> (i % 8) & 1) as u64;
        let mut carry = bit; for w in r.iter_mut() { let n = (*w << 1) | carry; carry = *w >> 63; *w = n; } // r = 2r + bit (< 2L < 2^254)
        let ge = (0..4).rev().find(|&k| r[k] != l[k]).is_none_or(|k| r[k] > l[k]);
        if ge { let mut borrow = 0u64; for k in 0..4 { let (a, b1) = r[k].overflowing_sub(l[k]); let (a, b2) = a.overflowing_sub(borrow); r[k] = a; borrow = (b1 || b2) as u64; } }
    }
    let mut out = [0u8; 32]; for (k, w) in r.iter().enumerate() { out[k * 8..k * 8 + 8].copy_from_slice(&w.to_le_bytes()); } out
}
fn base() -> Point { let mut b = [0x66u8; 32]; b[0] = 0x58; Point::decode(&b).expect("base point") }

// True only for a valid signature by `public` (raw 32-byte key) over `message`.
pub fn verify(public: &[u8; 32], message: &[u8], signature: &[u8; 64]) -> Result<bool, String> {
    let Some(a) = Point::decode(public) else { return Ok(false) };
    let r: [u8; 32] = signature[..32].try_into().unwrap(); let s: [u8; 32] = signature[32..].try_into().unwrap();
    if Point::decode(&r).is_none() || !less_than_l(&s) { return Ok(false); }
    let h = crate::net::sha512(&[&r, public, message])?;
    let k = reduce(&h);
    Ok(base().mul(&s).add(&a.neg().mul(&k)).encode() == r)
}
// The raw key inside an Ed25519 SubjectPublicKeyInfo (exactly the canonical 44-byte DER form).
pub fn key_from_spki(spki: &[u8]) -> Option<[u8; 32]> {
    const PREFIX: [u8; 12] = [0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00];
    (spki.len() == 44 && spki[..12] == PREFIX).then(|| spki[12..].try_into().unwrap())
}

#[cfg(test)] mod tests {
    use super::*;
    fn hex(s: &str) -> Vec<u8> { (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect() }
    fn check(public: &str, msg: &str, sig: &str) -> bool { verify(&hex(public).try_into().unwrap(), &hex(msg), &hex(sig).try_into().unwrap()).unwrap() }
    // RFC 8032 section 7.1, tests 1-3.
    const T: [(&str, &str, &str); 3] = [
        ("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a", "", "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"),
        ("3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c", "72", "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00"),
        ("fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025", "af82", "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a"),
    ];
    #[test] fn rfc8032_vectors_verify() { for (p, m, s) in T { assert!(check(p, m, s), "{p}"); } }
    #[test] fn tampering_and_malformed_inputs_fail() {
        let (p, m, s) = T[2];
        assert!(!check(p, "af83", s)); // message
        let mut sig = hex(s); sig[0] ^= 1; assert!(!verify(&hex(p).try_into().unwrap(), &hex(m), &sig.clone().try_into().unwrap()).unwrap()); // R
        let mut sig = hex(s); sig[40] ^= 1; assert!(!verify(&hex(p).try_into().unwrap(), &hex(m), &sig.try_into().unwrap()).unwrap()); // S
        assert!(!check(T[0].0, m, s)); // another key
        let mut big = hex(s); big[32..].copy_from_slice(&L); assert!(!verify(&hex(p).try_into().unwrap(), &hex(m), &big.try_into().unwrap()).unwrap()); // S = L
        let mut bad_key = [0xFFu8; 32]; bad_key[31] = 0x7F; assert!(!verify(&bad_key, &hex(m), &hex(s).try_into().unwrap()).unwrap()); // y >= p
    }
    #[test] fn field_and_scalar_basics() {
        assert!(Fe::from_bytes(&[7; 32]).mul(&Fe::from_bytes(&[7; 32]).invert()).eq(&Fe::ONE));
        assert!(sqrt_m1().square().eq(&Fe::ONE.neg()));
        let mut h = [0u8; 64]; h[..32].copy_from_slice(&L); assert_eq!(reduce(&h), [0u8; 32]);
        h = [0u8; 64]; h[0] = 5; assert_eq!(reduce(&h)[0], 5);
        assert_eq!(base().encode()[0], 0x58);
        assert!(key_from_spki(&[0u8; 44]).is_none());
    }
}
