//! Search for a text in a text, 32 bytes at a time. Three bytes of the pattern (first, middle, last) are compared
//! first, only places where all of them match are looked at.
use std::arch::x86_64::*;

/// Bit i is set if the pattern may start at `p + i`.
#[inline(always)]
unsafe fn probe(h: *const u8, k: &[__m256i; 3], o: &[usize; 3]) -> u32 {
    let f = |i: usize| _mm256_cmpeq_epi8(_mm256_loadu_si256(h.add(o[i]) as *const __m256i), k[i]);
    _mm256_movemask_epi8(_mm256_and_si256(_mm256_and_si256(f(0), f(1)), f(2))) as u32
}
fn keys(n: &[u8]) -> ([__m256i; 3], [usize; 3]) { let o = [0, n.len() / 2, n.len() - 1]; (o.map(|i| unsafe { _mm256_set1_epi8(n[i] as i8) }), o) }

/// The same for a short text, a few places need no preparation.
#[inline] fn few(h: &[u8], n: &[u8], starts: usize) -> Option<usize> {
    let (first, last) = (n[0], n[n.len() - 1]); let end = &h[n.len() - 1..];
    for i in 0..starts { if h[i] == first && end[i] == last && (n.len() < 3 || h[i + 1..i + n.len() - 1] == n[1..n.len() - 1]) { return Some(i); } }
    None
}
/// Position of the first match.
pub fn find(h: &str, n: &str) -> Option<usize> {
    let (h, n) = (h.as_bytes(), n.as_bytes()); if n.is_empty() { return Some(0); } if n.len() > h.len() { return None; }
    let starts = h.len() - n.len() + 1; let mut i = 0; if starts < 32 { return few(h, n, starts); } let (k, o) = keys(n);
    while i + 32 <= starts {
        // the last probe reads up to i + n.len() - 1 + 32 <= h.len()
        let mut m = unsafe { probe(h.as_ptr().add(i), &k, &o) };
        while m != 0 { let p = i + m.trailing_zeros() as usize; if &h[p..p + n.len()] == n { return Some(p); } m &= m - 1; }
        i += 32;
    }
    (i..starts).find(|p| h[*p] == n[0] && &h[*p..*p + n.len()] == n)
}
/// Position of the last match.
pub fn rfind(h: &str, n: &str) -> Option<usize> {
    let (h, n) = (h.as_bytes(), n.as_bytes()); if n.is_empty() { return Some(h.len()); } if n.len() > h.len() { return None; }
    let mut e = h.len() - n.len() + 1; let (k, o) = keys(n);
    while e >= 32 {
        let mut m = unsafe { probe(h.as_ptr().add(e - 32), &k, &o) };
        while m != 0 { let b = 31 - m.leading_zeros(); let p = e - 32 + b as usize; if &h[p..p + n.len()] == n { return Some(p); } m &= !(1 << b); }
        e -= 32;
    }
    (0..e).rev().find(|p| h[*p] == n[0] && &h[*p..*p + n.len()] == n)
}
/// Replaces the first match.
pub fn replace_first(h: &str, n: &str, r: &str) -> String {
    let Some(p) = find(h, n) else { return h.to_string() };
    let mut o = String::with_capacity(h.len() - n.len() + r.len()); o.push_str(&h[..p]); o.push_str(r); o.push_str(&h[p + n.len()..]); o
}
