#[global_allocator]
static POOL: alloc::Pool = alloc::Pool;

mod alloc; mod ast; mod bigint; mod builtins; mod convert; mod decimal; mod doc; mod errors; mod find; mod hot; mod input; mod intloop; mod jit; mod json; mod interp; mod lexer; mod list; mod parallel; mod parser; mod regex; mod text; mod value; mod z3;
use std::io::Write;
use std::path::PathBuf;
use value::Ctrl;

const PRELUDE: &str = include_str!("prelude.rsb");
const USAGE: &str = "usage: rusby FILE            run a script, the ending .rsb is optional\n       rusby DIR             run all scripts of a folder, `rusby .` for the current one\n       rusby -e CODE         run code from the command line\n       rusby check FILE...   only check the syntax\n       rusby convert FILE    print a Ruby/RSpec solution with `test` lines\n       rusby doc [NAME]      explain a built-in function with its return value\n       rusby update          pull the latest version and rebuild";

fn main() {
    const _: () = assert!(std::mem::size_of::<value::Value>() == 16 && std::mem::size_of::<value::Res>() == 16 && std::mem::size_of::<Option<value::Value>>() == 16);
    assert!(value::Value::count_works(), "this Rust version stores reference counters differently");
    // the kind of Z3 values, seen from a neighbour that is easier to make
    assert!(unsafe { *(&value::mk_enum(value::Value::Nil, value::Id(0), vec![]) as *const value::Value as *const u64) } == value::Value::Z3_KIND as u64 - 2, "the kinds of values have changed");
    debug_assert!(matches!(unsafe { std::mem::transmute::<[u64; 2], value::Value>([0, 0]) }, value::Value::Nil));
    // deep recursion is common in puzzles, so the interpreter gets its own big stack
    let h = std::thread::Builder::new().stack_size(if cfg!(windows) { 1 << 30 } else { 4 << 30 }).spawn(run).unwrap();
    std::process::exit(h.join().unwrap_or(101));
}
fn same(a: &std::path::Path, b: &std::path::Path) -> bool { a.canonicalize().ok().zip(b.canonicalize().ok()).map_or(false, |(a, b)| a == b) }
fn read(f: &str) -> Result<String, i32> { std::fs::read_to_string(f).map(|t| t.replace("\r\n", "\n")).map_err(|e| { eprintln!("{f}: {e}"); 2 }) }
/// Runs several scripts or whole folders one after the other, each in its own process. A failure does not stop the rest.
fn run_all(args: &[&str]) -> i32 {
    let mut files: Vec<PathBuf> = vec![];
    for a in args {
        let p = PathBuf::from(script(a));
        if !p.is_dir() { files.push(p); continue; }
        let Ok(dir) = std::fs::read_dir(&p) else { eprintln!("{a}: cannot read folder"); return 2 };
        // day00 is the template for new days, helper.rsb is loaded by every script anyway
        let mut l: Vec<PathBuf> = dir.flatten().map(|e| e.path()).filter(|f| f.extension().map_or(false, |e| e == "rsb") && !matches!(f.file_stem().and_then(|s| s.to_str()), Some("day00" | "helper"))).collect();
        l.sort();
        files.extend(l);
    }
    if files.is_empty() { eprintln!("no .rsb files found"); return 2; }
    let Ok(exe) = std::env::current_exe() else { eprintln!("cannot find the rusby binary"); return 2 };
    let t = std::time::Instant::now();
    let bad: Vec<String> = files.iter().filter(|f| !std::process::Command::new(&exe).arg(f).status().map_or(false, |s| s.success())).map(|f| f.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
    println!("\n{} files, {} ok, {} failed, {:.3}s", files.len(), files.len() - bad.len(), bad.len(), t.elapsed().as_secs_f64());
    if !bad.is_empty() { println!("failed: {}", bad.join(", ")); }
    !bad.is_empty() as i32
}
/// `day01` means `day01.rsb`, unless a file or folder has exactly that name.
fn script(name: &str) -> String { let full = format!("{name}.rsb"); if !std::path::Path::new(name).exists() && std::path::Path::new(&full).is_file() { full } else { name.to_string() } }
fn run() -> i32 {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (code, path) = match a.iter().map(|x| x.as_str()).collect::<Vec<_>>()[..] {
        ["-e", c] => (c.to_string(), "-e".to_string()),
        ["check", ref f @ ..] if !f.is_empty() => {
            let mut bad = 0;
            for f in f { match read(f) { Ok(t) => if let Err(e) = parser::parse(&t, 0) { println!("{}", errors::syntax(f, &t, &e)); bad += 1; }, Err(_) => bad += 1 } }
            println!("{} files, {} with errors", f.len(), bad);
            return (bad > 0) as i32;
        }
        ["convert", f] => { match read(f) { Ok(t) => { print!("{}", convert::convert(&t)); return 0; } Err(e) => return e } }
        ["doc"] => return doc::show(None),
        ["doc", t] => return doc::show(Some(t)),
        ["-h" | "--help"] | [] => { println!("{USAGE}"); return 0; }
        ["update"] => {
            let dir = env!("CARGO_MANIFEST_DIR");
            let ok = |c: &mut std::process::Command| c.current_dir(dir).status().map_or(false, |s| s.success());
            return if ok(std::process::Command::new("git").args(["pull", "--ff-only"])) && ok(&mut std::process::Command::new("./setup.sh")) { 0 } else { eprintln!("update failed in {dir}"); 1 };
        }
        ["--version"] => { println!("rusby {}", env!("CARGO_PKG_VERSION")); return 0; }
        ref f if f.len() > 1 || std::path::Path::new(f[0]).is_dir() => return run_all(f),
        [f, ..] => { let f = script(f); match read(&f) { Ok(t) => (t, f), Err(e) => return e } },
    };
    let i = interp::Interp::new(PathBuf::from(&path));
    let main = i.main.clone();
    // too few arguments for a core method end up here as a panic
    let known = &i as *const interp::Interp as usize;
    std::panic::set_hook(Box::new(move |p| {
        let i = unsafe { &*(known as *const interp::Interp) };
        let m = p.payload().downcast_ref::<String>().cloned().or(p.payload().downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
        let e = if m.contains("index out of bounds") { i.exc("ArgumentError", "missing arguments for a built-in method".into()) } else { i.exc("StandardError", format!("internal error of rusby: {m} ({})", p.location().map_or(String::new(), |l| l.to_string()))) };
        if let Ok(mut o) = i.out.try_borrow_mut() { let _ = o.flush(); }
        eprint!("{}", i.report(&e));
        std::process::exit(1);
    }));
    let mut r = i.run(PRELUDE, None, &main, &i.core[0]);
    if r.is_ok() {
        // helper files extend the core, first the one for all years, then the one next to the script
        for h in ["../helper.rsb", "helper.rsb"] { let p = i.script.parent().unwrap_or(std::path::Path::new("")).join(h); if path != "-e" && p.is_file() && r.is_ok() && !same(&p, &i.script) { if let Ok(t) = read(&p.to_string_lossy()) { *i.cur_file.borrow_mut() = p.clone(); r = i.run(&t, Some(&p.to_string_lossy()), &main, &i.core[0]); *i.cur_file.borrow_mut() = i.script.clone(); } } }
    }
    let r = r.and_then(|_| i.run(&code, Some(&path), &main, &i.core[0]));
    let _ = i.out.borrow_mut().flush();
    let Err(e) = r else { return 0 };
    match *e {
        Ctrl::Stop => 1,
        Ctrl::Raise(e) => { eprint!("{}", i.report(&e)); 1 }
        _ => { eprintln!("{path}: break, next or return outside of a block or method"); 1 }
    }
}
