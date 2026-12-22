//! Std-only benchmark harness shared by the bench binaries.
//!
//! Timings come from `std::time::Instant` over auto-calibrated batches of
//! iterations. A counting global allocator reports allocations and allocated
//! bytes per iteration; these counts are the deterministic signal, timings
//! the noisy one. Threads marked with [`exclude_thread`] (the in-process HTTP
//! server) are not counted.
//!
//! Each result is printed as a human-readable line on stderr and, when
//! `B24_BENCH_OUT` names a file, appended to it as one JSON line.
#![allow(dead_code)]

pub mod data;
pub mod server;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;
use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Counting allocator
// ---------------------------------------------------------------------------

/// Wraps the system allocator and counts allocations on non-excluded threads.
pub struct Counting;

static ALLOCS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static LIVE: AtomicU64 = AtomicU64::new(0);
static PEAK: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static EXCLUDED: Cell<bool> = const { Cell::new(false) };
}

#[inline]
fn counted() -> bool {
    !EXCLUDED.try_with(Cell::get).unwrap_or(true)
}

#[inline]
fn grow(size: u64) {
    let live = LIVE.fetch_add(size, Relaxed) + size;
    PEAK.fetch_max(live, Relaxed);
}

#[inline]
fn shrink(size: u64) {
    // Memory allocated before a reset or on another thread may be freed here;
    // saturate instead of wrapping.
    let mut cur = LIVE.load(Relaxed);
    while let Err(v) = LIVE.compare_exchange_weak(cur, cur.saturating_sub(size), Relaxed, Relaxed) {
        cur = v;
    }
}

// SAFETY: every method forwards to `System` with the caller's arguments; the
// bookkeeping only touches atomics and a const-initialised thread local.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if counted() {
            ALLOCS.fetch_add(1, Relaxed);
            BYTES.fetch_add(layout.size() as u64, Relaxed);
            grow(layout.size() as u64);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if counted() {
            ALLOCS.fetch_add(1, Relaxed);
            BYTES.fetch_add(layout.size() as u64, Relaxed);
            grow(layout.size() as u64);
        }
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if counted() {
            shrink(layout.size() as u64);
        }
        unsafe { System.dealloc(ptr, layout) }
    }

    // A realloc counts as one allocation of `new_size` bytes.
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if counted() {
            ALLOCS.fetch_add(1, Relaxed);
            BYTES.fetch_add(new_size as u64, Relaxed);
            shrink(layout.size() as u64);
            grow(new_size as u64);
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Stop counting allocations made on the current thread.
pub fn exclude_thread() {
    EXCLUDED.with(|e| e.set(true));
}

#[derive(Clone, Copy)]
struct Snapshot {
    allocs: u64,
    bytes: u64,
}

fn snapshot() -> Snapshot {
    Snapshot {
        allocs: ALLOCS.load(Relaxed),
        bytes: BYTES.load(Relaxed),
    }
}

fn reset_peak() -> u64 {
    let live = LIVE.load(Relaxed);
    PEAK.store(live, Relaxed);
    live
}

// ---------------------------------------------------------------------------
// Harness
// ---------------------------------------------------------------------------

/// What one iteration processes, for the throughput column.
#[derive(Clone, Copy, Debug)]
pub enum Throughput {
    None,
    /// Bytes processed per iteration (reported as MiB/s).
    Bytes(u64),
    /// Logical items per iteration (rows, calls, commands; reported as items/s).
    Items(u64),
}

/// Per-bench sampling settings.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Number of timed samples.
    pub samples: usize,
    /// Target wall time of one sample; iterations per sample are calibrated to it.
    pub sample_time: Duration,
    /// Upper bound for the whole bench (samples are reduced, never below `min_samples`).
    pub budget: Duration,
    pub min_samples: usize,
    pub warmup: Duration,
    pub throughput: Throughput,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            samples: 30,
            sample_time: Duration::from_millis(20),
            budget: Duration::from_secs(4),
            min_samples: 10,
            warmup: Duration::from_millis(200),
            throughput: Throughput::None,
        }
    }
}

