//! `Parallel.map` with forked processes, like the Ruby gem. Values are not thread safe, a fork gives every worker
//! its own copy. Results travel back through a pipe, changes to other variables stay in the worker.
use crate::interp::Interp;
use crate::value::{Value::*, *};
use std::cell::Cell;
use std::ffi::{c_int, c_void};
use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

extern "C" {
    fn fork() -> c_int; fn pipe(fds: *mut c_int) -> c_int; fn waitpid(pid: c_int, st: *mut c_int, opt: c_int) -> c_int; fn _exit(code: c_int) -> !;
    fn mmap(a: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void; fn munmap(a: *mut c_void, len: usize) -> c_int; fn close(fd: c_int) -> c_int;
}
thread_local! { static WORKER: Cell<bool> = const { Cell::new(false) }; }

impl Interp {
    pub fn parallel_map(&self, items: Vec<Value>, workers: usize, b: &Rc<ProcT>) -> Res<Vec<Value>> {
        let n = workers.min(items.len());
        // a worker does not fork again
        if n < 2 || WORKER.get() { return items.into_iter().map(|x| self.call1(b, x)).collect(); }
        let _ = self.out.borrow_mut().flush();
        let ids = self.ids.get();
        unsafe {
            // shared counter: every worker takes the next free item
            let shared = mmap(std::ptr::null_mut(), 4096, 3, 0x21, -1, 0);
            if shared as isize == -1 { return self.err("StandardError", "Parallel: mmap failed"); }
            let next = &*(shared as *const AtomicUsize);
            let mut kids = vec![];
            let mut failed = false;
            for _ in 0..n {
                let mut fd = [0; 2];
                if pipe(fd.as_mut_ptr()) != 0 { failed = true; break; }
                match fork() {
                    -1 => { close(fd[0]); close(fd[1]); failed = true; break; }
                    0 => {
                        WORKER.set(true); close(fd[0]);
                        let mut o = vec![];
                        loop {
                            let i = next.fetch_add(1, SeqCst);
                            if i >= items.len() { break; }
                            let mut e = vec![];
                            let r = self.call1(b, items[i].clone()).and_then(|v| self.pack(&v, ids, &mut e, 0));
                            let ok = r.is_ok();
                            if let Err(x) = r {
                                e.clear();
                                let x = match *x { Ctrl::Raise(x) => x, _ => self.exc("StandardError", "Parallel: break, return or exit is not possible here".into()) }; if let Obj(o) = &x { o.iv.borrow_mut().retain(|v| &*v.0.str() != "receiver"); }
                                if self.pack(&x, ids, &mut e, 0).is_err() { e.clear(); let _ = self.pack(&self.exc("StandardError", self.to_s(&x).unwrap_or_default()), ids, &mut e, 0); }
                                next.store(items.len(), SeqCst);
                            }
                            o.extend((i as u64).to_le_bytes()); o.push(ok as u8); o.extend(e);
                            if !ok { break; }
                        }
                        let _ = self.out.borrow_mut().flush();
                        let ok = std::fs::File::from_raw_fd(fd[1]).write_all(&o).is_ok();
                        _exit(!ok as c_int)
                    }
                    pid => { close(fd[1]); kids.push((pid, fd[0])); }
                }
            }
            if failed { next.store(items.len(), SeqCst); }
            let mut out: Vec<Option<Value>> = vec![None; items.len()];
            let mut error: Option<(usize, Value)> = None;
            for (pid, fd) in kids {
                let mut d = vec![]; let _ = std::fs::File::from_raw_fd(fd).read_to_end(&mut d);
                let mut st = 0; waitpid(pid, &mut st, 0);
                if st != 0 { failed = true; continue; }
                let mut p = 0;
                while p < d.len() {
                    let i = num(&d, &mut p) as usize; let ok = d[p] == 1; p += 1;
                    let v = self.unpack(&d, &mut p);
                    if ok { out[i] = Some(v); } else if error.as_ref().map_or(true, |e| i < e.0) { error = Some((i, v)); }
                }
            }
            munmap(shared, 4096);
            if let Some((_, e)) = error { return Err(Box::new(Ctrl::Raise(e))); }
            match out.into_iter().collect::<Option<Vec<_>>>() { Some(v) if !failed => Ok(v), _ => self.err("StandardError", "Parallel: a worker process failed") }
        }
    }

    fn pack(&self, v: &Value, ids: u32, o: &mut Vec<u8>, depth: u32) -> Res<()> {
        if depth > 500 { return self.err("StandardError", "Parallel: result is nested too deeply"); }
        let word = |o: &mut Vec<u8>, i: u64| o.extend(i.to_le_bytes());
        let text = |o: &mut Vec<u8>, t: &str| { o.extend((t.len() as u64).to_le_bytes()); o.extend(t.as_bytes()); };
        // classes that existed before the fork have the same address in the parent
        let class = |o: &mut Vec<u8>, c: &Rc<ClassT>| -> Res<()> { if c.id > ids { return self.err("StandardError", "Parallel: result uses a class that was created in the block"); } o.extend((Rc::as_ptr(c) as usize as u64).to_le_bytes()); Ok(()) };
        match v {
            Nil => o.push(0), Bool(b) => o.push(1 + *b as u8), Int(i) => { o.push(3); word(o, *i as u64) } Float(f) => { o.push(4); word(o, f.to_bits()) }
            Sym(s) => { o.push(5); text(o, &s.str()) } Str(s) => { o.push(6); text(o, &s.s.borrow()) }
            Arr(l) => { let l = l.borrow(); o.push(7); word(o, l.len() as u64); for x in l.iter() { self.pack(x, ids, o, depth + 1)?; } }
            Hash(h) | Set(h) => {
                if h.def_proc.borrow().is_some() { return self.err("TypeError", "Parallel: a hash with a default block cannot be returned"); }
                let m = h.m.borrow(); o.push(if let Set(_) = v { 10 } else { 8 + h.grid as u8 }); word(o, m.len() as u64); self.pack(&h.def.borrow(), ids, o, depth + 1)?;
                for (k, x) in m.iter() { self.pack(k, ids, o, depth + 1)?; self.pack(x, ids, o, depth + 1)?; }
            }
            Vec2(p) => { o.push(11); self.pack(&p.x.get().v(), ids, o, depth + 1)?; self.pack(&p.y.get().v(), ids, o, depth + 1)?; }
            Range(r) => { o.push(12); o.push(r.2 as u8); self.pack(&r.0, ids, o, depth + 1)?; self.pack(&r.1, ids, o, depth + 1)?; }
            Obj(x) => { o.push(13); class(o, &x.class)?; let l = x.iv.borrow(); word(o, l.len() as u64); for (k, y) in l.iter() { text(o, &k.str()); self.pack(y, ids, o, depth + 1)?; } }
            Class(c) => { o.push(14); class(o, c)?; }
            Big(b) => { o.push(15); text(o, &b.text(10)); }
            Dec(d) => { o.push(16); text(o, &d.text()); }
            _ => return self.err("TypeError", format!("Parallel: {} cannot be returned from the block", self.class_of(v).name.str())),
        }
        Ok(())
    }
    fn unpack(&self, d: &[u8], p: &mut usize) -> Value {
        let t = d[*p]; *p += 1;
        let text = |p: &mut usize| { let n = num(d, p) as usize; let s = String::from_utf8_lossy(&d[*p..*p + n]).into_owned(); *p += n; s };
        let class = |p: &mut usize| unsafe { let c = num(d, p) as usize as *const ClassT; Rc::increment_strong_count(c); Rc::from_raw(c) };
        match t {
            0 => Nil, 1 => Bool(false), 2 => Bool(true), 3 => Int(num(d, p) as i64), 4 => Float(f64::from_bits(num(d, p))), 5 => Value::sym(&text(p)), 6 => Value::string(text(p)),
            7 => { let n = num(d, p); Value::arr((0..n).map(|_| self.unpack(d, p)).collect()) }
            8..=10 => { let n = num(d, p); let def = self.unpack(d, p); let mut m = OMap::default(); for _ in 0..n { let k = self.unpack(d, p); let v = self.unpack(d, p); m.insert(k, v); } let h = HashObj::new(m, t == 9); *h.def.borrow_mut() = def; if t == 10 { Set(Rc::new(h)) } else { Hash(Rc::new(h)) } }
            11 => { let (x, y) = (self.unpack(d, p), self.unpack(d, p)); Value::vec2(Num::of(&x).unwrap(), Num::of(&y).unwrap()) }
            12 => { let ex = d[*p] == 1; *p += 1; let a = self.unpack(d, p); let b = self.unpack(d, p); Range(Rc::new((a, b, ex))) }
            13 => { let c = class(p); let n = num(d, p); let iv = (0..n).map(|_| { let k = intern(&text(p)); (k, self.unpack(d, p)) }).collect(); Obj(Rc::new(ObjT { class: c, iv: std::cell::RefCell::new(iv) })) }
            16 => crate::decimal::Decimal::parse(&text(p)).map_or(Nil, |d| Dec(Rc::new(d))),
            15 => crate::bigint::BigInt::parse(&text(p), 10).map_or(Nil, |b| b.value()),
            _ => Class(class(p)),
        }
    }
}
fn num(d: &[u8], p: &mut usize) -> u64 { let v = u64::from_le_bytes(d[*p..*p + 8].try_into().unwrap()); *p += 8; v }
