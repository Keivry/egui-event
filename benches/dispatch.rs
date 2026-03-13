// SPDX-License-Identifier: MIT OR Apache-2.0

use {
    criterion::{Criterion, criterion_group, criterion_main},
    egui_event::{Dispatcher, Event, EventReader, EventRegistry, Events, Signal},
    std::hint::black_box,
};

struct BenchEvent {
    value: u64,
}
impl Event for BenchEvent {}

fn bench_events_send(c: &mut Criterion) {
    c.bench_function("events_send_1000", |b| {
        b.iter(|| {
            let mut events = Events::<BenchEvent>::new();
            for i in 0..1000 {
                events.send(BenchEvent {
                    value: black_box(i),
                });
            }
        });
    });
}

fn bench_events_read(c: &mut Criterion) {
    c.bench_function("events_read_1000", |b| {
        // Each iteration creates a fresh Events + EventReader so the reader
        // always has 1000 pending events to consume. This measures the cost
        // of a full read pass (allocation + fill + cursor scan).
        b.iter(|| {
            let mut events = Events::<BenchEvent>::new();
            for i in 0..1000 {
                events.send(BenchEvent { value: i });
            }
            let mut reader = EventReader::<BenchEvent>::new();
            let sum: u64 = reader.read(&events).map(|e| e.value).sum();
            black_box(sum);
        });
    });
}

fn bench_events_update_cycle(c: &mut Criterion) {
    c.bench_function("events_update_cycle", |b| {
        b.iter(|| {
            let mut events = Events::<BenchEvent>::new();
            for i in 0..100 {
                events.send(BenchEvent { value: i });
            }
            events.update();
            for i in 100..200 {
                events.send(BenchEvent { value: i });
            }
            let mut reader = EventReader::<BenchEvent>::new();
            let sum: u64 = reader.read(&events).map(|e| e.value).sum();
            black_box(sum);
        });
    });
}

fn bench_registry_send_read(c: &mut Criterion) {
    c.bench_function("registry_send_read_1000", |b| {
        b.iter(|| {
            let mut registry = EventRegistry::new();
            for i in 0..1000 {
                registry.send(BenchEvent {
                    value: black_box(i),
                });
            }
            let mut reader = EventReader::<BenchEvent>::new();
            let sum: u64 = reader
                .read(registry.events::<BenchEvent>())
                .map(|e| e.value)
                .sum();
            black_box(sum);
        });
    });
}

fn bench_dispatcher_dispatch_1000(c: &mut Criterion) {
    c.bench_function("dispatcher_dispatch_1000", |b| {
        let mut registry = EventRegistry::new();
        let mut dispatcher = Dispatcher::<u64>::new();
        let mut state: u64 = 0;

        let _ = dispatcher.on(&registry, |s: &mut u64, e: &BenchEvent| {
            *s = s.wrapping_add(e.value);
        });

        b.iter(|| {
            // Send 1000 events each iteration, then dispatch.
            for i in 0..1000_u64 {
                registry.send(BenchEvent { value: i });
            }
            dispatcher.dispatch(&mut state, &registry);
            black_box(state);
            registry.update();
            registry.update(); // two updates to clear double-buffer
        });
    });
}

fn bench_signal_emit_1000(c: &mut Criterion) {
    c.bench_function("signal_emit_1000", |b| {
        let mut sig = Signal::<BenchEvent>::new();
        let acc = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let acc_clone = acc.clone();
        let _ = sig.observe(move |e: &BenchEvent| {
            acc_clone.fetch_add(e.value, std::sync::atomic::Ordering::Relaxed);
        });

        b.iter(|| {
            for i in 0..1000_u64 {
                sig.emit(&BenchEvent {
                    value: black_box(i),
                });
            }
            black_box(acc.load(std::sync::atomic::Ordering::Relaxed));
        });
    });
}

criterion_group!(
    benches,
    bench_events_send,
    bench_events_read,
    bench_events_update_cycle,
    bench_registry_send_read,
    bench_dispatcher_dispatch_1000,
    bench_signal_emit_1000,
);
criterion_main!(benches);
