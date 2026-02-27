use {
    criterion::{criterion_group, criterion_main, Criterion},
    egui_event::{Event, EventReader, EventRegistry, Events},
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
        let mut events = Events::<BenchEvent>::new();
        for i in 0..1000 {
            events.send(BenchEvent { value: i });
        }
        b.iter(|| {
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

criterion_group!(
    benches,
    bench_events_send,
    bench_events_read,
    bench_events_update_cycle,
    bench_registry_send_read,
);
criterion_main!(benches);
