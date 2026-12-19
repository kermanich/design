//! A1 + A2: can a controller drive a hostile cloud without orphans, duplicates or wrong deletes?
//!
//! Everything is simulated on a virtual clock from one seed. An engine job is a chain of steps:
//!   Load (read row, decide, write intent) -> Check (lease) -> Issue (call leaves) -> Record (write result)
//! Between any two steps the engine can crash or freeze. A call that left still lands.
use std::collections::{BTreeMap, BinaryHeap, HashMap};
use std::cmp::Reverse;

pub type T = u64; // ms
const S: T = 1000;
const LEASE: T = 15 * S;
const CALL_MAX: T = 10 * S; // a request lands within this time or never
const GET_LAG: T = 5 * S;
const LIST_LAG: T = 60 * S;
const TOKEN_WINDOW: T = 24 * 3600 * S;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Class { Token, Named, Tagged, Bare }
pub const CLASSES: [Class; 4] = [Class::Token, Class::Named, Class::Tagged, Class::Bare];

#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    pub intent: bool,        // write intent before the call
    pub settle: T,           // wait this long before believing "not found" during recovery
    pub fence: bool,         // store rejects old epochs
    pub lease_check: bool,   // engine rechecks its lease right before a call
    pub unique_names: bool,  // every generation gets a fresh name
    pub confirm_missing: bool, // a vanished object is confirmed and, if it held data, not recreated
    pub bare_parks: bool,    // types with no safe retry stop and ask
    pub sweep: bool,         // periodic owner-tag listing finds strays
    pub ttl_pause: bool,     // engines may freeze for longer than their lease
}
impl Cfg {
    pub fn full() -> Self { Cfg { intent: true, settle: LIST_LAG + CALL_MAX + 5 * S, fence: true, lease_check: true,
        unique_names: true, confirm_missing: true, bare_parks: true, sweep: true, ttl_pause: true } }
}

#[derive(Clone, Debug)]
struct Obj { id: u64, name: String, origin: usize, generation: u32, props: u32, prev: (u32, T), born: T, get_at: T, list_at: T, dead: Option<T>, tagged: bool }
#[derive(Clone, Debug, PartialEq)]
enum Call {
    Create { token: u64, name: String, generation: u32, props: u32 },
    Get { id: u64, name: String },
    Find { name: String, generation: u32 },
    Update { id: u64, name: String, props: u32 },
    Delete { id: u64, name: String, generation: u32 },
}
#[derive(Clone, Debug)]
enum Resp { Created(u64), Exists, Seen { props: u32 }, Found(Option<(u64, u32)>), NotFound, Done, Unknown }

#[derive(Clone, Debug, Default)]
struct Intent { token: u64, generation: u32, name: String, at: T }
#[derive(Clone, Debug)]
struct Row {
    class: Class, data: bool,
    want: bool, props: u32, generation: u32, // generation bump = replacement
    signed: bool,
    live: Option<(u64, String, u32)>, live_props: u32,
    old: Vec<(u64, String, u32)>, // still to delete
    intent: Option<Intent>,
    missing_since: Option<T>,
    parked: Option<&'static str>,
    next: T, rev: u64,
}
#[derive(Clone, Debug)]
enum Pc { Load, Check(Call), Issue(Call), Land(Call), Record(Call, Resp) }
#[derive(Clone, Debug)]
enum Ev { Wake(usize), Step { eng: usize, rid: usize, pc: Pc }, LeaseTick, User(usize), Stranger(usize), Sweep }

struct Engine { epoch: u64, alive: bool, frozen_until: T, busy: std::collections::HashSet<usize> }

#[derive(Default, Debug, Clone)]
pub struct Out {
    pub dup: u32, pub orphan: u32, pub missing: u32, pub wrong_delete: u32, pub empty_recreate: u32,
    pub parked: u32, pub swept: u32, pub calls: u64, pub crashes: u32, pub freezes: u32, pub unsettled: u32,
    pub by_class: [u32; 4], pub rows: u32,
}

