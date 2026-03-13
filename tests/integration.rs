// SPDX-License-Identifier: MIT OR Apache-2.0

use egui_event::{Dispatcher, Event, EventReader, EventRegistry, Events, Signal, Signals};

// Test event types
struct Ping;
impl Event for Ping {}

#[derive(Debug, Clone, PartialEq)]
struct Message {
    text: String,
}
impl Event for Message {}

struct Count(i32);
impl Event for Count {}

// ── Events<E> ───────────────────────────────────────────────────────────────

#[test]
fn events_new_is_empty() {
    let events = Events::<Ping>::new();
    assert!(events.is_empty());
    assert_eq!(events.len(), 0);
    assert_eq!(events.event_count(), 0);
}

#[test]
fn events_send_increments_count() {
    let mut events = Events::<Ping>::new();
    events.send(Ping);
    assert_eq!(events.len(), 1);
    assert_eq!(events.event_count(), 1);

    events.send(Ping);
    assert_eq!(events.len(), 2);
    assert_eq!(events.event_count(), 2);
}

#[test]
fn events_update_swaps_buffers() {
    let mut events = Events::<Message>::new();
    events.send(Message {
        text: "a".to_string(),
    });
    events.send(Message {
        text: "b".to_string(),
    });
    assert_eq!(events.len(), 2);

    // First update: events move to "old" buffer
    events.update();
    assert_eq!(events.len(), 2); // still visible

    // Second update: old events cleared
    events.update();
    assert_eq!(events.len(), 0);
}

#[test]
fn events_persist_two_cycles() {
    let mut events = Events::<Count>::new();
    events.send(Count(1));
    events.send(Count(2));

    // Cycle 1 end
    events.update();
    // Events sent before update() are still in old buffer
    assert_eq!(events.len(), 2);

    // New events in cycle 2
    events.send(Count(3));
    assert_eq!(events.len(), 3);

    // Cycle 2 end
    events.update();
    // Cycle 1 events cleared, cycle 2 events (Count(3)) still visible
    assert_eq!(events.len(), 1);

    // Cycle 3 end
    events.update();
    assert_eq!(events.len(), 0);
}

#[test]
fn events_clear_removes_all() {
    let mut events = Events::<Ping>::new();
    events.send(Ping);
    events.update();
    events.send(Ping);
    events.clear();
    assert!(events.is_empty());
}

// ── EventReader<E> ──────────────────────────────────────────────────────────

#[test]
fn reader_reads_all_events() {
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(10));
    events.send(Count(20));

    let values: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(values, vec![10, 20]);
}

#[test]
fn reader_tracks_position() {
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(1));
    let _ = reader.read(&events).count(); // consume

    events.send(Count(2));
    let values: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(values, vec![2]); // only the new event
}

#[test]
fn reader_survives_update_cycle() {
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(1));
    events.update();

    events.send(Count(2));
    // Reader hasn't read yet, so should see both
    let values: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(values, vec![1, 2]);
}

#[test]
fn reader_empty_after_consuming() {
    let mut events = Events::<Ping>::new();
    let mut reader = EventReader::<Ping>::new();

    events.send(Ping);
    let _ = reader.read(&events).count();

    assert!(reader.is_empty(&events));
}

#[test]
fn multiple_readers_independent() {
    let mut events = Events::<Count>::new();
    let mut r1 = EventReader::<Count>::new();
    let mut r2 = EventReader::<Count>::new();

    events.send(Count(1));
    events.send(Count(2));

    // r1 reads first
    let v1: Vec<i32> = r1.read(&events).map(|c| c.0).collect();
    assert_eq!(v1, vec![1, 2]);

    // r2 reads independently
    let v2: Vec<i32> = r2.read(&events).map(|c| c.0).collect();
    assert_eq!(v2, vec![1, 2]);

    // New event
    events.send(Count(3));

    // r1 sees only the new one
    let v1: Vec<i32> = r1.read(&events).map(|c| c.0).collect();
    assert_eq!(v1, vec![3]);

    // r2 also sees only the new one
    let v2: Vec<i32> = r2.read(&events).map(|c| c.0).collect();
    assert_eq!(v2, vec![3]);
}

#[test]
fn cursor_exact_size_iterator() {
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(1));
    events.send(Count(2));
    events.send(Count(3));

    let cursor = reader.read(&events);
    assert_eq!(cursor.len(), 3);
    assert!(!cursor.is_empty());
}

#[test]
fn cursor_len_decreases_on_iteration() {
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(1));
    events.send(Count(2));

    let mut cursor = reader.read(&events);
    assert_eq!(cursor.len(), 2);
    let _ = cursor.next();
    assert_eq!(cursor.len(), 1);
    let _ = cursor.next();
    assert_eq!(cursor.len(), 0);
    assert!(cursor.is_empty());
}

// ── EventRegistry ───────────────────────────────────────────────────────────

#[test]
fn registry_auto_registers_on_send() {
    let mut registry = EventRegistry::new();
    assert!(!registry.contains::<Ping>());

    registry.send(Ping);
    assert!(registry.contains::<Ping>());
}

