#[global_allocator]
static POOL: alloc::Pool = alloc::Pool;

mod alloc; mod ast; mod builtins; mod convert; mod input; mod interp; mod lexer; mod parser; mod regex; mod value;
use std::io::Write;
use std::path::PathBuf;
use value::{Ctrl, Value};

const PRELUDE: &str = include_str!("prelude.rsb");
const USAGE: &str = "usage: rusby FILE            run a script\n       rusby -e CODE         run code from the command line\n       rusby check FILE...   only check the syntax\n       rusby convert FILE    print a Ruby/RSpec solution with `test` lines\n       rusby update          pull the latest version and rebuild";

fn main() {
    // deep recursion is common in puzzles, so the interpreter gets its own big stack
    let h = std::thread::Builder::new().stack_size(if cfg!(windows) { 1 << 30 } else { 4 << 30 }).spawn(run).unwrap();
    std::process::exit(h.join().unwrap_or(101));
}
fn read(f: &str) -> Result<String, i32> { std::fs::read_to_string(f).map(|t| t.replace("\r\n", "\n")).map_err(|e| { eprintln!("{f}: {e}"); 2 }) }
fn run() -> i32 {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (code, path) = match a.iter().map(|x| x.as_str()).collect::<Vec<_>>()[..] {
        ["-e", c] => (c.to_string(), "-e".to_string()),
        ["check", ref f @ ..] if !f.is_empty() => {
            let mut bad = 0;
            for f in f { match read(f) { Ok(t) => if let Err(e) = parser::parse(&t, 0) { println!("{f}: {e}"); bad += 1; }, Err(_) => bad += 1 } }
            println!("{} files, {} with errors", f.len(), bad);
            return (bad > 0) as i32;
        }
        ["convert", f] => { match read(f) { Ok(t) => { print!("{}", convert::convert(&t)); return 0; } Err(e) => return e } }
        ["-h" | "--help"] | [] => { println!("{USAGE}"); return 0; }
        ["update"] => {
            let dir = env!("CARGO_MANIFEST_DIR");
            let ok = |c: &mut std::process::Command| c.current_dir(dir).status().map_or(false, |s| s.success());
            return if ok(std::process::Command::new("git").args(["pull", "--ff-only"])) && ok(&mut std::process::Command::new("./setup.sh")) { 0 } else { eprintln!("update failed in {dir}"); 1 };
        }
        ["--version"] => { println!("rusby {}", env!("CARGO_PKG_VERSION")); return 0; }
        [f, ..] => match read(f) { Ok(t) => (t, f.to_string()), Err(e) => return e },
    };
    let i = interp::Interp::new(PathBuf::from(&path));
    let main = i.main.clone();
    let mut r = i.run(PRELUDE, 1 << 24, &main, &i.core[0]);
    if r.is_ok() {
        // an own helper next to the script or one level up extends the core
        for h in ["helper.rsb", "../helper.rsb"] { let p = i.script.parent().unwrap_or(std::path::Path::new("")).join(h); if path != "-e" && p.is_file() && r.is_ok() { if let Ok(t) = read(&p.to_string_lossy()) { r = i.run(&t, 0, &main, &i.core[0]); } break; } }
    }
    let r = r.and_then(|_| i.run(&code, 0, &main, &i.core[0]));
    let _ = i.out.borrow_mut().flush();
    match r {
        Ok(_) => 0,
        Err(Ctrl::Stop) => 1,
        Err(Ctrl::Raise(e)) => {
            let m = i.to_s(&e).unwrap_or_default(); let c = i.class_of(&e).name.str();
            let l = if let Value::Obj(o) = &e { i.to_s(&o.get(value::intern("line"))).unwrap_or_default() } else { String::new() };
            if &*c == "SyntaxError" { eprintln!("{path}: {m}"); } else { eprintln!("{path}:{l}: {m} ({c})"); }
            1
        }
        Err(_) => { eprintln!("{path}: break, next or return outside of a block or method"); 1 }
    }
}