pub struct Sim {
    cfg: Cfg, r: fastrand::Rng, now: T, seq: u64, q: BinaryHeap<Reverse<(T, u64)>>, evs: HashMap<u64, Ev>,
    rows: Vec<Row>, objs: BTreeMap<u64, Obj>, tokens: HashMap<u64, (u64, T)>, next_id: u64,
    engs: Vec<Engine>, lease: (usize, T), epoch: u64, faults: bool, stranger_killed: Vec<u32>, out: Out,
}

impl Sim {
    fn at(&mut self, t: T, e: Ev) { self.seq += 1; self.q.push(Reverse((t, self.seq))); self.evs.insert(self.seq, e); }
    fn p(&mut self, x: f64) -> bool { self.faults && self.r.f64() < x }

    pub fn run(cfg: Cfg, seed: u64, n: usize) -> Out {
        let mut s = Sim { cfg, r: fastrand::Rng::with_seed(seed), now: 0, seq: 0, q: BinaryHeap::new(), evs: HashMap::new(),
            rows: vec![], objs: BTreeMap::new(), tokens: HashMap::new(), next_id: 1,
            engs: vec![Engine { epoch: 1, alive: true, frozen_until: 0, busy: Default::default() }], lease: (0, LEASE), epoch: 1,
            faults: true, stranger_killed: vec![0; n], out: Out::default() };
        for i in 0..n {
            let class = CLASSES[i % 4];
            s.rows.push(Row { class, data: i % 3 == 0, want: true, props: 1, generation: 1, signed: false, live: None, live_props: 0,
                old: vec![], intent: None, missing_since: None, parked: None, next: 0, rev: 0 });
            let t = s.r.u64(0..20 * S); s.at(t, Ev::Wake(i));
            for k in 1..4 { let t = k * 400 * S + s.r.u64(0..300 * S); s.at(t, Ev::User(i)); }
            if s.r.f64() < 0.1 { let t = 900 * S + s.r.u64(0..600 * S); s.at(t, Ev::Stranger(i)); }
        }
        s.at(5 * S, Ev::LeaseTick);
        if cfg.sweep { s.at(300 * S, Ev::Sweep); }
        while let Some(Reverse((t, k))) = s.q.pop() {
            if t > 6000 * S { break; }
            s.now = t; if t > 2400 * S { s.faults = false; }
            let e = s.evs.remove(&k).unwrap(); s.handle(e);
        }
        s.judge(); s.out
    }

    fn handle(&mut self, e: Ev) {
        match e {
            Ev::Wake(rid) => {
                let (eng, _) = self.lease;
                let row = &self.rows[rid];
                if row.next > self.now { let t = row.next; self.at(t, Ev::Wake(rid)); return; }
                let e = &self.engs[eng];
                if !e.alive || e.busy.contains(&rid) || e.frozen_until > self.now { self.at(self.now + 2 * S, Ev::Wake(rid)); return; }
                self.engs[eng].busy.insert(rid);
                self.at(self.now, Ev::Step { eng, rid, pc: Pc::Load });
                self.at(self.now + 30 * S, Ev::Wake(rid)); // periodic re-read
            }
            Ev::LeaseTick => {
                let (eng, exp) = self.lease;
                let ok = self.engs[eng].alive && self.engs[eng].frozen_until <= self.now;
                if ok { self.lease.1 = self.now + LEASE; }
                else if exp <= self.now {
                    self.epoch += 1;
                    self.engs.push(Engine { epoch: self.epoch, alive: true, frozen_until: 0, busy: Default::default() });
                    self.lease = (self.engs.len() - 1, self.now + LEASE);
                }
                self.at(self.now + 3 * S, Ev::LeaseTick);
            }
            Ev::User(rid) => {
                let x = self.r.f64(); let sg = self.r.bool();
                let row = &mut self.rows[rid];
                if !row.want { return; }
                if x < 0.4 { row.props += 1; }
                else if x < 0.7 { row.signed = sg; if !row.data || sg { row.generation += 1; row.props += 1; } }
                else if x < 0.8 { row.signed = sg; if !row.data || sg { row.want = false; } }
                row.next = 0;
            }
            Ev::Stranger(rid) => { // somebody deletes the object by hand
                let now = self.now;
                if let Some(o) = self.objs.values_mut().find(|o| o.origin == rid && o.dead.is_none()) { o.dead = Some(now); self.stranger_killed[rid] = o.generation; }
            }
            Ev::Sweep => { self.sweep(); self.at(self.now + 300 * S, Ev::Sweep); }
            Ev::Step { eng, rid, pc } => self.step(eng, rid, pc),
        }
    }