#[test]
fn registry_send_and_read() {
    let mut registry = EventRegistry::new();
    let mut reader = EventReader::<Message>::new();

    registry.send(Message {
        text: "hello".to_string(),
    });

    let msgs: Vec<&str> = reader
        .read(registry.events::<Message>())
        .map(|m| m.text.as_str())
        .collect();
    assert_eq!(msgs, vec!["hello"]);
}

#[test]
fn registry_update_cycles_all_storages() {
    let mut registry = EventRegistry::new();

    registry.send(Ping);
    registry.send(Count(42));

    registry.update();
    // Events still visible after 1 update
    assert_eq!(registry.events::<Ping>().len(), 1);
    assert_eq!(registry.events::<Count>().len(), 1);

    registry.update();
    // Cleared after 2 updates
    assert_eq!(registry.events::<Ping>().len(), 0);
    assert_eq!(registry.events::<Count>().len(), 0);
}

#[test]
fn registry_try_events_returns_none_if_unregistered() {
    let registry = EventRegistry::new();
    assert!(registry.try_events::<Ping>().is_none());
}

#[test]
fn registry_clear_specific_type() {
    let mut registry = EventRegistry::new();

    registry.send(Ping);
    registry.send(Count(1));

    registry.clear::<Ping>();
    assert_eq!(registry.events::<Ping>().len(), 0);
    assert_eq!(registry.events::<Count>().len(), 1);
}

#[test]
fn registry_clear_all() {
    let mut registry = EventRegistry::new();

    registry.send(Ping);
    registry.send(Count(1));

    registry.clear_all();
    assert_eq!(registry.events::<Ping>().len(), 0);
    assert_eq!(registry.events::<Count>().len(), 0);
}

#[test]
fn registry_register_is_idempotent() {
    let mut registry = EventRegistry::new();
    registry.register_event::<Ping>();
    registry.send(Ping);
    registry.register_event::<Ping>(); // should not clear existing events
    assert_eq!(registry.events::<Ping>().len(), 1);
}

#[test]
#[should_panic(expected = "not registered")]
fn registry_events_panics_if_unregistered() {
    let registry = EventRegistry::new();
    let _ = registry.events::<Ping>();
}

#[test]
fn registry_events_mut() {
    let mut registry = EventRegistry::new();
    registry.register_event::<Count>();
    registry.events_mut::<Count>().send(Count(99));
    assert_eq!(registry.events::<Count>().len(), 1);
}

// ── Default impls ───────────────────────────────────────────────────────────

#[test]
fn events_default() {
    let events = Events::<Ping>::default();
    assert!(events.is_empty());
}

#[test]
fn reader_default() {
    let reader = EventReader::<Ping>::default();
    let events = Events::<Ping>::new();
    assert!(reader.is_empty(&events));
}

#[test]
fn registry_default() {
    let registry = EventRegistry::default();
    assert!(!registry.contains::<Ping>());
}

// ── Cross-frame scenarios ───────────────────────────────────────────────────

#[test]
fn reader_sees_events_across_update_boundary() {
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    // Frame 1
    events.send(Count(1));
    events.update();

    // Frame 2
    events.send(Count(2));

    // Reader should see both: Count(1) in old buffer, Count(2) in current
    let values: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(values, vec![1, 2]);
}

#[test]
fn late_reader_misses_expired_events() {
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    // Frame 1
    events.send(Count(1));
    events.update();

    // Frame 2
    events.update();

    // Frame 3: Count(1) has expired (2 updates since it was sent)
    events.send(Count(3));
    let values: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(values, vec![3]); // Count(1) is gone
}

#[test]
fn event_count_monotonically_increases() {
    let mut events = Events::<Ping>::new();
    events.send(Ping);
    events.send(Ping);
    assert_eq!(events.event_count(), 2);

    events.update();
    assert_eq!(events.event_count(), 2); // doesn't reset

    events.send(Ping);
    assert_eq!(events.event_count(), 3);

    events.update();
    events.update();
    assert_eq!(events.event_count(), 3); // still 3 even after clearing
}

// ── Dispatcher<S> ──────────────────────────────────────────────────────────

#[derive(Default)]
struct App {
    pings: usize,
    counts: Vec<i32>,
    messages: Vec<String>,
}

impl App {
    fn on_ping(&mut self, _event: &Ping) { self.pings += 1; }

    fn on_count(&mut self, event: &Count) { self.counts.push(event.0); }
}

#[test]
fn dispatcher_fn_handler() {
    fn handle_ping(app: &mut App, _event: &Ping) { app.pings += 1; }

    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    let _ = dispatcher.on(&registry, handle_ping);
    registry.send(Ping);
    dispatcher.dispatch(&mut app, &registry);

    assert_eq!(app.pings, 1);
}

#[test]
fn dispatcher_method_handler() {
    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    let _ = dispatcher.on(&registry, App::on_ping);
    registry.send(Ping);
    dispatcher.dispatch(&mut app, &registry);

    assert_eq!(app.pings, 1);
}

