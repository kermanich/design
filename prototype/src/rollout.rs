//! A7: a controller that keeps a version split true, and a workflow that only moves the split.
//! Prior art: kubernetes pkg/controller/deployment/rolling.go@1218fe6f2048 (surge, unhealthy copies removed first).
#[derive(Clone, Copy, PartialEq, Debug)] enum Kind { Good, NeverReady, FailsEarly, FailsLate }
#[derive(Clone, Copy)] pub struct Cfg { reject: bool, no_data_passes: bool, deadline: bool, bake: bool, scale_in_version: bool, flaps: bool, keep_watch: bool }
const FULL: Cfg = Cfg { reject: true, no_data_passes: false, deadline: true, bake: true, scale_in_version: false, flaps: true, keep_watch: true };
struct Pod { v: usize, ready_at: u32, born: u32 }
#[derive(Default, Debug, Clone)]
pub struct Out { runs: u32, rollbacks: u32, rerolls: u32, stuck: u32, wrong_end: u32, low: u32, bad_end: u32, bad_share: f64, revert_prs: u32, replaced: u32 }
struct Run { to: usize, step: usize, since: u32, started: u32 }
const STEPS: [u32; 3] = [10, 50, 100]; const CHECK: u32 = 60; const DEADLINE: u32 = 300; const END: u32 = 7200;

fn counts(n: u32, stable: usize, cand: Option<(usize, u32)>) -> Vec<(usize, u32)> { match cand { Some((v, p)) => { let c = (n * p).div_ceil(100).min(n); vec![(v, c), (stable, n - c)] } None => vec![(stable, n)] } }

