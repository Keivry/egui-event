//! Synchronous dispatcher with support for both pure [`Pipeline`] stages and
//! app-aware [`AppPipeline`](crate::AppPipeline) stages.
//!
//! [`AppDispatcher<App>`] is the main-thread counterpart to [`Dispatcher`].
//! It is intentionally **synchronous-only**: no rayon thread pool, no async
//! channel.  Every event is processed on the calling thread, which makes
//! `&mut App` available to pipeline stages.
//!
//! # Registration model
//!
//! Each [`EventId`] maps to **exactly one** slot — either a [`Pipeline`] or an
//! [`AppPipeline`].  Registering the same ID twice replaces the previous slot.
//!
//! | Method | Slot kind |
//! |---|---|
//! | [`AppDispatcher::register`] | Pure [`Pipeline`] (no app access) |
//! | [`AppDispatcher::register_app`] | [`AppPipeline`] (receives `&mut App`) |
//!
//! # Flow semantics
//!
//! Identical to [`Dispatcher`]: `Continue` and `Break` both produce an event
//! (appended to the internal productions buffer); `Drop` discards the event.
//!
//! # Example
//!
//! ```rust
//! use egui_event::{
//!     app_process::FnAppProcess,
//!     basic_event::BasicEvent,
//!     fn_process::FnProcess,
//!     AppDispatcher,
//!     AppPipeline,
//!     Flow,
//!     Pipeline,
//! };
//!
//! const EV_PURE: u64 = 1;
//! const EV_APP: u64 = 2;
//!
//! #[derive(Debug, Default)]
//! struct MyApp {
//!     log: Vec<String>,
//! }
//!
//! let mut d: AppDispatcher<MyApp> = AppDispatcher::new();
//!
//! // Pure pipeline — no app access needed
//! let mut pure_p = Pipeline::new();
//! pure_p.add_stage(Box::new(FnProcess::new(|ev| Flow::Continue(ev))));
//! d.register(EV_PURE, pure_p);
//!
//! // App pipeline — mutates MyApp
//! let mut app_p: AppPipeline<MyApp> = AppPipeline::new();
//! app_p.add_stage(Box::new(FnAppProcess::new(|app: &mut MyApp, ev| {
//!     app.log.push("fired".into());
//!     Flow::Continue(ev)
//! })));
//! d.register_app(EV_APP, app_p);
//!
//! let mut app = MyApp::default();
//! d.emit(Box::new(BasicEvent::new(EV_PURE, 0_i32)));
//! d.emit(Box::new(BasicEvent::new(EV_APP, 0_i32)));
//! d.run(&mut app);
//!
//! assert_eq!(d.take_productions().len(), 2);
//! assert_eq!(app.log, ["fired"]);
//! ```

use {
    crate::{event_queue::EventQueue, pipeline::Pipeline, AppPipeline, Event, EventId, Flow},
    std::{collections::HashMap, fmt::Debug, panic::AssertUnwindSafe},
};

// ── Slot ──────────────────────────────────────────────────────────────────────

/// Internal storage for one registered pipeline slot.
///
/// Each [`EventId`] maps to either a pure [`Pipeline`] or an
/// [`AppPipeline`], never both.
enum Slot<App> {
    Pure(Pipeline),
    App(AppPipeline<App>),
}

impl<App: Debug> Debug for Slot<App> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Slot::Pure(_) => f.write_str("Pure(Pipeline)"),
            Slot::App(_) => f.write_str("App(AppPipeline)"),
        }
    }
}

// ── AppDispatcher ─────────────────────────────────────────────────────────────

/// Synchronous event dispatcher with app-aware pipeline support.
///
/// Unlike [`Dispatcher`](crate::Dispatcher), `AppDispatcher<App>` runs every
/// pipeline on the **calling thread**, which allows [`AppPipeline`] stages to
/// receive `&mut App`.  There is no thread pool and no async dispatch.
///
/// See the [module documentation](self) for a full usage example.
pub struct AppDispatcher<App> {
    slots: HashMap<EventId, Slot<App>>,
    /// Pending-input and production-output queues.
    queue: EventQueue,
    /// Count of events dropped because no pipeline was registered.
    dropped_events: u64,
}

impl<App: Debug> Debug for AppDispatcher<App> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AppDispatcher")
            .field("slots", &self.slots.keys().collect::<Vec<_>>())
            .field("pending", &self.queue.pending_count())
            .field("productions", &self.queue.productions().len())
            .finish_non_exhaustive()
    }
}

impl<App: Debug> Default for AppDispatcher<App> {
    fn default() -> Self {
        Self {
            slots: HashMap::new(),
            queue: EventQueue::new(0),
            dropped_events: 0,
        }
    }
}

impl<App: Debug> AppDispatcher<App> {
    // ── Constructors ──────────────────────────────────────────────────────

