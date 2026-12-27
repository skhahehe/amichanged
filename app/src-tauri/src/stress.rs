//! CPU stress test. One fixed, deterministic work unit ("chunk") of integer and
//! floating-point maths. Its answers are worked out first on one core; then every logical
//! core runs chunks flat out and each answer is checked. A wrong answer under load is a
//! hardware fault (the idea behind Prime95). The scores are this app's own units, so they
//! only compare with other runs of the same BENCH_VERSION.

use crate::iokit;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Bump when `chunk` changes: scores from different versions don't compare.
pub const BENCH_VERSION: u32 = 1;
const SEEDS: u64 = 64;
/// Points per chunk per second, so a modern core scores in the hundreds.
const SCALE: f64 = 1.0;

fn chunk(seed: u64) -> u64 {
    let mut x = std::hint::black_box(seed) | 1;
    let mut f = 1.0f64;
    let mut acc = 0u64;
    for _ in 0..100_000 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        // Plain multiply-add (never fused by rustc), so x86_64 and arm64 agree bit for bit.
        f = f * 1.000_000_1 + (x & 0xff) as f64 * 1e-9;
        acc = (acc.wrapping_add(x)).rotate_left(5) ^ f.to_bits();
    }
    acc
}

/// Ask the scheduler for performance cores (Apple silicon) and full priority.
fn high_priority() {
    // SAFETY: only changes this thread's QoS class.
    unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_USER_INTERACTIVE, 0) };
}

#[derive(Debug, Serialize)]
pub struct CpuResult {
    pub bench_version: u32,
    pub threads: usize,
    pub seconds: u32,
    /// One core, points.
    pub single: f64,
    /// All cores, best second in the first 5 s (before heat builds up).
    pub multi_peak: f64,
    /// All cores, average of the last 5 s.
    pub multi_sustained: f64,
    /// All-core points for each second, to plot.
    pub timeline: Vec<f64>,
    pub chunks: u64,
    /// Answers that came out wrong. Anything above 0 is a fault.
    pub errors: u64,
    /// Threads that finished no work at all.
    pub stalled_threads: usize,
    pub idle_cpu_c: Option<f64>,
    pub max_cpu_c: Option<f64>,
    pub idle_fans_rpm: Vec<f64>,
    pub max_fans_rpm: Vec<f64>,
}

pub fn run(seconds: u32, threads: usize) -> CpuResult {
    high_priority();
    let idle = iokit::cooling();

    let t = Instant::now();
    let expected: Arc<Vec<u64>> = Arc::new((0..SEEDS).map(chunk).collect());
    let single = SEEDS as f64 / t.elapsed().as_secs_f64() * SCALE;

    let done = Arc::new(AtomicU64::new(0));
    let errors = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let workers: Vec<_> = (0..threads)
        .map(|w| {
            let (expected, done, errors, stop) = (expected.clone(), done.clone(), errors.clone(), stop.clone());
            std::thread::spawn(move || {
                high_priority();
                let mut i = w as u64;
                let mut mine = 0u64;
                while !stop.load(Relaxed) {
                    let s = i % SEEDS;
                    if chunk(s) != expected[s as usize] {
                        errors.fetch_add(1, Relaxed);
                    }
                    done.fetch_add(1, Relaxed);
                    mine += 1;
                    i += 1;
                }
                mine
            })
        })
        .collect();

    let mut timeline = vec![];
    let mut max_cpu_c = idle.cpu_temp_c;
    let mut max_fans_rpm = idle.fans_rpm.clone();
    let start = Instant::now();
    let mut last = 0;
    for sec in 1..=seconds {
        std::thread::sleep((start + Duration::from_secs(sec as u64)).saturating_duration_since(Instant::now()));
        let now = done.load(Relaxed);
        timeline.push((now - last) as f64 * SCALE);
        last = now;
        let c = iokit::cooling();
        max_cpu_c = match (max_cpu_c, c.cpu_temp_c) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        for (m, r) in max_fans_rpm.iter_mut().zip(&c.fans_rpm) {
            *m = m.max(*r);
        }
    }
    stop.store(true, Relaxed);
    let per_thread: Vec<u64> = workers.into_iter().map(|h| h.join().unwrap_or(0)).collect();

    let head = &timeline[..timeline.len().min(5)];
    let tail = &timeline[timeline.len().saturating_sub(5)..];
    CpuResult {
        bench_version: BENCH_VERSION,
        threads,
        seconds,
        single,
        multi_peak: head.iter().cloned().fold(0.0, f64::max),
        multi_sustained: tail.iter().sum::<f64>() / tail.len().max(1) as f64,
        timeline,
        chunks: done.load(Relaxed),
        errors: errors.load(Relaxed),
        stalled_threads: per_thread.iter().filter(|&&n| n == 0).count(),
        idle_cpu_c: idle.cpu_temp_c,
        max_cpu_c,
        idle_fans_rpm: idle.fans_rpm,
        max_fans_rpm,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn chunk_is_deterministic_and_stress_runs() {
        assert_eq!(super::chunk(7), super::chunk(7));
        assert_ne!(super::chunk(7), super::chunk(8));
        let r = super::run(2, 2);
        assert_eq!(r.errors, 0);
        assert_eq!(r.stalled_threads, 0);
        assert_eq!(r.timeline.len(), 2);
        assert!(r.single > 0.0 && r.multi_peak > 0.0, "{r:?}");
    }
}
