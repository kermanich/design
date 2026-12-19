//! A8: what do 100,000 resources cost in one process, at rest and at work?
use crate::types::rss_mib;
use redb::*;
use serde_json::json;
use std::time::Instant;
const RES: TableDefinition<u64, &[u8]> = TableDefinition::new("res");
const DUE: TableDefinition<(u64, u64), ()> = TableDefinition::new("due");
const AUDIT: TableDefinition<u64, &[u8]> = TableDefinition::new("audit");
fn row(i: u64, r: &mut fastrand::Rng) -> Vec<u8> {
    let tags: serde_json::Map<String, serde_json::Value> = (0..5).map(|k| (format!("tag-{k}"), json!(format!("value-{}", r.u32(..))))).collect();
    let spec: serde_json::Map<String, serde_json::Value> = (0..r.usize(8..30)).map(|k| (format!("PropertyNumber{k}"), json!(format!("arn:aws:service:eu-west-1:123456789012:thing/{:016x}", r.u64(..))))).collect();
    serde_json::to_vec(&json!({"id": i, "type": "AWS::X::Y", "namespace": "/org/team/app", "spec": spec, "status": {"live": spec, "tags": tags}})).unwrap()
}
pub fn main(dir: &str, n: u64) {
    let p = std::path::Path::new(dir).join("scale.redb"); let mut r = fastrand::Rng::with_seed(1); let r0 = rss_mib();
    let db = Builder::new().set_cache_size(32 << 20).create(&p).unwrap(); let t = Instant::now(); let mut bytes = 0;
    for c in 0..n.div_ceil(2000) { let w = db.begin_write().unwrap(); { let mut a = w.open_table(RES).unwrap(); let mut d = w.open_table(DUE).unwrap(); for i in c * 2000..((c + 1) * 2000).min(n) { let b = row(i, &mut r); bytes += b.len(); a.insert(i, b.as_slice()).unwrap(); d.insert((r.u64(0..86_400_000), i), ()).unwrap(); } } w.commit().unwrap(); }
    println!("loaded {n} resources, {:.0} MiB of JSON, in {:.1?}; file {:.0} MiB", bytes as f64 / 1048576.0, t.elapsed(), std::fs::metadata(&p).unwrap().len() as f64 / 1048576.0); drop(db);
    let t = Instant::now(); let db = Builder::new().set_cache_size(32 << 20).open(&p).unwrap(); println!("reopened in {:.1?}; at rest {:.1} MiB RSS (process baseline {r0:.1})", t.elapsed(), rss_mib());
    let t = Instant::now(); let rd = db.begin_read().unwrap(); let d = rd.open_table(DUE).unwrap(); let k = d.range((0, 0)..(60_000, 0)).unwrap().count(); println!("found the {k} timers due in the next minute in {:.1?}", t.elapsed());
    let t = Instant::now(); let a = rd.open_table(RES).unwrap(); let mut same = 0u64; for x in a.iter().unwrap() { let (_, v) = x.unwrap(); let v: serde_json::Value = serde_json::from_slice(v.value()).unwrap(); let (s, l) = (&v["spec"], &v["status"]["live"]); if s.as_object().unwrap().iter().all(|(k, x)| l[k] == *x) { same += 1; } }
    let e = t.elapsed(); println!("compared every resource with its last seen state on one core in {e:.1?} ({:.0}/s), {same} unchanged, {:.1} MiB RSS", n as f64 / e.as_secs_f64(), rss_mib()); drop(a); drop(d); drop(rd);
    for batch in [1u64, 50] { let t = Instant::now(); let m = if batch == 1 { 300 } else { 10_000 }; let mut seq = batch * 1_000_000; let mut i = 0; while i < m { let w = db.begin_write().unwrap(); { let mut a = w.open_table(RES).unwrap(); let mut u = w.open_table(AUDIT).unwrap(); for _ in 0..batch { let k = r.u64(0..n); let b = row(k, &mut r); a.insert(k, b.as_slice()).unwrap(); seq += 1; u.insert(seq, b"who what why before after".as_slice()).unwrap(); i += 1; } } w.commit().unwrap(); } println!("durable writes with their audit entry, {batch} per commit: {:.0}/s", m as f64 / t.elapsed().as_secs_f64()); }
    let me = std::env::current_exe().unwrap(); let mut v: Vec<_> = (0..20).map(|_| { let t = Instant::now(); std::process::Command::new(&me).arg("noop").output().unwrap(); t.elapsed() }).collect(); v.sort(); println!("starting an engine process: {:.1?} median", v[10]);
}
pub fn reopen(p: &str) { let r0 = rss_mib(); let t = Instant::now(); let db = Builder::new().set_cache_size(32 << 20).open(p).unwrap(); let rd = db.begin_read().unwrap(); let d = rd.open_table(DUE).unwrap(); let k = d.range((0, 0)..(60_000, 0)).unwrap().count(); println!("fresh process: open and find {k} due timers in {:.1?}, {:.1} MiB RSS (baseline {r0:.1})", t.elapsed(), rss_mib()); }