    fn step(&mut self, eng: usize, rid: usize, pc: Pc) {
        // The cloud side does not care whether the engine is still there.
        if let Pc::Land(call) = &pc {
            let call = call.clone(); let r = self.cloud(rid, &call); let lost = self.p(0.05);
            let r = if lost { Resp::Unknown } else { r };
            let d = self.r.u64(20..2000) + if lost { CALL_MAX } else { 0 };
            self.at(self.now + d, Ev::Step { eng, rid, pc: Pc::Record(call, r) });
            return;
        }
        if !self.engs[eng].alive { return; }
        if self.engs[eng].frozen_until > self.now { let t = self.engs[eng].frozen_until; self.at(t, Ev::Step { eng, rid, pc }); return; }
        if self.p(0.004) { self.engs[eng].alive = false; self.out.crashes += 1; return; }
        if self.cfg.ttl_pause && self.p(0.003) {
            let d = self.r.u64(1..120) * S; self.engs[eng].frozen_until = self.now + d; self.out.freezes += 1;
            self.at(self.now + d, Ev::Step { eng, rid, pc }); return;
        }
        let epoch = self.engs[eng].epoch; let cur = epoch == self.epoch;
        let may_write = cur || !self.cfg.fence;
        match pc {
            Pc::Load => {
                if !may_write { self.engs[eng].busy.remove(&rid); return; }
                let tok = self.r.u64(1..);
                let d = decide(&mut self.rows[rid], rid, self.now, &self.cfg, tok);
                match d { Some(c) => self.soon(eng, rid, Pc::Check(c)), None => { self.engs[eng].busy.remove(&rid); } }
            }
            Pc::Check(c) => {
                if self.cfg.lease_check && !(cur && self.lease.1 > self.now) { self.engs[eng].busy.remove(&rid); return; }
                self.soon(eng, rid, Pc::Issue(c));
            }
            Pc::Issue(c) => {
                self.out.calls += 1;
                if self.p(0.03) { // request never arrives
                    self.at(self.now + CALL_MAX, Ev::Step { eng, rid, pc: Pc::Record(c, Resp::Unknown) });
                } else { let d = self.r.u64(20..CALL_MAX); let d = if self.r.f64() < 0.9 { d / 20 } else { d }; self.at(self.now + d, Ev::Step { eng, rid, pc: Pc::Land(c) }); }
            }
            Pc::Record(c, r) => {
                self.engs[eng].busy.remove(&rid);
                if !may_write { return; }
                let (cfg, now) = (self.cfg, self.now);
                record(&mut self.rows[rid], now, &cfg, c, r);
                self.rows[rid].rev += 1;
            }
            Pc::Land(..) => unreachable!(),
        }
    }
    fn soon(&mut self, eng: usize, rid: usize, pc: Pc) { let d = self.r.u64(1..50); self.at(self.now + d, Ev::Step { eng, rid, pc }); }