#[test]
fn dispatcher_closure_handler() {
    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    let _ = dispatcher.on(&registry, |app: &mut App, event: &Count| {
        app.counts.push(event.0);
    });

    registry.send(Count(42));
    registry.send(Count(99));
    dispatcher.dispatch(&mut app, &registry);

    assert_eq!(app.counts, vec![42, 99]);
}

#[test]
fn dispatcher_multiple_handlers_same_event() {
    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    // Two handlers for the same event type
    let _ = dispatcher.on(&registry, App::on_count);
    let _ = dispatcher.on(&registry, |app: &mut App, event: &Count| {
        app.pings += event.0 as usize; // reuse pings field for testing
    });

    registry.send(Count(5));
    dispatcher.dispatch(&mut app, &registry);

    assert_eq!(app.counts, vec![5]);
    assert_eq!(app.pings, 5);
}

#[test]
fn dispatcher_multiple_event_types() {
    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    let _ = dispatcher.on(&registry, App::on_ping);
    let _ = dispatcher.on(&registry, App::on_count);
    let _ = dispatcher.on(&registry, |app: &mut App, event: &Message| {
        app.messages.push(event.text.clone());
    });

    registry.send(Ping);
    registry.send(Count(7));
    registry.send(Message {
        text: "hello".to_string(),
    });

    dispatcher.dispatch(&mut app, &registry);

    assert_eq!(app.pings, 1);
    assert_eq!(app.counts, vec![7]);
    assert_eq!(app.messages, vec!["hello"]);
}

#[test]
fn dispatcher_tracks_cursor_position() {
    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    let _ = dispatcher.on(&registry, App::on_count);

    // First dispatch
    registry.send(Count(1));
    dispatcher.dispatch(&mut app, &registry);
    assert_eq!(app.counts, vec![1]);

    // Second dispatch — handler should not re-process Count(1)
    registry.send(Count(2));
    dispatcher.dispatch(&mut app, &registry);
    assert_eq!(app.counts, vec![1, 2]);
}

#[test]
fn dispatcher_no_events_no_call() {
    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    let _ = dispatcher.on(&registry, App::on_ping);
    registry.register_event::<Ping>();

    // Dispatch with no events sent
    dispatcher.dispatch(&mut app, &registry);
    assert_eq!(app.pings, 0);
}

#[test]
fn dispatcher_unregistered_event_type_is_noop() {
    let registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    // Handler registered, but event type never sent/registered in registry
    let _ = dispatcher.on(&registry, App::on_ping);
    dispatcher.dispatch(&mut app, &registry);
    assert_eq!(app.pings, 0);
}

#[test]
fn dispatcher_has_handler_and_count() {
    let registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();

    assert!(!dispatcher.has_handler::<Ping>());
    assert_eq!(dispatcher.handler_count::<Ping>(), 0);

    let _ = dispatcher.on(&registry, App::on_ping);
    assert!(dispatcher.has_handler::<Ping>());
    assert_eq!(dispatcher.handler_count::<Ping>(), 1);

    let _ = dispatcher.on(&registry, |_app: &mut App, _e: &Ping| {});
    assert_eq!(dispatcher.handler_count::<Ping>(), 2);
    assert!(!dispatcher.has_handler::<Count>());
}

#[test]
fn dispatcher_clear_removes_all_handlers() {
    let registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let _ = dispatcher.on(&registry, App::on_ping);
    let _ = dispatcher.on(&registry, App::on_count);

    dispatcher.clear();
    assert!(!dispatcher.has_handler::<Ping>());
    assert!(!dispatcher.has_handler::<Count>());
}

#[test]
fn dispatcher_default() {
    let dispatcher = Dispatcher::<App>::default();
    assert!(!dispatcher.has_handler::<Ping>());
}

#[test]
fn dispatcher_survives_update_cycle() {
    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    let _ = dispatcher.on(&registry, App::on_count);

    // Frame 1: send and dispatch
    registry.send(Count(1));
    dispatcher.dispatch(&mut app, &registry);
    assert_eq!(app.counts, vec![1]);

    // Frame boundary
    registry.update();

    // Frame 2: new event
    registry.send(Count(2));
    dispatcher.dispatch(&mut app, &registry);
    assert_eq!(app.counts, vec![1, 2]);

    // Frame boundary
    registry.update();

    // Frame 3: no new events
    dispatcher.dispatch(&mut app, &registry);
    assert_eq!(app.counts, vec![1, 2]); // unchanged
}

// ── Signal<E> ───────────────────────────────────────────────────────────────

#[test]
fn signal_emit_calls_observer() {
    use std::sync::{Arc, Mutex};
    let mut sig = Signal::<Count>::new();
    let received: Arc<Mutex<Vec<i32>>> = Arc::new(Mutex::new(Vec::new()));
    let recv = received.clone();
    let _ = sig.observe(move |e: &Count| recv.lock().unwrap().push(e.0));
    sig.emit(&Count(1));
    sig.emit(&Count(2));
    assert_eq!(*received.lock().unwrap(), vec![1, 2]);
}

