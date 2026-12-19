mod core;
mod gitops;
mod helm;
mod rollout;
mod scale;
mod types;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize, d: u64| a.get(i).and_then(|x| x.parse().ok()).unwrap_or(d);
    match a.get(1).map(|s| s.as_str()) {
        Some("core") => core::main(n(2, 500)),
        Some("types") => types::main(&a[2], &a[3], &a[4]),
        Some("git") => gitops::main(&a[2]),
        Some("rollout") => rollout::main(n(2, 2000)),
        Some("scale") => scale::main(&a[2], n(3, 100_000)),
        Some("reopen") => scale::reopen(&a[2]),
        Some("noop") => {}
        Some("helm") => helm::main(&a[2]),
        _ => eprintln!("usage: proto core|types"),
    }
}
