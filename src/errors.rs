//! Shows errors with the line of the script, the open block, the way to the error and suggestions for typos.
use crate::interp::Interp;
use crate::value::{Value::*, *};
use std::io::IsTerminal;

/// Line numbers carry the number of their file in the upper bits. Files of the system (prelude, `eval`) start here.
pub const SYSTEM: u32 = 1 << 31;
pub const FILE_SHIFT: u32 = 20;
pub fn line_of(l: u32) -> usize { (l & ((1 << FILE_SHIFT) - 1)) as usize }

/// Syntax error. `pos` is a character position in the source.
pub struct Oops { pub pos: usize, pub line: u32, pub msg: String, pub hint: Option<(usize, u32, String)> }
impl Oops { pub fn new<X>(pos: usize, line: u32, msg: String) -> Result<X, Box<Oops>> { Err(Box::new(Oops { pos, line, msg, hint: None })) } }

/// Column of a position, if it really is in that line (text inside of a heredoc has its own positions).
fn column(src: &str, pos: usize, line: usize) -> Option<usize> {
    let mut l = 1; let mut c = 0;
    for (i, ch) in src.chars().enumerate() { if i == pos { break; } if ch == '\n' { l += 1; c = 0; } else { c += 1; } }
    if l == line { Some(c) } else { None }
}
/// The line with its neighbours and a mark below the column.
fn snippet(src: &str, line: usize, mark: Option<(usize, usize)>, notes: &[(usize, String)]) -> String {
    let color = std::io::stderr().is_terminal();
    let (red, off) = if color { ("\x1b[31m", "\x1b[0m") } else { ("", "") };
    let lines: Vec<&str> = src.lines().collect();
    let mut show: Vec<usize> = (line.saturating_sub(1).max(1)..=line + 1).chain(notes.iter().map(|n| n.0)).filter(|l| *l <= lines.len() && *l > 0).collect();
    show.sort(); show.dedup();
    // blank lines around the error say nothing
    show.retain(|l| *l == line || !lines[l - 1].trim().is_empty());
    let w = show.last().map_or(1, |l| l.to_string().len());
    let mut o = String::new(); let mut last = 0;
    for l in show {
        if last > 0 && l > last + 1 { o += &format!("  {:>w$} |\n", "..."); }
        last = l;
        let text: String = lines[l - 1].chars().take(160).collect();
        let note = notes.iter().find(|n| n.0 == l).map_or(String::new(), |n| format!("   {red}<- {}{off}", n.1));
        o += &format!("{} {l:>w$} | {text}{note}\n", if l == line { ">" } else { " " });
        if l == line { if let Some((c, n)) = mark { if c < 160 { let pad: String = lines[l - 1].chars().take(c).map(|x| if x == '\t' { '\t' } else { ' ' }).collect(); o += &format!("  {:>w$} | {pad}{red}{}{off}\n", "", "^".repeat(n.max(1))); } } }
    }
    o
}
/// Text of all syntax errors of a file, without its name in front.
pub fn syntax(name: &str, src: &str, errors: &[Box<Oops>]) -> String {
    let last = src.lines().count().max(1);
    errors.iter().map(|e| {
        let line = line_of(e.line).min(last);
        let chars: Vec<char> = src.chars().collect();
        let len = chars[e.pos.min(chars.len())..].iter().take_while(|c| c.is_alphanumeric() || **c == '_').count().max(1);
        let mark = column(src, e.pos, line).map(|c| (c, len));
        let notes: Vec<_> = e.hint.iter().map(|h| (line_of(h.1), h.2.clone())).collect();
        format!("{name}:{line}: syntax error, {}\n\n{}", e.msg, snippet(src, line, mark, &notes))
    }).collect::<Vec<_>>().join("\n")
}

fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut m = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() { m[i][0] = i; } for j in 0..=b.len() { m[0][j] = j; }
    for i in 1..=a.len() { for j in 1..=b.len() {
        m[i][j] = (m[i - 1][j] + 1).min(m[i][j - 1] + 1).min(m[i - 1][j - 1] + (a[i - 1] != b[j - 1]) as usize);
        // swapped letters are one typo
        if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] { m[i][j] = m[i][j].min(m[i - 2][j - 2] + 1); }
    } }
    m[a.len()][b.len()]
}