#[test]
fn signal_remove_observer() {
    use std::sync::{Arc, Mutex};
    let mut sig = Signal::<Count>::new();
    let count: Arc<Mutex<usize>> = Arc::new(Mutex::new(0));
    let c = count.clone();
    let id = sig.observe(move |_: &Count| *c.lock().unwrap() += 1);
    sig.emit(&Count(0));
    assert_eq!(*count.lock().unwrap(), 1);
    assert!(sig.remove(id));
    sig.emit(&Count(0));
    assert_eq!(*count.lock().unwrap(), 1); // not called again
}

#[test]
fn reader_partial_consume_re_reads_unconsumed() {
    // Verifies the lazy cursor: events not yielded by `next()` remain unread.
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(10));
    events.send(Count(20));
    events.send(Count(30));

    // Only consume the first event from the cursor.
    {
        let mut cursor = reader.read(&events);
        let first = cursor.next();
        assert_eq!(first.map(|c| c.0), Some(10));
        // Drop cursor here — Count(20) and Count(30) were not yielded.
    }

    // Re-reading should only yield the unconsumed events.
    let remaining: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(remaining, vec![20, 30]);
}

// ── Dispatcher<S> new tests ────────────────────────────────────────────────

#[test]
fn dispatcher_late_registration_skips_prior_frame_events() {
    // A handler registered AFTER events were already sent in a previous frame
    // should NOT see those stale events.
    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    // Frame 1: send events BEFORE registering the handler.
    registry.send(Count(100));
    registry.send(Count(200));

    // End of frame 1 — events move to the old buffer.
    registry.update();

    // Frame 2: register handler AFTER the frame boundary.
    // These prior-frame events must NOT be delivered to the late handler.
    let _ = dispatcher.on(&registry, App::on_count);

    // Send a fresh event in the current frame.
    registry.send(Count(3));

    dispatcher.dispatch(&mut app, &registry);

    // Only the current-frame event (Count(3)) should have been delivered.
    assert_eq!(app.counts, vec![3]);
}

#[test]
fn dispatcher_remove_handler() {
    // HandlerId + remove_handler() correctness.
    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    let id = dispatcher.on(&registry, App::on_ping);
    assert!(dispatcher.has_handler::<Ping>());
    assert_eq!(dispatcher.handler_count::<Ping>(), 1);

    registry.send(Ping);
    dispatcher.dispatch(&mut app, &registry);
    assert_eq!(app.pings, 1);

    // Remove the handler.
    let removed = dispatcher.remove_handler(id);
    assert!(removed);
    assert!(!dispatcher.has_handler::<Ping>());

    // Removing again should return false.
    assert!(!dispatcher.remove_handler(id));

    // No further pings should be dispatched.
    registry.update();
    registry.send(Ping);
    dispatcher.dispatch(&mut app, &registry);
    assert_eq!(app.pings, 1); // unchanged
}

// ── Signals<S> ───────────────────────────────────────────────────────────────

#[derive(Default)]
struct AppState {
    value: i32,
    logged_in: bool,
}

struct Increment(i32);
impl Event for Increment {}

struct Reset;
impl Event for Reset {}

#[test]
fn signal_registry_new_is_empty() {
    let reg = Signals::<AppState>::new();
    assert!(!reg.has_observers::<Increment>());
    assert_eq!(reg.observer_count::<Increment>(), 0);
}

#[test]
fn signal_registry_observe_and_emit() {
    let mut reg = Signals::<AppState>::new();
    let mut state = AppState::default();
    let _ = reg.observe(|s: &mut AppState, e: &Increment| {
        s.value += e.0;
    });
    reg.emit(&mut state, &Increment(5));
    assert_eq!(state.value, 5);
    reg.emit(&mut state, &Increment(3));
    assert_eq!(state.value, 8);
}

#[test]
fn signal_registry_emit_multiple_observers_in_order() {
    let mut reg = Signals::<Vec<i32>>::new();
    let mut log: Vec<i32> = Vec::new();
    let _ = reg.observe(|v: &mut Vec<i32>, _e: &Ping| v.push(1));
    let _ = reg.observe(|v: &mut Vec<i32>, _e: &Ping| v.push(2));
    let _ = reg.observe(|v: &mut Vec<i32>, _e: &Ping| v.push(3));
    reg.emit(&mut log, &Ping);
    assert_eq!(log, vec![1, 2, 3]);
}

#[test]
fn signal_registry_emit_unregistered_type_is_noop() {
    let mut reg = Signals::<AppState>::new();
    let mut state = AppState::default();
    // emit with no observers — must not panic
    reg.emit(&mut state, &Increment(99));
    assert_eq!(state.value, 0);
}

#[test]
fn signal_registry_multiple_event_types_independent() {
    let mut reg = Signals::<AppState>::new();
    let mut state = AppState::default();
    let _ = reg.observe(|s: &mut AppState, e: &Increment| s.value += e.0);
    let _ = reg.observe(|s: &mut AppState, _e: &Reset| {
        s.value = 0;
        s.logged_in = false;
    });
    reg.emit(&mut state, &Increment(10));
    assert_eq!(state.value, 10);
    reg.emit(&mut state, &Reset);
    assert_eq!(state.value, 0);
    // Increment observer untouched
    reg.emit(&mut state, &Increment(7));
    assert_eq!(state.value, 7);
}