impl Config {
    pub fn bytes(mut self, n: usize) -> Self {
        self.throughput = Throughput::Bytes(n as u64);
        self
    }
    pub fn items(mut self, n: usize) -> Self {
        self.throughput = Throughput::Items(n as u64);
        self
    }
    /// Settings for slow end-to-end iterations (hundreds of milliseconds).
    pub fn heavy() -> Self {
        Self {
            samples: 10,
            sample_time: Duration::from_millis(1),
            budget: Duration::from_secs(8),
            min_samples: 5,
            warmup: Duration::from_millis(1),
            throughput: Throughput::None,
        }
    }
}

/// Result of one bench.
#[derive(Debug, Clone)]
pub struct Report {
    pub name: String,
    pub median_ns: f64,
    pub p95_ns: f64,
    pub min_ns: f64,
    pub allocs: f64,
    pub bytes: f64,
    pub peak_bytes: u64,
    pub iters: u64,
    pub samples: usize,
    pub throughput: Throughput,
    pub extra: Vec<(String, f64)>,
}

/// Collects reports and applies the command-line filter.
pub struct Suite {
    filter: Option<String>,
    list: bool,
    pub reports: Vec<Report>,
}

impl Suite {
    /// Parse `cargo bench -- [filter] [--list]`; other flags (`--bench`) are ignored.
    pub fn from_args() -> Self {
        let mut filter = None;
        let mut list = false;
        for arg in std::env::args().skip(1) {
            if arg == "--list" {
                list = true;
            } else if !arg.starts_with('-') {
                filter = Some(arg);
            }
        }
        Self {
            filter,
            list,
            reports: Vec::new(),
        }
    }

    pub fn enabled(&self, name: &str) -> bool {
        if self.list {
            println!("{name}: bench");
            return false;
        }
        self.filter.as_deref().is_none_or(|f| name.contains(f))
    }

    /// Time `routine`, one call per iteration.
    pub fn bench<R>(&mut self, name: &str, cfg: Config, mut routine: impl FnMut() -> R) {
        self.bench_with_setup(name, cfg, || (), |()| routine());
    }

    /// Time `routine` on inputs built by `setup`; setup cost (time and allocations)
    /// is excluded. Inputs of a sample are built before the sample starts.
    pub fn bench_with_setup<I, R>(
        &mut self,
        name: &str,
        cfg: Config,
        mut setup: impl FnMut() -> I,
        mut routine: impl FnMut(I) -> R,
    ) {
        if !self.enabled(name) {
            return;
        }
        // Warm up and estimate the cost of one iteration.
        let started = Instant::now();
        let mut warm_iters = 0u64;
        let mut warm_time = Duration::ZERO;
        while warm_iters == 0 || started.elapsed() < cfg.warmup {
            let input = setup();
            let t = Instant::now();
            black_box(routine(black_box(input)));
            warm_time += t.elapsed();
            warm_iters += 1;
        }
        let per_iter = (warm_time.as_nanos() as f64 / warm_iters as f64).max(1.0);
        let iters = ((cfg.sample_time.as_nanos() as f64 / per_iter) as u64).max(1);
        let sample_ns = per_iter * iters as f64;
        let affordable = (cfg.budget.as_nanos() as f64 / sample_ns) as usize;
        let samples = cfg.samples.min(affordable).max(cfg.min_samples);

        let mut times = Vec::with_capacity(samples);
        let mut allocs = 0u64;
        let mut bytes = 0u64;
        let mut peak = 0u64;
        for _ in 0..samples {
            let inputs: Vec<I> = (0..iters).map(|_| setup()).collect();
            let base = reset_peak();
            let before = snapshot();
            let t = Instant::now();
            for input in inputs {
                // Outputs are dropped inside the timed loop so that the
                // peak reflects one iteration, not a whole sample.
                drop(black_box(routine(black_box(input))));
            }
            let elapsed = t.elapsed();
            let after = snapshot();
            peak = peak.max(PEAK.load(Relaxed).saturating_sub(base));
            allocs += after.allocs - before.allocs;
            bytes += after.bytes - before.bytes;
            times.push(elapsed.as_nanos() as f64 / iters as f64);
        }
        times.sort_by(f64::total_cmp);
        let total = (samples as u64 * iters) as f64;
        let report = Report {
            name: name.to_owned(),
            median_ns: percentile(&times, 0.5),
            p95_ns: percentile(&times, 0.95),
            min_ns: times[0],
            allocs: allocs as f64 / total,
            bytes: bytes as f64 / total,
            peak_bytes: peak,
            iters,
            samples,
            throughput: cfg.throughput,
            extra: Vec::new(),
        };
        self.emit(report);
    }

