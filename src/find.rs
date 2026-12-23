//! Search for a text in a text, 16 bytes at a time. Three bytes of the pattern (first, middle, last) are compared
//! first, only places where all of them match are looked at.
use std::arch::x86_64::*;

/// Bit i is set if the pattern may start at `p + i`.
#[inline(always)]
unsafe fn probe(h: *const u8, k: &[__m128i; 3], o: &[usize; 3]) -> u32 {
    let f = |i: usize| _mm_cmpeq_epi8(_mm_loadu_si128(h.add(o[i]) as *const __m128i), k[i]);
    _mm_movemask_epi8(_mm_and_si128(_mm_and_si128(f(0), f(1)), f(2))) as u32
}
fn keys(n: &[u8]) -> ([__m128i; 3], [usize; 3]) { let o = [0, n.len() / 2, n.len() - 1]; (o.map(|i| unsafe { _mm_set1_epi8(n[i] as i8) }), o) }

/// Position of the first match.
pub fn find(h: &str, n: &str) -> Option<usize> {
    let (h, n) = (h.as_bytes(), n.as_bytes()); if n.is_empty() { return Some(0); } if n.len() > h.len() { return None; }
    let starts = h.len() - n.len() + 1; let (k, o) = keys(n); let mut i = 0;
    while i + 16 <= starts {
        // the last probe reads up to i + n.len() - 1 + 16 <= h.len()
        let mut m = unsafe { probe(h.as_ptr().add(i), &k, &o) };
        while m != 0 { let p = i + m.trailing_zeros() as usize; if &h[p..p + n.len()] == n { return Some(p); } m &= m - 1; }
        i += 16;
    }
    (i..starts).find(|p| h[*p] == n[0] && &h[*p..*p + n.len()] == n)
}
/// Position of the last match.
pub fn rfind(h: &str, n: &str) -> Option<usize> {
    let (h, n) = (h.as_bytes(), n.as_bytes()); if n.is_empty() { return Some(h.len()); } if n.len() > h.len() { return None; }
    let mut e = h.len() - n.len() + 1; let (k, o) = keys(n);
    while e >= 16 {
        let mut m = unsafe { probe(h.as_ptr().add(e - 16), &k, &o) };
        while m != 0 { let b = 31 - m.leading_zeros(); let p = e - 16 + b as usize; if &h[p..p + n.len()] == n { return Some(p); } m &= !(1 << b); }
        e -= 16;
    }
    (0..e).rev().find(|p| h[*p] == n[0] && &h[*p..*p + n.len()] == n)
}
/// Replaces the first match.
pub fn replace_first(h: &str, n: &str, r: &str) -> String {
    let Some(p) = find(h, n) else { return h.to_string() };
    let mut o = String::with_capacity(h.len() - n.len() + r.len()); o.push_str(&h[..p]); o.push_str(r); o.push_str(&h[p + n.len()..]); o
}