#[test]
fn signal_registry_remove_observer() {
    let mut reg = Signals::<AppState>::new();
    let mut state = AppState::default();
    let id_a = reg.observe(|s: &mut AppState, e: &Increment| s.value += e.0);
    let _id_b = reg.observe(|s: &mut AppState, e: &Increment| s.value += e.0 * 2);
    reg.emit(&mut state, &Increment(1));
    assert_eq!(state.value, 3); // 1 + 2
    // remove first observer
    assert!(reg.remove(id_a));
    reg.emit(&mut state, &Increment(1));
    assert_eq!(state.value, 5); // 3 + 2 (only _id_b fires)
}

#[test]
fn signal_registry_remove_returns_false_unknown_id() {
    let mut reg = Signals::<AppState>::new();
    // Manufacture an ObserverId that was never issued by this registry.
    // We register one observer to get a real id, then remove it, then try again.
    let id = reg.observe(|_s: &mut AppState, _e: &Increment| {});
    assert!(reg.remove(id));
    assert!(!reg.remove(id)); // already gone
}

#[test]
fn signal_registry_observer_count_and_has_observers() {
    let mut reg = Signals::<AppState>::new();
    assert_eq!(reg.observer_count::<Increment>(), 0);
    assert!(!reg.has_observers::<Increment>());
    let _ = reg.observe(|_s: &mut AppState, _e: &Increment| {});
    assert_eq!(reg.observer_count::<Increment>(), 1);
    assert!(reg.has_observers::<Increment>());
    let _ = reg.observe(|_s: &mut AppState, _e: &Increment| {});
    assert_eq!(reg.observer_count::<Increment>(), 2);
}

#[test]
fn signal_registry_clear_type() {
    let mut reg = Signals::<AppState>::new();
    let mut state = AppState::default();
    let _ = reg.observe(|s: &mut AppState, e: &Increment| s.value += e.0);
    let _ = reg.observe(|s: &mut AppState, _e: &Reset| s.value = -1);
    reg.clear::<Increment>();
    assert_eq!(reg.observer_count::<Increment>(), 0);
    // Reset observer must still work
    reg.emit(&mut state, &Reset);
    assert_eq!(state.value, -1);
    // Increment emit is a no-op now
    reg.emit(&mut state, &Increment(100));
    assert_eq!(state.value, -1);
}

#[test]
fn signal_registry_clear_all() {
    let mut reg = Signals::<AppState>::new();
    let mut state = AppState::default();
    let _ = reg.observe(|s: &mut AppState, e: &Increment| s.value += e.0);
    let _ = reg.observe(|s: &mut AppState, _e: &Reset| s.value = -1);
    reg.clear_all();
    reg.emit(&mut state, &Increment(5));
    reg.emit(&mut state, &Reset);
    assert_eq!(state.value, 0); // nothing fired
}

#[test]
fn signal_registry_default() {
    let reg = Signals::<AppState>::default();
    assert_eq!(reg.observer_count::<Increment>(), 0);
}

#[test]
fn signal_registry_observer_id_globally_unique() {
    let mut reg = Signals::<AppState>::new();
    let id1 = reg.observe(|_s: &mut AppState, _e: &Increment| {});
    let id2 = reg.observe(|_s: &mut AppState, _e: &Reset| {});
    let id3 = reg.observe(|_s: &mut AppState, _e: &Increment| {});
    assert_ne!(id1, id2);
    assert_ne!(id2, id3);
    assert_ne!(id1, id3);
}

// ── New regression/coverage tests ───────────────────────────────────────────

#[test]
fn dispatcher_cross_type_call_order_is_registration_order() {
    // Handlers for different event types fire in the globally-interleaved
    // registration sequence — A1, B1, A2 registration order produces
    // A1 → B1 → A2 call order, not bucket-first A1 → A2 → B1.
    struct A;
    impl Event for A {}
    struct B;
    impl Event for B {}

    #[derive(Default)]
    struct State {
        log: Vec<&'static str>,
    }

    let mut dispatcher = Dispatcher::<State>::new();
    let mut registry = EventRegistry::new();
    let mut state = State::default();

    // Register A first, then B, then a second A handler.
    // With a flat Vec, dispatch order equals registration order.
    let _ = dispatcher.on(&registry, |s: &mut State, _: &A| s.log.push("A1"));
    let _ = dispatcher.on(&registry, |s: &mut State, _: &B| s.log.push("B1"));
    let _ = dispatcher.on(&registry, |s: &mut State, _: &A| s.log.push("A2"));

    registry.send(A);
    registry.send(B);
    dispatcher.dispatch(&mut state, &registry);

    // Expected: true registration order A1 → B1 → A2.
    assert_eq!(state.log, vec!["A1", "B1", "A2"]);
}