impl Interp {
    fn suggestion(&self, o: &ObjT) -> Option<String> {
        let Sym(missing) = o.get(intern("missing")) else { return None }; let missing = missing.str();
        let constant = missing.starts_with(|c: char| c.is_uppercase());
        let mut names: Vec<String> = vec![];
        if constant { names.extend(self.core[0].consts.borrow().keys().map(|k| k.str().to_string())); }
        else {
            let recv = o.get(intern("receiver")); let mut l = vec![];
            if let Class(c) = &recv { let mut c = Some(c.clone()); while let Some(x) = c { names.extend(x.smethods.borrow().keys().map(|k| k.str().to_string())); c = x.sup.clone(); } }
            self.mro(self.class_of(&recv), &mut l);
            for c in l { names.extend(c.methods.borrow().keys().map(|k| k.str().to_string())); if let Some(f) = c.struct_fields() { names.extend(f.iter().map(|k| k.str().to_string())); } }
            if &*self.class_of(&recv.clone()).name.str() == "Object" || matches!(recv, Class(_)) { names.extend(self.names.borrow().iter().cloned()); }
            names.extend(s::NAMES.iter().filter(|n| n.starts_with(|c: char| c.is_alphabetic()) && !n.ends_with('=')).map(|n| n.to_string()));
        }
        let max = if missing.chars().count() < 4 { 1 } else { 2 };
        // on a tie the first one wins, own names come before built-in ones
        names.into_iter().filter(|n| **n != *missing).map(|n| (distance(&n, &missing), n)).filter(|x| x.0 <= max && x.0 < x.1.len()).min_by_key(|x| x.0).map(|x| x.1)
    }
    fn place(&self, l: u32) -> String { format!("{}:{}", self.sources.borrow().get((l >> FILE_SHIFT) as usize).map_or("?", |s| &s.0), line_of(l)) }
    /// Full text for an error that nobody rescued.
    pub fn report(&self, e: &Value) -> String {
        let Obj(o) = e else { return String::new() };
        let msg = self.to_s(e).unwrap_or_default(); let class = o.class.name.str();
        if &*class == "SyntaxError" && matches!(o.get(intern("rendered")), Bool(true)) { return msg; }
        let Int(line) = o.get(intern("line")) else { return format!("{msg} ({class})\n") }; let line = line as u32;
        let hint = self.suggestion(o).map_or(String::new(), |s| format!(", did you mean '{s}'?"));
        let mut t = format!("{}: {msg}{hint} ({class})\n", self.place(line));
        if let Some((_, src)) = self.sources.borrow().get((line >> FILE_SHIFT) as usize) {
            let mark = if let Sym(m) = o.get(intern("missing")) { let text = src.lines().nth(line_of(line).saturating_sub(1)).unwrap_or(""); let m = m.str(); let word = |c: Option<char>| c.map_or(false, |c| c.is_alphanumeric() || c == '_'); text.match_indices(&*m).find(|(i, _)| !word(text[..*i].chars().last()) && !word(text[i + m.len()..].chars().next())).map(|(i, _)| (text[..i].chars().count(), m.chars().count())) } else { None };
            t += &format!("\n{}", snippet(src, line_of(line), mark, &[]));
        }
        // events from the inside out: numbers are lines of calls, texts are methods that were left
        let mut way = vec![]; let mut cur = Some(line);
        if let Arr(l) = o.get(intern("trace")) { for x in l.borrow().iter() { match x { Int(l) => if cur.is_none() { cur = Some(*l as u32); }, Str(m) => if let Some(l) = cur.take() { way.push(format!("{} in {}", self.place(l), m.s.borrow())); }, _ => {} } } }
        if way.is_empty() { return t; }
        if let Some(l) = cur { way.push(self.place(l)); }
        t.push('\n');
        let n = way.len();
        for (i, w) in way.iter().enumerate() { if n > 12 && i == 8 { t += &format!("  ... {} more\n", n - 10); } if n <= 12 || i < 8 || i >= n - 2 { t += &format!("  {w}\n"); } }
        t
    }
}
