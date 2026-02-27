//! Integration tests for egui-event.

use egui_event::{
    Dispatcher,
    Event,
    EventPayload,
    Flow,
    Payload,
    Pipeline,
    basic_event::BasicEvent,
    fn_process::FnProcess,
    try_extract,
};

// ── Payload ─────────────────────────────────────────────────────────────────────────────

#[test]
fn payload_primitives() {
    assert_eq!(try_extract!(Payload::from(true), bool).copied(), Some(true));
    assert_eq!(try_extract!(Payload::from(42_i32), i32).copied(), Some(42));
    assert_eq!(try_extract!(Payload::from(99_i64), i64).copied(), Some(99));
    assert_eq!(
        try_extract!(Payload::from(7_usize), usize).copied(),
        Some(7)
    );
    assert_eq!(
        try_extract!(Payload::from(1.5_f32), f32).copied(),
        Some(1.5)
    );
    assert_eq!(
        try_extract!(Payload::from(2.5_f64), f64).copied(),
        Some(2.5)
    );
    assert_eq!(
        try_extract!(Payload::from("hello"), String).map(|s| s.as_str()),
        Some("hello")
    );
    assert_eq!(
        try_extract!(Payload::from(String::from("world")), String).map(|s| s.as_str()),
        Some("world")
    );
    // New integer types
    assert_eq!(try_extract!(Payload::from(1_i8), i8).copied(), Some(1));
    assert_eq!(try_extract!(Payload::from(-2_i16), i16).copied(), Some(-2));
    assert_eq!(try_extract!(Payload::from(5_u8), u8).copied(), Some(5));
    assert_eq!(try_extract!(Payload::from(6_u16), u16).copied(), Some(6));
    assert_eq!(try_extract!(Payload::from(3_u32), u32).copied(), Some(3));
    assert_eq!(try_extract!(Payload::from(4_u64), u64).copied(), Some(4));
}

#[test]
fn payload_wrong_variant_returns_none() {
    assert_eq!(try_extract!(Payload::from(42_i32), bool), None);
    assert_eq!(try_extract!(Payload::from(true), i32), None);
}

#[test]
fn payload_is_none() {
    assert!(Payload::None.is_none());
    assert!(!Payload::from(0_i32).is_none());
}

#[test]
fn payload_composite_at() {
    let d: Payload = (10_i32, 20_i32).into();
    let slice = d.as_slice().unwrap();
    assert_eq!(try_extract!(&slice[0], i32).copied(), Some(10));
    assert_eq!(try_extract!(&slice[1], i32).copied(), Some(20));
    assert!(slice.get(2).is_none());
}

#[test]
fn payload_composite_triple() {
    let d: Payload = (1_i32, 2_i64, "x").into();
    let slice = d.as_slice().unwrap();
    assert_eq!(try_extract!(&slice[0], i32).copied(), Some(1));
    assert_eq!(try_extract!(&slice[1], i64).copied(), Some(2));
    assert_eq!(
        try_extract!(&slice[2], String).map(|s| s.as_str()),
        Some("x")
    );
}

#[test]
fn payload_custom_downcast() {
    #[derive(Debug, PartialEq, Clone)]
    struct Foo(i32);

    let d = Payload::custom(Foo(99));
    let any = d.as_any();
    let foo = any.downcast_ref::<Foo>().expect("downcast failed");
    assert_eq!(foo, &Foo(99));
}

#[test]
fn payload_clone() {
    let orig = Payload::from(123_i32);
    let cloned = orig.clone();
    assert_eq!(try_extract!(cloned, i32).copied(), Some(123));
}

// ── BasicEvent ────────────────────────────────────────────────────────────────

#[test]
fn basic_event_id_and_data() {
    let ev = BasicEvent::new(42, 7_i32);
    assert_eq!(ev.id(), 42);
    assert_eq!(try_extract!(ev.data(), i32).copied(), Some(7));
}

#[test]
fn basic_event_payload_ref() {
    let ev = BasicEvent::new(1, "hi");
    assert_eq!(
        try_extract!(ev.payload(), String).map(|s| s.as_str()),
        Some("hi")
    );
}

// ── Pipeline ──────────────────────────────────────────────────────────────────

