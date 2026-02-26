//! # Async dispatch with back-pressure monitoring
//!
//! Demonstrates `emit_async`, `poll_productions`, `lost_productions`, and
//! `try_emit_async` on a small workload that simulates heavy background work.
//!
//! Key points:
//!
//! * `emit_async` is fire-and-forget; the caller thread is never blocked.
//! * Results arrive via an internal bounded channel; drain it frequently.
//! * When the channel is full, `lost_productions` is incremented.
//! * `try_emit_async` lets the caller decide what to do when the channel is saturated rather than
//!   silently discarding the result.
//!
//! Run with:
//! ```text
//! cargo run --example 04_async_dispatch
//! ```

use {
    egui_event::{
        Dispatcher,
        Flow,
        Pipeline,
        basic_event::BasicEvent,
        fn_process::FnProcess,
        try_extract,
    },
    std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::{Duration, Instant},
    },
};

const HEAVY_TASK: u64 = 20;
const QUICK_TASK: u64 = 21;

fn main() {
    // ── Dispatcher with a small pool (2 workers) to make back-pressure visible.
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

    // ── Pipeline: quick task — pass-through. ─────────────────────────────────
    let mut quick_pipeline = Pipeline::new();
    quick_pipeline.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    dispatcher.register(QUICK_TASK, quick_pipeline);

    // ── Part 1: normal async usage ────────────────────────────────────────────
    println!("--- Part 1: normal async dispatch ---");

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
        "Lost productions (should be 0): {}",
        dispatcher.lost_productions()
    );
    assert_eq!(dispatcher.lost_productions(), 0);

    // ── Part 2: try_emit_async with explicit error handling ───────────────────
    println!("\n--- Part 2: try_emit_async ---");

    let mut rejected = 0_usize;
    let mut accepted = 0_usize;
    dispatcher.reset_lost_productions();

    // Flood the dispatcher faster than it can drain; some may be rejected when
    // the pool is saturated.  We catch Err and count it instead of discarding.
    for i in 0_u32..20 {
        match dispatcher.try_emit_async(Box::new(BasicEvent::new(QUICK_TASK, i))) {
            Ok(()) => accepted += 1,
            Err(_rejected_event) => {
                // In a real app: log, retry, or queue locally.
                rejected += 1;
            }
        }
    }

    // Drain remaining.
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut part2_collected = 0_usize;
    while part2_collected < accepted && Instant::now() < deadline {
        dispatcher.poll_productions();
        part2_collected += dispatcher.take_productions().len();
        if part2_collected < accepted {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    println!(
        "Accepted: {accepted}, Rejected at call site: {rejected}, Collected: {part2_collected}"
    );
    println!(
        "lost_productions counter (channel-full drops): {}",
        dispatcher.lost_productions()
    );

    // ── Part 3: back-pressure counter ────────────────────────────────────────
    println!("\n--- Part 3: back-pressure counter demo ---");

    dispatcher.reset_lost_productions();

    // Use a tiny 1-worker pool with a very small channel (pool_size * 4 = 4 slots).
    let mut tight = Dispatcher::with_pool_size(1);

    // Register a slow pipeline to ensure channel fills up.
    let in_flight = Arc::new(AtomicUsize::new(0));
    let in_flight_clone = Arc::clone(&in_flight);
    let mut slow_pipeline = Pipeline::new();
    slow_pipeline.add_stage(Box::new(FnProcess::new(move |ev| {
        in_flight_clone.fetch_add(1, Ordering::Relaxed);
        // Simulate a slow operation.
        std::thread::sleep(Duration::from_millis(50));
        in_flight_clone.fetch_sub(1, Ordering::Relaxed);
        Flow::Continue(ev)
    })));
    tight.register(1, slow_pipeline);

    // Emit more events than the channel can hold (4 slots + 1 in flight).
    for _ in 0..10 {
        tight.emit_async(Box::new(BasicEvent::new(1, 0_i32)));
    }

    std::thread::sleep(Duration::from_millis(300));
    tight.poll_productions();
    let lost = tight.lost_productions();
    println!("Tight dispatcher lost_productions: {lost}");
    // We expect some losses; just confirm the counter is working.
    println!("(non-zero = back-pressure was triggered)");

    println!("\n04_async_dispatch: all assertions passed ✓");
}