    /// Create an empty dispatcher.
    #[must_use]
    pub fn new() -> Self { Self::default() }

    /// Create an empty dispatcher with pre-allocated capacity for `capacity`
    /// pipeline slots.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            slots: HashMap::with_capacity(capacity),
            queue: EventQueue::new(0),
            dropped_events: 0,
        }
    }

    // ── Registration ──────────────────────────────────────────────────────

    /// Register a pure [`Pipeline`] for `event_id`.
    ///
    /// Replaces any existing slot (pure or app) for that ID.
    pub fn register(&mut self, event_id: EventId, pipeline: Pipeline) {
        #[cfg(debug_assertions)]
        if self.slots.contains_key(&event_id) {
            eprintln!(
                "egui-event [DEBUG]: event_id={event_id} already registered — replacing existing slot"
            );
        }
        self.slots.insert(event_id, Slot::Pure(pipeline));
    }

    /// Register an [`AppPipeline`] for `event_id`.
    ///
    /// Replaces any existing slot (pure or app) for that ID.
    pub fn register_app(&mut self, event_id: EventId, pipeline: AppPipeline<App>) {
        #[cfg(debug_assertions)]
        if self.slots.contains_key(&event_id) {
            eprintln!(
                "egui-event [DEBUG]: event_id={event_id} already registered — replacing existing slot"
            );
        }
        self.slots.insert(event_id, Slot::App(pipeline));
    }

    /// Deregister the pipeline (pure or app) for `event_id`.
    pub fn unregister(&mut self, event_id: EventId) { self.slots.remove(&event_id); }

    /// Returns `true` if any pipeline is registered for `event_id`.
    #[must_use]
    pub fn has_pipeline(&self, event_id: EventId) -> bool { self.slots.contains_key(&event_id) }

    /// Returns `true` if a **pure** [`Pipeline`] is registered for `event_id`.
    #[must_use]
    pub fn has_pure_pipeline(&self, event_id: EventId) -> bool {
        matches!(self.slots.get(&event_id), Some(Slot::Pure(_)))
    }

    /// Returns `true` if an [`AppPipeline`] is registered for `event_id`.
    #[must_use]
    pub fn has_app_pipeline(&self, event_id: EventId) -> bool {
        matches!(self.slots.get(&event_id), Some(Slot::App(_)))
    }

    /// Returns the set of event IDs that currently have a registered pipeline.
    pub fn registered_ids(&self) -> impl Iterator<Item = &EventId> { self.slots.keys() }

    // ── Emission ──────────────────────────────────────────────────────────

    /// Queue an event for the next [`run`](Self::run) call.
    pub fn emit(&mut self, event: Box<dyn Event>) { self.queue.push(event); }

    /// Queue multiple events for the next [`run`](Self::run) call.
    pub fn emit_batch(&mut self, events: impl IntoIterator<Item = Box<dyn Event>>) {
        self.queue.push_many(events);
    }

    /// Try to queue an event, returning it if the pending queue has reached `max_capacity`.
    ///
    /// Provides explicit back-pressure: when the pending queue contains `max_capacity` or
    /// more events, the event is returned as `Err(event)` so the caller can decide how to
    /// handle it (retry, drop, log, etc.).
    ///
    /// # Example
    /// ```rust
    /// use egui_event::{
    ///     app_process::FnAppProcess,
    ///     basic_event::BasicEvent,
    ///     fn_process::FnProcess,
    ///     AppDispatcher,
    ///     AppPipeline,
    ///     Flow,
    ///     Pipeline,
    /// };
    ///
    /// #[derive(Debug, Default)]
    /// struct MyApp;
    ///
    /// let mut d: AppDispatcher<MyApp> = AppDispatcher::new();
    /// let mut p = Pipeline::new();
    /// p.add_stage(Box::new(FnProcess::new(|ev| Flow::Continue(ev))));
    /// d.register(1, p);
    ///
    /// const MAX: usize = 3;
    ///
    /// // Returns Ok(()) while under capacity
    /// assert!(d.try_emit(Box::new(BasicEvent::new(1, 0_i32)), MAX).is_ok());
    /// assert!(d.try_emit(Box::new(BasicEvent::new(1, 1_i32)), MAX).is_ok());
    /// assert!(d.try_emit(Box::new(BasicEvent::new(1, 2_i32)), MAX).is_ok());
    ///
    /// // Returns Err(event) when at capacity
    /// let rejected = d.try_emit(Box::new(BasicEvent::new(1, 99_i32)), MAX);
    /// assert!(rejected.is_err());
    /// ```
    pub fn try_emit(
        &mut self,
        event: Box<dyn Event>,
        max_capacity: usize,
    ) -> Result<(), Box<dyn Event>> {
        self.queue.try_push(event, max_capacity)
    }

    /// Dispatch a single event **immediately** on the calling thread,
    /// bypassing the pending queue.
    ///
    /// The production (if any) is available via
    /// [`take_productions`](Self::take_productions) before this method returns.
    ///
    /// # Panic safety
    ///
    /// Pipeline stages are wrapped in [`std::panic::catch_unwind`].  If a stage
    /// panics, the panic is caught and a debug diagnostic is printed (in debug
    /// builds).  However, for **app pipelines** (`Slot::App`), the `&mut App`
    /// reference may be left in an **inconsistent state** after a caught panic —
    /// any mutations the panicking stage performed before the panic are **not**
    /// rolled back.  Callers that use app pipelines with complex state should
    /// consider validating `App` invariants after `run()` / `dispatch()`, or
    /// designing stages so that state mutations are committed atomically at the
    /// end of the stage.
    pub fn dispatch(&mut self, app: &mut App, event: Box<dyn Event>) {
        let id = event.id();
        // Run the pipeline and collect the flow before touching `self.queue`,
        // so we hold no borrow on `self.slots` when we push to productions.
        let flow = match self.slots.get(&id) {
            Some(Slot::Pure(p)) => {
                match std::panic::catch_unwind(AssertUnwindSafe(|| p.run(event))) {
                    Ok(f) => f,
                    Err(_payload) => {
                        #[cfg(debug_assertions)]
                        {
                            let msg = crate::panic_message(&*_payload);
                            eprintln!("egui-event [DEBUG]: sync pipeline stage panicked: {msg}");
                        }
                        return;
                    }
                }
            }
            Some(Slot::App(p)) => {
                match std::panic::catch_unwind(AssertUnwindSafe(|| p.run(app, event))) {
                    Ok(f) => f,
                    Err(_payload) => {
                        #[cfg(debug_assertions)]
                        {
                            let msg = crate::panic_message(&*_payload);
                            eprintln!(
                                "egui-event [DEBUG]: sync app pipeline stage panicked: {msg}"
                            );
                        }
                        return;
                    }
                }
            }
            None => {
                self.dropped_events += 1;
                #[cfg(debug_assertions)]
                eprintln!(
                    "egui-event [DEBUG]: dispatch dropped event id={id} \u{2014} no pipeline registered"
                );
                return;
            }
        };
        match flow {
            Flow::Continue(ev) | Flow::Break(ev) => self.queue.push_production(ev),
            Flow::Drop => {}
        }
    }

    /// Process all pending events on the calling thread.
    ///
    /// Call once per egui frame before reading productions.
    pub fn run(&mut self, app: &mut App) {
        while let Some(event) = self.queue.pop_front() {
            self.dispatch(app, event);
        }
    }

    // ── Productions ───────────────────────────────────────────────────────

    /// Take all productions, leaving the buffer empty.
    #[must_use]
    pub fn take_productions(&mut self) -> Vec<Box<dyn Event>> { self.queue.take_productions() }

    /// Clear all productions without consuming them.
    pub fn clear_productions(&mut self) { self.queue.clear_productions(); }

    /// Borrow the current productions without taking them.
    #[must_use]
    pub fn productions(&self) -> &[Box<dyn Event>] { self.queue.productions() }

    /// An iterator that drains productions, yielding each one.
    pub fn drain_productions(&mut self) -> impl Iterator<Item = Box<dyn Event>> + '_ {
        self.queue.drain_productions()
    }

    /// Returns the number of events waiting in the pending queue.
    #[must_use]
    pub fn pending_count(&self) -> usize { self.queue.pending_count() }

    /// Returns the cumulative count of events dropped because no pipeline was registered.
    #[must_use]
    pub fn dropped_events(&self) -> u64 { self.dropped_events }

    /// Reset the [`Self::dropped_events`] counter to zero.
    pub fn reset_dropped_events(&mut self) { self.dropped_events = 0; }

    // ── Pending queue management ───────────────────────────────────────────

    /// Clear all pending events without processing them.
    pub fn clear_pending(&mut self) { self.queue.clear_pending(); }

    /// Shrink the capacity of internal event buffers to fit their current contents.
    ///
    /// Releases excess capacity from the pending queue and productions buffer.
    /// The pipeline slot map is **not** shrunk, as it is typically stable after
    /// initial setup.  Call [`Self::reserve_pipelines`] to pre-size it.
    pub fn shrink_to_fit(&mut self) { self.queue.shrink_to_fit(); }

    /// Reserve capacity for at least `additional` more pending events.
    pub fn reserve_pending(&mut self, additional: usize) { self.queue.reserve_pending(additional); }

    /// Pre-allocate capacity for pipeline registrations.
    pub fn reserve_pipelines(&mut self, additional: usize) { self.slots.reserve(additional); }

    /// An iterator that yields each pending event by reference.
    pub fn pending_iter(&self) -> impl Iterator<Item = &dyn Event> { self.queue.pending_iter() }
}
