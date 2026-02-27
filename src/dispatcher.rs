use {
    crate::{Event, EventId, Flow, pipeline::Pipeline},
    std::{
        collections::{HashMap, VecDeque},
        panic::AssertUnwindSafe,
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
            mpsc::{self, Receiver, SyncSender},
        },
    },
};

/// Lazily-initialised async runtime.
///
/// Created on the first call to [`Dispatcher::emit_async`] or
/// [`Dispatcher::try_emit_async`].  Until then no OS threads are spawned.
struct AsyncRuntime {
    pool: rayon::ThreadPool,
    production_tx: SyncSender<Box<dyn Event>>,
    production_rx: Receiver<Box<dyn Event>>,
    lost_productions: Arc<AtomicU64>,
}

/// Event dispatcher.
///
/// # Sync vs. Async dispatch
///
/// * **[`Self::run`]** — synchronous: processes all pending events on the calling thread. Suitable
///   for simple logic that completes quickly.
/// * **[`Self::emit_async`]** — asynchronous: each event is submitted to an internal
///   [`rayon::ThreadPool`] so heavy pipelines do not block the egui frame loop. Productions are
///   collected lazily when [`Self::poll_productions`] or [`Self::take_productions`] is called.
///
/// The thread pool is created **lazily** on the first call to [`Self::emit_async`] or
/// [`Self::try_emit_async`].  If you never call those methods, no OS threads are spawned.
///
/// # Production ordering
///
/// **There is no guaranteed ordering** between synchronous productions (from [`Self::run`]) and
/// asynchronous productions (from [`Self::poll_productions`]).  Within a single [`Self::run`] call,
/// synchronous productions preserve emission order.  Async productions arrive whenever
/// background workers finish; they are interleaved with sync productions only at
/// [`Self::poll_productions`] call sites.
///
/// # Back-pressure for async dispatch
///
/// The internal channel is bounded (`pool_size * 4` slots).  It carries **results** from worker
/// threads back to the calling thread.  When it is full a worker cannot deliver its production,
/// so the production is silently discarded and [`Self::lost_productions`] is incremented.
/// Call [`Self::poll_productions`] more frequently to drain the channel, or use
/// [`Self::try_emit_async`] to detect back-pressure at the call site.
///
/// Note: back-pressure affects **result delivery** (worker → caller), not **event intake**
/// (caller → worker).  Event intake always succeeds immediately — this method never blocks
/// or returns an error.  However, production delivery is **not guaranteed**: if the result
/// channel is full when a worker finishes, the production is silently dropped and
/// [`Self::lost_productions`] is incremented.
///
/// # Pipeline composition
///
/// Each event ID maps to exactly one [`Pipeline`].  Because [`Pipeline`] itself implements
/// [`Process`](crate::Process), multiple logical stages — or entire sub-pipelines — can be
/// composed by calling [`Pipeline::add_stage`] with a nested `Box<Pipeline>`.
///
/// ```rust
/// use egui_event::{Dispatcher, Flow, Pipeline, basic_event::BasicEvent, fn_process::FnProcess};
///
/// let mut d = Dispatcher::new();
///
/// // Primary pipeline: doubles the value
/// let mut p = Pipeline::new();
/// p.add_stage(Box::new(FnProcess::new(|ev| {
///     let n = egui_event::try_extract!(ev.data(), i32)
///         .copied()
///         .unwrap_or(0);
///     Flow::Continue(Box::new(BasicEvent::new(ev.id(), n * 2)))
/// })));
/// d.register(1, p);
///
/// d.emit(Box::new(BasicEvent::new(1, 5_i32)));
/// d.run();
///
/// let prods = d.take_productions();
/// assert_eq!(prods.len(), 1);
/// assert_eq!(prods[0].data().as_any().downcast_ref::<i32>(), Some(&10));
/// ```
///
/// # Async dispatch caveats
///
/// The thread pool has a fixed number of workers (default: `available_parallelism`).  Use
/// [`Dispatcher::with_pool_size`] to tune the pool for your workload.
///
/// If a pipeline stage panics on a worker thread the panic is caught by rayon,
/// a debug message is printed to `stderr`, and the production for that pipeline
/// is silently discarded.
pub struct Dispatcher {
    /// Each event ID maps to exactly one pipeline.
    pipelines: HashMap<EventId, Arc<Pipeline>>,