#[test]
fn pipeline_pass_through() {
    let mut p = Pipeline::new();
    p.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    let ev = BasicEvent::new(1, 0_i32);
    let out = p.run(Box::new(ev));
    let Flow::Continue(out) = out else {
        panic!("expected Continue")
    };
    assert_eq!(try_extract!(out.data(), i32).copied(), Some(0));
}

#[test]
fn pipeline_transform() {
    let mut p = Pipeline::new();
    // Stage: add 10 to i32 payload
    p.add_stage(Box::new(FnProcess::new(|ev| {
        let val = try_extract!(ev.data(), i32).copied().unwrap_or(0);
        Flow::Continue(Box::new(BasicEvent::new(ev.id(), val + 10)))
    })));

    let out = p.run(Box::new(BasicEvent::new(1, 5_i32)));
    let Flow::Continue(out) = out else {
        panic!("expected Continue")
    };
    assert_eq!(try_extract!(out.data(), i32).copied(), Some(15));
}

#[test]
fn pipeline_break_stops_early() {
    let mut p = Pipeline::new();
    p.add_stage(Box::new(FnProcess::new(|ev| {
        Flow::Break(Box::new(BasicEvent::new(ev.id(), 99_i32)))
    })));
    // This stage must NOT run
    p.add_stage(Box::new(FnProcess::new(|_ev| {
        panic!("should not be reached");
    })));

    let out = p.run(Box::new(BasicEvent::new(1, 0_i32)));
    let Flow::Break(out) = out else {
        panic!("expected Break")
    };
    assert_eq!(try_extract!(out.data(), i32).copied(), Some(99));
}

#[test]
fn pipeline_drop_returns_none() {
    let mut p = Pipeline::new();
    p.add_stage(Box::new(FnProcess::new(|_ev| Flow::Drop)));
    let out = p.run(Box::new(BasicEvent::new(1, 0_i32)));
    assert!(matches!(out, Flow::Drop));
}

#[test]
fn pipeline_empty_passes_through() {
    let p = Pipeline::new();
    let out = p.run(Box::new(BasicEvent::new(5, 3_i32)));
    let Flow::Continue(out) = out else {
        panic!("expected Continue")
    };
    assert_eq!(try_extract!(out.data(), i32).copied(), Some(3));
}

#[test]
fn pipeline_multiple_stages_in_order() {
    let mut p = Pipeline::new();
    // stage 1: multiply by 2
    p.add_stage(Box::new(FnProcess::new(|ev| {
        let v = try_extract!(ev.data(), i32).copied().unwrap_or(0);
        Flow::Continue(Box::new(BasicEvent::new(ev.id(), v * 2)))
    })));
    // stage 2: add 1
    p.add_stage(Box::new(FnProcess::new(|ev| {
        let v = try_extract!(ev.data(), i32).copied().unwrap_or(0);
        Flow::Continue(Box::new(BasicEvent::new(ev.id(), v + 1)))
    })));

    // 3 * 2 + 1 = 7
    let out = p.run(Box::new(BasicEvent::new(1, 3_i32)));
    let Flow::Continue(out) = out else {
        panic!("expected Continue")
    };
    assert_eq!(try_extract!(out.data(), i32).copied(), Some(7));
}
// ── Dispatcher (sync) ─────────────────────────────────────────────────────────

const EV_ADD: u64 = 1;
const EV_OUT: u64 = 2;

fn make_add_pipeline() -> Pipeline {
    let mut p = Pipeline::new();
    p.add_stage(Box::new(FnProcess::new(|ev| {
        let v = try_extract!(ev.data(), i32).copied().unwrap_or(0);
        Flow::Continue(Box::new(BasicEvent::new(EV_OUT, v + 10)))
    })));
    p
}

#[test]
fn dispatcher_sync_run_produces() {
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_add_pipeline());
    d.emit(Box::new(BasicEvent::new(EV_ADD, 5_i32)));
    d.run();
    let prods = d.take_productions();
    assert_eq!(prods.len(), 1);
    assert_eq!(prods[0].id(), EV_OUT);
    assert_eq!(try_extract!(prods[0].data(), i32).copied(), Some(15));
}

