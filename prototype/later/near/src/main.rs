use serde_json::{json, Value}; use std::io::{Read, Write}; use std::time::Instant; use wasmtime::*;
const N: usize = 200_000; const B: usize = 512;
// compact row: [len][id][n] then n * [field][offset], then data. All u32. Fields 0 = type, 1 = version, the rest are strings.
fn u(b: &[u8], i: usize) -> u32 { u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) }
fn field(r: &[u8], f: u32) -> u32 { let n = u(r, 8) as usize; for k in 0..n { if u(r, 12 + k * 8) == f { return u(r, u(r, 16 + k * 8) as usize); } } u32::MAX }
const WAT: &str = r#"(module (memory (export "m") 64)
 (func $field (param $r i32) (param $f i32) (result i32) (local $p i32) (local $e i32)
  (local.set $p (i32.add (local.get $r) (i32.const 12))) (local.set $e (i32.add (local.get $p) (i32.shl (i32.load offset=8 (local.get $r)) (i32.const 3))))
  (block $no (loop $l (br_if $no (i32.ge_u (local.get $p) (local.get $e)))
    (if (i32.eq (i32.load (local.get $p)) (local.get $f)) (then (return (i32.load (i32.add (local.get $r) (i32.load offset=4 (local.get $p)))))))
    (local.set $p (i32.add (local.get $p) (i32.const 8))) (br $l))) (i32.const -1))
 (func (export "select") (param $p i32) (param $end i32) (param $out i32) (result i32) (local $c i32)
  (block $done (loop $l (br_if $done (i32.ge_u (local.get $p) (local.get $end)))
    (if (i32.and (i32.eq (call $field (local.get $p) (i32.const 0)) (i32.const 3)) (i32.lt_u (call $field (local.get $p) (i32.const 1)) (i32.const 5)))
      (then (i32.store (i32.add (local.get $out) (i32.shl (local.get $c) (i32.const 2))) (i32.load offset=4 (local.get $p))) (local.set $c (i32.add (local.get $c) (i32.const 1)))))
    (local.set $p (i32.add (local.get $p) (i32.load (local.get $p)))) (br $l))) (local.get $c)))"#;
