// SPDX-License-Identifier: MIT OR Apache-2.0

use {
    crate::{Event, EventRegistry, reader::EventReader},
    std::{any::TypeId, fmt, marker::PhantomData},
};

/// A unique identifier for a handler registered with a [`Dispatcher<S>`].
///
/// Use the returned `HandlerId` from [`Dispatcher::on`] to remove a specific
/// handler with [`Dispatcher::remove_handler`].
#[must_use = "store the HandlerId to call remove_handler() later; if removal is not needed, use `let _ = dispatcher.on(...)`"]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HandlerId(u64);

/// Type-erased handler trait.
trait AnyHandler<S>: Send + Sync {
    fn dispatch(&mut self, state: &mut S, registry: &EventRegistry);
}

/// Typed handler wrapping `FnMut(&mut S, &E)` with an [`EventReader<E>`]
/// initialized at registration time.
///
/// The reader's cursor is set to the event type's current
/// [`event_count`](crate::Events::event_count) at the moment
/// [`Dispatcher::on`] is called. This means the handler **only sees events
/// sent after it was registered** — all prior events are skipped.
///
/// If event type `E` has never been sent when the handler is registered,
/// the cursor starts at 0, which is correct because no prior events exist.
struct TypedHandler<S, E: Event, F: FnMut(&mut S, &E)> {
    handler: F,
    reader: EventReader<E>,
    _phantom: PhantomData<fn(&mut S)>,
}

impl<S, E: Event, F> AnyHandler<S> for TypedHandler<S, E, F>
where
    F: FnMut(&mut S, &E) + Send + Sync + 'static,
{
    fn dispatch(&mut self, state: &mut S, registry: &EventRegistry) {
        let Some(events) = registry.try_events::<E>() else {
            return;
        };
        debug_assert!(
            self.reader.last_event_count <= events.event_count(),
            "reader cursor ({}) is ahead of event_count ({}); event storage may have been replaced",
            self.reader.last_event_count,
            events.event_count(),
        );
        if events.event_count() <= self.reader.last_event_count {
            return;
        }
        for event in self.reader.read(events) {
            (self.handler)(state, event);
        }
    }
}

/// Routes events to registered `FnMut(&mut S, &E)` handlers.
///
/// Each handler owns an independent [`EventReader`], tracking its read position
/// so it only processes events it hasn't seen yet.
///
/// Handlers are called in **strict registration order** — the exact sequence
/// in which [`on`](Self::on) was called, regardless of event type.
/// Registering handlers for types `A`, `B`, `A` (in that order) produces
/// call order `A1, B1, A2` — a true global registration sequence.
///
/// # Handler forms
///
/// All of the following work as handlers:
///
/// ```rust
/// use egui_event::{Dispatcher, Event, EventRegistry};
///
/// struct MyEvent;
/// impl Event for MyEvent {}
///
/// #[derive(Default)]
/// struct App {
///     count: usize,
/// }
///
/// impl App {
///     fn on_event(&mut self, _e: &MyEvent) { self.count += 1; }
/// }
///
/// fn free_handler(app: &mut App, _e: &MyEvent) { app.count += 1; }
///
/// let registry = EventRegistry::new();
/// let mut dispatcher = Dispatcher::<App>::new();
///
/// // Free function
/// let _ = dispatcher.on(&registry, free_handler);
///
/// // Associated method (Rust desugars &mut self → first param)
/// let _ = dispatcher.on(&registry, App::on_event);
///
/// // Closure
/// let _ = dispatcher.on(&registry, |app: &mut App, _e: &MyEvent| {
///     app.count += 1;
/// });
/// ```
pub struct Dispatcher<S: 'static> {
    /// Handlers in strict registration order.
    ///
    /// Each entry is `(HandlerId, TypeId, handler_impl)`. Iterating this Vec
    /// in order produces the globally-interleaved registration sequence —
    /// registering A1, B1, A2 calls them as A1 → B1 → A2 during dispatch.
    handlers: Vec<(HandlerId, TypeId, Box<dyn AnyHandler<S>>)>,
    next_id: u64,
}

impl<S: 'static> Default for Dispatcher<S> {
    fn default() -> Self { Self::new() }
}

impl<S: 'static> Dispatcher<S> {
    /// Creates an empty dispatcher with no handlers.
    pub fn new() -> Self {
        Self {
            handlers: Vec::new(),
            next_id: 0,
        }
    }

    /// Creates a dispatcher pre-allocated for `capacity` handlers.
    ///
    /// Equivalent to [`new`](Self::new) but reserves space for `capacity` handlers,
    /// reducing allocations during bulk registration.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            handlers: Vec::with_capacity(capacity),
            next_id: 0,
        }
    }

    /// Register a handler for event type `E`.
    ///
    /// The handler's cursor is initialized to the **current event count** of
    /// type `E` in `registry` at the time of this call, so it will only see
    /// events sent *after* registration. If `E` has never been sent yet, the
    /// cursor starts at 0 — correct, since there are no prior events to skip.
    ///
    /// Multiple handlers can be registered for the same event type;
    /// each maintains an independent read cursor.
    ///
    /// Returns a [`HandlerId`] that can be used to remove this specific handler
    /// via [`remove_handler`](Self::remove_handler).
    pub fn on<E: Event>(
        &mut self,
        registry: &EventRegistry,
        handler: impl FnMut(&mut S, &E) + Send + Sync + 'static,
    ) -> HandlerId {
        let id = HandlerId(self.next_id);
        self.next_id += 1;
        let start = registry.try_events::<E>().map_or(0, |e| e.event_count());
        let typed = TypedHandler {
            handler,
            reader: EventReader::with_start(start),
            _phantom: PhantomData,
        };
        self.handlers.push((id, TypeId::of::<E>(), Box::new(typed)));
        id
    }

    /// Removes the handler with the given `id`.
    ///
    /// Returns `true` if the handler was found and removed, `false` otherwise.
    /// Uses `Vec::remove` to preserve registration order — O(total handlers).
    pub fn remove_handler(&mut self, id: HandlerId) -> bool {
        if let Some(pos) = self.handlers.iter().position(|(hid, ..)| *hid == id) {
            let _ = self.handlers.remove(pos);
            true
        } else {
            false
        }
    }

    /// Dispatch all pending events to their registered handlers.
    ///
    /// Each handler only sees events it hasn't processed yet (cursor-based).
    /// Handlers are called in strict registration order across all event types.
    /// Call this once per frame, after [`EventRegistry::update`].
    pub fn dispatch(&mut self, state: &mut S, registry: &EventRegistry) {
        for (_, _, handler) in &mut self.handlers {
            handler.dispatch(state, registry);
        }
    }

    /// Returns `true` if any handler is registered for event type `E`.
    pub fn has_handler<E: Event>(&self) -> bool {
        let type_id = TypeId::of::<E>();
        self.handlers.iter().any(|(_, tid, _)| *tid == type_id)
    }

    /// Returns the number of handlers registered for event type `E`.
    pub fn handler_count<E: Event>(&self) -> usize {
        let type_id = TypeId::of::<E>();
        self.handlers
            .iter()
            .filter(|(_, tid, _)| *tid == type_id)
            .count()
    }

    /// Removes all registered handlers.
    pub fn clear(&mut self) { self.handlers.clear(); }
}

impl<S: 'static> fmt::Debug for Dispatcher<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seen: ahash::AHashSet<TypeId> = self.handlers.iter().map(|(_, tid, _)| *tid).collect();
        f.debug_struct("Dispatcher")
            .field("event_type_count", &seen.len())
            .field("total_handlers", &self.handlers.len())
            .finish_non_exhaustive()
    }
}
