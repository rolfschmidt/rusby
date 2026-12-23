//! `rusby doc NAME`: searches the reference in the README, which is part of the binary.
const REFERENCE: &str = include_str!("../README.md");

/// Entries as (names, text). An entry starts with `#### `.
fn entries() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = vec![];
    let mut open = false;
    for l in REFERENCE.lines().skip_while(|l| *l != "## Reference") {
        if let Some(h) = l.strip_prefix("#### ") { v.push((h.replace('`', ""), String::new())); open = true; continue; }
        if l.starts_with("### ") || l.starts_with("## ") { open = false; continue; }
        if open && !l.starts_with("```") { let t = &mut v.last_mut().unwrap().1; t.push_str(l); t.push('\n'); }
    }
    v
}
pub fn show(term: Option<&str>) -> i32 {
    let all = entries();
    let Some(term) = term else { for (n, _) in &all { println!("{n}"); } println!("\nrusby doc NAME shows an entry"); return 0; };
    let low = term.to_lowercase();
    let mut hits: Vec<_> = all.iter().filter(|e| e.0.to_lowercase().contains(&low)).collect();
    if hits.is_empty() { hits = all.iter().filter(|e| e.1.to_lowercase().contains(&low)).collect(); }
    if hits.is_empty() { println!("nothing found for {term}"); return 1; }
    for (n, t) in hits {
        println!("{n}");
        // blank lines are squeezed, examples and return values stay as they are
        let mut blank = true;
        for l in t.lines() { if l.is_empty() { if !blank { println!(); } blank = true; } else { println!("  {l}"); blank = false; } }
        if !blank { println!(); }
    }
    0
}
