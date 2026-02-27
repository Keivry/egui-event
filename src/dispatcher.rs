use {
    crate::{Event, EventReader, EventRegistry},
    std::{any::TypeId, collections::HashMap, marker::PhantomData},
};

/// Type-erased handler trait.
trait AnyHandler<S>: Send + Sync {
    fn dispatch(&mut self, state: &mut S, registry: &EventRegistry);
}

/// Typed handler wrapping `FnMut(&mut S, &E)` with its own [`EventReader<E>`].
struct TypedHandler<S, E: Event, F: FnMut(&mut S, &E)> {
    handler: F,
    reader: EventReader<E>,
    _phantom: PhantomData<fn() -> S>,
}

impl<S, E: Event, F> AnyHandler<S> for TypedHandler<S, E, F>
where
    F: FnMut(&mut S, &E) + Send + Sync + 'static,
{
    fn dispatch(&mut self, state: &mut S, registry: &EventRegistry) {
        if let Some(events) = registry.try_events::<E>() {
            for event in self.reader.read(events) {
                (self.handler)(state, event);
            }
        }
    }
}

/// Routes events to registered `FnMut(&mut S, &E)` handlers.
///
/// Each handler owns an independent [`EventReader`], tracking its read position
/// so it only processes events it hasn't seen yet.
///
/// # Handler forms
///
/// All of the following work as handlers:
///
/// ```ignore
/// // Free function
/// fn handle(state: &mut App, event: &Login) { ... }
/// dispatcher.on(handle);
///
/// // Associated method (Rust desugars &mut self → first param)
/// dispatcher.on(App::on_login);
///
/// // Closure
/// dispatcher.on(|app: &mut App, e: &Login| { ... });
/// ```
pub struct Dispatcher<S: 'static> {
    handlers: HashMap<TypeId, Vec<Box<dyn AnyHandler<S>>>>,
}

impl<S: 'static> Default for Dispatcher<S> {
    fn default() -> Self { Self::new() }
}

impl<S: 'static> Dispatcher<S> {
    /// Creates an empty dispatcher with no handlers.
    pub fn new() -> Self {
        Self {
            handlers: HashMap::new(),
        }
    }

    /// Register a handler for event type `E`.
    ///
    /// The handler will be called with `(&mut S, &E)` for each unread event
    /// when [`dispatch`](Self::dispatch) is called.
    ///
    /// Multiple handlers can be registered for the same event type;
    /// each maintains an independent read cursor.
    pub fn on<E: Event>(&mut self, handler: impl FnMut(&mut S, &E) + Send + Sync + 'static) {
        let typed = TypedHandler {
            handler,
            reader: EventReader::new(),
            _phantom: PhantomData,
        };
        self.handlers
            .entry(TypeId::of::<E>())
            .or_default()
            .push(Box::new(typed));
    }

    /// Dispatch all pending events to their registered handlers.
    ///
    /// Each handler only sees events it hasn't processed yet (cursor-based).
    /// Call this once per frame, after [`EventRegistry::update`].
    pub fn dispatch(&mut self, state: &mut S, registry: &EventRegistry) {
        for handlers in self.handlers.values_mut() {
            for handler in handlers.iter_mut() {
                handler.dispatch(state, registry);
            }
        }
    }

    /// Returns `true` if any handler is registered for event type `E`.
    pub fn has_handler<E: Event>(&self) -> bool {
        self.handlers
            .get(&TypeId::of::<E>())
            .is_some_and(|h| !h.is_empty())
    }

    /// Returns the number of handlers registered for event type `E`.
    pub fn handler_count<E: Event>(&self) -> usize {
        self.handlers.get(&TypeId::of::<E>()).map_or(0, Vec::len)
    }

    /// Removes all registered handlers.
    pub fn clear(&mut self) { self.handlers.clear(); }
}
