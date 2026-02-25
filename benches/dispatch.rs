//! Benchmarks for egui-event dispatch throughput.
//!
//! Run with:
//! ```
//! cargo bench
//! ```

use {
    criterion::{BenchmarkId, Criterion, criterion_group, criterion_main},
    egui_event::{Dispatcher, Flow, Pipeline, basic_event::BasicEvent, fn_process::FnProcess},
};

// ── helpers ──────────────────────────────────────────────────────────────────

/// Build a pipeline with `stages` pass-through stages.
fn pass_through_pipeline(stages: usize) -> Pipeline {
    let mut p = Pipeline::new();
    for _ in 0..stages {
        p.add_stage(Box::new(FnProcess::new(Flow::Continue)));
    }
    p
}

/// Build a pipeline with `stages` transform stages (each adds 1 to an i32 payload).
fn transform_pipeline(stages: usize) -> Pipeline {
    let mut p = Pipeline::new();
    for _ in 0..stages {
        p.add_stage(Box::new(FnProcess::new(|ev| {
            let v = egui_event::try_extract!(ev.data(), i32)
                .copied()
                .unwrap_or(0);
            Flow::Continue(Box::new(BasicEvent::new(ev.id(), v + 1)))
        })));
    }
    p
}

// ── benchmarks ───────────────────────────────────────────────────────────────

/// Synchronous dispatch: emit N events through a single pass-through stage, call run().
fn bench_sync_dispatch_passthrough(c: &mut Criterion) {
    let mut group = c.benchmark_group("sync_dispatch_passthrough");

    for batch in [1_usize, 10, 100, 1_000] {
        group.bench_with_input(BenchmarkId::from_parameter(batch), &batch, |b, &n| {
            let mut d = Dispatcher::new();
            d.register(1, pass_through_pipeline(1));

            b.iter(|| {
                for i in 0..n {
                    d.emit(Box::new(BasicEvent::new(1, i as i32)));
                }
                d.run();
                let _ = d.take_productions();
            });
        });
    }

    group.finish();
}

/// Synchronous dispatch through pipelines with varying stage counts.
fn bench_sync_dispatch_stage_count(c: &mut Criterion) {
    let mut group = c.benchmark_group("sync_dispatch_stage_count");

    for stages in [1_usize, 4, 8, 16] {
        group.bench_with_input(BenchmarkId::from_parameter(stages), &stages, |b, &s| {
            let mut d = Dispatcher::new();
            d.register(1, transform_pipeline(s));

            b.iter(|| {
                d.emit(Box::new(BasicEvent::new(1, 0_i32)));
                d.run();
                let _ = d.take_productions();
            });
        });
    }

    group.finish();
}

/// Composed pipelines: one event dispatched through N chained sub-pipelines.
fn bench_sync_fanout(c: &mut Criterion) {
    let mut group = c.benchmark_group("sync_fanout");

    for subscribers in [1_usize, 2, 4, 8] {
        group.bench_with_input(
            BenchmarkId::from_parameter(subscribers),
            &subscribers,
            |b, &n| {
                let mut d = Dispatcher::new();
                // Compose n pass-through sub-pipelines as nested stages.
                let mut root = pass_through_pipeline(1);
                for _ in 1..n {
                    root.add_stage(Box::new(pass_through_pipeline(1)));
                }
                d.register(1, root);

                b.iter(|| {
                    d.emit(Box::new(BasicEvent::new(1, 0_i32)));
                    d.run();
                    let _ = d.take_productions();
                });
            },
        );
    }

    group.finish();
}

/// emit_batch: queue many events in one call vs. individual emits.
fn bench_emit_batch(c: &mut Criterion) {
    let mut group = c.benchmark_group("emit_batch");

    for n in [10_usize, 100, 1_000] {
        group.bench_with_input(BenchmarkId::new("batch", n), &n, |b, &count| {
            let mut d = Dispatcher::new();
            d.register(1, pass_through_pipeline(1));

            b.iter(|| {
                let events: Vec<Box<dyn egui_event::Event>> = (0..count)
                    .map(|i| -> Box<dyn egui_event::Event> {
                        Box::new(BasicEvent::new(1, i as i32))
                    })
                    .collect();
                d.emit_batch(events);
                d.run();
                let _ = d.take_productions();
            });
        });

        group.bench_with_input(BenchmarkId::new("individual", n), &n, |b, &count| {
            let mut d = Dispatcher::new();
            d.register(1, pass_through_pipeline(1));

            b.iter(|| {
                for i in 0..count {
                    d.emit(Box::new(BasicEvent::new(1, i as i32)));
                }
                d.run();
                let _ = d.take_productions();
            });
        });
    }

    group.finish();
}

/// Pipeline::run() standalone — no dispatcher overhead.
fn bench_pipeline_run(c: &mut Criterion) {
    let mut group = c.benchmark_group("pipeline_run");

    for stages in [0_usize, 1, 4, 8] {
        group.bench_with_input(BenchmarkId::from_parameter(stages), &stages, |b, &s| {
            let p = pass_through_pipeline(s);
            b.iter(|| {
                let ev = Box::new(BasicEvent::new(1, 0_i32));
                let _ = p.run(ev);
            });
        });
    }

    group.finish();
}

criterion_group!(
    benches,
    bench_sync_dispatch_passthrough,
    bench_sync_dispatch_stage_count,
    bench_sync_fanout,
    bench_emit_batch,
    bench_pipeline_run,
);
criterion_main!(benches);
