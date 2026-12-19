//! A5 + A6: one branch with pinned packages feeding many installations, and Git carrying workflow state.
//! Uses the real git program on throwaway local repositories. Nothing leaves this machine.
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

pub static GIT_CALLS: AtomicU64 = AtomicU64::new(0);
#[derive(Clone)]
pub struct Git { pub dir: PathBuf }
type Files = BTreeMap<String, String>;
impl Git {
    fn raw(&self, args: &[&str], input: Option<&[u8]>) -> Result<Vec<u8>, String> {
        GIT_CALLS.fetch_add(1, Relaxed);
        let mut c = Command::new("git"); c.arg("--git-dir").arg(&self.dir).args(args).env_clear().env("PATH", std::env::var("PATH").unwrap()).env("HOME", "/nonexistent")
            .env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut p = c.spawn().map_err(|e| e.to_string())?; let mut si = p.stdin.take().unwrap(); if let Some(i) = input { si.write_all(i).ok(); } drop(si);
        let o = p.wait_with_output().unwrap(); if o.status.success() { Ok(o.stdout) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
    }
    pub fn s(&self, args: &[&str]) -> Result<String, String> { self.raw(args, None).map(|o| String::from_utf8_lossy(&o).trim().to_string()) }
    pub fn bare(dir: &Path) -> Git { std::fs::create_dir_all(dir).unwrap(); let g = Git { dir: dir.into() }; g.s(&["init", "-q", "--bare", "-b", "main"]).unwrap(); g }
    /// Writes a commit holding exactly `files` on a local ref and returns its hash.
    pub fn commit(&self, refname: &str, parent: Option<&str>, files: &Files, msg: &str) -> String {
        let mut b: Vec<u8> = vec![]; write!(b, "commit {refname}\ncommitter proto <proto@example.invalid> {} +0000\ndata {}\n{msg}\n", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(), msg.len()).unwrap();
        if let Some(p) = parent { writeln!(b, "from {p}").unwrap(); } b.extend(b"deleteall\n");
        for (p, c) in files { write!(b, "M 100644 inline {p}\ndata {}\n", c.len()).unwrap(); b.extend(c.as_bytes()); b.push(b'\n'); }
        self.raw(&["fast-import", "--quiet", "--force"], Some(&b)).unwrap(); self.s(&["rev-parse", refname]).unwrap()
    }
    pub fn files(&self, commit: &str, prefix: &str) -> Result<Files, String> {
        let l = self.s(&["ls-tree", "-r", "--format=%(objectname) %(path)", commit, "--", prefix])?; let mut f = Files::new(); if l.is_empty() { return Ok(f); }
        let ids: String = l.lines().map(|x| format!("{}\n", &x[..40])).collect(); let o = self.raw(&["cat-file", "--batch"], Some(ids.as_bytes()))?; let mut i = 0;
        for x in l.lines() { let e = i + o[i..].iter().position(|c| *c == b'\n').unwrap(); let n: usize = std::str::from_utf8(&o[i..e]).unwrap().rsplit(' ').next().unwrap().parse().unwrap(); f.insert(x[41..].to_string(), String::from_utf8_lossy(&o[e + 1..e + 1 + n]).into()); i = e + n + 2; }
        Ok(f)
    }
    pub fn tree(&self, commit: &str, path: &str) -> Result<String, String> { self.s(&["rev-parse", "--verify", "-q", &format!("{commit}:{path}")]) }
}

// ---------------------------------------------------------------- sync
#[derive(Clone, Debug, Default)]
pub struct Owned { pub path: String, pub ns: String, pub input: String, pub res: BTreeMap<String, Value>, pub pins: BTreeMap<String, String> }
#[derive(Default)]
pub struct Inst { pub name: String, pub last: BTreeMap<String, String>, pub targets: BTreeMap<String, Owned>, pub plans: u32, pub detached: BTreeMap<String, Owned>, pub remember: bool }
fn merge(a: &mut Value, b: &Value) { match (a, b) { (Value::Object(x), Value::Object(y)) => for (k, v) in y { merge(x.entry(k.clone()).or_insert(Value::Null), v) }, (a, b) => *a = b.clone() } }
fn yaml(s: &str) -> Result<Value, String> { serde_yaml_ng::from_str(s).map_err(|e| e.to_string()) }

/// One sync of one repository at one commit. Returns what it would do, as text lines.
pub fn sync(me: &mut Inst, src: &str, g: &Git, commit: &str, allowed_ns: &str) -> Vec<String> {
    let mut out = vec![];
    if let Some(l) = me.last.get(src) { if l == commit { return out; } if g.s(&["merge-base", "--is-ancestor", l, commit]).is_err() { return vec!["STOP history was rewritten".into()]; } }
    let files = match g.files(commit, "targets") { Ok(f) => f, Err(e) => return vec![format!("HOLD cannot read repository: {e}")] };
    let mine: Vec<(String, Value)> = files.iter().filter(|(p, _)| p.ends_with("/target.yaml")).filter_map(|(p, c)| { let d = p.trim_end_matches("/target.yaml").to_string();
        match yaml(c) { Ok(v) => Some((d, v)), Err(e) => { out.push(format!("HOLD {d}: target.yaml unreadable: {}", e.lines().next().unwrap_or(""))); None } } }).filter(|(_, v)| v["installation"] == me.name.as_str()).collect();
    let held: BTreeSet<String> = out.iter().filter_map(|o| o.strip_prefix("HOLD ").and_then(|x| x.split(':').next()).map(String::from)).collect();
    let mut seen = BTreeSet::new();
    let mut ids = BTreeMap::<String, Vec<String>>::new(); for (d, t) in &mine { ids.entry(t["id"].as_str().unwrap_or("").into()).or_default().push(d.clone()); }
    for (d, t) in &mine {
        let id = t["id"].as_str().unwrap_or("").to_string(); let ns = t["namespace"].as_str().unwrap_or("").to_string();
        if id.is_empty() { out.push(format!("REFUSE {d}: no id")); continue; }
        if ids[&id].len() > 1 && me.targets.get(&id).is_none_or(|o| o.path != *d) { out.push(format!("REFUSE {d}: copied folder, id {id} belongs to {}", me.targets.get(&id).map(|o| o.path.as_str()).unwrap_or("more than one folder"))); continue; }
        if !ns.starts_with(allowed_ns) { out.push(format!("REFUSE {d}: {src} may not write {ns}")); continue; }
        if let Some((oid, o)) = me.targets.iter().find(|(i, o)| **i != id && o.ns == ns) { out.push(format!("REFUSE {d}: {ns} is owned by {} ({oid})", o.path)); continue; }
        if me.remember { if let Some((oid, o)) = me.detached.iter().find(|(i, o)| **i != id && o.ns == ns) { out.push(format!("REFUSE {d}: {ns} still holds {} detached resources of {oid}; use that id, adopt them or retire them", o.res.len())); continue; }
            if let Some(o) = me.detached.remove(&id) { out.push(format!("REATTACH {}", o.path)); me.targets.insert(id.clone(), o); } }
        seen.insert(id.clone());
        let pins: BTreeMap<String, String> = t["packages"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect();
        let mut input = match g.tree(commit, d) { Ok(x) => x, Err(e) => { out.push(format!("HOLD {d}: {e}")); continue; } }; let mut bad = None;
        for (p, c) in &pins { if g.s(&["merge-base", "--is-ancestor", c, commit]).is_err() { bad = Some(format!("pin {p}@{:.7} is not on main", c)); break; } match g.tree(c, &format!("packages/{p}")) { Ok(x) => input += &x, Err(_) => { bad = Some(format!("package {p} does not exist at {:.7}", c)); break; } } }
        if let Some(b) = bad { out.push(format!("HOLD {d}: {b}")); continue; }
        if let Some(o) = me.targets.get_mut(&id) { if o.path != *d { out.push(format!("MOVE {} -> {d}", o.path)); o.path = d.clone(); } if o.ns != ns { out.push(format!("MOVE namespace {} -> {ns}", o.ns)); o.ns = ns.clone(); } if o.input == input { continue; } }
        me.plans += 1;
        let mut res = BTreeMap::<String, Value>::new(); let mut err = None;
        let layers = pins.iter().map(|(p, c)| g.files(c, &format!("packages/{p}")).unwrap_or_default()).chain(std::iter::once(files.iter().filter(|(p, _)| p.starts_with(&format!("{d}/")) && !p.ends_with("/target.yaml")).map(|(a, b)| (a.clone(), b.clone())).collect()));
        for l in layers { for (p, c) in l { match yaml(&c) { Ok(v) if v["kind"].is_string() && v["name"].is_string() => { let k = format!("{}/{}", v["kind"].as_str().unwrap(), v["name"].as_str().unwrap()); merge(res.entry(k).or_insert(Value::Object(Map::new())), &v); } Ok(_) => err = Some(format!("{p}: not a resource")), Err(e) => err = Some(format!("{p}: {}", e.lines().next().unwrap_or(""))) } } }
        if let Some(e) = err { out.push(format!("HOLD {d}: {e}")); continue; }
        let old = me.targets.get(&id).cloned().unwrap_or_default();
        if t["retire"] == true { for k in old.res.keys() { out.push(format!("DELETE {ns}/{k} (retired)")); } me.targets.insert(id, Owned { path: d.clone(), ns, input, res: BTreeMap::new(), pins }); continue; }
        for (k, v) in &res { match old.res.get(k) { None => out.push(format!("CREATE {ns}/{k}")), Some(o) if o != v => out.push(format!("UPDATE {ns}/{k}")), _ => {} } }
        for k in old.res.keys().filter(|k| !res.contains_key(*k)) { out.push(format!("DELETE {ns}/{k}")); }
        me.targets.insert(id, Owned { path: d.clone(), ns, input, res, pins });
    }
    let gone: Vec<String> = me.targets.iter().filter(|(i, o)| !seen.contains(*i) && o.ns.starts_with(allowed_ns) && !held.contains(&o.path) && !files.contains_key(&format!("{}/target.yaml", o.path))).map(|(i, _)| i.clone()).collect();
    for i in gone { let o = me.targets.remove(&i).unwrap(); out.push(if o.res.is_empty() { format!("FORGET {} (retired, nothing left)", o.path) } else { let m = format!("DETACH {}: {} resources keep running, unmanaged", o.path, o.res.len()); me.detached.insert(i, o); m }); }
    me.last.insert(src.into(), commit.into()); out
}

fn f(p: &mut Files, k: &str, v: &str) { p.insert(k.into(), v.into()); }
fn target(id: &str, inst: &str, ns: &str, pins: &[(&str, &str)]) -> String { let p: Map<String, Value> = pins.iter().map(|(a, b)| (a.to_string(), json!(b))).collect(); serde_yaml_ng::to_string(&json!({"id": id, "installation": inst, "namespace": ns, "packages": p})).unwrap() }

pub fn scenarios(root: &Path) {
    let g = Git::bare(&root.join("config.git")); let mut x = Files::new(); let mut head: Option<String> = None;
    let mut ins: Vec<Inst> = ["eu-dev", "eu-prod", "us-prod"].iter().map(|n| Inst { name: n.to_string(), ..Default::default() }).collect();
    let go = |what: &str, x: &Files, ins: &mut Vec<Inst>, head: &mut Option<String>| { let c = g.commit("refs/heads/main", head.as_deref(), x, what); *head = Some(c.clone()); println!("\n# {what}"); for i in ins.iter_mut() { let b = i.plans; let o = sync(i, "main-repo", &g, &c, "/"); println!("  {:<8} {} {}", i.name, if i.plans > b { "planned" } else { "no plan" }, if o.is_empty() { "-".into() } else { o.join("; ") }); } c };
    f(&mut x, "packages/shop/web.yaml", "kind: Service\nname: web\nspec: {image: shop, version: 1, copies: 2}\n"); f(&mut x, "packages/shop/db.yaml", "kind: PostgresDatabase\nname: main\nspec: {size: small}\n");
    let p1 = go("package shop added, nobody uses it", &x, &mut ins, &mut head);
    for (d, i) in [("dev", "eu-dev"), ("prod-eu", "eu-prod"), ("prod-us", "us-prod")] { f(&mut x, &format!("targets/{d}/target.yaml"), &target(&format!("t-{d}"), i, "/shop", &[("shop", &p1)])); }
    f(&mut x, "targets/prod-eu/web.yaml", "kind: Service\nname: web\nspec: {copies: 10}\n");
    go("three targets pin it", &x, &mut ins, &mut head);
    f(&mut x, "docs/readme.md", "hello"); go("unrelated commit in the monorepo", &x, &mut ins, &mut head);
    f(&mut x, "packages/shop/web.yaml", "kind: Service\nname: web\nspec: {image: shop, version: 2, copies: 2}\n"); let p2 = go("package edited, no pin raised", &x, &mut ins, &mut head);
    f(&mut x, "targets/dev/target.yaml", &target("t-dev", "eu-dev", "/shop", &[("shop", &p2)])); go("pin raised for dev only", &x, &mut ins, &mut head);
    let keep = x.clone();
    f(&mut x, "targets/dev/web.yaml", "kind: [unclosed"); go("broken YAML in dev", &x, &mut ins, &mut head); x = keep.clone();
    f(&mut x, "targets/prod-eu/target.yaml", "installation: [eu-prod"); go("broken target.yaml in prod-eu", &x, &mut ins, &mut head); x = keep.clone(); go("both repaired", &x, &mut ins, &mut head);
    f(&mut x, "targets/prod-eu/target.yaml", &target("t-prod-eu", "eu-prod", "/shop", &[("shop", "1111111111111111111111111111111111111111")])); go("pin to a commit that does not exist", &x, &mut ins, &mut head); x = keep.clone();
    let t = x["targets/prod-us/target.yaml"].clone(); f(&mut x, "targets/prod-us2/target.yaml", &t); go("folder copied as a template, id included", &x, &mut ins, &mut head); x = keep.clone();
    let t = x.remove("targets/prod-us/target.yaml").unwrap(); f(&mut x, "targets/americas/target.yaml", &t); go("folder renamed", &x, &mut ins, &mut head);
    x.remove("packages/shop/db.yaml"); let p3 = go("database removed from the package", &x, &mut ins, &mut head);
    f(&mut x, "targets/dev/target.yaml", &target("t-dev", "eu-dev", "/shop", &[("shop", &p3)])); go("dev pins the package without the database", &x, &mut ins, &mut head);
    x.remove("targets/americas/target.yaml"); go("whole prod-us target folder removed", &x, &mut ins, &mut head);
    let t = x["targets/prod-eu/target.yaml"].clone() + "retire: true\n"; f(&mut x, "targets/prod-eu/target.yaml", &t); go("prod-eu retired", &x, &mut ins, &mut head);
    go("repository emptied", &Files::from([("x".to_string(), "".to_string())]), &mut ins, &mut head);
    let orphan = g.commit("refs/heads/other", None, &keep, "rewritten"); println!("\n# history rewritten\n  eu-dev   {}", sync(&mut ins[0], "main-repo", &g, &orphan, "/").join("; "));
    for remember in [false, true] { let mut i = Inst { name: "eu-dev".into(), remember, ..Default::default() }; let a = g.commit("refs/heads/u", Some(&p2), &keep, "full"); let first = sync(&mut i, "m", &g, &a, "/").len(); let b = g.commit("refs/heads/u", Some(&a), &Files::from([("x".to_string(), "".to_string())]), "emptied"); let o = sync(&mut i, "m", &g, &b, "/").join("; "); let c = g.commit("refs/heads/u", Some(&b), &keep, "revert"); let r = sync(&mut i, "m", &g, &c, "/").join("; ");
        println!("\n# emptied by mistake, then reverted ({})\n  first sync: {first} creates\n  emptied:    {o}\n  reverted:   {r}", if remember { "detached resources remembered" } else { "as version 1 of IDEA.md describes it" }); }
    // A second repository that claims something it was not given, and something another source owns.
    let h = Git::bare(&root.join("payments.git")); let mut y = Files::new(); let mut i = Inst { name: "eu-dev".into(), ..Default::default() }; sync(&mut i, "main-repo", &g, &p2, "/"); let c2 = g.commit("refs/heads/again", Some(&p2), &keep, "x"); sync(&mut i, "main-repo", &g, &c2, "/");
    f(&mut y, "targets/pay/target.yaml", &target("p1", "eu-dev", "/payments", &[])); f(&mut y, "targets/pay/a.yaml", "kind: Queue\nname: q\nspec: {}\n"); f(&mut y, "targets/sneaky/target.yaml", &target("p2", "eu-dev", "/shop", &[])); let c = h.commit("refs/heads/main", None, &y, "x");
    println!("\n# second repository, allowed only /payments\n  eu-dev   {}", sync(&mut i, "payments", &h, &c, "/payments").join("; "));
}

// ---------------------------------------------------------------- state repository
/// Compare-and-swap on a branch: succeeds only if the remote branch is still at `old`.
fn push(g: &Git, url: &str, new: &str, branch: &str) -> Result<(), String> { g.s(&["push", "-q", url, &format!("{new}:refs/heads/{branch}")]).map(|_| ()) }
fn fetch(g: &Git, url: &str, branch: &str) -> Option<(String, Files)> { let r = format!("refs/remotes/o/{branch}"); g.s(&["fetch", "-q", "--no-tags", url, &format!("+refs/heads/{branch}:{r}")]).ok()?; let c = g.s(&["rev-parse", &r]).ok()?; let fs = g.files(&c, ".").ok()?; Some((c, fs)) }

/// Several homes fight over one run. Every step may be decided once only.
pub fn takeover(root: &Path, url: &str, homes: usize, steps: usize) {
    let decided = std::sync::Mutex::new(BTreeMap::<usize, Vec<usize>>::new()); let lost = AtomicU64::new(0);
    let seed = Git::bare(&root.join("seed.git")); let c = seed.commit("refs/heads/r", None, &Files::from([("step".into(), "0".into())]), "start"); push(&seed, url, &c, "run/1").unwrap(); let t = Instant::now();
    std::thread::scope(|s| for h in 0..homes { let (decided, lost) = (&decided, &lost); s.spawn(move || { let g = Git::bare(&root.join(format!("home{h}.git"))); let mut r = fastrand::Rng::with_seed(h as u64); loop {
        let Some((c, fs)) = fetch(&g, url, "run/1") else { continue }; let n: usize = fs["step"].parse().unwrap(); if n >= steps { break; }
        std::thread::sleep(Duration::from_millis(r.u64(0..15))); // a slow or frozen home
        let new = g.commit("refs/heads/w", Some(&c), &Files::from([("step".into(), (n + 1).to_string()), ("home".into(), h.to_string())]), "advance");
        if push(&g, url, &new, "run/1").is_ok() { decided.lock().unwrap().entry(n + 1).or_default().push(h); } else { lost.fetch_add(1, Relaxed); } } }); });
    let d = decided.into_inner().unwrap(); let twice = d.values().filter(|v| v.len() > 1).count(); let by: Vec<usize> = (0..homes).map(|h| d.values().filter(|v| v.contains(&h)).count()).collect();
    println!("takeover race: {homes} homes, {steps} steps, decided {} steps, twice {twice}, rejected pushes {}, steps per home {by:?}, {:.1?}", d.len(), lost.load(Relaxed), t.elapsed());
}

/// Every installation reports to its own branch of one state repository at the same moment.
pub fn wave(root: &Path, url: &str, n: usize, per: usize) {
    let gs: Vec<Git> = (0..n).map(|i| Git::bare(&root.join(format!("w{i}.git")))).collect(); let fail = AtomicU64::new(0); let next = AtomicU64::new(0); let lat = std::sync::Mutex::new(vec![]); let t = Instant::now();
    std::thread::scope(|s| for _ in 0..16 { s.spawn(|| loop { let i = next.fetch_add(1, Relaxed) as usize; if i >= n { break; } let mut par: Option<String> = None; for k in 0..per { let st = Files::from([("state.json".into(), json!({"target": "shop", "commit": "a1b2c3", "healthy": k == per - 1}).to_string())]); let c = gs[i].commit("refs/heads/s", par.as_deref(), &st, "state"); let t = Instant::now(); if push(&gs[i], url, &c, &format!("inst/{i}")).is_err() { fail.fetch_add(1, Relaxed); } lat.lock().unwrap().push(t.elapsed()); par = Some(c); } }); });
    let el = t.elapsed(); let mut l = lat.into_inner().unwrap(); l.sort(); let tot = n * per;
    let t = Instant::now(); let ls = gs[0].s(&["ls-remote", url, "refs/heads/inst/*"]).unwrap().lines().count(); let one = t.elapsed();
    println!("state wave: {n} installations x {per} reports = {tot} pushes in {el:.1?} on a local server ({:.0}/s), p50 {:.0?}, p99 {:.0?}, failed {}; one read of {ls} branch heads {one:.0?}", tot as f64 / el.as_secs_f64(), l[tot / 2], l[tot * 99 / 100], fail.load(Relaxed));
    println!("  the same wave at GitHub's recommended 6 pushes a minute: {:.0} minutes in one repository", tot as f64 / 6.0);
}

/// A real rollout: a home raises pins group by group, installations sync and report, one of them breaks, the home dies on the way.
pub fn rollout(root: &Path, url: &str, bad: Option<usize>, kill_home_after: Option<usize>) {
    let cfg = Git::bare(&root.join("rollcfg.git")); let groups: [&[usize]; 3] = [&[0], &[1, 2, 3, 4], &[5, 6, 7, 8, 9, 10, 11]]; let n = 12;
    let mut x = Files::new(); f(&mut x, "packages/shop/web.yaml", "kind: Service\nname: web\nspec: {version: 1}\n"); let p1 = cfg.commit("refs/heads/main", None, &x, "v1");
    for i in 0..n { f(&mut x, &format!("targets/t{i}/target.yaml"), &target(&format!("t{i}"), &format!("i{i}"), "/shop", &[("shop", &p1)])); } let c = cfg.commit("refs/heads/main", Some(&p1), &x, "targets");
    f(&mut x, "packages/shop/web.yaml", "kind: Service\nname: web\nspec: {version: 2}\n"); let p2 = cfg.commit("refs/heads/main", Some(&c), &x, "v2");
    let tag = format!("{}{}", bad.unwrap_or(99), kill_home_after.unwrap_or(99)); let run = format!("run/roll{tag}"); let stop = std::sync::atomic::AtomicBool::new(false); let lock = std::sync::Mutex::new(()); let t = Instant::now(); let calls = GIT_CALLS.load(Relaxed); let pushes = AtomicU64::new(0);
    let result = std::sync::Mutex::new(String::new());
    std::thread::scope(|s| {
        for i in 0..n { let (cfg, stop, tag, pushes) = (&cfg, &stop, &tag, &pushes); s.spawn(move || { let g = Git::bare(&root.join(format!("ri{tag}-{i}.git"))); let mut me = Inst { name: format!("i{i}"), ..Default::default() }; let mut par: Option<String> = None;
            while !stop.load(Relaxed) { let head = cfg.s(&["rev-parse", "refs/heads/main"]).unwrap(); let o = sync(&mut me, "c", cfg, &head, "/"); if !o.is_empty() { let o = &me.targets[&format!("t{i}")]; let v = o.res["Service/web"]["spec"]["version"].as_i64().unwrap(); let ok = !(v == 2 && bad == Some(i));
                let c = g.commit("refs/heads/s", par.as_deref(), &Files::from([("state.json".into(), json!({"pin": o.pins["shop"], "version": v, "healthy": ok}).to_string())]), "state"); if push(&g, url, &c, &format!("roll{tag}/{i}")).is_ok() { pushes.fetch_add(1, Relaxed); par = Some(c); } else { println!("state push failed"); } } std::thread::sleep(Duration::from_millis(100)); } }); }
        for h in 0..2 { let (cfg, stop, tag, run, p1, p2, lock, result, pushes) = (&cfg, &stop, &tag, &run, &p1, &p2, &lock, &result, &pushes); s.spawn(move || { let g = Git::bare(&root.join(format!("rh{tag}-{h}.git"))); if h == 1 { std::thread::sleep(Duration::from_millis(400)); } let mut idle = 0; let mut seen = String::new();
            loop { if stop.load(Relaxed) { return; }
                let cur = fetch(&g, url, run); let (c, st): (Option<String>, Value) = match cur { Some((c, fs)) => (Some(c), serde_json::from_str(&fs["run.json"]).unwrap()), None => (None, json!({"home": 0, "group": 0, "raised": false})) };
                if st["home"] != h { let k = c.clone().unwrap_or_default(); if k == seen { idle += 1; } else { idle = 0; seen = k; } if idle < 15 { std::thread::sleep(Duration::from_millis(100)); continue; } println!("  home {h} takes over at group {}", st["group"]); }
                let gi = st["group"].as_u64().unwrap() as usize; let mut st2 = st.clone(); st2["home"] = json!(h); let adv = |s: &Value| -> bool { let n = g.commit("refs/heads/w", c.as_deref(), &Files::from([("run.json".into(), s.to_string())]), "run"); let ok = push(&g, url, &n, run).is_ok(); pushes.fetch_add(ok as u64, Relaxed); ok };
                if st["raised"] == false { // say it first, then do it; doing it twice is harmless because the content is the same
                    st2["raised"] = json!(true); if !adv(&st2) { continue; }
                    if h == 0 && kill_home_after == Some(gi) { println!("  home 0 dies after announcing group {gi}, before raising its pins"); return; } }
                if st["raised"] == true || st2["raised"] == true { let _l = lock.lock().unwrap(); let head = cfg.s(&["rev-parse", "refs/heads/main"]).unwrap(); let mut x = cfg.files(&head, ".").unwrap(); let b = x.clone(); for i in groups[gi] { f(&mut x, &format!("targets/t{i}/target.yaml"), &target(&format!("t{i}"), &format!("i{i}"), "/shop", &[("shop", p2)])); } if x != b { cfg.commit("refs/heads/main", Some(&head), &x, &format!("raise group {gi}")); } }
                if st["home"] != h && st["raised"] == true { if !adv(&st2) { continue; } }
                let (mut ok, mut broken) = (0, vec![]); for i in groups[gi] { if let Some((_, fs)) = fetch(&g, url, &format!("roll{tag}/{i}")) { let v: Value = serde_json::from_str(&fs["state.json"]).unwrap(); if v["pin"] == **p2 { if v["healthy"] == true { ok += 1 } else { broken.push(*i) } } } }
                if !broken.is_empty() { let _l = lock.lock().unwrap(); let head = cfg.s(&["rev-parse", "refs/heads/main"]).unwrap(); let mut x = cfg.files(&head, ".").unwrap(); for i in groups[gi] { f(&mut x, &format!("targets/t{i}/target.yaml"), &target(&format!("t{i}"), &format!("i{i}"), "/shop", &[("shop", p1)])); } cfg.commit("refs/heads/main", Some(&head), &x, "lower the pins"); *result.lock().unwrap() = format!("stopped at group {gi}, broken {broken:?}, pins lowered"); std::thread::sleep(Duration::from_millis(600)); stop.store(true, Relaxed); return; }
                if ok == groups[gi].len() { if gi == 2 { *result.lock().unwrap() = "finished".into(); stop.store(true, Relaxed); return; } let (_, fs) = fetch(&g, url, run).unwrap(); let mut s: Value = serde_json::from_str(&fs["run.json"]).unwrap(); if s["home"] != h { continue; } s["group"] = json!(gi + 1); s["raised"] = json!(false); let c = g.s(&["rev-parse", &format!("refs/remotes/o/{run}")]).unwrap(); let n = g.commit("refs/heads/w", Some(&c), &Files::from([("run.json".into(), s.to_string())]), "next"); if push(&g, url, &n, run).is_ok() { pushes.fetch_add(1, Relaxed); } }
                std::thread::sleep(Duration::from_millis(100)); } }); }
    });
    let head = cfg.s(&["rev-parse", "refs/heads/main"]).unwrap(); let v: Vec<u8> = (0..n).map(|i| if cfg.files(&head, &format!("targets/t{i}")).unwrap().values().any(|c| c.contains(&p2)) { 2 } else { 1 }).collect();
    println!("rollout: {}; versions by installation {v:?}; {:.1?}, {} pushes, {} git commands", result.into_inner().unwrap(), t.elapsed(), pushes.load(Relaxed), GIT_CALLS.load(Relaxed) - calls);
}

pub fn main(root: &str) {
    let root = Path::new(root); if root.exists() { panic!("{} already exists; give a new folder", root.display()); } std::fs::create_dir_all(root).unwrap();
    println!("=== what sync does"); scenarios(root);
    println!("\n=== state repository"); let st = root.join("state.git"); let s = Git::bare(&st); s.s(&["config", "receive.denyNonFastForwards", "true"]).unwrap(); s.s(&["config", "receive.autogc", "false"]).unwrap(); let url = st.to_str().unwrap();
    takeover(root, url, 2, 100); takeover(&root.join("five"), &{ let p = root.join("five/state.git"); Git::bare(&p); p.to_str().unwrap().to_string() }, 5, 100);
    wave(root, url, 200, 2);
    println!("\n=== rollouts over 12 installations in groups of 1, 4 and 7"); rollout(root, url, None, None); let _ = std::fs::remove_dir_all(root.join("rollcfg.git")); rollout(root, url, Some(3), None); let _ = std::fs::remove_dir_all(root.join("rollcfg.git")); rollout(root, url, None, Some(1));
}