#[test]
fn events_clear_reader_cursor_preserved() {
    // After clear(), a reader whose cursor is already past the cleared events
    // should see no new events.
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(1));
    events.send(Count(2));

    // Advance the reader past both events.
    let read: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(read, vec![1, 2]);

    // Clear removes all events.
    events.clear();

    // Reader should see nothing after clear.
    let after_clear: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert!(
        after_clear.is_empty(),
        "reader should see nothing after clear()"
    );
}

#[test]
fn cursor_no_yield_does_not_advance_reader_position() {
    // Dropping an EventCursor without iterating it must NOT advance the
    // owning EventReader's cursor. The events must still be visible on the
    // next read() call.
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(10));
    events.send(Count(20));

    // Create a cursor but don't iterate it — drop immediately.
    {
        let _cursor = reader.read(&events);
        // drop here without calling next()
    }

    // Reader position must not have moved.
    let values: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(
        values,
        vec![10, 20],
        "events must still be visible after zero-yield cursor drop"
    );
}
#[test]
fn events_clear_unconsumed_reader_sees_nothing() {
    // A reader that has NOT yet consumed any events when clear() is called
    // must see nothing after the clear, even though its cursor is behind the
    // cleared buffers.
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(1));
    events.send(Count(2));

    // Do NOT read — cursor stays at 0.

    // Clear wipes both buffers.
    events.clear();

    // Reader must see nothing (cleared events are gone).
    let after_clear: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert!(
        after_clear.is_empty(),
        "reader behind cleared events should see nothing after clear()"
    );

    // New events sent after clear should be visible normally.
    events.send(Count(99));
    let post_clear: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(
        post_clear,
        vec![99],
        "reader should see events sent after clear()"
    );
}

// ── New coverage tests (audit fixes) ───────────────────────────────────────

#[test]
fn dispatcher_without_update_skips_prior_events() {
    // Fixed behavior: on() initializes the cursor to event_count() at the time
    // of registration. Even without update(), pre-existing events are skipped.
    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    // Send events BEFORE registering the handler; update() is never called.
    registry.send(Count(1));
    registry.send(Count(2));

    // Register handler after events are already buffered.
    let _ = dispatcher.on(&registry, App::on_count);

    // One more event after registration.
    registry.send(Count(3));

    dispatcher.dispatch(&mut app, &registry);

    // Because update() was never called before on(), event_count() == 2 at the
    // time of registration. The handler cursor starts at 2, so it skips Count(1)
    // and Count(2) — only the event sent *after* registration is delivered.
    assert_eq!(app.counts, vec![3]);
}

#[test]
fn event_cursor_is_fused() {
    // FusedIterator contract: after the cursor is exhausted, every subsequent
    // call to next() must return None — it must never "restart" or panic.
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(42));

    let mut cursor = reader.read(&events);
    // Consume the only event.
    assert_eq!(cursor.next().map(|c| c.0), Some(42));
    // Now exhausted — must return None indefinitely.
    assert!(cursor.next().is_none());
    assert!(cursor.next().is_none());
    assert!(cursor.next().is_none());
}

#[test]
fn dispatcher_debug_format() {
    let registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let _ = dispatcher.on(&registry, App::on_ping);
    let _ = dispatcher.on(&registry, App::on_count);
    let _ = dispatcher.on(&registry, App::on_count);
    let dbg = format!("{:?}", dispatcher);
    assert!(dbg.contains("Dispatcher"), "missing type name: {dbg}");
    assert!(
        dbg.contains("event_type_count: 2"),
        "wrong event_type_count: {dbg}"
    );
    assert!(
        dbg.contains("total_handlers: 3"),
        "wrong total_handlers: {dbg}"
    );
}

#[test]
fn signals_debug_format() {
    let mut reg = Signals::<AppState>::new();
    let _ = reg.observe(|_s: &mut AppState, _e: &Increment| {});
    let _ = reg.observe(|_s: &mut AppState, _e: &Reset| {});
    let dbg = format!("{:?}", reg);
    assert!(dbg.contains("Signals"), "missing type name: {dbg}");
    assert!(
        dbg.contains("event_type_count: 2"),
        "wrong event_type_count: {dbg}"
    );
    assert!(
        dbg.contains("total_observers: 2"),
        "wrong total_observers: {dbg}"
    );
}

#[test]
fn signal_debug_format() {
    let mut sig = Signal::<Count>::new();
    let _ = sig.observe(|_: &Count| {});
    let _ = sig.observe(|_: &Count| {});
    let dbg = format!("{:?}", sig);
    assert!(dbg.contains("Signal"), "missing type name: {dbg}");
    assert!(
        dbg.contains("observer_count: 2"),
        "wrong observer_count: {dbg}"
    );
}

#[test]
fn signals_clear_removes_slot_from_debug_count() {
    // After clear::<E>(), the slot is removed entirely from the HashMap, so
    // Debug output should reflect the correct event_type_count.
    let mut reg = Signals::<AppState>::new();
    let _ = reg.observe(|_s: &mut AppState, _e: &Increment| {});
    let _ = reg.observe(|_s: &mut AppState, _e: &Reset| {});

    reg.clear::<Increment>();

    assert_eq!(reg.observer_count::<Increment>(), 0);
    assert!(!reg.has_observers::<Increment>());

    let dbg = format!("{:?}", reg);
    // Only Reset's slot remains.
    assert!(
        dbg.contains("event_type_count: 1"),
        "should be 1 after clear: {dbg}"
    );
    assert!(
        dbg.contains("total_observers: 1"),
        "should be 1 after clear: {dbg}"
    );
}

