// SPDX-License-Identifier: MIT OR Apache-2.0

use {crate::Event, std::fmt};

/// A unique identifier for an observer registered with a [`Signal<E>`].
///
/// Use the returned `ObserverId` from [`Signal::observe`] to selectively
/// remove an observer with [`Signal::remove`].
#[must_use = "store the ObserverId to call remove() later; if removal is not needed, use `let _ = sig.observe(...)`"]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ObserverId(u64);

impl ObserverId {
    pub(crate) fn new(id: u64) -> Self { Self(id) }
}

/// Immediate-dispatch event signal, inspired by Bevy's Observer pattern.
///
/// Unlike [`Events<E>`](crate::Events) — which buffers events across frames and
/// requires polling via [`EventReader<E>`](crate::EventReader) — a `Signal<E>`
/// calls all registered observers **synchronously at the point of [`emit`](Signal::emit)**.
/// There is no buffering, no frame lifecycle, and no cursor management.
///
/// # Example
///
/// ```rust
/// use egui_event::{Event, Signal};
///
/// struct Clicked(String);
/// impl Event for Clicked {}
///
/// let mut sig: Signal<Clicked> = Signal::new();
///
/// let id = sig.observe(|e: &Clicked| println!("clicked: {}", e.0));
///
/// sig.emit(&Clicked("button".to_string())); // prints immediately
///
/// sig.remove(id); // deregister observer
/// sig.emit(&Clicked("button".to_string())); // nothing printed
/// ```
///
/// # Comparison with `Events<E>`
///
/// | | `Events<E>` + `EventReader<E>` | `Signal<E>` |
/// |---|---|---|
/// | Dispatch | Deferred (next poll) | Immediate (at `emit`) |
/// | Storage | Double-buffered | None |
/// | Reader pattern | Cursor (pull) | Observer (push) |
/// | Multiple consumers | Independent cursors | All observers called |
/// | Observer removal | N/A | Per-observer via `ObserverId` |
/// | Use case | Frame-based game/UI loops | Reactive callbacks |
// Type alias for a single observer entry, eliminating the need for
// `#[allow(clippy::type_complexity)]`.
type ObserverEntry<E> = (ObserverId, Box<dyn FnMut(&E) + Send + Sync>);

pub struct Signal<E: Event> {
    observers: Vec<ObserverEntry<E>>,
    next_id: u64,
}

impl<E: Event> Default for Signal<E> {
    fn default() -> Self { Self::new() }
}

impl<E: Event> fmt::Debug for Signal<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Signal")
            .field("observer_count", &self.observers.len())
            .finish_non_exhaustive()
    }
}

impl<E: Event> Signal<E> {
    /// Creates a new signal with no observers.
    pub fn new() -> Self {
        Self {
            observers: Vec::new(),
            next_id: 0,
        }
    }

    /// Creates a signal pre-allocated for `capacity` observers.
    ///
    /// Equivalent to [`new`](Self::new) but reserves space for `capacity` observers,
    /// reducing allocations when many [`observe`](Self::observe) calls are expected.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            observers: Vec::with_capacity(capacity),
            next_id: 0,
        }
    }

    /// Registers an observer closure, returning a unique [`ObserverId`].
    ///
    /// Observers are called in registration order when [`emit`](Self::emit) is
    /// invoked. The closure receives a shared reference to the emitted event.
    ///
    /// ```rust
    /// # use egui_event::{Event, Signal};
    /// # struct MyEvent;
    /// # impl Event for MyEvent {}
    /// let mut sig: Signal<MyEvent> = Signal::new();
    /// let id = sig.observe(|_e: &MyEvent| { /* handle */ });
    /// ```
    pub fn observe(&mut self, f: impl FnMut(&E) + Send + Sync + 'static) -> ObserverId {
        let id = ObserverId::new(self.next_id);
        self.next_id += 1;
        self.observers.push((id, Box::new(f)));
        id
    }

    /// Removes the observer with the given `id`.
    ///
    /// Returns `true` if the observer was found and removed, `false` otherwise.
    /// Uses [`Vec::remove`] to preserve registration order — O(n) in the number
    /// of registered observers. If removal order is unimportant and performance
    /// is critical, consider refactoring to `swap_remove` (O(1)).
    pub fn remove(&mut self, id: ObserverId) -> bool {
        if let Some(pos) = self.observers.iter().position(|(oid, _)| *oid == id) {
            let _ = self.observers.remove(pos);
            true
        } else {
            false
        }
    }

    /// Emits an event, calling all registered observers in registration order.
    ///
    /// Observers are called synchronously before `emit` returns.
    ///
    /// # Reentrancy
    ///
    /// Calling [`emit`](Self::emit) from within an observer is **not** supported
    /// and will cause a borrow conflict at compile time (since `Signal` is mutably
    /// borrowed during dispatch). Design around this by deferring re-emissions to
    /// a queue processed after `emit` returns.
    pub fn emit(&mut self, event: &E) {
        for (_, observer) in &mut self.observers {
            observer(event);
        }
    }

    /// Returns the number of registered observers.
    pub fn observer_count(&self) -> usize { self.observers.len() }

    /// Returns `true` if no observers are registered.
    pub fn is_empty(&self) -> bool { self.observers.is_empty() }

    /// Removes all registered observers.
    pub fn clear(&mut self) { self.observers.clear(); }
}