    /// Events queued via [`Self::emit`] / [`Self::emit_batch`] waiting to be
    /// processed by the next [`Self::run`] call.
    pending: VecDeque<Box<dyn Event>>,

    /// Results produced by synchronous `run()` and async `poll_productions()`.
    ///
    /// # Ordering note
    /// Sync productions preserve emission order within a `run()` call.  Async
    /// productions are appended by `poll_productions()` in arrival order, which
    /// is non-deterministic relative to sync productions.
    productions: Vec<Box<dyn Event>>,

    /// Number of rayon worker threads to use when the async runtime is initialised.
    pool_size: usize,

    /// Lazily-initialised async runtime.  `None` until the first call to
    /// [`Self::emit_async`] or [`Self::try_emit_async`].
    async_runtime: Option<AsyncRuntime>,

    /// Count of events dropped because no pipeline was registered.
    /// Visible via [`Self::dropped_events`].
    dropped_events: Arc<AtomicU64>,

    /// Optional egui context for automatic repaint requests.
    /// Set via [`Self::set_egui_context`] when the `egui` feature is enabled.
    #[cfg(feature = "egui")]
    egui_ctx: Option<egui::Context>,
}

impl Dispatcher {
    /// Create a dispatcher.
    ///
    /// No thread pool is spawned until the first call to [`Self::emit_async`] or
    /// [`Self::try_emit_async`].  The pool size defaults to `available_parallelism`.
    #[must_use]
    pub fn new() -> Self {
        let pool_size = std::thread::available_parallelism()
            .map_or(2, std::num::NonZero::get)
            .max(2);
        Self::with_pool_size(pool_size)
    }