pub fn sim(cfg: Cfg, seed: u64) -> Out {
    let mut r = fastrand::Rng::with_seed(seed); let mut o = Out::default(); let mut kinds = vec![Kind::Good]; let mut n = 20u32;
    let (mut git, mut stable, mut split): (usize, usize, Option<(usize, u32)>) = (0, 0, None); let mut run: Option<Run> = None; let mut rejected = std::collections::HashSet::new(); let mut tried = std::collections::HashMap::<usize, u32>::new();
    let mut pods: Vec<Pod> = (0..20).map(|_| Pod { v: 0, ready_at: 0, born: 0 }).collect(); let (mut ctl_down, mut wf_down) = (0u32, 0u32); let mut revert_at: Option<(u32, usize)> = None; let mut bake: Option<(usize, usize, u32)> = None;
    for t in 1..END {
        let calm = t > END - 1800;
        if !calm && r.f64() < 1.0 / 500.0 { kinds.push(match r.u32(0..10) { 0..=5 => Kind::Good, 6 => Kind::NeverReady, 7 | 8 => Kind::FailsEarly, _ => Kind::FailsLate }); git = kinds.len() - 1; revert_at = None; }
        if !calm && r.f64() < 1.0 / 900.0 { n = r.u32(10..40); if cfg.scale_in_version { kinds.push(kinds[git]); git = kinds.len() - 1; } }
        if let Some((at, to)) = revert_at { if t >= at { git = to; revert_at = None; } }
        if cfg.flaps && !calm { if r.f64() < 1.0 / 400.0 { ctl_down = t + r.u32(5..90); } if r.f64() < 1.0 / 400.0 { wf_down = t + r.u32(5..600); } if r.f64() < 0.01 && !pods.is_empty() { let i = r.usize(0..pods.len()); pods.swap_remove(i); } }
        // ---- controller
        if t >= ctl_down {
            let want = counts(n, stable, split); let surge = n.div_ceil(4); let min_ready = n - n / 10;
            for (v, c) in &want { while (pods.iter().filter(|p| p.v == *v).count() as u32) < *c && (pods.len() as u32) < n + surge { let ready = if kinds[*v] == Kind::NeverReady { u32::MAX } else { t + r.u32(5..20) }; pods.push(Pod { v: *v, ready_at: ready, born: t }); } }
            loop { let ready = pods.iter().filter(|p| p.ready_at <= t).count() as u32; let over = |v: usize| pods.iter().filter(|p| p.v == v).count() as u32 > want.iter().find(|w| w.0 == v).map(|w| w.1).unwrap_or(0);
                let Some(i) = (0..pods.len()).filter(|i| over(pods[*i].v)).min_by_key(|i| (pods[*i].ready_at <= t, u32::MAX - pods[*i].born)) else { break }; if pods[i].ready_at <= t && ready <= min_ready { break; } pods.swap_remove(i); }
        }
        let ready: Vec<&Pod> = pods.iter().filter(|p| p.ready_at <= t).collect(); if (ready.len() as u32) + 4 < n * 3 / 4 { o.low += 1; }
        // ---- what monitoring sees: None when the version serves nothing
        let errs = |v: usize| -> Option<f64> { let c: Vec<_> = ready.iter().filter(|p| p.v == v).collect(); if c.is_empty() { return None; } let bad = match kinds[v] { Kind::FailsEarly => 1.0, Kind::FailsLate => (c.iter().filter(|p| t > p.ready_at + 240).count() as f64) / c.len() as f64, _ => 0.0 }; Some(bad * 0.2) };
        let bad_now = ready.iter().filter(|p| kinds[p.v] != Kind::Good && errs(p.v).unwrap_or(0.0) > 0.0).count() as f64 / ready.len().max(1) as f64; o.bad_share += bad_now;
        // ---- workflow
        if t < wf_down { continue; }
        let mut fail: Option<usize> = None;
        if let Some((v, prev, until)) = bake { if errs(v).is_some_and(|e| e > 0.01) { stable = prev; bake = None; if cfg.keep_watch && run.is_some() { if cfg.reject { rejected.insert(v); } o.rollbacks += 1; } else { fail = Some(v); } } else if t > until { bake = None; } }
        if let Some(x) = &mut run {
            if x.to != git && !rejected.contains(&x.to) { run = None; split = None; o.replaced += 1; continue; } // a newer version replaces the run
            let want = counts(n, stable, Some((x.to, STEPS[x.step])))[0].1; let have = ready.iter().filter(|p| p.v == x.to).count() as u32; let e = errs(x.to);
            if e.is_some_and(|e| e > 0.01) { fail = Some(x.to); } else if cfg.deadline && t > x.since + DEADLINE { fail = Some(x.to); }
            else if t > x.since + CHECK && (have >= want || (cfg.no_data_passes && e.is_none())) { if x.step + 1 == STEPS.len() { if cfg.bake { let prev = match bake { Some((_, p, _)) if cfg.keep_watch => p, _ => stable }; bake = Some((x.to, prev, t + 600)); } stable = x.to; split = None; run = None; } else { x.step += 1; x.since = t; split = Some((x.to, STEPS[x.step])); } }
        }
        if let Some(v) = fail { o.rollbacks += 1; split = None; run = None; if cfg.reject { rejected.insert(v); } if git == v { o.revert_prs += 1; revert_at = Some((t + r.u32(60..900), stable)); } continue; }
        if run.is_none() && git != stable && !rejected.contains(&git) && bake.is_none_or(|b| b.0 != git) { let k = tried.entry(git).or_default(); *k += 1; if *k > 1 { o.rerolls += 1; } o.runs += 1; if !cfg.keep_watch { bake = None; } run = Some(Run { to: git, step: 0, since: t, started: t }); split = Some((git, STEPS[0])); }
    }
    if let Some(x) = &run { if x.started + 2400 < END { o.stuck += 1; } }
    if stable != git { o.wrong_end += 1; if std::env::var("DBG").is_ok() { println!("stable {stable} {:?} git {git} {:?} split {split:?} bake {bake:?} rejected {rejected:?} revert {revert_at:?} run {}", kinds[stable], kinds[git], run.is_some()); } } if kinds[stable] != Kind::Good { o.bad_end += 1; } o.bad_share /= END as f64; o
}
pub fn main(seeds: u64) {
    println!("{:<34}{:>7}{:>10}{:>9}{:>7}{:>10}{:>9}{:>9}{:>11}{:>10}", "variant (per 1000 services)", "runs", "replaced", "rollbk", "again", "stuck", "ends bad", "!= Git", "bad traffic", "low secs");
    for (n, c) in [("as designed, with the fixes", FULL), ("new rollout ends the old watch", Cfg { keep_watch: false, ..FULL }), ("no rejected marker", Cfg { reject: false, ..FULL }), ("no data counts as healthy", Cfg { no_data_passes: true, ..FULL }), ("no progress deadline", Cfg { deadline: false, ..FULL }), ("no watch after 100%", Cfg { bake: false, ..FULL }), ("scaling is part of the version", Cfg { scale_in_version: true, ..FULL }), ("no crashes", Cfg { flaps: false, ..FULL })] {
        let mut a = Out::default(); for s in 0..seeds { let o = sim(c, s + 1); a.runs += o.runs; a.rollbacks += o.rollbacks; a.rerolls += o.rerolls; a.stuck += o.stuck; a.wrong_end += o.wrong_end; a.bad_end += o.bad_end; a.bad_share += o.bad_share; a.low += o.low; a.replaced += o.replaced; }
        let k = 1000.0 / seeds as f64; let f = |x: u32| format!("{:.0}", x as f64 * k);
        println!("{:<34}{:>7}{:>10}{:>9}{:>7}{:>10}{:>9}{:>9}{:>10.2}%{:>10}", n, f(a.runs), f(a.replaced), f(a.rollbacks), f(a.rerolls), f(a.stuck), f(a.bad_end), f(a.wrong_end), 100.0 * a.bad_share / seeds as f64, f(a.low));
    }
}