#[test]
fn dispatcher_no_pipeline_no_production() {
    let mut d = Dispatcher::new();
    d.emit(Box::new(BasicEvent::new(99, 0_i32)));
    d.run();
    assert!(d.take_productions().is_empty());
}

#[test]
fn dispatcher_take_productions_clears_buffer() {
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_add_pipeline());
    d.emit(Box::new(BasicEvent::new(EV_ADD, 1_i32)));
    d.run();
    let _first = d.take_productions();
    assert!(d.take_productions().is_empty());
}

#[test]
fn dispatcher_multiple_events_multiple_productions() {
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_add_pipeline());
    d.emit(Box::new(BasicEvent::new(EV_ADD, 1_i32)));
    d.emit(Box::new(BasicEvent::new(EV_ADD, 2_i32)));
    d.emit(Box::new(BasicEvent::new(EV_ADD, 3_i32)));
    d.run();
    let prods = d.take_productions();
    assert_eq!(prods.len(), 3);
    let values: Vec<i32> = prods
        .iter()
        .map(|e| try_extract!(e.data(), i32).copied().unwrap())
        .collect();
    assert_eq!(values, vec![11, 12, 13]);
}

#[test]
fn dispatcher_drop_pipeline_no_production() {
    let mut p = Pipeline::new();
    p.add_stage(Box::new(FnProcess::new(|_ev| Flow::Drop)));

    let mut d = Dispatcher::new();
    d.register(EV_ADD, p);
    d.emit(Box::new(BasicEvent::new(EV_ADD, 5_i32)));
    d.run();
    assert!(d.take_productions().is_empty());
}

#[test]
fn dispatcher_unreg_removes_pipeline() {
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_add_pipeline());
    d.unregister(EV_ADD);
    d.emit(Box::new(BasicEvent::new(EV_ADD, 5_i32)));
    d.run();
    assert!(d.take_productions().is_empty());
}

#[test]
fn dispatcher_dispatch_immediate() {
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_add_pipeline());
    // dispatch bypasses the queue and processes immediately
    d.dispatch(Box::new(BasicEvent::new(EV_ADD, 0_i32)));
    // No need to call run() – production should already be present
    let prods = d.take_productions();
    assert_eq!(prods.len(), 1);
    assert_eq!(try_extract!(prods[0].data(), i32).copied(), Some(10));
}

// ── Dispatcher (async) ────────────────────────────────────────────────────────

#[test]
fn dispatcher_async_produces_after_poll() {
    use std::{thread, time::Duration};

    let mut d = Dispatcher::new();
    let mut p = Pipeline::new();
    p.add_stage(Box::new(FnProcess::new(|ev| {
        thread::sleep(Duration::from_millis(20)); // simulate work
        let v = try_extract!(ev.data(), i32).copied().unwrap_or(0);
        Flow::Continue(Box::new(BasicEvent::new(EV_OUT, v + 1)))
    })));
    d.register(EV_ADD, p);

    d.emit_async(Box::new(BasicEvent::new(EV_ADD, 41_i32)));

    // Accumulate results until one arrives (max 500 ms).
    let deadline = std::time::Instant::now() + Duration::from_millis(500);
    loop {
        d.poll_productions();
        if !d.productions().is_empty() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "async result timed out"
        );
        thread::sleep(Duration::from_millis(5));
    }
    let prods = d.take_productions();
    assert_eq!(prods.len(), 1);
    assert_eq!(try_extract!(prods[0].data(), i32).copied(), Some(42));
}

// ── try_extract! macro
// ────────────────────────────────────────────────────────────────────────────

#[test]
fn try_extract_macro_custom_type() {
    #[derive(Clone, Debug, PartialEq)]
    struct Payload {
        x: i32,
    }

    let ev = BasicEvent::new(1, egui_event::Payload::custom(Payload { x: 7 }));
    let extracted = egui_event::try_extract!(ev.data(), Payload);
    assert_eq!(extracted, Some(&Payload { x: 7 }));
}

#[test]
fn try_extract_macro_primitive_i32() {
    // Critical fix: try_extract! must work for primitive variants, not just Custom.
    let ev = BasicEvent::new(1, 42_i32);
    let extracted = egui_event::try_extract!(ev.data(), i32);
    assert_eq!(extracted, Some(&42_i32));
}

