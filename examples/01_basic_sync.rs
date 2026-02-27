//! # Basic synchronous dispatch
//!
//! Demonstrates the simplest possible usage of `egui-event`:
//!
//! 1. Build a `Pipeline` with a single `FnProcess` stage.
//! 2. Register it on a `Dispatcher` under a stable event ID.
//! 3. Emit events, call `run()`, and consume productions.
//!
//! Run with:
//! ```text
//! cargo run --example 01_basic_sync
//! ```

use egui_event::{
    Payload,
    Dispatcher,
    EventPayload,
    Flow,
    Pipeline,
    basic_event::BasicEvent,
    fn_process::FnProcess,
    try_extract,
};

/// Stable event IDs — in a real app these would live in a shared constants module.
const COUNTER_INCREMENT: u64 = 1;
const COUNTER_RESET: u64 = 2;

fn main() {
    let mut dispatcher = Dispatcher::new();

    // ── Pipeline: increment ──────────────────────────────────────────────────
    // The payload is a 2-element Composite: [current_value: i32, delta: i32].
    // The stage unpacks the pair, computes the new value, and emits it as a
    // plain i32 production.
    let mut increment_pipeline = Pipeline::new();
    increment_pipeline.add_stage(Box::new(FnProcess::new(|ev| {
        // as_slice() is available on &dyn EventPayload for Composite payloads.
        if let Some(elems) = ev.data().as_slice()
            && elems.len() == 2
        {
            let current = try_extract!(&elems[0], i32).copied().unwrap_or(0);
            let delta = try_extract!(&elems[1], i32).copied().unwrap_or(0);
            let new_val = current + delta;
            Flow::Continue(Box::new(BasicEvent::new(COUNTER_INCREMENT, new_val)))
        } else {
            // Wrong payload shape — drop silently.
            Flow::Drop
        }
    })));
    dispatcher.register(COUNTER_INCREMENT, increment_pipeline);

    // ── Pipeline: reset ──────────────────────────────────────────────────────
    // Ignores whatever value arrives and emits 0.
    let mut reset_pipeline = Pipeline::new();
    reset_pipeline.add_stage(Box::new(FnProcess::new(|ev| {
        Flow::Continue(Box::new(BasicEvent::new(ev.id(), 0_i32)))
    })));
    dispatcher.register(COUNTER_RESET, reset_pipeline);

    // ── Simulate a frame loop ────────────────────────────────────────────────
    let mut counter = 0_i32;

    // Frame 1: increment by 5, then by 3.
    // Payload: (current, delta) → Composite([i32, i32])
    dispatcher.emit(Box::new(BasicEvent::new(
        COUNTER_INCREMENT,
        (counter, 5_i32),
    )));
    dispatcher.emit(Box::new(BasicEvent::new(
        COUNTER_INCREMENT,
        (counter + 5, 3_i32),
    )));
    dispatcher.run();

    for ev in dispatcher.take_productions() {
        if ev.id() == COUNTER_INCREMENT
            && let Some(val) = try_extract!(ev.data(), i32)
        {
            counter = *val;
            println!("counter updated → {counter}");
        }
    }
    assert_eq!(counter, 8, "expected 5 + 3 = 8");

    // Frame 2: reset — Payload::None payload (no data needed).
    dispatcher.emit(Box::new(BasicEvent::new(COUNTER_RESET, Payload::None)));
    dispatcher.run();

    for ev in dispatcher.take_productions() {
        if ev.id() == COUNTER_RESET
            && let Some(val) = try_extract!(ev.data(), i32)
        {
            counter = *val;
            println!("counter reset → {counter}");
        }
    }
    assert_eq!(counter, 0, "expected 0 after reset");

    println!("01_basic_sync: all assertions passed ✓");
}