#[test]
fn signals_clear_all_resets_debug_counts() {
    let mut reg = Signals::<AppState>::new();
    let _ = reg.observe(|_s: &mut AppState, _e: &Increment| {});
    let _ = reg.observe(|_s: &mut AppState, _e: &Reset| {});

    reg.clear_all();

    let dbg = format!("{:?}", reg);
    assert!(
        dbg.contains("event_type_count: 0"),
        "should be 0 after clear_all: {dbg}"
    );
    assert!(
        dbg.contains("total_observers: 0"),
        "should be 0 after clear_all: {dbg}"
    );
}

// ── Missing coverage (audit fixes) ─────────────────────────────────────────

// Test #1: with_capacity constructors
#[test]
fn signal_with_capacity_works() {
    let mut sig: Signal<Count> = Signal::with_capacity(8);
    assert!(sig.is_empty());
    let _ = sig.observe(|_: &Count| {});
    assert_eq!(sig.observer_count(), 1);
}

#[test]
fn dispatcher_with_capacity_works() {
    let registry = EventRegistry::new();
    let mut d: Dispatcher<App> = Dispatcher::with_capacity(4);
    assert!(!d.has_handler::<Ping>());
    let _ = d.on(&registry, App::on_ping);
    assert!(d.has_handler::<Ping>());
}

#[test]
fn signals_with_capacity_works() {
    let mut reg: Signals<AppState> = Signals::with_capacity(4);
    assert!(!reg.has_observers::<Increment>());
    let _ = reg.observe(|_s: &mut AppState, _e: &Increment| {});
    assert_eq!(reg.observer_count::<Increment>(), 1);
}

// Test #2: dispatch() idempotency — already-consumed events are not re-delivered
#[test]
fn dispatcher_dispatch_idempotent_after_consume() {
    let mut registry = EventRegistry::new();
    let mut dispatcher = Dispatcher::<App>::new();
    let mut app = App::default();

    let _ = dispatcher.on(&registry, App::on_ping);
    registry.send(Ping);
    dispatcher.dispatch(&mut app, &registry);
    assert_eq!(app.pings, 1);

    // Calling dispatch again without new events must not re-fire.
    dispatcher.dispatch(&mut app, &registry);
    assert_eq!(
        app.pings, 1,
        "dispatch() must not re-deliver consumed events"
    );
}

// Test #3: Signals::clear_all() then re-observe and emit
#[test]
fn signals_clear_all_then_readd_and_emit() {
    let mut reg = Signals::<AppState>::new();
    let mut state = AppState::default();

    let _ = reg.observe(|s: &mut AppState, e: &Increment| s.value += e.0);
    reg.emit(&mut state, &Increment(1));
    assert_eq!(state.value, 1);

    // Clear all observers.
    reg.clear_all();
    reg.emit(&mut state, &Increment(99));
    assert_eq!(state.value, 1, "no observers after clear_all");

    // Re-register and verify normal operation resumes.
    let _ = reg.observe(|s: &mut AppState, e: &Increment| s.value += e.0);
    reg.emit(&mut state, &Increment(5));
    assert_eq!(state.value, 6);
}

// Test #4: Signal::emit() with zero observers is a no-op
#[test]
fn signal_emit_zero_observers_noop() {
    let mut sig = Signal::<Count>::new();
    // Must not panic and must not affect anything.
    sig.emit(&Count(42));
    assert!(sig.is_empty());
}

// Test #5: Events::iter_from() — non-tracking cursor
#[test]
fn events_iter_from_non_tracking() {
    let mut events = Events::<Count>::new();
    events.send(Count(10));
    events.send(Count(20));
    events.send(Count(30));

    // iter_from(0) should yield all three events.
    let all: Vec<i32> = events.iter_from(0).map(|e: &Count| e.0).collect();
    assert_eq!(all, vec![10, 20, 30]);

    // iter_from(2) should skip the first two (event_count indices 0 and 1).
    let tail: Vec<i32> = events.iter_from(2).map(|e: &Count| e.0).collect();
    assert_eq!(tail, vec![30]);

    // A second call with the same start reproduces the same slice (no side-effects).
    let again: Vec<i32> = events.iter_from(0).map(|e: &Count| e.0).collect();
    assert_eq!(again, vec![10, 20, 30], "iter_from must be non-mutating");
}

// Test #6: EventRegistry Debug format
#[test]
fn registry_debug_format() {
    let mut registry = EventRegistry::new();
    registry.send(Ping);
    registry.send(Count(1));
    let dbg = format!("{:?}", registry);
    assert!(dbg.contains("EventRegistry"), "missing type name: {dbg}");
    // Two distinct event types registered.
    assert!(
        dbg.contains("registered_types: 2"),
        "wrong registered_types: {dbg}"
    );
}