#[test]
fn try_extract_macro_wrong_type_returns_none() {
    let ev = BasicEvent::new(1, 42_i32);
    let extracted = egui_event::try_extract!(ev.data(), bool);
    assert_eq!(extracted, None);
}

// ── Pipeline introspection
// ───────────────────────────────────────────────────────────────────────────

#[test]
fn pipeline_stage_count() {
    let mut p = Pipeline::new();
    assert_eq!(p.stage_count(), 0);
    p.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    assert_eq!(p.stage_count(), 1);
    p.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    assert_eq!(p.stage_count(), 2);
}

// ── Dispatcher introspection
// ─────────────────────────────────────────────────────────────────────────

#[test]
fn dispatcher_clear_productions() {
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_add_pipeline());
    d.emit(Box::new(BasicEvent::new(EV_ADD, 1_i32)));
    d.run();
    assert_eq!(d.productions().len(), 1);
    d.clear_productions();
    assert!(d.productions().is_empty());
    // take_productions should also be empty now
    assert!(d.take_productions().is_empty());
}

// ── Nested Pipeline (Pipeline implements Process) ───────────────────────────────────────

#[test]
fn nested_pipeline_as_stage() {
    // Inner pipeline: multiply by 3
    let mut inner = Pipeline::new();
    inner.add_stage(Box::new(FnProcess::new(|ev| {
        let v = try_extract!(ev.data(), i32).copied().unwrap_or(0);
        Flow::Continue(Box::new(BasicEvent::new(ev.id(), v * 3)))
    })));

    // Outer pipeline: add 1, then run inner pipeline
    let mut outer = Pipeline::new();
    outer.add_stage(Box::new(FnProcess::new(|ev| {
        let v = try_extract!(ev.data(), i32).copied().unwrap_or(0);
        Flow::Continue(Box::new(BasicEvent::new(ev.id(), v + 1)))
    })));
    outer.add_stage(Box::new(inner));

    // (2 + 1) * 3 = 9
    let out = outer.run(Box::new(BasicEvent::new(1, 2_i32)));
    let Flow::Continue(out) = out else {
        panic!("expected Continue")
    };
    assert_eq!(try_extract!(out.data(), i32).copied(), Some(9));
}

// ── Pipeline::remove_stage / clear_stages ───────────────────────────────────

#[test]
fn pipeline_remove_stage_in_range() {
    let mut p = Pipeline::new();
    let id0 = p.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    let _id1 = p.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    assert_eq!(p.stage_count(), 2);
    let removed = p.remove_stage(id0);
    assert!(removed.is_some());
    assert_eq!(p.stage_count(), 1);
}

#[test]
fn pipeline_remove_stage_out_of_range_returns_none() {
    let mut p = Pipeline::new();
    // Fabricate a StageId that was never issued by this pipeline.
    let id0 = p.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    let removed = p.remove_stage(id0); // valid
    assert!(removed.is_some());
    // Attempt to remove same id again — should return None.
    assert!(p.remove_stage(id0).is_none());
}

#[test]
fn pipeline_clear_stages() {
    let mut p = Pipeline::new();
    p.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    p.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    p.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    assert_eq!(p.stage_count(), 3);
    p.clear_stages();
    assert_eq!(p.stage_count(), 0);
    // After clear the pipeline runs as a pass-through (no stages).
    let out = p.run(Box::new(BasicEvent::new(1, 7_i32)));
    let Flow::Continue(out) = out else {
        panic!("expected Continue")
    };
    assert_eq!(try_extract!(out.data(), i32).copied(), Some(7));
}

// ── Dispatcher::has_pipeline / registered_ids ───────────────────────────────

#[test]
fn dispatcher_has_pipeline() {
    let mut d = Dispatcher::new();
    assert!(!d.has_pipeline(EV_ADD));
    d.register(EV_ADD, make_add_pipeline());
    assert!(d.has_pipeline(EV_ADD));
    d.unregister(EV_ADD);
    assert!(!d.has_pipeline(EV_ADD));
}

#[test]
fn dispatcher_registered_ids() {
    let mut d = Dispatcher::new();
    assert_eq!(d.registered_ids().count(), 0);
    d.register(EV_ADD, make_add_pipeline());
    d.register(EV_OUT, make_add_pipeline());
    let mut ids: Vec<u64> = d.registered_ids().copied().collect();
    ids.sort();
    assert_eq!(ids, vec![EV_ADD, EV_OUT]);
    d.unregister(EV_ADD);
    assert_eq!(d.registered_ids().count(), 1);
}

