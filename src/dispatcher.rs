use {
    crate::{Event, EventId, Flow, pipeline::Pipeline},
    std::{
        collections::HashMap,
        sync::{
            Arc,
            atomic::{AtomicU64, Ordering},
            mpsc::{self, Receiver, SyncSender},
        },
    },
};

/// Event dispatcher.
///
/// # Sync vs. Async dispatch
///
/// * **`run()`** — synchronous: processes all pending events on the calling thread. Suitable for
///   simple logic that completes quickly.
/// * **`emit_async()`** — asynchronous: each event is submitted to an internal
///   [`rayon::ThreadPool`] so heavy pipelines do not block the egui frame loop. Productions are
///   collected lazily when [`poll_productions`] or [`take_productions`] is called.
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
/// The thread pool has a fixed number of workers (default: `rayon`'s global
/// pool size, i.e. `available_parallelism - 1`).  Use
/// [`Dispatcher::with_pool_size`] to tune the pool for your workload.
///
/// If a pipeline stage panics on a worker thread the panic is caught by rayon,
/// a debug message is printed to `stderr`, and the production for that pipeline
/// is silently discarded.
pub struct Dispatcher {
    /// Each event ID maps to exactly one pipeline.
    pipelines: HashMap<EventId, Arc<Pipeline>>,

    /// Pending events waiting for synchronous processing.
    pending: std::collections::VecDeque<Box<dyn Event>>,

    /// Results produced by synchronous `run()`.
    productions: Vec<Box<dyn Event>>,

    /// Sender cloned into every worker thread.
    /// Bounded to `pool_size * 4` to prevent unbounded memory growth.
    async_tx: SyncSender<Box<dyn Event>>,
    /// Receiver polled on the calling thread.
    async_rx: Receiver<Box<dyn Event>>,

    /// Rayon thread pool for async dispatch.
    pool: rayon::ThreadPool,

    /// Count of async productions dropped because the channel was full.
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
    pub fn new() -> Self {
        Self::try_with_pool_size(
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(2)
                .max(2),
        )
        .expect("egui-event: rayon::ThreadPool build failed")
    }

    /// Fallible variant of [`Self::new`]: returns an error if the rayon thread pool
    /// cannot be created instead of panicking.
    pub fn try_new() -> Result<Self, rayon::ThreadPoolBuildError> {
        Self::try_with_pool_size(
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(2)
                .max(2),
        )
    }

    /// Create a dispatcher with a rayon thread pool of exactly `pool_size`
    /// worker threads.
    ///
    /// # Panics
    ///
    /// Panics if the rayon thread pool cannot be built (extremely rare).
    /// Use [`Self::try_with_pool_size`] if you need fallible construction.
    pub fn with_pool_size(pool_size: usize) -> Self {
        Self::try_with_pool_size(pool_size).expect("egui-event: rayon::ThreadPool build failed")
    }

