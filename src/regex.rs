//! PCRE2 binding. Loads the system library at runtime, so no -dev package is needed.
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::OnceLock;

type Compile = unsafe extern "C" fn(*const u8, usize, u32, *mut c_int, *mut usize, *mut c_void) -> *mut c_void;
type MdNew = unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void;
type Match = unsafe extern "C" fn(*mut c_void, *const u8, usize, usize, u32, *mut c_void, *mut c_void) -> c_int;
type Ovec = unsafe extern "C" fn(*mut c_void) -> *mut usize;
type Jit = unsafe extern "C" fn(*mut c_void, u32) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void);
type ErrMsg = unsafe extern "C" fn(c_int, *mut u8, usize) -> c_int;
type NameNr = unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int;

struct Lib { compile: Compile, md_new: MdNew, exec: Match, ovec: Ovec, jit: Jit, free: Free, md_free: Free, err: ErrMsg, name: NameNr }

#[cfg(unix)]
pub mod dl {
    use super::*;
    extern "C" { fn dlopen(n: *const c_char, f: c_int) -> *mut c_void; fn dlsym(h: *mut c_void, n: *const c_char) -> *mut c_void; }
    pub const FILES: &[&str] = &["libpcre2-8.so.0", "libpcre2-8.so"];
    pub unsafe fn open(n: &CStr) -> *mut c_void { dlopen(n.as_ptr(), 2) }
    pub unsafe fn sym(h: *mut c_void, n: &CStr) -> *mut c_void { dlsym(h, n.as_ptr()) }
}
#[cfg(windows)]
pub mod dl {
    use super::*;
    extern "system" { fn LoadLibraryA(n: *const c_char) -> *mut c_void; fn GetProcAddress(h: *mut c_void, n: *const c_char) -> *mut c_void; }
    pub const FILES: &[&str] = &["libpcre2-8-0.dll", "pcre2-8.dll"];
    pub unsafe fn open(n: &CStr) -> *mut c_void { LoadLibraryA(n.as_ptr()) }
    pub unsafe fn sym(h: *mut c_void, n: &CStr) -> *mut c_void { GetProcAddress(h, n.as_ptr()) }
}

fn lib() -> Result<&'static Lib, String> {
    static L: OnceLock<Option<Lib>> = OnceLock::new();
    L.get_or_init(|| unsafe {
        let h = dl::FILES.iter().map(|f| dl::open(&CString::new(*f).unwrap())).find(|h| !h.is_null())?;
        macro_rules! f { ($n:literal) => {{ let p = dl::sym(h, &CString::new($n).unwrap()); if p.is_null() { return None; } std::mem::transmute(p) }}; }
        Some(Lib { compile: f!("pcre2_compile_8"), md_new: f!("pcre2_match_data_create_from_pattern_8"), exec: f!("pcre2_match_8"), ovec: f!("pcre2_get_ovector_pointer_8"),
            jit: f!("pcre2_jit_compile_8"), free: f!("pcre2_code_free_8"), md_free: f!("pcre2_match_data_free_8"), err: f!("pcre2_get_error_message_8"), name: f!("pcre2_substring_number_from_name_8") })
    }).as_ref().ok_or_else(|| "libpcre2-8 not found (Debian package: libpcre2-8-0)".to_string())
}

pub struct Regex { code: *mut c_void, md: *mut c_void, pub src: String, pub flags: String }
pub type Caps = Vec<Option<(usize, usize)>>;

impl Regex {
    pub fn new(src: &str, flags: &str) -> Result<Regex, String> {
        let l = lib()?;
        // Ruby: ^/$ always match at line breaks, /m means "dot matches newline", \h is a hex digit
        let mut opt = 0x400 | 0x0008_0000;
        for f in flags.chars() { opt |= match f { 'i' => 0x8, 'm' => 0x20, 'x' => 0x80, _ => 0 }; }
        let (mut pat, mut cls, mut it) = (String::new(), false, src.chars());
        while let Some(c) = it.next() {
            match c {
                '\\' => match it.next() {
                    Some('h') => pat += if cls { "0-9a-fA-F" } else { "[0-9a-fA-F]" },
                    Some('H') if !cls => pat += "[^0-9a-fA-F]",
                    Some(n) => { pat.push('\\'); pat.push(n); }
                    None => pat.push('\\'),
                },
                '[' => { cls = true; pat.push(c); }
                ']' => { cls = false; pat.push(c); }
                _ => pat.push(c),
            }
        }
        let (mut e, mut off) = (0, 0);
        unsafe {
            let code = (l.compile)(pat.as_ptr(), pat.len(), opt, &mut e, &mut off, std::ptr::null_mut());
            if code.is_null() {
                let mut b = [0u8; 256];
                (l.err)(e, b.as_mut_ptr(), 256);
                return Err(format!("invalid regex /{src}/: {}", CStr::from_ptr(b.as_ptr() as *const c_char).to_string_lossy()));
            }
            (l.jit)(code, 1);
            Ok(Regex { code, md: (l.md_new)(code, std::ptr::null_mut()), src: src.into(), flags: flags.into() })
        }
    }
    pub fn at(&self, s: &str, start: usize) -> Option<Caps> {
        let l = lib().ok()?;
        unsafe {
            let rc = (l.exec)(self.code, s.as_ptr(), s.len(), start, 0x4000_0000, self.md, std::ptr::null_mut());
            if rc <= 0 { return None; }
            let o = (l.ovec)(self.md);
            let n = self.groups().max(rc as usize);
            Some((0..n).map(|i| { let (a, b) = (*o.add(2 * i), *o.add(2 * i + 1)); if a == usize::MAX || i >= rc as usize { None } else { Some((a, b)) } }).collect())
        }
    }
    pub fn is_match(&self, s: &str) -> bool { self.at(s, 0).is_some() }
    /// Number of groups including group 0.
    pub fn groups(&self) -> usize {
        let (mut n, mut cls, mut named) = (0, false, 0);
        let b = self.src.as_bytes();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'\\' => i += 1, b'[' => cls = true, b']' => cls = false,
                b'(' if !cls => { if b.get(i + 1) != Some(&b'?') { n += 1; } else if b.get(i + 2) == Some(&b'<') && !matches!(b.get(i + 3), Some(b'=' | b'!')) { named += 1; } }
                _ => {}
            }
            i += 1;
        }
        1 + n + named
    }
    /// All non-overlapping matches.
    pub fn all(&self, s: &str) -> Vec<Caps> {
        let (mut v, mut p) = (vec![], 0);
        while p <= s.len() {
            let Some(c) = self.at(s, p) else { break };
            let (a, b) = c[0].unwrap();
            // with \K or an empty match step on by one character
            p = if b > p && b > a { b } else { let mut q = b.max(p) + 1; while q < s.len() && !s.is_char_boundary(q) { q += 1; } q };
            v.push(c);
        }
        v
    }
    pub fn name(&self, n: &str) -> Option<usize> {
        let l = lib().ok()?;
        let r = unsafe { (l.name)(self.code, CString::new(n).ok()?.as_ptr()) };
        if r > 0 { Some(r as usize) } else { None }
    }
}
impl Drop for Regex { fn drop(&mut self) { if let Ok(l) = lib() { unsafe { (l.md_free)(self.md); (l.free)(self.code); } } } }

pub fn escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() { match c { '\n' => { o += "\\n"; continue; } '\t' => { o += "\\t"; continue; } _ => {} } if ".*?+^$|\\()[]{}-#/ ".contains(c) && c != '/' { o.push('\\'); } o.push(c); }
    o
}