// ── Dispatcher::dropped_events counter ───────────────────────────────────────

#[test]
fn dispatcher_dropped_events_counter() {
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_add_pipeline());

    // Emit to unregistered event ID
    d.emit(Box::new(BasicEvent::new(999, 0_i32)));
    d.run();

    assert_eq!(d.dropped_events(), 1);

    // Dispatch to unregistered event ID
    d.dispatch(Box::new(BasicEvent::new(998, 0_i32)));
    assert_eq!(d.dropped_events(), 2);

    // Reset counter
    d.reset_dropped_events();
    assert_eq!(d.dropped_events(), 0);
}

// ── Dispatcher::try_emit ───────────────────────────────────────────────────

#[test]
fn dispatcher_try_emit_backpressure() {
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_add_pipeline());

    // try_emit succeeds when under capacity
    let result = d.try_emit(Box::new(BasicEvent::new(EV_ADD, 1_i32)), 10);
    assert!(result.is_ok());
    assert_eq!(d.pending_count(), 1);

    // Fill up to capacity
    for i in 0..9 {
        let _ = d.try_emit(Box::new(BasicEvent::new(EV_ADD, i)), 10);
    }
    assert_eq!(d.pending_count(), 10);

    // try_emit fails when at capacity
    let result = d.try_emit(Box::new(BasicEvent::new(EV_ADD, 99_i32)), 10);
    assert!(result.is_err());
    assert_eq!(d.pending_count(), 10); // Not added
}

// ── Dispatcher::clear_pending ───────────────────────────────────────────────

#[test]
fn dispatcher_clear_pending() {
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_add_pipeline());

    d.emit(Box::new(BasicEvent::new(EV_ADD, 1_i32)));
    d.emit(Box::new(BasicEvent::new(EV_ADD, 2_i32)));
    assert_eq!(d.pending_count(), 2);

    d.clear_pending();
    assert_eq!(d.pending_count(), 0);

    d.run();
    assert_eq!(d.take_productions().len(), 0);
}

// ── Dispatcher::drain_productions ───────────────────────────────────────────

#[test]
fn dispatcher_drain_productions() {
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_add_pipeline());

    d.emit(Box::new(BasicEvent::new(EV_ADD, 1_i32)));
    d.emit(Box::new(BasicEvent::new(EV_ADD, 2_i32)));
    d.run();

    let mut count = 0;
    for ev in d.drain_productions() {
        count += 1;
        let _ = try_extract!(ev.data(), i32);
    }
    assert_eq!(count, 2);
    assert_eq!(d.productions().len(), 0);
}

// ── Dispatcher::shrink_to_fit ─────────────────────────────────────────────────

#[test]
fn dispatcher_shrink_to_fit() {
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_add_pipeline());

    // Emit many events to grow the buffer
    for i in 0..100 {
        d.emit(Box::new(BasicEvent::new(EV_ADD, i)));
    }
    d.run();
    let _ = d.take_productions();

    // Shrink should not panic
    d.shrink_to_fit();
}

// ── Dispatcher::reserve_pipelines ─────────────────────────────────────────────

#[test]
fn dispatcher_reserve_pipelines() {
    let mut d = Dispatcher::new();
    d.reserve_pipelines(100);

    for i in 0..100 {
        d.register(i, make_add_pipeline());
    }
    assert_eq!(d.registered_ids().count(), 100);
}

// ── Dispatcher::pending_iter ──────────────────────────────────────────────────

#[test]
fn dispatcher_pending_iter() {
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_add_pipeline());

    d.emit(Box::new(BasicEvent::new(EV_ADD, 1_i32)));
    d.emit(Box::new(BasicEvent::new(EV_ADD, 2_i32)));

    let ids: Vec<u64> = d.pending_iter().map(|ev| ev.id()).collect();
    assert_eq!(ids, vec![EV_ADD, EV_ADD]);
}

// ── Dispatcher::reserve_pending ───────────────────────────────────────────────

