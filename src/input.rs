//! Puzzle input: `file` and `file_test`, downloaded once from adventofcode.com and cached next to the script.
use crate::interp::Interp;
use crate::regex::Regex;
use crate::value::{Value::*, *};
use std::io::Write;
use std::process::{Command, Stdio};

impl Interp {
    pub fn input(&self, me: &Value, test: bool) -> Res {
        self.test_input.set(test);
        let base = match me { Class(c) => c.name.str().to_lowercase(), _ => String::new() };
        let base = if base.is_empty() || base == "helper" { self.script.file_stem().map_or(String::new(), |s| s.to_string_lossy().to_lowercase().replace("_spec", "")) } else { base };
        let path = self.script.parent().unwrap_or(std::path::Path::new(".")).join(format!("{base}{}.txt", if test { "_test" } else { "" }));
        let key = Value::str(&path.to_string_lossy());
        if let Some(v) = self.files.borrow().get(&key) { return Ok(self.dup(v)); }
        if !path.exists() {
            let body = if test { example(&self.download(&base, "")?).ok_or(()).or_else(|_| self.err("StandardError", "example not found on the puzzle page"))? } else { self.download(&base, "/input")? };
            if let Err(e) = std::fs::write(&path, body) { return self.err("StandardError", format!("{}: {e}", path.display())); }
        }
        let t = match std::fs::read_to_string(&path) { Ok(t) => t.replace("\r\n", "\n"), Err(e) => return self.err("StandardError", format!("{}: {e}", path.display())) };
        let v = Value::str(t.strip_suffix('\n').unwrap_or(&t));
        self.files.borrow_mut().insert(key, v.clone());
        Ok(self.dup(&v))
    }
    fn download(&self, day: &str, ext: &str) -> Res<String> {
        let full = self.script.canonicalize().unwrap_or(self.script.clone()).to_string_lossy().to_string();
        let year = Regex::new(r"(?<!\d)20\d\d(?!\d)", "").ok().and_then(|r| r.all(&full).last().map(|c| { let (a, b) = c[0].unwrap(); full[a..b].to_string() }));
        let num = day.trim_start_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok();
        let (Some(year), Some(num)) = (year, num) else { return self.err("StandardError", format!("no input file for {day}, and no year and day in {full} to download it")) };
        let Ok(session) = std::env::var("AOC_SESSION") else { return self.err("StandardError", "no session token set: export AOC_SESSION=\"...\"") };
        if session.contains(['"', '\n', '\\']) { return self.err("StandardError", "AOC_SESSION contains invalid characters"); }
        let host = std::env::var("AOC_URL").unwrap_or("https://adventofcode.com".into());
        // the token goes through stdin, so it never shows up in the process list
        let run = || -> std::io::Result<std::process::Output> {
            let mut c = Command::new("curl").args(["-sS", "--fail", "-A", "rusby", "-K", "-", &format!("{host}/{year}/day/{num}{ext}")]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
            c.stdin.take().unwrap().write_all(format!("header = \"Cookie: session={session}\"\n").as_bytes())?;
            c.wait_with_output()
        };
        match run() { Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).into_owned()), Ok(o) => self.err("StandardError", format!("download failed: {}", String::from_utf8_lossy(&o.stderr).trim())), Err(e) => self.err("StandardError", format!("cannot run curl: {e}")) }
    }
}
/// First code block of the puzzle page.
fn example(html: &str) -> Option<String> {
    let r = Regex::new(r"<pre><code>(.*?)</code></pre>", "im").ok()?;
    let c = r.at(html, 0)?; let (a, b) = c[1]?;
    let t = Regex::new(r"</?\w+>", "").ok()?; let (s, mut o, mut p) = (&html[a..b], String::new(), 0);
    for m in t.all(s) { let (x, y) = m[0].unwrap(); o += &s[p..x]; p = y; }
    o += &s[p..];
    Some(o.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&amp;", "&").trim_end().to_string())
}
