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
    /// Returns all [`ObserverId`]s stored in this slot.
    fn observer_ids(&self) -> Vec<ObserverId>;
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

    fn observer_ids(&self) -> Vec<ObserverId> { self.observers.iter().map(|(id, _)| *id).collect() }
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
    /// Reverse index: maps each [`ObserverId`] back to its event-type [`TypeId`]
    /// for O(1) lookup in [`remove`](Self::remove).
    observer_types: AHashMap<ObserverId, TypeId>,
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
            observer_types: AHashMap::new(),
            next_id: 0,
        }
    }

    /// Creates a registry pre-allocated for `capacity` distinct event types.
    ///
    /// Equivalent to [`new`](Self::new) but reserves space for `capacity` event-type
    /// slots in the internal maps, reducing allocations when observers for many
    /// different event types are expected. This is **not** the total observer count —
    /// individual `Vec`s within each slot are allocated lazily.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            slots: AHashMap::with_capacity(capacity),
            observer_types: AHashMap::with_capacity(capacity),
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

        self.observer_types.insert(id, TypeId::of::<E>());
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

    /// Removes the observer with the given `id`.
    ///
    /// Uses the reverse index for O(1) type lookup, then removes from
    /// the slot in O(n) where n is the number of observers for that type.
    ///
    /// Returns `true` if found and removed, `false` otherwise.
    pub fn remove(&mut self, id: ObserverId) -> bool {
        let Some(&type_id) = self.observer_types.get(&id) else {
            return false;
        };
        let removed = self
            .slots
            .get_mut(&type_id)
            .is_some_and(|slot| slot.remove(id));
        if removed {
            self.observer_types.remove(&id);
        }
        removed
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
    pub fn clear<E: Event>(&mut self) {
        let type_id = TypeId::of::<E>();
        if let Some(slot) = self.slots.get(&type_id) {
            for id in slot.observer_ids() {
                self.observer_types.remove(&id);
            }
        }
        self.slots.remove(&type_id);
    }

    /// Remove all observers for all event types.
    ///
    /// All internal slots are dropped; subsequent [`Debug`] output will
    /// show `event_type_count: 0`.
    pub fn clear_all(&mut self) {
        self.slots.clear();
        self.observer_types.clear();
    }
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
