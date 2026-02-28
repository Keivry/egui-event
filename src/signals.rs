use {
    crate::{Event, signal::ObserverId},
    ahash::AHashMap,
    std::{
        any::{Any, TypeId},
        fmt,
    },
};

// ── Type-erased observer slot ────────────────────────────────────────────────

/// Type-erased trait for a single-event-type observer bucket.
///
/// `emit_any` receives the event as `&dyn Any`; the concrete `TypedSlot<S, E>`
/// implementation downcasts it — the cast is guaranteed to succeed because the
/// `AHashMap` key is `TypeId::of::<E>()`.
trait AnySlot<S>: Send + Sync {
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn emit_any(&mut self, state: &mut S, event: &dyn Any);
    fn remove(&mut self, id: ObserverId) -> bool;
    fn observer_count(&self) -> usize;
}

type ObserverEntry<S, E> = (ObserverId, Box<dyn FnMut(&mut S, &E) + Send + Sync>);

struct TypedSlot<S, E: Event> {
    observers: Vec<ObserverEntry<S, E>>,
}

impl<S: 'static, E: Event> AnySlot<S> for TypedSlot<S, E> {
    fn as_any_mut(&mut self) -> &mut dyn Any { self }

    fn emit_any(&mut self, state: &mut S, event: &dyn Any) {
        // TypeId key guarantees the downcast succeeds; a mismatch is a bug.
        let e = event
            .downcast_ref::<E>()
            .expect("impossible: TypeId mismatch in Signals::emit_any");
        for (_, obs) in &mut self.observers {
            obs(state, e);
        }
    }

    fn remove(&mut self, id: ObserverId) -> bool {
        if let Some(pos) = self.observers.iter().position(|(oid, _)| *oid == id) {
            let _ = self.observers.remove(pos);
            true
        } else {
            false
        }
    }

    fn observer_count(&self) -> usize { self.observers.len() }
}

// ── Public API ───────────────────────────────────────────────────────────────

/// Multi-type immediate-dispatch signal hub with shared mutable state.
///
/// `Signals<S>` collects observers keyed by event type, similar to how
/// [`EventRegistry`](crate::EventRegistry) collects [`Events<E>`](crate::Events)
/// storages. Unlike [`Dispatcher<S>`](crate::Dispatcher), there is no buffering:
/// observers are called **synchronously at the point of [`emit`](Self::emit)**.
///
/// # Comparison with `Signal<E>` and `Dispatcher<S>`
///
/// | | [`Signal<E>`](crate::Signal) | [`Dispatcher<S>`](crate::Dispatcher) | `Signals<S>` |
/// |---|---|---|---|
/// | Observer signature | `FnMut(&E)` | `FnMut(&mut S, &E)` | `FnMut(&mut S, &E)` |
/// | Dispatch | Immediate | Deferred (buffered) | Immediate |
/// | Multiple event types | One per instance | One instance | One instance |
/// | State access | ✗ | ✓ | ✓ |
///
/// # Example
///
/// ```rust
/// use egui_event::{Event, Signals};
///
/// struct Login {
///     username: String,
/// }
/// impl Event for Login {}
///
/// struct Logout;
/// impl Event for Logout {}
///
/// #[derive(Default)]
/// struct App {
///     user: Option<String>,
/// }
///
/// let mut registry = Signals::<App>::new();
/// let mut app = App::default();
///
/// let _ = registry.observe(|app: &mut App, e: &Login| {
///     app.user = Some(e.username.clone());
/// });
/// let logout_id = registry.observe(|app: &mut App, _e: &Logout| {
///     app.user = None;
/// });
///
/// registry.emit(
///     &mut app,
///     &Login {
///         username: "alice".to_string(),
///     },
/// );
/// assert_eq!(app.user.as_deref(), Some("alice"));
///
/// registry.emit(&mut app, &Logout);
/// assert!(app.user.is_none());
///
/// registry.remove(logout_id);
/// ```
pub struct Signals<S: 'static> {
    slots: AHashMap<TypeId, Box<dyn AnySlot<S>>>,
    /// Monotonically increasing counter; makes every [`ObserverId`] globally
    /// unique within this registry instance.
    next_id: u64,
}

impl<S: 'static> Default for Signals<S> {
    fn default() -> Self { Self::new() }
}

impl<S: 'static> Signals<S> {
    /// Creates an empty registry with no observers.
    pub fn new() -> Self {
        Self {
            slots: AHashMap::new(),
            next_id: 0,
        }
    }

    /// Register an observer for event type `E`.
    ///
    /// Returns a globally unique [`ObserverId`] scoped to this registry
    /// instance. Pass it to [`remove`](Self::remove) to deregister later.
    ///
    /// Observers are called in registration order within each event type
    /// when [`emit`](Self::emit) is invoked.
    pub fn observe<E: Event>(
        &mut self,
        f: impl FnMut(&mut S, &E) + Send + Sync + 'static,
    ) -> ObserverId {
        let id = ObserverId::new(self.next_id);
        self.next_id += 1;

        self.slots
            .entry(TypeId::of::<E>())
            .or_insert_with(|| {
                Box::new(TypedSlot::<S, E> {
                    observers: Vec::new(),
                })
            })
            .as_any_mut()
            .downcast_mut::<TypedSlot<S, E>>()
            .expect("impossible: TypeId mismatch in Signals")
            .observers
            .push((id, Box::new(f)));

        id
    }

    /// Emit an event, calling all registered observers for type `E`
    /// **synchronously** in registration order.
    ///
    /// If no observers are registered for `E`, this is a no-op.
    pub fn emit<E: Event>(&mut self, state: &mut S, event: &E) {
        if let Some(slot) = self.slots.get_mut(&TypeId::of::<E>()) {
            slot.emit_any(state, event);
        }
    }

    /// Removes the observer with the given `id` across all event types.
    ///
    /// Returns `true` if found and removed, `false` otherwise.
    /// O(total registered observers) in the worst case.
    pub fn remove(&mut self, id: ObserverId) -> bool {
        for slot in self.slots.values_mut() {
            if slot.remove(id) {
                return true;
            }
        }
        false
    }

    /// Returns the number of registered observers for event type `E`.
    pub fn observer_count<E: Event>(&self) -> usize {
        self.slots
            .get(&TypeId::of::<E>())
            .map_or(0, |s| s.observer_count())
    }

    /// Returns `true` if any observers are registered for event type `E`.
    pub fn has_observers<E: Event>(&self) -> bool { self.observer_count::<E>() > 0 }

    /// Remove all observers for event type `E`.
    ///
    /// The internal slot for `E` is removed entirely, so subsequent
    /// [`Debug`] output will not count this type in `event_type_count`.
    pub fn clear<E: Event>(&mut self) { self.slots.remove(&TypeId::of::<E>()); }

    /// Remove all observers for all event types.
    ///
    /// All internal slots are dropped; subsequent [`Debug`] output will
    /// show `event_type_count: 0`.
    pub fn clear_all(&mut self) { self.slots.clear(); }
}

impl<S: 'static> fmt::Debug for Signals<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let total: usize = self.slots.values().map(|s| s.observer_count()).sum();
        f.debug_struct("Signals")
            .field("event_type_count", &self.slots.len())
            .field("total_observers", &total)
            .finish_non_exhaustive()
    }
}