fn main() {
    let mut r = fastrand::Rng::with_seed(1); let (mut js, mut bin, mut small) = (vec![], vec![], vec![]);
    for i in 0..N { let (t, v) = (r.u32(0..100), r.u32(0..10)); let strs: Vec<String> = (0..r.usize(16..40)).map(|_| format!("arn:aws:service:eu-west-1:123456789012:thing/{:016x}", r.u64(..))).collect();
        let mut o = serde_json::Map::new(); o.insert("id".into(), json!(i)); o.insert("type".into(), json!(t)); let mut sp = serde_json::Map::new(); for (k, s) in strs.iter().enumerate() { sp.insert(format!("PropertyNumber{k}"), json!(s)); } sp.insert("version".into(), json!(v)); o.insert("spec".into(), Value::Object(sp)); js.push(serde_json::to_vec(&o).unwrap());
        let n = strs.len() + 2; let mut d: Vec<u8> = vec![]; let base = 12 + n * 8; let mut dir = vec![]; for (k, s) in strs.iter().enumerate() { while d.len() % 4 != 0 { d.push(0); } dir.push((k as u32 + 10, (base + d.len()) as u32)); d.extend((s.len() as u32).to_le_bytes()); d.extend(s.as_bytes()); } while d.len() % 4 != 0 { d.push(0); } for (f, x) in [(0u32, t), (1, v)] { dir.push((f, (base + d.len()) as u32)); d.extend(x.to_le_bytes()); }
        let mut b: Vec<u8> = vec![]; for x in [(base + d.len()) as u32, i as u32, n as u32] { b.extend(x.to_le_bytes()); } for (f, o) in &dir { b.extend(f.to_le_bytes()); b.extend(o.to_le_bytes()); } b.extend(&d); bin.push(b);
        let mut s: Vec<u8> = vec![]; for x in [36u32, i as u32, 2, 0, 28, 1, 32, t, v] { s.extend(x.to_le_bytes()); } small.push(s); }
    println!("{N} objects, {:.1} KB each as JSON, {:.1} KB compact", js.iter().map(|x| x.len()).sum::<usize>() as f64 / N as f64 / 1e3, bin.iter().map(|x| x.len()).sum::<usize>() as f64 / N as f64 / 1e3);
    let rep = |n: &str, t: Instant, hits: usize| { let e = t.elapsed(); println!("{n:<58}{:>8.0} ms {:>11.0} objects/s  ({hits} selected)", e.as_secs_f64() * 1e3, N as f64 / e.as_secs_f64()); };
    { let (mut a, mut b) = std::os::unix::net::UnixStream::pair().unwrap(); let t = Instant::now(); let h = std::thread::scope(|s| { s.spawn(|| { for x in &js { a.write_all(&(x.len() as u32).to_le_bytes()).unwrap(); a.write_all(x).unwrap(); } a.shutdown(std::net::Shutdown::Write).unwrap(); }); let mut h = 0; let mut b = std::io::BufReader::with_capacity(1 << 20, &mut b); let mut l = [0u8; 4]; let mut buf = vec![]; while b.read_exact(&mut l).is_ok() { buf.resize(u32::from_le_bytes(l) as usize, 0); b.read_exact(&mut buf).unwrap(); let v: Value = serde_json::from_slice(&buf).unwrap(); if v["type"] == 3 && v["spec"]["version"].as_u64().unwrap() < 5 { h += 1; } } h }); rep("send everything to the controller (local socket, JSON)", t, h); }
    { let t = Instant::now(); let h = js.iter().filter(|x| { let v: Value = serde_json::from_slice(x).unwrap(); v["type"] == 3 && v["spec"]["version"].as_u64().unwrap() < 5 }).count(); rep("program inside the store, JSON", t, h); }
    { let t = Instant::now(); let h = bin.iter().filter(|b| field(b, 0) == 3 && field(b, 1) < 5).count(); rep("program inside the store, compact rows, native", t, h); }
    for fuel in [false, true] { let mut c = Config::new(); c.consume_fuel(fuel); let e = Engine::new(&c).unwrap(); let t = Instant::now(); let m = Module::new(&e, WAT).unwrap(); let comp = t.elapsed(); let l: Linker<()> = Linker::new(&e); let pre = l.instantiate_pre(&m).unwrap();
        for (name, rows) in [("whole rows copied in", &bin), ("only the declared fields copied in", &small)] { let mut s = Store::new(&e, ()); if fuel { s.set_fuel(u64::MAX).unwrap(); } let t = Instant::now(); let i = pre.instantiate(&mut s).unwrap(); let mem = i.get_memory(&mut s, "m").unwrap(); let f = i.get_typed_func::<(i32, i32, i32), i32>(&mut s, "select").unwrap(); let mut h = 0; let mut out = vec![0u8; B * 4];
            for ch in rows.chunks(B) { let mut p = 4096; { let d = mem.data_mut(&mut s); for r in ch { d[p..p + r.len()].copy_from_slice(r); p += r.len(); } } let c = f.call(&mut s, (4096, p as i32, 0)).unwrap() as usize; out[..c * 4].copy_from_slice(&mem.data(&s)[..c * 4]); h += c; } rep(&format!("WebAssembly{}, {name}", if fuel { " with a step limit" } else { "" }), t, h); if fuel && rows.len() == small.len() && name.starts_with("only") { println!("   steps used per object: {:.0}", (u64::MAX - s.get_fuel().unwrap()) as f64 / N as f64); } }
        let t = Instant::now(); for k in 0..20_000 { let mut s = Store::new(&e, ()); if fuel { s.set_fuel(100_000).unwrap(); } let i = pre.instantiate(&mut s).unwrap(); let mem = i.get_memory(&mut s, "m").unwrap(); let f = i.get_typed_func::<(i32, i32, i32), i32>(&mut s, "select").unwrap(); let r = &bin[k]; mem.data_mut(&mut s)[4096..4096 + r.len()].copy_from_slice(r); f.call(&mut s, (4096, 4096 + r.len() as i32, 0)).unwrap(); } println!("   fresh sandbox for one object: {:.1} us; compiling the program once: {:.1?}", t.elapsed().as_secs_f64() * 1e6 / 20_000.0, comp);
    }
    { // an endless program must be stopped
        let mut c = Config::new(); c.consume_fuel(true); let e = Engine::new(&c).unwrap(); let m = Module::new(&e, "(module (func (export \"f\") (loop $l (br $l))))").unwrap(); let mut s = Store::new(&e, ()); s.set_fuel(10_000_000).unwrap(); let i = Instance::new(&mut s, &m, &[]).unwrap(); let f = i.get_typed_func::<(), ()>(&mut s, "f").unwrap(); let t = Instant::now(); let r = f.call(&mut s, ()); println!("endless loop: stopped after {:.1?}: {}", t.elapsed(), r.is_err()); }
}