    /// Fallible variant of [`Self::new`].
    ///
    /// Always succeeds — the thread pool is built lazily.  Kept for API
    /// compatibility.
    ///
    /// # Errors
    ///
    /// Never returns an error in the current implementation.
    #[deprecated(
        since = "0.3.0",
        note = "constructors are now infallible; use new() instead"
    )]
    #[must_use = "returns Err if the thread pool cannot be built"]
    pub fn try_new() -> Result<Self, rayon::ThreadPoolBuildError> { Ok(Self::new()) }

    /// Create a dispatcher that will use `pool_size` rayon worker threads for
    /// async dispatch.
    ///
    /// No thread pool is spawned until the first call to [`Self::emit_async`] or
    /// [`Self::try_emit_async`].
    #[must_use]
    pub fn with_pool_size(pool_size: usize) -> Self { Self::with_config(pool_size, 1024) }

    /// Fallible variant of [`Self::with_pool_size`].
    ///
    /// Always succeeds — the thread pool is built lazily.  Kept for API
    /// compatibility.
    ///
    /// # Errors
    ///
    /// Never returns an error in the current implementation.
    #[deprecated(
        since = "0.3.0",
        note = "constructors are now infallible; use with_pool_size() instead"
    )]
    #[must_use = "returns Err if the thread pool cannot be built"]
    pub fn try_with_pool_size(pool_size: usize) -> Result<Self, rayon::ThreadPoolBuildError> {
        Ok(Self::with_pool_size(pool_size))
    }

    /// Full-control constructor: set both the rayon thread pool size and the
    /// initial capacity hint for the pending event queue.
    ///
    /// No thread pool is spawned until the first call to [`Self::emit_async`] or
    /// [`Self::try_emit_async`].
    #[must_use]
    pub fn with_config(pool_size: usize, pending_queue_capacity: usize) -> Self {
        Self {
            pipelines: HashMap::new(),
            pending: VecDeque::with_capacity(pending_queue_capacity),
            productions: Vec::new(),
            pool_size,
            async_runtime: None,
            dropped_events: Arc::new(AtomicU64::new(0)),
            #[cfg(feature = "egui")]
            egui_ctx: None,
        }
    }

    /// Fallible variant of [`Self::with_config`].
    ///
    /// Always succeeds — the thread pool is built lazily.  Kept for API
    /// compatibility.
    ///
    /// # Errors
    ///
    /// Never returns an error in the current implementation.
    #[deprecated(
        since = "0.3.0",
        note = "constructors are now infallible; use with_config() instead"
    )]
    #[must_use = "returns Err if the thread pool cannot be built"]
    pub fn try_with_config(
        pool_size: usize,
        pending_initial_capacity: usize,
    ) -> Result<Self, rayon::ThreadPoolBuildError> {
        Ok(Self::with_config(pool_size, pending_initial_capacity))
    }

    /// Initialise the async runtime if it has not yet been created.
    ///
    /// Returns `Err` only if the rayon thread pool cannot be built (extremely rare).
    fn init_runtime(&mut self) -> Result<&mut AsyncRuntime, rayon::ThreadPoolBuildError> {
        if self.async_runtime.is_none() {
            let pool_size = self.pool_size;
            // When pool_size is 0, Rayon defaults to available_parallelism.
            // Use the same default to size the result channel correctly.
            let effective_threads = if pool_size == 0 {
                std::thread::available_parallelism()
                    .map_or(2, std::num::NonZero::get)
                    .max(2)
            } else {
                pool_size
            };
            let (production_tx, production_rx) = mpsc::sync_channel(effective_threads * 4);
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(pool_size)
                .panic_handler(|payload| {
                    #[cfg(debug_assertions)]
                    {
                        let msg = crate::panic_message(&*payload);
                        eprintln!("egui-event [DEBUG]: async pipeline stage panicked: {msg}");
                    }
                    #[cfg(not(debug_assertions))]
                    let _ = payload;
                })
                .build()?;
            self.async_runtime = Some(AsyncRuntime {
                pool,
                production_tx,
                production_rx,
                lost_productions: Arc::new(AtomicU64::new(0)),
            });
        }
        // INVARIANT: We just ensured `async_runtime` is `Some` above.
        Ok(self
            .async_runtime
            .as_mut()
            .expect("unreachable: just initialised"))
    }

    // ── egui integration ──────────────────────────────────────────────────

    /// Register an [`egui::Context`] so that [`poll_productions`](Self::poll_productions)
    /// automatically calls [`egui::Context::request_repaint`] whenever an async
    /// production arrives.
    ///
    /// This means you no longer need to poll at a fixed frame rate — egui will
    /// schedule a repaint as soon as background work completes.
    ///
    /// # Example
    /// ```rust,ignore
    /// // In eframe::App::new()
    /// dispatcher.set_egui_context(cc.egui_ctx.clone());
    /// ```
    #[cfg(feature = "egui")]
    pub fn set_egui_context(&mut self, ctx: egui::Context) { self.egui_ctx = Some(ctx); }

    /// Remove a previously registered [`egui::Context`].
    #[cfg(feature = "egui")]
    pub fn clear_egui_context(&mut self) { self.egui_ctx = None; }

    // ── Pipeline registration ─────────────────────────────────────────────

    /// Register a pipeline for `event_id`.
    ///
    /// Replaces any existing pipeline for that ID.  To compose multiple
    /// processing stages, add them to a single [`Pipeline`] via
    /// [`Pipeline::add_stage`] — including nested `Box<Pipeline>` stages.
    pub fn register(&mut self, event_id: EventId, pipeline: Pipeline) {
        self.pipelines.insert(event_id, Arc::new(pipeline));
    }

    /// Deregister the pipeline for `event_id`.
    pub fn unregister(&mut self, event_id: EventId) { self.pipelines.remove(&event_id); }

    /// Returns `true` if a pipeline is registered for `event_id`.
    #[must_use]
    pub fn has_pipeline(&self, event_id: EventId) -> bool { self.pipelines.contains_key(&event_id) }

    /// Returns the set of event IDs that currently have a registered pipeline.
    ///
    /// The iteration order is unspecified (backed by a [`HashMap`]).
    pub fn registered_ids(&self) -> impl Iterator<Item = &EventId> { self.pipelines.keys() }

    // ── Event emission ────────────────────────────────────────────────────

    /// Queue an event for processing on the next [`Self::run`] call.
    ///
    /// Unlike a bounded channel, this never blocks — the queue grows
    /// automatically.  Use [`Self::pending_count`] to monitor queue depth
    /// and apply application-level back-pressure if needed.
    pub fn emit(&mut self, event: Box<dyn Event>) { self.pending.push_back(event); }

    /// Queue multiple events for processing on the next [`Self::run`] call.
    ///
    /// Equivalent to calling [`Self::emit`] in a loop.
    ///
    /// # Example
    /// ```rust
    /// use egui_event::{Dispatcher, Flow, Pipeline, basic_event::BasicEvent, fn_process::FnProcess};
    ///
    /// let mut d = Dispatcher::new();
    /// let mut p = Pipeline::new();
    /// p.add_stage(Box::new(FnProcess::new(|ev| Flow::Continue(ev))));
    /// d.register(1, p);
    ///
    /// let events: Vec<Box<dyn egui_event::Event>> = vec![
    ///     Box::new(BasicEvent::new(1, 1_i32)),
    ///     Box::new(BasicEvent::new(1, 2_i32)),
    ///     Box::new(BasicEvent::new(1, 3_i32)),
    /// ];
    /// d.emit_batch(events);
    /// d.run();
    /// assert_eq!(d.take_productions().len(), 3);
    /// ```
    pub fn emit_batch(&mut self, events: impl IntoIterator<Item = Box<dyn Event>>) {
        self.pending.extend(events);
    }

    /// Try to queue an event, returning it if the pending queue has reached `max_capacity`.
    ///
    /// Unlike [`Self::emit`], this method provides explicit back-pressure: when
    /// the pending queue contains `max_capacity` or more events, the event is
    /// returned as `Err(event)` so the caller can decide how to handle it.
    ///
    /// # Example
    /// ```rust
    /// use egui_event::{Dispatcher, Flow, Pipeline, basic_event::BasicEvent, fn_process::FnProcess};
    ///
    /// let mut d = Dispatcher::new();
    /// let mut p = Pipeline::new();
    /// p.add_stage(Box::new(FnProcess::new(|ev| Flow::Continue(ev))));
    /// d.register(1, p);
    ///
    /// // Set a maximum pending capacity of 10 events
    /// const MAX_PENDING: usize = 10;
    ///
    /// // try_emit returns Ok(()) when under capacity
    /// let result = d.try_emit(Box::new(BasicEvent::new(1, 0_i32)), MAX_PENDING);
    /// assert!(result.is_ok());
    /// assert_eq!(d.pending_count(), 1); // 1 event queued
    ///
    /// // Fill up to the limit (9 more brings total to MAX_PENDING)
    /// for i in 0..MAX_PENDING - 1 {
    ///     let _ = d.try_emit(Box::new(BasicEvent::new(1, i as i32)), MAX_PENDING);
    /// }
    /// assert_eq!(d.pending_count(), MAX_PENDING); // exactly at capacity
    ///
    /// // Queue is at capacity — next try_emit returns the event unchanged
    /// let result = d.try_emit(Box::new(BasicEvent::new(1, 99_i32)), MAX_PENDING);
    /// assert!(result.is_err());
    /// ```
    pub fn try_emit(
        &mut self,
        event: Box<dyn Event>,
        max_capacity: usize,
    ) -> Result<(), Box<dyn Event>> {
        if self.pending.len() >= max_capacity {
            Err(event)
        } else {
            self.pending.push_back(event);
            Ok(())
        }
    }

    /// Reserve capacity for at least `additional` more pending events.
    ///
    /// Call this before a known batch of events to avoid reallocations.
    pub fn reserve_pending(&mut self, additional: usize) { self.pending.reserve(additional); }

    /// Process the event **immediately** on the calling thread, bypassing the queue.
    ///
    /// Unlike [`Self::emit`] + [`Self::run`], this never enqueues the event —
    /// the pipeline runs inline and the production (if any) is available via
    /// [`Self::take_productions`] before this method returns.
    ///
    /// Use this when you need a production available in the same call frame without
    /// going through the pending queue.
    pub fn dispatch(&mut self, event: Box<dyn Event>) {
        if let Some(pipeline) = self.pipelines.get(&event.id()) {
            let pipeline = Arc::clone(pipeline);
            match std::panic::catch_unwind(AssertUnwindSafe(|| pipeline.run(event))) {
                Ok(Flow::Continue(ev)) | Ok(Flow::Break(ev)) => self.productions.push(ev),
                Ok(Flow::Drop) => {}
                Err(_payload) => {
                    #[cfg(debug_assertions)]
                    {
                        let msg = crate::panic_message(&*_payload);
                        eprintln!("egui-event [DEBUG]: sync pipeline stage panicked: {msg}");
                    }
                }
            }
        } else {
            self.dropped_events.fetch_add(1, Ordering::Relaxed);
            #[cfg(debug_assertions)]
            eprintln!(
                "egui-event [DEBUG]: dispatch dropped event id={} \u{2014} no pipeline registered",
                event.id()
            );
        }
    }

    /// Emit and dispatch the event to the internal **rayon thread pool**.
    ///
    /// The thread pool is initialised on the first call to this method.
    ///
    /// Productions from async events become available after the worker
    /// thread finishes; call [`Self::poll_productions`] or [`Self::take_productions`] to
    /// collect them.
    ///
    /// # Back-pressure
    ///
    /// Back-pressure applies to **result delivery**: if the internal result channel is
    /// full when a worker finishes processing, the production is silently discarded and
    /// [`Self::lost_productions`] is incremented.  Event **intake** always succeeds
    /// immediately — this method never blocks or returns an error.
    ///
    /// Use [`Self::try_emit_async`] if you need to detect channel-full back-pressure
    /// at the call site, or call [`Self::poll_productions`] more frequently to drain
    /// the result channel.
    ///
    /// # No-pipeline behaviour
    /// If no pipeline is registered for the event ID the event is dropped, the
    /// [`dropped_events`](Self::dropped_events) counter is incremented, and in
    /// debug builds a warning is printed to `stderr`.
    ///
    /// # Panics in stages
    /// If a pipeline stage panics the worker thread is unaffected (rayon
    /// catches the panic), a debug message is printed to `stderr`, and the
    /// production for that pipeline is silently discarded.
    ///
    /// # Panics
    ///
    /// Panics if the rayon thread pool cannot be initialised on first use
    /// (extremely rare — OS thread limit reached).
    pub fn emit_async(&mut self, event: Box<dyn Event>) { let _ = self.try_emit_async(event); }

    /// `Err(event)` is **currently unreachable** — the `Result` return type is
    /// reserved for a future intake back-pressure mechanism.  Both the
    /// pipeline-found and no-pipeline paths return `Ok(())`.
    ///
    /// # Return values
    ///
    /// | Situation | Return |
    /// |-----------|--------|
    /// | Pipeline found and event submitted to the thread pool | `Ok(())` |
    /// | No pipeline registered for the event ID | `Ok(())` — event is dropped; a debug warning is printed |
    ///
    /// > **Note**: `Ok(())` for the no-pipeline case is intentional.  If you need to
    /// > distinguish that situation, call [`Self::has_pipeline`] before emitting.
    ///
    /// # Panics in stages
    /// Same as [`Self::emit_async`].
    ///
    /// # Panics
    ///
    /// Panics if the rayon thread pool cannot be initialised on first use
    /// (extremely rare — OS thread limit reached).
    ///
    /// # Example
    /// ```rust
    /// use egui_event::{Dispatcher, Flow, Pipeline, basic_event::BasicEvent, fn_process::FnProcess};
    ///
    /// let mut d = Dispatcher::new();
    /// let mut p = Pipeline::new();
    /// p.add_stage(Box::new(FnProcess::new(|ev| Flow::Continue(ev))));
    /// d.register(1, p);
    ///
    /// // Ok(()) — event submitted successfully.
    /// let result = d.try_emit_async(Box::new(BasicEvent::new(1, 42_i32)));
    /// assert!(result.is_ok());
    ///
    /// // Ok(()) — no pipeline; event dropped (use has_pipeline() to guard if needed).
    /// let result = d.try_emit_async(Box::new(BasicEvent::new(999, 0_i32)));
    /// assert!(result.is_ok());
    /// ```
    #[must_use = "result type reserved for future back-pressure — check for forward compatibility"]
    pub fn try_emit_async(&mut self, event: Box<dyn Event>) -> Result<(), Box<dyn Event>> {
        if let Some(pipeline) = self.pipelines.get(&event.id()) {
            let pipeline = Arc::clone(pipeline);
            let rt = self
                .init_runtime()
                .expect("egui-event: rayon::ThreadPool build failed");
            let tx = rt.production_tx.clone();
            let lost = Arc::clone(&rt.lost_productions);
            rt.pool.spawn(move || match pipeline.run(event) {
                Flow::Continue(ev) | Flow::Break(ev) => {
                    if tx.try_send(ev).is_err() {
                        lost.fetch_add(1, Ordering::Relaxed);
                        #[cfg(debug_assertions)]
                        eprintln!("egui-event [DEBUG]: async production dropped — channel full");
                    }
                }
                Flow::Drop => {}
            });
            Ok(())
        } else {
            self.dropped_events.fetch_add(1, Ordering::Relaxed);
            #[cfg(debug_assertions)]
            eprintln!(
                "egui-event [DEBUG]: try_emit_async dropped event id={} \u{2014} no pipeline registered",
                event.id()
            );
            Ok(())
        }
    }

    // ── Synchronous processing ────────────────────────────────────────────

    /// Process all queued events synchronously on the calling thread.
    ///
    /// Call this once per egui frame before reading productions.
    pub fn run(&mut self) {
        while let Some(event) = self.pending.pop_front() {
            self.dispatch(event);
        }
    }

    // ── Async result collection ───────────────────────────────────────────

    /// Non-blocking poll: move all available async results into the internal
    /// productions buffer.  Call this each egui frame.
    ///
    /// When the `egui` feature is enabled and a context has been registered via
    /// `set_egui_context`, this method automatically calls
    /// `egui::Context::request_repaint` once whenever a new async production
    /// arrives, so egui schedules a new frame without a fixed polling rate.
    ///
    /// If the async runtime has not yet been initialised (no calls to
    /// [`Self::emit_async`] or [`Self::try_emit_async`]), this is a no-op.
    pub fn poll_productions(&mut self) {
        let Some(rt) = self.async_runtime.as_mut() else {
            return;
        };
        #[cfg(feature = "egui")]
        let mut received = false;
        while let Ok(product) = rt.production_rx.try_recv() {
            self.productions.push(product);
            #[cfg(feature = "egui")]
            {
                received = true;
            }
        }
        #[cfg(feature = "egui")]
        if received && let Some(ctx) = &self.egui_ctx {
            ctx.request_repaint();
        }
    }

    // ── Consuming productions ─────────────────────────────────────────────

    /// Take all productions (both sync and async), leaving the buffer empty.
    ///
    /// **Ordering**: productions from a single [`Self::run`] call are in emission
    /// order.  Async productions appended by prior [`Self::poll_productions`] calls
    /// are interleaved at the end in arrival order, which is non-deterministic.
    ///
    /// Typical egui usage:
    /// ```rust
    /// use egui_event::{Dispatcher, Flow, Pipeline, basic_event::BasicEvent, fn_process::FnProcess};
    /// let mut dispatcher = Dispatcher::new();
    /// let mut p = Pipeline::new();
    /// p.add_stage(Box::new(FnProcess::new(|ev| Flow::Continue(ev))));
    /// dispatcher.register(1, p);
    /// dispatcher.emit(Box::new(BasicEvent::new(1, 0_i32)));
    /// dispatcher.run();
    /// dispatcher.poll_productions();
    /// for _ev in dispatcher.take_productions() { /* update state */ }
    /// ```
    #[must_use]
    pub fn take_productions(&mut self) -> Vec<Box<dyn Event>> {
        std::mem::take(&mut self.productions)
    }

    /// Clear all productions without consuming them.
    pub fn clear_productions(&mut self) { self.productions.clear(); }

    /// Borrow the current productions without taking them.
    #[must_use]
    pub fn productions(&self) -> &[Box<dyn Event>] { &self.productions }

    /// An iterator that drains productions, yielding each one.
    ///
    /// Unlike [`Self::take_productions`], this returns an iterator instead of a Vec,
    /// which can be more convenient when processing productions one at a time.
    ///
    /// The productions buffer is cleared after the iterator is consumed.
    pub fn drain_productions(&mut self) -> impl Iterator<Item = Box<dyn Event>> + '_ {
        self.productions.drain(..)
    }

    /// Returns the number of events currently queued for synchronous processing
    /// (i.e. emitted via [`Self::emit`] but not yet consumed by [`Self::run`]).
    #[must_use]
    pub fn pending_count(&self) -> usize { self.pending.len() }

    /// Returns the cumulative count of async **productions** silently dropped
    /// because the internal result channel was full.
    ///
    /// Returns `0` if the async runtime has not yet been initialised.
    ///
    /// > **Note**: this counter tracks result-channel saturation only.  Events
    /// > dropped because no pipeline was registered are **not** counted here.
    /// > To check for missing pipelines, call [`Self::has_pipeline`] before
    /// > emitting.
    ///
    /// A non-zero value indicates back-pressure: call [`Self::poll_productions`]
    /// more frequently, use [`Self::try_emit_async`] to handle rejection
    /// explicitly, or increase the channel capacity via
    /// [`Self::with_pool_size`] with a larger value.
    ///
    /// # Ordering
    ///
    /// The counter uses [`Ordering::Relaxed`] intentionally: it is a best-effort
    /// diagnostic value.  Individual increments from different worker threads may
    /// briefly appear out-of-order on weakly-ordered architectures, but the
    /// counter will always converge to the true cumulative total.  No
    /// happens-before relationship with other dispatcher state is required.
    #[must_use]
    pub fn lost_productions(&self) -> u64 {
        self.async_runtime
            .as_ref()
            .map_or(0, |rt| rt.lost_productions.load(Ordering::Relaxed))
    }

    /// Reset the [`Self::lost_productions`] counter to zero.
    ///
    /// No-op if the async runtime has not yet been initialised.
    pub fn reset_lost_productions(&mut self) {
        if let Some(rt) = self.async_runtime.as_mut() {
            rt.lost_productions.store(0, Ordering::Relaxed);
        }
    }

    /// Returns the cumulative count of events dropped because no pipeline was registered.
    ///
    /// This counter tracks events dropped during both sync [`dispatch`](Self::dispatch)
    /// and async [`try_emit_async`](Self::try_emit_async) when the event's ID has no
    /// registered pipeline.
    ///
    /// # Ordering
    ///
    /// The counter uses [`Ordering::Relaxed`]: it is a best-effort diagnostic value.
    /// Use [`Self::reset_dropped_events`] to reset.
    #[must_use]
    pub fn dropped_events(&self) -> u64 { self.dropped_events.load(Ordering::Relaxed) }

    /// Reset the [`Self::dropped_events`] counter to zero.
    pub fn reset_dropped_events(&mut self) { self.dropped_events.store(0, Ordering::Relaxed); }

    // ── Pending queue management ───────────────────────────────────────────

    /// Clear all pending events without processing them.
    ///
    /// This discards any events queued via [`Self::emit`] or [`Self::emit_batch`]
    /// that have not yet been processed by [`Self::run`].
    pub fn clear_pending(&mut self) { self.pending.clear(); }

    /// Shrink the capacity of internal event buffers to fit their current contents.
    ///
    /// Releases excess capacity from the pending queue and productions buffer.
    /// The pipeline registration map is **not** shrunk, as it is typically stable
    /// after initial setup and rehashing it would be wasteful.  Call
    /// [`Self::reserve_pipelines`] if you need to pre-size it.
    pub fn shrink_to_fit(&mut self) {
        self.pending.shrink_to_fit();
        self.productions.shrink_to_fit();
    }

    /// Pre-allocate capacity for pipeline registrations.
    ///
    /// Call this before registering many pipelines to avoid repeated HashMap
    /// rehashing.
    pub fn reserve_pipelines(&mut self, additional: usize) { self.pipelines.reserve(additional); }

    /// An iterator that yields each pending event by reference.
    ///
    /// Events are yielded in the order they would be processed by [`Self::run`].
    /// This is useful for inspection without consuming the events.
    pub fn pending_iter(&self) -> impl Iterator<Item = &dyn Event> {
        self.pending.iter().map(|b| b.as_ref())
    }
}

impl Default for Dispatcher {
    fn default() -> Self { Self::new() }
}

impl std::fmt::Debug for Dispatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        struct KeySet<'a>(&'a HashMap<EventId, Arc<Pipeline>>);
        impl std::fmt::Debug for KeySet<'_> {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_set().entries(self.0.keys()).finish()
            }
        }
        f.debug_struct("Dispatcher")
            .field("pipelines", &KeySet(&self.pipelines))
            .field("pending", &self.pending.len())
            .field("productions", &self.productions.len())
            .finish_non_exhaustive()
    }
}