    /// For Named types the cloud finds objects by name only, as RDS and S3 do.
    fn cloud(&mut self, rid: usize, c: &Call) -> Resp {
        let now = self.now; let class = self.rows[rid].class;
        let by = |objs: &BTreeMap<u64, Obj>, id: u64, name: &str| -> Option<u64> {
            if class == Class::Named { objs.values().find(|o| o.name == name && o.dead.is_none()).map(|o| o.id) } else { objs.get(&id).filter(|o| o.dead.is_none()).map(|o| o.id) } };
        match c {
            Call::Create { token, name, generation, props } => {
                if class == Class::Token { if let Some((id, t)) = self.tokens.get(token) { if now < *t + TOKEN_WINDOW { return Resp::Created(*id); } } }
                if class == Class::Named && self.objs.values().any(|o| o.name == *name && o.dead.is_none()) { return Resp::Exists; }
                let id = self.next_id; self.next_id += 1;
                let (g, l) = (self.r.u64(0..GET_LAG), self.r.u64(0..LIST_LAG));
                if self.stranger_killed[rid] == *generation && self.rows[rid].data { self.out.empty_recreate += 1; self.stranger_killed[rid] = 0; }
                self.objs.insert(id, Obj { id, name: name.clone(), origin: rid, generation: *generation, props: *props, prev: (*props, now), born: now, get_at: now + g, list_at: now + l, dead: None, tagged: class != Class::Bare });
                if class == Class::Token { self.tokens.insert(*token, (id, now)); }
                Resp::Created(id)
            }
            Call::Get { id, name } => match by(&self.objs, *id, name) {
                Some(i) => { let o = &self.objs[&i]; if now < o.get_at { Resp::NotFound } else { Resp::Seen { props: if now < o.prev.1 { o.prev.0 } else { o.props } } } }
                None => Resp::NotFound },
            Call::Find { name, generation } => {
                let lag_ok = |o: &Obj| if class == Class::Named { now >= o.get_at } else { now >= o.list_at };
                Resp::Found(self.objs.values().find(|o| o.dead.is_none() && o.tagged && o.origin == rid && o.generation == *generation && (class != Class::Named || o.name == *name) && lag_ok(o)).map(|o| (o.id, o.props)))
            }
            Call::Update { id, name, props } => match by(&self.objs, *id, name) {
                Some(i) => { let l = self.r.u64(0..GET_LAG); let o = self.objs.get_mut(&i).unwrap(); o.prev = (o.props, now + l); o.props = *props; Resp::Done }
                None => Resp::NotFound },
            Call::Delete { id, name, generation } => match by(&self.objs, *id, name) {
                Some(i) => { let o = self.objs.get_mut(&i).unwrap(); o.dead = Some(now); if o.generation != *generation { self.out.wrong_delete += 1; } Resp::Done }
                None => Resp::NotFound },
        }
    }

    /// Lists by owner tag and compares with the store. Adopts or queues strays; never acts on absence.
    fn sweep(&mut self) {
        let now = self.now;
        for o in self.objs.values() {
            if o.dead.is_some() || !o.tagged || now < o.list_at || now < o.born + 300 * S { continue; }
            let row = &mut self.rows[o.origin];
            let known = row.live.as_ref().is_some_and(|l| l.0 == o.id) || row.old.iter().any(|l| l.0 == o.id) || row.intent.is_some();
            if !known { self.out.swept += 1; row.old.push((o.id, o.name.clone(), o.generation)); row.next = 0; }
        }
    }

