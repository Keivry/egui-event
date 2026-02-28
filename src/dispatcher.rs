use {
    crate::{Event, EventRegistry, reader::EventReader},
    std::{any::TypeId, fmt, marker::PhantomData},
};

/// Type alias to avoid repetitive verbose type in `Dispatcher`.
type HandlerBucket<S> = Vec<(HandlerId, Box<dyn AnyHandler<S>>)>;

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

/// Typed handler wrapping `FnMut(&mut S, &E)` with a lazily-initialized [`EventReader<E>`].
///
/// The reader is initialized on the **first call to `dispatch()`** using
/// [`Events::frame_start_event_count`](crate::Events::frame_start_event_count).
/// This means the handler sees all events sent since the **start of the current
/// frame** (i.e. since the last [`EventRegistry::update`](crate::EventRegistry::update)),
/// including events that were sent *before* the handler was registered in the same
/// frame. Only events from previous frames are skipped.
///
/// **Edge case**: if [`EventRegistry::update`](crate::EventRegistry::update) has
/// never been called when the handler is first dispatched, the reader starts at
/// cursor 0 and will see *all* events ever sent, including those sent before this
/// handler was registered.
struct TypedHandler<S, E: Event, F: FnMut(&mut S, &E)> {
    handler: F,
    reader: Option<EventReader<E>>,
    _phantom: PhantomData<fn(&mut S)>,
}

impl<S, E: Event, F> AnyHandler<S> for TypedHandler<S, E, F>
where
    F: FnMut(&mut S, &E) + Send + Sync + 'static,
{
    fn dispatch(&mut self, state: &mut S, registry: &EventRegistry) {
        if let Some(events) = registry.try_events::<E>() {
            let reader = self
                .reader
                .get_or_insert_with(|| EventReader::with_start(events.frame_start_event_count()));
            for event in reader.read(events) {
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
/// Handlers are stored in a `Vec` in registration order. Both same-type handlers
/// and cross-type handlers are called in **registration order** — deterministic
/// and matching the sequence of [`on`](Self::on) calls. Note that cross-type
/// dispatch order follows the order in which each event type's **first** handler
/// was registered (bucket order), not the global interleaved registration order.
///
/// # Handler forms
///
/// All of the following work as handlers:
///
/// ```rust
/// use egui_event::{Dispatcher, Event};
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
/// let mut dispatcher = Dispatcher::<App>::new();
///
/// // Free function
/// let _ = dispatcher.on(free_handler);
///
/// // Associated method (Rust desugars &mut self → first param)
/// let _ = dispatcher.on(App::on_event);
///
/// // Closure
/// let _ = dispatcher.on(|app: &mut App, _e: &MyEvent| {
///     app.count += 1;
/// });
/// ```
pub struct Dispatcher<S: 'static> {
    /// Handlers stored in registration order for deterministic dispatch.
    ///
    /// Each entry is `(TypeId, bucket)` where the bucket holds all handlers
    /// for that event type in their own registration order.
    /// A new `(TypeId, bucket)` entry is appended the first time a handler
    /// for a given event type is registered via [`on`](Self::on).
    handlers: Vec<(TypeId, HandlerBucket<S>)>,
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

    /// Register a handler for event type `E`.
    ///
    /// The handler will be called with `(&mut S, &E)` for each unread event
    /// when [`dispatch`](Self::dispatch) is called.
    ///
    /// Multiple handlers can be registered for the same event type;
    /// each maintains an independent read cursor.
    ///
    /// Returns a [`HandlerId`] that can be used to remove this specific handler
    /// via [`remove_handler`](Self::remove_handler).
    pub fn on<E: Event>(
        &mut self,
        handler: impl FnMut(&mut S, &E) + Send + Sync + 'static,
    ) -> HandlerId {
        let id = HandlerId(self.next_id);
        self.next_id += 1;
        let typed = TypedHandler {
            handler,
            reader: None,
            _phantom: PhantomData,
        };
        let type_id = TypeId::of::<E>();
        if let Some((_, bucket)) = self.handlers.iter_mut().find(|(tid, _)| *tid == type_id) {
            bucket.push((id, Box::new(typed)));
        } else {
            self.handlers.push((type_id, vec![(id, Box::new(typed))]));
        }
        id
    }

    /// Removes the handler with the given `id`.
    ///
    /// Returns `true` if the handler was found and removed, `false` otherwise.
    /// Searches all event-type buckets to find `id` — O(total registered handlers).
    /// Uses `Vec::remove` to preserve registration order within the same event-type bucket.
    pub fn remove_handler(&mut self, id: HandlerId) -> bool {
        for i in 0..self.handlers.len() {
            if let Some(pos) = self.handlers[i].1.iter().position(|(hid, _)| *hid == id) {
                let _ = self.handlers[i].1.remove(pos);
                if self.handlers[i].1.is_empty() {
                    let _ = self.handlers.remove(i);
                }
                return true;
            }
        }
        false
    }

    /// Dispatch all pending events to their registered handlers.
    ///
    /// Each handler only sees events it hasn't processed yet (cursor-based).
    /// Handlers are called in registration order across all event types.
    /// Call this once per frame, after [`EventRegistry::update`].
    pub fn dispatch(&mut self, state: &mut S, registry: &EventRegistry) {
        for (_, bucket) in &mut self.handlers {
            for (_, handler) in bucket.iter_mut() {
                handler.dispatch(state, registry);
            }
        }
    }

    /// Returns `true` if any handler is registered for event type `E`.
    pub fn has_handler<E: Event>(&self) -> bool {
        let type_id = TypeId::of::<E>();
        self.handlers
            .iter()
            .any(|(tid, bucket)| *tid == type_id && !bucket.is_empty())
    }

    /// Returns the number of handlers registered for event type `E`.
    pub fn handler_count<E: Event>(&self) -> usize {
        let type_id = TypeId::of::<E>();
        self.handlers
            .iter()
            .find(|(tid, _)| *tid == type_id)
            .map_or(0, |(_, h)| h.len())
    }

    /// Removes all registered handlers.
    pub fn clear(&mut self) { self.handlers.clear(); }
}

impl<S: 'static> fmt::Debug for Dispatcher<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let total: usize = self.handlers.iter().map(|(_, v)| v.len()).sum();
        f.debug_struct("Dispatcher")
            .field("event_type_count", &self.handlers.len())
            .field("total_handlers", &total)
            .finish_non_exhaustive()
    }
}