#[cfg(test)]
mod tests {
    use {super::*, crate::Event};

    struct Ping;
    impl Event for Ping {}

    #[derive(Debug, Clone, PartialEq)]
    struct Value(i32);
    impl Event for Value {}

    #[test]
    fn signal_new_is_empty() {
        let sig: Signal<Ping> = Signal::new();
        assert!(sig.is_empty());
        assert_eq!(sig.observer_count(), 0);
    }

    #[test]
    fn signal_observe_increments_count() {
        let mut sig: Signal<Ping> = Signal::new();
        let _ = sig.observe(|_| {});
        assert_eq!(sig.observer_count(), 1);
        let _ = sig.observe(|_| {});
        assert_eq!(sig.observer_count(), 2);
    }

    #[test]
    fn signal_emit_calls_observer() {
        let mut sig: Signal<Value> = Signal::new();
        let received = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let recv_clone = received.clone();
        let _ = sig.observe(move |e: &Value| recv_clone.lock().unwrap().push(e.0));

        sig.emit(&Value(1));
        sig.emit(&Value(2));

        assert_eq!(*received.lock().unwrap(), vec![1, 2]);
    }

    #[test]
    fn signal_emit_calls_all_observers_in_order() {
        let mut sig: Signal<Value> = Signal::new();
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));

        let log1 = log.clone();
        let _ = sig.observe(move |e: &Value| log1.lock().unwrap().push(format!("A:{}", e.0)));

        let log2 = log.clone();
        let _ = sig.observe(move |e: &Value| log2.lock().unwrap().push(format!("B:{}", e.0)));

        sig.emit(&Value(42));

        assert_eq!(*log.lock().unwrap(), vec!["A:42", "B:42"]);
    }

    #[test]
    fn signal_remove_unregisters_observer() {
        let mut sig: Signal<Value> = Signal::new();
        let count = std::sync::Arc::new(std::sync::Mutex::new(0usize));

        let c = count.clone();
        let id = sig.observe(move |_: &Value| *c.lock().unwrap() += 1);

        sig.emit(&Value(0)); // called
        assert_eq!(*count.lock().unwrap(), 1);

        let removed = sig.remove(id);
        assert!(removed);

        sig.emit(&Value(0)); // not called
        assert_eq!(*count.lock().unwrap(), 1);
    }

    #[test]
    fn signal_remove_returns_false_for_unknown_id() {
        let mut sig: Signal<Ping> = Signal::new();
        let fake_id = ObserverId(99);
        assert!(!sig.remove(fake_id));
    }

    #[test]
    fn signal_clear_removes_all_observers() {
        let mut sig: Signal<Ping> = Signal::new();
        let _ = sig.observe(|_| {});
        let _ = sig.observe(|_| {});
        sig.clear();
        assert!(sig.is_empty());
    }

    #[test]
    fn signal_default() {
        let sig: Signal<Ping> = Signal::default();
        assert!(sig.is_empty());
    }

    #[test]
    fn observer_id_uniqueness() {
        let mut sig: Signal<Ping> = Signal::new();
        let id1 = sig.observe(|_| {});
        let id2 = sig.observe(|_| {});
        assert_ne!(id1, id2);
    }

    #[test]
    fn signal_observer_captures_mut_state() {
        let mut sig: Signal<Value> = Signal::new();
        // Verify closures can capture mutable state via Arc<Mutex<_>>.
        let acc = std::sync::Arc::new(std::sync::Mutex::new(0i32));
        let acc_clone = acc.clone();
        let _ = sig.observe(move |e: &Value| *acc_clone.lock().unwrap() += e.0);

        sig.emit(&Value(3));
        sig.emit(&Value(7));
        let total = *acc.lock().unwrap();
        assert_eq!(total, 10);
    }
}
