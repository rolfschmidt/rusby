//! `JSON.parse` and `to_json`.
use crate::interp::Interp;
use crate::value::{Value::*, *};

struct Reader<'a> { s: &'a [u8], p: usize }
type R<T> = Result<T, String>;
impl Reader<'_> {
    fn ws(&mut self) { while self.p < self.s.len() && self.s[self.p].is_ascii_whitespace() { self.p += 1; } }
    fn peek(&mut self) -> u8 { self.ws(); *self.s.get(self.p).unwrap_or(&0) }
    fn fail<T>(&self) -> R<T> { Err(match self.s.get(self.p) { Some(c) => format!("unexpected character '{}' at position {}", *c as char, self.p), None => "unexpected end of input".into() }) }
    fn word(&mut self, w: &str, v: Value) -> R<Value> { if self.s[self.p..].starts_with(w.as_bytes()) { self.p += w.len(); Ok(v) } else { self.fail() } }
    fn text(&mut self) -> R<String> {
        self.p += 1; let mut o: Vec<u8> = vec![];
        loop {
            match self.s.get(self.p) {
                None => return self.fail(), Some(b'"') => { self.p += 1; return Ok(String::from_utf8_lossy(&o).into_owned()); }
                Some(b'\\') => {
                    self.p += 1; let c = *self.s.get(self.p).unwrap_or(&0); self.p += 1;
                    match c {
                        b'n' => o.push(b'\n'), b't' => o.push(b'\t'), b'r' => o.push(b'\r'), b'b' => o.push(8), b'f' => o.push(12), b'"' | b'\\' | b'/' => o.push(c),
                        b'u' => {
                            let hex = |r: &Self, p: usize| r.s.get(p..p + 4).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u32::from_str_radix(h, 16).ok());
                            let Some(mut u) = hex(self, self.p) else { return self.fail() }; self.p += 4;
                            if (0xD800..0xDC00).contains(&u) && self.s[self.p..].starts_with(b"\\u") { if let Some(l) = hex(self, self.p + 2) { u = 0x10000 + ((u - 0xD800) << 10) + (l.wrapping_sub(0xDC00) & 0x3FF); self.p += 6; } }
                            let mut b = [0; 4]; o.extend(char::from_u32(u).unwrap_or('\u{FFFD}').encode_utf8(&mut b).as_bytes());
                        }
                        _ => { self.p -= 1; return self.fail(); }
                    }
                }
                Some(c) => { o.push(*c); self.p += 1; }
            }
        }
    }
    fn value(&mut self, sym: bool) -> R<Value> {
        match self.peek() {
            b'n' => self.word("null", Nil), b't' => self.word("true", Bool(true)), b'f' => self.word("false", Bool(false)), b'"' => self.text().map(Value::string),
            b'[' => { self.p += 1; let mut l = vec![]; if self.peek() == b']' { self.p += 1; return Ok(Value::arr(l)); } loop { l.push(self.value(sym)?); match self.peek() { b',' => self.p += 1, b']' => { self.p += 1; return Ok(Value::arr(l)); } _ => return self.fail() } } }
            b'{' => {
                self.p += 1; let mut m = OMap::default(); if self.peek() == b'}' { self.p += 1; return Ok(Value::hash(m)); }
                loop { if self.peek() != b'"' { return self.fail(); } let k = self.text()?; if self.peek() != b':' { return self.fail(); } self.p += 1; let v = self.value(sym)?; m.insert(if sym { Value::sym(&k) } else { Value::string(k) }, v); match self.peek() { b',' => self.p += 1, b'}' => { self.p += 1; return Ok(Value::hash(m)); } _ => return self.fail() } }
            }
            b'-' | b'0'..=b'9' => {
                let a = self.p; self.p += 1; while self.p < self.s.len() && matches!(self.s[self.p], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') { self.p += 1; }
                let t = std::str::from_utf8(&self.s[a..self.p]).unwrap(); if t.contains(['.', 'e', 'E']) { return t.parse().map(Float).map_err(|_| format!("invalid number {t}")); }
                crate::bigint::BigInt::parse(t, 10).map(|b| b.value()).ok_or_else(|| format!("invalid number {t}"))
            }
            _ => self.fail(),
        }
    }
}
impl Interp {
    pub fn json_parse(&self, t: &str, sym: bool) -> Res { let mut r = Reader { s: t.as_bytes(), p: 0 }; let v = r.value(sym).and_then(|v| if r.peek() == 0 { Ok(v) } else { r.fail() }); match v { Ok(v) => Ok(v), Err(e) => self.err("StandardError", format!("JSON: {e}")) } }
    pub fn json(&self, v: &Value) -> Res<String> {
        let text = |s: &str| { let mut o = String::from("\""); for c in s.chars() { match c { '"' => o += "\\\"", '\\' => o += "\\\\", '\n' => o += "\\n", '\t' => o += "\\t", '\r' => o += "\\r", c if (c as u32) < 32 => o += &format!("\\u{:04x}", c as u32), c => o.push(c) } } o + "\"" };
        Ok(match v {
            Nil => "null".into(), Bool(_) | Int(_) | Big(_) | Float(_) => self.to_s(v)?,
            Arr(l) => { let l = l.borrow().to_vec(); let mut p = vec![]; for x in &l { p.push(self.json(x)?); } format!("[{}]", p.join(",")) }
            Hash(h) => { let l: Vec<_> = h.m.borrow().iter().cloned().collect(); let mut p = vec![]; for (k, x) in &l { p.push(format!("{}:{}", text(&self.to_s(k)?), self.json(x)?)); } format!("{{{}}}", p.join(",")) }
            v => text(&self.to_s(v)?),
        })
    }
}
