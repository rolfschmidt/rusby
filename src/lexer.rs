//! Splits source text into tokens.

#[derive(Clone, Debug, PartialEq)]
pub enum Part { S(String), Code(Vec<Tok>) }

#[derive(Clone, Debug, PartialEq)]
pub enum T {
    Int(i64), Big(String), Float(f64), Str(Vec<Part>), XSym(String), DSym(Vec<Part>), Regex(Vec<Part>, String),
    Words(Vec<String>, bool), Ident(String), Const(String), IVar(String), CVar(String), GVar(String),
    Nth(usize), Label(String), Kw(&'static str), Op(&'static str), NL, Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tok { pub t: T, pub sp: bool, pub sp_after: bool, pub line: u32, pub pos: usize }

const KWS: &[&str] = &["alias","and","begin","break","case","class","def","defined?","do","else","elsif","end",
    "ensure","false","if","module","next","nil","not","or","redo","rescue","retry","return","self","super",
    "then","true","undef","unless","until","when","while","yield"];
const OPS: &[&str] = &["**=","<=>","===","...","<<=",">>=","&&=","||=","&.","**","==","!=",">=","<=","&&","||","=~","!~",
    "..","::","+=","-=","*=","/=","%=","|=","&=","^=","<<",">>","->","=>","+","-","*","/","%","=","<",">","!","&","|","^",
    "~","?",":",",",".","(",")","[","]","{","}",";"];

pub struct Lexer { pub src: Vec<char>, pub p: usize, line: u32, heredocs: Vec<(usize, String, bool, bool)>, nl_skip_to: Option<usize> }

use crate::errors::Oops;
type R<X> = Result<X, Box<Oops>>;

impl Lexer {
    pub fn new(s: &str) -> Self { Lexer { src: s.chars().collect(), p: 0, line: 1, heredocs: vec![], nl_skip_to: None } }
    fn at(&self, o: usize) -> char { *self.src.get(self.p + o).unwrap_or(&'\0') }
    fn err<X>(&self, m: &str) -> R<X> { Oops::new(self.p, self.line, m.into()) }

    pub fn tokens(&mut self, brace: bool) -> R<Vec<Tok>> {
        let mut out: Vec<Tok> = vec![];
        let mut depth = 0;
        loop {
            let mut sp = false;
            loop {
                let c = self.at(0);
                if c == ' ' || c == '\t' || c == '\r' { self.p += 1; sp = true; }
                else if c == '\\' && self.at(1) == '\n' { self.p += 2; self.line += 1; sp = true; }
                else if c == '\\' && self.at(1) == '\r' && self.at(2) == '\n' { self.p += 3; self.line += 1; sp = true; }
                else if c == '#' { while self.p < self.src.len() && self.at(0) != '\n' { self.p += 1; } }
                else { break; }
            }
            if let Some(l) = out.last_mut() { if sp || matches!(self.at(0), '\n' | '\0') { l.sp_after = true; } }
            if self.p >= self.src.len() { out.push(Tok { t: T::Eof, sp: true, sp_after: true, line: self.line, pos: self.p }); return Ok(out); }
            let (line, pos) = (self.line, self.p);
            let c = self.at(0);
            if c == '\n' {
                self.p += 1; self.line += 1;
                if let Some(e) = self.nl_skip_to.take() { self.line += self.src[self.p..e].iter().filter(|c| **c == '\n').count() as u32; self.p = e; }
                while self.starts("=begin") {
                    while self.p < self.src.len() && !self.starts("=end") { self.skip_line(); }
                    self.skip_line();
                }
                if self.starts("__END__") { self.p = self.src.len(); }
                if !self.leading_dot() && !matches!(out.last().map(|t| &t.t), Some(T::NL)) {
                    out.push(Tok { t: T::NL, sp, sp_after: true, line, pos });
                }
                continue;
            }
            if pos == 0 && self.starts("=begin") {
                while self.p < self.src.len() && !self.starts("=end") { self.skip_line(); }
                self.skip_line();
                continue;
            }
            if brace && c == '}' && depth == 0 {
                self.p += 1;
                out.push(Tok { t: T::Eof, sp: true, sp_after: true, line, pos });
                return Ok(out);
            }
            let t = self.next(&out, sp)?;
            match &t { T::Op("{") => depth += 1, T::Op("}") => depth -= 1, _ => {} }
            out.push(Tok { t, sp, sp_after: false, line, pos });
        }
    }
    fn starts(&self, s: &str) -> bool { s.chars().enumerate().all(|(i, c)| self.at(i) == c) }
    fn skip_line(&mut self) { while self.p < self.src.len() && self.at(0) != '\n' { self.p += 1; } if self.p < self.src.len() { self.p += 1; self.line += 1; } }
    fn leading_dot(&self) -> bool {
        let mut i = self.p;
        let g = |i: usize| *self.src.get(i).unwrap_or(&'\0');
        loop {
            while g(i).is_whitespace() { i += 1; }
            if g(i) == '#' { while i < self.src.len() && g(i) != '\n' { i += 1; } continue; }
            return (g(i) == '.' && g(i + 1) != '.') || (g(i) == '&' && g(i + 1) == '.');
        }
    }

