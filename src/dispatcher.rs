use {
    crate::{Event, EventId, Flow, pipeline::Pipeline},
    std::{
        collections::HashMap,
        sync::{
            Arc,
            atomic::{AtomicU64, AtomicUsize, Ordering},
            mpsc::{self, Receiver, SyncSender},
        },
    },
};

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

    /// Bounded sender for the synchronous pending queue.
    /// `emit` blocks the caller when all `pending_queue_capacity` slots are full.
    pending_tx: SyncSender<Box<dyn Event>>,
    /// Receiver drained by `run()` on the calling thread.
    pending_rx: Receiver<Box<dyn Event>>,
    /// Best-effort count of events in the pending queue.
    /// Incremented on `emit`; decremented after each event is dispatched by `run`.
    pending_len: AtomicUsize,

    /// Results produced by synchronous `run()` and async `poll_productions()`.
    ///
    /// # Ordering note
    /// Sync productions preserve emission order within a `run()` call.  Async
    /// productions are appended by `poll_productions()` in arrival order, which
    /// is non-deterministic relative to sync productions.
    productions: Vec<Box<dyn Event>>,

    /// Sender cloned into every worker thread.
    /// Bounded to `pool_size * 4` to provide back-pressure.
    async_tx: SyncSender<Box<dyn Event>>,
    /// Receiver polled on the calling thread.
    async_rx: Receiver<Box<dyn Event>>,

    /// Rayon thread pool for async dispatch.
    pool: rayon::ThreadPool,

    /// Count of async productions dropped because the result channel was full.
    /// Visible via [`Self::lost_productions`].
    lost_productions: Arc<AtomicU64>,

    /// Optional egui context for automatic repaint requests.
    /// Set via [`Self::set_egui_context`] when the `egui` feature is enabled.
    #[cfg(feature = "egui")]
    egui_ctx: Option<egui::Context>,
}

impl Dispatcher {
    /// Create a dispatcher backed by a rayon thread pool sized to the
    /// machine's parallelism.
    ///
    /// # Panics
    ///
    /// Panics if the rayon thread pool cannot be built (extremely rare).
    /// Use [`Self::try_new`] if you need fallible construction.
    #[must_use]
    pub fn new() -> Self { Self::try_new().expect("egui-event: rayon::ThreadPool build failed") }

    /// Fallible variant of [`Self::new`]: returns an error if the rayon thread pool
    /// cannot be created instead of panicking.
    ///
    /// # Errors
    ///
    /// Returns [`rayon::ThreadPoolBuildError`] if the thread pool cannot be
    /// initialised (e.g. OS thread limit reached).
    #[must_use = "returns Err(event) when the result channel is full — handle or discard explicitly"]
    pub fn try_new() -> Result<Self, rayon::ThreadPoolBuildError> {
        let parallelism = std::thread::available_parallelism()
            .map_or(2, std::num::NonZero::get)
            .max(2);
        Self::try_with_pool_size(parallelism)
    }

    /// Create a dispatcher with a rayon thread pool of exactly `pool_size`
    /// worker threads.
    ///
    /// # Panics
    ///
    /// Panics if the rayon thread pool cannot be built (extremely rare).
    /// Use [`Self::try_with_pool_size`] if you need fallible construction.
    #[must_use]
    pub fn with_pool_size(pool_size: usize) -> Self {
        Self::try_with_pool_size(pool_size).expect("egui-event: rayon::ThreadPool build failed")
    }

    /// Fallible variant of [`Self::with_pool_size`]: returns an error instead of panicking.
    ///
    /// The pending (sync) queue capacity defaults to `1024`.  Use
    /// [`Self::try_with_config`] for full control over both sizes.
    ///
    /// # Errors
    ///
    /// Returns [`rayon::ThreadPoolBuildError`] if the thread pool cannot be
    /// initialised (e.g. OS thread limit reached).
    #[must_use = "returns Err if the thread pool cannot be built"]
    pub fn try_with_pool_size(pool_size: usize) -> Result<Self, rayon::ThreadPoolBuildError> {
        Self::try_with_config(pool_size, 1024)
    }

