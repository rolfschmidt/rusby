//! Rewrites `RSpec.describe` blocks into `test` lines. Everything else stays as it is.
pub fn convert(src: &str) -> String {
    let Some(at) = src.find("\nRSpec.describe ").map(|i| i + 1).or(if src.starts_with("RSpec.describe ") { Some(0) } else { None }) else { return src.into() };
    let (head, spec) = src.split_at(at);
    let mut out = head.to_string();
    let mut rest = spec;
    while let Some(p) = rest.find("expect(") {
        let off = rest[..p].rfind('\n').map_or(0, |i| i + 1);
        let comment = rest[off..p].trim_start().starts_with('#');
        let a = p + 7;
        let Some(b) = close(&rest[a..]).map(|i| a + i) else { break };
        let tail = &rest[b + 1..];
        let Some(e) = tail.strip_prefix(".to eq(") else { rest = tail; continue };
        let Some(c) = close(e) else { break };
        let eol = e[c + 1..].find('\n').map_or(e.len(), |i| c + 1 + i);
        if comment { out += "# "; }
        let val = e[..c].trim();
        out += &format!("test {} == {}{}\n", &rest[a..b], if val.starts_with('{') { format!("({val})") } else { val.to_string() }, e[c + 1..eol].trim_end());
        rest = &e[eol..];
    }
    out
}
/// Position of the matching closing parenthesis, aware of strings.
fn close(s: &str) -> Option<usize> {
    let (mut d, mut q, mut esc) = (0, None, false);
    for (i, c) in s.char_indices() {
        if esc { esc = false; continue; }
        if c == '\\' { esc = true; continue; }
        match q { Some(x) => if c == x { q = None; }, None => match c { '\'' | '"' => q = Some(c), '(' | '[' | '{' => d += 1, ')' if d == 0 => return Some(i), ')' | ']' | '}' => d -= 1, _ => {} } }
    }
    None
}
