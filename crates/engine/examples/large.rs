//! Times reports of a large model:
//! `cargo run --release -p mcbuilder-engine --example large -- THREADS RUNS`.

#[path = "../tests/common/large.rs"]
mod large;

use std::num::{NonZeroU64, NonZeroUsize};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use mcbuilder_engine::runtime::Plan;

fn main() {
    let mut args = std::env::args().skip(1);
    let usage = "usage: large THREADS RUNS";
    let threads: NonZeroUsize = args.next().and_then(|a| a.parse().ok()).expect(usage);
    let runs: u64 = args.next().and_then(|a| a.parse().ok()).expect(usage);
    let model = large::model(40);
    for name in model.policies() {
        let plan = Plan {
            policy: model.policy(name),
            seed: 1,
            players: runs,
            campaign: NonZeroU64::MIN,
            threads,
        };
        let start = Instant::now();
        let done = AtomicU64::new(0);
        let shown = Mutex::new(Instant::now());
        let report = model.report(&plan, |more| {
            let done = done.fetch_add(more, Ordering::Relaxed) + more;
            let mut shown = shown.lock().unwrap();
            if shown.elapsed() > Duration::from_secs(2) {
                *shown = Instant::now();
                eprintln!("{done} of {runs} runs");
            }
        });
        let report = report.unwrap();
        let rate = runs as f64 / start.elapsed().as_secs_f64();
        let win = report.policies[0].outcomes[0].share;
        println!("{name}: {rate:.0} runs/s, {:.1}% won", win * 100.0);
    }
}