    /// Full-control constructor: set both the rayon thread pool size and the
    /// bounded pending (sync) queue capacity.
    ///
    /// # Panics
    ///
    /// Panics if the rayon thread pool cannot be built (extremely rare).
    /// Use [`Self::try_with_config`] if you need fallible construction.
    #[must_use]
    pub fn with_config(pool_size: usize, pending_queue_capacity: usize) -> Self {
        Self::try_with_config(pool_size, pending_queue_capacity)
            .expect("egui-event: rayon::ThreadPool build failed")
    }

    /// Fallible variant of [`Self::with_config`].
    ///
    /// * `pool_size` — number of rayon worker threads.
    /// * `pending_queue_capacity` — maximum number of events that can be queued via [`Self::emit`]
    ///   before the caller blocks.  A value of `0` is treated as `1` by the underlying
    ///   `mpsc::sync_channel`.
    ///
    /// # Errors
    ///
    /// Returns [`rayon::ThreadPoolBuildError`] if the thread pool cannot be
    /// initialised (e.g. OS thread limit reached).
    #[must_use = "returns Err if the thread pool cannot be built"]
    pub fn try_with_config(
        pool_size: usize,
        pending_queue_capacity: usize,
    ) -> Result<Self, rayon::ThreadPoolBuildError> {
        let (async_tx, async_rx) = mpsc::sync_channel(pool_size * 4);
        let (pending_tx, pending_rx) = mpsc::sync_channel(pending_queue_capacity);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(pool_size)
            .panic_handler(|payload| {
                #[cfg(debug_assertions)]
                {
                    let msg = payload
                        .downcast_ref::<&str>()
                        .copied()
                        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                        .unwrap_or("<non-string panic payload>");
                    eprintln!("egui-event [DEBUG]: async pipeline stage panicked: {msg}");
                }
                #[cfg(not(debug_assertions))]
                let _ = payload;
            })
            .build()?;
        Ok(Self {
            pipelines: HashMap::new(),
            pending_tx,
            pending_rx,
            pending_len: AtomicUsize::new(0),
            productions: Vec::new(),
            async_tx,
            async_rx,
            pool,
            lost_productions: Arc::new(AtomicU64::new(0)),
            #[cfg(feature = "egui")]
            egui_ctx: None,
        })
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
    /// # Back-pressure
    ///
    /// The pending queue is bounded (default: 1024 slots; configurable via
    /// [`Self::with_config`]).  If the queue is full this method **blocks** the
    /// caller until a slot becomes available (i.e. until [`Self::run`] drains
    /// at least one event).  This prevents unbounded memory growth at the cost
    /// of blocking the emitting thread under sustained load.
    pub fn emit(&mut self, event: Box<dyn Event>) {
        // `SyncSender::send` blocks until the slot is available (bounded back-pressure).
        // This can only fail if the receiver end has been dropped, which is impossible
        // because `pending_rx` is owned by `self` and lives as long as `self`.
        let _ = self.pending_tx.send(event);
        self.pending_len.fetch_add(1, Ordering::Relaxed);
    }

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
        for event in events {
            let _ = self.pending_tx.send(event);
            self.pending_len.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Process the event **immediately** on the calling thread, bypassing the queue.
    ///
    /// Unlike [`Self::emit`] + [`Self::run`], this never enqueues the event —
    /// the pipeline runs inline and the production (if any) is available via
    /// [`Self::take_productions`] before this method returns.
    ///
    /// Use this when you need a production available in the same call frame without
    /// going through the pending queue.
    pub fn dispatch(&mut self, event: Box<dyn Event>) { self.dispatch_immediate(event); }

    /// Emit and dispatch the event to the internal **rayon thread pool**.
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
    /// If no pipeline is registered for the event ID the event is dropped.  In
    /// debug builds a warning is printed to `stderr`.
    ///
    /// # Panics in stages
    /// If a pipeline stage panics the worker thread is unaffected (rayon
    /// catches the panic), a debug message is printed to `stderr`, and the
    /// production for that pipeline is silently discarded.
    pub fn emit_async(&mut self, event: Box<dyn Event>) { let _ = self.try_emit_async(event); }

    /// Try to dispatch an event to the **rayon thread pool**.
    ///
    /// Unlike [`Self::emit_async`], this method surfaces back-pressure explicitly:
    /// if the internal result channel is full, the event is returned as `Err(event)`
    /// so the caller can retry, queue locally, or discard.
    ///
    /// # Return values
    ///
    /// | Situation | Return |
    /// |-----------|--------|
    /// | Pipeline found and event submitted to the thread pool | `Ok(())` |
    /// | No pipeline registered for the event ID | `Ok(())` — event is dropped; a debug warning is printed |
    /// | Internal result channel is full (back-pressure) | `Err(event)` — event returned to caller |
    ///
    /// > **Note**: `Ok(())` for the no-pipeline case is intentional.  If you need to
    /// > distinguish that situation, call [`Self::has_pipeline`] before emitting.
    ///
    /// # Errors
    ///
    /// Returns `Err(event)` only when the internal result channel is full.
    /// The caller receives the original boxed event back.
    ///
    /// > **Important**: `Ok(())` is returned in two distinct situations — event submitted
    /// > successfully, and no pipeline registered (event silently dropped).  The return value
    /// > alone cannot distinguish these cases.  Use [`Self::has_pipeline`] before calling if
    /// > you need to guarantee the event will be processed.
    ///
    /// # Panics in stages
    /// Same as [`Self::emit_async`].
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
    #[must_use = "returns Err(event) when the result channel is full — handle or discard explicitly"]
    pub fn try_emit_async(&mut self, event: Box<dyn Event>) -> Result<(), Box<dyn Event>> {
        if let Some(pipeline) = self.pipelines.get(&event.id()) {
            let pipeline = Arc::clone(pipeline);
            let tx = self.async_tx.clone();
            let lost = Arc::clone(&self.lost_productions);
            self.pool.spawn(move || match pipeline.run(event) {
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
            #[cfg(debug_assertions)]
            eprintln!(
                "egui-event [DEBUG]: try_emit_async dropped event id={} — no pipeline registered",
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
        while let Ok(event) = self.pending_rx.try_recv() {
            self.pending_len.fetch_sub(1, Ordering::Relaxed);
            self.dispatch_immediate(event);
        }
    }

    fn dispatch_immediate(&mut self, event: Box<dyn Event>) {
        if let Some(pipeline) = self.pipelines.get(&event.id()) {
            match pipeline.run(event) {
                Flow::Continue(ev) | Flow::Break(ev) => self.productions.push(ev),
                Flow::Drop => {}
            }
        } else {
            #[cfg(debug_assertions)]
            eprintln!(
                "egui-event [DEBUG]: dispatch dropped event id={} \u{2014} no pipeline registered",
                event.id()
            );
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
    pub fn poll_productions(&mut self) {
        #[cfg(feature = "egui")]
        let mut received = false;
        while let Ok(product) = self.async_rx.try_recv() {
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

    /// Returns the number of events currently queued for synchronous processing
    /// (i.e. emitted via [`Self::emit`] but not yet consumed by [`Self::run`]).
    #[must_use]
    pub fn pending_count(&self) -> usize { self.pending_len.load(Ordering::Relaxed) }

    /// Returns the cumulative count of async **productions** silently dropped
    /// because the internal result channel was full.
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
    pub fn lost_productions(&self) -> u64 { self.lost_productions.load(Ordering::Relaxed) }

    /// Reset the [`Self::lost_productions`] counter to zero.
    pub fn reset_lost_productions(&mut self) { self.lost_productions.store(0, Ordering::Relaxed); }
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
            .field("pending", &self.pending_len.load(Ordering::Relaxed))
            .field("productions", &self.productions.len())
            .finish_non_exhaustive()
    }
}