    fn next(&mut self, out: &[Tok], sp: bool) -> R<T> {
        let c = self.at(0);
        let prev = out.last().map(|t| &t.t);
        let after_dot = matches!(prev, Some(T::Op(".")) | Some(T::Op("&.")));
        let after_def = matches!(prev, Some(T::Kw("def")));
        let prev_ident = matches!(prev, Some(T::Ident(_)));
        let value_end = match prev {
            None => false,
            Some(T::Kw(k)) => matches!(*k, "end" | "self" | "true" | "false" | "nil"),
            Some(T::Op(o)) => matches!(*o, ")" | "]" | "}"),
            Some(T::NL) | Some(T::Label(_)) => false,
            _ => true,
        };
        // command call without parentheses: `puts /x/`, `foo %w[a]`
        let cmd = |n: char| prev_ident && sp && n != ' ' && n != '=';
        if c.is_ascii_digit() { return self.number(); }
        if c.is_alphabetic() || c == '_' {
            let mut s = String::new();
            while self.at(0).is_alphanumeric() || self.at(0) == '_' { s.push(self.at(0)); self.p += 1; }
            if (self.at(0) == '?' || self.at(0) == '!') && (self.at(1) != '=' || self.at(2) == '=' || self.at(2) == '~') && !(self.at(0) == '?' && self.at(1) == ':' && self.at(2) == ':') {
                s.push(self.at(0)); self.p += 1;
            }
            let ternary = matches!(prev, Some(T::Op("?")));
            if self.at(0) == ':' && self.at(1) != ':' && !after_dot && !ternary { self.p += 1; return Ok(T::Label(s)); }
            if !after_dot {
                if after_def && s == "self" { return Ok(T::Kw("self")); }
                if !after_def { if let Some(k) = KWS.iter().find(|k| **k == s) { return Ok(T::Kw(k)); } }
                if after_def && self.at(0) == '=' && !matches!(self.at(1), '=' | '~' | '>') && self.at(1) != ' ' { s.push('='); self.p += 1; }
            } else if out.len() >= 3 && matches!(out[out.len() - 3].t, T::Kw("def")) && self.at(0) == '=' && self.at(1) != ' ' && self.at(1) != '=' { s.push('='); self.p += 1; }
            return Ok(if s.chars().next().unwrap().is_uppercase() { T::Const(s) } else { T::Ident(s) });
        }
        // operator methods after `def` or a dot
        if after_def || after_dot && c != '(' {
            for o in ["[]=", "[]", "<=>", "===", "==", "=~", "!=", "**", "+@", "-@", "<<", ">>", "<=", ">=", "+", "-", "*", "/", "%", "<", ">", "!", "&", "|", "^", "~"] {
                if self.starts(o) { self.p += o.len(); return Ok(T::Ident(o.into())); }
            }
        }
        match c {
            '"' | '`' => { self.p += 1; let ps = self.string(c, None, true)?; return Ok(self.maybe_label(ps, prev)); }
            '\'' => { self.p += 1; let ps = self.string(c, None, false)?; return Ok(self.maybe_label(ps, prev)); }
            '@' => {
                let cv = self.at(1) == '@';
                self.p += if cv { 2 } else { 1 };
                let s = self.word();
                return Ok(if cv { T::CVar(s) } else { T::IVar(s) });
            }
            '$' => {
                self.p += 1;
                if self.at(0).is_ascii_digit() { let mut n = 0; while let Some(d) = self.at(0).to_digit(10) { n = n * 10 + d as usize; self.p += 1; } return Ok(T::Nth(n)); }
                let s = self.word();
                if s.is_empty() { let c = self.at(0); self.p += 1; return Ok(T::GVar(c.to_string())); }
                return Ok(T::GVar(s));
            }
            '/' if !value_end || cmd(self.at(1)) => {
                self.p += 1;
                let ps = self.string('/', None, true)?;
                let fl = self.word();
                return Ok(T::Regex(ps, fl));
            }
            '%' if !value_end || cmd(self.at(1)) => {
                let k = self.at(1);
                let (kind, o) = if k.is_alphabetic() { (k, self.at(2)) } else { ('Q', k) };
                if "([{<|!/".contains(o) && o != '\0' && "wWiIqQr".contains(kind) {
                    self.p += if k.is_alphabetic() { 3 } else { 2 };
                    let close = match o { '(' => ')', '[' => ']', '{' => '}', '<' => '>', x => x };
                    let open = if close != o { Some(o) } else { None };
                    let ps = self.string(close, open, !"wiq".contains(kind))?;
                    if "wWiI".contains(kind) {
                        let s: String = ps.iter().map(|p| match p { Part::S(s) => s.clone(), _ => String::new() }).collect();
                        return Ok(T::Words(s.split_whitespace().map(|x| x.to_string()).collect(), kind == 'i' || kind == 'I'));
                    }
                    if kind == 'r' { let fl = self.word(); return Ok(T::Regex(ps, fl)); }
                    return Ok(T::Str(ps));
                }
            }
            '?' if !value_end && self.at(1).is_alphanumeric() && !(self.at(2).is_alphanumeric() || self.at(2) == '_') => {
                let ch = self.at(1); self.p += 2; return Ok(T::Str(vec![Part::S(ch.to_string())]));
            }
            '<' if self.at(1) == '<' && (matches!(self.at(2), '-' | '~') && (self.at(3).is_uppercase() || self.at(3) == '\'' || self.at(3) == '"') || !value_end && self.at(2).is_uppercase()) => return self.heredoc(),
            ':' => {
                let n = self.at(1);
                if n == '"' { self.p += 2; let ps = self.string('"', None, true)?; return Ok(T::DSym(ps)); }
                if n == '\'' { self.p += 2; let ps = self.string('\'', None, false)?; return Ok(T::DSym(ps)); }
                if n.is_alphabetic() || n == '_' {
                    self.p += 1;
                    let mut s = self.word();
                    if (self.at(0) == '?' || self.at(0) == '!') && self.at(1) != '=' { s.push(self.at(0)); self.p += 1; }
                    else if self.at(0) == '=' && !matches!(self.at(1), '=' | '>' | '~') { s.push('='); self.p += 1; }
                    return Ok(T::XSym(s));
                }
                if n != ':' && n != ' ' && n != '\n' && (!value_end || prev_ident && sp) {
                    for o in ["[]=", "[]", "<=>", "===", "==", "=~", "**", "+@", "-@", "<<", ">>", "<=", ">=", "!=", "+", "-", "*", "/", "%", "<", ">", "!", "&", "|", "^", "~"] {
                        if o.chars().enumerate().all(|(i, ch)| self.at(i + 1) == ch) { self.p += 1 + o.len(); return Ok(T::XSym(o.into())); }
                    }
                }
            }
            _ => {}
        }
        for o in OPS { if self.starts(o) { self.p += o.len(); return Ok(if *o == ";" { T::NL } else { T::Op(o) }); } }
        self.err(&format!("unexpected character {c:?}"))
    }
    fn maybe_label(&mut self, ps: Vec<Part>, prev: Option<&T>) -> T {
        if self.at(0) == ':' && self.at(1) == ' ' && matches!(prev, Some(T::Op("{" | "," | "(")) | Some(T::NL)) {
            if let [Part::S(s)] = &ps[..] { self.p += 1; return T::Label(s.clone()); }
        }
        T::Str(ps)
    }
    fn word(&mut self) -> String {
        let mut s = String::new();
        while self.at(0).is_alphanumeric() || self.at(0) == '_' { s.push(self.at(0)); self.p += 1; }
        s
    }
    fn number(&mut self) -> R<T> {
        let radix = if self.at(0) == '0' { match self.at(1) { 'x' | 'X' => 16, 'b' | 'B' => 2, 'o' => 8, _ => 10 } } else { 10 };
        let mut s = String::new();
        if radix != 10 {
            self.p += 2;
            while self.at(0).is_digit(radix) || self.at(0) == '_' { if self.at(0) != '_' { s.push(self.at(0)); } self.p += 1; }
            return Ok(match i64::from_str_radix(&s, radix) { Ok(i) => T::Int(i), Err(_) => T::Big(crate::bigint::BigInt::parse(&s, radix).map_or(s, |b| b.text(10))) });
        }
        let mut fl = false;
        loop {
            let c = self.at(0);
            if c.is_ascii_digit() { s.push(c); self.p += 1; }
            else if c == '_' && self.at(1).is_ascii_digit() { self.p += 1; }
            else if c == '.' && !fl && self.at(1).is_ascii_digit() { fl = true; s.push('.'); self.p += 1; }
            else if (c == 'e' || c == 'E') && (self.at(1).is_ascii_digit() || (matches!(self.at(1), '-' | '+') && self.at(2).is_ascii_digit())) { fl = true; s.push('e'); s.push(self.at(1)); self.p += 2; }
            else { break; }
        }
        if fl { Ok(T::Float(s.parse().unwrap())) }
        else { Ok(match s.parse() { Ok(i) => T::Int(i), Err(_) => T::Big(s) }) }
    }
    fn heredoc(&mut self) -> R<T> {
        self.p += 2;
        let mut dash = false; let mut squig = false;
        if self.at(0) == '-' { dash = true; self.p += 1; } else if self.at(0) == '~' { squig = true; self.p += 1; }
        let q = self.at(0);
        let quoted = q == '\'' || q == '"';
        if quoted { self.p += 1; }
        let id = self.word();
        if quoted { self.p += 1; }
        let _ = (&self.heredocs, dash);
        let mut i = self.nl_skip_to.unwrap_or_else(|| { let mut i = self.p; while i < self.src.len() && self.src[i] != '\n' { i += 1; } i + 1 });
        let mut lines: Vec<String> = vec![];
        loop {
            if i >= self.src.len() { return self.err(&format!("heredoc without its end '{id}'")); }
            let mut l = String::new();
            while i < self.src.len() && self.src[i] != '\n' { l.push(self.src[i]); i += 1; }
            i += 1;
            if l.trim() == id { break; }
            lines.push(l);
        }
        self.nl_skip_to = Some(i.min(self.src.len()));
        if squig {
            let ind = lines.iter().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
            for l in lines.iter_mut() { *l = l.chars().skip(ind).collect(); }
        }
        let mut body = lines.join("\n");
        if !lines.is_empty() { body.push('\n'); }
        if q == '\'' { return Ok(T::Str(vec![Part::S(body)])); }
        let mut sub = Lexer::new(&(body + "\0"));
        sub.line = self.line;
        Ok(T::Str(sub.string('\0', None, true)?))
    }
    /// Reads up to the closing character. `interp` enables escapes and `#{}`.
    fn string(&mut self, close: char, open: Option<char>, interp: bool) -> R<Vec<Part>> {
        let (pos, line) = (self.p.saturating_sub(1), self.line);
        let mut parts = vec![]; let mut s = String::new(); let mut depth = 0;
        let regex = close == '/' ;
        loop {
            if self.p >= self.src.len() { return Oops::new(pos, line, if close == '/' { "regular expression without its end".into() } else { format!("text without its closing {close}") }); }
            let c = self.at(0);
            if c == '\n' { self.line += 1; }
            if Some(c) == open { depth += 1; }
            if c == close { if depth == 0 { self.p += 1; break; } depth -= 1; }
            if c == '\\' {
                let n = self.at(1);
                self.p += 2;
                if !interp { if n == close || n == '\\' { s.push(n); } else { s.push('\\'); s.push(n); } continue; }
                if regex { if n != '/' { s.push('\\'); } s.push(n); continue; }
                match n {
                    'n' => s.push('\n'), 't' => s.push('\t'), 's' => s.push(' '), 'r' => s.push('\r'), '0' => s.push('\0'), 'e' => s.push('\x1b'),
                    '\n' => {}
                    'u' => { let mut h = String::new(); while h.len() < 4 { h.push(self.at(0)); self.p += 1; } s.push(u32::from_str_radix(&h, 16).ok().and_then(char::from_u32).unwrap_or('?')); }
                    'x' => { let mut h = String::new(); while h.len() < 2 && self.at(0).is_ascii_hexdigit() { h.push(self.at(0)); self.p += 1; } s.push(u8::from_str_radix(&h, 16).unwrap_or(0) as char); }
                    // %r{} has to keep regex escapes
                    x if open.is_some() || !"\"'`#\\".contains(x) && x.is_alphanumeric() => { if open.is_some() { s.push('\\'); } s.push(x); }
                    x => s.push(x),
                }
                continue;
            }
            if interp && c == '#' && self.at(1) == '{' {
                self.p += 2;
                if !s.is_empty() { parts.push(Part::S(std::mem::take(&mut s))); }
                parts.push(Part::Code(self.tokens(true)?));
                continue;
            }
            s.push(c); self.p += 1;
        }
        if !s.is_empty() || parts.is_empty() { parts.push(Part::S(s)); }
        Ok(parts)
    }
}