#[test]
fn dispatcher_reserve_pending() {
    let mut d = Dispatcher::new();
    d.reserve_pending(100);

    for i in 0..50 {
        d.emit(Box::new(BasicEvent::new(EV_ADD, i)));
    }
    assert_eq!(d.pending_count(), 50);
}

// ── Panic recovery (catch_unwind) ────────────────────────────────────────────

/// A pipeline stage that always panics with a known message.
fn make_panicking_pipeline(_ev_out: u64) -> Pipeline {
    let mut p = Pipeline::new();
    p.add_stage(Box::new(FnProcess::new(move |_ev| {
        panic!("deliberate test panic");
        #[allow(unreachable_code)]
        Flow::Continue(Box::new(BasicEvent::new(_ev_out, 0_i32)))
    })));
    p
}

#[test]
fn dispatcher_dispatch_panic_does_not_crash() {
    // A panicking pipeline stage must not propagate out of dispatch().
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_panicking_pipeline(EV_OUT));

    // This must not unwind past dispatch().
    d.dispatch(Box::new(BasicEvent::new(EV_ADD, 1_i32)));

    // No production should have been emitted (the panic aborted the pipeline).
    assert_eq!(d.take_productions().len(), 0);

    // The dispatcher must still be usable after the caught panic.
    d.register(EV_ADD, make_add_pipeline());
    d.dispatch(Box::new(BasicEvent::new(EV_ADD, 5_i32)));
    let prods = d.take_productions();
    assert_eq!(prods.len(), 1);
    assert_eq!(try_extract!(prods[0].data(), i32).copied(), Some(15));
}

#[test]
fn dispatcher_run_panic_does_not_crash() {
    // Panics inside run() (via the pending queue) must also be caught.
    let mut d = Dispatcher::new();
    d.register(EV_ADD, make_panicking_pipeline(EV_OUT));

    d.emit(Box::new(BasicEvent::new(EV_ADD, 1_i32)));
    d.run(); // must not panic

    assert_eq!(d.take_productions().len(), 0);

    // Dispatcher remains usable.
    d.unregister(EV_ADD);
    d.register(EV_ADD, make_add_pipeline());
    d.emit(Box::new(BasicEvent::new(EV_ADD, 3_i32)));
    d.run();
    let prods = d.take_productions();
    assert_eq!(prods.len(), 1);
    assert_eq!(try_extract!(prods[0].data(), i32).copied(), Some(13));
}

#[test]
fn app_dispatcher_dispatch_panic_does_not_crash() {
    use egui_event::{AppDispatcher, AppPipeline, app_process::FnAppProcess};

    #[derive(Debug, Default)]
    struct TestApp {
        counter: i32,
    }

    let mut d: AppDispatcher<TestApp> = AppDispatcher::new();

    // Pure pipeline that panics.
    let mut pure_p = Pipeline::new();
    pure_p.add_stage(Box::new(FnProcess::new(|_ev| {
        panic!("pure panic");
        #[allow(unreachable_code)]
        Flow::Drop
    })));
    d.register(EV_ADD, pure_p);

    // App pipeline that panics.
    let mut app_p: AppPipeline<TestApp> = AppPipeline::new();
    app_p.add_stage(Box::new(FnAppProcess::new(|app: &mut TestApp, _ev| {
        app.counter += 1; // mutate before panic
        panic!("app panic");
        #[allow(unreachable_code)]
        Flow::Drop
    })));
    d.register_app(EV_OUT, app_p);

    let mut app = TestApp::default();

    // Pure panic — must not propagate.
    d.dispatch(&mut app, Box::new(BasicEvent::new(EV_ADD, 0_i32)));
    assert_eq!(d.take_productions().len(), 0);

    // App panic — must not propagate.
    d.dispatch(&mut app, Box::new(BasicEvent::new(EV_OUT, 0_i32)));
    assert_eq!(d.take_productions().len(), 0);

    // Dispatcher must still be usable after both panics.
    d.unregister(EV_ADD);
    let mut ok_p = Pipeline::new();
    ok_p.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    d.register(EV_ADD, ok_p);
    d.dispatch(&mut app, Box::new(BasicEvent::new(EV_ADD, 0_i32)));
    assert_eq!(d.take_productions().len(), 1);
}