    fn judge(&mut self) {
        for (rid, row) in self.rows.iter().enumerate() {
            self.out.rows += 1;
            let live: Vec<&Obj> = self.objs.values().filter(|o| o.origin == rid && o.dead.is_none()).collect();
            let ci = CLASSES.iter().position(|c| *c == row.class).unwrap();
            let before = (self.out.dup, self.out.orphan, self.out.missing);
            if live.len() > 1 && row.parked.is_none() { self.out.dup += 1; }
            let known = |id: u64| row.live.as_ref().is_some_and(|l| l.0 == id) || row.old.iter().any(|l| l.0 == id);
            if live.iter().any(|o| !known(o.id)) && row.parked.is_none() { self.out.orphan += 1; }
            if row.parked.is_some() { self.out.parked += 1; }
            else if row.want && live.is_empty() { self.out.missing += 1; }
            else if (row.want && live.iter().all(|o| o.props != row.props)) || (!row.want && !live.is_empty()) { self.out.unsettled += 1; if std::env::var("DBG").is_ok() { println!("UNSETTLED {row:?}\n   {live:?}"); } }
            if (self.out.dup, self.out.orphan, self.out.missing) != before { self.out.by_class[ci] += 1; }
        }
    }
}

/// The plan for one row. Pure apart from writing the intent into the row, which is one store transaction.
fn decide(row: &mut Row, rid: usize, now: T, cfg: &Cfg, fresh: u64) -> Option<Call> {
    if row.parked.is_some() || row.next > now { return None; }
    if let Some((id, name, g)) = row.old.first().cloned() {
        // create-before-delete, except that a wanted replacement must be live first
        if !row.want || row.live.as_ref().is_some_and(|l| l.2 == row.generation) { return Some(Call::Delete { id, name, generation: g }); }
    }
    if !row.want {
        if let Some(i) = row.intent.clone() { return recover(row, i, now, cfg); }
        if let Some(l) = row.live.take() { row.old.push(l.clone()); return Some(Call::Delete { id: l.0, name: l.1, generation: l.2 }); }
        return None;
    }
    if let Some(i) = row.intent.clone() { return recover(row, i, now, cfg); }
    if let Some(l) = row.live.clone() {
        if l.2 != row.generation {
            if cfg.unique_names || row.class != Class::Named { row.old.push(l); row.live = None; }
            else { row.old.push(l.clone()); row.live = None; return Some(Call::Delete { id: l.0, name: l.1, generation: l.2 }); }
        } else if row.live_props != row.props { return Some(Call::Update { id: l.0, name: l.1, props: row.props }); }
        else { return Some(Call::Get { id: l.0, name: l.1 }); }
    }
    let name = if cfg.unique_names { format!("r{rid}-{}", row.generation) } else { format!("r{rid}") };
    let i = Intent { token: fresh, generation: row.generation, name: name.clone(), at: now };
    if cfg.intent { row.intent = Some(i.clone()); }
    Some(Call::Create { token: i.token, name, generation: row.generation, props: row.props })
}

/// An intent without a result: did the create happen?
fn recover(row: &mut Row, i: Intent, now: T, cfg: &Cfg) -> Option<Call> {
    match row.class {
        Class::Token if now < i.at + TOKEN_WINDOW => Some(Call::Create { token: i.token, name: i.name, generation: i.generation, props: row.props }),
        Class::Bare => { if cfg.bare_parks { row.parked = Some("create outcome unknown"); None } else { row.intent = None; row.next = now; None } }
        _ => {
            if now < i.at + cfg.settle { row.next = i.at + cfg.settle; return None; }
            Some(Call::Find { name: i.name, generation: i.generation })
        }
    }
}