    /// Record an externally measured report (for example per-call latency
    /// percentiles from a concurrent run).
    pub fn emit(&mut self, report: Report) {
        eprintln!("{}", human(&report));
        if let Ok(path) = std::env::var("B24_BENCH_OUT") {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .expect("open B24_BENCH_OUT");
            writeln!(f, "{}", json_line(&report)).expect("write B24_BENCH_OUT");
        }
        self.reports.push(report);
    }
}

/// Nearest-rank percentile of sorted data.
pub fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = ((q * sorted.len() as f64).ceil() as usize).clamp(1, sorted.len());
    sorted[rank - 1]
}

fn fmt_ns(ns: f64) -> String {
    if ns >= 1e9 {
        format!("{:.3} s", ns / 1e9)
    } else if ns >= 1e6 {
        format!("{:.3} ms", ns / 1e6)
    } else if ns >= 1e3 {
        format!("{:.3} us", ns / 1e3)
    } else {
        format!("{ns:.1} ns")
    }
}

fn throughput(r: &Report) -> Option<(f64, &'static str)> {
    let secs = r.median_ns / 1e9;
    match r.throughput {
        Throughput::None => None,
        Throughput::Bytes(b) => Some((b as f64 / secs / (1024.0 * 1024.0), "MiB/s")),
        Throughput::Items(n) => Some((n as f64 / secs, "items/s")),
    }
}

fn human(r: &Report) -> String {
    let mut s = format!(
        "{:<48} median {:>11}  p95 {:>11}  min {:>11}  allocs {:>10.1}  bytes {:>12.0}  peak {:>11}",
        r.name,
        fmt_ns(r.median_ns),
        fmt_ns(r.p95_ns),
        fmt_ns(r.min_ns),
        r.allocs,
        r.bytes,
        r.peak_bytes,
    );
    if let Some((v, unit)) = throughput(r) {
        s.push_str(&format!("  {v:.1} {unit}"));
    }
    for (k, v) in &r.extra {
        s.push_str(&format!("  {k}={v:.1}"));
    }
    s
}

fn json_line(r: &Report) -> String {
    let mut s = format!(
        "{{\"name\":{:?},\"median_ns\":{:.1},\"p95_ns\":{:.1},\"min_ns\":{:.1},\"allocs\":{:.2},\"bytes\":{:.1},\"peak_bytes\":{},\"iters\":{},\"samples\":{}",
        r.name, r.median_ns, r.p95_ns, r.min_ns, r.allocs, r.bytes, r.peak_bytes, r.iters, r.samples
    );
    if let Some((v, unit)) = throughput(r) {
        let key = if unit == "MiB/s" {
            "mib_per_s"
        } else {
            "items_per_s"
        };
        s.push_str(&format!(",\"{key}\":{v:.1}"));
    }
    for (k, v) in &r.extra {
        s.push_str(&format!(",{k:?}:{v:.1}"));
    }
    s.push('}');
    s
}

/// Build a report from per-operation latencies measured by the caller
/// (for example each call of a concurrent fan-out).
pub fn latency_report(
    name: &str,
    mut latencies_ns: Vec<f64>,
    allocs_per_op: f64,
    bytes_per_op: f64,
) -> Report {
    latencies_ns.sort_by(f64::total_cmp);
    Report {
        name: name.to_owned(),
        median_ns: percentile(&latencies_ns, 0.5),
        p95_ns: percentile(&latencies_ns, 0.95),
        min_ns: latencies_ns.first().copied().unwrap_or(0.0),
        allocs: allocs_per_op,
        bytes: bytes_per_op,
        peak_bytes: 0,
        iters: latencies_ns.len() as u64,
        samples: 1,
        throughput: Throughput::None,
        extra: Vec::new(),
    }
}

/// Count allocations made by `f` on counted threads.
pub fn count_allocs<R>(f: impl FnOnce() -> R) -> (R, u64, u64) {
    let before = snapshot();
    let r = f();
    let after = snapshot();
    (r, after.allocs - before.allocs, after.bytes - before.bytes)
}