    /// Fallible variant of [`Self::with_pool_size`]: returns an error instead of panicking.
    pub fn try_with_pool_size(pool_size: usize) -> Result<Self, rayon::ThreadPoolBuildError> {
        let (tx, rx) = mpsc::sync_channel(pool_size * 4);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(pool_size)
            .panic_handler(|_payload| {
                #[cfg(debug_assertions)]
                {
                    let msg = _payload
                        .downcast_ref::<&str>()
                        .copied()
                        .or_else(|| _payload.downcast_ref::<String>().map(|s| s.as_str()))
                        .unwrap_or("<non-string panic payload>");
                    eprintln!("egui-event [DEBUG]: async pipeline stage panicked: {msg}");
                }
            })
            .build()?;
        Ok(Self {
            pipelines: HashMap::new(),
            pending: std::collections::VecDeque::new(),
            productions: Vec::new(),
            async_tx: tx,
            async_rx: rx,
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
    pub fn unregister(&mut self, event_id: &EventId) { self.pipelines.remove(event_id); }

    /// Returns `true` if a pipeline is registered for `event_id`.
    pub fn has_pipeline(&self, event_id: &EventId) -> bool { self.pipelines.contains_key(event_id) }

    /// Returns the set of event IDs that currently have a registered pipeline.
    ///
    /// The iteration order is unspecified (backed by a [`HashMap`]).
    pub fn registered_ids(&self) -> impl Iterator<Item = &EventId> { self.pipelines.keys() }

    // ── Event emission ────────────────────────────────────────────────────

    /// Queue an event for processing on the next [`run`] call.
    pub fn emit(&mut self, event: Box<dyn Event>) { self.pending.push_back(event); }

    /// Queue multiple events for processing on the next [`run`] call.
    ///
    /// Equivalent to calling [`emit`] in a loop but avoids repeated
    /// `push_back` overhead when batching many events at once.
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

    /// Emit and **immediately** process the event on the current thread (bypasses the queue).
    pub fn emit_sync(&mut self, event: Box<dyn Event>) { self.dispatch_sync(event); }

    /// Emit and dispatch the event to the internal **rayon thread pool**.
    ///
    /// Productions from async events become available after the worker
    /// thread finishes; call [`poll_productions`] or [`take_productions`] to
    /// collect them.
    ///
    /// # Panics in stages
    /// If a pipeline stage panics the worker thread is unaffected (rayon
    /// catches the panic), a debug message is printed to `stderr`, and the
    /// production for that pipeline is silently discarded.
    ///
    /// # No-pipeline behaviour
    /// If no pipeline is registered for the event ID the event is dropped.  In
    /// debug builds a warning is printed to `stderr`.
    pub fn emit_async(&mut self, event: Box<dyn Event>) {
        if let Some(pipeline) = self.pipelines.get(&event.id()) {
            let pipeline = Arc::clone(pipeline);
            let tx = self.async_tx.clone();
            let lost = Arc::clone(&self.lost_productions);
            self.pool.spawn(move || {
                match pipeline.run(event) {
                    Flow::Continue(ev) | Flow::Break(ev) => {
                        if tx.try_send(ev).is_err() {
                            lost.fetch_add(1, Ordering::Relaxed);
                            #[cfg(debug_assertions)]
                            eprintln!(
                                "egui-event [DEBUG]: async production dropped — channel full"
                            );
                        }
                    }
                    Flow::Drop => {}
                }
            });
        } else {
            #[cfg(debug_assertions)]
            eprintln!(
                "egui-event [DEBUG]: emit_async dropped event id={} — no pipeline registered",
                event.id()
            );
        }
    }

    // ── Synchronous processing ────────────────────────────────────────────

    /// Process all queued events synchronously on the calling thread.
    ///
    /// Call this once per egui frame before reading productions.
    pub fn run(&mut self) {
        while let Some(event) = self.pending.pop_front() {
            self.dispatch_sync(event);
        }
    }

    fn dispatch_sync(&mut self, event: Box<dyn Event>) {
        if let Some(pipeline) = self.pipelines.get(&event.id()) {
            match pipeline.run(event) {
                Flow::Continue(ev) | Flow::Break(ev) => self.productions.push(ev),
                Flow::Drop => {}
            }
        } else {
            #[cfg(debug_assertions)]
            eprintln!(
                "egui-event [DEBUG]: dispatch_sync dropped event id={} — no pipeline registered",
                event.id()
            );
        }
    }

    // ── Async result collection ───────────────────────────────────────────

    /// Non-blocking poll: move all available async results into the internal
    /// productions buffer.  Call this each egui frame.
    ///
    /// When the `egui` feature is enabled and a context has been registered via
    /// [`Self::set_egui_context`], this method calls
    /// [`egui::Context::request_repaint`] once if any new production arrived,
    /// so egui schedules a new frame automatically.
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

    /// Returns the cumulative count of async productions that were silently
    /// dropped because the internal channel was full.
    ///
    /// A non-zero value indicates back-pressure: either the channel capacity
    /// should be increased (use [`Self::with_pool_size`] with a larger value)
    /// or the consumer is not calling [`Self::poll_productions`] frequently
    /// enough.
    #[must_use]
    pub fn lost_productions(&self) -> u64 {
        self.lost_productions.load(Ordering::Relaxed)
    }

    /// Reset the [`Self::lost_productions`] counter to zero.
    pub fn reset_lost_productions(&mut self) {
        self.lost_productions.store(0, Ordering::Relaxed);
    }
}

impl Default for Dispatcher {
    fn default() -> Self { Self::new() }
}

impl std::fmt::Debug for Dispatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dispatcher")
            .field("pipelines", &self.pipelines.keys().collect::<Vec<_>>())
            .field("pending", &self.pending.len())
            .field("productions", &self.productions.len())
            .finish_non_exhaustive()
    }
}