fn record(row: &mut Row, now: T, cfg: &Cfg, c: Call, r: Resp) {
    row.next = now;
    match (c, r) {
        (Call::Create { generation, name, props, .. }, Resp::Created(id)) => { row.live = Some((id, name, generation)); row.live_props = props; row.intent = None; row.missing_since = None; }
        (Call::Create { generation, name, .. }, Resp::Exists) => { if row.intent.is_none() { row.intent = Some(Intent { token: 0, generation, name, at: 0 }); } }
        (Call::Create { .. }, _) => {}
        (Call::Find { generation, name }, Resp::Found(Some((id, props)))) => { row.live = Some((id, name, generation)); row.live_props = props; row.intent = None; }
        (Call::Find { .. }, Resp::Found(None)) => row.intent = None, // believed only after the settle time
        (Call::Get { .. }, Resp::Seen { props }) => { row.missing_since = None; row.live_props = props; row.next = now + 20 * S; }
        (Call::Get { .. }, Resp::NotFound) => {
            if !cfg.confirm_missing { row.live = None; return; }
            let since = *row.missing_since.get_or_insert(now);
            if now < since + 2 * GET_LAG + CALL_MAX { row.next = now + 5 * S; }
            else if row.data { row.parked = Some("data resource vanished"); }
            else { row.live = None; row.missing_since = None; }
        }
        (Call::Update { props, .. }, Resp::Done) => { row.live_props = props; row.next = now + GET_LAG + S; }
        (Call::Update { .. }, Resp::NotFound) => { row.live_props = row.props; }
        (Call::Delete { id, .. }, Resp::Done | Resp::NotFound) => row.old.retain(|o| o.0 != id),
        _ => {}
    }
}

pub fn main(seeds: u64) {
    let f = Cfg::full();
    let variants: Vec<(&str, Cfg)> = vec![
        ("everything on", f),
        ("no intent record", Cfg { intent: false, ..f }),
        ("no intent, no sweep", Cfg { intent: false, sweep: false, ..f }),
        ("no settle wait", Cfg { settle: 0, ..f }),
        ("no settle, no sweep", Cfg { settle: 0, sweep: false, ..f }),
        ("store accepts old epochs", Cfg { fence: false, ..f }),
        ("no lease recheck", Cfg { lease_check: false, ..f }),
        ("no leases at all", Cfg { fence: false, lease_check: false, ..f }),
        ("no leases, no intent", Cfg { fence: false, lease_check: false, intent: false, ..f }),
        ("no sweep", Cfg { sweep: false, ..f }),
        ("names reused", Cfg { unique_names: false, ..f }),
        ("missing = recreate", Cfg { confirm_missing: false, ..f }),
        ("bare types retried", Cfg { bare_parks: false, ..f }),
        ("no freezes (easy mode)", Cfg { ttl_pause: false, ..f }),
    ];
    println!("{} seeds x 40 resources; counts are resources\n", seeds);
    println!("{:<26}{:>7}{:>8}{:>9}{:>9}{:>10}{:>8}{:>8}{:>11}  bad by class token/named/tagged/bare", "variant", "dup", "orphan", "missing", "wrongdel", "emptied", "parked", "swept", "unsettled");
    for (n, c) in variants {
        let th = std::thread::available_parallelism().map(|x| x.get() as u64).unwrap_or(4);
        let outs: Vec<Out> = std::thread::scope(|s| (0..th).map(|k| s.spawn(move || { let mut a = Out::default(); let mut i = k; while i < seeds { add(&mut a, Sim::run(c, i + 1, 40)); i += th; } a })).collect::<Vec<_>>().into_iter().map(|h| h.join().unwrap()).collect());
        let mut a = Out::default(); for o in outs { add(&mut a, o); }
        println!("{:<26}{:>7}{:>8}{:>9}{:>9}{:>10}{:>8}{:>8}{:>11}  {:?}", n, a.dup, a.orphan, a.missing, a.wrong_delete, a.empty_recreate, a.parked, a.swept, a.unsettled, a.by_class);
        if n == "everything on" { println!("   ({} resources, {} calls, {} crashes, {} freezes)", a.rows, a.calls, a.crashes, a.freezes); }
    }
}
fn add(a: &mut Out, o: Out) {
    a.dup += o.dup; a.orphan += o.orphan; a.missing += o.missing; a.wrong_delete += o.wrong_delete; a.empty_recreate += o.empty_recreate;
    a.parked += o.parked; a.swept += o.swept; a.calls += o.calls; a.crashes += o.crashes; a.freezes += o.freezes; a.unsettled += o.unsettled; a.rows += o.rows;
    for i in 0..4 { a.by_class[i] += o.by_class[i]; }
}
