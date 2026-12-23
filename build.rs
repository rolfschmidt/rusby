//! Collects every `s::name` reference from the sources and assigns fixed ids, so core
//! methods dispatch through a jump table instead of string comparisons.
use std::collections::BTreeSet;
use std::{env, fs, path::Path};

fn ruby_name(id: &str) -> String {
    let op = match id {
        "op_add" => "+", "op_sub" => "-", "op_mul" => "*", "op_div" => "/", "op_mod" => "%",
        "op_pow" => "**", "op_eq" => "==", "op_ne" => "!=", "op_lt" => "<", "op_gt" => ">",
        "op_le" => "<=", "op_ge" => ">=", "op_cmp" => "<=>", "op_eqq" => "===", "op_shl" => "<<",
        "op_shr" => ">>", "op_and" => "&", "op_or" => "|", "op_xor" => "^", "op_match" => "=~",
        "op_nmatch" => "!~", "op_idx" => "[]", "op_idxset" => "[]=", "op_neg" => "-@",
        "op_pos" => "+@", "op_not" => "!", "op_inv" => "~",
        _ => "",
    };
    if !op.is_empty() { return op.to_string(); }
    if let Some(b) = id.strip_suffix("_q") { return format!("{b}?"); }
    if let Some(b) = id.strip_suffix("_x") { return format!("{b}!"); }
    if let Some(b) = id.strip_suffix("_set_") { return format!("{b}="); }
    id.strip_suffix('_').unwrap_or(id).to_string()
}

fn main() {
    println!("cargo:rerun-if-changed=src");
    let mut ids = BTreeSet::new();
    for e in fs::read_dir("src").unwrap() {
        let p = e.unwrap().path();
        if p.extension().map_or(true, |x| x != "rs") { continue; }
        let t = fs::read_to_string(&p).unwrap();
        let b = t.as_bytes();
        for (i, _) in t.match_indices("s::") {
            if i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_' || b[i - 1] == b':') { continue; }
            let id: String = t[i + 3..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if !id.is_empty() && id != "NAMES" { ids.insert(id); }
        }
    }
    let mut out = String::new();
    let mut names = Vec::new();
    for id in &ids {
        out += &format!("pub const {id}: u32 = {};\n", names.len());
        names.push(ruby_name(id));
    }
    out += &format!("pub const NAMES: &[&str] = &{names:?};\n");
    let dst = Path::new(&env::var("OUT_DIR").unwrap()).join("syms.rs");
    fs::write(dst, out).unwrap();
}
