//! # Async dispatch example
//!
//! Demonstrates `emit_async` and `poll_productions` on a small workload that
//! simulates heavy background work.
//!
//! Key points:
//!
//! * `emit_async` is fire-and-forget; the caller thread is never blocked.
//! * The internal production channel is **unbounded** — results are never dropped due to
//!   back-pressure.  Drain the channel frequently via `poll_productions`.
//!
//! Run with:
//! ```text
//! cargo run --example 04_async_dispatch
//! ```

use {
    egui_event::{
        basic_event::BasicEvent,
        fn_process::FnProcess,
        try_extract,
        Dispatcher,
        Flow,
        Pipeline,
    },
    std::time::{Duration, Instant},
};

const HEAVY_TASK: u64 = 20;

fn main() {
    let mut dispatcher = Dispatcher::with_pool_size(2);

    // ── Pipeline: heavy task — simulates CPU-bound work. ─────────────────────
    let mut heavy_pipeline = Pipeline::new();
    heavy_pipeline.add_stage(Box::new(FnProcess::new(|ev| {
        let n = try_extract!(ev.data(), u32).copied().unwrap_or(0);
        // Simulate work proportional to the input.
        let result: u64 = (0..=u64::from(n)).sum();
        Flow::Continue(Box::new(BasicEvent::new(ev.id(), result)))
    })));
    dispatcher.register(HEAVY_TASK, heavy_pipeline);

    // ── Normal async usage ────────────────────────────────────────────────────
    println!("--- Async dispatch ---");

    let batch: Vec<u32> = (1..=8).collect();
    for n in &batch {
        dispatcher.emit_async(Box::new(BasicEvent::new(HEAVY_TASK, *n)));
    }

    // Poll until all results arrive (with a generous timeout).
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut collected = Vec::new();
    while collected.len() < batch.len() && Instant::now() < deadline {
        dispatcher.poll_productions();
        collected.extend(dispatcher.take_productions());
        if collected.len() < batch.len() {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    assert_eq!(
        collected.len(),
        batch.len(),
        "expected {} productions, got {}",
        batch.len(),
        collected.len()
    );

    let mut sums: Vec<u64> = collected
        .iter()
        .filter_map(|ev| try_extract!(ev.data(), u64).copied())
        .collect();
    sums.sort_unstable();

    // Triangle numbers for 1..=8.
    let expected_sums: Vec<u64> = (1u32..=8).map(|n| (0..=u64::from(n)).sum()).collect();
    assert_eq!(sums, expected_sums, "unexpected sums");

    println!("Received sums: {sums:?}");
    println!(
        "Dropped events (no pipeline): {}",
        dispatcher.dropped_events()
    );

    println!("\n04_async_dispatch: all assertions passed ✓");
}