// ── Audit fix regression tests ──────────────────────────────────────────────

// T1: B1 regression — EventRegistry::update() must not stack-overflow.
// If AnyEvents::update() recurses into itself the test will crash with a
// stack-overflow rather than pass. The test exercises the dyn AnyEvents path
// that was previously broken.
#[test]
fn registry_update_does_not_recurse() {
    let mut registry = EventRegistry::new();
    registry.send(Ping);
    registry.send(Count(1));
    // Two calls to update() to exercise both buffer rotations.
    registry.update();
    registry.update();
    // Events sent before the first update are expired after two cycles.
    assert_eq!(registry.events::<Ping>().len(), 0);
    assert_eq!(registry.events::<Count>().len(), 0);
}

// T1b: clear_all() via dyn AnyEvents must also not recurse.
#[test]
fn registry_clear_all_does_not_recurse() {
    let mut registry = EventRegistry::new();
    registry.send(Ping);
    registry.send(Count(42));
    registry.clear_all();
    assert_eq!(registry.events::<Ping>().len(), 0);
    assert_eq!(registry.events::<Count>().len(), 0);
}

// T2: Reader that falls 3+ update cycles behind must not see expired events.
#[test]
fn reader_loses_events_after_two_update_cycles() {
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(1));
    // Cycle 1 → 2
    events.update();
    // Cycle 2 → 3: the buffer containing Count(1) is cleared here
    events.update();
    // Cycle 3 → 4
    events.update();

    // Reader cursor is still at 0 but Count(1) is long gone.
    let values: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert!(
        values.is_empty(),
        "expired events must be invisible: {values:?}"
    );
}

// T3: clear() → send() → update() full cycle is readable.
#[test]
fn clear_then_send_then_update_readable() {
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(1));
    events.send(Count(2));
    events.clear();

    // New events after clear.
    events.send(Count(99));

    // Rotate once.
    events.update();

    // Only Count(99) should be visible.
    let values: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(values, vec![99]);
}

// T5: Signals::clear::<E>() followed by remove() on a cleared ObserverId
// returns false without panicking.
#[test]
fn signals_clear_type_then_remove_returns_false() {
    let mut reg = Signals::<AppState>::new();
    let id = reg.observe(|_s: &mut AppState, _e: &Increment| {});
    reg.clear::<Increment>();
    // id is no longer in the reverse index — remove() must return false.
    assert!(!reg.remove(id));
}

// T6: EventCursor drop during panic does NOT advance the reader cursor.
// After catching the panic, the same events must still be readable.
#[test]
fn cursor_drop_on_panic_does_not_advance_cursor() {
    let mut events = Events::<Count>::new();
    let mut reader = EventReader::<Count>::new();

    events.send(Count(10));
    events.send(Count(20));

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut cursor = reader.read(&events);
        let _ = cursor.next(); // yields Count(10), records last_event_count = 0
        panic!("simulated handler panic");
    }));
    assert!(result.is_err(), "panic should have been caught");

    // Cursor was dropped during unwind; the cursor must NOT have advanced.
    // Both events must still be readable.
    let values: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(
        values,
        vec![10, 20],
        "cursor must not advance on panic unwind; got: {values:?}"
    );
}

// T7: A freshly created EventReader only sees events in the current double
// buffer — it must not "replay" events that were sent in a previous cycle and
// have already expired.
#[test]
fn late_reader_only_sees_current_buffer_events() {
    let mut events = Events::<Count>::new();

    // Cycle 1: send and rotate — Count(1) moves to the "old" buffer.
    events.send(Count(1));
    events.update();

    // Cycle 2: send another event in the current buffer.
    events.send(Count(2));

    // A reader created now starts its cursor at 0, so it *can* see both
    // buffered events (that is the expected design for a fresh reader).
    let mut reader = EventReader::<Count>::new();
    let values: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(
        values,
        vec![1, 2],
        "fresh reader should see both buffered events"
    );

    // Rotate twice to expire everything.
    events.update();
    events.update();

    // Now send a new event — the reader must only see this one.
    events.send(Count(3));
    let values: Vec<i32> = reader.read(&events).map(|c| c.0).collect();
    assert_eq!(
        values,
        vec![3],
        "reader must not replay expired events after two rotations"
    );
}

#[test]
fn registry_clear_preserves_type_registration() {
    let mut registry = EventRegistry::new();
    registry.send(Ping);
    registry.clear::<Ping>();
    assert!(
        registry.contains::<Ping>(),
        "clear() should not unregister the type"
    );
    assert_eq!(registry.events::<Ping>().len(), 0);
}

#[test]
fn registry_try_events_mut_direct() {
    let mut registry = EventRegistry::new();
    assert!(
        registry.try_events_mut::<Ping>().is_none(),
        "should be None before registration"
    );
    registry.register_event::<Ping>();
    assert!(
        registry.try_events_mut::<Ping>().is_some(),
        "should be Some after registration"
    );
    registry.try_events_mut::<Ping>().unwrap().send(Ping);
    assert_eq!(registry.events::<Ping>().len(), 1);
}
